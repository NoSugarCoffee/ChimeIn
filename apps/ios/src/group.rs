//! Shared App Group container used by the host app and keyboard extension.

use std::path::{Path, PathBuf};

#[cfg(any(test, feature = "app"))]
pub const MODELS_DIR: &str = "models";
pub const IPC_DIR: &str = "ipc";
pub const RIME_DIR: &str = "rime";
pub const DICTIONARY_FILE: &str = "dictionary.json";

#[cfg(target_os = "ios")]
pub fn shared_root() -> std::io::Result<PathBuf> {
    use objc2_foundation::{ns_string, NSBundle, NSFileManager, NSString};
    let key = NSBundle::mainBundle()
        .objectForInfoDictionaryKey(ns_string!("CandidateGroup"))
        .and_then(|key| key.downcast::<NSString>().ok())
        .ok_or(std::io::ErrorKind::InvalidInput)?;
    let root = NSFileManager::defaultManager()
        .containerURLForSecurityApplicationGroupIdentifier(&key)
        .and_then(|url| url.path())
        .ok_or(std::io::ErrorKind::PermissionDenied)?;
    Ok(PathBuf::from(root.to_string()))
}

#[cfg(any(test, feature = "app"))]
pub fn models_dir(root: &Path) -> PathBuf {
    root.join(MODELS_DIR)
}

pub fn ipc_dir(root: &Path) -> PathBuf {
    root.join(IPC_DIR)
}

pub fn rime_shared_dir(root: &Path) -> PathBuf {
    root.join(RIME_DIR).join("shared")
}

#[cfg(any(test, feature = "app"))]
pub fn rime_user_dir(root: &Path) -> PathBuf {
    root.join(RIME_DIR).join("user")
}

pub fn rime_prebuilt_dir(root: &Path) -> PathBuf {
    root.join(RIME_DIR).join("prebuilt")
}

pub fn dictionary_path(root: &Path) -> PathBuf {
    root.join(DICTIONARY_FILE)
}
