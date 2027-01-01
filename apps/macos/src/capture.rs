//! Audio capture, Silero VAD, isolated `transcribe.cpp` ASR adapters, and CLI probes.
//!
//! Enforces `docs/mac-v1-spec.md`:
//! - 5 s initial silence exit without creating a failed draft (`M64`)
//! - 50 s warning + 60 s hard cap routing strictly to draft-only recovery (`M65`)
//! - Pinned `ModelRegistry` resolution (managed or shared HF cache) with zero implicit download

use crate::audio_toolkit::{sink::*, vad::*};
use crate::engine_supervisor::{DeviceSelector, EngineSupervisor, LoadSpec};
use anyhow::{bail, ensure, Context, Result};
use chimein_core::{
    recognizer::{AsrCapabilities, Locality},
    registry::{ModelOrigin, ModelRegistry, ModelStatus, NEMOTRON_MODEL_ID, QWEN_MODEL_ID},
    session::{DURATION_WARNING_AT, INITIAL_SILENCE_LIMIT, MAX_RECORDING_DURATION},
};
use handy_recorder::{AudioChunk, Recorder, RecorderConfig, Sink};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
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
    Meter(f32),
    Preview(String, String),
    DurationWarning,
    DurationCapped,
    Finishing,
    Done { text: String, draft_only: bool },
    SilentExit,
    Cancelled,
    Failed(String),
}

pub struct LoadedEngine {
    pub model_id: String,
    pub supervisor: Arc<EngineSupervisor>,
    pub capabilities: AsrCapabilities,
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
    let status = registry.status(model_id, false)?;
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

    let engine = EngineSupervisor::new(true);
    let loaded = engine.load(LoadSpec {
        path,
        backend: Backend::Auto,
        device: DeviceSelector::Auto,
    })?;
    eprintln!(
        "chimein: loaded model={} variant={} backend={} streaming={}",
        model_id, loaded.variant, loaded.backend, loaded.capabilities.supports_streaming
    );

    let capabilities = AsrCapabilities {
        id: model_id.to_owned(),
        native_streaming: loaded.capabilities.supports_streaming,
        supports_hotwords: false,
        locality: Locality::Local,
    };

    Ok(LoadedEngine {
        model_id: model_id.to_owned(),
        supervisor: Arc::new(engine),
        capabilities,
    })
}

fn detector() -> Result<CaptureVad> {
    let raw = SileroVad::new(resources_dir().join("silero.gguf"), 0.3)?;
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

pub type Notify = Arc<dyn Fn(Event) + Sync + Send>;

pub fn run(
    engine: &EngineSupervisor,
    streaming: bool,
    source: Input,
    actions: mpsc::Receiver<Action>,
    notify: Notify,
) -> Result<()> {
    let mark = engine.cancel_mark();
    let vad = detector()?;
    let n = vad.frame_samples();
    let cb = notify.clone();
    let saw_speech = Arc::new(AtomicBool::new(false));
    let saw_speech_audio = saw_speech.clone();
    let saw_speech_meter = saw_speech.clone();

    let stream = if streaming {
        Some(Arc::new(engine.start_stream(
            Default::default(),
            Default::default(),
            move |p| {
                if let Some(t) = p.text {
                    cb(Event::Preview(t.committed, t.tentative))
                }
            },
        )?))
    } else {
        None
    };

    let policy = if streaming {
        VadPolicy::Streaming
    } else {
        VadPolicy::Offline
    };
    let feed = stream.clone();
    let meter = notify.clone();
    let (ready, rx) = mpsc::channel();
    let mut sink = CaptureSink::new(
        vad,
        policy,
        Arc::new(move |levels| {
            let power = levels.iter().map(|x| x * x).sum::<f32>() / levels.len().max(1) as f32;
            let rms = (power.sqrt() * 1.15).min(1.0);
            if rms > 0.045 {
                saw_speech_meter.store(true, Ordering::Relaxed);
            }
            meter(Event::Meter(rms));
        }),
        Arc::new(move |audio| {
            if !audio.is_empty() {
                saw_speech_audio.store(true, Ordering::Relaxed);
            }
            if let Some(s) = &feed {
                s.feed(audio.to_vec())
            }
        }),
        ready,
    );

    let start = Instant::now();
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
            if rx.try_recv().is_ok() {
                notify(Event::Ready);
            }
        }
    } else {
        let recorder = Recorder::open(RecorderConfig {
            frames_per_chunk: Some(n),
            ..RecorderConfig::speech()
        })?;
        recorder
            .start(sink)
            .map_err(|_| anyhow::anyhow!("Microphone unavailable"))?;
        let mut started = false;
        let mut ready_at: Option<Instant> = None;
        let mut warned_50s = false;
        loop {
            if !started && rx.try_recv().is_ok() {
                started = true;
                ready_at = Some(Instant::now());
                notify(Event::Ready);
            }
            if !started && start.elapsed() > Duration::from_secs(4) {
                let _ = recorder.stop();
                bail!("Microphone not ready within 4 seconds");
            }
            if let Some(t_ready) = ready_at {
                // M64: exit quietly after 5 s of initial silence without creating a failed draft
                if !saw_speech.load(Ordering::Relaxed)
                    && t_ready.elapsed() >= INITIAL_SILENCE_LIMIT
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
        let stopped = recorder.stop()?;
        ensure!(stopped.is_complete(), "Incomplete audio capture");
        sink = stopped.sink;
    }

    let captured = sink.finish();
    if cancelled {
        notify(Event::Cancelled);
        return Ok(());
    }
    if silent_exit {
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
        notify(Event::SilentExit);
        return Ok(());
    }

    let text = if let Some(stream) = stream {
        let out = Arc::into_inner(stream)
            .context("Audio still streaming")?
            .finalize(false)?
            .context("Lost stream")?;
        out.text.display()
    } else {
        engine
            .transcribe_since(mark, captured.samples, Default::default())?
            .text
    };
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

/// CLI `--check-catalog`: verifies byte size & SHA-256 of pinned Milestone 1 models on disk.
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
                    "OK   {:<28} {:>4} MB  [{tag}]  {} (SHA-256 verified)",
                    desc.id,
                    desc.decimal_mb(),
                    path.display()
                );
            }
            ModelStatus::NotInstalled { required_bytes } => {
                println!(
                    "MISS {:<28} {:>4} MB  not installed ({required_bytes} bytes)",
                    desc.id,
                    desc.decimal_mb()
                );
            }
            ModelStatus::Corrupted { path, reason } => {
                println!("FAIL {:<28} {} ({reason})", desc.id, path.display());
            }
        }
    }
    Ok(())
}

/// CLI `--probe` (Nemotron streaming) / `--probe --batch` (Qwen3-ASR 0.6B batch).
pub fn probe() -> Result<()> {
    let batch = std::env::args().any(|s| s == "--batch");
    let model_id = if batch {
        QWEN_MODEL_ID
    } else {
        NEMOTRON_MODEL_ID
    };
    let loaded = load_model(model_id)?;
    let (tx, rx) = mpsc::channel();
    let t = Instant::now();
    if std::env::args().any(|s| s == "--cancel") {
        tx.send(Action::Cancel)?;
    }
    run(
        &loaded.supervisor,
        loaded.capabilities.native_streaming,
        Input::Demo,
        rx,
        Arc::new(move |ev| {
            if !matches!(ev, Event::Meter(_)) {
                println!("{}ms {ev:?}", t.elapsed().as_millis());
            }
        }),
    )
}

/// CLI `--cycles`: 20 alternating cancel / finish streaming rounds (M68, M92).
pub fn cycles() -> Result<()> {
    let loaded = load_model(NEMOTRON_MODEL_ID)?;
    for round in 0..20 {
        let cancel = round % 2 == 0;
        let (tx, rx) = mpsc::channel();
        let (record, events) = mpsc::channel();
        let start = Instant::now();
        let driver = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(if cancel { 360 } else { 1600 }));
            tx.send(if cancel { Action::Cancel } else { Action::Stop })
        });
        run(
            &loaded.supervisor,
            true,
            Input::Demo,
            rx,
            Arc::new(move |ev| {
                let _ = record.send(ev);
            }),
        )?;
        driver.join().unwrap()?;
        let events = events.try_iter().collect::<Vec<_>>();
        let count =
            |predicate: fn(&Event) -> bool| events.iter().filter(|ev| predicate(ev)).count();
        let done = count(|ev| matches!(ev, Event::Done { text, .. } if !text.is_empty()));
        let aborted = count(|ev| matches!(ev, Event::Cancelled));
        ensure!(done == usize::from(!cancel) && aborted == usize::from(cancel));
        ensure!(count(|ev| matches!(ev, Event::Ready)) == 1);
        println!(
            "round={:>2} cancelled={aborted} done={done} elapsed_ms={}",
            round + 1,
            start.elapsed().as_millis()
        );
    }
    Ok(())
}
