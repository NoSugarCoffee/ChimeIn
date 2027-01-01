//! On-demand ASR catalog and cache layout for the lightweight iOS host app.

#[cfg(any(test, feature = "app"))]
use crate::group::models_dir;
use anyhow::Result;
#[cfg(any(test, feature = "app"))]
use chimein_core::registry::QWEN_MODEL_ID;
use chimein_core::registry::V1_CATALOG;
#[cfg(any(test, feature = "app"))]
use chimein_core::registry::{ModelDescriptor, ModelRegistry, ModelStatus};
use serde::Serialize;
#[cfg(any(test, feature = "app"))]
use std::path::{Path, PathBuf};

#[cfg(any(test, feature = "app"))]
pub const DEFAULT_MODEL_ID: &str = QWEN_MODEL_ID;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CatalogItem {
    pub id: &'static str,
    pub name_en: &'static str,
    pub name_zh: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
    pub size: String,
    pub license: &'static str,
    pub download_url: String,
}

pub fn catalog() -> Vec<CatalogItem> {
    V1_CATALOG
        .iter()
        .map(|model| CatalogItem {
            id: model.id,
            name_en: model.display_name_en,
            name_zh: model.display_name_zh,
            bytes: model.bytes,
            sha256: model.sha256,
            size: model.formatted_size(),
            license: model.license,
            download_url: model.download_url(),
        })
        .collect()
}

pub fn catalog_json() -> Result<String> {
    Ok(serde_json::to_string(&catalog())?)
}

#[cfg(any(test, feature = "app"))]
pub fn registry_for(root: &Path) -> ModelRegistry {
    ModelRegistry::new(models_dir(root), root.join("unused-hf-cache"))
}

#[cfg(any(test, feature = "app"))]
pub fn default_descriptor() -> &'static ModelDescriptor {
    V1_CATALOG
        .iter()
        .find(|model| model.id == DEFAULT_MODEL_ID)
        .expect("Qwen 0.6B remains the default iOS model")
}

#[cfg(any(test, feature = "app"))]
pub fn resolve_ready_model(root: &Path) -> Result<PathBuf> {
    if let Some(desc) = preferred_ready_model(root, true) {
        return Ok(registry_for(root).managed_path(desc));
    }
    match registry_for(root).status(DEFAULT_MODEL_ID, true)? {
        ModelStatus::Ready { path, .. } => Ok(path),
        ModelStatus::NotInstalled { .. } => anyhow::bail!("no local speech model is installed"),
        ModelStatus::Corrupted { reason, .. } => {
            anyhow::bail!("default model is corrupted: {reason}")
        }
    }
}

/// Presence check for handshake and launch. Size is enough here; `speech::load`
/// still verifies the SHA-256 digest before the weights are mapped.
#[cfg(any(test, feature = "app"))]
pub fn model_ready(root: &Path) -> bool {
    preferred_ready_model(root, false).is_some()
}

/// Catalog row with local install and digest status for the host model page.
#[cfg(any(test, feature = "app"))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogStatus {
    pub item: CatalogItem,
    pub installed: bool,
    pub verified: bool,
    pub corrupted: bool,
}

#[cfg(any(test, feature = "app"))]
pub fn catalog_status(root: &Path, verify_digest: bool) -> Vec<CatalogStatus> {
    let registry = registry_for(root);
    catalog()
        .into_iter()
        .map(|item| {
            let status = registry.status(item.id, verify_digest);
            CatalogStatus {
                installed: matches!(status, Ok(ModelStatus::Ready { .. })),
                verified: verify_digest && matches!(status, Ok(ModelStatus::Ready { .. })),
                corrupted: matches!(status, Ok(ModelStatus::Corrupted { .. })),
                item,
            }
        })
        .collect()
}

/// Prefer the default bilingual model, then the light and high-accuracy tiers.
#[cfg(any(test, feature = "app"))]
pub fn preferred_model_ids() -> [&'static str; 5] {
    [
        DEFAULT_MODEL_ID,
        chimein_core::registry::SENSEVOICE_SMALL_MODEL_ID,
        chimein_core::registry::QWEN_1_7B_MODEL_ID,
        chimein_core::registry::NEMOTRON_MODEL_ID,
        chimein_core::registry::PARAKEET_EN_MODEL_ID,
    ]
}

#[cfg(any(test, feature = "app"))]
pub fn preferred_ready_model(root: &Path, verify_digest: bool) -> Option<&'static ModelDescriptor> {
    let registry = registry_for(root);
    for id in preferred_model_ids() {
        if matches!(
            registry.status(id, verify_digest),
            Ok(ModelStatus::Ready { .. })
        ) {
            return V1_CATALOG.iter().find(|model| model.id == id);
        }
    }
    None
}

#[cfg(any(test, feature = "app"))]
pub fn live_root() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("CHIMEIN_IOS_MODEL_DIR") {
        if !dir.is_empty() {
            return Ok(PathBuf::from(dir));
        }
    }
    #[cfg(target_os = "ios")]
    {
        use anyhow::Context;
        crate::group::shared_root().context("App Group container is unavailable")
    }
    #[cfg(not(target_os = "ios"))]
    {
        anyhow::bail!("set CHIMEIN_IOS_MODEL_DIR for host-side model lookup")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chimein_core::registry::ModelStatus;

    #[test]
    fn catalog_exposes_pinned_download_metadata_and_stays_uninstalled() {
        let items = catalog();
        assert_eq!(items.len(), 5);
        let qwen = items
            .iter()
            .find(|item| item.id == DEFAULT_MODEL_ID)
            .unwrap();
        assert_eq!(qwen.bytes, 850_423_456);
        assert_eq!(
            qwen.sha256,
            "f081b2d5e23bd669d92cc331d722a8a0681943b8e6f34b48996fd5c319b5acd8"
        );
        assert!(qwen
            .download_url
            .contains("e4e16599b900eb0cb36e524514756bb92eb092b7"));
        assert!(qwen.download_url.starts_with("https://huggingface.co/"));

        let dir = tempfile::tempdir().unwrap();
        let registry = registry_for(dir.path());
        assert!(matches!(
            registry.status(DEFAULT_MODEL_ID, false).unwrap(),
            ModelStatus::NotInstalled { .. }
        ));
        assert!(!model_ready(dir.path()));
        assert!(catalog_json().unwrap().contains(DEFAULT_MODEL_ID));
        let status = catalog_status(dir.path(), false);
        assert_eq!(status.len(), 5);
        assert!(status.iter().all(|row| !row.installed && !row.verified));
        assert!(status
            .iter()
            .any(|row| row.item.id == chimein_core::registry::SENSEVOICE_SMALL_MODEL_ID));
        assert!(status
            .iter()
            .any(|row| row.item.id == chimein_core::registry::QWEN_1_7B_MODEL_ID));
        assert!(preferred_ready_model(dir.path(), false).is_none());
    }
}
