//! Host-side Rime deployment. The keyboard extension only reads the published
//! shared data, personal dictionary, and prebuilt artifacts.

use crate::{
    group::{self, rime_prebuilt_dir, rime_shared_dir},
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

const RIME_DATA_FILES: [&str; 3] = [
    "default.yaml",
    "chimein_pinyin.schema.yaml",
    "pinyin_simp.dict.yaml",
];

pub fn prepare_group(root: &Path, bundle_rime: &Path, user: &Path) -> Result<()> {
    rime::verify_dictionary(bundle_rime)?;
    remove_group_user_dir(root)?;
    let shared = rime_shared_dir(root);
    let prebuilt = rime_prebuilt_dir(root);
    if needs_compile(root, bundle_rime)? {
        fs::create_dir_all(&shared)?;
        for name in RIME_DATA_FILES {
            fs::copy(bundle_rime.join(name), shared.join(name))
                .with_context(|| format!("copy {name} into the App Group"))?;
        }
        rime::verify_dictionary(&shared)?;
        fs::create_dir_all(user)?;
        let config = UserDictionaryConfig::new(shared.clone(), user.to_path_buf());
        match Engine::open(config) {
            Ok(mut engine) => {
                engine.reset();
                publish_prebuilt(user, &prebuilt)?;
            }
            Err(err) => {
                // Host tests without a linked librime still publish the slim dictionary.
                eprintln!("Rime deployment skipped: {err}");
            }
        }
    } else {
        rime::verify_dictionary(&shared)?;
    }

    let bus = Bus::open(root)?;
    let dictionary = load_dictionary(&group::dictionary_path(root));
    bus.publish_dictionary(dictionary)?;
    let _ = bus.read_dictionary()?;
    let _ = bus.read_voice()?;
    refresh_handshake(root)?;
    Ok(())
}

pub fn needs_compile(root: &Path, bundle_rime: &Path) -> Result<bool> {
    let shared = rime_shared_dir(root);
    if !prebuilt_ready(&rime_prebuilt_dir(root)) {
        return Ok(true);
    }
    for name in RIME_DATA_FILES {
        let bundled =
            fs::read(bundle_rime.join(name)).with_context(|| format!("read bundled {name}"))?;
        let published = fs::read(shared.join(name)).unwrap_or_default();
        if bundled != published {
            return Ok(true);
        }
    }
    Ok(false)
}

fn remove_group_user_dir(root: &Path) -> Result<()> {
    let leftover = root.join(group::RIME_DIR).join("user");
    if leftover.exists() {
        fs::remove_dir_all(&leftover).with_context(|| {
            format!(
                "remove leftover App Group Rime user dir {}",
                leftover.display()
            )
        })?;
    }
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

    fn group_contains_lock_file(root: &Path) -> bool {
        fn walk(path: &Path) -> bool {
            let Ok(entries) = fs::read_dir(path) else {
                return false;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    if walk(&path) {
                        return true;
                    }
                } else if path.file_name().is_some_and(|name| name == "LOCK") {
                    return true;
                }
            }
            false
        }
        walk(root)
    }

    #[test]
    fn host_deploy_publishes_the_slim_dictionary_without_a_speech_model() {
        let dir = tempfile::tempdir().unwrap();
        let bundle = rime::bundled_data_dir(None).unwrap();
        let _lock = rime::test_runtime_lock();
        let user = tempfile::tempdir().unwrap();
        prepare_group(dir.path(), &bundle, user.path()).unwrap();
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
    fn host_deploy_keeps_rime_user_databases_out_of_the_app_group() {
        let dir = tempfile::tempdir().unwrap();
        let bundle = rime::bundled_data_dir(None).unwrap();
        let _lock = rime::test_runtime_lock();
        let user = tempfile::tempdir().unwrap();
        prepare_group(dir.path(), &bundle, user.path()).unwrap();
        assert!(
            !dir.path().join("rime/user").exists(),
            "Rime user databases must stay in process-private storage"
        );
        assert!(
            !group_contains_lock_file(dir.path()),
            "the App Group must not contain a LevelDB LOCK file"
        );
    }

    #[test]
    fn host_deploy_removes_a_leftover_app_group_user_directory() {
        let dir = tempfile::tempdir().unwrap();
        let leftover = dir.path().join("rime/user/pinyin_simp.userdb");
        fs::create_dir_all(&leftover).unwrap();
        fs::write(leftover.join("LOCK"), b"").unwrap();
        let bundle = rime::bundled_data_dir(None).unwrap();
        let _lock = rime::test_runtime_lock();
        let user = tempfile::tempdir().unwrap();
        prepare_group(dir.path(), &bundle, user.path()).unwrap();
        assert!(
            !dir.path().join("rime/user").exists(),
            "deploy must delete a leftover App Group user directory"
        );
        assert!(!group_contains_lock_file(dir.path()));
    }

    #[test]
    fn second_host_deploy_reuses_published_prebuilt_artifacts() {
        let dir = tempfile::tempdir().unwrap();
        let bundle = rime::bundled_data_dir(None).unwrap();
        let _lock = rime::test_runtime_lock();
        let user = tempfile::tempdir().unwrap();
        prepare_group(dir.path(), &bundle, user.path()).unwrap();
        let prebuilt = group::rime_prebuilt_dir(dir.path());
        fs::create_dir_all(&prebuilt).unwrap();
        fs::write(prebuilt.join("pinyin_simp.prism.bin"), b"keep-prism").unwrap();
        fs::write(prebuilt.join("pinyin_simp.table.bin"), b"keep-table").unwrap();
        assert!(
            !needs_compile(dir.path(), &bundle).unwrap(),
            "published prebuilt artifacts and matching YAML must skip compilation"
        );
        prepare_group(dir.path(), &bundle, user.path()).unwrap();
        assert_eq!(
            fs::read(prebuilt.join("pinyin_simp.table.bin")).unwrap(),
            b"keep-table",
            "a later deploy must skip Rime compilation when the published prebuilt artifacts are already present"
        );
    }

    #[test]
    fn compile_is_required_until_prebuilt_artifacts_and_shared_yaml_match() {
        let dir = tempfile::tempdir().unwrap();
        let bundle = rime::bundled_data_dir(None).unwrap();
        assert!(needs_compile(dir.path(), &bundle).unwrap());
        let shared = group::rime_shared_dir(dir.path());
        fs::create_dir_all(&shared).unwrap();
        for name in RIME_DATA_FILES {
            fs::copy(bundle.join(name), shared.join(name)).unwrap();
        }
        let prebuilt = group::rime_prebuilt_dir(dir.path());
        fs::create_dir_all(&prebuilt).unwrap();
        fs::write(prebuilt.join("pinyin_simp.prism.bin"), b"prism").unwrap();
        fs::write(prebuilt.join("pinyin_simp.table.bin"), b"table").unwrap();
        assert!(!needs_compile(dir.path(), &bundle).unwrap());
        fs::write(shared.join("default.yaml"), b"changed").unwrap();
        assert!(needs_compile(dir.path(), &bundle).unwrap());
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
