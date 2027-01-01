//! BYOK & Local LLM Connections + Fail-Closed Per-Feature Privacy Consent (`F8`, `M118`).
//!
//! Invariants:
//! - Secrets (API keys) are NEVER stored in `ConnectionProfile` or JSON on disk.
//! - Saving or testing a connection NEVER enables cloud consent.
//! - Every cloud feature (`Organize`, `ProofreadEn`, `Translate`) has an independent
//!   default-off switch bound to the exact destination fingerprint (`kind|base_url|model`).
//! - Changing a connection's destination or deleting it invalidates affected grants.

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
    LocalOllama,
}

impl ProviderKind {
    pub fn display_name(self, is_zh: bool) -> &'static str {
        match (self, is_zh) {
            (Self::OpenAiCompatible, true) => "OpenAI 兼容接口 (BYOK)",
            (Self::OpenAiCompatible, false) => "OpenAI-Compatible (BYOK)",
            (Self::Anthropic, true) => "Anthropic Claude (BYOK)",
            (Self::Anthropic, false) => "Anthropic Claude (BYOK)",
            (Self::LocalOllama, true) => "本地 Ollama / LM Studio",
            (Self::LocalOllama, false) => "Local Ollama / LM Studio",
        }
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
            || self.model.contains('|')
            || !(url.starts_with("https://") || url.starts_with("http://"))
        {
            bail!("Base URL must start with https:// or http://");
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
}
