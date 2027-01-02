//! Audio capture, Silero VAD, isolated `transcribe.cpp` ASR adapters, and CLI probes.
//!
//! Enforces `docs/mac-v1-spec.md`:
//! - 5 s initial silence exit without creating a failed draft (`M64`)
//! - 50 s warning + 60 s hard cap routing strictly to draft-only recovery (`M65`)
//! - Pinned `ModelRegistry` resolution (managed or shared HF cache) with zero implicit download

use crate::audio_toolkit::{sink::*, vad::*};
use crate::engine_supervisor::{
    CancelMark, DeviceSelector, EngineError, EngineSupervisor, LoadSpec, StreamHandle,
};
use crate::mac::audio_hal::{HalOpenError, HalRecorder, HalStartError, PreparedHal};
use crate::qwen_stream::QwenLiveStream;
use anyhow::{bail, ensure, Context, Result};
use chimein_core::{
    recognizer::{AsrCapabilities, Locality},
    registry::{ModelOrigin, ModelRegistry, ModelStatus, NEMOTRON_MODEL_ID, QWEN_MODEL_ID},
    session::{DURATION_WARNING_AT, INITIAL_SILENCE_LIMIT, MAX_RECORDING_DURATION},
};
use handy_recorder::{AudioChunk, EndReason, ErrorKind, Recorder, RecorderConfig, Sink};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    },
    time::{Duration, Instant},
};
use transcribe_cpp::Backend;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Input {
    Demo,
    Microphone,
}

pub enum Action {
    Cancel,
    Stop,
}

#[derive(Debug)]
pub enum Event {
    Ready,
    NotReady,
    Meter(f32),
    Preview(String, String),
    DurationWarning,
    DurationCapped,
    Finishing,
    /// handy-recorder id of the device that actually opened, after any fallback.
    Opened(String),
    Done {
        text: String,
        draft_only: bool,
    },
    SilentExit,
    Cancelled,
    Failed(String),
}

pub struct LoadedEngine {
    pub supervisor: Arc<EngineSupervisor>,
    pub capabilities: AsrCapabilities,
    pub default_language: Option<&'static str>,
    vad: transcribe_cpp::Model,
    vad_pool: Arc<Mutex<Option<CaptureVad>>>,
}

pub fn resources_dir() -> PathBuf {
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("."));
    let bundle_res = exe.parent().unwrap_or(&exe).join("../Resources");
    if bundle_res.join("silero.gguf").exists() {
        bundle_res
    } else {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("out")
    }
}

pub fn menu_icon_path() -> PathBuf {
    let res = resources_dir();
    let bundled = res.join("menu-template@2x.png");
    if bundled.is_file() {
        bundled
    } else {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("out/menu-template@2x.png")
    }
}

pub fn load_model(model_id: &str) -> Result<LoadedEngine> {
    let registry = ModelRegistry::default_macos()?;
    let default_language = registry
        .descriptor(model_id)
        .and_then(|d| d.default_language);
    let status = registry.status(model_id, true)?;
    let path = match status {
        ModelStatus::Ready { path, .. } => path,
        ModelStatus::NotInstalled { required_bytes } => {
            bail!(
                "Model {model_id} is not installed ({} MB required)",
                (required_bytes + 500_000) / 1_000_000
            );
        }
        ModelStatus::Corrupted { reason, .. } => {
            bail!("Model {model_id} failed verification: {reason}");
        }
    };

    timing!("vad_load");
    let vad = SileroVad::load(resources_dir().join("silero.gguf"))?;
    timing!("asr_load");
    let engine = EngineSupervisor::new(true);
    let loaded = engine.load(LoadSpec {
        path,
        backend: Backend::Auto,
        device: DeviceSelector::Auto,
    })?;
    timing!("asr_loaded");
    eprintln!(
        "chimein: loaded model={} variant={} backend={} streaming={}",
        model_id, loaded.variant, loaded.backend, loaded.capabilities.supports_streaming
    );

    let capabilities = AsrCapabilities {
        id: model_id.to_owned(),
        native_streaming: loaded.capabilities.supports_streaming,
        incremental_live_preview: registry
            .descriptor(model_id)
            .is_some_and(|d| d.experimental_live_preview),
        supports_hotwords: false,
        locality: Locality::Local,
    };

    let vad_detector = detector(&vad)?;
    Ok(LoadedEngine {
        vad,
        vad_pool: Arc::new(Mutex::new(Some(vad_detector))),
        supervisor: Arc::new(engine),
        capabilities,
        default_language,
    })
}

fn detector(model: &transcribe_cpp::Model) -> Result<CaptureVad> {
    let raw = SileroVad::from_model(model, 0.3)?;
    let n = raw.frame_samples();
    let frames = |ms| frames_for_duration_ms(ms, n);
    let offline = frames(VAD_OFFLINE_HANGOVER_MS);
    let vad = SmoothedVad::new(
        Box::new(raw),
        frames(VAD_PREFILL_MS),
        offline,
        frames(VAD_ONSET_MS),
    );
    Ok(CaptureVad::new(
        Box::new(vad),
        offline,
        frames(VAD_STREAMING_HANGOVER_MS),
    ))
}

fn acquire_vad(
    pool: &Mutex<Option<CaptureVad>>,
    create: impl FnOnce() -> Result<CaptureVad>,
) -> Result<CaptureVad> {
    if let Some(vad) = pool.lock().unwrap_or_else(|e| e.into_inner()).take() {
        return Ok(vad);
    }
    create()
}

fn release_vad(pool: &Mutex<Option<CaptureVad>>, vad: CaptureVad) {
    let mut slot = pool.lock().unwrap_or_else(|e| e.into_inner());
    if slot.is_none() {
        *slot = Some(vad);
    }
}

pub type Notify = Arc<dyn Fn(Event) + Sync + Send>;
const STARTUP_LIMIT: Duration = Duration::from_secs(4);

#[cfg(test)]
mod tests;

enum ActiveRecorder {
    Hal(HalRecorder),
    Handy(Box<Recorder<CaptureSink>>),
}

struct StoppedCapture {
    sink: CaptureSink,
    dropped_frames: u64,
    complete: bool,
    device_lost: bool,
}

impl ActiveRecorder {
    fn is_device_lost(&self) -> bool {
        match self {
            Self::Hal(hal) => hal.is_device_lost(),
            Self::Handy(_) => false,
        }
    }

    fn stop(self) -> Result<StoppedCapture> {
        match self {
            Self::Hal(hal) => {
                let stopped = hal.stop();
                Ok(StoppedCapture {
                    sink: stopped.sink,
                    dropped_frames: stopped.dropped_frames,
                    complete: !stopped.device_lost,
                    device_lost: stopped.device_lost,
                })
            }
            Self::Handy(recorder) => {
                let stopped = recorder.stop()?;
                let device_lost = matches!(
                    &stopped.end_reason,
                    EndReason::RecorderFailed(error)
                        if matches!(error.kind(), ErrorKind::DeviceLost | ErrorKind::StreamInvalidated)
                );
                let complete = stopped.is_complete();
                Ok(StoppedCapture {
                    sink: stopped.sink,
                    dropped_frames: stopped.dropped_frames,
                    complete,
                    device_lost,
                })
            }
        }
    }

    fn cancel(self, vad_pool: Option<&Mutex<Option<CaptureVad>>>) {
        match self {
            Self::Hal(hal) => {
                if let Some(sink) = hal.cancel() {
                    if let Some(pool) = vad_pool {
                        release_vad(pool, sink.into_vad());
                    }
                }
            }
            Self::Handy(recorder) => drop(recorder),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn start_microphone_with_hal<P>(
    n: usize,
    mut sink: CaptureSink,
    actions: &mpsc::Receiver<Action>,
    notify: &Notify,
    device: Option<String>,
    vad_pool: Option<&Mutex<Option<CaptureVad>>>,
    mut open_hal: impl FnMut(Option<&str>) -> Result<P, HalOpenError>,
    mut start_hal: impl FnMut(P, usize, CaptureSink) -> Result<HalRecorder, Box<HalStartError>>,
    resolve_handy_device: impl FnOnce(Option<&str>) -> Option<String>,
    open_handy: impl FnMut(RecorderConfig) -> Result<Recorder<CaptureSink>, handy_recorder::Error>,
) -> Result<Option<ActiveRecorder>> {
    let reclaim = |sink: CaptureSink| {
        if let Some(pool) = vad_pool {
            release_vad(pool, sink.into_vad());
        }
    };
    let interrupted = || match actions.try_recv() {
        Err(mpsc::TryRecvError::Empty) => false,
        result => {
            notify(if matches!(result, Ok(Action::Stop)) {
                Event::NotReady
            } else {
                Event::Cancelled
            });
            true
        }
    };
    if interrupted() {
        reclaim(sink);
        return Ok(None);
    }

    timing!("device_open backend=hal");
    let mut fallback_device = device.clone();
    let hal_prepared = match open_hal(device.as_deref()) {
        Ok(prepared) => Some(prepared),
        Err(HalOpenError::PermissionDenied) => {
            reclaim(sink);
            return Err(anyhow::anyhow!("Microphone permission denied"));
        }
        Err(HalOpenError::DeviceUnavailable) if device.is_some() => {
            eprintln!(
                "chimein: selected microphone unavailable on CoreAudio HAL; opening system default"
            );
            fallback_device = None;
            match open_hal(None) {
                Ok(prepared) => Some(prepared),
                Err(HalOpenError::PermissionDenied) => {
                    reclaim(sink);
                    return Err(anyhow::anyhow!("Microphone permission denied"));
                }
                Err(HalOpenError::DeviceUnavailable) => None,
                Err(HalOpenError::Fallback(reason)) => {
                    eprintln!("chimein: CoreAudio HAL fallback to handy-recorder ({reason})");
                    None
                }
            }
        }
        Err(HalOpenError::DeviceUnavailable) => {
            eprintln!(
                "chimein: CoreAudio HAL default device unavailable; falling back to handy-recorder"
            );
            None
        }
        Err(HalOpenError::Fallback(reason)) => {
            eprintln!("chimein: CoreAudio HAL fallback to handy-recorder ({reason})");
            None
        }
    };

    if let Some(prepared) = hal_prepared {
        if interrupted() {
            reclaim(sink);
            return Ok(None);
        }
        match start_hal(prepared, n, sink) {
            Ok(hal) => {
                notify(Event::Opened(hal.opened_id().to_owned()));
                timing!("capture_start_queued backend=hal");
                return Ok(Some(ActiveRecorder::Hal(hal)));
            }
            Err(err) => {
                eprintln!(
                    "chimein: CoreAudio HAL start failed ({}); falling back to handy-recorder",
                    err.reason
                );
                sink = err.sink;
            }
        }
    }

    let handy_device = resolve_handy_device(fallback_device.as_deref());
    start_microphone(n, sink, actions, notify, handy_device, vad_pool, open_handy)
        .map(|opt| opt.map(|recorder| ActiveRecorder::Handy(Box::new(recorder))))
}

fn start_microphone(
    n: usize,
    sink: CaptureSink,
    actions: &mpsc::Receiver<Action>,
    notify: &Notify,
    device: Option<String>,
    vad_pool: Option<&Mutex<Option<CaptureVad>>>,
    mut open: impl FnMut(RecorderConfig) -> Result<Recorder<CaptureSink>, handy_recorder::Error>,
) -> Result<Option<Recorder<CaptureSink>>> {
    let reclaim = |sink: CaptureSink| {
        if let Some(pool) = vad_pool {
            release_vad(pool, sink.into_vad());
        }
    };
    let interrupted = || match actions.try_recv() {
        Err(mpsc::TryRecvError::Empty) => false,
        result => {
            notify(if matches!(result, Ok(Action::Stop)) {
                Event::NotReady
            } else {
                Event::Cancelled
            });
            true
        }
    };
    if interrupted() {
        reclaim(sink);
        return Ok(None);
    }
    timing!("device_open");
    let config = RecorderConfig {
        frames_per_chunk: Some(n),
        device: device.clone(),
        ..RecorderConfig::speech()
    };
    let recorder = match open(config.clone()) {
        Ok(recorder) => recorder,
        Err(error) if device.is_some() && error.kind() == ErrorKind::DeviceUnavailable => {
            // A stale preferred id must not fail the next shortcut. Permission,
            // backend, and format failures stay on the selected device.
            eprintln!("chimein: selected microphone unavailable ({error}); opening system default");
            let mut fallback = config;
            fallback.device = None;
            match open(fallback) {
                Ok(recorder) => recorder,
                Err(err) => {
                    reclaim(sink);
                    return Err(err.into());
                }
            }
        }
        Err(error) => {
            reclaim(sink);
            return Err(error.into());
        }
    };
    timing!(
        "device_opened rate={}",
        recorder.info().device_format.sample_rate
    );
    if interrupted() {
        reclaim(sink);
        return Ok(None);
    }
    if let Err(err) = recorder.start(sink) {
        reclaim(err.sink);
        return Err(anyhow::anyhow!("Microphone unavailable"));
    }
    notify(Event::Opened(recorder.info().device.id.clone()));
    timing!("capture_start_queued");
    Ok(Some(recorder))
}

type StreamStart = mpsc::Receiver<Result<(), EngineError>>;

enum ActivePreview {
    None,
    Native(StreamHandle, StreamStart),
    Incremental,
}

pub struct Capture {
    engine: Arc<EngineSupervisor>,
    mark: CancelMark,
    vad: transcribe_cpp::Model,
    vad_pool: Arc<Mutex<Option<CaptureVad>>>,
    default_language: Option<&'static str>,
    preview: ActivePreview,
    notify: Notify,
}

fn run_options(default_language: Option<&'static str>) -> transcribe_cpp::RunOptions {
    let mut opts = transcribe_cpp::RunOptions::default();
    if let Some(lang) = default_language {
        opts.language = Some(lang.to_owned());
    }
    opts
}

impl Capture {
    // Queue only. Doing this before spawning the capture thread preserves
    // gesture order even when a cancelled thread is scheduled after its retry.
    pub fn prepare(loaded: &LoadedEngine, streaming: bool, notify: Notify) -> Result<Self> {
        let engine = loaded.supervisor.clone();
        let mark = engine.cancel_mark();
        let default_language = loaded.default_language;
        let preview = if streaming && loaded.capabilities.native_streaming {
            let cb = notify.clone();
            let mut first = true;
            timing!("stream_queued");
            let (handle, started) = engine.queue_stream(
                run_options(default_language),
                Default::default(),
                move |p| {
                    if let Some(t) = p.text {
                        if first && !(t.committed.is_empty() && t.tentative.is_empty()) {
                            timing!("first_partial");
                            first = false;
                        }
                        cb(Event::Preview(t.committed, t.tentative))
                    }
                },
            )?;
            ActivePreview::Native(handle, started)
        } else if streaming && loaded.capabilities.incremental_live_preview {
            timing!("incremental_stream_queued");
            ActivePreview::Incremental
        } else {
            ActivePreview::None
        };
        Ok(Self {
            engine,
            mark,
            vad: loaded.vad.clone(),
            vad_pool: Arc::clone(&loaded.vad_pool),
            default_language,
            preview,
            notify,
        })
    }

    pub fn run(
        self,
        source: Input,
        actions: mpsc::Receiver<Action>,
        device: Option<String>,
    ) -> Result<()> {
        run_with_backend(
            self,
            source,
            actions,
            device,
            PreparedHal::open,
            |prepared, frame_samples, sink| {
                timing!(
                    "device_opened backend=hal rate={}",
                    prepared.format().rate.hz()
                );
                prepared.start(frame_samples, sink)
            },
            crate::capture_recorder_id_for_target,
            Recorder::open,
        )
    }
}

#[cfg(test)]
fn run_with(
    job: Capture,
    source: Input,
    actions: mpsc::Receiver<Action>,
    device: Option<String>,
    open: impl FnMut(RecorderConfig) -> Result<Recorder<CaptureSink>, handy_recorder::Error>,
) -> Result<()> {
    run_with_backend(
        job,
        source,
        actions,
        device,
        |_| Err::<PreparedHal, _>(HalOpenError::Fallback("test-backend".into())),
        |_, _, sink| {
            Err(Box::new(HalStartError {
                sink,
                reason: "test-backend".into(),
            }))
        },
        |d| d.map(str::to_owned),
        open,
    )
}

#[allow(clippy::too_many_arguments)]
fn run_with_backend<P>(
    job: Capture,
    source: Input,
    actions: mpsc::Receiver<Action>,
    device: Option<String>,
    open_hal: impl FnMut(Option<&str>) -> Result<P, HalOpenError>,
    start_hal: impl FnMut(P, usize, CaptureSink) -> Result<HalRecorder, Box<HalStartError>>,
    resolve_handy_device: impl FnOnce(Option<&str>) -> Option<String>,
    open_handy: impl FnMut(RecorderConfig) -> Result<Recorder<CaptureSink>, handy_recorder::Error>,
) -> Result<()> {
    let Capture {
        engine,
        mark,
        vad,
        vad_pool,
        default_language,
        preview,
        notify,
    } = job;
    let (stream, mut pending, mut incremental) = match preview {
        ActivePreview::Native(handle, rx) => (Some(Arc::new(handle)), Some(rx), None),
        ActivePreview::Incremental => (
            None,
            None,
            Some(Arc::new(std::sync::Mutex::new(Some(
                QwenLiveStream::start(
                    Arc::clone(&engine),
                    mark,
                    run_options(default_language),
                    notify.clone(),
                ),
            )))),
        ),
        ActivePreview::None => (None, None, None),
    };
    let native_streaming = stream.is_some();
    let start = Instant::now();
    let vad = acquire_vad(&vad_pool, || detector(&vad))?;
    timing!("vad_session_ready");
    let n = vad.frame_samples();
    let saw_speech = Arc::new(AtomicBool::new(false));
    let saw_speech_audio = saw_speech.clone();
    let saw_speech_meter = saw_speech.clone();

    // Native streaming models (Nemotron) use the longer streaming hangover tail;
    // Qwen incremental preview keeps the offline VAD profile so final samples
    // match Qwen batch recognition identically.
    let policy = if native_streaming {
        VadPolicy::Streaming
    } else {
        VadPolicy::Offline
    };
    let feed_native = stream.clone();
    let feed_incremental = incremental.clone();
    let meter = notify.clone();
    let (ready, rx) = mpsc::channel();
    let on_ready = notify.clone();
    let mut sink = CaptureSink::new(
        vad,
        policy,
        Arc::new(move |levels| {
            let rms = crate::microphone::spectrum_meter_level(&levels);
            if rms > 0.045 {
                saw_speech_meter.store(true, Ordering::Relaxed);
            }
            meter(Event::Meter(rms));
        }),
        Arc::new(move |audio| {
            if !audio.is_empty() {
                saw_speech_audio.store(true, Ordering::Relaxed);
            }
            if let Some(s) = &feed_native {
                s.feed(audio.to_vec());
            } else if let Some(q) = &feed_incremental {
                if let Some(live) = q.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                    live.feed(audio);
                }
            }
        }),
        move || {
            let at = Instant::now();
            if source == Input::Demo || at.duration_since(start) < STARTUP_LIMIT {
                let _ = ready.send(at);
                on_ready(Event::Ready);
            }
        },
    );

    let mut cancelled = false;
    let mut duration_capped = false;
    let mut silent_exit = false;

    if source == Input::Demo {
        let mut reader = hound::WavReader::open(resources_dir().join("sample.wav"))
            .context("Bundled sample.wav missing")?;
        ensure!(reader.spec().sample_rate == 16000 && reader.spec().channels == 1);
        let samples = reader
            .samples::<i16>()
            .map(|s| Ok(s? as f32 / 32768.0))
            .collect::<Result<Vec<_>>>()?;
        for (i, p) in samples.chunks(n).enumerate() {
            let end = start + Duration::from_secs_f64((i * n + p.len()) as f64 / 16000.0);
            match actions.recv_timeout(end.saturating_duration_since(Instant::now())) {
                Ok(Action::Stop) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                _ => {
                    cancelled = true;
                    break;
                }
            }
            let mut frame = vec![0.0; n];
            frame[..p.len()].copy_from_slice(p);
            sink.process_chunk(AudioChunk {
                samples: &frame,
                sample_rate: 16000,
                channels: 1,
                valid_frames: p.len(),
            });
        }
    } else {
        let Some(recorder) = start_microphone_with_hal(
            n,
            sink,
            &actions,
            &notify,
            device,
            Some(&vad_pool),
            open_hal,
            start_hal,
            resolve_handy_device,
            open_handy,
        )?
        else {
            return Ok(());
        };
        let mut ready_at: Option<Instant> = None;
        let mut warned_50s = false;
        loop {
            if let Some(reply) = &pending {
                match reply.try_recv() {
                    Ok(result) => {
                        result?;
                        pending = None;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => bail!("Stream worker disconnected"),
                    Err(mpsc::TryRecvError::Empty) => {}
                }
            }
            if ready_at.is_none() {
                ready_at = rx.try_recv().ok();
            }
            if recorder.is_device_lost() {
                break;
            }
            if ready_at.is_none() && start.elapsed() >= STARTUP_LIMIT {
                // stop() requests another block. A timed-out input must never
                // advertise readiness or feed a late boundary block.
                recorder.cancel(Some(&vad_pool));
                bail!("Microphone not ready within 4 seconds");
            }
            if let Some(t_ready) = ready_at {
                // M64: exit quietly after 5 s of initial silence without creating a failed draft
                if !saw_speech.load(Ordering::Relaxed) && t_ready.elapsed() >= INITIAL_SILENCE_LIMIT
                {
                    silent_exit = true;
                    break;
                }
                // M65: warn at 50 s, stop as draft-only at 60 s
                if !warned_50s && t_ready.elapsed() >= DURATION_WARNING_AT {
                    warned_50s = true;
                    notify(Event::DurationWarning);
                }
                if t_ready.elapsed() >= MAX_RECORDING_DURATION {
                    duration_capped = true;
                    notify(Event::DurationCapped);
                    break;
                }
            }
            match actions.recv_timeout(Duration::from_millis(20)) {
                Ok(Action::Stop) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                _ => {
                    cancelled = true;
                    break;
                }
            }
        }
        // Recheck the signal in case it raced the last control wait.
        // stop() requests another device block. If nothing had arrived by
        // release, close instead of accepting the first block after release.
        if cancelled || (!recorder.is_device_lost() && ready_at.is_none() && rx.try_recv().is_err())
        {
            cancel_incremental_preview(&mut incremental);
            recorder.cancel(Some(&vad_pool));
            notify(if cancelled {
                Event::Cancelled
            } else {
                Event::NotReady
            });
            return Ok(());
        }
        let stopped = recorder.stop()?;
        timing!("capture_stop dropped_frames={}", stopped.dropped_frames);
        if stopped.device_lost {
            release_vad(&vad_pool, stopped.sink.into_vad());
            bail!("Microphone disconnected");
        }
        if !stopped.complete {
            release_vad(&vad_pool, stopped.sink.into_vad());
            bail!("Incomplete audio capture");
        }
        sink = stopped.sink;
    }

    let captured = sink.finish();
    release_vad(&vad_pool, captured.vad);
    if cancelled {
        cancel_incremental_preview(&mut incremental);
        notify(Event::Cancelled);
        return Ok(());
    }
    if silent_exit {
        cancel_incremental_preview(&mut incremental);
        notify(Event::SilentExit);
        return Ok(());
    }

    notify(Event::Finishing);
    eprintln!(
        "chimein: source={source:?} kept_samples={} elapsed_ms={} capped={duration_capped}",
        captured.samples.len(),
        start.elapsed().as_millis()
    );
    if captured.input_silent || captured.samples.is_empty() {
        cancel_incremental_preview(&mut incremental);
        notify(Event::SilentExit);
        return Ok(());
    }

    if let Some(reply) = pending {
        reply.recv()??;
    }
    let text = if let Some(stream) = stream {
        let out = Arc::into_inner(stream)
            .context("Audio still streaming")?
            .finalize(false)?
            .context("Lost stream")?;
        out.text.display()
    } else {
        let reused = incremental
            .take()
            .and_then(|q| q.lock().unwrap_or_else(|e| e.into_inner()).take())
            .and_then(|mut live| live.stop_and_take_reusable(captured.samples.len()));
        match reused {
            Some(text) => text,
            None => {
                engine
                    .transcribe_since(mark, captured.samples, run_options(default_language))?
                    .text
            }
        }
    };
    timing!("asr_final");
    if text.trim().is_empty() {
        notify(Event::SilentExit);
        return Ok(());
    }
    notify(Event::Done {
        text,
        draft_only: duration_capped,
    });
    Ok(())
}

/// CLI `--check-catalog`: verifies byte size & SHA-256 of pinned catalog models on disk.
pub fn check_catalog() -> Result<()> {
    let reg = ModelRegistry::default_macos()?;
    for desc in reg.list_catalog() {
        let st = reg.status(desc.id, true)?;
        match st {
            ModelStatus::Ready { path, origin } => {
                let tag = match origin {
                    ModelOrigin::Managed => "managed",
                    ModelOrigin::SharedCache => "shared-hf-cache",
                };
                println!(
                    "OK   {:<28} {:>7}  [{tag}]  {} (SHA-256 verified)",
                    desc.id,
                    desc.formatted_size(),
                    path.display()
                );
            }
            ModelStatus::NotInstalled { required_bytes } => {
                println!(
                    "MISS {:<28} {:>7}  not installed ({required_bytes} bytes)",
                    desc.id,
                    desc.formatted_size()
                );
            }
            ModelStatus::Corrupted { path, reason } => {
                println!("FAIL {:<28} {} ({reason})", desc.id, path.display());
            }
        }
    }
    Ok(())
}

/// CLI `--probe` (Nemotron streaming) / `--probe --batch` (Qwen3-ASR 0.6B batch)
/// or `--probe --model <id> [--wav <path>]`.
pub fn probe() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let explicit_model = args
        .windows(2)
        .find(|w| w[0] == "--model")
        .map(|w| w[1].clone());
    let wav_path = args
        .windows(2)
        .find(|w| w[0] == "--wav")
        .map(|w| PathBuf::from(&w[1]));
    let batch = args.iter().any(|s| s == "--batch");
    let model_id = explicit_model.unwrap_or_else(|| {
        if batch {
            QWEN_MODEL_ID.to_owned()
        } else {
            NEMOTRON_MODEL_ID.to_owned()
        }
    });
    let loaded = load_model(&model_id)?;
    if let Some(wav) = wav_path {
        let mut reader = hound::WavReader::open(&wav)
            .with_context(|| format!("Failed to open WAV: {}", wav.display()))?;
        ensure!(
            reader.spec().sample_rate == 16000 && reader.spec().channels == 1,
            "Expected 16 kHz mono WAV"
        );
        let samples = reader
            .samples::<i16>()
            .map(|s| Ok(s? as f32 / 32768.0))
            .collect::<Result<Vec<_>>>()?;
        let t = Instant::now();
        let text = if loaded.capabilities.native_streaming {
            let stream = loaded.supervisor.start_stream(
                run_options(loaded.default_language),
                Default::default(),
                |_| {},
            )?;
            for chunk in samples.chunks(512) {
                stream.feed(chunk.to_vec());
            }
            stream
                .finalize(false)?
                .context("Lost stream")?
                .text
                .display()
        } else {
            loaded
                .supervisor
                .transcribe(samples, run_options(loaded.default_language))?
                .text
        };
        println!("{}ms Done {{ text: {text:?} }}", t.elapsed().as_millis());
        return Ok(());
    }
    let (tx, rx) = mpsc::channel();
    let t = Instant::now();
    let force_live = args.iter().any(|s| s == "--live");
    if args.iter().any(|s| s == "--cancel") {
        tx.send(Action::Cancel)?;
    }
    let streaming = if force_live {
        loaded.capabilities.supports_live_preview()
    } else {
        loaded.capabilities.native_streaming
    };
    Capture::prepare(
        &loaded,
        streaming,
        Arc::new(move |ev| {
            if !matches!(ev, Event::Meter(_)) {
                println!("{}ms {ev:?}", t.elapsed().as_millis());
            }
        }),
    )?
    .run(Input::Demo, rx, None)
}

fn cancel_incremental_preview(
    incremental: &mut Option<Arc<std::sync::Mutex<Option<QwenLiveStream>>>>,
) {
    if let Some(q) = incremental.take() {
        if let Some(mut live) = q.lock().unwrap_or_else(|e| e.into_inner()).take() {
            live.cancel();
            live.reap();
        }
    }
}

fn preview_leaked_after_terminal(events: &[Event]) -> bool {
    let mut terminal = false;
    for ev in events {
        if matches!(ev, Event::Cancelled | Event::Done { .. }) {
            terminal = true;
        } else if terminal && matches!(ev, Event::Preview(_, _)) {
            return true;
        }
    }
    false
}

/// CLI `--cycles [--model <id>]`: 20 alternating cancel / finish streaming rounds (M68, M92).
pub fn cycles() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let model_id = args
        .windows(2)
        .find(|w| w[0] == "--model")
        .map(|w| w[1].as_str())
        .unwrap_or(NEMOTRON_MODEL_ID);
    let loaded = load_model(model_id)?;
    ensure!(
        loaded.capabilities.supports_live_preview(),
        "Model {model_id} does not support live preview"
    );
    for round in 0..20 {
        let cancel = round % 2 == 0;
        let (tx, rx) = mpsc::channel();
        let (record, events) = mpsc::channel();
        let start = Instant::now();
        // C006 exercises cancellation and completion *during* playback.
        // C005 separately cancels before the first frame.
        let (ready, first) = mpsc::channel::<Instant>();
        let driver = std::thread::spawn(move || -> Result<Duration> {
            let at = first
                .recv_timeout(STARTUP_LIMIT.saturating_sub(start.elapsed()))
                .context("Cycle ended or timed out before the first frame")?;
            let latency = at.duration_since(start);
            ensure!(latency < STARTUP_LIMIT, "Cycle first frame timed out");
            std::thread::sleep(Duration::from_millis(if cancel { 360 } else { 1600 }));
            tx.send(if cancel { Action::Cancel } else { Action::Stop })?;
            Ok(latency)
        });
        Capture::prepare(
            &loaded,
            true,
            Arc::new(move |ev| {
                if matches!(ev, Event::Ready) {
                    let _ = ready.send(Instant::now());
                }
                let _ = record.send(ev);
            }),
        )?
        .run(Input::Demo, rx, None)?;
        let ready_after = driver.join().unwrap()?;
        let events = events.try_iter().collect::<Vec<_>>();
        let count =
            |predicate: fn(&Event) -> bool| events.iter().filter(|ev| predicate(ev)).count();
        let done = count(|ev| matches!(ev, Event::Done { text, .. } if !text.is_empty()));
        let aborted = count(|ev| matches!(ev, Event::Cancelled));
        let previews = count(|ev| matches!(ev, Event::Preview(_, _)));
        ensure!(done == usize::from(!cancel) && aborted == usize::from(cancel));
        ensure!(count(|ev| matches!(ev, Event::Ready)) == 1);
        ensure!(
            !preview_leaked_after_terminal(&events),
            "late preview leaked after cancel or finish"
        );
        println!(
            "round={:>2} cancelled={aborted} done={done} previews={previews} elapsed_ms={} ready_ms={}",
            round + 1,
            start.elapsed().as_millis(),
            ready_after.as_millis()
        );
    }
    Ok(())
}
