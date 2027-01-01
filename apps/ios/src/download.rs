//! Host-only model download. The keyboard extension never links this module.

use crate::models::{self, DEFAULT_MODEL_ID};
use anyhow::{bail, Context, Result};
use chimein_core::registry::ModelStatus;
use std::{
    fs::File,
    io::BufReader,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

pub fn ensure_default_model(
    root: &Path,
    cancel: &Arc<AtomicBool>,
    on_progress: impl FnMut(u64, u64),
) -> Result<PathBuf> {
    let registry = models::registry_for(root);
    match registry.status(DEFAULT_MODEL_ID, true)? {
        ModelStatus::Ready { path, .. } => Ok(path),
        ModelStatus::Corrupted { .. } | ModelStatus::NotInstalled { .. } => {
            download_model(root, DEFAULT_MODEL_ID, cancel, on_progress)
        }
    }
}

pub fn download_model(
    root: &Path,
    model_id: &str,
    cancel: &Arc<AtomicBool>,
    on_progress: impl FnMut(u64, u64),
) -> Result<PathBuf> {
    let registry = models::registry_for(root);
    if let ModelStatus::Ready { path, .. } = registry.status(model_id, true)? {
        return Ok(path);
    }
    let desc = registry
        .descriptor(model_id)
        .with_context(|| format!("unknown model id: {model_id}"))?;
    let staged = fetch_to_temp(&desc.download_url(), cancel)?;
    let file = File::open(&staged)?;
    let result = registry.stage_from_reader(model_id, BufReader::new(file), cancel, on_progress);
    let _ = std::fs::remove_file(&staged);
    result
}

fn fetch_to_temp(url: &str, cancel: &Arc<AtomicBool>) -> Result<PathBuf> {
    if !url.starts_with("https://huggingface.co/") {
        bail!("model downloads are limited to the pinned Hugging Face catalog");
    }
    if cancel.load(Ordering::Relaxed) {
        bail!("Download cancelled");
    }
    #[cfg(target_os = "ios")]
    {
        ios_download(url, cancel)
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = url;
        bail!("network model download runs only inside the iOS host app")
    }
}

#[cfg(target_os = "ios")]
fn ios_download(url: &str, cancel: &Arc<AtomicBool>) -> Result<PathBuf> {
    use block2::RcBlock;
    use objc2_foundation::{NSError, NSURLResponse, NSURLSession, NSURL};
    use std::sync::{Condvar, Mutex};

    let ns_url = NSURL::URLWithString(&objc2_foundation::NSString::from_str(url))
        .context("invalid model URL")?;
    let staged =
        std::env::temp_dir().join(format!("chimein-model-{}.download", uuid::Uuid::new_v4()));
    let staged_for_block = staged.clone();
    let pair = std::sync::Arc::new((Mutex::new(None), Condvar::new()));
    let pair_clone = pair.clone();
    // NSURLSession deletes the temporary file when the handler returns, so copy it here.
    let block = RcBlock::new(
        move |location: *mut NSURL, _response: *mut NSURLResponse, error: *mut NSError| {
            let outcome = if !error.is_null() {
                Err("model download failed".to_owned())
            } else if location.is_null() {
                Err("model download returned no file".to_owned())
            } else {
                let location = unsafe { &*location };
                match location.path() {
                    Some(path) => std::fs::copy(path.to_string(), &staged_for_block)
                        .map(|_| ())
                        .map_err(|err| format!("model download copy failed: {err}")),
                    None => Err("model download returned an empty path".to_owned()),
                }
            };
            let (lock, cvar) = &*pair_clone;
            *lock.lock().unwrap_or_else(|e| e.into_inner()) = Some(outcome);
            cvar.notify_one();
        },
    );
    let session = NSURLSession::sharedSession();
    let task = unsafe { session.downloadTaskWithURL_completionHandler(&ns_url, &block) };
    task.resume();

    let (lock, cvar) = &*pair;
    let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    while guard.is_none() {
        if cancel.load(Ordering::Relaxed) {
            task.cancel();
            let _ = std::fs::remove_file(&staged);
            bail!("Download cancelled");
        }
        let (next, timeout) = cvar
            .wait_timeout(guard, std::time::Duration::from_millis(250))
            .unwrap_or_else(|e| e.into_inner());
        guard = next;
        if timeout.timed_out() {
            continue;
        }
    }
    guard.take().unwrap().map_err(anyhow::Error::msg)?;
    Ok(staged)
}

/// Stages already-downloaded bytes. Used by tests and by a Mac-side cache copy
/// during simulator verification without putting weights in the app bundle.
#[cfg(test)]
pub fn stage_local_file(
    root: &Path,
    model_id: &str,
    path: &Path,
    cancel: &Arc<AtomicBool>,
) -> Result<PathBuf> {
    let registry = models::registry_for(root);
    let file = File::open(path)?;
    registry.stage_from_reader(model_id, BufReader::new(file), cancel, |_, _| {})
}

#[cfg(test)]
mod tests {
    use super::*;
    use chimein_core::registry::{ModelDescriptor, ModelRegistry};
    use sha2::{Digest, Sha256};
    use std::io::Cursor;

    #[test]
    fn stages_verified_local_bytes_into_the_managed_cache() {
        let payload = b"ios-on-demand-model".to_vec();
        let digest = hex(&Sha256::digest(&payload));
        let digest: &'static str = Box::leak(digest.into_boxed_str());
        let desc = ModelDescriptor {
            id: "test-model",
            short_name: "Test",
            display_name_en: "Test",
            display_name_zh: "测试",
            role_badge_en: None,
            role_badge_zh: None,
            tagline_en: "Test",
            tagline_zh: "测试",
            summary_en: "Test",
            summary_zh: "测试",
            repository: "handy-computer/test-gguf",
            revision: "rev",
            filename: "test.gguf",
            bytes: payload.len() as u64,
            sha256: digest,
            streaming: false,
            language_scope: chimein_core::registry::LanguageScope::MixedZhEn,
            default_language: None,
            license: "Apache-2.0",
            benchmark: models::default_descriptor().benchmark,
        };
        let dir = tempfile::tempdir().unwrap();
        let registry = ModelRegistry::with_catalog(
            dir.path().join("models"),
            dir.path().join("hf"),
            vec![desc],
        );
        let cancel = Arc::new(AtomicBool::new(false));
        let path = registry
            .stage_from_reader("test-model", Cursor::new(&payload), &cancel, |_, _| {})
            .unwrap();
        assert_eq!(std::fs::read(path).unwrap(), payload);

        let staged = dir.path().join("rejected.gguf");
        std::fs::write(&staged, b"not-the-pinned-model").unwrap();
        assert!(stage_local_file(dir.path(), models::DEFAULT_MODEL_ID, &staged, &cancel).is_err());
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }
}
