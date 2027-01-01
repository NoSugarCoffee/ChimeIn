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
    refresh_handshake(root)?;
    Ok(())
}

pub fn refresh_handshake(root: &Path) -> Result<()> {
    let bus = Bus::open(root)?;
    bus.publish_handshake(&ipc::host_handshake(
        true,
        prebuilt_ready(&rime_prebuilt_dir(root)),
        models::model_ready(root),
    ))?;
    Ok(())
}

fn prebuilt_ready(prebuilt: &Path) -> bool {
    // librime names the compiled prism after the dictionary (`pinyin_simp`), not
    // the schema id. Accept the schema-named file only as a leftover from earlier
    // host deploys that never matched a real build directory.
    (prebuilt.join("pinyin_simp.prism.bin").is_file()
        || prebuilt.join("chimein_pinyin.prism.bin").is_file())
        && prebuilt.join("pinyin_simp.table.bin").is_file()
}

fn sibling_dir(path: &Path, name: &str) -> PathBuf {
    path.with_file_name(name)
}

fn publish_prebuilt(user: &Path, prebuilt: &Path) -> Result<()> {
    let build = user.join("build");
    if !build.is_dir() {
        anyhow::bail!("Rime deployment produced no build directory");
    }
    let staging = sibling_dir(prebuilt, "prebuilt.staging");
    if staging.exists() {
        fs::remove_dir_all(&staging)?;
    }
    copy_tree(&build, &staging)?;
    if !prebuilt_ready(&staging) {
        let _ = fs::remove_dir_all(&staging);
        anyhow::bail!("Rime deployment produced incomplete prebuilt artifacts");
    }
    replace_published_dir(&staging, prebuilt)?;
    Ok(())
}

fn replace_published_dir(staging: &Path, dest: &Path) -> Result<()> {
    if dest.exists() {
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        {
            use std::{ffi::CString, os::unix::ffi::OsStrExt};
            let from = CString::new(staging.as_os_str().as_bytes())?;
            let to = CString::new(dest.as_os_str().as_bytes())?;
            let swapped =
                unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_SWAP) } == 0;
            if swapped {
                fs::remove_dir_all(staging)?;
                return Ok(());
            }
        }
        let previous = sibling_dir(dest, "prebuilt.previous");
        if previous.exists() {
            fs::remove_dir_all(&previous)?;
        }
        fs::rename(dest, &previous)?;
        fs::rename(staging, dest)?;
        let _ = fs::remove_dir_all(&previous);
        return Ok(());
    }
    fs::rename(staging, dest)?;
    Ok(())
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
        let _lock = rime::test_runtime_lock();
        prepare_group(dir.path(), &bundle).unwrap();
        rime::verify_dictionary(&group::rime_shared_dir(dir.path())).unwrap();
        let bus = Bus::open(dir.path()).unwrap();
        let handshake = bus.read_handshake(ipc::Role::Host).unwrap().unwrap();
        assert!(handshake.dictionary_ready);
        assert!(!handshake.model_ready);
        assert!(bus.read_dictionary().unwrap().is_some());
        #[cfg(chimein_rime_linked)]
        {
            assert!(handshake.rime_ready);
            assert!(group::rime_prebuilt_dir(dir.path())
                .join("pinyin_simp.prism.bin")
                .is_file());
            assert!(group::rime_prebuilt_dir(dir.path())
                .join("pinyin_simp.table.bin")
                .is_file());
        }
    }

    #[test]
    fn prebuilt_ready_requires_both_compiled_artifacts() {
        let dir = tempfile::tempdir().unwrap();
        let prebuilt = dir.path().join("prebuilt");
        fs::create_dir_all(&prebuilt).unwrap();
        assert!(!prebuilt_ready(&prebuilt));
        fs::write(prebuilt.join("pinyin_simp.prism.bin"), b"prism").unwrap();
        assert!(!prebuilt_ready(&prebuilt));
        fs::write(prebuilt.join("pinyin_simp.table.bin"), b"table").unwrap();
        assert!(prebuilt_ready(&prebuilt));
    }

    #[test]
    fn publish_prebuilt_swaps_a_complete_tree_without_exposing_a_partial_directory() {
        let dir = tempfile::tempdir().unwrap();
        let user = dir.path().join("user");
        let build = user.join("build");
        fs::create_dir_all(&build).unwrap();
        fs::write(build.join("pinyin_simp.prism.bin"), b"v1-prism").unwrap();
        fs::write(build.join("pinyin_simp.table.bin"), b"v1-table").unwrap();
        let prebuilt = dir.path().join("prebuilt");
        publish_prebuilt(&user, &prebuilt).unwrap();
        assert_eq!(
            fs::read(prebuilt.join("pinyin_simp.prism.bin")).unwrap(),
            b"v1-prism"
        );

        fs::write(build.join("pinyin_simp.prism.bin"), b"v2-prism").unwrap();
        fs::write(build.join("pinyin_simp.table.bin"), b"v2-table").unwrap();
        publish_prebuilt(&user, &prebuilt).unwrap();
        assert!(prebuilt_ready(&prebuilt));
        assert_eq!(
            fs::read(prebuilt.join("pinyin_simp.table.bin")).unwrap(),
            b"v2-table"
        );
        assert!(!dir.path().join("prebuilt.staging").exists());
    }
}
