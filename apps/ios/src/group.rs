//! Shared App Group container used by the host app and keyboard extension.

use std::{
    io,
    path::{Path, PathBuf},
};

pub const MODELS_DIR: &str = "models";
pub const IPC_DIR: &str = "ipc";
pub const RIME_DIR: &str = "rime";
pub const DICTIONARY_FILE: &str = "dictionary.json";

/// Resolves the App Group root. Tests and host-side unit checks pass an explicit
/// directory so they never touch a live simulator container.
pub fn root_from(path: impl AsRef<Path>) -> PathBuf {
    path.as_ref().to_path_buf()
}

#[cfg(target_os = "ios")]
pub fn shared_root() -> io::Result<PathBuf> {
    use objc2_foundation::{ns_string, NSBundle, NSFileManager, NSString};
    let key = NSBundle::mainBundle()
        .objectForInfoDictionaryKey(ns_string!("CandidateGroup"))
        .and_then(|key| key.downcast::<NSString>().ok())
        .ok_or(io::ErrorKind::InvalidInput)?;
    let root = NSFileManager::defaultManager()
        .containerURLForSecurityApplicationGroupIdentifier(&key)
        .and_then(|url| url.path())
        .ok_or(io::ErrorKind::PermissionDenied)?;
    Ok(PathBuf::from(root.to_string()))
}

pub fn models_dir(root: &Path) -> PathBuf {
    root.join(MODELS_DIR)
}

pub fn ipc_dir(root: &Path) -> PathBuf {
    root.join(IPC_DIR)
}

pub fn rime_shared_dir(root: &Path) -> PathBuf {
    root.join(RIME_DIR).join("shared")
}

pub fn rime_user_dir(root: &Path) -> PathBuf {
    root.join(RIME_DIR).join("user")
}

pub fn rime_prebuilt_dir(root: &Path) -> PathBuf {
    root.join(RIME_DIR).join("prebuilt")
}

pub fn dictionary_path(root: &Path) -> PathBuf {
    root.join(DICTIONARY_FILE)
}
