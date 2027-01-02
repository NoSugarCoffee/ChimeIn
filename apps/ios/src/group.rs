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

#[cfg(any(test, feature = "app", feature = "keyboard"))]
pub fn rime_prebuilt_dir(root: &Path) -> PathBuf {
    root.join(RIME_DIR).join("prebuilt")
}

/// Process-private Rime user directory. LevelDB locks must not live in the App Group.
#[cfg(any(test, feature = "app"))]
pub fn private_rime_user_dir() -> std::io::Result<PathBuf> {
    #[cfg(target_os = "ios")]
    {
        use objc2_foundation::{NSFileManager, NSSearchPathDirectory, NSSearchPathDomainMask};
        let path = NSFileManager::defaultManager()
            .URLForDirectory_inDomain_appropriateForURL_create_error(
                NSSearchPathDirectory::ApplicationSupportDirectory,
                NSSearchPathDomainMask::UserDomainMask,
                None,
                true,
            )
            .ok()
            .and_then(|url| url.path())
            .ok_or(std::io::ErrorKind::PermissionDenied)?;
        Ok(PathBuf::from(path.to_string()).join("rime"))
    }
    #[cfg(not(target_os = "ios"))]
    {
        Ok(std::env::temp_dir().join("chimein-ios-host-rime"))
    }
}

#[cfg(any(test, feature = "app", feature = "keyboard"))]
pub fn dictionary_path(root: &Path) -> PathBuf {
    root.join(DICTIONARY_FILE)
}
