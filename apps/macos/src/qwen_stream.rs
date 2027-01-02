//! Windowed incremental live preview for Qwen3-ASR 0.6B.
//!
//! Runs against the already-loaded `EngineSupervisor` worker process and
//! verified `Qwen3-ASR-0.6B-Q8_0.gguf` weights (zero duplicate downloads,
//! full ADR-0002 child-process crash/timeout isolation).

use crate::capture::{Event, Notify};
use crate::engine_supervisor::{CancelMark, EngineError, EngineSupervisor};
use chimein_core::streaming::{
    next_incremental_action, IncrementalAction, IncrementalPreviewStabilizer,
    INCREMENTAL_MIN_INTERVAL,
};
use std::{
    sync::{Arc, Condvar, Mutex},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use transcribe_cpp::RunOptions;

#[derive(Default)]
struct SharedState {
    samples: Vec<f32>,
    stopped: bool,
    cancelled: bool,
    decoding: bool,
    window_rolled: bool,
    last_full_preview: Option<(usize, String)>,
}

type AbortHook = Arc<dyn Fn() + Send + Sync>;

/// Manages a background incremental preview loop for one recording session.
pub struct QwenLiveStream {
    shared: Arc<(Mutex<SharedState>, Condvar)>,
    worker: Option<JoinHandle<()>>,
    abort: Option<AbortHook>,
}

impl QwenLiveStream {
    pub fn start(
        engine: Arc<EngineSupervisor>,
        mark: CancelMark,
        options: RunOptions,
        notify: Notify,
    ) -> Self {
        let decode_engine = Arc::clone(&engine);
        Self::start_with_hooks(
            notify,
            INCREMENTAL_MIN_INTERVAL,
            move |pcm| {
                decode_engine
                    .transcribe_since(mark, pcm, options.clone())
                    .map(|t| t.text)
            },
            Some(Arc::new(move || engine.cancel())),
        )
    }

    #[cfg(test)]
    pub(crate) fn start_with_decoder<F>(notify: Notify, min_interval: Duration, decoder: F) -> Self
    where
        F: Fn(Vec<f32>) -> Result<String, EngineError> + Send + 'static,
    {
        Self::start_with_hooks(notify, min_interval, decoder, None)
    }

    fn start_with_hooks<F>(
        notify: Notify,
        min_interval: Duration,
        decoder: F,
        abort: Option<AbortHook>,
    ) -> Self
    where
        F: Fn(Vec<f32>) -> Result<String, EngineError> + Send + 'static,
    {
        let shared = Arc::new((Mutex::new(SharedState::default()), Condvar::new()));
        let bg = Arc::clone(&shared);
        let worker = thread::Builder::new()
            .name("chimein-qwen-preview".into())
            .spawn(move || run_preview_loop(bg, notify, min_interval, decoder))
            .ok();
        Self {
            shared,
            worker,
            abort,
        }
    }

    /// Appends 16 kHz mono VAD-filtered speech samples in capture order.
    pub fn feed(&self, pcm: &[f32]) {
        if pcm.is_empty() {
            return;
        }
        let (lock, cv) = &*self.shared;
        let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
        if state.cancelled || state.stopped {
            return;
        }
        state.samples.extend_from_slice(pcm);
        cv.notify_one();
    }

    /// Marks the session cancelled and interrupts an in-flight preview decode.
    /// Any in-flight partial result is discarded and never emitted. When no
    /// preview decode is in flight, the warm transcription worker is left alive.
    pub fn cancel(&self) {
        let (lock, cv) = &*self.shared;
        let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
        let should_abort = !state.cancelled && state.decoding;
        state.cancelled = true;
        state.last_full_preview = None;
        cv.notify_all();
        drop(state);
        if should_abort {
            if let Some(abort) = &self.abort {
                abort();
            }
        }
    }

    /// Waits for the preview worker to exit after [`Self::cancel`] or a stop.
    pub fn reap(&mut self) {
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }

    /// Stops issuing new previews, waits for any in-flight partial to settle, and
    /// returns the exact full-buffer transcript if the last preview already covered
    /// all `final_samples_len` samples without window rolling.
    pub fn stop_and_take_reusable(&mut self, final_samples_len: usize) -> Option<String> {
        {
            let (lock, cv) = &*self.shared;
            let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
            state.stopped = true;
            cv.notify_all();
        }
        self.reap();
        let (lock, _) = &*self.shared;
        let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
        if state.cancelled || state.window_rolled {
            return None;
        }
        match state.last_full_preview.take() {
            Some((len, text)) if len == final_samples_len && !text.trim().is_empty() => Some(text),
            _ => None,
        }
    }
}

impl Drop for QwenLiveStream {
    fn drop(&mut self) {
        // A clean stop already reaped the worker; do not abort the engine afterwards.
        if self.worker.is_some() {
            self.cancel();
            self.reap();
        }
    }
}

fn run_preview_loop<F>(
    shared: Arc<(Mutex<SharedState>, Condvar)>,
    notify: Notify,
    min_interval: Duration,
    decoder: F,
) where
    F: Fn(Vec<f32>) -> Result<String, EngineError>,
{
    let mut stabilizer = IncrementalPreviewStabilizer::new();
    let mut window_start: usize = 0;
    let mut last_decoded_len: usize = 0;
    let mut has_decoded = false;
    let mut last_decode_at = Instant::now();
    let mut first_partial_logged = false;

    loop {
        let action = {
            let (lock, cv) = &*shared;
            let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if state.cancelled || state.stopped {
                    return;
                }
                let since = if has_decoded {
                    last_decode_at.elapsed()
                } else {
                    min_interval
                };
                // Scale wait cadence against the configured `min_interval` so unit tests
                // can exercise the loop without real-time sleeps.
                let effective_since = if since >= min_interval {
                    INCREMENTAL_MIN_INTERVAL
                } else {
                    Duration::ZERO
                };
                let next = next_incremental_action(
                    state.samples.len(),
                    window_start,
                    last_decoded_len,
                    has_decoded,
                    effective_since,
                    &state.samples,
                );
                match next {
                    IncrementalAction::RollWindow { cut_sample } => {
                        let chunk = state.samples[window_start..cut_sample].to_vec();
                        state.decoding = true;
                        break LoopWork::Roll { cut_sample, chunk };
                    }
                    IncrementalAction::DecodeWindow => {
                        let end = state.samples.len();
                        let slice = state.samples[window_start..end].to_vec();
                        state.decoding = true;
                        break LoopWork::Decode { end, slice };
                    }
                    IncrementalAction::Wait => {
                        let wait = if has_decoded && since < min_interval {
                            min_interval - since
                        } else {
                            Duration::from_millis(40)
                        };
                        let (guard, _) = cv
                            .wait_timeout(state, wait)
                            .unwrap_or_else(|e| e.into_inner());
                        state = guard;
                    }
                }
            }
        };

        match action {
            LoopWork::Roll { cut_sample, chunk } => {
                let res = decoder(chunk);
                let (lock, _) = &*shared;
                let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
                state.decoding = false;
                match res {
                    Ok(segment_text) => {
                        if state.cancelled {
                            return;
                        }
                        state.window_rolled = true;
                        state.last_full_preview = None;
                        drop(state);

                        stabilizer.lock_segment(&segment_text);
                        window_start = cut_sample;
                        last_decoded_len = cut_sample;
                        last_decode_at = Instant::now();
                        has_decoded = true;
                    }
                    Err(EngineError::Cancelled) => return,
                    Err(EngineError::Failed(msg)) => {
                        // Live preview error degrades gracefully: recording continues
                        // and finalization will run batch transcription on release.
                        eprintln!("chimein: qwen live preview paused during roll: {msg}");
                        return;
                    }
                }
            }
            LoopWork::Decode { end, slice } => {
                let decoded = decoder(slice);
                last_decode_at = Instant::now();
                let (lock, _) = &*shared;
                let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
                state.decoding = false;
                match decoded {
                    Ok(text) => {
                        if state.cancelled {
                            return;
                        }
                        if window_start == 0 {
                            state.last_full_preview = Some((end, text.clone()));
                        }
                        let stopped = state.stopped;
                        drop(state);

                        last_decoded_len = end;
                        has_decoded = true;
                        if stopped {
                            return;
                        }
                        if let Some(update) = stabilizer.push_partial(&text) {
                            if !first_partial_logged {
                                timing!("first_partial");
                                first_partial_logged = true;
                            }
                            notify(Event::Preview(update.fixed, update.tail));
                        }
                    }
                    Err(EngineError::Cancelled) => return,
                    Err(EngineError::Failed(msg)) => {
                        // Do not abort the ongoing recording if a preview decode fails;
                        // finalization on release still runs cleanly on the full buffer.
                        eprintln!("chimein: qwen live preview paused: {msg}");
                        return;
                    }
                }
            }
        }
    }
}

enum LoopWork {
    Roll { cut_sample: usize, chunk: Vec<f32> },
    Decode { end: usize, slice: Vec<f32> },
}

#[cfg(test)]
mod tests {
    use super::*;
    use chimein_core::streaming::{
        INCREMENTAL_MIN_INITIAL_SAMPLES, INCREMENTAL_MIN_STEP_SAMPLES,
        INCREMENTAL_WINDOW_ROLL_TRIGGER, SAMPLE_RATE_HZ,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;

    #[test]
    fn emits_growing_and_revised_partials_and_reuses_exact_final() {
        let (tx, rx) = mpsc::channel();
        let notify: Notify = Arc::new(move |ev| {
            let _ = tx.send(ev);
        });
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_bg = Arc::clone(&calls);
        let mut stream =
            QwenLiveStream::start_with_decoder(notify, Duration::from_millis(5), move |pcm| {
                let n = calls_bg.fetch_add(1, Ordering::SeqCst);
                Ok(match n {
                    0 => "今天先不。".into(),
                    1 => "今天先不要发布，等利斯".into(),
                    _ => {
                        assert!(
                            pcm.len()
                                >= INCREMENTAL_MIN_INITIAL_SAMPLES
                                    + 2 * INCREMENTAL_MIN_STEP_SAMPLES
                        );
                        "今天先不要发布，等Lisa确认。".into()
                    }
                })
            });

        let chunk1 = vec![0.2; INCREMENTAL_MIN_INITIAL_SAMPLES];
        stream.feed(&chunk1);
        let first = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(matches!(first, Event::Preview(ref f, ref t) if f.is_empty() && t == "今天先不"));

        let chunk2 = vec![0.2; INCREMENTAL_MIN_STEP_SAMPLES];
        stream.feed(&chunk2);
        let second = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(
            matches!(second, Event::Preview(ref f, ref t) if f == "今天先不" && t == "要发布，等利斯")
        );

        let chunk3 = vec![0.2; INCREMENTAL_MIN_STEP_SAMPLES];
        stream.feed(&chunk3);
        let third = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        // Local revision replaces "利斯" with "Lisa" seamlessly.
        assert!(matches!(
            third,
            Event::Preview(ref f, ref t) if f == "今天先不要发布，等" && t == "Lisa确认"
        ));

        let total_len = chunk1.len() + chunk2.len() + chunk3.len();
        // Exact same sample length reuses the final Qwen text directly (0 ms extra wait).
        let reused = stream.stop_and_take_reusable(total_len);
        assert_eq!(reused.as_deref(), Some("今天先不要发布，等Lisa确认。"));
    }

    #[test]
    fn cancel_suppresses_in_flight_partial_and_prevents_reuse() {
        let (tx, rx) = mpsc::channel();
        let notify: Notify = Arc::new(move |ev| {
            let _ = tx.send(ev);
        });
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let mut stream =
            QwenLiveStream::start_with_decoder(notify, Duration::from_millis(5), move |_pcm| {
                let _ = entered_tx.send(());
                let _ = release_rx.recv_timeout(Duration::from_secs(2));
                Ok("不该出现的延迟预览".into())
            });

        stream.feed(&vec![0.2; INCREMENTAL_MIN_INITIAL_SAMPLES]);
        entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        stream.cancel();
        let _ = release_tx.send(());
        assert_eq!(
            stream.stop_and_take_reusable(INCREMENTAL_MIN_INITIAL_SAMPLES),
            None
        );
        assert!(
            rx.try_recv().is_err(),
            "cancelled stream must never emit a late preview"
        );
    }

    #[test]
    fn cancel_invokes_abort_hook_while_preview_decode_is_in_flight() {
        let notify: Notify = Arc::new(|_| {});
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let aborted = Arc::new(AtomicUsize::new(0));
        let aborted_hook = Arc::clone(&aborted);
        let release_on_abort = release_tx.clone();
        let mut stream = QwenLiveStream::start_with_hooks(
            notify,
            Duration::from_millis(5),
            move |_pcm| {
                let _ = entered_tx.send(());
                let _ = release_rx.recv_timeout(Duration::from_secs(2));
                Ok("不该出现的延迟预览".into())
            },
            Some(Arc::new(move || {
                aborted_hook.fetch_add(1, Ordering::SeqCst);
                let _ = release_on_abort.send(());
            })),
        );

        stream.feed(&vec![0.2; INCREMENTAL_MIN_INITIAL_SAMPLES]);
        entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        stream.cancel();
        stream.reap();
        assert_eq!(aborted.load(Ordering::SeqCst), 1);
        stream.cancel();
        assert_eq!(
            aborted.load(Ordering::SeqCst),
            1,
            "repeat cancel must not abort the engine twice"
        );
    }

    #[test]
    fn cancel_while_idle_does_not_abort_warm_worker() {
        let notify: Notify = Arc::new(|_| {});
        let aborted = Arc::new(AtomicUsize::new(0));
        let aborted_hook = Arc::clone(&aborted);
        let mut stream = QwenLiveStream::start_with_hooks(
            notify,
            Duration::from_millis(5),
            |_pcm| Ok("unused".into()),
            Some(Arc::new(move || {
                aborted_hook.fetch_add(1, Ordering::SeqCst);
            })),
        );
        // Cancel before enough speech accumulated to start a decode.
        stream.cancel();
        stream.reap();
        assert_eq!(aborted.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn decoder_error_degrades_gracefully_without_reusing_stale_preview() {
        let (tx, rx) = mpsc::channel();
        let notify: Notify = Arc::new(move |ev| {
            let _ = tx.send(ev);
        });
        let mut stream =
            QwenLiveStream::start_with_decoder(notify, Duration::from_millis(5), move |_pcm| {
                Err(EngineError::Failed("transient backend error".into()))
            });

        stream.feed(&vec![0.2; INCREMENTAL_MIN_INITIAL_SAMPLES]);
        thread::sleep(Duration::from_millis(30));
        assert_eq!(
            stream.stop_and_take_reusable(INCREMENTAL_MIN_INITIAL_SAMPLES),
            None
        );
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn long_utterance_rolls_window_and_disables_partial_reuse_for_full_final() {
        let (tx, rx) = mpsc::channel();
        let notify: Notify = Arc::new(move |ev| {
            let _ = tx.send(ev);
        });
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_bg = Arc::clone(&calls);
        let mut stream =
            QwenLiveStream::start_with_decoder(notify, Duration::from_millis(2), move |_pcm| {
                let n = calls_bg.fetch_add(1, Ordering::SeqCst);
                Ok(match n {
                    0 => "第一段".into(),
                    1 => "第一段锁定文本".into(),
                    _ => "第二段内容".into(),
                })
            });

        // Initial preview
        stream.feed(&vec![0.25; INCREMENTAL_MIN_INITIAL_SAMPLES]);
        let _ = rx.recv_timeout(Duration::from_secs(2)).unwrap();

        // Push past 14 s trigger to force pause-aware window roll + second window decode.
        let extra = INCREMENTAL_WINDOW_ROLL_TRIGGER + SAMPLE_RATE_HZ;
        stream.feed(&vec![0.25; extra]);
        let rolled = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(
            matches!(rolled, Event::Preview(ref f, ref t) if f == "第一段锁定文本" && t == "第二段内容"),
            "unexpected rolled preview: {rolled:?}"
        );

        // Because the preview window rolled, stop must return None so Capture runs
        // a single coherent full-utterance final decode.
        let total = INCREMENTAL_MIN_INITIAL_SAMPLES + extra;
        assert_eq!(stream.stop_and_take_reusable(total), None);
    }
}
