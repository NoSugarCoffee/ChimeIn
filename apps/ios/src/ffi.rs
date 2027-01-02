//! Minimal C ABI over the shared typing, catalog, and App Group contracts.

use crate::{
    ipc::{self, Bus, Role},
    models,
    session::TypingSession,
};
use chimein_core::{
    dictionary::PersonalDictionary,
    typing::{KeyInput, TypingOutcome, UserDictionaryConfig},
};
use std::{
    ffi::{CStr, CString},
    os::raw::c_char,
    path::{Path, PathBuf},
    ptr,
};

fn export_json(value: String) -> *const c_char {
    CString::new(value)
        .unwrap_or_else(|_| CString::new("{}").unwrap())
        .into_raw()
}

fn read_cstr<'a>(ptr: *const c_char) -> Option<&'a str> {
    if ptr.is_null() {
        None
    } else {
        unsafe { CStr::from_ptr(ptr) }.to_str().ok()
    }
}

/// Releases a string returned by this ABI. Null is ignored.
#[no_mangle]
pub extern "C" fn chimein_string_free(ptr: *mut c_char) {
    if !ptr.is_null() {
        unsafe {
            drop(CString::from_raw(ptr));
        }
    }
}

#[no_mangle]
pub extern "C" fn chimein_model_catalog_json() -> *const c_char {
    export_json(models::catalog_json().unwrap_or_else(|_| "[]".into()))
}

#[no_mangle]
pub extern "C" fn chimein_shift_tap(pending_down: bool, pending_up: bool) -> bool {
    let mut session = TypingSession::new(PersonalDictionary::default());
    if pending_down {
        session.on_shift_down();
    }
    if !pending_up {
        return false;
    }
    let before = session.mode();
    let _ = session.finish_shift_tap();
    session.mode() != before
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

/// Opens the shared Rime artifacts for a typing handle.
///
/// `prebuilt_dir` may be null when the host has not published compiled
/// dictionaries yet. Returns false when the handle or required paths are
/// missing, or when librime cannot initialize.
#[no_mangle]
pub extern "C" fn chimein_typing_session_open_rime(
    handle: *mut TypingHandle,
    shared_dir: *const c_char,
    user_dir: *const c_char,
    prebuilt_dir: *const c_char,
) -> bool {
    let Some(handle) = (unsafe { handle.as_mut() }) else {
        return false;
    };
    let Some(shared) = read_cstr(shared_dir) else {
        return false;
    };
    let Some(user) = read_cstr(user_dir) else {
        return false;
    };
    let mut config = UserDictionaryConfig::new(PathBuf::from(shared), PathBuf::from(user));
    if let Some(prebuilt) = read_cstr(prebuilt_dir) {
        config = config.with_prebuilt_dir(PathBuf::from(prebuilt));
    }
    handle
        .session
        .open_rime(config, dictionary_from_shared_dir(shared))
        .is_ok()
}

/// The published personal dictionary lives at `<group>/dictionary.json`, next to
/// `<group>/rime/shared`. Callers that open Rime with those directories keep
/// the same personal and developer candidates as the keyboard.
fn dictionary_from_shared_dir(shared_dir: &str) -> PersonalDictionary {
    let shared = Path::new(shared_dir);
    let Some(rime) = shared.parent() else {
        return PersonalDictionary::default();
    };
    if shared.file_name().and_then(|name| name.to_str()) != Some("shared")
        || rime.file_name().and_then(|name| name.to_str()) != Some(crate::group::RIME_DIR)
    {
        return PersonalDictionary::default();
    }
    let Some(root) = rime.parent() else {
        return PersonalDictionary::default();
    };
    crate::session::load_dictionary(&crate::group::dictionary_path(root))
}

#[no_mangle]
pub extern "C" fn chimein_typing_process_char(handle: *mut TypingHandle, ch: u32) -> *const c_char {
    let Some(handle) = (unsafe { handle.as_mut() }) else {
        return ptr::null();
    };
    let Some(ch) = char::from_u32(ch) else {
        return export_json("{\"kind\":\"PassThrough\"}".into());
    };
    export_json(outcome_json(handle.session.process_char(ch)))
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
        Ok(Some(handshake)) => export_json(serde_json::to_string(&handshake).unwrap_or_default()),
        _ => ptr::null(),
    }
}

fn outcome_json(outcome: TypingOutcome) -> String {
    match outcome {
        TypingOutcome::PassThrough => "{\"kind\":\"PassThrough\"}".into(),
        TypingOutcome::Cancelled => "{\"kind\":\"Cancelled\"}".into(),
        TypingOutcome::Composing(state) => serde_json::json!({
            "kind": "Composing",
            "state": state,
        })
        .to_string(),
        TypingOutcome::Commit { text, next } => serde_json::json!({
            "kind": "Commit",
            "text": text,
            "next": next,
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

    fn take_json(ptr: *const c_char) -> String {
        assert!(!ptr.is_null());
        let json = unsafe { CStr::from_ptr(ptr) }.to_str().unwrap().to_owned();
        chimein_string_free(ptr as *mut c_char);
        json
    }

    #[test]
    fn catalog_abi_returns_pinned_qwen_digest() {
        let json = take_json(chimein_model_catalog_json());
        assert!(json.contains("qwen3-asr-0.6b"));
        assert!(json.contains("f081b2d5e23bd669d92cc331d722a8a0681943b8e6f34b48996fd5c319b5acd8"));
    }

    #[test]
    fn typing_session_abi_requires_open_rime_before_composition() {
        let handle = chimein_typing_session_create();
        let json = take_json(chimein_typing_process_char(handle, 'n' as u32));
        assert!(json.contains("PassThrough"));
        assert!(!chimein_typing_session_open_rime(
            handle,
            ptr::null(),
            ptr::null(),
            ptr::null()
        ));
        chimein_typing_session_destroy(handle);
        assert!(chimein_shift_tap(true, true));
        assert!(!chimein_shift_tap(true, false));
    }

    #[test]
    fn open_rime_loads_the_published_app_group_dictionary() {
        let dir = tempfile::tempdir().unwrap();
        let shared = crate::group::rime_shared_dir(dir.path());
        std::fs::create_dir_all(&shared).unwrap();
        let dictionary = PersonalDictionary {
            entries: vec![chimein_core::dictionary::DictionaryEntry {
                id: "api".into(),
                preferred: "API".into(),
                aliases: vec!["api".into()],
                source: chimein_core::dictionary::EntrySource::Manual,
                use_count: 0,
                voice_aliases: Vec::new(),
            }],
            developer_enabled: true,
        };
        dictionary
            .save_atomic(&crate::group::dictionary_path(dir.path()))
            .unwrap();
        let loaded = dictionary_from_shared_dir(shared.to_str().unwrap());
        assert_eq!(loaded, dictionary);
        assert_eq!(
            dictionary_from_shared_dir("/tmp/custom-shared"),
            PersonalDictionary::default()
        );
    }

    #[test]
    fn json_exports_are_caller_owned_and_independent() {
        let first = chimein_model_catalog_json();
        let second = chimein_model_catalog_json();
        assert_ne!(first, second);
        let a = unsafe { CStr::from_ptr(first) }
            .to_str()
            .unwrap()
            .to_owned();
        let b = unsafe { CStr::from_ptr(second) }
            .to_str()
            .unwrap()
            .to_owned();
        assert_eq!(a, b);
        chimein_string_free(first as *mut c_char);
        chimein_string_free(second as *mut c_char);
    }
}
