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
    // Unit tests stage size-only fixtures; the app binary still requires the digest.
    // `speech::load` verifies SHA-256 again before the weights are mapped.
    if let Some((_, path)) = preferred_ready_path(root, !cfg!(test)) {
        return Ok(path);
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
fn selected_model_file(root: &Path) -> PathBuf {
    root.join("selected-model")
}

/// Last model the host asked to download or activate. Missing files keep Qwen.
#[cfg(any(test, feature = "app"))]
pub fn selected_model_id(root: &Path) -> String {
    std::fs::read_to_string(selected_model_file(root))
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| {
            !value.is_empty() && V1_CATALOG.iter().any(|model| model.id == value.as_str())
        })
        .unwrap_or_else(|| DEFAULT_MODEL_ID.to_owned())
}

#[cfg(any(test, feature = "app"))]
pub fn set_selected_model_id(root: &Path, model_id: &str) -> Result<()> {
    anyhow::ensure!(
        V1_CATALOG.iter().any(|model| model.id == model_id),
        "unknown model id: {model_id}"
    );
    std::fs::write(selected_model_file(root), model_id)?;
    Ok(())
}

#[cfg(any(test, feature = "app"))]
fn ready_path_for(
    registry: &ModelRegistry,
    id: &str,
    verify_digest: bool,
) -> Option<(&'static ModelDescriptor, PathBuf)> {
    match registry.status(id, verify_digest) {
        Ok(ModelStatus::Ready { path, .. }) => V1_CATALOG
            .iter()
            .find(|model| model.id == id)
            .map(|desc| (desc, path)),
        _ => None,
    }
}

#[cfg(any(test, feature = "app"))]
pub fn preferred_ready_path(
    root: &Path,
    verify_digest: bool,
) -> Option<(&'static ModelDescriptor, PathBuf)> {
    let registry = registry_for(root);
    let selected = selected_model_id(root);
    if let Some(found) = ready_path_for(&registry, &selected, verify_digest) {
        return Some(found);
    }
    for id in preferred_model_ids() {
        if id == selected {
            continue;
        }
        if let Some(found) = ready_path_for(&registry, id, verify_digest) {
            return Some(found);
        }
    }
    None
}

#[cfg(any(test, feature = "app"))]
pub fn preferred_ready_model(root: &Path, verify_digest: bool) -> Option<&'static ModelDescriptor> {
    preferred_ready_path(root, verify_digest).map(|(desc, _)| desc)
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

    fn stage_sized_file(path: &Path, bytes: u64) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        let file = std::fs::File::create(path).unwrap();
        file.set_len(bytes).unwrap();
    }

    #[test]
    fn resolve_ready_model_keeps_the_shared_cache_path() {
        let dir = tempfile::tempdir().unwrap();
        let registry = registry_for(dir.path());
        let desc = default_descriptor();
        stage_sized_file(&registry.shared_cache_path(desc), desc.bytes);
        assert!(preferred_ready_path(dir.path(), true).is_none());
        assert_eq!(
            resolve_ready_model(dir.path()).unwrap(),
            registry.shared_cache_path(desc)
        );
        assert_eq!(
            preferred_ready_path(dir.path(), false).map(|(_, path)| path),
            Some(registry.shared_cache_path(desc))
        );
        assert_ne!(
            registry.shared_cache_path(desc),
            registry.managed_path(desc)
        );
        assert!(!registry.managed_path(desc).exists());
    }

    #[test]
    fn selected_ready_model_can_replace_the_default_while_qwen_stays_installed() {
        let dir = tempfile::tempdir().unwrap();
        let registry = registry_for(dir.path());
        let qwen = default_descriptor();
        let sense = V1_CATALOG
            .iter()
            .find(|model| model.id == chimein_core::registry::SENSEVOICE_SMALL_MODEL_ID)
            .unwrap();
        stage_sized_file(&registry.managed_path(qwen), qwen.bytes);
        stage_sized_file(&registry.managed_path(sense), sense.bytes);
        assert_eq!(
            preferred_ready_model(dir.path(), false).map(|model| model.id),
            Some(DEFAULT_MODEL_ID)
        );
        set_selected_model_id(dir.path(), sense.id).unwrap();
        assert_eq!(
            preferred_ready_model(dir.path(), false).map(|model| model.id),
            Some(sense.id)
        );
        assert_eq!(
            preferred_ready_path(dir.path(), false).map(|(_, path)| path),
            Some(registry.managed_path(sense))
        );
    }
}
