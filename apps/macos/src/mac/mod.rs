pub mod ax;
pub mod delivery;
pub mod diag;
pub mod dialogs;
pub mod edit_learn;
pub mod keychain;
pub mod menu;
pub mod practice;
pub mod shortcuts;
mod target;

use crate::{permissions::MicAccess, send, Message, MicInfo, RecoverySlotKind};
use block2::RcBlock;
use chimein_macos::{boundary, menu::Action, on_main};
use objc2::{
    rc::Retained,
    runtime::{AnyObject, Bool, ProtocolObject},
    sel, MainThreadMarker, MainThreadOnly,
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
    MicsChanged,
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
static CONSENT_DIALOG_OPEN: AtomicBool = AtomicBool::new(false);

pub fn dark() -> bool {
    DARK.load(Ordering::Relaxed)
}

pub fn set_consent_dialog_open(open: bool) {
    CONSENT_DIALOG_OPEN.store(open, Ordering::Relaxed);
}
fn refresh(m: MainThreadMarker) {
    let app = NSApplication::sharedApplication(m);
    if let Ok(forced) = std::env::var("CHIMEIN_APPEARANCE") {
        let name = match forced.as_str() {
            "dark" => Some(unsafe { NSAppearanceNameDarkAqua }),
            "light" => Some(unsafe { NSAppearanceNameAqua }),
            _ => None,
        };
        if let Some(name) = name {
            app.setAppearance(NSAppearance::appearanceNamed(name).as_deref());
        }
    }
    let a = app.effectiveAppearance();
    let names = unsafe { NSArray::from_slice(&[NSAppearanceNameDarkAqua, NSAppearanceNameAqua]) };
    DARK.store(
        a.bestMatchFromAppearancesWithNames(&names)
            .is_some_and(|n| *n == *unsafe { NSAppearanceNameDarkAqua }),
        Ordering::Relaxed,
    )
}

pub fn setup(icon: PathBuf, strings: crate::Strings, choice: Option<crate::Locale>) {
    thread_local! {
        static OBSERVERS:RefCell<Vec<Observer>>=const{RefCell::new(Vec::new())};
        static DISTRIBUTED:RefCell<Vec<Distributed>>=const{RefCell::new(Vec::new())};
        static ESCAPE_MONITOR:RefCell<Option<Retained<AnyObject>>>=const{RefCell::new(None)};
    }
    on_main(move |m| {
        refresh(m);
        menu::install(m, icon, strings, choice);
        shortcuts::install(m);
        practice::set_language(strings.is_zh());
        let esc_block = RcBlock::new(|event: NonNull<NSEvent>| -> *mut NSEvent {
            let e = unsafe { event.as_ref() };
            if CONSENT_DIALOG_OPEN.load(Ordering::Relaxed)
                && e.keyCode() == 53
                && e.modifierFlags()
                    .intersection(
                        NSEventModifierFlags::Command
                            | NSEventModifierFlags::Option
                            | NSEventModifierFlags::Control
                            | NSEventModifierFlags::Shift,
                    )
                    .is_empty()
            {
                send(Message::CancelPendingConsent);
                return std::ptr::null_mut();
            }
            event.as_ptr()
        });
        let monitor = unsafe {
            NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &esc_block)
        };
        ESCAPE_MONITOR.set(monitor);
        let local = NSNotificationCenter::defaultCenter();
        let workspace = NSWorkspace::sharedWorkspace().notificationCenter();
        OBSERVERS.set(unsafe {
            vec![
                Observer::new(workspace.clone(), NSWorkspaceWillSleepNotification, |_| {
                    emit(Key::Cancel)
                }),
                Observer::new(
                    workspace,
                    NSWorkspaceDidActivateApplicationNotification,
                    |_| {
                        shortcuts::on_focus_change();
                        edit_learn::on_focus_change();
                    },
                ),
                Observer::new(
                    local.clone(),
                    NSApplicationWillTerminateNotification,
                    |_| {
                        edit_learn::finish_on_main();
                        emit(Key::Purge);
                    },
                ),
                Observer::new(local.clone(), NSWindowDidResignKeyNotification, |_| {
                    shortcuts::blur()
                }),
                Observer::new(local.clone(), NSWindowDidBecomeKeyNotification, |_| {
                    send(Message::RefreshMicrophones);
                    send(Message::RefreshPermissionsQuiet);
                }),
                Observer::new(
                    local.clone(),
                    AVCaptureDeviceWasConnectedNotification,
                    |_| emit(Key::MicsChanged),
                ),
                Observer::new(local, AVCaptureDeviceWasDisconnectedNotification, |_| {
                    emit(Key::MicLost)
                }),
            ]
        });
        DISTRIBUTED.set(vec![
            Distributed::new(m, chimein_macos::wire::SUGGESTIONS_UPDATED, |_| {
                send(Message::EditLearningUpdated)
            }),
            Distributed::new(m, chimein_macos::wire::SHOW_SETTINGS, |m| {
                NSApplication::sharedApplication(m).activate();
                send(Message::ShowMainWindow)
            }),
            Distributed::new(m, chimein_macos::wire::SHOW_PERMISSIONS, |m| {
                NSApplication::sharedApplication(m).activate();
                send(Message::ShowPermissions);
            }),
            Distributed::new(m, "com.apple.screenIsLocked", |_| emit(Key::Purge)),
            Distributed::new(m, "AppleInterfaceThemeChangedNotification", |_| {
                on_main(refresh)
            }),
        ]);
        chimein_macos::wire::mark_host_ready();
        watch_audio_devices();
    })
}

/// Refresh the input list when CoreAudio devices or the default input change.
/// Enumeration does not open a capture stream.
fn watch_audio_devices() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| unsafe {
        let devices = audio_address(*b"dev#");
        let default_input = audio_address(*b"dIn ");
        let _ = AudioObjectAddPropertyListener(
            1,
            &devices,
            Some(on_audio_devices_changed),
            std::ptr::null_mut(),
        );
        let _ = AudioObjectAddPropertyListener(
            1,
            &default_input,
            Some(on_audio_devices_changed),
            std::ptr::null_mut(),
        );
    });
}

#[repr(C)]
struct AudioObjectPropertyAddress {
    selector: u32,
    scope: u32,
    element: u32,
}

const fn audio_address(selector: [u8; 4]) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress {
        selector: u32::from_be_bytes(selector),
        scope: u32::from_be_bytes(*b"glob"),
        element: 0,
    }
}

unsafe extern "C" fn on_audio_devices_changed(
    _object: u32,
    _count: u32,
    _addresses: *const AudioObjectPropertyAddress,
    _client: *mut std::ffi::c_void,
) -> i32 {
    // CoreAudio may call this off the main thread. The UI channel is the handoff.
    send(Message::Key(Key::MicsChanged));
    0
}

#[link(name = "CoreAudio", kind = "framework")]
unsafe extern "C" {
    fn AudioObjectAddPropertyListener(
        object: u32,
        address: *const AudioObjectPropertyAddress,
        listener: Option<
            unsafe extern "C" fn(
                u32,
                u32,
                *const AudioObjectPropertyAddress,
                *mut std::ffi::c_void,
            ) -> i32,
        >,
        client: *mut std::ffi::c_void,
    ) -> i32;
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
pub fn new_uuid() -> String {
    NSUUID::UUID().UUIDString().to_string().to_lowercase()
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
