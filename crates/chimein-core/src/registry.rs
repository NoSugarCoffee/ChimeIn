//! Pinned model catalog, verification, cache reuse, and atomic staging.
//!
//! Invariants (M54-M56, M84-M86, M107):
//! - Reuse a verified ChimeIn-managed file OR verified shared HuggingFace cache.
//! - Reject mismatched byte length or SHA-256 digest before activation.
//! - Stage downloads to a `.part` file and atomically rename on completion.
//! - `remove()` deletes ONLY ChimeIn-owned files, never shared third-party caches.

use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

pub const QWEN_MODEL_ID: &str = "qwen3-asr-0.6b";
pub const NEMOTRON_MODEL_ID: &str = "nemotron-3.5-streaming-0.6b";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelDescriptor {
    pub id: &'static str,
    pub display_name_en: &'static str,
    pub display_name_zh: &'static str,
    pub summary_en: &'static str,
    pub summary_zh: &'static str,
    pub repository: &'static str,
    pub revision: &'static str,
    pub filename: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
    pub streaming: bool,
    pub license: &'static str,
}

impl ModelDescriptor {
    pub fn download_url(&self) -> String {
        format!(
            "https://huggingface.co/{}/resolve/{}/{}",
            self.repository, self.revision, self.filename
        )
    }

    pub fn decimal_mb(&self) -> u64 {
        (self.bytes + 500_000) / 1_000_000
    }
}

pub const V1_CATALOG: &[ModelDescriptor] = &[
    ModelDescriptor {
        id: QWEN_MODEL_ID,
        display_name_en: "Qwen3-ASR 0.6B (Batch)",
        display_name_zh: "千问 Qwen3-ASR 0.6B（整句）",
        summary_en: "For mixed-language notes with English names and terms.",
        summary_zh: "适合夹杂英文人名和术语的中文笔记。",
        repository: "handy-computer/Qwen3-ASR-0.6B-gguf",
        revision: "e4e16599b900eb0cb36e524514756bb92eb092b7",
        filename: "Qwen3-ASR-0.6B-Q8_0.gguf",
        bytes: 850_423_456,
        sha256: "f081b2d5e23bd669d92cc331d722a8a0681943b8e6f34b48996fd5c319b5acd8",
        streaming: false,
        license: "Apache-2.0",
    },
    ModelDescriptor {
        id: NEMOTRON_MODEL_ID,
        display_name_en: "Nemotron 3.5 Streaming 0.6B",
        display_name_zh: "Nemotron 3.5 流式 0.6B",
        summary_en: "For following your words as you speak.",
        summary_zh: "适合边说边看转写内容。",
        repository: "handy-computer/nemotron-3.5-asr-streaming-0.6b-gguf",
        revision: "6d44e540bc31b0de1dbe174a3cea87f53a7f22fb",
        filename: "nemotron-3.5-asr-streaming-0.6b-Q8_0.gguf",
        bytes: 751_094_240,
        sha256: "b94545b313b3223fda7b2857a52681da813935c2127643d1e9ff0c23d988089c",
        streaming: true,
        license: "NVIDIA Open Model",
    },
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelOrigin {
    Managed,
    SharedCache,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelStatus {
    Ready { path: PathBuf, origin: ModelOrigin },
    NotInstalled { required_bytes: u64 },
    Corrupted { path: PathBuf, reason: String },
}

#[derive(Clone, Debug)]
pub struct ModelRegistry {
    managed_root: PathBuf,
    shared_hf_hub: PathBuf,
    catalog: Vec<ModelDescriptor>,
}

impl ModelRegistry {
    pub fn default_macos() -> Result<Self> {
        let home = PathBuf::from(std::env::var_os("HOME").context("HOME is not set")?);
        Ok(Self::new(
            crate::app_data_dir()?.join("models"),
            home.join(".cache/huggingface/hub"),
        ))
    }

    pub fn new(managed_root: PathBuf, shared_hf_hub: PathBuf) -> Self {
        Self {
            managed_root,
            shared_hf_hub,
            catalog: V1_CATALOG.to_vec(),
        }
    }

    pub fn with_catalog(
        managed_root: PathBuf,
        shared_hf_hub: PathBuf,
        catalog: Vec<ModelDescriptor>,
    ) -> Self {
        Self {
            managed_root,
            shared_hf_hub,
            catalog,
        }
    }

    pub fn list_catalog(&self) -> &[ModelDescriptor] {
        &self.catalog
    }

    pub fn descriptor(&self, model_id: &str) -> Option<&ModelDescriptor> {
        self.catalog.iter().find(|m| m.id == model_id)
    }

    pub fn managed_path(&self, desc: &ModelDescriptor) -> PathBuf {
        self.managed_root.join(desc.id).join(desc.filename)
    }

    pub fn shared_cache_path(&self, desc: &ModelDescriptor) -> PathBuf {
        let repo_dir = format!("models--{}", desc.repository.replace('/', "--"));
        self.shared_hf_hub
            .join(repo_dir)
            .join("snapshots")
            .join(desc.revision)
            .join(desc.filename)
    }

    /// Quick status check (checks exact byte length; optionally verifies full SHA-256).
    pub fn status(&self, model_id: &str, verify_digest: bool) -> Result<ModelStatus> {
        let desc = self
            .descriptor(model_id)
            .with_context(|| format!("Unknown model id: {model_id}"))?;

        let managed = self.managed_path(desc);
        if managed.is_file() {
            return Ok(
                match verify_file(&managed, desc.bytes, desc.sha256, verify_digest) {
                    Ok(()) => ModelStatus::Ready {
                        path: managed,
                        origin: ModelOrigin::Managed,
                    },
                    Err(e) => ModelStatus::Corrupted {
                        path: managed,
                        reason: e.to_string(),
                    },
                },
            );
        }

        let shared = self.shared_cache_path(desc);
        if shared.is_file() {
            return Ok(
                match verify_file(&shared, desc.bytes, desc.sha256, verify_digest) {
                    Ok(()) => ModelStatus::Ready {
                        path: shared,
                        origin: ModelOrigin::SharedCache,
                    },
                    Err(e) => ModelStatus::Corrupted {
                        path: shared,
                        reason: e.to_string(),
                    },
                },
            );
        }

        Ok(ModelStatus::NotInstalled {
            required_bytes: desc.bytes,
        })
    }

    /// Stages bytes from any `Read` stream into `<managed>.part`, checks byte count
    /// and SHA-256, then atomically renames into place. Canceling or failing cleans up
    /// the `.part` file without touching any existing valid model.
    pub fn stage_from_reader<R: Read>(
        &self,
        model_id: &str,
        mut reader: R,
        cancel: &Arc<AtomicBool>,
        mut on_progress: impl FnMut(u64, u64),
    ) -> Result<PathBuf> {
        let desc = self
            .descriptor(model_id)
            .with_context(|| format!("Unknown model id: {model_id}"))?;
        let dest = self.managed_path(desc);
        let parent = dest.parent().context("Invalid destination")?;
        fs::create_dir_all(parent)?;

        let part = dest.with_extension("gguf.part");
        let _ = fs::remove_file(&part);

        let result = (|| -> Result<PathBuf> {
            let mut file = File::create(&part)?;
            let mut hasher = Sha256::new();
            let mut buf = [0u8; 64 * 1024];
            let mut written: u64 = 0;

            loop {
                if cancel.load(Ordering::Relaxed) {
                    bail!("Download cancelled");
                }
                let n = reader.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                ensure!(
                    n as u64 <= desc.bytes - written,
                    "Download exceeds pinned size"
                );
                file.write_all(&buf[..n])?;
                hasher.update(&buf[..n]);
                written += n as u64;
                on_progress(written, desc.bytes);
            }
            file.sync_all()?;
            drop(file);

            ensure!(
                written == desc.bytes,
                "Byte length mismatch: got {written}, expected {}",
                desc.bytes
            );
            let digest = hex_lower(&hasher.finalize());
            ensure!(
                digest == desc.sha256,
                "SHA-256 mismatch: got {digest}, expected {}",
                desc.sha256
            );

            ensure!(!cancel.load(Ordering::Relaxed), "Download cancelled");
            fs::rename(&part, &dest)?;
            Ok(dest)
        })();

        if result.is_err() {
            let _ = fs::remove_file(&part);
        }
        result
    }

    /// Removes ONLY ChimeIn-owned managed files; never deletes shared third-party caches.
    pub fn remove_managed(&self, model_id: &str) -> Result<bool> {
        let desc = self
            .descriptor(model_id)
            .with_context(|| format!("Unknown model id: {model_id}"))?;
        let dest = self.managed_path(desc);
        let part = dest.with_extension("gguf.part");
        let _ = fs::remove_file(&part);
        if dest.is_file() {
            fs::remove_file(&dest)?;
            Ok(true)
        } else {
            Ok(false)
        }
    }
}

pub fn verify_file(
    path: &Path,
    expected_bytes: u64,
    expected_sha256: &str,
    verify_digest: bool,
) -> Result<()> {
    let meta = fs::metadata(path)?;
    ensure!(
        meta.len() == expected_bytes,
        "Size mismatch: got {}, expected {expected_bytes}",
        meta.len()
    );
    if verify_digest {
        let mut file = File::open(path)?;
        let mut hasher = Sha256::new();
        let mut buf = [0u8; 64 * 1024];
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
        }
        let digest = hex_lower(&hasher.finalize());
        ensure!(
            digest == expected_sha256,
            "SHA-256 mismatch: got {digest}, expected {expected_sha256}"
        );
    }
    Ok(())
}

fn hex_lower(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn test_catalog() -> (Vec<ModelDescriptor>, Vec<u8>) {
        let payload = b"chimein-verified-weights-v1".to_vec();
        let digest = hex_lower(&Sha256::digest(&payload));
        let digest_leaked: &'static str = Box::leak(digest.into_boxed_str());
        (
            vec![ModelDescriptor {
                id: "test-model",
                display_name_en: "Test Model",
                display_name_zh: "测试模型",
                summary_en: "Test",
                summary_zh: "测试",
                repository: "handy-computer/test-gguf",
                revision: "rev123",
                filename: "test-Q8_0.gguf",
                bytes: payload.len() as u64,
                sha256: digest_leaked,
                streaming: false,
                license: "Apache-2.0",
            }],
            payload,
        )
    }

    #[test]
    fn reuses_verified_shared_cache_and_never_deletes_it() {
        let tmp = tempfile::tempdir().unwrap();
        let managed = tmp.path().join("managed");
        let shared = tmp.path().join("hf");
        let (cat, payload) = test_catalog();
        let reg = ModelRegistry::with_catalog(managed, shared, cat);

        assert!(matches!(
            reg.status("test-model", true).unwrap(),
            ModelStatus::NotInstalled { .. }
        ));

        let shared_file = reg.shared_cache_path(&reg.list_catalog()[0]);
        fs::create_dir_all(shared_file.parent().unwrap()).unwrap();
        fs::write(&shared_file, &payload).unwrap();

        assert_eq!(
            reg.status("test-model", true).unwrap(),
            ModelStatus::Ready {
                path: shared_file.clone(),
                origin: ModelOrigin::SharedCache
            }
        );

        // Removing managed must leave shared cache untouched (M84)
        assert!(!reg.remove_managed("test-model").unwrap());
        assert!(shared_file.is_file());
    }

    #[test]
    fn rejects_corrupt_digest_and_wrong_length_and_cleans_part_file() {
        let tmp = tempfile::tempdir().unwrap();
        let (cat, payload) = test_catalog();
        let reg =
            ModelRegistry::with_catalog(tmp.path().join("managed"), tmp.path().join("hf"), cat);
        let cancel = Arc::new(AtomicBool::new(false));

        // Corrupt bytes of same length
        let mut corrupt = payload.clone();
        corrupt[0] ^= 0xff;
        assert!(reg
            .stage_from_reader("test-model", Cursor::new(corrupt), &cancel, |_, _| {})
            .is_err());
        assert!(matches!(
            reg.status("test-model", true).unwrap(),
            ModelStatus::NotInstalled { .. }
        ));

        // Truncated download
        assert!(reg
            .stage_from_reader("test-model", Cursor::new(&payload[..5]), &cancel, |_, _| {})
            .is_err());

        // Canceled download
        let cancelled = Arc::new(AtomicBool::new(true));
        assert!(reg
            .stage_from_reader("test-model", Cursor::new(&payload), &cancelled, |_, _| {})
            .is_err());

        // Valid atomic download succeeds & reports progress
        let mut saw_progress = false;
        let path = reg
            .stage_from_reader("test-model", Cursor::new(&payload), &cancel, |w, t| {
                if w == t {
                    saw_progress = true;
                }
            })
            .unwrap();
        assert!(saw_progress);
        assert_eq!(
            reg.status("test-model", true).unwrap(),
            ModelStatus::Ready {
                path: path.clone(),
                origin: ModelOrigin::Managed
            }
        );

        // A failed replacement must preserve the verified file, even on late cancellation.
        let mut oversized = payload.clone();
        oversized.push(0);
        assert!(reg
            .stage_from_reader("test-model", Cursor::new(oversized), &cancel, |_, _| {})
            .is_err());
        assert!(reg
            .stage_from_reader("test-model", Cursor::new(&payload), &cancel, |_, _| {
                cancel.store(true, Ordering::Relaxed);
            })
            .is_err());
        assert!(!path.with_extension("gguf.part").exists());
        assert_eq!(fs::read(&path).unwrap(), payload);

        // Removing managed file succeeds cleanly
        assert!(reg.remove_managed("test-model").unwrap());
        assert!(!path.exists());
    }
}
