pub mod audio_hal;
pub mod ax;
pub mod delivery;
pub mod diag;
pub mod dialogs;
pub mod edit_learn;
pub mod keychain;
pub mod practice;
pub mod shortcuts;
mod target;

use crate::{permissions::MicAccess, send, Message, MicInfo};
use block2::RcBlock;
use chimein_core::i18n::Locale;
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
    sync::atomic::{AtomicBool, AtomicU8, Ordering},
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

pub fn setup(strings: crate::Strings) {
    thread_local! {
        static OBSERVERS:RefCell<Vec<Observer>>=const{RefCell::new(Vec::new())};
        static DISTRIBUTED:RefCell<Vec<Distributed>>=const{RefCell::new(Vec::new())};
        static ESCAPE_MONITOR:RefCell<Option<Retained<AnyObject>>>=const{RefCell::new(None)};
    }
    on_main(move |m| {
        refresh(m);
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
                        chimein_macos::wire::clear_host_ready();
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
                    NSApplicationDidBecomeActiveNotification,
                    |_| {
                        refresh_mic_permission_async();
                    },
                ),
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
                // Cooperative `activate()` can be ignored on macOS 14+ for Accessory apps
                // woken from the IMK input source menu or a second launch.
                #[allow(deprecated)]
                NSApplication::sharedApplication(m).activateIgnoringOtherApps(true);
                send(Message::ShowMainWindow)
            }),
            Distributed::new(m, chimein_macos::wire::SHOW_PERMISSIONS, |m| {
                #[allow(deprecated)]
                NSApplication::sharedApplication(m).activateIgnoringOtherApps(true);
                send(Message::ShowPermissions);
            }),
            Distributed::new(m, chimein_macos::wire::TOGGLE_DICTATION, |_| {
                send(Message::Toggle);
            }),
            Distributed::new(m, chimein_macos::wire::SET_LANGUAGE_SYSTEM, |_| {
                send(Message::SetLanguage(None));
            }),
            Distributed::new(m, chimein_macos::wire::SET_LANGUAGE_ZH, |_| {
                send(Message::SetLanguage(Some(Locale::ZhHans)));
            }),
            Distributed::new(m, chimein_macos::wire::SET_LANGUAGE_EN, |_| {
                send(Message::SetLanguage(Some(Locale::En)));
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
        let devices =
            audio_hal::prop_addr(*b"dev#", audio_hal::K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL);
        let default_input =
            audio_hal::prop_addr(*b"dIn ", audio_hal::K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL);
        let _ = audio_hal::add_property_listener(
            1,
            &devices,
            on_audio_devices_changed,
            std::ptr::null_mut(),
        );
        let _ = audio_hal::add_property_listener(
            1,
            &default_input,
            on_audio_devices_changed,
            std::ptr::null_mut(),
        );
    });
}

unsafe extern "C" fn on_audio_devices_changed(
    _object: u32,
    _count: u32,
    _addresses: *const audio_hal::AudioObjectPropertyAddress,
    _client: *mut std::ffi::c_void,
) -> i32 {
    // CoreAudio may call this off the main thread. The UI channel is the handoff.
    send(Message::Key(Key::MicsChanged));
    0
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
struct MicPermissionCache(AtomicU8);

impl MicPermissionCache {
    const UNCACHED: u8 = 0;
    const GRANTED: u8 = 1;
    const NOT_ASKED: u8 = 2;
    const DENIED: u8 = 3;
    const RESTRICTED: u8 = 4;
    const UNKNOWN: u8 = 5;

    const fn new() -> Self {
        Self(AtomicU8::new(Self::UNCACHED))
    }

    fn encode(access: MicAccess) -> u8 {
        match access {
            MicAccess::Granted => Self::GRANTED,
            MicAccess::NotAsked => Self::NOT_ASKED,
            MicAccess::Denied => Self::DENIED,
            MicAccess::Restricted => Self::RESTRICTED,
            MicAccess::Unknown => Self::UNKNOWN,
        }
    }

    fn set(&self, access: MicAccess) {
        self.0.store(Self::encode(access), Ordering::Release);
    }

    fn invalidate(&self) {
        self.0.store(Self::UNCACHED, Ordering::Release);
    }

    /// Fast-paths `MicAccess::Granted` without hitting AVFoundation/TCC on every
    /// hotkey press. Non-granted or invalidated states always re-query live OS status.
    fn check_or_query(&self, request: bool, query: impl FnOnce(bool) -> MicAccess) -> MicAccess {
        if self.0.load(Ordering::Acquire) == Self::GRANTED {
            return MicAccess::Granted;
        }
        let fresh = query(request);
        self.set(fresh);
        fresh
    }
}

static MIC_PERMISSION_CACHE: MicPermissionCache = MicPermissionCache::new();

pub fn invalidate_mic_permission() {
    MIC_PERMISSION_CACHE.invalidate();
}

pub fn refresh_mic_permission_async() {
    MIC_PERMISSION_CACHE.invalidate();
    std::thread::spawn(|| {
        let _ = boundary(MicAccess::Unknown, || mic_permission(false));
    });
}

pub fn mic_permission_cached(request: bool) -> MicAccess {
    MIC_PERMISSION_CACHE.check_or_query(request, mic_permission)
}

pub fn mic_permission(request: bool) -> MicAccess {
    let Some(audio) = (unsafe { AVMediaTypeAudio }) else {
        MIC_PERMISSION_CACHE.set(MicAccess::Unknown);
        return MicAccess::Unknown;
    };
    let access = match unsafe { AVCaptureDevice::authorizationStatusForMediaType(audio) } {
        AVAuthorizationStatus::Authorized => MicAccess::Granted,
        AVAuthorizationStatus::NotDetermined => {
            if request {
                let handler = RcBlock::new(|allowed: Bool| {
                    boundary((), || {
                        let granted = allowed.as_bool();
                        MIC_PERMISSION_CACHE.set(if granted {
                            MicAccess::Granted
                        } else {
                            MicAccess::Denied
                        });
                        send(Message::Key(if granted {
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
    };
    MIC_PERMISSION_CACHE.set(access);
    access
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

pub fn copy_failed_draft(text: String, generation: u64) {
    on_main(move |m| {
        send(Message::FailedCopyResult(
            generation,
            chimein_macos::text::write_clipboard(m, &NSPasteboard::generalPasteboard(), &text),
        ))
    })
}

pub fn copy_local_text(text: String) {
    on_main(move |m| {
        send(Message::LocalCopyResult(
            chimein_macos::text::write_clipboard(m, &NSPasteboard::generalPasteboard(), &text),
        ))
    })
}
mod escape;

#[cfg(test)]
mod mic_permission_cache_tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn caches_granted_and_requeries_after_invalidation_or_non_granted() {
        let cache = MicPermissionCache::new();
        let queries = AtomicUsize::new(0);

        // Cold miss queries live status and caches Granted.
        assert_eq!(
            cache.check_or_query(true, |_| {
                queries.fetch_add(1, Ordering::SeqCst);
                MicAccess::Granted
            }),
            MicAccess::Granted
        );
        assert_eq!(queries.load(Ordering::SeqCst), 1);

        // Subsequent hotkey press hits cache with zero OS queries.
        assert_eq!(
            cache.check_or_query(true, |_| {
                queries.fetch_add(1, Ordering::SeqCst);
                panic!("cached Granted should not query AVFoundation");
            }),
            MicAccess::Granted
        );
        assert_eq!(queries.load(Ordering::SeqCst), 1);

        // Invalidation (e.g. app activation or capture failure) forces live fail-closed recheck.
        cache.invalidate();
        assert_eq!(
            cache.check_or_query(true, |_| {
                queries.fetch_add(1, Ordering::SeqCst);
                MicAccess::Denied
            }),
            MicAccess::Denied
        );
        assert_eq!(queries.load(Ordering::SeqCst), 2);

        // Denied is never blindly fast-pathed; re-queries so user grants take effect immediately.
        assert_eq!(
            cache.check_or_query(true, |_| {
                queries.fetch_add(1, Ordering::SeqCst);
                MicAccess::Granted
            }),
            MicAccess::Granted
        );
        assert_eq!(queries.load(Ordering::SeqCst), 3);
    }
}
