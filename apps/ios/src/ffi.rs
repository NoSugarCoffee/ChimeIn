//! Minimal C ABI over the shared typing, catalog, and App Group contracts.

use crate::{
    ipc::{self, Bus, Role},
    models,
    session::TypingSession,
};
use chimein_core::{
    dictionary::PersonalDictionary,
    typing::{KeyInput, TypingOutcome},
};
use std::{
    ffi::{CStr, CString},
    os::raw::c_char,
    path::Path,
    ptr,
    sync::Mutex,
};

static LAST_JSON: Mutex<Option<CString>> = Mutex::new(None);

fn store_json(value: String) -> *const c_char {
    let cstr = CString::new(value).unwrap_or_else(|_| CString::new("{}").unwrap());
    let ptr = cstr.as_ptr();
    *LAST_JSON.lock().unwrap_or_else(|e| e.into_inner()) = Some(cstr);
    ptr
}

fn read_cstr<'a>(ptr: *const c_char) -> Option<&'a str> {
    if ptr.is_null() {
        None
    } else {
        unsafe { CStr::from_ptr(ptr) }.to_str().ok()
    }
}

#[no_mangle]
pub extern "C" fn chimein_model_catalog_json() -> *const c_char {
    store_json(models::catalog_json().unwrap_or_else(|_| "[]".into()))
}

#[no_mangle]
pub extern "C" fn chimein_shift_tap(pending_down: bool, pending_up: bool) -> bool {
    let mut session = TypingSession::new(PersonalDictionary::default());
    if pending_down {
        session.on_shift_down();
    }
    pending_up && session.on_shift_up()
}

pub struct TypingHandle {
    session: TypingSession,
}

#[no_mangle]
pub extern "C" fn chimein_typing_session_create() -> *mut TypingHandle {
    Box::into_raw(Box::new(TypingHandle {
        session: TypingSession::new(PersonalDictionary::default()),
    }))
}

#[no_mangle]
pub extern "C" fn chimein_typing_session_destroy(handle: *mut TypingHandle) {
    if !handle.is_null() {
        unsafe {
            drop(Box::from_raw(handle));
        }
    }
}

#[no_mangle]
pub extern "C" fn chimein_typing_process_char(
    handle: *mut TypingHandle,
    ch: u32,
) -> *const c_char {
    let Some(handle) = (unsafe { handle.as_mut() }) else {
        return ptr::null();
    };
    let Some(ch) = char::from_u32(ch) else {
        return store_json("{\"kind\":\"PassThrough\"}".into());
    };
    store_json(outcome_json(handle.session.process_char(ch)))
}

#[no_mangle]
pub extern "C" fn chimein_ipc_publish_keyboard_handshake(
    group_root: *const c_char,
    open_access: bool,
) -> bool {
    let Some(root) = read_cstr(group_root) else {
        return false;
    };
    Bus::open(Path::new(root))
        .and_then(|bus| bus.publish_handshake(&ipc::keyboard_handshake(open_access)))
        .is_ok()
}

#[no_mangle]
pub extern "C" fn chimein_ipc_read_host_handshake(group_root: *const c_char) -> *const c_char {
    let Some(root) = read_cstr(group_root) else {
        return ptr::null();
    };
    match Bus::open(Path::new(root)).and_then(|bus| bus.read_handshake(Role::Host)) {
        Ok(Some(handshake)) => store_json(serde_json::to_string(&handshake).unwrap_or_default()),
        _ => ptr::null(),
    }
}

fn outcome_json(outcome: TypingOutcome) -> String {
    match outcome {
        TypingOutcome::PassThrough => "{\"kind\":\"PassThrough\"}".into(),
        TypingOutcome::Cancelled => "{\"kind\":\"Cancelled\"}".into(),
        TypingOutcome::Composing(state) => serde_json::json!({
            "kind": "Composing",
            "preedit": state.preedit,
            "raw_input": state.raw_input,
            "candidates": state.candidates.iter().map(|c| &c.text).collect::<Vec<_>>(),
        })
        .to_string(),
        TypingOutcome::Commit { text, next } => serde_json::json!({
            "kind": "Commit",
            "text": text,
            "next": next.map(|state| state.preedit),
        })
        .to_string(),
    }
}

#[allow(dead_code)]
fn _key_input_stays_in_abi_surface(key: KeyInput) -> KeyInput {
    key
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_abi_returns_pinned_qwen_digest() {
        let ptr = chimein_model_catalog_json();
        let json = unsafe { CStr::from_ptr(ptr) }.to_str().unwrap();
        assert!(json.contains("qwen3-asr-0.6b"));
        assert!(json.contains("f081b2d5e23bd669d92cc331d722a8a0681943b8e6f34b48996fd5c319b5acd8"));
    }

    #[test]
    fn typing_session_abi_passes_keys_through_until_rime_is_opened() {
        let handle = chimein_typing_session_create();
        let json = unsafe { CStr::from_ptr(chimein_typing_process_char(handle, 'n' as u32)) }
            .to_str()
            .unwrap()
            .to_owned();
        chimein_typing_session_destroy(handle);
        assert!(json.contains("PassThrough"));
        assert!(chimein_shift_tap(true, true));
    }
}
