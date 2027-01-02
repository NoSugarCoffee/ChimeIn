use crate::{
    app,
    audio::{self, Audio},
    candidate::{OfferFile, LIFETIME},
    capture::{Capture, Effect, Event},
    Phase,
};
use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchTime};
use objc2::{
    rc::Retained,
    runtime::{Bool, ProtocolObject},
    MainThreadMarker,
};
use objc2_avf_audio::*;
use objc2_foundation::{
    NSNotification, NSNotificationCenter, NSNotificationName, NSNumber, NSObjectProtocol,
    NSOperationQueue,
};
use objc2_ui_kit::*;
use std::{
    cell::{Cell, RefCell},
    ffi::{c_char, CStr, CString},
    ptr::NonNull,
    sync::{Arc, Mutex},
    time::Duration,
};
use uuid::Uuid;

static BOUND_VOICE_REQUEST: Mutex<Option<Uuid>> = Mutex::new(None);

pub fn capture_keyboard_voice_request() {
    let pending = crate::group::shared_root()
        .ok()
        .and_then(|root| crate::ipc::Bus::open(&root).ok())
        .and_then(|bus| bus.read_voice().ok().flatten())
        .filter(|message| {
            message.kind == crate::ipc::VoiceKind::Request
                && message.status == crate::ipc::VoiceStatus::Pending
                && crate::ipc::voice_is_fresh(message)
        })
        .map(|message| message.id);
    *BOUND_VOICE_REQUEST
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = pending;
}

pub fn bound_keyboard_voice_request() -> Option<Uuid> {
    *BOUND_VOICE_REQUEST
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

extern "C" {
    fn activity_active(id: *const c_char) -> bool;
    fn activity_status(id: *const c_char, text: *const c_char, listening: bool, end: bool);
}

thread_local! {
    static CURRENT: RefCell<Option<Take>> = const { RefCell::new(None) };
    static FINISHING: RefCell<Option<(CString, UIBackgroundTaskIdentifier)>> = const { RefCell::new(None) };
    static SEQUENCE: Cell<u64> = const { Cell::new(0) };
}

fn application() -> Retained<UIApplication> {
    UIApplication::sharedApplication(MainThreadMarker::new().expect("main thread"))
}

fn busy() -> bool {
    CURRENT.with_borrow(Option::is_some) || FINISHING.with_borrow(Option::is_some)
}

pub fn busy_for_warm() -> bool {
    busy()
}

pub fn offer(text: Option<&str>) -> i32 {
    if busy() {
        return -1;
    }
    let remaining = OfferFile::shared()
        .and_then(|file| match text {
            Some(text) => file.publish(text).map(|_| LIFETIME),
            None => file.revoke().map(|_| 0),
        })
        .unwrap_or(-1);
    if remaining >= 0 {
        publish_voice_ipc(text);
    }
    remaining
}

fn publish_voice_ipc(text: Option<&str>) {
    let Ok(root) = crate::group::shared_root() else {
        return;
    };
    let Ok(bus) = crate::ipc::Bus::open(&root) else {
        return;
    };
    match text {
        Some(text) => {
            if let Some(id) = bound_keyboard_voice_request() {
                if matches!(bus.complete_pending_voice_for(id, text), Ok(Some(_))) {
                    return;
                }
            }
            let current = bus.read_voice().ok().flatten();
            if current.as_ref().is_some_and(|message| {
                message.kind == crate::ipc::VoiceKind::Request
                    && message.status == crate::ipc::VoiceStatus::Pending
                    && crate::ipc::voice_is_fresh(message)
            }) {
                return;
            }
            let _ = bus.complete_voice(
                Uuid::new_v4(),
                crate::ipc::VoiceStatus::Ready,
                Some(text.to_owned()),
            );
        }
        None => {
            let _ = bus.revoke_share_keeping_pending_request();
        }
    }
}

pub fn remaining() -> i32 {
    OfferFile::shared()
        .and_then(|file| file.remaining())
        .unwrap_or(-1)
}

pub fn begin() {
    crate::warm_host::yield_to_foreground();
    if busy() || crate::warm_host::busy() {
        app::send(app::Event::State(Phase::InputFailed));
        return;
    }
    if app::fixture() {
        app::send(app::Event::State(Phase::Listening));
        return;
    }
    let mut take = Take::new(None);
    let token = take.token;
    unsafe {
        take.observe(UIApplicationDidEnterBackgroundNotification, |_| {
            Event::Background
        });
        take.observe(UIApplicationWillResignActiveNotification, |_| {
            Event::LostFocus
        });
        take.observe(UIApplicationDidBecomeActiveNotification, |_| Event::Active);
    }
    CURRENT.set(Some(take));
    let response = RcBlock::new(move |granted: Bool| {
        DispatchQueue::main().exec_async(move || {
            let event = if !granted.as_bool() {
                Event::Denied
            } else {
                match application().applicationState() {
                    UIApplicationState::Background => Event::Background,
                    state => Event::Granted(state == UIApplicationState::Active),
                }
            };
            handle(token, event);
        });
    });
    unsafe {
        AVAudioApplication::requestRecordPermissionWithCompletionHandler(&response);
    }
}

pub fn stop() {
    if app::fixture() {
        thread_local! { static SAMPLE: Cell<usize> = const { Cell::new(0) }; }
        let index = SAMPLE.replace(1 - SAMPLE.get());
        app::read_sample(index);
        return;
    }
    let token = CURRENT.with_borrow(|slot| {
        slot.as_ref()
            .filter(|t| t.activity.is_none())
            .map(|t| t.token)
    });
    if let Some(token) = token {
        handle(token, Event::Stop);
    }
}

#[no_mangle]
extern "C" fn control_available() -> bool {
    !busy()
        && application().isProtectedDataAvailable()
        && unsafe {
            AVAudioApplication::sharedInstance().recordPermission()
                == AVAudioApplicationRecordPermission::Granted
        }
}

// ActivityKit supplies an identifier valid for the duration of each synchronous call.
#[no_mangle]
unsafe extern "C" fn control_start(id: *const c_char, activity_active: bool) -> bool {
    let id = unsafe { CStr::from_ptr(id) };
    if !control_available() || !activity_active {
        return false;
    }
    crate::warm_host::yield_to_foreground();
    if crate::warm_host::busy() {
        return false;
    }
    capture_keyboard_voice_request();
    if offer(None) != 0 {
        return false;
    }
    app::send(app::Event::OfferChanged);
    let mut take = Take::new(Some(id.to_owned()));
    let token = take.token;
    unsafe {
        take.observe(UIApplicationProtectedDataWillBecomeUnavailable, |_| {
            Event::Background
        });
    }
    CURRENT.set(Some(take));
    handle(token, Event::Granted(true));
    // After handoff, even a synchronous engine failure ends the activity in Rust.
    true
}

#[no_mangle]
unsafe extern "C" fn control_finish(id: *const c_char, share: bool) {
    let id = unsafe { CStr::from_ptr(id) };
    let token = CURRENT.with_borrow(|slot| {
        slot.as_ref()
            .filter(|t| t.activity.as_deref() == Some(id))
            .map(|t| t.token)
    });
    if let Some(token) = token {
        handle(
            token,
            if share && active(id) {
                Event::Stop
            } else {
                Event::Background
            },
        );
    }
}

fn active(id: &CStr) -> bool {
    unsafe { activity_active(id.as_ptr()) }
}
fn status(id: &CStr, text: &CStr, listening: bool, end: bool) {
    unsafe { activity_status(id.as_ptr(), text.as_ptr(), listening, end) }
}

#[derive(PartialEq)]
struct Route(Vec<String>, f64, isize);
fn route() -> Route {
    unsafe {
        let session = AVAudioSession::sharedInstance();
        Route(
            session
                .currentRoute()
                .inputs()
                .to_vec()
                .iter()
                .map(|p| p.UID().to_string())
                .collect(),
            session.sampleRate(),
            session.inputNumberOfChannels(),
        )
    }
}

struct Take {
    token: u64,
    activity: Option<CString>,
    capture: Capture,
    engine: Option<Retained<AVAudioEngine>>,
    activated: bool,
    observers: Vec<Retained<ProtocolObject<dyn NSObjectProtocol>>>,
    audio: Arc<Mutex<Audio>>,
}

impl Take {
    fn new(activity: Option<CString>) -> Self {
        let token = SEQUENCE.replace(SEQUENCE.get() + 1);
        Self {
            token,
            activity,
            capture: Capture::default(),
            engine: None,
            activated: false,
            observers: vec![],
            audio: Arc::default(),
        }
    }

    fn observe(
        &mut self,
        name: &NSNotificationName,
        event: impl Fn(&NSNotification) -> Event + 'static,
    ) {
        let token = self.token;
        let block = RcBlock::new(move |note: NonNull<NSNotification>| {
            let event = event(unsafe { note.as_ref() });
            // Defer teardown until the audio session's notification has returned.
            DispatchQueue::main().exec_async(move || handle(token, event));
        });
        let observer = unsafe {
            NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
                Some(name),
                None,
                Some(&NSOperationQueue::mainQueue()),
                &block,
            )
        };
        self.observers.push(observer);
    }

    fn start(&mut self) -> Option<()> {
        let token = self.token;
        unsafe {
            let session = AVAudioSession::sharedInstance();
            session
                .setCategory_mode_options_error(
                    AVAudioSessionCategoryRecord?,
                    AVAudioSessionModeDefault?,
                    AVAudioSessionCategoryOptions::empty(),
                )
                .ok()?;
            session.setActive_error(true).ok()?;
            self.activated = true;
            let engine = AVAudioEngine::new();
            let input = engine.inputNode();
            let format = input.outputFormatForBus(0);
            if format.channelCount() == 0
                || format.sampleRate() <= 0.
                || format.commonFormat() != AVAudioCommonFormat::PCMFormatFloat32
            {
                return None;
            }
            let initial = route();
            self.observe(AVAudioSessionRouteChangeNotification?, move |_| {
                Event::Route(initial != route())
            });
            let kind = AVAudioSessionInterruptionTypeKey?;
            self.observe(AVAudioSessionInterruptionNotification?, move |n| {
                let ended = n
                    .userInfo()
                    .and_then(|i| i.objectForKey(kind))
                    .and_then(|v| v.downcast::<NSNumber>().ok())
                    .is_some_and(|v| {
                        v.unsignedIntegerValue() == AVAudioSessionInterruptionType::Ended.0
                    });
                Event::Interruption(!ended)
            });
            self.observe(AVAudioSessionMediaServicesWereResetNotification?, |_| {
                Event::Reset
            });
            let audio = self.audio.clone();
            let tap = RcBlock::new(
                move |pcm: NonNull<AVAudioPCMBuffer>, _time: NonNull<AVAudioTime>| {
                    if audio.lock().unwrap().append(pcm.as_ref()) {
                        DispatchQueue::main().exec_async(move || handle(token, Event::FirstFrame));
                    }
                },
            );
            input.installTapOnBus_bufferSize_format_block(0, 1024, None, RcBlock::as_ptr(&tap));
            self.engine = Some(engine.clone());
            engine.startAndReturnError().ok()?;
        }
        Some(())
    }

    fn close(&mut self) {
        unsafe {
            for observer in self.observers.drain(..) {
                NSNotificationCenter::defaultCenter().removeObserver((*observer).as_ref());
            }
            if let Some(engine) = self.engine.take() {
                engine.inputNode().removeTapOnBus(0);
                engine.stop();
            }
            if self.activated {
                let _ = AVAudioSession::sharedInstance().setActive_withOptions_error(
                    false,
                    AVAudioSessionSetActiveOptions::NotifyOthersOnDeactivation,
                );
            }
        }
    }
}

fn schedule(token: u64, delay: u64, event: Event) {
    let when = DispatchTime::try_from(Duration::from_secs(delay)).unwrap();
    DispatchQueue::main()
        .after(when, move || handle(token, event))
        .expect("bounded capture delay");
}

fn handle(token: u64, event: Event) {
    let effect = CURRENT.with_borrow_mut(|slot| {
        let Some(take) = slot.as_mut().filter(|t| t.token == token) else {
            return Effect::Ignore;
        };
        take.capture.handle(event)
    });
    match effect {
        Effect::Ignore => (),
        Effect::Wait => schedule(token, 4, Event::ActivationTimeout),
        Effect::Start => {
            let started = CURRENT.with_borrow_mut(|slot| slot.as_mut().unwrap().start());
            if started.is_none() {
                handle(token, Event::Failure);
                return;
            }
            schedule(token, 4, Event::Timeout);
            let stop = CURRENT.with_borrow(|slot| {
                if slot.as_ref().unwrap().activity.is_some() {
                    Event::Background
                } else {
                    Event::Stop
                }
            });
            schedule(token, audio::SECONDS as u64, stop);
        }
        Effect::Listen => CURRENT.with_borrow(|slot| {
            if let Some(id) = &slot.as_ref().unwrap().activity {
                status(id, c"Listening", true, false);
            } else {
                app::send(app::Event::State(Phase::Listening));
            }
        }),
        Effect::Cancel(_) | Effect::Submit => {
            let mut take = CURRENT.take().unwrap();
            take.close();
            match (take.activity, effect) {
                (Some(id), Effect::Submit) => finish_control(id, take.audio),
                (Some(id), _) => status(
                    &id,
                    if matches!(event, Event::Failure) {
                        c"Open ChimeIn and retry"
                    } else {
                        c"Discarded"
                    },
                    false,
                    true,
                ),
                (None, Effect::Cancel(phase)) => app::send(app::Event::State(phase)),
                _ => {
                    std::thread::spawn(move || {
                        let pcm = take.audio.lock().unwrap().pcm().unwrap_or_default();
                        app::send(app::Event::Audio(pcm));
                    });
                }
            }
        }
    }
}

fn finish_control(id: CString, audio: Arc<Mutex<Audio>>) {
    let expired = id.clone();
    let handler = RcBlock::new(move || complete(&expired, None, true));
    let task = application().beginBackgroundTaskWithExpirationHandler(Some(&handler));
    if task == unsafe { UIBackgroundTaskInvalid } {
        status(&id, c"Open ChimeIn and retry", false, true);
        return;
    }
    FINISHING.set(Some((id.clone(), task)));
    status(&id, c"Transcribing", false, false);
    std::thread::spawn(move || {
        let pcm = audio.lock().unwrap().pcm().unwrap_or_default();
        let text = app::decode(&pcm).ok();
        DispatchQueue::main().exec_async(move || complete(&id, text, false));
    });
}

fn complete(id: &CStr, text: Option<String>, expired: bool) {
    if !FINISHING.with_borrow(|f| f.as_ref().is_some_and(|(key, _)| key.as_c_str() == id)) {
        return;
    }
    let (_, task) = FINISHING.take().unwrap();
    let message = if expired {
        c"Time expired · Retry in ChimeIn"
    } else if application().isProtectedDataAvailable()
        && active(id)
        && text.is_some_and(|s| offer(Some(&s)) > 0)
    {
        app::send(app::Event::OfferChanged);
        c"Ready in keyboard · 90s"
    } else {
        c"Open ChimeIn and retry"
    };
    status(id, message, false, true);
    application().endBackgroundTask(task);
}
