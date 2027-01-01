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
        if self.bytes >= 1_000_000_000 {
            format!("{:.2} GB", self.bytes as f64 / 1_000_000_000.0)
        } else {
            format!("{} MB", self.decimal_mb())
        }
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

        // Removing managed file succeeds cleanly
        assert!(reg.remove_managed("test-model").unwrap());
        assert!(!path.exists());
    }
}
