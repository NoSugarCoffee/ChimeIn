//! Shared App Group container used by the host app and keyboard extension.

#[cfg(any(test, feature = "app", feature = "keyboard"))]
use std::path::Path;
use std::path::PathBuf;

#[cfg(any(test, feature = "app"))]
pub const MODELS_DIR: &str = "models";
#[cfg(any(test, feature = "app", feature = "keyboard"))]
pub const IPC_DIR: &str = "ipc";
#[cfg(any(test, feature = "app", feature = "keyboard"))]
pub const RIME_DIR: &str = "rime";
#[cfg(any(test, feature = "app", feature = "keyboard"))]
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

#[cfg(any(test, feature = "app", feature = "keyboard"))]
pub fn ipc_dir(root: &Path) -> PathBuf {
    root.join(IPC_DIR)
}

#[cfg(any(test, feature = "app", feature = "keyboard"))]
pub fn rime_shared_dir(root: &Path) -> PathBuf {
    root.join(RIME_DIR).join("shared")
}

#[cfg(any(test, feature = "app"))]
pub fn rime_user_dir(root: &Path) -> PathBuf {
    root.join(RIME_DIR).join("user")
}

#[cfg(any(test, feature = "app", feature = "keyboard"))]
pub fn rime_prebuilt_dir(root: &Path) -> PathBuf {
    root.join(RIME_DIR).join("prebuilt")
}

#[cfg(any(test, feature = "app", feature = "keyboard"))]
pub fn dictionary_path(root: &Path) -> PathBuf {
    root.join(DICTIONARY_FILE)
}
