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
    bus.publish_handshake(&ipc::host_handshake(
        true,
        rime_prebuilt_dir(root).is_dir(),
        models::model_ready(root),
    ))?;
    Ok(())
}

fn publish_prebuilt(user: &Path, prebuilt: &Path) -> Result<()> {
    fs::create_dir_all(prebuilt)?;
    copy_compiled(user, prebuilt)
}

fn copy_compiled(from: &Path, to: &Path) -> Result<()> {
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            let dest = to.join(entry.file_name());
            fs::create_dir_all(&dest)?;
            copy_compiled(&path, &dest)?;
            continue;
        }
        let compiled = matches!(
            path.extension().and_then(|ext| ext.to_str()),
            Some("bin" | "txt")
        ) || path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.ends_with(".prism.bin") || name.ends_with(".table.bin"));
        if compiled {
            fs::copy(&path, to.join(entry.file_name()))?;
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
