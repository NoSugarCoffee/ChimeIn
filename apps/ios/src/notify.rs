//! Local Darwin notifications between the keyboard extension and host app.
//! Payloads stay in App Group files; these posts carry no audio or text.

use objc2_core_foundation::{CFNotificationCenter, CFNotificationSuspensionBehavior, CFString};
use std::{ffi::c_void, ptr, sync::OnceLock};

#[cfg(feature = "app")]
use crate::warm::CMD_NOTIFICATION;
#[cfg(feature = "keyboard")]
use crate::warm::STATE_NOTIFICATION;

#[cfg(feature = "app")]
static CMD_HANDLER: OnceLock<fn()> = OnceLock::new();
#[cfg(feature = "app")]
static CMD_OBSERVED: OnceLock<()> = OnceLock::new();
#[cfg(feature = "keyboard")]
static STATE_HANDLER: OnceLock<fn()> = OnceLock::new();
#[cfg(feature = "keyboard")]
static STATE_OBSERVED: OnceLock<()> = OnceLock::new();

#[cfg(feature = "keyboard")]
pub fn post_command() {
    post(crate::warm::CMD_NOTIFICATION);
}

#[cfg(feature = "app")]
pub fn post_state() {
    post(crate::warm::STATE_NOTIFICATION);
}

#[cfg(feature = "app")]
pub fn observe_command(handler: fn()) {
    let _ = CMD_HANDLER.set(handler);
    CMD_OBSERVED.get_or_init(|| observe(CMD_NOTIFICATION, cmd_callback));
}

#[cfg(feature = "keyboard")]
pub fn observe_state(handler: fn()) {
    let _ = STATE_HANDLER.set(handler);
    STATE_OBSERVED.get_or_init(|| observe(STATE_NOTIFICATION, state_callback));
}

fn post(name: &str) {
    let Some(center) = CFNotificationCenter::darwin_notify_center() else {
        return;
    };
    let cf_name = CFString::from_str(name);
    unsafe {
        center.post_notification(Some(&cf_name), ptr::null(), None, true);
    }
}

fn observe(
    name: &str,
    callback: unsafe extern "C-unwind" fn(
        *mut CFNotificationCenter,
        *mut c_void,
        *const objc2_core_foundation::CFNotificationName,
        *const c_void,
        *const objc2_core_foundation::CFDictionary,
    ),
) {
    let Some(center) = CFNotificationCenter::darwin_notify_center() else {
        return;
    };
    let cf_name = CFString::from_str(name);
    unsafe {
        center.add_observer(
            callback as *const c_void,
            Some(callback),
            Some(&cf_name),
            ptr::null(),
            CFNotificationSuspensionBehavior::DeliverImmediately,
        );
    }
}

#[cfg(feature = "app")]
unsafe extern "C-unwind" fn cmd_callback(
    _center: *mut CFNotificationCenter,
    _observer: *mut c_void,
    _name: *const objc2_core_foundation::CFNotificationName,
    _object: *const c_void,
    _user_info: *const objc2_core_foundation::CFDictionary,
) {
    if let Some(handler) = CMD_HANDLER.get() {
        handler();
    }
}

#[cfg(feature = "keyboard")]
unsafe extern "C-unwind" fn state_callback(
    _center: *mut CFNotificationCenter,
    _observer: *mut c_void,
    _name: *const objc2_core_foundation::CFNotificationName,
    _object: *const c_void,
    _user_info: *const objc2_core_foundation::CFDictionary,
) {
    if let Some(handler) = STATE_HANDLER.get() {
        handler();
    }
}
