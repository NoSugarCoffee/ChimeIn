//! Host-side warm session: standby keeps an audio session without storing PCM,
//! and capture starts only between keyboard Start and Stop/Cancel.

use crate::{
    app,
    audio::Audio,
    group,
    ipc::Bus,
    notify, recording,
    warm::{
        self, active_state, apply_command, inactive_state, inflight_request,
        launch_ticket_authorizes, parse_voice_session_url, refresh_heartbeat, should_release_idle,
        standby_captures_pcm, touch_activity, transcription_is_current, CommandEffect,
        RecordingState, WarmSessionState, DEFAULT_IDLE_TIMEOUT_SECS,
    },
};
use block2::RcBlock;
use dispatch2::DispatchQueue;
use objc2::runtime::{Bool, ProtocolObject};
use objc2_avf_audio::*;
use objc2_foundation::{
    NSDictionary, NSNotification, NSNotificationCenter, NSObjectProtocol, NSOperationQueue, NSURL,
};
use objc2_ui_kit::*;
use std::{
    cell::RefCell,
    ffi::c_void,
    ptr::NonNull,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
};
use uuid::Uuid;

static USER_ENABLED: AtomicBool = AtomicBool::new(false);
static CAPTURING: AtomicBool = AtomicBool::new(false);
static ENABLE_EPOCH: AtomicU64 = AtomicU64::new(0);
static PENDING_URL: Mutex<Option<String>> = Mutex::new(None);

thread_local! {
    static RUNTIME: RefCell<Option<Runtime>> = const { RefCell::new(None) };
    static LIFECYCLE: RefCell<Vec<objc2::rc::Retained<ProtocolObject<dyn NSObjectProtocol>>>> =
        const { RefCell::new(Vec::new()) };
}

struct Runtime {
    state: WarmSessionState,
    engine: Option<objc2::rc::Retained<AVAudioEngine>>,
    audio: Arc<Mutex<Audio>>,
    heartbeat: Option<objc2::rc::Retained<objc2_foundation::NSTimer>>,
}

pub fn start_runtime() {
    notify::observe_command(on_command_notification);
    observe_app_lifecycle();
    publish_inactive();
}

pub fn user_enabled() -> bool {
    USER_ENABLED.load(Ordering::Relaxed)
}

pub fn active() -> bool {
    RUNTIME.with_borrow(|slot| slot.as_ref().is_some_and(|runtime| runtime.state.active))
}

pub fn set_user_enabled(enabled: bool) {
    if enabled {
        request_permission_then_activate();
    } else {
        ENABLE_EPOCH.fetch_add(1, Ordering::SeqCst);
        deactivate();
    }
}

pub fn note_open_url(url: &str) {
    *PENDING_URL.lock().unwrap_or_else(|e| e.into_inner()) = Some(url.to_owned());
    DispatchQueue::main().exec_async(consume_launch_signals);
}

pub fn note_launch_options(options: NonNull<c_void>) {
    let dict = unsafe { options.cast::<NSDictionary>().as_ref() };
    if let Some(url) = url_from_launch_options(Some(dict)) {
        note_open_url(&url);
    } else {
        DispatchQueue::main().exec_async(consume_launch_signals);
    }
}

pub fn busy() -> bool {
    CAPTURING.load(Ordering::Relaxed)
        || RUNTIME.with_borrow(|runtime| {
            runtime.as_ref().is_some_and(|runtime| {
                matches!(
                    runtime.state.recording_state,
                    RecordingState::Listening | RecordingState::Transcribing
                )
            })
        })
}

/// Foreground takes share the microphone with warm standby.
pub fn yield_to_foreground() {
    if busy() {
        return;
    }
    if active() {
        deactivate();
    }
}

fn on_command_notification() {
    DispatchQueue::main().exec_async(handle_pending_command);
}

fn observe_app_lifecycle() {
    let center = NSNotificationCenter::defaultCenter();
    for name in [
        unsafe { UIApplicationDidBecomeActiveNotification },
        unsafe { UIApplicationDidFinishLaunchingNotification },
    ] {
        let block = RcBlock::new(move |_note: NonNull<NSNotification>| {
            consume_launch_signals();
        });
        let observer = unsafe {
            center.addObserverForName_object_queue_usingBlock(
                Some(name),
                None,
                Some(&NSOperationQueue::mainQueue()),
                &block,
            )
        };
        LIFECYCLE.with_borrow_mut(|observers| observers.push(observer));
    }
}

fn consume_launch_signals() {
    let url = PENDING_URL.lock().unwrap_or_else(|e| e.into_inner()).take();
    let url_request_id = match url.as_deref() {
        Some(url) => match parse_voice_session_url(url) {
            Ok(id) => Some(id),
            Err(_) => return,
        },
        None => None,
    };
    let Ok(root) = group::shared_root() else {
        return;
    };
    let Ok(bus) = Bus::open(&root) else {
        return;
    };
    let Ok(Some(ticket)) = bus.read_launch_ticket() else {
        return;
    };
    if !launch_ticket_authorizes(&ticket, url_request_id, warm::now_ms()) {
        return;
    }
    let _ = bus.take_launch_ticket();
    request_permission_then_activate();
}

fn request_permission_then_activate() {
    let epoch = ENABLE_EPOCH.fetch_add(1, Ordering::SeqCst) + 1;
    let response = RcBlock::new(move |granted: Bool| {
        DispatchQueue::main().exec_async(move || {
            if ENABLE_EPOCH.load(Ordering::SeqCst) != epoch {
                return;
            }
            if granted.as_bool() {
                activate();
            }
        });
    });
    unsafe {
        AVAudioApplication::requestRecordPermissionWithCompletionHandler(&response);
    }
}

fn activate() {
    if recording::busy_for_warm() {
        return;
    }
    let timeout = idle_timeout();
    let now = warm::now_ms();
    let started = RUNTIME.with_borrow_mut(|slot| {
        if slot.as_ref().is_some_and(|runtime| runtime.state.active) {
            if let Some(runtime) = slot.as_mut() {
                runtime.state = touch_activity(runtime.state.clone(), now);
                publish(&runtime.state);
            }
            return true;
        }
        let mut runtime = Runtime {
            state: active_state(now, timeout),
            engine: None,
            audio: Arc::new(Mutex::new(Audio::default())),
            heartbeat: None,
        };
        if start_standby(&mut runtime).is_none() {
            runtime.state.recording_state = RecordingState::Error;
            runtime.state.active = false;
            publish(&runtime.state);
            return false;
        }
        start_heartbeat(&mut runtime);
        publish(&runtime.state);
        *slot = Some(runtime);
        true
    });
    USER_ENABLED.store(started, Ordering::Relaxed);
}

fn deactivate() {
    CAPTURING.store(false, Ordering::Relaxed);
    let cancelled = RUNTIME.with_borrow_mut(|slot| {
        if let Some(mut runtime) = slot.take() {
            let cancelled = inflight_request(&runtime.state);
            if let Some(timer) = runtime.heartbeat.take() {
                timer.invalidate();
            }
            stop_engine(&mut runtime);
            runtime.state = inactive_state(warm::now_ms(), runtime.state.idle_timeout_secs);
            publish(&runtime.state);
            cancelled
        } else {
            publish_inactive();
            None
        }
    });
    if let Some(request_id) = cancelled {
        if let Ok(root) = group::shared_root() {
            if let Ok(bus) = Bus::open(&root) {
                let _ = bus.complete_voice(request_id, crate::ipc::VoiceStatus::Cancelled, None);
            }
        }
        notify::post_state();
    }
    USER_ENABLED.store(false, Ordering::Relaxed);
}

fn idle_timeout() -> u32 {
    group::shared_root()
        .ok()
        .and_then(|root| Bus::open(&root).ok())
        .and_then(|bus| bus.read_warm_settings().ok())
        .map(|settings| settings.idle_timeout_secs)
        .unwrap_or(DEFAULT_IDLE_TIMEOUT_SECS)
}

fn start_standby(runtime: &mut Runtime) -> Option<()> {
    unsafe {
        let session = AVAudioSession::sharedInstance();
        session
            .setCategory_mode_options_error(
                AVAudioSessionCategoryRecord?,
                AVAudioSessionModeDefault?,
                AVAudioSessionCategoryOptions::empty(),
            )
            .ok()?;
        if session.setActive_error(true).is_err() {
            abandon_standby_session(None);
            return None;
        }
        let engine = AVAudioEngine::new();
        let input = engine.inputNode();
        let format = input.outputFormatForBus(0);
        if format.channelCount() == 0
            || format.sampleRate() <= 0.
            || format.commonFormat() != AVAudioCommonFormat::PCMFormatFloat32
        {
            abandon_standby_session(None);
            return None;
        }
        let audio = runtime.audio.clone();
        let tap = RcBlock::new(
            move |pcm: NonNull<AVAudioPCMBuffer>, _time: NonNull<AVAudioTime>| {
                // Standby drops every buffer. PCM is copied only after Start.
                if standby_captures_pcm(CAPTURING.load(Ordering::Relaxed)) {
                    let _ = audio
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .append(pcm.as_ref());
                }
            },
        );
        input.installTapOnBus_bufferSize_format_block(0, 1024, None, RcBlock::as_ptr(&tap));
        if engine.startAndReturnError().is_err() {
            abandon_standby_session(Some(&engine));
            return None;
        }
        runtime.engine = Some(engine);
    }
    Some(())
}

fn abandon_standby_session(engine: Option<&AVAudioEngine>) {
    unsafe {
        if let Some(engine) = engine {
            engine.inputNode().removeTapOnBus(0);
            engine.stop();
        }
        let _ = AVAudioSession::sharedInstance().setActive_withOptions_error(
            false,
            AVAudioSessionSetActiveOptions::NotifyOthersOnDeactivation,
        );
    }
    CAPTURING.store(false, Ordering::Relaxed);
}

fn stop_engine(runtime: &mut Runtime) {
    unsafe {
        if let Some(engine) = runtime.engine.take() {
            engine.inputNode().removeTapOnBus(0);
            engine.stop();
        }
        let _ = AVAudioSession::sharedInstance().setActive_withOptions_error(
            false,
            AVAudioSessionSetActiveOptions::NotifyOthersOnDeactivation,
        );
    }
    CAPTURING.store(false, Ordering::Relaxed);
    runtime.audio = Arc::new(Mutex::new(Audio::default()));
}

fn start_heartbeat(runtime: &mut Runtime) {
    let block = RcBlock::new(move |_| heartbeat_tick());
    let timer = unsafe {
        objc2_foundation::NSTimer::scheduledTimerWithTimeInterval_repeats_block(2., true, &block)
    };
    runtime.heartbeat = Some(timer);
}

fn heartbeat_tick() {
    let now = warm::now_ms();
    RUNTIME.with_borrow_mut(|slot| {
        let Some(runtime) = slot.as_mut() else {
            return;
        };
        if should_release_idle(&runtime.state, now) {
            if let Some(timer) = runtime.heartbeat.take() {
                timer.invalidate();
            }
            stop_engine(runtime);
            runtime.state = inactive_state(now, runtime.state.idle_timeout_secs);
            publish(&runtime.state);
            USER_ENABLED.store(false, Ordering::Relaxed);
            *slot = None;
            return;
        }
        runtime.state = refresh_heartbeat(runtime.state.clone(), now);
        publish(&runtime.state);
    });
}

fn handle_pending_command() {
    let Ok(root) = group::shared_root() else {
        return;
    };
    let Ok(bus) = Bus::open(&root) else {
        return;
    };
    let Ok(commands) = bus.take_commands() else {
        return;
    };
    for envelope in commands {
        let now = warm::now_ms();
        if envelope.updated_at_ms > now || now - envelope.updated_at_ms > 5_000 {
            continue;
        }
        let effect = RUNTIME.with_borrow(|slot| {
            slot.as_ref()
                .map(|runtime| apply_command(&runtime.state, envelope.command, now))
                .unwrap_or(CommandEffect::Ignore)
        });
        match effect {
            CommandEffect::Ignore => (),
            CommandEffect::Start { request_id } => begin_capture(request_id),
            CommandEffect::Stop { request_id } => finish_capture(request_id, true),
            CommandEffect::Cancel { request_id } => finish_capture(request_id, false),
        }
    }
}

fn begin_capture(request_id: Uuid) {
    if recording::busy_for_warm() {
        set_recording_state(RecordingState::Error, Some(request_id));
        return;
    }
    RUNTIME.with_borrow_mut(|slot| {
        let Some(runtime) = slot.as_mut() else {
            return;
        };
        runtime.audio = Arc::new(Mutex::new(Audio::default()));
        CAPTURING.store(true, Ordering::Relaxed);
        runtime.state.recording_state = RecordingState::Listening;
        runtime.state.request_id = Some(request_id);
        runtime.state = touch_activity(runtime.state.clone(), warm::now_ms());
        publish(&runtime.state);
    });
    let expected = request_id;
    let _ = DispatchQueue::main().after(
        dispatch2::DispatchTime::try_from(std::time::Duration::from_millis(warm::MAX_UTTERANCE_MS))
            .unwrap_or(dispatch2::DispatchTime::NOW),
        move || {
            let still = CAPTURING.load(Ordering::Relaxed)
                && RUNTIME.with_borrow(|slot| {
                    slot.as_ref()
                        .is_some_and(|runtime| runtime.state.request_id == Some(expected))
                });
            if still {
                finish_capture(expected, true);
            }
        },
    );
}

fn finish_capture(request_id: Uuid, transcribe: bool) {
    let audio = RUNTIME.with_borrow_mut(|slot| {
        let runtime = slot.as_mut()?;
        if runtime.state.request_id != Some(request_id) {
            return None;
        }
        CAPTURING.store(false, Ordering::Relaxed);
        if transcribe {
            runtime.state.recording_state = RecordingState::Transcribing;
        } else {
            runtime.state.recording_state = RecordingState::Idle;
            runtime.state.request_id = None;
            runtime.state = touch_activity(runtime.state.clone(), warm::now_ms());
        }
        publish(&runtime.state);
        Some(runtime.audio.clone())
    });
    let Some(audio) = audio else {
        return;
    };
    if !transcribe {
        if let Ok(root) = group::shared_root() {
            if let Ok(bus) = Bus::open(&root) {
                let _ = bus.complete_voice(request_id, crate::ipc::VoiceStatus::Cancelled, None);
            }
        }
        notify::post_state();
        return;
    }
    std::thread::spawn(move || {
        let pcm = audio
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pcm()
            .unwrap_or_default();
        let text = app::decode(&pcm).ok();
        DispatchQueue::main().exec_async(move || complete_transcription(request_id, text));
    });
}

fn complete_transcription(request_id: Uuid, text: Option<String>) {
    let current = RUNTIME.with_borrow(|slot| {
        slot.as_ref()
            .is_some_and(|runtime| transcription_is_current(&runtime.state, request_id))
    });
    if !current {
        return;
    }
    if let Ok(root) = group::shared_root() {
        if let Ok(bus) = Bus::open(&root) {
            match text {
                Some(text) if !text.trim().is_empty() => {
                    let _ = bus.complete_pending_voice_for(request_id, &text);
                }
                _ => {
                    let _ = bus.complete_voice(request_id, crate::ipc::VoiceStatus::Failed, None);
                }
            }
        }
    }
    set_recording_state(
        if text_ready(request_id) {
            RecordingState::Ready
        } else {
            RecordingState::Error
        },
        Some(request_id),
    );
}

fn text_ready(request_id: Uuid) -> bool {
    group::shared_root()
        .ok()
        .and_then(|root| Bus::open(&root).ok())
        .and_then(|bus| bus.read_voice().ok().flatten())
        .is_some_and(|message| {
            message.id == request_id && message.status == crate::ipc::VoiceStatus::Ready
        })
}

fn set_recording_state(recording_state: RecordingState, request_id: Option<Uuid>) {
    RUNTIME.with_borrow_mut(|slot| {
        let Some(runtime) = slot.as_mut() else {
            return;
        };
        runtime.state.recording_state = recording_state;
        runtime.state.request_id = request_id;
        runtime.state = touch_activity(runtime.state.clone(), warm::now_ms());
        publish(&runtime.state);
    });
}

fn publish(state: &WarmSessionState) {
    if let Ok(root) = group::shared_root() {
        if let Ok(bus) = Bus::open(&root) {
            let _ = bus.publish_warm_state(state);
        }
    }
    notify::post_state();
}

fn publish_inactive() {
    publish(&inactive_state(warm::now_ms(), idle_timeout()));
}

/// Launch-option URLs arrive as `NSURL` values that NSH JSON conversion drops.
pub fn url_from_launch_options(options: Option<&NSDictionary>) -> Option<String> {
    let options = options?;
    // iOS still delivers a cold URL launch through this options key. Scene
    // opens are handled separately by NSH `next_url_scheme_open`.
    #[allow(deprecated)]
    let key = unsafe { UIApplicationLaunchOptionsURLKey };
    let value = options.objectForKey(key)?;
    let url = value.downcast::<NSURL>().ok()?;
    url.absoluteString().map(|text| text.to_string())
}
