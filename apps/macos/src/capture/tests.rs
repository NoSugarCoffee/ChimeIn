use super::*;
use handy_recorder::testing::{FakeError, FakeMic};

const N: usize = 512;

struct Pulse;
impl VoiceActivityDetector for Pulse {
    fn frame_samples(&self) -> usize {
        N
    }
    fn push_frame<'a>(&'a mut self, frame: &'a [f32]) -> Result<VadFrame<'a>> {
        Ok(if frame.iter().any(|x| x.abs() > 0.1) {
            VadFrame::Speech(frame)
        } else {
            VadFrame::Noise
        })
    }
}

fn test_sink(policy: VadPolicy, feed: AudioFrameCallback) -> CaptureSink {
    let detector = SmoothedVad::new(
        Box::new(Pulse),
        frames_for_duration_ms(VAD_PREFILL_MS, N),
        15,
        frames_for_duration_ms(VAD_ONSET_MS, N),
    );
    CaptureSink::new(
        CaptureVad::new(Box::new(detector), 15, 52),
        policy,
        Arc::new(|_| {}),
        feed,
        || {},
    )
}

#[test]
fn cancelled_before_open_never_touches_the_device() {
    let (tx, actions) = mpsc::channel();
    tx.send(Action::Cancel).unwrap();
    let mut opened = false;
    let (event, events) = mpsc::channel();
    let notify: Notify = Arc::new(move |ev| event.send(ev).unwrap());
    let recorder = start_microphone(
        N,
        test_sink(VadPolicy::Offline, Arc::new(|_| {})),
        &actions,
        &notify,
        None,
        None,
        |config| {
            opened = true;
            FakeMic::new(48000, 1).open(config, None, Duration::from_secs(2))
        },
    )
    .unwrap();
    assert!(!opened, "cancelled session still opened the microphone");
    assert!(recorder.is_none());
    assert!(matches!(events.try_recv(), Ok(Event::Cancelled)));
}

#[test]
fn missing_selected_device_opens_the_system_default() {
    let (_controller, actions) = mpsc::channel();
    let (event, events) = mpsc::channel();
    let notify: Notify = Arc::new(move |ev| {
        let _ = event.send(ev);
    });
    let mic = FakeMic::new(48000, 1);
    let mut opened = Vec::new();
    let recorder = start_microphone(
        N,
        test_sink(VadPolicy::Offline, Arc::new(|_| {})),
        &actions,
        &notify,
        Some("coreaudio:gone".into()),
        None,
        |config| {
            opened.push(config.device.clone());
            if config.device.as_deref() == Some("coreaudio:gone") {
                mic.fail_next_open(FakeError::DeviceNotAvailable);
            }
            mic.open(config, None, Duration::from_secs(2))
        },
    )
    .unwrap();
    assert_eq!(
        opened,
        [Some("coreaudio:gone".into()), None],
        "stale device id should fall back to the system default"
    );
    assert!(recorder.is_some());
    assert!(mic.is_streaming());
    assert!(matches!(events.try_recv(), Ok(Event::Opened(id)) if id == "fake:mic"));
    drop(recorder);
}

#[test]
fn selected_device_permission_error_does_not_fall_back() {
    let (_controller, actions) = mpsc::channel();
    let notify: Notify = Arc::new(|_| {});
    let mic = FakeMic::new(48000, 1);
    let mut opened = Vec::new();
    let result = start_microphone(
        N,
        test_sink(VadPolicy::Offline, Arc::new(|_| {})),
        &actions,
        &notify,
        Some("fake:mic".into()),
        None,
        |config| {
            opened.push(config.device.clone());
            mic.fail_next_open(FakeError::PermissionDenied);
            mic.open(config, None, Duration::from_secs(2))
        },
    );
    assert!(result.is_err(), "permission failure opened another device");
    assert_eq!(opened, [Some("fake:mic".into())]);
    assert!(!mic.is_streaming());
}

#[test]
fn release_during_open_closes_without_starting_or_recognizing() {
    let (tx, actions) = mpsc::channel();
    let mic = FakeMic::new(48000, 1);
    let (event, events) = mpsc::channel();
    let notify: Notify = Arc::new(move |ev| event.send(ev).unwrap());
    let recorder = start_microphone(
        N,
        test_sink(
            VadPolicy::Streaming,
            Arc::new(|_| panic!("unexpected feed")),
        ),
        &actions,
        &notify,
        None,
        None,
        |config| {
            let recorder = mic.open(config, None, Duration::from_secs(2))?;
            tx.send(Action::Stop).unwrap();
            Ok(recorder)
        },
    )
    .unwrap();
    assert!(recorder.is_none(), "released session still started capture");
    assert!(!mic.is_streaming());
    assert!(matches!(events.try_recv(), Ok(Event::NotReady)));
}

// Keep the model independent of this test. A quiet, 64 ms marker precedes
// the detector's first strong frame by 160 ms. Push stereo before downmix,
// resampling, framing and smoothing, including a marker at sample zero.
#[test]
fn first_quiet_marker_survives_recorder_and_both_vad_policies() {
    for policy in [VadPolicy::Offline, VadPolicy::Streaming] {
        for delay in [0, 50, 100, 250, 500] {
            let mic = FakeMic::new(48_000, 2);
            let (feed, chunks) = mpsc::channel();
            let sink = test_sink(
                policy,
                Arc::new(move |pcm| feed.send(pcm.to_vec()).unwrap()),
            );
            let (_controller, actions) = mpsc::channel();
            let notify: Notify = Arc::new(|_| {});
            let recorder = start_microphone(N, sink, &actions, &notify, None, None, |config| {
                mic.open(config, None, Duration::from_secs(2))
            })
            .unwrap()
            .unwrap();
            let mut stereo = vec![0.0; delay * 96];
            stereo.extend(vec![0.025; 64 * 96]);
            stereo.extend(vec![0.0; 96 * 96]);
            stereo.extend(vec![0.4; 160 * 96]);
            for block in stereo.chunks(960) {
                assert!(mic.push(block));
            }
            let stopped = std::thread::scope(|scope| {
                let stop = scope.spawn(|| recorder.stop().unwrap());
                while !stop.is_finished() {
                    mic.push(&[0.0; 96]);
                    std::thread::sleep(Duration::from_millis(1));
                }
                stop.join().unwrap()
            });
            assert!(stopped.is_complete(), "{:?}", stopped.end_reason);
            let samples = stopped.sink.finish().samples;
            let fed = chunks.try_iter().flatten().collect::<Vec<_>>();
            assert_eq!(fed.len(), samples.len());
            assert!(fed == samples);
            let marker = samples.iter().position(|x| *x > 0.012).unwrap();
            let voice = samples.iter().position(|x| *x > 0.2).unwrap();
            let retained = samples[marker..voice]
                .iter()
                .filter(|x| **x > 0.012)
                .count();
            println!("{policy:?} delay_ms={delay} marker={marker} voice={voice} retained={retained} dropped={}", stopped.dropped_frames);
            assert!(retained.abs_diff(1024) <= 8);
            assert!((voice - marker).abs_diff(2560) <= 2);
        }
    }
}

// Requires only the packaged synthetic sample, the local models, and
// HANDY_TRANSCRIBE_WORKER_EXE. No OS device or target editor is opened.
#[test]
#[ignore]
fn compare_synthetic_first_words() -> Result<()> {
    let sample = crate::audio_toolkit::read_wav_samples(resources_dir().join("sample.wav"))?;
    let onset = sample.iter().position(|x| x.abs() > 0.01).unwrap();
    let speech = &sample[onset..];
    for id in [QWEN_MODEL_ID, NEMOTRON_MODEL_ID] {
        let before = Instant::now();
        let loaded = load_model(id)?;
        let live = loaded.capabilities.native_streaming;
        println!(
            "model={id} load_ms={} trimmed={onset}",
            before.elapsed().as_millis()
        );
        let mut trials = Vec::new();
        for (delay, kind) in [
            (0, "first"),
            (0, "second"),
            (0, "after_idle"),
            (50, "short"),
            (100, "quiet"),
            (250, "mixed"),
            (500, "mixed"),
        ] {
            if kind == "after_idle" {
                std::thread::sleep(Duration::from_secs(60));
            }
            let mut pcm = vec![0.0; 16 * delay];
            pcm.extend_from_slice(if kind == "short" {
                &speech[..16000]
            } else {
                speech
            });
            if kind == "quiet" {
                for x in &mut pcm[16 * delay..16 * delay + 4800] {
                    *x *= 0.04;
                }
            }
            let (tx, rx) = mpsc::channel();
            let (send, events) = mpsc::channel();
            let start = Instant::now();
            let job = Capture::prepare(
                &loaded,
                live,
                Arc::new(move |e| {
                    let _ = send.send((start.elapsed(), e));
                }),
            )?;
            let mic = FakeMic::new(16_000, 1);
            std::thread::scope(|scope| {
                run_with(job, Input::Microphone, rx, None, |config| {
                    let recorder = mic.open(config, None, Duration::from_secs(2))?;
                    scope.spawn(|| {
                        // Callback wall time is accelerated. All onset offsets
                        // are in sample time relative to the first input block.
                        std::thread::sleep(Duration::from_millis(10));
                        for chunk in pcm.chunks(N) {
                            assert!(mic.push(chunk));
                            std::thread::sleep(Duration::from_millis(2));
                        }
                        tx.send(Action::Stop).unwrap();
                        while mic.push(&[0.0; 16]) {
                            std::thread::sleep(Duration::from_millis(1));
                        }
                    });
                    Ok(recorder)
                })
            })?;
            let events: Vec<_> = events.try_iter().collect();
            assert_eq!(
                events
                    .iter()
                    .filter(|(_, e)| matches!(e, Event::Ready))
                    .count(),
                1
            );
            let (elapsed, text) = events
                .iter()
                .find_map(|(t, e)| {
                    if let Event::Done { text, .. } = e {
                        Some((*t, text.as_str()))
                    } else {
                        None
                    }
                })
                .expect("synthetic speech produced no final");
            trials.push((delay, kind, pcm, elapsed, text.to_owned()));
        }
        // No callbacks at all. A release must not request a boundary block,
        // claim silence or acquire audio from the next attempt.
        let (stop, actions) = mpsc::channel();
        let (send, events) = mpsc::channel();
        let job = Capture::prepare(
            &loaded,
            live,
            Arc::new(move |ev| {
                let _ = send.send(ev);
            }),
        )?;
        let silent = FakeMic::new(16_000, 1);
        std::thread::scope(|scope| {
            run_with(job, Input::Microphone, actions, None, |config| {
                let recorder = silent.open(config, None, Duration::from_secs(2))?;
                scope.spawn(|| {
                    std::thread::sleep(Duration::from_millis(30));
                    stop.send(Action::Stop).unwrap();
                });
                Ok(recorder)
            })
        })?;
        assert!(!silent.is_streaming());
        assert!(matches!(
            events
                .try_iter()
                .filter(|e| !matches!(e, Event::Opened(_)))
                .collect::<Vec<_>>()
                .as_slice(),
            [Event::NotReady]
        ));

        // Run references after all captures to keep the first two consecutive.
        for (delay, kind, pcm, elapsed, text) in trials {
            let direct = if live {
                let stream = loaded.supervisor.start_stream(
                    Default::default(),
                    Default::default(),
                    |_| {},
                )?;
                for chunk in pcm.chunks(N) {
                    stream.feed(chunk.to_vec());
                }
                stream.finalize(false)?.unwrap().text.display()
            } else {
                loaded.supervisor.transcribe(pcm, Default::default())?.text
            };
            println!(
                "delay_ms={delay} kind={kind} elapsed_ms={} direct={direct:?} captured={text:?}",
                elapsed.as_millis()
            );
            assert!(direct.starts_with("今天"), "reference lost the first word");
            assert!(text.starts_with("今天"), "capture lost the first word");
        }
    }
    Ok(())
}

// These device fault controls need only the bundled Silero weights. Any
// unexpected finalization would fail because there is no loaded ASR worker.
#[test]
#[ignore]
fn fake_device_startup_distinguishes_cancel_timeout_and_overrun() -> Result<()> {
    let vad = SileroVad::load(resources_dir().join("silero.gguf"))?;
    for case in ["cancel", "overrun", "timeout"] {
        let mic = FakeMic::new(16_000, 1);
        let engine = Arc::new(EngineSupervisor::new(false));
        let (tx, actions) = mpsc::channel();
        let (send, events) = mpsc::channel();
        let job = Capture {
            mark: engine.cancel_mark(),
            engine,
            vad: vad.clone(),
            vad_pool: Arc::new(Mutex::new(None)),
            default_language: None,
            preview: ActivePreview::None,
            notify: Arc::new(move |ev| {
                let _ = send.send(ev);
            }),
        };
        let start = Instant::now();
        let result = std::thread::scope(|scope| {
            run_with(job, Input::Microphone, actions, None, |config| {
                let recorder = mic.open(config, None, Duration::from_secs(2))?;
                scope.spawn(|| {
                    match case {
                        "cancel" => {
                            std::thread::sleep(Duration::from_millis(360));
                            tx.send(Action::Cancel).unwrap();
                        }
                        "overrun" => {
                            std::thread::sleep(Duration::from_millis(30));
                            // One callback larger than the two-second recorder ring.
                            assert!(mic.push(&[0.0; 48_000]));
                            std::thread::sleep(Duration::from_millis(40));
                            tx.send(Action::Stop).unwrap();
                            for _ in 0..100 {
                                if !mic.push(&[0.0; 16]) {
                                    break;
                                }
                                std::thread::sleep(Duration::from_millis(2));
                            }
                        }
                        _ => {
                            // A late callback must never turn a timeout into Ready.
                            std::thread::sleep(Duration::from_millis(4150));
                            mic.push(&[0.0; N]);
                        }
                    }
                });
                Ok(recorder)
            })
        });
        let events: Vec<_> = events
            .try_iter()
            .filter(|e| !matches!(e, Event::Meter(_) | Event::Opened(_)))
            .collect();
        println!(
            "case={case} elapsed_ms={} result={result:?} events={events:?}",
            start.elapsed().as_millis()
        );
        assert!(!mic.is_streaming());
        match case {
            "cancel" => {
                result?;
                assert!(matches!(events.as_slice(), [Event::Cancelled]));
            }
            "overrun" => {
                assert!(result
                    .unwrap_err()
                    .to_string()
                    .contains("Incomplete audio capture"));
                assert!(matches!(events.as_slice(), [Event::Ready]));
            }
            _ => {
                assert!(result
                    .unwrap_err()
                    .to_string()
                    .contains("not ready within 4 seconds"));
                assert!(events.is_empty());
            }
        }
    }
    Ok(())
}

#[test]
fn vad_pool_reuses_detector_across_sessions_and_reclaims_on_early_cancel() {
    use std::sync::atomic::AtomicUsize;

    let created = Arc::new(AtomicUsize::new(0));
    let make = || {
        created.fetch_add(1, Ordering::SeqCst);
        let detector = SmoothedVad::new(
            Box::new(Pulse),
            frames_for_duration_ms(VAD_PREFILL_MS, N),
            15,
            frames_for_duration_ms(VAD_ONSET_MS, N),
        );
        Ok(CaptureVad::new(Box::new(detector), 15, 52))
    };

    let pool = Mutex::new(None);
    // First session creates one detector and returns it to the pool.
    let first = acquire_vad(&pool, make).unwrap();
    assert_eq!(created.load(Ordering::SeqCst), 1);
    release_vad(&pool, first);

    // Second session reuses the pooled detector without creating a new one.
    let second = acquire_vad(&pool, make).unwrap();
    assert_eq!(created.load(Ordering::SeqCst), 1);

    // Early cancel before microphone open reclaims the detector into the pool.
    let (tx, actions) = mpsc::channel();
    tx.send(Action::Cancel).unwrap();
    let sink = CaptureSink::new(
        second,
        VadPolicy::Offline,
        Arc::new(|_| {}),
        Arc::new(|_| {}),
        || {},
    );
    let notify: Notify = Arc::new(|_| {});
    let rec = start_microphone(N, sink, &actions, &notify, None, Some(&pool), |config| {
        FakeMic::new(48_000, 1).open(config, None, Duration::from_secs(2))
    })
    .unwrap();
    assert!(rec.is_none());

    // Third session still reuses the reclaimed detector.
    let _third = acquire_vad(&pool, make).unwrap();
    assert_eq!(created.load(Ordering::SeqCst), 1);
}

#[test]
fn hal_fallback_and_start_error_preserve_sink_and_use_handy_recorder() {
    let (_controller, actions) = mpsc::channel();
    let (event_tx, events) = mpsc::channel();
    let notify: Notify = Arc::new(move |ev| {
        let _ = event_tx.send(ev);
    });
    let pool = Mutex::new(None);
    let mic = FakeMic::new(48_000, 1);
    let mut handy_opened = 0usize;

    // 1. Unsupported format from HAL transparently falls back to handy-recorder.
    let rec = start_microphone_with_hal(
        N,
        test_sink(VadPolicy::Offline, Arc::new(|_| {})),
        &actions,
        &notify,
        Some("fake:mic".into()),
        Some(&pool),
        |_| Err::<(), _>(HalOpenError::Fallback("44.1 kHz sample rate".into())),
        |_, _, sink| {
            Err(Box::new(HalStartError {
                sink,
                reason: "unreachable".into(),
            }))
        },
        |d| d.map(str::to_owned),
        |config| {
            handy_opened += 1;
            mic.open(config, None, Duration::from_secs(2))
        },
    )
    .unwrap();
    assert!(matches!(rec, Some(ActiveRecorder::Handy(_))));
    assert_eq!(handy_opened, 1);
    assert!(matches!(events.try_recv(), Ok(Event::Opened(id)) if id == "fake:mic"));
    drop(rec);

    // 2. HAL start failure recovers the exact CaptureSink and falls back cleanly.
    let mic2 = FakeMic::new(48_000, 1);
    let mut handy_opened2 = 0usize;
    let rec2 = start_microphone_with_hal(
        N,
        test_sink(VadPolicy::Offline, Arc::new(|_| {})),
        &actions,
        &notify,
        None,
        Some(&pool),
        |_| Ok(()),
        |_, _, sink| {
            Err(Box::new(HalStartError {
                sink,
                reason: "AudioDeviceStart failed (-50)".into(),
            }))
        },
        |d| d.map(str::to_owned),
        |config| {
            handy_opened2 += 1;
            mic2.open(config, None, Duration::from_secs(2))
        },
    )
    .unwrap();
    assert!(matches!(rec2, Some(ActiveRecorder::Handy(_))));
    assert_eq!(handy_opened2, 1);
    drop(rec2);

    // 3. HAL PermissionDenied fails closed without falling back to handy-recorder and reclaims VAD.
    let result = start_microphone_with_hal(
        N,
        test_sink(VadPolicy::Offline, Arc::new(|_| {})),
        &actions,
        &notify,
        Some("BuiltInMicrophoneDevice".into()),
        Some(&pool),
        |_| Err::<(), _>(HalOpenError::PermissionDenied),
        |_, _, sink| {
            Err(Box::new(HalStartError {
                sink,
                reason: "unreachable".into(),
            }))
        },
        |_| panic!("permission denied must never resolve handy device"),
        |_| panic!("permission denied must never fall back to handy-recorder"),
    );
    assert!(result.is_err());
    assert!(
        pool.lock().unwrap().is_some(),
        "VAD detector must be reclaimed on HAL permission denial"
    );

    // 4. Stale preferred device on HAL retries system default (None) on HAL before handy fallback.
    let mut hal_targets = Vec::new();
    let mic4 = FakeMic::new(48_000, 1);
    let rec4 = start_microphone_with_hal(
        N,
        test_sink(VadPolicy::Offline, Arc::new(|_| {})),
        &actions,
        &notify,
        Some("missing-usb-uid".into()),
        Some(&pool),
        |target| {
            hal_targets.push(target.map(str::to_owned));
            if target.is_some() {
                Err::<(), _>(HalOpenError::DeviceUnavailable)
            } else {
                Err(HalOpenError::Fallback("default fallback".into()))
            }
        },
        |_, _, sink| {
            Err(Box::new(HalStartError {
                sink,
                reason: "unreachable".into(),
            }))
        },
        |d| {
            assert_eq!(d, None, "fallback after stale UID must open system default");
            None
        },
        |config| mic4.open(config, None, Duration::from_secs(2)),
    )
    .unwrap();
    assert_eq!(hal_targets, vec![Some("missing-usb-uid".into()), None]);
    assert!(matches!(rec4, Some(ActiveRecorder::Handy(_))));
    drop(rec4);
}
