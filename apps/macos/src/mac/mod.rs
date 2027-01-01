pub mod ax;
pub mod delivery;
pub mod dialogs;
pub mod keychain;
pub mod menu;
pub mod practice;
pub mod shortcuts;
mod target;

use crate::{permissions::MicAccess, send, Message, MicInfo, RecoverySlotKind};
use block2::RcBlock;
use chimein_macos::{boundary, on_main};
use objc2::{
    define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, Bool, ProtocolObject},
    sel, DefinedClass, MainThreadMarker, MainThreadOnly,
};
use objc2_app_kit::*;
use objc2_av_foundation::*;
use objc2_core_graphics::CGEvent;
use objc2_foundation::*;
use std::{
    cell::RefCell,
    path::PathBuf,
    ptr::NonNull,
    rc::Rc,
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Copy)]
pub enum Key {
    Released,
    Cancel,
    Purge,
    MicLost,
    Protected,
    NeedsAccess,
    MicGranted,
    MicDenied,
}
pub enum Pane {
    Accessibility,
    Microphone,
    Keyboard,
}

fn emit(key: Key) {
    if matches!(key, Key::Cancel | Key::Purge) {
        delivery::revoke();
        shortcuts::reset();
    }
    send(Message::Key(key))
}
fn ns(s: &str) -> Retained<NSString> {
    NSString::from_str(s)
}
fn pick<'a>(zh: bool, cn: &'a str, en: &'a str) -> &'a str {
    if zh {
        cn
    } else {
        en
    }
}
fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind=MainThreadOnly]
    #[name="ChimeInAction"]
    #[ivars=Rc<dyn Fn(MainThreadMarker)>]
    struct Action;
    impl Action{
        #[unsafe(method(invoke:))]
        fn invoke(&self,_:Option<&AnyObject>){
            boundary((),||{let f=self.ivars().clone(); f(self.mtm())})
        }
    }
);
impl Action {
    fn new(mtm: MainThreadMarker, f: impl Fn(MainThreadMarker) + 'static) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Rc::new(f));
        unsafe { msg_send![super(this), init] }
    }
    fn button(&self, title: &str, r: NSRect) -> Retained<NSButton> {
        let b = unsafe {
            NSButton::buttonWithTitle_target_action(
                &ns(title),
                Some(self),
                Some(sel!(invoke:)),
                self.mtm(),
            )
        };
        b.setFrame(r);
        b
    }
}

struct Observer(
    Retained<NSNotificationCenter>,
    Retained<ProtocolObject<dyn NSObjectProtocol>>,
);
impl Observer {
    fn new(
        center: Retained<NSNotificationCenter>,
        name: &NSString,
        f: impl Fn(MainThreadMarker) + Send + Sync + 'static,
    ) -> Self {
        Self::for_object(center, name, None, f)
    }
    fn for_object(
        center: Retained<NSNotificationCenter>,
        name: &NSString,
        obj: Option<&AnyObject>,
        f: impl Fn(MainThreadMarker) + Send + Sync + 'static,
    ) -> Self {
        let b = RcBlock::new(move |_: NonNull<NSNotification>| {
            boundary((), || {
                if let Some(m) = MainThreadMarker::new() {
                    f(m)
                }
            })
        });
        let token = unsafe {
            center.addObserverForName_object_queue_usingBlock(
                Some(name),
                obj,
                Some(&NSOperationQueue::mainQueue()),
                &b,
            )
        };
        Self(center, token)
    }
}
impl Drop for Observer {
    fn drop(&mut self) {
        unsafe { self.0.removeObserver((*self.1).as_ref()) }
    }
}

struct Distributed(Retained<Action>);
impl Distributed {
    fn new(mtm: MainThreadMarker, name: &str, f: impl Fn(MainThreadMarker) + 'static) -> Self {
        let target = Action::new(mtm, f);
        unsafe {
            NSDistributedNotificationCenter::defaultCenter().addObserver_selector_name_object(
                &target,
                sel!(invoke:),
                Some(&ns(name)),
                None,
            )
        }
        Self(target)
    }
}
impl Drop for Distributed {
    fn drop(&mut self) {
        unsafe { NSDistributedNotificationCenter::defaultCenter().removeObserver(&self.0) }
    }
}

static DARK: AtomicBool = AtomicBool::new(false);
pub fn dark() -> bool {
    DARK.load(Ordering::Relaxed)
}
fn refresh(m: MainThreadMarker) {
    let a = NSApplication::sharedApplication(m).effectiveAppearance();
    let names = unsafe { NSArray::from_slice(&[NSAppearanceNameDarkAqua, NSAppearanceNameAqua]) };
    DARK.store(
        a.bestMatchFromAppearancesWithNames(&names)
            .is_some_and(|n| *n == *unsafe { NSAppearanceNameDarkAqua }),
        Ordering::Relaxed,
    )
}

pub fn setup(icon: PathBuf, zh: bool) {
    thread_local! {
        static OBSERVERS:RefCell<Vec<Observer>>=const{RefCell::new(Vec::new())};
        static DISTRIBUTED:RefCell<Vec<Distributed>>=const{RefCell::new(Vec::new())};
    }
    on_main(move |m| {
        refresh(m);
        menu::install(m, icon, zh);
        shortcuts::install(m, zh);
        let local = NSNotificationCenter::defaultCenter();
        let workspace = NSWorkspace::sharedWorkspace().notificationCenter();
        OBSERVERS.set(unsafe {
            vec![
                Observer::new(workspace, NSWorkspaceWillSleepNotification, |_| {
                    emit(Key::Cancel)
                }),
                Observer::new(
                    local.clone(),
                    NSApplicationWillTerminateNotification,
                    |_| emit(Key::Purge),
                ),
                Observer::new(local, AVCaptureDeviceWasDisconnectedNotification, |_| {
                    emit(Key::MicLost)
                }),
            ]
        });
        DISTRIBUTED.set(vec![
            Distributed::new(m, "com.apple.screenIsLocked", |_| emit(Key::Purge)),
            Distributed::new(m, "AppleInterfaceThemeChangedNotification", |_| {
                on_main(refresh)
            }),
        ]);
    })
}

pub fn language() -> String {
    NSLocale::preferredLanguages()
        .firstObject()
        .map(|v| v.to_string())
        .unwrap_or_else(|| "en".into())
}
pub fn settings(pane: Pane) {
    on_main(move |_| {
        let url = match pane {
            Pane::Microphone => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone"
            }
            Pane::Accessibility => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"
            }
            Pane::Keyboard => "x-apple.systempreferences:com.apple.Keyboard-Settings.extension",
        };
        if let Some(u) = NSURL::URLWithString(&ns(url)) {
            NSWorkspace::sharedWorkspace().openURL(&u);
        }
    })
}
pub fn mic_permission(request: bool) -> MicAccess {
    let Some(audio) = (unsafe { AVMediaTypeAudio }) else {
        return MicAccess::Unknown;
    };
    match unsafe { AVCaptureDevice::authorizationStatusForMediaType(audio) } {
        AVAuthorizationStatus::Authorized => MicAccess::Granted,
        AVAuthorizationStatus::NotDetermined => {
            if request {
                let handler = RcBlock::new(|allowed: Bool| {
                    boundary((), || {
                        send(Message::Key(if allowed.as_bool() {
                            Key::MicGranted
                        } else {
                            Key::MicDenied
                        }))
                    })
                });
                unsafe {
                    AVCaptureDevice::requestAccessForMediaType_completionHandler(audio, &handler)
                }
            }
            MicAccess::NotAsked
        }
        AVAuthorizationStatus::Denied => MicAccess::Denied,
        AVAuthorizationStatus::Restricted => MicAccess::Restricted,
        _ => MicAccess::Unknown,
    }
}
pub fn list_microphones() -> Vec<MicInfo> {
    boundary(vec![], || unsafe {
        let Some(audio) = AVMediaTypeAudio else {
            return vec![];
        };
        let default = AVCaptureDevice::defaultDeviceWithMediaType(audio).map(|d| d.uniqueID());
        let types =
            NSArray::from_slice(&[AVCaptureDeviceTypeMicrophone, AVCaptureDeviceTypeExternal]);
        let discovery =
            AVCaptureDeviceDiscoverySession::discoverySessionWithDeviceTypes_mediaType_position(
                &types,
                Some(audio),
                AVCaptureDevicePosition::Unspecified,
            );
        discovery
            .devices()
            .iter()
            .map(|dev| {
                let id = dev.uniqueID();
                MicInfo {
                    id: id.to_string(),
                    name: dev.localizedName().to_string(),
                    is_default: Some(&id) == default.as_ref(),
                }
            })
            .collect()
    })
}
pub fn pointer() -> Option<(f32, f32)> {
    let event = CGEvent::new(None)?;
    let p = CGEvent::location(Some(&event));
    Some((p.x as f32, p.y as f32))
}
pub fn copy(text: String, kind: RecoverySlotKind, generation: u64) {
    on_main(move |m| {
        send(Message::CopyResult(
            kind,
            generation,
            chimein_macos::text::write_clipboard(m, &NSPasteboard::generalPasteboard(), &text),
        ))
    })
}
mod escape;
