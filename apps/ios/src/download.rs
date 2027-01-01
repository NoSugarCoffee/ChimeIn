//! Host-only model download. The keyboard extension never links this module.

use crate::models;
use anyhow::{bail, Context, Result};
use chimein_core::registry::ModelStatus;
#[cfg(test)]
use std::io::BufReader;
use std::{
    fs::File,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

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
    let mut on_progress = on_progress;
    let staged =
        fetch_to_temp_with_progress(&desc.download_url(), desc.bytes, cancel, &mut on_progress)?;
    let result = install_staged_file(&registry, model_id, &staged, cancel, on_progress);
    let _ = std::fs::remove_file(&staged);
    result
}

fn install_staged_file(
    registry: &chimein_core::registry::ModelRegistry,
    model_id: &str,
    staged: &Path,
    cancel: &Arc<AtomicBool>,
    mut on_progress: impl FnMut(u64, u64),
) -> Result<PathBuf> {
    let desc = registry
        .descriptor(model_id)
        .with_context(|| format!("unknown model id: {model_id}"))?;
    chimein_core::registry::verify_file(staged, desc.bytes, desc.sha256, true)?;
    let dest = registry.managed_path(desc);
    let parent = dest.parent().context("invalid model destination")?;
    std::fs::create_dir_all(parent)?;
    let part = dest.with_extension("gguf.part");
    let _ = std::fs::remove_file(&part);
    if cancel.load(Ordering::Relaxed) {
        bail!("Download cancelled");
    }
    let installed = (|| -> Result<PathBuf> {
        if cancel.load(Ordering::Relaxed) {
            bail!("Download cancelled");
        }
        if std::fs::rename(staged, &part).is_err() {
            copy_with_cancel(staged, &part, cancel, &mut on_progress, desc.bytes)?;
        }
        if cancel.load(Ordering::Relaxed) {
            bail!("Download cancelled");
        }
        on_progress(desc.bytes, desc.bytes);
        if cancel.load(Ordering::Relaxed) {
            bail!("Download cancelled");
        }
        std::fs::rename(&part, &dest)?;
        Ok(dest.clone())
    })();
    if installed.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    installed
}

fn copy_with_cancel(
    source: &Path,
    dest: &Path,
    cancel: &Arc<AtomicBool>,
    on_progress: &mut impl FnMut(u64, u64),
    total: u64,
) -> Result<()> {
    let mut input = File::open(source)?;
    let mut output = File::create(dest)?;
    let mut buf = [0u8; 64 * 1024];
    let mut written = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            bail!("Download cancelled");
        }
        let n = input.read(&mut buf)?;
        if n == 0 {
            break;
        }
        output.write_all(&buf[..n])?;
        written += n as u64;
        on_progress(written, total);
        if cancel.load(Ordering::Relaxed) {
            bail!("Download cancelled");
        }
    }
    output.sync_all()?;
    Ok(())
}

#[cfg(any(test, target_os = "ios"))]
pub(crate) fn download_progress_total(expected: i64, pinned_bytes: u64) -> u64 {
    if expected > 0 {
        expected as u64
    } else {
        pinned_bytes
    }
}

fn fetch_to_temp_with_progress(
    url: &str,
    pinned_bytes: u64,
    cancel: &Arc<AtomicBool>,
    on_progress: &mut impl FnMut(u64, u64),
) -> Result<PathBuf> {
    if !url.starts_with("https://huggingface.co/") {
        bail!("model downloads are limited to the pinned Hugging Face catalog");
    }
    if cancel.load(Ordering::Relaxed) {
        bail!("Download cancelled");
    }
    #[cfg(target_os = "ios")]
    {
        ios_download(url, pinned_bytes, cancel, on_progress)
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = (url, pinned_bytes, on_progress);
        bail!("network model download runs only inside the iOS host app")
    }
}

#[cfg(target_os = "ios")]
fn ios_download(
    url: &str,
    pinned_bytes: u64,
    cancel: &Arc<AtomicBool>,
    on_progress: &mut impl FnMut(u64, u64),
) -> Result<PathBuf> {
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
    // NSURLSession deletes the temporary file when the handler returns, so move it here.
    let block = RcBlock::new(
        move |location: *mut NSURL, _response: *mut NSURLResponse, error: *mut NSError| {
            let outcome = if !error.is_null() {
                Err("model download failed".to_owned())
            } else if location.is_null() {
                Err("model download returned no file".to_owned())
            } else {
                let location = unsafe { &*location };
                match location.path() {
                    Some(path) => {
                        let source = path.to_string();
                        std::fs::rename(&source, &staged_for_block)
                            .or_else(|_| std::fs::copy(&source, &staged_for_block).map(|_| ()))
                            .map_err(|err| format!("model download copy failed: {err}"))
                    }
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
            while guard.is_none() {
                guard = cvar.wait(guard).unwrap_or_else(|e| e.into_inner());
            }
            let _ = std::fs::remove_file(&staged);
            bail!("Download cancelled");
        }
        let (next, timeout) = cvar
            .wait_timeout(guard, std::time::Duration::from_millis(250))
            .unwrap_or_else(|e| e.into_inner());
        guard = next;
        if timeout.timed_out() {
            let received = task.countOfBytesReceived().max(0) as u64;
            let expected = task.countOfBytesExpectedToReceive();
            let total = download_progress_total(expected, pinned_bytes);
            if received > 0 || total > 0 {
                on_progress(received, total);
            }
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
            experimental_live_preview: false,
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

    #[test]
    fn install_honors_cancellation_before_the_final_rename() {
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
            experimental_live_preview: false,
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
        let staged = dir.path().join("staged.gguf");
        std::fs::write(&staged, &payload).unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_flag = cancel.clone();
        let err = install_staged_file(&registry, "test-model", &staged, &cancel, |_, _| {
            cancel_flag.store(true, Ordering::Relaxed);
        })
        .unwrap_err();
        assert!(err.to_string().contains("cancelled"));
        let dest = registry.managed_path(registry.descriptor("test-model").unwrap());
        assert!(!dest.exists());
        assert!(!dest.with_extension("gguf.part").exists());
    }

    #[test]
    fn copy_with_cancel_stops_before_finishing_the_model() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.gguf");
        let dest = dir.path().join("dest.gguf");
        std::fs::write(&source, vec![7u8; 128 * 1024]).unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_flag = cancel.clone();
        let mut saw_progress = false;
        let err = copy_with_cancel(
            &source,
            &dest,
            &cancel,
            &mut |_, _| {
                saw_progress = true;
                cancel_flag.store(true, Ordering::Relaxed);
            },
            128 * 1024,
        )
        .unwrap_err();
        assert!(saw_progress);
        assert!(err.to_string().contains("cancelled"));
        assert!(std::fs::metadata(&dest).unwrap().len() < 128 * 1024);
    }

    #[test]
    fn unknown_response_length_does_not_treat_received_bytes_as_the_total() {
        assert_eq!(download_progress_total(-1, 850_423_456), 850_423_456);
        assert_eq!(download_progress_total(0, 850_423_456), 850_423_456);
        assert_eq!(download_progress_total(12, 850_423_456), 12);
        assert_ne!(download_progress_total(0, 850_423_456), 7);
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }
}
