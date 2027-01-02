//! Cloud BYOK LLM Connections + Fail-Closed Per-Feature Privacy Consent (`F8`, `M118`).
//!
//! Invariants:
//! - Secrets (API keys) are NEVER stored in `ConnectionProfile` or JSON on disk.
//! - Saving or testing a connection NEVER enables cloud consent.
//! - Every cloud feature (`Organize`, `ProofreadEn`, `Translate`) has an independent
//!   default-off switch bound to the exact destination fingerprint (`kind|base_url|model`).
//! - Changing a connection's destination or deleting it invalidates affected grants.
//! - Legacy `local_ollama` profiles deserialize cleanly for backward compatibility
//!   without exposing Ollama creation in the UI.

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    OpenAiCompatible,
    Anthropic,
    /// Legacy variant retained strictly so older `connections.json` / `preferences.json`
    /// files load without crashing. The UI no longer offers creating Ollama connections.
    LocalOllama,
}

impl ProviderKind {
    /// Cloud protocols selectable in the BYOK connection editor.
    pub const CLOUD_KINDS: [Self; 2] = [Self::OpenAiCompatible, Self::Anthropic];

    pub fn display_name(self, is_zh: bool) -> &'static str {
        match (self, is_zh) {
            (Self::OpenAiCompatible, true) => "OpenAI 兼容接口",
            (Self::OpenAiCompatible, false) => "OpenAI-Compatible",
            (Self::Anthropic, true) => "Anthropic Claude",
            (Self::Anthropic, false) => "Anthropic Claude",
            (Self::LocalOllama, true) => "旧版回环连接",
            (Self::LocalOllama, false) => "Legacy Loopback",
        }
    }

    pub fn editable_cloud_kind(self) -> Self {
        match self {
            Self::Anthropic => Self::Anthropic,
            Self::OpenAiCompatible | Self::LocalOllama => Self::OpenAiCompatible,
        }
    }
}

/// Curated cloud BYOK provider presets offered in the connection editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProviderPreset {
    OpenRouter,
    OpenAi,
    DeepSeek,
    Gemini,
    CustomOpenAiCompatible,
}

impl ProviderPreset {
    pub const ALL: [Self; 5] = [
        Self::OpenRouter,
        Self::OpenAi,
        Self::DeepSeek,
        Self::Gemini,
        Self::CustomOpenAiCompatible,
    ];

    pub fn label(self, is_zh: bool) -> &'static str {
        match (self, is_zh) {
            (Self::OpenRouter, _) => "OpenRouter",
            (Self::OpenAi, _) => "OpenAI",
            (Self::DeepSeek, _) => "DeepSeek",
            (Self::Gemini, _) => "Gemini",
            (Self::CustomOpenAiCompatible, true) => "自定义兼容接口",
            (Self::CustomOpenAiCompatible, false) => "Custom OpenAI-Compatible",
        }
    }

    pub fn default_name(self) -> &'static str {
        match self {
            Self::OpenRouter => "OpenRouter",
            Self::OpenAi => "OpenAI",
            Self::DeepSeek => "DeepSeek",
            Self::Gemini => "Gemini",
            Self::CustomOpenAiCompatible => "Custom BYOK",
        }
    }

    pub fn default_kind(self) -> ProviderKind {
        ProviderKind::OpenAiCompatible
    }

    pub fn default_base_url(self) -> &'static str {
        match self {
            Self::OpenRouter => "https://openrouter.ai/api/v1",
            Self::OpenAi => "https://api.openai.com/v1",
            Self::DeepSeek => "https://api.deepseek.com/v1",
            Self::Gemini => "https://generativelanguage.googleapis.com/v1beta/openai",
            Self::CustomOpenAiCompatible => "",
        }
    }

    pub fn default_model(self) -> &'static str {
        match self {
            Self::OpenRouter => "google/gemini-3.8-flash",
            Self::OpenAi => "gpt-4.1-mini",
            Self::DeepSeek => "deepseek-chat",
            Self::Gemini => "gemini-3.8-flash",
            Self::CustomOpenAiCompatible => "",
        }
    }

    pub fn api_key_placeholder(self, kind: ProviderKind, is_zh: bool) -> &'static str {
        if kind == ProviderKind::Anthropic {
            return "sk-ant-...";
        }
        match self {
            Self::OpenRouter => "sk-or-v1-...",
            Self::OpenAi | Self::DeepSeek => "sk-...",
            Self::Gemini => "AIza...",
            Self::CustomOpenAiCompatible => {
                if is_zh {
                    "输入 API Key（仅存本机钥匙串）"
                } else {
                    "Enter API key (stored in Keychain only)"
                }
            }
        }
    }

    /// Low-latency recommended models shown as one-click chips (users may also type any model ID).
    pub fn recommended_models(self) -> &'static [&'static str] {
        match self {
            Self::OpenRouter => &[
                "google/gemini-3.8-flash",
                "openai/gpt-4.1-mini",
                "deepseek/deepseek-chat",
                "anthropic/claude-haiku-4.5",
            ],
            Self::OpenAi => &["gpt-4.1-mini", "gpt-4o-mini"],
            Self::DeepSeek => &["deepseek-chat", "deepseek-flash"],
            Self::Gemini => &["gemini-3.8-flash", "gemini-3.5-flash-lite"],
            Self::CustomOpenAiCompatible => &[],
        }
    }

    /// Infers the closest preset when editing an existing connection profile.
    pub fn detect(profile: &ConnectionProfile) -> Self {
        match url_hostname(&profile.normalized_base_url()).as_deref() {
            Some("openrouter.ai") => Self::OpenRouter,
            Some("api.openai.com") => Self::OpenAi,
            Some("api.deepseek.com") => Self::DeepSeek,
            Some("generativelanguage.googleapis.com") => Self::Gemini,
            _ => Self::CustomOpenAiCompatible,
        }
    }
}

fn has_embedded_credentials(url: &str) -> bool {
    let Some((_, rest)) = url.split_once("://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    authority.contains('@')
}

/// Returns the lowercase hostname of an `http`/`https` URL, ignoring userinfo and port.
fn url_hostname(url: &str) -> Option<String> {
    let rest = url.split_once("://")?.1;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let hostport = authority
        .rsplit_once('@')
        .map(|(_, host)| host)
        .unwrap_or(authority);
    let host = if let Some(inner) = hostport.strip_prefix('[') {
        inner.split(']').next().unwrap_or_default()
    } else {
        hostport.split(':').next().unwrap_or_default()
    };
    if host.is_empty() {
        None
    } else {
        Some(host.to_ascii_lowercase())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionProfile {
    pub id: String,
    pub name: String,
    pub kind: ProviderKind,
    pub base_url: String,
    pub model: String,
}

impl ConnectionProfile {
    pub fn normalized_base_url(&self) -> String {
        self.base_url.trim().trim_end_matches('/').to_owned()
    }

    /// Unique fingerprint of the remote destination. Any change invalidates prior consent (`M118`).
    pub fn destination_fingerprint(&self) -> String {
        format!(
            "{:?}|{}|{}",
            self.kind,
            self.normalized_base_url(),
            self.model.trim()
        )
    }

    /// True only when the endpoint targets local loopback (`127.0.0.1`, `localhost`, `[::1]`).
    pub fn is_local_loopback(&self) -> bool {
        let url = self.normalized_base_url().to_ascii_lowercase();
        let Some(rest) = url.strip_prefix("http://") else {
            return false;
        };
        let authority = rest.split('/').next().unwrap_or_default();
        ["127.0.0.1", "localhost", "[::1]"].iter().any(|host| {
            authority.strip_prefix(host).is_some_and(|tail| {
                tail.is_empty()
                    || tail
                        .strip_prefix(':')
                        .is_some_and(|port| port.parse::<u16>().is_ok())
            })
        })
    }

    pub fn requires_cloud_consent(&self) -> bool {
        !self.is_local_loopback()
    }

    pub fn validate(&self) -> Result<()> {
        if self.name.trim().is_empty() {
            bail!("Connection name cannot be empty");
        }
        let url = self.normalized_base_url();
        if url.contains(['|', '\\'])
            || url.chars().any(char::is_whitespace)
            || has_embedded_credentials(&url)
            || self.model.contains('|')
            || !(url.starts_with("https://") || url.starts_with("http://"))
        {
            bail!("Base URL must start with https:// or http:// without spaces or embedded credentials");
        }
        if self.kind == ProviderKind::LocalOllama && !self.is_local_loopback() {
            bail!("Local Ollama connection must point to localhost / 127.0.0.1");
        }
        if self.model.trim().is_empty() {
            bail!("Model name cannot be empty");
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionsStore {
    pub active_connection_id: Option<String>,
    pub connections: Vec<ConnectionProfile>,
}

impl ConnectionsStore {
    pub fn default_path() -> Result<PathBuf> {
        Ok(crate::app_data_dir()?.join("connections.json"))
    }

    pub fn load(path: &Path) -> Result<Self> {
        if !path.is_file() {
            return Ok(Self::default());
        }
        let raw = fs::read_to_string(path)?;
        Ok(serde_json::from_str(&raw)?)
    }

    pub fn save_atomic(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        fs::rename(&tmp, path)?;
        Ok(())
    }

    pub fn active(&self) -> Option<&ConnectionProfile> {
        let id = self.active_connection_id.as_deref()?;
        self.connections.iter().find(|c| c.id == id)
    }

    /// Upserts a connection. If its destination changed, automatically invalidates
    /// any cloud consent bound to the previous destination (`M118`).
    pub fn upsert(
        &mut self,
        profile: ConnectionProfile,
        consent: &mut PrivacyConsent,
    ) -> Result<()> {
        profile.validate()?;
        if let Some(existing) = self.connections.iter_mut().find(|c| c.id == profile.id) {
            if existing.destination_fingerprint() != profile.destination_fingerprint()
                && consent.authorized_connection_id.as_deref() == Some(profile.id.as_str())
            {
                consent.revoke_all();
            }
            *existing = profile.clone();
        } else {
            self.connections.push(profile.clone());
        }
        if self.active_connection_id.is_none() {
            self.active_connection_id = Some(profile.id);
        }
        Ok(())
    }

    pub fn set_active(&mut self, id: Option<String>, consent: &mut PrivacyConsent) {
        if self.active_connection_id != id {
            self.active_connection_id = id;
            // Switching active destination always requires explicit fresh consent
            if let Some(active) = self.active() {
                if consent.authorized_connection_id.as_deref() != Some(active.id.as_str())
                    || consent.authorized_destination_fingerprint.as_deref()
                        != Some(active.destination_fingerprint().as_str())
                {
                    consent.revoke_all();
                }
            } else {
                consent.revoke_all();
            }
        }
    }

    /// Removes a connection and immediately disables all dependent cloud consent (`M118`).
    pub fn remove(&mut self, id: &str, consent: &mut PrivacyConsent) -> bool {
        let before = self.connections.len();
        self.connections.retain(|c| c.id != id);
        if self.active_connection_id.as_deref() == Some(id) {
            self.active_connection_id = None;
        }
        if consent.authorized_connection_id.as_deref() == Some(id) {
            consent.revoke_all();
        }
        self.connections.len() != before
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConsentFeature {
    Organize,
    ProofreadEn,
    Translate,
}

/// Fail-closed per-feature cloud text transmission consent (`M118`).
/// All switches default to `false`; saving or testing a connection never flips them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrivacyConsent {
    pub allow_organize: bool,
    pub allow_proofread_en: bool,
    pub allow_translate: bool,
    pub authorized_connection_id: Option<String>,
    pub authorized_destination_fingerprint: Option<String>,
}

impl PrivacyConsent {
    pub fn set_feature_consent(
        &mut self,
        feature: ConsentFeature,
        enabled: bool,
        conn: &ConnectionProfile,
    ) {
        let fp = conn.destination_fingerprint();
        if enabled
            && (self.authorized_connection_id.as_deref() != Some(conn.id.as_str())
                || self.authorized_destination_fingerprint.as_deref() != Some(fp.as_str()))
        {
            self.revoke_all();
            self.authorized_connection_id = Some(conn.id.clone());
            self.authorized_destination_fingerprint = Some(fp);
        }
        match feature {
            ConsentFeature::Organize => self.allow_organize = enabled,
            ConsentFeature::ProofreadEn => self.allow_proofread_en = enabled,
            ConsentFeature::Translate => self.allow_translate = enabled,
        }
        if !self.any_cloud_enabled() {
            self.authorized_connection_id = None;
            self.authorized_destination_fingerprint = None;
        }
    }

    pub fn clear_feature_consent(&mut self, feature: ConsentFeature) {
        match feature {
            ConsentFeature::Organize => self.allow_organize = false,
            ConsentFeature::ProofreadEn => self.allow_proofread_en = false,
            ConsentFeature::Translate => self.allow_translate = false,
        }
        if !self.any_cloud_enabled() {
            self.authorized_connection_id = None;
            self.authorized_destination_fingerprint = None;
        }
    }

    pub fn authorized_features(&self, conn: &ConnectionProfile) -> Vec<ConsentFeature> {
        if !conn.requires_cloud_consent() {
            return Vec::new();
        }
        [
            ConsentFeature::Organize,
            ConsentFeature::ProofreadEn,
            ConsentFeature::Translate,
        ]
        .into_iter()
        .filter(|&f| self.is_authorized(f, conn))
        .collect()
    }

    pub fn authorized_count(&self, conn: &ConnectionProfile) -> usize {
        self.authorized_features(conn).len()
    }

    pub fn revoke_all(&mut self) {
        self.allow_organize = false;
        self.allow_proofread_en = false;
        self.allow_translate = false;
        self.authorized_connection_id = None;
        self.authorized_destination_fingerprint = None;
    }

    /// Returns `true` ONLY if `conn` is loopback local OR explicit consent is active
    /// for both `feature` AND the exact `conn` destination fingerprint.
    pub fn is_authorized(&self, feature: ConsentFeature, conn: &ConnectionProfile) -> bool {
        if !conn.requires_cloud_consent() {
            return true;
        }
        let id_ok = self.authorized_connection_id.as_deref() == Some(conn.id.as_str());
        let fp_ok = self.authorized_destination_fingerprint.as_deref()
            == Some(conn.destination_fingerprint().as_str());
        if !(id_ok && fp_ok) {
            return false;
        }
        match feature {
            ConsentFeature::Organize => self.allow_organize,
            ConsentFeature::ProofreadEn => self.allow_proofread_en,
            ConsentFeature::Translate => self.allow_translate,
        }
    }

    pub fn any_cloud_enabled(&self) -> bool {
        self.allow_organize || self.allow_proofread_en || self.allow_translate
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_byok() -> ConnectionProfile {
        ConnectionProfile {
            id: "openai-1".into(),
            name: "My OpenAI".into(),
            kind: ProviderKind::OpenAiCompatible,
            base_url: "https://api.openai.com/v1".into(),
            model: "gpt-4o-mini".into(),
        }
    }

    /// M118: Connect, authorize translation only, change destination, revoke, remove & reconnect.
    #[test]
    fn fail_closed_per_feature_consent_lifecycle() {
        let mut store = ConnectionsStore::default();
        let mut consent = PrivacyConsent::default();

        // Adding a connection NEVER grants implicit consent
        let conn = sample_byok();
        store.upsert(conn.clone(), &mut consent).unwrap();
        assert!(!consent.is_authorized(ConsentFeature::Organize, &conn));
        assert!(!consent.is_authorized(ConsentFeature::ProofreadEn, &conn));
        assert!(!consent.is_authorized(ConsentFeature::Translate, &conn));

        // Authorize Translate ONLY
        consent.set_feature_consent(ConsentFeature::Translate, true, &conn);
        assert!(consent.is_authorized(ConsentFeature::Translate, &conn));
        assert!(!consent.is_authorized(ConsentFeature::Organize, &conn));
        assert!(!consent.is_authorized(ConsentFeature::ProofreadEn, &conn));

        // Changing destination model invalidates active consent immediately
        let mut changed = conn.clone();
        changed.model = "gpt-4.1-mini".into();
        store.upsert(changed.clone(), &mut consent).unwrap();
        assert!(!consent.is_authorized(ConsentFeature::Translate, &changed));
        assert!(!consent.any_cloud_enabled());

        // Re-authorize Translate, then remove connection -> all cloud grants cleared
        consent.set_feature_consent(ConsentFeature::Translate, true, &changed);
        assert!(consent.is_authorized(ConsentFeature::Translate, &changed));
        assert!(store.remove("openai-1", &mut consent));
        assert!(!consent.any_cloud_enabled());

        // Reconnecting starts with all cloud permissions OFF
        store.upsert(changed.clone(), &mut consent).unwrap();
        assert!(!consent.is_authorized(ConsentFeature::Translate, &changed));
    }

    #[test]
    fn local_loopback_ollama_needs_no_cloud_consent() {
        let local = ConnectionProfile {
            id: "ollama".into(),
            name: "Local Ollama".into(),
            kind: ProviderKind::LocalOllama,
            base_url: "http://127.0.0.1:11434/v1".into(),
            model: "qwen2.5:3b".into(),
        };
        local.validate().unwrap();
        let consent = PrivacyConsent::default();
        assert!(!local.requires_cloud_consent());
        assert!(consent.is_authorized(ConsentFeature::Organize, &local));
    }

    #[test]
    fn cloud_presets_put_openrouter_first_and_exclude_ollama() {
        assert!(!ProviderKind::CLOUD_KINDS.contains(&ProviderKind::LocalOllama));
        assert_eq!(ProviderPreset::ALL[0], ProviderPreset::OpenRouter);
        assert_eq!(ProviderPreset::OpenRouter.default_name(), "OpenRouter");
        assert_eq!(
            ProviderPreset::OpenRouter.default_base_url(),
            "https://openrouter.ai/api/v1"
        );
        assert_eq!(
            ProviderPreset::OpenRouter.api_key_placeholder(ProviderKind::OpenAiCompatible, true),
            "sk-or-v1-..."
        );
        assert_eq!(
            ProviderPreset::OpenRouter.default_model(),
            "google/gemini-3.8-flash"
        );
        assert_eq!(
            ProviderPreset::OpenRouter.recommended_models(),
            &[
                "google/gemini-3.8-flash",
                "openai/gpt-4.1-mini",
                "deepseek/deepseek-chat",
                "anthropic/claude-haiku-4.5",
            ]
        );
        assert_eq!(
            ProviderPreset::DeepSeek.recommended_models(),
            &["deepseek-chat", "deepseek-flash"]
        );
        assert_eq!(ProviderPreset::Gemini.default_model(), "gemini-3.8-flash");
        assert_eq!(
            ProviderPreset::Gemini.recommended_models(),
            &["gemini-3.8-flash", "gemini-3.5-flash-lite"]
        );

        for preset in [
            ProviderPreset::OpenRouter,
            ProviderPreset::OpenAi,
            ProviderPreset::DeepSeek,
            ProviderPreset::Gemini,
        ] {
            let profile = ConnectionProfile {
                id: format!("preset-{preset:?}"),
                name: preset.default_name().into(),
                kind: preset.default_kind(),
                base_url: preset.default_base_url().into(),
                model: preset.default_model().into(),
            };
            profile.validate().unwrap();
            assert!(profile.requires_cloud_consent());
            assert_eq!(ProviderPreset::detect(&profile), preset);
        }

        let custom = ConnectionProfile {
            id: "custom-1".into(),
            name: "My Proxy".into(),
            kind: ProviderKind::OpenAiCompatible,
            base_url: "https://llm.example.com/v1".into(),
            model: "custom/model-1".into(),
        };
        assert_eq!(
            ProviderPreset::detect(&custom),
            ProviderPreset::CustomOpenAiCompatible
        );

        for (base_url, expected) in [
            ("https://OpenRouter.ai/api/v1", ProviderPreset::OpenRouter),
            (
                "https://proxy.example/v1/openrouter.ai",
                ProviderPreset::CustomOpenAiCompatible,
            ),
            (
                "https://openrouter.ai.attacker.test/api/v1",
                ProviderPreset::CustomOpenAiCompatible,
            ),
            (
                "https://llm.example.com/v1?host=api.openai.com",
                ProviderPreset::CustomOpenAiCompatible,
            ),
            (
                "https://OpenRouter.ai:443/api/v1",
                ProviderPreset::OpenRouter,
            ),
            (
                "https://my-deepseek-proxy.example.com/v1",
                ProviderPreset::CustomOpenAiCompatible,
            ),
            (
                "https://user:pass@api.deepseek.com/v1",
                ProviderPreset::DeepSeek,
            ),
        ] {
            let profile = ConnectionProfile {
                id: "detect-host".into(),
                name: "Detect".into(),
                kind: ProviderKind::OpenAiCompatible,
                base_url: base_url.into(),
                model: "model".into(),
            };
            assert_eq!(ProviderPreset::detect(&profile), expected, "{base_url}");
        }
    }

    #[test]
    fn clearing_last_feature_clears_destination_binding_and_rejects_url_credentials() {
        let mut conn = sample_byok();
        let mut consent = PrivacyConsent::default();

        consent.set_feature_consent(ConsentFeature::Translate, true, &conn);
        consent.set_feature_consent(ConsentFeature::ProofreadEn, true, &conn);
        assert_eq!(consent.authorized_count(&conn), 2);

        consent.clear_feature_consent(ConsentFeature::Translate);
        assert_eq!(consent.authorized_count(&conn), 1);
        assert!(consent.authorized_connection_id.is_some());

        consent.set_feature_consent(ConsentFeature::ProofreadEn, false, &conn);
        assert_eq!(consent.authorized_count(&conn), 0);
        assert!(consent.authorized_connection_id.is_none());
        assert!(consent.authorized_destination_fingerprint.is_none());

        conn.base_url = "https://user:pass@api.openai.com/v1".into();
        assert!(conn.validate().is_err());
    }

    #[test]
    fn switching_connection_id_with_same_url_never_resurrects_consent() {
        let mut store = ConnectionsStore::default();
        let mut consent = PrivacyConsent::default();
        let a = sample_byok();
        let b = ConnectionProfile {
            id: "openai-2".into(),
            ..a.clone()
        };
        store.upsert(a.clone(), &mut consent).unwrap();
        store.upsert(b.clone(), &mut consent).unwrap();
        consent.set_feature_consent(ConsentFeature::Translate, true, &a);
        assert!(consent.is_authorized(ConsentFeature::Translate, &a));

        // Switch A -> B revokes consent even though B has identical protocol/URL/model
        store.set_active(Some(b.id.clone()), &mut consent);
        assert!(!consent.any_cloud_enabled());
        assert!(!consent.is_authorized(ConsentFeature::Translate, &b));

        // Switch B -> A must NOT resurrect A's old consent
        store.set_active(Some(a.id.clone()), &mut consent);
        assert!(!consent.any_cloud_enabled());
        assert!(!consent.is_authorized(ConsentFeature::Translate, &a));
    }

    #[test]
    fn legacy_local_ollama_json_deserializes_without_crashing() {
        let raw = r#"{
            "active_connection_id": "legacy-ollama",
            "connections": [{
                "id": "legacy-ollama",
                "name": "Local Ollama",
                "kind": "local_ollama",
                "base_url": "http://127.0.0.1:11434/v1",
                "model": "qwen2.5:3b"
            }]
        }"#;
        let store: ConnectionsStore = serde_json::from_str(raw).unwrap();
        let active = store.active().unwrap();
        assert_eq!(active.kind, ProviderKind::LocalOllama);
        assert_eq!(
            active.kind.editable_cloud_kind(),
            ProviderKind::OpenAiCompatible
        );
    }
}
