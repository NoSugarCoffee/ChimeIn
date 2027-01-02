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
pub const QWEN_1_7B_MODEL_ID: &str = "qwen3-asr-1.7b";
pub const SENSEVOICE_SMALL_MODEL_ID: &str = "sensevoice-small";
pub const PARAKEET_EN_MODEL_ID: &str = "parakeet-tdt-0.6b-v2";
pub const NEMOTRON_MODEL_ID: &str = "nemotron-3.5-streaming-0.6b";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LanguageScope {
    MixedZhEn,
    PrimarilyZh,
    EnglishOnly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelBenchmark {
    /// Pinned catalog revision this local benchmark applies to.
    pub revision: &'static str,
    /// Relative quality tier (1..=4) derived from local Apple Silicon Q8_0 tests.
    pub quality_tier: u8,
    /// Relative speed tier (1..=4) derived from local Apple Silicon median latency.
    pub speed_tier: u8,
    /// Local measured accuracy in tenths of a percent (`1000 - error_rate_tenths`, e.g. `924` = 92.4%).
    pub accuracy_tenths: u16,
    /// Median post-release inference wait in milliseconds (Apple M5 Metal, Q8_0).
    pub median_latency_ms: u32,
    pub quality_note_zh: &'static str,
    pub quality_note_en: &'static str,
    pub detail_zh: &'static str,
    pub detail_en: &'static str,
}

impl ModelBenchmark {
    /// Proportional bar fill (`0.10..=1.0`) on `[70%, 100%]` measured accuracy.
    pub fn quality_bar_ratio(&self) -> f32 {
        ((self.accuracy_tenths as f32 - 700.0) / 300.0).clamp(0.10, 1.0)
    }

    /// Proportional log-speed bar fill (`0.15..=1.0`) from `30 ms` (fastest) to `1000 ms`.
    pub fn speed_bar_ratio(&self) -> f32 {
        let ln_min = 30.0_f32.ln();
        let ln_max = 1000.0_f32.ln();
        let ms = (self.median_latency_ms.max(1)) as f32;
        (1.0 - (ms.ln() - ln_min) / (ln_max - ln_min)).clamp(0.15, 1.0)
    }

    pub fn formatted_accuracy(&self) -> String {
        format!(
            "{}.{}%",
            self.accuracy_tenths / 10,
            self.accuracy_tenths % 10
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelDescriptor {
    pub id: &'static str,
    pub short_name: &'static str,
    pub display_name_en: &'static str,
    pub display_name_zh: &'static str,
    pub role_badge_en: Option<&'static str>,
    pub role_badge_zh: Option<&'static str>,
    pub tagline_en: &'static str,
    pub tagline_zh: &'static str,
    pub summary_en: &'static str,
    pub summary_zh: &'static str,
    pub repository: &'static str,
    pub revision: &'static str,
    pub filename: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
    pub streaming: bool,
    pub experimental_live_preview: bool,
    pub language_scope: LanguageScope,
    /// Explicit language hint for transcribe.cpp (`None` uses model auto-detection).
    pub default_language: Option<&'static str>,
    pub license: &'static str,
    pub benchmark: ModelBenchmark,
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

    pub fn formatted_size(&self) -> String {
        format_disk_bytes(self.bytes)
    }

    pub fn benchmark_matches_revision(&self) -> bool {
        self.benchmark.revision == self.revision
    }
}

pub const V1_CATALOG: &[ModelDescriptor] = &[
    ModelDescriptor {
        id: QWEN_MODEL_ID,
        short_name: "Qwen3-ASR 0.6B",
        display_name_en: "Qwen3-ASR 0.6B",
        display_name_zh: "Qwen3-ASR 0.6B",
        role_badge_en: Some("Default"),
        role_badge_zh: Some("默认"),
        tagline_en: "Default · Balanced ZH–EN",
        tagline_zh: "默认 · 中英混说均衡",
        summary_en: "Default choice balancing mixed Chinese–English accuracy, speed and size.",
        summary_zh: "默认推荐，兼顾中英混说准确度、速度与体积。",
        repository: "handy-computer/Qwen3-ASR-0.6B-gguf",
        revision: "e4e16599b900eb0cb36e524514756bb92eb092b7",
        filename: "Qwen3-ASR-0.6B-Q8_0.gguf",
        bytes: 850_423_456,
        sha256: "f081b2d5e23bd669d92cc331d722a8a0681943b8e6f34b48996fd5c319b5acd8",
        streaming: false,
        experimental_live_preview: true,
        language_scope: LanguageScope::MixedZhEn,
        default_language: None,
        license: "Apache-2.0",
        benchmark: ModelBenchmark {
            revision: "e4e16599b900eb0cb36e524514756bb92eb092b7",
            quality_tier: 3,
            speed_tier: 3,
            accuracy_tenths: 924,
            median_latency_ms: 170,
            quality_note_zh: "92.4%",
            quality_note_en: "92.4%",
            detail_zh: "英文词 33/39",
            detail_en: "33/39 English words",
        },
    },
    ModelDescriptor {
        id: QWEN_1_7B_MODEL_ID,
        short_name: "Qwen3-ASR 1.7B",
        display_name_en: "Qwen3-ASR 1.7B",
        display_name_zh: "Qwen3-ASR 1.7B",
        role_badge_en: Some("High accuracy"),
        role_badge_zh: Some("高准度"),
        tagline_en: "High accuracy · Mixed ZH–EN",
        tagline_zh: "高准度 · 中英混说",
        summary_en: "Highest accuracy for mixed speech and technical terms, with larger size and slower finish.",
        summary_zh: "中英混说与技术术语准确度最高，换取更大体积与稍长等待。",
        repository: "handy-computer/Qwen3-ASR-1.7B-gguf",
        revision: "92282af1610a2db19d66f2bef1e260f5deca782d",
        filename: "Qwen3-ASR-1.7B-Q8_0.gguf",
        bytes: 2_185_030_624,
        sha256: "9a0d81792dfea2d5f278b8a63deb3ea6e02139ce42c2301f32ea19c4f77526b7",
        streaming: false,
        experimental_live_preview: false,
        language_scope: LanguageScope::MixedZhEn,
        default_language: None,
        license: "Apache-2.0",
        benchmark: ModelBenchmark {
            revision: "92282af1610a2db19d66f2bef1e260f5deca782d",
            quality_tier: 4,
            speed_tier: 2,
            accuracy_tenths: 939,
            median_latency_ms: 497,
            quality_note_zh: "93.9%",
            quality_note_en: "93.9%",
            detail_zh: "英文词 33/39 · 技术句 14/14",
            detail_en: "33/39 English · 14/14 tech",
        },
    },
    ModelDescriptor {
        id: SENSEVOICE_SMALL_MODEL_ID,
        short_name: "SenseVoice Small",
        display_name_en: "SenseVoice Small",
        display_name_zh: "SenseVoice Small",
        role_badge_en: Some("Ultra-fast"),
        role_badge_zh: Some("超轻极速"),
        tagline_en: "Ultra-light & fast · Mainly Chinese",
        tagline_zh: "超轻极速 · 偏纯中文",
        summary_en: "Smallest and fastest with Simplified Chinese punctuation; weaker on mixed English words.",
        summary_zh: "体积最小、出字最快，带全简体标点；混说英文词偏弱。",
        repository: "handy-computer/SenseVoiceSmall-gguf",
        revision: "4a08b8e900b38a977e32eb08d5d0697d6e72ba04",
        filename: "SenseVoiceSmall-Q8_0.gguf",
        bytes: 252_684_608,
        sha256: "6c759ee4c9748c9b3f7a5a60ca74f0f7e685fb9d45d1378fce7cfd62f59adf29",
        streaming: false,
        experimental_live_preview: false,
        language_scope: LanguageScope::PrimarilyZh,
        default_language: None,
        license: "FunASR License v1.1",
        benchmark: ModelBenchmark {
            revision: "4a08b8e900b38a977e32eb08d5d0697d6e72ba04",
            quality_tier: 2,
            speed_tier: 4,
            accuracy_tenths: 862,
            median_latency_ms: 37,
            quality_note_zh: "86.2%",
            quality_note_en: "86.2%",
            detail_zh: "全简体标点 · 英文词 21/39（偏弱）",
            detail_en: "Simplified ZH · 21/39 English (weaker)",
        },
    },
    ModelDescriptor {
        id: PARAKEET_EN_MODEL_ID,
        short_name: "Parakeet TDT 0.6B v2",
        display_name_en: "Parakeet TDT 0.6B v2",
        display_name_zh: "Parakeet TDT 0.6B v2",
        role_badge_en: Some("Best EN"),
        role_badge_zh: Some("英文推荐"),
        tagline_en: "Best for English · English only",
        tagline_zh: "纯英文推荐 · 仅英文",
        summary_en: "Best for English-only dictation with full punctuation, casing and numbers.",
        summary_zh: "纯英文听写首选，标点、大小写与数字完整；仅支持英文。",
        repository: "handy-computer/parakeet-tdt-0.6b-v2-gguf",
        revision: "07cee0616125a08ef619729bb47f40ef747e4bc4",
        filename: "parakeet-tdt-0.6b-v2-Q8_0.gguf",
        bytes: 729_574_912,
        sha256: "f0d0e99cebb6d3b83f1f7069b82b5d3c2e39a54545b0da039cb4bafd9c4e5caa",
        streaming: false,
        experimental_live_preview: false,
        language_scope: LanguageScope::EnglishOnly,
        default_language: Some("en"),
        license: "CC-BY-4.0",
        benchmark: ModelBenchmark {
            revision: "07cee0616125a08ef619729bb47f40ef747e4bc4",
            quality_tier: 4,
            speed_tier: 4,
            accuracy_tenths: 983,
            median_latency_ms: 57,
            quality_note_zh: "98.3%",
            quality_note_en: "98.3%",
            detail_zh: "术语 19/20 · 标点大小写数字全齐",
            detail_en: "19/20 terms · Punctuation, casing & numbers",
        },
    },
    ModelDescriptor {
        id: NEMOTRON_MODEL_ID,
        short_name: "Nemotron 3.5 Streaming",
        display_name_en: "Nemotron 3.5 Streaming 0.6B",
        display_name_zh: "Nemotron 3.5 流式 0.6B",
        role_badge_en: None,
        role_badge_zh: None,
        tagline_en: "Supports Live Preview",
        tagline_zh: "支持实时预览",
        summary_en: "Shows words as you speak via Live Preview; higher mixed error rate and fewer English words.",
        summary_zh: "支持边说边出字实时预览；中英混说错误率较高且英文词保留较少。",
        repository: "handy-computer/nemotron-3.5-asr-streaming-0.6b-gguf",
        revision: "6d44e540bc31b0de1dbe174a3cea87f53a7f22fb",
        filename: "nemotron-3.5-asr-streaming-0.6b-Q8_0.gguf",
        bytes: 751_094_240,
        sha256: "b94545b313b3223fda7b2857a52681da813935c2127643d1e9ff0c23d988089c",
        streaming: true,
        experimental_live_preview: false,
        language_scope: LanguageScope::MixedZhEn,
        default_language: None,
        license: "OpenMDW-1.1",
        benchmark: ModelBenchmark {
            revision: "6d44e540bc31b0de1dbe174a3cea87f53a7f22fb",
            quality_tier: 1,
            speed_tier: 3,
            accuracy_tenths: 761,
            median_latency_ms: 92,
            quality_note_zh: "76.1%",
            quality_note_en: "76.1%",
            detail_zh: "英文词 14/39",
            detail_en: "14/39 English words",
        },
    },
];

/// Formats a byte count using decimal SI units matching macOS Finder and catalog sizes.
pub fn format_disk_bytes(bytes: u64) -> String {
    if bytes >= 1_000_000_000 {
        format!("{:.2} GB", bytes as f64 / 1_000_000_000.0)
    } else if bytes >= 1_000_000 {
        format!("{} MB", (bytes + 500_000) / 1_000_000)
    } else if bytes >= 1_000 {
        format!("{} KB", (bytes + 500) / 1_000)
    } else {
        format!("{bytes} B")
    }
}

/// Picks the preferred installed fallback model after uninstalling `uninstalled_id`.
/// Prefers the catalog default (`QWEN_MODEL_ID`) when installed, then catalog order.
pub fn preferred_fallback_model<'a>(
    catalog: &'a [ModelDescriptor],
    uninstalled_id: &str,
    is_installed: impl Fn(&str) -> bool,
) -> Option<&'a ModelDescriptor> {
    if uninstalled_id != QWEN_MODEL_ID {
        if let Some(default_desc) = catalog.iter().find(|m| m.id == QWEN_MODEL_ID) {
            if is_installed(default_desc.id) {
                return Some(default_desc);
            }
        }
    }
    catalog
        .iter()
        .find(|m| m.id != uninstalled_id && is_installed(m.id))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UninstallResult {
    pub removed: bool,
    pub freed_bytes: u64,
}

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

    pub fn managed_root(&self) -> &Path {
        &self.managed_root
    }

    pub fn descriptor(&self, model_id: &str) -> Option<&ModelDescriptor> {
        self.catalog.iter().find(|m| m.id == model_id)
    }

    pub fn managed_dir(&self, desc: &ModelDescriptor) -> PathBuf {
        self.managed_root.join(desc.id)
    }

    pub fn managed_path(&self, desc: &ModelDescriptor) -> PathBuf {
        self.managed_dir(desc).join(desc.filename)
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

    /// Computes actual bytes on disk inside `<managed_root>/<model_id>` without
    /// following symlinks or crossing outside `managed_root`.
    pub fn managed_disk_bytes(&self, model_id: &str) -> Result<u64> {
        let Some((_, canonical_model_dir)) = self.resolve_safe_managed_dir(model_id)? else {
            return Ok(0);
        };
        let (_, _, total_bytes) = collect_safe_managed_tree(&canonical_model_dir)?;
        Ok(total_bytes)
    }

    /// Selects the preferred fallback installed model after removing `uninstalled_id`.
    pub fn select_fallback_installed_model(
        &self,
        uninstalled_id: &str,
        verify_digest: bool,
    ) -> Option<&'static str> {
        preferred_fallback_model(&self.catalog, uninstalled_id, |id| {
            matches!(
                self.status(id, verify_digest),
                Ok(ModelStatus::Ready { .. })
            )
        })
        .map(|d| d.id)
    }

    /// Safely uninstalls ONLY ChimeIn-owned managed files and partial/temp download
    /// artifacts strictly inside `<managed_root>/<model_id>/`, removing the model
    /// directory once empty. Rejects symlinks and path traversal outside `managed_root`,
    /// and never touches shared third-party caches or other user data.
    pub fn uninstall_managed(&self, model_id: &str) -> Result<UninstallResult> {
        let Some((_, canonical_model_dir)) = self.resolve_safe_managed_dir(model_id)? else {
            return Ok(UninstallResult {
                removed: false,
                freed_bytes: 0,
            });
        };
        let (files, dirs, total_bytes) = collect_safe_managed_tree(&canonical_model_dir)?;
        let had_files = !files.is_empty();
        for file in files {
            fs::remove_file(&file)
                .with_context(|| format!("Failed to remove managed file {}", file.display()))?;
        }
        for dir in dirs.into_iter().rev() {
            fs::remove_dir(&dir)
                .with_context(|| format!("Failed to remove managed dir {}", dir.display()))?;
        }
        fs::remove_dir(&canonical_model_dir).with_context(|| {
            format!(
                "Failed to remove managed model dir {}",
                canonical_model_dir.display()
            )
        })?;
        Ok(UninstallResult {
            removed: had_files,
            freed_bytes: total_bytes,
        })
    }

    /// Removes ONLY ChimeIn-owned managed files; never deletes shared third-party caches.
    pub fn remove_managed(&self, model_id: &str) -> Result<bool> {
        self.uninstall_managed(model_id).map(|r| r.removed)
    }

    fn resolve_safe_managed_dir(&self, model_id: &str) -> Result<Option<(PathBuf, PathBuf)>> {
        validate_single_normal_segment(model_id)?;
        let desc = self
            .descriptor(model_id)
            .with_context(|| format!("Unknown model id: {model_id}"))?;
        validate_single_normal_segment(desc.id)?;
        validate_single_normal_segment(desc.filename)?;

        let root_meta = match fs::symlink_metadata(&self.managed_root) {
            Ok(meta) => meta,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(err.into()),
        };
        ensure!(
            !root_meta.file_type().is_symlink() && root_meta.is_dir(),
            "Refusing to access symlinked or non-directory managed models root"
        );
        let canonical_root = fs::canonicalize(&self.managed_root)?;

        let model_dir = self.managed_dir(desc);
        let dir_meta = match fs::symlink_metadata(&model_dir) {
            Ok(meta) => meta,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(err.into()),
        };
        ensure!(
            !dir_meta.file_type().is_symlink(),
            "Refusing to delete symlinked model directory outside managed storage"
        );
        ensure!(
            dir_meta.is_dir(),
            "Refusing to delete unexpected non-directory managed model entry"
        );
        let canonical_model_dir = fs::canonicalize(&model_dir)?;
        ensure!(
            canonical_model_dir.starts_with(&canonical_root)
                && canonical_model_dir != canonical_root,
            "Refusing to access path outside managed models directory"
        );
        Ok(Some((canonical_root, canonical_model_dir)))
    }
}

fn validate_single_normal_segment(segment: &str) -> Result<()> {
    ensure!(
        !segment.is_empty() && !segment.contains('/') && !segment.contains('\\'),
        "Invalid managed model path segment: {segment}"
    );
    let mut comps = Path::new(segment).components();
    ensure!(
        matches!(comps.next(), Some(std::path::Component::Normal(_))) && comps.next().is_none(),
        "Unsafe managed model path segment: {segment}"
    );
    Ok(())
}

fn collect_safe_managed_tree(
    canonical_model_dir: &Path,
) -> Result<(Vec<PathBuf>, Vec<PathBuf>, u64)> {
    let mut files = Vec::new();
    let mut dirs = Vec::new();
    let mut stack = vec![canonical_model_dir.to_path_buf()];
    let mut total_bytes: u64 = 0;

    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let path = entry.path();
            let meta = fs::symlink_metadata(&path)?;
            ensure!(
                !meta.file_type().is_symlink(),
                "Refusing to traverse or delete symlink inside managed model directory"
            );
            let canon = fs::canonicalize(&path)?;
            ensure!(
                canon.starts_with(canonical_model_dir) && canon != canonical_model_dir,
                "Refusing to access path escaping managed model directory"
            );
            if meta.is_dir() {
                dirs.push(canon.clone());
                stack.push(canon);
            } else if meta.is_file() {
                total_bytes = total_bytes.saturating_add(meta.len());
                files.push(canon);
            } else {
                bail!("Refusing to delete special file inside managed model directory");
            }
        }
    }
    Ok((files, dirs, total_bytes))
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
                short_name: "Test Model",
                display_name_en: "Test Model",
                display_name_zh: "测试模型",
                role_badge_en: None,
                role_badge_zh: None,
                tagline_en: "Test",
                tagline_zh: "测试",
                summary_en: "Test",
                summary_zh: "测试",
                repository: "handy-computer/test-gguf",
                revision: "rev123",
                filename: "test-Q8_0.gguf",
                bytes: payload.len() as u64,
                sha256: digest_leaked,
                streaming: false,
                experimental_live_preview: false,
                language_scope: LanguageScope::MixedZhEn,
                default_language: None,
                license: "Apache-2.0",
                benchmark: ModelBenchmark {
                    revision: "rev123",
                    quality_tier: 3,
                    speed_tier: 3,
                    accuracy_tenths: 920,
                    median_latency_ms: 100,
                    quality_note_zh: "92.0%",
                    quality_note_en: "92.0%",
                    detail_zh: "测试",
                    detail_en: "Test",
                },
            }],
            payload,
        )
    }

    #[test]
    fn curated_catalog_has_five_pinned_models_and_valid_metadata() {
        assert_eq!(V1_CATALOG.len(), 5);
        let ids: Vec<&str> = V1_CATALOG.iter().map(|m| m.id).collect();
        assert_eq!(
            ids,
            [
                QWEN_MODEL_ID,
                QWEN_1_7B_MODEL_ID,
                SENSEVOICE_SMALL_MODEL_ID,
                PARAKEET_EN_MODEL_ID,
                NEMOTRON_MODEL_ID,
            ]
        );
        let sizes: Vec<String> = V1_CATALOG.iter().map(|m| m.formatted_size()).collect();
        assert_eq!(sizes, ["850 MB", "2.19 GB", "253 MB", "730 MB", "751 MB"]);

        for m in V1_CATALOG {
            assert_eq!(m.sha256.len(), 64, "sha256 length for {}", m.id);
            assert!(
                m.sha256
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
                "lowercase hex sha256 for {}",
                m.id
            );
            assert!(
                m.benchmark_matches_revision(),
                "benchmark pinned to revision for {}",
                m.id
            );
            assert!((1..=4).contains(&m.benchmark.quality_tier));
            assert!((1..=4).contains(&m.benchmark.speed_tier));
            assert!((700..=1000).contains(&m.benchmark.accuracy_tenths));
            assert!((0.10..=1.0).contains(&m.benchmark.quality_bar_ratio()));
            assert!((0.15..=1.0).contains(&m.benchmark.speed_bar_ratio()));
            assert!(m.benchmark.median_latency_ms > 0);
            assert_eq!(m.streaming, m.id == NEMOTRON_MODEL_ID);
            assert_eq!(m.experimental_live_preview, m.id == QWEN_MODEL_ID);
            assert_eq!(
                m.default_language,
                (m.id == PARAKEET_EN_MODEL_ID).then_some("en")
            );
        }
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

        // Removing managed file succeeds cleanly and removes the model directory
        let outcome = reg.uninstall_managed("test-model").unwrap();
        assert!(outcome.removed);
        assert_eq!(outcome.freed_bytes, payload.len() as u64);
        assert!(!path.exists());
        assert!(!reg.managed_dir(&reg.list_catalog()[0]).exists());
    }

    #[test]
    fn format_disk_bytes_handles_bytes_kb_mb_and_gb() {
        assert_eq!(format_disk_bytes(0), "0 B");
        assert_eq!(format_disk_bytes(512), "512 B");
        assert_eq!(format_disk_bytes(12_400), "12 KB");
        assert_eq!(format_disk_bytes(252_684_608), "253 MB");
        assert_eq!(format_disk_bytes(850_423_456), "850 MB");
        assert_eq!(format_disk_bytes(2_185_030_624), "2.19 GB");
    }

    #[test]
    fn uninstall_managed_deletes_model_dir_and_partials_preserving_siblings_and_prefs() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path();
        let managed = data_dir.join("models");
        let shared = data_dir.join("hf");
        let prefs_file = data_dir.join("preferences.json");
        fs::write(&prefs_file, b"{\"schema_version\":2}").unwrap();

        let (mut cat, payload) = test_catalog();
        let mut second = cat[0].clone();
        second.id = "second-model";
        second.filename = "second-Q8_0.gguf";
        cat.push(second);

        let reg = ModelRegistry::with_catalog(managed.clone(), shared, cat);
        let first_desc = reg.descriptor("test-model").unwrap().clone();
        let second_desc = reg.descriptor("second-model").unwrap().clone();

        let first_path = reg.managed_path(&first_desc);
        let first_part = first_path.with_extension("gguf.part");
        let first_tmp = reg.managed_dir(&first_desc).join("download.tmp");
        fs::create_dir_all(first_path.parent().unwrap()).unwrap();
        fs::write(&first_path, &payload).unwrap();
        fs::write(&first_part, b"partial-bytes").unwrap();
        fs::write(&first_tmp, b"temp").unwrap();

        let second_path = reg.managed_path(&second_desc);
        fs::create_dir_all(second_path.parent().unwrap()).unwrap();
        fs::write(&second_path, &payload).unwrap();

        let expected_bytes = payload.len() as u64 + 13 + 4;
        assert_eq!(
            reg.managed_disk_bytes("test-model").unwrap(),
            expected_bytes
        );

        let res = reg.uninstall_managed("test-model").unwrap();
        assert!(res.removed);
        assert_eq!(res.freed_bytes, expected_bytes);
        assert!(!reg.managed_dir(&first_desc).exists());
        assert_eq!(reg.managed_disk_bytes("test-model").unwrap(), 0);
        assert!(matches!(
            reg.status("test-model", false).unwrap(),
            ModelStatus::NotInstalled { .. }
        ));

        // Sibling model and user preferences remain completely intact
        assert!(second_path.is_file());
        assert_eq!(fs::read(&second_path).unwrap(), payload);
        assert_eq!(fs::read(&prefs_file).unwrap(), b"{\"schema_version\":2}");
    }

    #[test]
    fn uninstall_managed_rejects_traversal_unknown_ids_and_symlinks() {
        let tmp = tempfile::tempdir().unwrap();
        let managed = tmp.path().join("models");
        let shared = tmp.path().join("hf");
        let outside_dir = tmp.path().join("outside");
        fs::create_dir_all(&managed).unwrap();
        fs::create_dir_all(&outside_dir).unwrap();
        let sentinel = outside_dir.join("keep.txt");
        fs::write(&sentinel, b"do-not-delete").unwrap();

        let (cat, payload) = test_catalog();
        let reg = ModelRegistry::with_catalog(managed.clone(), shared, cat);

        // Unknown / traversal IDs are rejected
        assert!(reg.uninstall_managed("").is_err());
        assert!(reg.uninstall_managed("..").is_err());
        assert!(reg.uninstall_managed("../outside").is_err());
        assert!(reg.uninstall_managed("test-model/../../outside").is_err());

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;

            // 1. Symlinked model directory pointing outside managed_root
            let model_dir = managed.join("test-model");
            symlink(&outside_dir, &model_dir).unwrap();
            assert!(reg.uninstall_managed("test-model").is_err());
            assert!(sentinel.is_file());
            fs::remove_file(&model_dir).unwrap();

            // 2. Symlink inside model directory pointing to outside file
            fs::create_dir_all(&model_dir).unwrap();
            let real_weight = model_dir.join("test-Q8_0.gguf");
            fs::write(&real_weight, &payload).unwrap();
            let evil_link = model_dir.join("escape.link");
            symlink(&sentinel, &evil_link).unwrap();
            assert!(reg.uninstall_managed("test-model").is_err());
            assert!(sentinel.is_file());
            assert!(real_weight.is_file());
            fs::remove_file(&evil_link).unwrap();
            fs::remove_file(&real_weight).unwrap();
            fs::remove_dir(&model_dir).unwrap();

            // 3. Symlinked managed_root itself
            let symlinked_root = tmp.path().join("models-link");
            symlink(&outside_dir, &symlinked_root).unwrap();
            let (cat2, _) = test_catalog();
            let reg2 = ModelRegistry::with_catalog(symlinked_root, tmp.path().join("hf2"), cat2);
            assert!(reg2.uninstall_managed("test-model").is_err());
            assert!(sentinel.is_file());
        }
    }

    #[test]
    fn select_fallback_installed_model_prefers_default_then_catalog_order() {
        let tmp = tempfile::tempdir().unwrap();
        let reg = ModelRegistry::new(tmp.path().join("models"), tmp.path().join("hf"));

        let stage_sized = |id: &str| {
            let desc = reg.descriptor(id).unwrap();
            let path = reg.managed_path(desc);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let f = File::create(&path).unwrap();
            f.set_len(desc.bytes).unwrap();
        };

        // No models installed
        assert_eq!(
            reg.select_fallback_installed_model(QWEN_MODEL_ID, false),
            None
        );

        // Install SenseVoice + Nemotron + Qwen 0.6B
        stage_sized(SENSEVOICE_SMALL_MODEL_ID);
        stage_sized(NEMOTRON_MODEL_ID);
        stage_sized(QWEN_MODEL_ID);

        // Uninstalling Nemotron prefers default Qwen 0.6B
        assert_eq!(
            reg.select_fallback_installed_model(NEMOTRON_MODEL_ID, false),
            Some(QWEN_MODEL_ID)
        );
        // Uninstalling default Qwen 0.6B falls back to next installed in catalog order (SenseVoice)
        assert_eq!(
            reg.select_fallback_installed_model(QWEN_MODEL_ID, false),
            Some(SENSEVOICE_SMALL_MODEL_ID)
        );

        // Remove Qwen & SenseVoice -> Nemotron is last remaining; uninstalling Nemotron yields None
        reg.uninstall_managed(QWEN_MODEL_ID).unwrap();
        reg.uninstall_managed(SENSEVOICE_SMALL_MODEL_ID).unwrap();
        assert_eq!(
            reg.select_fallback_installed_model(NEMOTRON_MODEL_ID, false),
            None
        );
    }
}
