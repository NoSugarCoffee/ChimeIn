//! SpeechRecognizer seam (`docs/architecture.md` §3.3).
//!
//! Decouples recognition engines from HUD display mode and host delivery.

use anyhow::Result;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Locality {
    Local,
    Cloud,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AsrCapabilities {
    pub id: String,
    pub native_streaming: bool,
    /// Model supports windowed incremental live preview using local re-decoding
    /// (for example Qwen3-ASR 0.6B incremental Live Preview).
    pub incremental_live_preview: bool,
    pub supports_hotwords: bool,
    pub locality: Locality,
}

impl AsrCapabilities {
    pub fn supports_live_preview(&self) -> bool {
        self.native_streaming || self.incremental_live_preview
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawTranscript {
    pub text: String,
    pub model_id: String,
}

pub trait SpeechRecognizer: Send + Sync {
    fn capabilities(&self) -> AsrCapabilities;
    fn transcribe_batch(&self, samples_16khz: &[f32]) -> Result<RawTranscript>;
}

/// Deterministic fake recognizer for seam tests without loading GGUF weights.
#[derive(Clone, Debug)]
pub struct FakeRecognizer {
    pub caps: AsrCapabilities,
    pub next_output: String,
}

impl SpeechRecognizer for FakeRecognizer {
    fn capabilities(&self) -> AsrCapabilities {
        self.caps.clone()
    }

    fn transcribe_batch(&self, _samples_16khz: &[f32]) -> Result<RawTranscript> {
        Ok(RawTranscript {
            text: self.next_output.clone(),
            model_id: self.caps.id.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capability_flags_govern_live_preview_honesty() {
        let batch = FakeRecognizer {
            caps: AsrCapabilities {
                id: "qwen3-asr-0.6b".into(),
                native_streaming: false,
                incremental_live_preview: true,
                supports_hotwords: false,
                locality: Locality::Local,
            },
            next_output: "今天先不要发布这个版本，等 Lisa 确认一下 API。".into(),
        };
        assert!(!batch.capabilities().native_streaming);
        assert!(batch.capabilities().incremental_live_preview);
        assert!(batch.capabilities().supports_live_preview());
        assert_eq!(batch.capabilities().locality, Locality::Local);
        let out = batch.transcribe_batch(&[0.0; 1600]).unwrap();
        assert!(out.text.contains("Lisa") && out.text.contains("API"));

        let batch_only = AsrCapabilities {
            id: "sensevoice-small".into(),
            native_streaming: false,
            incremental_live_preview: false,
            supports_hotwords: false,
            locality: Locality::Local,
        };
        assert!(!batch_only.supports_live_preview());
    }
}
