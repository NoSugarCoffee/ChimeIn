//! Validated local Rime dictionary import, overlay activation, and safe fallback.

use crate::{resolve_shared_data_dir, RimeTypingEngine};
use anyhow::{bail, Context, Result};
use chimein_core::{
    rime_dict::{
        collect_import_files, dictionary_status, display_name_for, is_safe_relative_path,
        read_manifest, write_manifest, yaml_header_name, yaml_schema_id, DictionaryMessage,
        ImportManifest, PinyinDictionaryStatus, IMPORT_MANIFEST_NAME,
    },
    typing::{KeyInput, TypingEngine, TypingOutcome, UserDictionaryConfig, DEFAULT_SCHEMA_ID},
};
use std::{
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

const STAGING_PREFIX: &str = ".import-staging-";
const BACKUP_DIR_NAME: &str = ".import-backup";
const GENERATED_CUSTOM_SCHEMA: &str = "chimein_pinyin.custom.yaml";

/// Result of opening the typing engine, including a fallback notice when a user
/// import could not be loaded and the bundled Apache-2.0 dictionary was restored.
pub struct OpenedTypingEngine {
    pub engine: RimeTypingEngine,
    pub fallback: Option<DictionaryMessage>,
}

/// Resolves bundled Rime data for the settings app, including the nested IMK helper.
pub fn resolve_shared_data_dir_for_app(bundle_resources_dir: Option<&Path>) -> Result<PathBuf> {
    if let Ok(dir) = resolve_shared_data_dir(bundle_resources_dir) {
        return Ok(dir);
    }
    if let Some(resources) = bundle_resources_dir {
        let nested = resources
            .join("ChimeIn Inline.app")
            .join("Contents")
            .join("Resources");
        if let Ok(dir) = resolve_shared_data_dir(Some(&nested)) {
            return Ok(dir);
        }
    }
    resolve_shared_data_dir(None)
}

/// Generation stamp used by `ChimeIn Inline` to detect import or restore changes.
#[must_use]
pub fn import_generation(config: &UserDictionaryConfig) -> Option<SystemTime> {
    let manifest = config.import_dir().join(IMPORT_MANIFEST_NAME);
    fs::metadata(manifest)
        .ok()
        .and_then(|meta| meta.modified().ok())
        .or_else(|| {
            fs::metadata(config.import_dir())
                .ok()
                .and_then(|meta| meta.modified().ok())
        })
}

fn bilingual(zh: impl Into<String>, en: impl Into<String>) -> anyhow::Error {
    anyhow::Error::new(DictionaryMessage::new(zh, en))
}

fn map_collect_error(err: anyhow::Error) -> anyhow::Error {
    if err.downcast_ref::<DictionaryMessage>().is_some() {
        err
    } else {
        bilingual(
            format!("无法读取所选词库：{err:#}"),
            format!("Cannot read the selected dictionary: {err:#}"),
        )
    }
}

fn copy_file(source: &Path, dest: &Path) -> Result<()> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::copy(source, dest)
        .with_context(|| format!("failed to copy {} -> {}", source.display(), dest.display()))?;
    Ok(())
}

fn remove_dir_if_exists(path: &Path) -> Result<()> {
    if path.exists() {
        fs::remove_dir_all(path).with_context(|| format!("failed to remove {}", path.display()))?;
    }
    Ok(())
}

fn overlay_destination(user_data_dir: &Path, relative: &Path) -> Result<PathBuf> {
    if !is_safe_relative_path(relative) {
        bail!(
            "{}",
            DictionaryMessage::new(
                "拒绝路径穿越：覆盖文件路径不安全。",
                "Refusing path traversal: overlay path is unsafe.",
            )
        );
    }
    let dest = user_data_dir.join(relative);
    if dest
        .components()
        .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        bail!(
            "{}",
            DictionaryMessage::new(
                "拒绝路径穿越：覆盖目标逃逸出用户词库目录。",
                "Refusing path traversal: overlay destination escaped the user dictionary directory.",
            )
        );
    }
    Ok(dest)
}

fn read_text(path: &Path) -> Result<String> {
    fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))
}

fn detect_schema_id(staging: &Path, files: &[PathBuf]) -> String {
    for relative in files {
        let name = relative
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if name.ends_with(".schema.yaml") {
            if let Ok(text) = read_text(&staging.join(relative)) {
                if let Some(id) = yaml_schema_id(&text) {
                    return id;
                }
            }
        }
    }
    DEFAULT_SCHEMA_ID.to_owned()
}

fn imported_dict_name(staging: &Path, files: &[PathBuf]) -> Option<String> {
    for relative in files {
        let name = relative
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if name.ends_with(".dict.yaml") {
            if let Ok(text) = read_text(&staging.join(relative)) {
                if let Some(dict_name) = yaml_header_name(&text) {
                    return Some(dict_name);
                }
            }
            return relative
                .file_stem()
                .and_then(|stem| stem.to_str())
                .map(|stem| stem.trim_end_matches(".dict").to_owned());
        }
    }
    None
}

fn has_imported_schema(files: &[PathBuf]) -> bool {
    files.iter().any(|relative| {
        relative
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|name| name.to_ascii_lowercase().ends_with(".schema.yaml"))
    })
}

fn write_dictionary_patch(staging: &Path, dict_name: &str) -> Result<PathBuf> {
    let relative = PathBuf::from(GENERATED_CUSTOM_SCHEMA);
    let body = format!("patch:\n  \"translator/dictionary\": {dict_name}\n");
    fs::write(staging.join(&relative), body)?;
    Ok(relative)
}

fn decode_nihao(engine: &mut RimeTypingEngine) -> Result<()> {
    let mut last = TypingOutcome::PassThrough;
    for ch in "nihao".chars() {
        last = engine.process_key(KeyInput::from_char(ch));
    }
    engine.reset();
    match last {
        TypingOutcome::Composing(state) if !state.candidates.is_empty() => Ok(()),
        other => Err(bilingual(
            format!("词库无法解码基础拼音 `nihao`（{other:?}）。"),
            format!("Dictionary could not decode basic Pinyin `nihao` ({other:?})."),
        )),
    }
}

fn probe_overlay(
    shared_data_dir: &Path,
    overlay_dir: &Path,
    overlay_files: &[PathBuf],
    schema_id: &str,
) -> Result<()> {
    let probe_root =
        tempfile::TempDir::new().context("failed to create dictionary probe directory")?;
    let user_dir = probe_root.path().join("user");
    fs::create_dir_all(&user_dir)?;
    for relative in overlay_files {
        copy_file(&overlay_dir.join(relative), &user_dir.join(relative))?;
    }
    let config = UserDictionaryConfig::new(shared_data_dir.to_path_buf(), user_dir)
        .with_schema_id(schema_id.to_owned());
    let mut engine = RimeTypingEngine::new(config).map_err(|err| {
        bilingual(
            format!("词库无法初始化：{err:#}"),
            format!("Dictionary failed to initialize: {err:#}"),
        )
    })?;
    decode_nihao(&mut engine)
}

fn remove_overlay_files(config: &UserDictionaryConfig, overlay_files: &[String]) -> Result<()> {
    for relative in overlay_files {
        let dest = overlay_destination(&config.user_data_dir, Path::new(relative))?;
        if dest.is_file() {
            fs::remove_file(&dest)
                .with_context(|| format!("failed to remove overlay {}", dest.display()))?;
        }
    }
    Ok(())
}

/// Copies a validated import from the isolated `user/` directory into the Rime
/// user data directory so `librime` can deploy it. Never writes to the bundled
/// shared data directory.
pub fn activate_imported_overlay(config: &UserDictionaryConfig) -> Result<Option<ImportManifest>> {
    let import_dir = config.import_dir();
    let Ok(manifest) = read_manifest(&import_dir) else {
        return Ok(None);
    };
    fs::create_dir_all(&config.user_data_dir)?;
    for relative in &manifest.overlay_files {
        let source = import_dir.join(relative);
        if !source.is_file() {
            bail!(
                "{}",
                DictionaryMessage::new(
                    format!("已导入词库缺少文件：{relative}"),
                    format!("Imported dictionary is missing file: {relative}"),
                )
            );
        }
        let dest = overlay_destination(&config.user_data_dir, Path::new(relative))?;
        copy_file(&source, &dest)?;
    }
    Ok(Some(manifest))
}

fn effective_config(
    config: &UserDictionaryConfig,
    manifest: Option<&ImportManifest>,
) -> UserDictionaryConfig {
    match manifest {
        Some(manifest) => config.clone().with_schema_id(manifest.schema_id.clone()),
        None => config.clone(),
    }
}

fn restore_after_failure(config: &UserDictionaryConfig) -> Result<()> {
    if let Ok(manifest) = read_manifest(&config.import_dir()) {
        let _ = remove_overlay_files(config, &manifest.overlay_files);
    }
    let _ = remove_dir_if_exists(&config.import_dir());
    Ok(())
}

fn fallback_engine(config: UserDictionaryConfig, err: anyhow::Error) -> Result<OpenedTypingEngine> {
    restore_after_failure(&config)?;
    let engine = RimeTypingEngine::new(config).map_err(|fallback_err| {
        bilingual(
            format!("自定义词库加载失败且默认词库也无法启动：{fallback_err:#}"),
            format!(
                "Custom dictionary failed to load and the bundled dictionary also failed: {fallback_err:#}"
            ),
        )
    })?;
    Ok(OpenedTypingEngine {
        engine,
        fallback: Some(DictionaryMessage::new(
            format!("自定义 Rime 词库无法加载，已回退到内置 Apache-2.0 精简词库。原因：{err:#}"),
            format!(
                "The custom Rime dictionary could not be loaded. Restored the bundled Apache-2.0 slim dictionary. Reason: {err:#}"
            ),
        )),
    })
}

/// Opens `RimeTypingEngine`, falling back to the bundled Apache-2.0 dictionary
/// when a user import is missing, corrupt, or fails to deploy.
pub fn open_typing_engine(config: UserDictionaryConfig) -> Result<OpenedTypingEngine> {
    match activate_imported_overlay(&config) {
        Ok(Some(manifest)) => {
            let effective = effective_config(&config, Some(&manifest));
            match RimeTypingEngine::new(effective) {
                Ok(mut engine) => match decode_nihao(&mut engine) {
                    Ok(()) => Ok(OpenedTypingEngine {
                        engine,
                        fallback: None,
                    }),
                    Err(err) => {
                        drop(engine);
                        fallback_engine(config, err)
                    }
                },
                Err(err) => fallback_engine(config, err),
            }
        }
        Ok(None) => Ok(OpenedTypingEngine {
            engine: RimeTypingEngine::new(config)?,
            fallback: None,
        }),
        Err(err) => fallback_engine(config, err),
    }
}

fn atomic_replace_dir(staging: &Path, dest: &Path, backup: &Path) -> Result<()> {
    remove_dir_if_exists(backup)?;
    if dest.exists() {
        fs::rename(dest, backup)
            .with_context(|| format!("failed to move {} aside", dest.display()))?;
    }
    if let Err(err) = fs::rename(staging, dest) {
        if backup.exists() {
            let _ = fs::rename(backup, dest);
        }
        return Err(err).context("failed to activate imported dictionary");
    }
    remove_dir_if_exists(backup)?;
    Ok(())
}

/// Imports a local Rime dictionary file or directory after validation and a
/// trial deploy. On failure the previously active dictionary is left unchanged.
pub fn import_user_dictionary(
    config: &UserDictionaryConfig,
    source: &Path,
) -> Result<PinyinDictionaryStatus> {
    let files = collect_import_files(source).map_err(map_collect_error)?;
    fs::create_dir_all(&config.user_data_dir)?;

    let staging = config
        .user_data_dir
        .join(format!("{STAGING_PREFIX}{}", std::process::id()));
    remove_dir_if_exists(&staging)?;
    fs::create_dir_all(&staging)?;

    let mut overlay_relatives = Vec::new();
    for file in &files {
        let dest = staging.join(&file.relative);
        copy_file(&file.source, &dest)?;
        overlay_relatives.push(file.relative.clone());
    }

    let schema_id = detect_schema_id(&staging, &overlay_relatives);
    if !has_imported_schema(&overlay_relatives) {
        if let Some(dict_name) = imported_dict_name(&staging, &overlay_relatives) {
            if dict_name != "pinyin_simp" {
                overlay_relatives.push(write_dictionary_patch(&staging, &dict_name)?);
            }
        }
    }

    if let Err(err) = probe_overlay(
        &config.shared_data_dir,
        &staging,
        &overlay_relatives,
        &schema_id,
    ) {
        let _ = remove_dir_if_exists(&staging);
        return Err(err);
    }

    let display_name = display_name_for(source, &files);
    let overlay_files: Vec<String> = overlay_relatives
        .iter()
        .map(|path| path.to_string_lossy().replace('\\', "/"))
        .collect();
    let manifest = ImportManifest {
        display_name: display_name.clone(),
        schema_id,
        overlay_files: overlay_files.clone(),
    };
    write_manifest(&staging, &manifest)?;

    if let Ok(previous) = read_manifest(&config.import_dir()) {
        remove_overlay_files(config, &previous.overlay_files)?;
    }

    let backup = config.user_data_dir.join(BACKUP_DIR_NAME);
    atomic_replace_dir(&staging, &config.import_dir(), &backup)?;
    activate_imported_overlay(config)?;
    Ok(PinyinDictionaryStatus::Custom { display_name })
}

/// Removes the user import overlay and restores the bundled Apache-2.0 dictionary.
pub fn restore_bundled_dictionary(config: &UserDictionaryConfig) -> Result<PinyinDictionaryStatus> {
    if let Ok(manifest) = read_manifest(&config.import_dir()) {
        remove_overlay_files(config, &manifest.overlay_files)?;
    }
    remove_dir_if_exists(&config.import_dir())?;
    // Drop leftover generated patch even if the manifest was already gone.
    let generated = config.user_data_dir.join(GENERATED_CUSTOM_SCHEMA);
    if generated.is_file() {
        fs::remove_file(generated)?;
    }
    Ok(dictionary_status(&config.import_dir()))
}

/// Current dictionary status for settings and tests.
#[must_use]
pub fn current_status(config: &UserDictionaryConfig) -> PinyinDictionaryStatus {
    dictionary_status(&config.import_dir())
}
