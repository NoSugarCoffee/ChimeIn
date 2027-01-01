//! Host-side Rime deployment. The keyboard extension only reads the published
//! shared data, personal dictionary, and prebuilt artifacts.

use crate::{
    group::{self, rime_prebuilt_dir, rime_shared_dir, rime_user_dir},
    ipc::{self, Bus},
    models,
    rime::{self, Engine},
    session::load_dictionary,
};
use anyhow::{Context, Result};
use chimein_core::typing::{TypingEngine, UserDictionaryConfig};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub fn prepare_group(root: &Path, bundle_rime: &Path) -> Result<()> {
    rime::verify_dictionary(bundle_rime)?;
    let shared = rime_shared_dir(root);
    fs::create_dir_all(&shared)?;
    for name in [
        "default.yaml",
        "chimein_pinyin.schema.yaml",
        "pinyin_simp.dict.yaml",
    ] {
        fs::copy(bundle_rime.join(name), shared.join(name))
            .with_context(|| format!("copy {name} into the App Group"))?;
    }
    rime::verify_dictionary(&shared)?;

    let user = rime_user_dir(root);
    fs::create_dir_all(&user)?;
    let config = UserDictionaryConfig::new(shared.clone(), user.clone());
    match Engine::open(config) {
        Ok(mut engine) => {
            engine.reset();
            publish_prebuilt(&user, &rime_prebuilt_dir(root))?;
        }
        Err(err) => {
            // Host tests without a linked librime still publish the slim dictionary.
            eprintln!("Rime deployment skipped: {err}");
        }
    }

    let bus = Bus::open(root)?;
    let dictionary = load_dictionary(&group::dictionary_path(root));
    bus.publish_dictionary(dictionary)?;
    let _ = bus.read_dictionary()?;
    let _ = bus.read_voice()?;
    bus.publish_handshake(&ipc::host_handshake(
        true,
        prebuilt_ready(&rime_prebuilt_dir(root)),
        models::model_ready(root),
    ))?;
    Ok(())
}

fn prebuilt_ready(prebuilt: &Path) -> bool {
    prebuilt.join("chimein_pinyin.prism.bin").is_file()
        || prebuilt.join("pinyin_simp.table.bin").is_file()
}

fn publish_prebuilt(user: &Path, prebuilt: &Path) -> Result<()> {
    let build = user.join("build");
    if !build.is_dir() {
        anyhow::bail!("Rime deployment produced no build directory");
    }
    if prebuilt.exists() {
        fs::remove_dir_all(prebuilt)?;
    }
    copy_tree(&build, prebuilt)
}

fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let path = entry.path();
        let dest = to.join(entry.file_name());
        if path.is_dir() {
            copy_tree(&path, &dest)?;
        } else {
            fs::copy(&path, dest)?;
        }
    }
    Ok(())
}

pub fn bundle_rime_dir() -> Result<PathBuf> {
    let exe = std::env::current_exe()?;
    let bundled = exe
        .parent()
        .map(|dir| dir.join("rime"))
        .context("missing bundle directory")?;
    if bundled.join("pinyin_simp.dict.yaml").is_file() {
        return Ok(bundled);
    }
    rime::bundled_data_dir(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_deploy_publishes_the_slim_dictionary_without_a_speech_model() {
        let dir = tempfile::tempdir().unwrap();
        let bundle = rime::bundled_data_dir(None).unwrap();
        prepare_group(dir.path(), &bundle).unwrap();
        rime::verify_dictionary(&group::rime_shared_dir(dir.path())).unwrap();
        let bus = Bus::open(dir.path()).unwrap();
        let handshake = bus.read_handshake(ipc::Role::Host).unwrap().unwrap();
        assert!(handshake.dictionary_ready);
        assert!(!handshake.model_ready);
        assert!(bus.read_dictionary().unwrap().is_some());
    }
}
