//! Validated local Rime dictionary import, overlay activation, and safe fallback.

use crate::{resolve_shared_data_dir, RimeTypingEngine};
use anyhow::{bail, Context, Result};
use chimein_core::{
    rime_dict::{
        collect_import_files, dictionary_status, display_name_for, is_safe_relative_path,
        overlay_files_are_present, read_manifest, reject_symlink_if_present, write_manifest,
        yaml_header_name, yaml_schema_id, DictionaryMessage, ImportFile, ImportManifest,
        PinyinDictionaryStatus, IMPORT_MANIFEST_NAME, MAX_IMPORT_FILE_BYTES,
    },
    typing::{KeyInput, TypingEngine, TypingOutcome, UserDictionaryConfig, DEFAULT_SCHEMA_ID},
};
use std::{
    collections::BTreeSet,
    fs::{self, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    time::SystemTime,
};

const STAGING_PREFIX: &str = ".import-staging-";
const BACKUP_DIR_NAME: &str = ".import-backup";
const PRESERVE_DIR_NAME: &str = ".import-preserved";
const GENERATED_CUSTOM_SCHEMA: &str = "chimein_pinyin.custom.yaml";
const GENERATED_SCHEMA_LIST: &str = "default.custom.yaml";

#[cfg(test)]
thread_local! {
    static TEST_AFTER_STAGING: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
fn run_test_after_staging_hook() {
    TEST_AFTER_STAGING.with(|slot| {
        if let Some(hook) = slot.borrow_mut().take() {
            hook();
        }
    });
}

/// Fingerprint of the isolated import directory used by `ChimeIn Inline` to
/// detect Import, Restore, or in-place changes to imported overlay files.
pub type ImportGeneration = Vec<(PathBuf, u64, Option<SystemTime>)>;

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
pub fn import_generation(config: &UserDictionaryConfig) -> Option<ImportGeneration> {
    let import_dir = config.import_dir();
    let meta = fs::symlink_metadata(&import_dir).ok()?;
    let mut entries = Vec::new();
    if meta.file_type().is_symlink() || !meta.is_dir() {
        entries.push((import_dir, meta.len(), meta.modified().ok()));
        return Some(entries);
    }
    collect_generation(&import_dir, &import_dir, &mut entries);
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    Some(entries)
}

fn collect_generation(root: &Path, current: &Path, entries: &mut ImportGeneration) {
    let Ok(read_dir) = fs::read_dir(current) else {
        return;
    };
    for entry in read_dir.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name.starts_with('.') {
            continue;
        }
        if meta.is_dir() {
            collect_generation(root, &path, entries);
            continue;
        }
        let relative = path.strip_prefix(root).unwrap_or(&path).to_path_buf();
        entries.push((relative, meta.len(), meta.modified().ok()));
    }
}

fn bilingual(zh: impl Into<String>, en: impl Into<String>) -> anyhow::Error {
    anyhow::Error::new(DictionaryMessage::new(zh, en))
}

fn dict_error(message: DictionaryMessage) -> anyhow::Error {
    anyhow::Error::new(message)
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

fn preserve_dir(config: &UserDictionaryConfig) -> PathBuf {
    config.user_data_dir.join(PRESERVE_DIR_NAME)
}

fn ensure_real_directory(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => Err(dict_error(DictionaryMessage::new(
            format!("拒绝符号链接：{}", path.display()),
            format!("Refusing symbolic link: {}", path.display()),
        ))),
        Ok(meta) if meta.is_dir() => Ok(()),
        Ok(_) => bail!("{} is not a directory", path.display()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            if let Some(parent) = path.parent() {
                if !parent.as_os_str().is_empty() {
                    ensure_real_directory(parent)?;
                }
            }
            fs::create_dir(path).with_context(|| format!("failed to create {}", path.display()))?;
            Ok(())
        }
        Err(err) => Err(err).with_context(|| format!("cannot stat {}", path.display())),
    }
}

fn reject_symlink_ancestors(root: &Path, dest: &Path) -> Result<()> {
    reject_symlink_if_present(root)?;
    let relative = dest.strip_prefix(root).map_err(|_| {
        dict_error(DictionaryMessage::new(
            "拒绝路径穿越：覆盖目标逃逸出用户词库目录。",
            "Refusing path traversal: overlay destination escaped the user dictionary directory.",
        ))
    })?;
    let mut current = root.to_path_buf();
    for component in relative.components() {
        current.push(component);
        reject_symlink_if_present(&current)?;
    }
    Ok(())
}

fn overlay_path_for_removal(user_data_dir: &Path, relative: &Path) -> Result<PathBuf> {
    if !is_safe_relative_path(relative) {
        return Err(dict_error(DictionaryMessage::new(
            "拒绝路径穿越：覆盖文件路径不安全。",
            "Refusing path traversal: overlay path is unsafe.",
        )));
    }
    let dest = user_data_dir.join(relative);
    reject_symlink_if_present(user_data_dir)?;
    let mut current = user_data_dir.to_path_buf();
    let components: Vec<_> = relative.components().collect();
    // Ancestors must stay real directories. The final component may be a symlink
    // so cleanup can unlink that managed overlay without following it.
    for component in components.iter().take(components.len().saturating_sub(1)) {
        current.push(component);
        reject_symlink_if_present(&current)?;
    }
    Ok(dest)
}

fn copy_file(source: &Path, dest: &Path) -> Result<()> {
    reject_symlink_if_present(source)?;
    if let Some(parent) = dest.parent() {
        ensure_real_directory(parent)?;
    }
    reject_symlink_if_present(dest)?;
    let input =
        fs::File::open(source).with_context(|| format!("cannot read {}", source.display()))?;
    let mut bytes = Vec::new();
    input
        .take(MAX_IMPORT_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .with_context(|| format!("cannot read {}", source.display()))?;
    if bytes.len() as u64 > MAX_IMPORT_FILE_BYTES {
        return Err(dict_error(DictionaryMessage::new(
            format!(
                "文件过大：{}（上限 {} MiB）。",
                source.display(),
                MAX_IMPORT_FILE_BYTES / (1024 * 1024)
            ),
            format!(
                "File too large: {} (limit {} MiB).",
                source.display(),
                MAX_IMPORT_FILE_BYTES / (1024 * 1024)
            ),
        )));
    }
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    let mut output = options
        .open(dest)
        .with_context(|| format!("failed to copy {} -> {}", source.display(), dest.display()))?;
    if let Err(err) = output.write_all(&bytes) {
        drop(output);
        discard_partial_overlay(dest);
        return Err(err)
            .with_context(|| format!("failed to copy {} -> {}", source.display(), dest.display()));
    }
    Ok(())
}

fn discard_partial_overlay(dest: &Path) {
    if let Ok(meta) = fs::symlink_metadata(dest) {
        if meta.is_file() && !meta.file_type().is_symlink() {
            let _ = fs::remove_file(dest);
        }
    }
}

fn remove_dir_if_exists(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => {
            fs::remove_file(path)
                .with_context(|| format!("failed to remove {}", path.display()))?;
        }
        Ok(_) => {
            fs::remove_dir_all(path)
                .with_context(|| format!("failed to remove {}", path.display()))?;
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => {
            return Err(err).with_context(|| format!("cannot stat {}", path.display()));
        }
    }
    Ok(())
}

fn overlay_destination(user_data_dir: &Path, relative: &Path) -> Result<PathBuf> {
    if !is_safe_relative_path(relative) {
        return Err(dict_error(DictionaryMessage::new(
            "拒绝路径穿越：覆盖文件路径不安全。",
            "Refusing path traversal: overlay path is unsafe.",
        )));
    }
    let dest = user_data_dir.join(relative);
    if dest
        .components()
        .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return Err(dict_error(DictionaryMessage::new(
            "拒绝路径穿越：覆盖目标逃逸出用户词库目录。",
            "Refusing path traversal: overlay destination escaped the user dictionary directory.",
        )));
    }
    reject_symlink_ancestors(user_data_dir, &dest)?;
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

fn write_schema_list_patch(staging: &Path, schema_id: &str) -> Result<PathBuf> {
    if schema_id.is_empty()
        || schema_id
            .chars()
            .any(|ch| !(ch.is_ascii_alphanumeric() || ch == '_' || ch == '-'))
    {
        return Err(dict_error(DictionaryMessage::new(
            "导入的 schema_id 含有不支持的字符。",
            "The imported schema_id contains unsupported characters.",
        )));
    }
    let relative = PathBuf::from(GENERATED_SCHEMA_LIST);
    let body = format!("patch:\n  schema_list:\n    - schema: {schema_id}\n");
    fs::write(staging.join(&relative), body)?;
    Ok(relative)
}

fn has_default_custom(files: &[PathBuf]) -> bool {
    files.iter().any(|relative| {
        relative
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.eq_ignore_ascii_case(GENERATED_SCHEMA_LIST))
    })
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

fn remove_failed_import_overlays(
    config: &UserDictionaryConfig,
    overlay_files: &[String],
) -> Result<()> {
    for relative in overlay_files {
        if !is_safe_relative_path(Path::new(relative)) {
            bail!("import manifest contains an unsafe overlay path");
        }
        let dest = match overlay_path_for_removal(&config.user_data_dir, Path::new(relative)) {
            Ok(dest) => dest,
            // A symlinked ancestor would make stat/remove follow outside user_data_dir.
            Err(_) => continue,
        };
        match fs::symlink_metadata(&dest) {
            // A symlink or directory blocked activation before this import wrote
            // the overlay. Leave that pre-existing path alone and keep rolling back.
            Ok(meta) if meta.file_type().is_symlink() || meta.is_dir() => {}
            Ok(meta) if meta.is_file() => {
                let imported = config.import_dir().join(relative);
                let same_as_import = fs::read(&dest).ok() == fs::read(&imported).ok()
                    && fs::symlink_metadata(&imported)
                        .map(|item| item.is_file() && !item.file_type().is_symlink())
                        .unwrap_or(false);
                if same_as_import {
                    fs::remove_file(&dest)
                        .with_context(|| format!("failed to remove overlay {}", dest.display()))?;
                }
            }
            Ok(_) => bail!("overlay path is not a file: {}", dest.display()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => {
                return Err(err).with_context(|| format!("cannot stat {}", dest.display()));
            }
        }
    }
    Ok(())
}

fn remove_overlay_files(config: &UserDictionaryConfig, overlay_files: &[String]) -> Result<()> {
    for relative in overlay_files {
        let dest = overlay_path_for_removal(&config.user_data_dir, Path::new(relative))?;
        match fs::symlink_metadata(&dest) {
            Ok(meta) if meta.file_type().is_symlink() || meta.is_file() => {
                fs::remove_file(&dest)
                    .with_context(|| format!("failed to remove overlay {}", dest.display()))?;
            }
            Ok(_) => {
                bail!("overlay path is not a file: {}", dest.display());
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => {
                return Err(err).with_context(|| format!("cannot stat {}", dest.display()));
            }
        }
        if dest.exists() {
            bail!("failed to remove overlay {}", dest.display());
        }
    }
    Ok(())
}

fn preserve_collision(
    config: &UserDictionaryConfig,
    relative: &str,
    owned: &BTreeSet<String>,
    preserved: &mut BTreeSet<String>,
) -> Result<()> {
    if owned.contains(relative) || preserved.contains(relative) {
        return Ok(());
    }
    let dest = overlay_destination(&config.user_data_dir, Path::new(relative))?;
    match fs::symlink_metadata(&dest) {
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(dict_error(DictionaryMessage::new(
                format!("拒绝符号链接：{}", dest.display()),
                format!("Refusing symbolic link: {}", dest.display()),
            )));
        }
        Ok(meta) if meta.is_file() => {
            let backup = preserve_dir(config).join(relative);
            if let Some(parent) = backup.parent() {
                ensure_real_directory(parent)?;
            }
            reject_symlink_if_present(&backup)?;
            if backup.exists() {
                bail!("preserved overlay already exists: {}", backup.display());
            }
            fs::rename(&dest, &backup).with_context(|| {
                format!("failed to preserve existing user file {}", dest.display())
            })?;
            preserved.insert(relative.to_owned());
        }
        Ok(_) => bail!("overlay destination is not a file: {}", dest.display()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => {
            return Err(err).with_context(|| format!("cannot stat {}", dest.display()));
        }
    }
    Ok(())
}

fn restore_preserved_files(
    config: &UserDictionaryConfig,
    preserved_files: &[String],
    still_overlaid: &BTreeSet<String>,
) -> Result<()> {
    for relative in preserved_files {
        if still_overlaid.contains(relative) {
            continue;
        }
        let backup = preserve_dir(config).join(relative);
        let dest = overlay_destination(&config.user_data_dir, Path::new(relative))?;
        match fs::symlink_metadata(&backup) {
            Ok(meta) if meta.is_file() && !meta.file_type().is_symlink() => {
                if dest.exists() {
                    bail!(
                        "cannot restore preserved user file because {} already exists",
                        dest.display()
                    );
                }
                if let Some(parent) = dest.parent() {
                    ensure_real_directory(parent)?;
                }
                fs::rename(&backup, &dest).with_context(|| {
                    format!("failed to restore preserved user file {}", dest.display())
                })?;
            }
            Ok(_) => bail!("preserved path is not a regular file: {}", backup.display()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => {
                return Err(err).with_context(|| format!("cannot stat {}", backup.display()));
            }
        }
    }
    Ok(())
}

fn owned_overlays(previous: Option<&ImportManifest>) -> BTreeSet<String> {
    previous
        .map(|manifest| manifest.overlay_files.iter().cloned().collect())
        .unwrap_or_default()
}

fn activate_manifest(
    config: &UserDictionaryConfig,
    manifest: &ImportManifest,
    previous: Option<&ImportManifest>,
) -> Result<ImportManifest> {
    let import_dir = config.import_dir();
    ensure_real_directory(&config.user_data_dir)?;
    let owned = owned_overlays(previous);
    let mut preserved: BTreeSet<String> = previous
        .map(|item| item.preserved_files.iter().cloned().collect())
        .unwrap_or_default();
    for relative in &manifest.overlay_files {
        let source = import_dir.join(relative);
        reject_symlink_if_present(&source)?;
        if !source.is_file() {
            return Err(dict_error(DictionaryMessage::new(
                format!("已导入词库缺少文件：{relative}"),
                format!("Imported dictionary is missing file: {relative}"),
            )));
        }
        let preserved_before = preserved.len();
        preserve_collision(config, relative, &owned, &mut preserved)?;
        if preserved.len() != preserved_before {
            // Persist immediately so a later activation failure can roll the
            // user's original file back from the on-disk manifest.
            let mut partial = manifest.clone();
            partial.preserved_files = preserved.iter().cloned().collect();
            write_manifest(&import_dir, &partial)?;
        }
        let dest = overlay_destination(&config.user_data_dir, Path::new(relative))?;
        copy_file(&source, &dest)?;
    }
    let new_overlays: BTreeSet<String> = manifest.overlay_files.iter().cloned().collect();
    if let Some(previous) = previous {
        let stale: Vec<String> = previous
            .overlay_files
            .iter()
            .filter(|file| !new_overlays.contains(*file))
            .cloned()
            .collect();
        remove_overlay_files(config, &stale)?;
    }
    let preserved_files: Vec<String> = preserved.iter().cloned().collect();
    restore_preserved_files(config, &preserved_files, &new_overlays)?;
    let mut activated = manifest.clone();
    activated.preserved_files = preserved_files;
    if activated.preserved_files != manifest.preserved_files {
        write_manifest(&import_dir, &activated)?;
    }
    Ok(activated)
}

/// Copies a validated import from the isolated `user/` directory into the Rime
/// user data directory so `librime` can deploy it. Never writes to the bundled
/// shared data directory.
pub fn activate_imported_overlay(config: &UserDictionaryConfig) -> Result<Option<ImportManifest>> {
    let import_dir = config.import_dir();
    match fs::symlink_metadata(&import_dir) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => {
            return Err(err).with_context(|| format!("cannot stat {}", import_dir.display()));
        }
        Ok(_) => {}
    }
    let manifest = read_manifest(&import_dir)?;
    if !overlay_files_are_present(&import_dir, &manifest) {
        return Err(dict_error(DictionaryMessage::new(
            "已导入词库缺少覆盖文件。",
            "Imported dictionary overlay files are missing.",
        )));
    }
    Ok(Some(activate_manifest(config, &manifest, Some(&manifest))?))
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

fn collect_import_relatives(import_dir: &Path) -> Result<Vec<String>> {
    let mut files = Vec::new();
    collect_relative_files(import_dir, import_dir, &mut files)?;
    files.retain(|relative| relative != IMPORT_MANIFEST_NAME);
    Ok(files)
}

fn collect_preserved_relatives(config: &UserDictionaryConfig) -> Result<Vec<String>> {
    let root = preserve_dir(config);
    match fs::symlink_metadata(&root) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => {
            return Err(err).with_context(|| format!("cannot stat {}", root.display()));
        }
        Ok(meta) if meta.file_type().is_symlink() || !meta.is_dir() => {
            bail!("preserved overlay directory is not a real directory");
        }
        Ok(_) => {}
    }
    let mut files = Vec::new();
    collect_relative_files(&root, &root, &mut files)?;
    Ok(files)
}

fn collect_relative_files(root: &Path, current: &Path, out: &mut Vec<String>) -> Result<()> {
    reject_symlink_if_present(current)?;
    let entries = fs::read_dir(current)
        .with_context(|| format!("cannot read directory {}", current.display()))?;
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)?;
        if meta.file_type().is_symlink() {
            bail!("refusing symbolic link {}", path.display());
        }
        if meta.is_dir() {
            collect_relative_files(root, &path, out)?;
            continue;
        }
        if !meta.is_file() {
            continue;
        }
        let relative = path
            .strip_prefix(root)
            .context("imported path escaped the import directory")?;
        if is_safe_relative_path(relative) {
            out.push(relative.to_string_lossy().replace('\\', "/"));
        }
    }
    Ok(())
}

fn restore_after_failure(config: &UserDictionaryConfig) -> Result<()> {
    let import_dir = config.import_dir();
    let mut overlay_files = Vec::new();
    let mut preserved_files = Vec::new();
    match fs::symlink_metadata(&import_dir) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => {
            return Err(err).with_context(|| format!("cannot stat {}", import_dir.display()));
        }
        Ok(_) => match read_manifest(&import_dir) {
            Ok(manifest) => {
                overlay_files = manifest.overlay_files;
                preserved_files = manifest.preserved_files;
            }
            Err(_) => {
                overlay_files = collect_import_relatives(&import_dir).unwrap_or_default();
            }
        },
    }
    for relative in collect_preserved_relatives(config).unwrap_or_default() {
        if !preserved_files.iter().any(|file| file == &relative) {
            preserved_files.push(relative);
        }
    }
    if !overlay_files
        .iter()
        .any(|file| file == GENERATED_CUSTOM_SCHEMA)
        && config.user_data_dir.join(GENERATED_CUSTOM_SCHEMA).exists()
        && overlay_files.is_empty()
    {
        overlay_files.push(GENERATED_CUSTOM_SCHEMA.to_owned());
    }
    remove_overlay_files(config, &overlay_files)?;
    let overlaid = BTreeSet::new();
    restore_preserved_files(config, &preserved_files, &overlaid)?;
    remove_dir_if_exists(&import_dir)?;
    remove_dir_if_exists(&preserve_dir(config))?;
    for relative in &overlay_files {
        if preserved_files.iter().any(|file| file == relative) {
            continue;
        }
        let dest = overlay_path_for_removal(&config.user_data_dir, Path::new(relative))?;
        if fs::symlink_metadata(&dest).is_ok() {
            bail!(
                "custom overlay remains after fallback cleanup: {}",
                dest.display()
            );
        }
    }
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
///
/// Callers that already hold a live `RimeTypingEngine` must drop it before
/// calling this function. `librime` keeps one runtime per process, and opening a
/// replacement while the previous session is alive waits until that session is
/// released.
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
    Ok(())
}

fn rollback_import(
    config: &UserDictionaryConfig,
    previous: Option<&ImportManifest>,
    newly_activated: Option<&ImportManifest>,
    backup: &Path,
) -> Result<()> {
    let previous_overlays = owned_overlays(previous);
    let previous_preserved: BTreeSet<String> = previous
        .map(|manifest| manifest.preserved_files.iter().cloned().collect())
        .unwrap_or_default();
    if let Some(activated) = newly_activated {
        let extra: Vec<String> = activated
            .overlay_files
            .iter()
            .filter(|file| !previous_overlays.contains(*file))
            .cloned()
            .collect();
        remove_failed_import_overlays(config, &extra)?;
    }
    let mut preserved_now: BTreeSet<String> = newly_activated
        .map(|manifest| manifest.preserved_files.iter().cloned().collect())
        .unwrap_or_default();
    preserved_now.extend(collect_preserved_relatives(config)?);
    let newly_preserved: Vec<String> = preserved_now
        .into_iter()
        .filter(|file| !previous_preserved.contains(file))
        .collect();
    restore_preserved_files(config, &newly_preserved, &previous_overlays)?;

    if backup.exists() {
        remove_dir_if_exists(&config.import_dir())?;
        fs::rename(backup, config.import_dir())
            .with_context(|| format!("failed to restore {}", config.import_dir().display()))?;
    } else if previous.is_none() {
        remove_dir_if_exists(&config.import_dir())?;
    }
    if let Some(previous) = previous {
        activate_manifest(config, previous, Some(previous))?;
    }
    Ok(())
}

/// Imports a local Rime dictionary file or directory after validation and a
/// trial deploy. On failure the previously active dictionary is left unchanged.
pub fn import_user_dictionary(
    config: &UserDictionaryConfig,
    source: &Path,
) -> Result<PinyinDictionaryStatus> {
    let files = collect_import_files(source).map_err(map_collect_error)?;
    ensure_real_directory(&config.user_data_dir)?;

    let staging = config
        .user_data_dir
        .join(format!("{STAGING_PREFIX}{}", std::process::id()));
    remove_dir_if_exists(&staging)?;
    fs::create_dir_all(&staging)?;
    #[cfg(test)]
    run_test_after_staging_hook();

    let result = finish_staged_import(config, source, &files, &staging);
    if result.is_err() {
        // A successful import already renamed staging onto the import directory.
        let _ = remove_dir_if_exists(&staging);
    }
    result
}

fn finish_staged_import(
    config: &UserDictionaryConfig,
    source: &Path,
    files: &[ImportFile],
    staging: &Path,
) -> Result<PinyinDictionaryStatus> {
    let mut overlay_relatives = Vec::new();
    for file in files {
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
    } else if schema_id != DEFAULT_SCHEMA_ID && !has_default_custom(&overlay_relatives) {
        overlay_relatives.push(write_schema_list_patch(&staging, &schema_id)?);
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
    let previous = match fs::symlink_metadata(config.import_dir()) {
        Ok(meta) if meta.file_type().is_symlink() || !meta.is_dir() => {
            let _ = remove_dir_if_exists(&staging);
            return Err(dict_error(DictionaryMessage::new(
                "当前导入目录不是可替换的本地词库目录。",
                "The current import path is not a replaceable local dictionary directory.",
            )));
        }
        Ok(_) => match read_manifest(&config.import_dir()) {
            Ok(manifest) => Some(manifest),
            Err(_) => {
                // A missing or corrupt manifest cannot stay active. Clear that
                // broken overlay so this validated replacement can repair it.
                if let Err(err) = restore_after_failure(config) {
                    let _ = remove_dir_if_exists(&staging);
                    return Err(err);
                }
                None
            }
        },
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => {
            let _ = remove_dir_if_exists(&staging);
            return Err(err).context("cannot inspect the current import directory");
        }
    };
    let manifest = ImportManifest {
        display_name: display_name.clone(),
        schema_id,
        overlay_files: overlay_files.clone(),
        preserved_files: previous
            .as_ref()
            .map(|item| item.preserved_files.clone())
            .unwrap_or_default(),
    };
    write_manifest(&staging, &manifest)?;

    let backup = config.user_data_dir.join(BACKUP_DIR_NAME);
    if let Err(err) = atomic_replace_dir(&staging, &config.import_dir(), &backup) {
        let _ = remove_dir_if_exists(&staging);
        return Err(err);
    }

    match activate_manifest(config, &manifest, previous.as_ref()) {
        Ok(_) => {
            remove_dir_if_exists(&backup)?;
            Ok(PinyinDictionaryStatus::Custom { display_name })
        }
        Err(err) => {
            let activated =
                read_manifest(&config.import_dir()).unwrap_or_else(|_| manifest.clone());
            if let Err(rollback_err) =
                rollback_import(config, previous.as_ref(), Some(&activated), &backup)
            {
                return Err(err.context(format!(
                    "import failed and the previous dictionary could not be restored: {rollback_err:#}"
                )));
            }
            Err(err)
        }
    }
}

/// Removes the user import overlay and restores the bundled Apache-2.0 dictionary.
pub fn restore_bundled_dictionary(config: &UserDictionaryConfig) -> Result<PinyinDictionaryStatus> {
    restore_after_failure(config)?;
    Ok(dictionary_status(&config.import_dir()))
}

/// Current dictionary status for settings and tests.
#[must_use]
pub fn current_status(config: &UserDictionaryConfig) -> PinyinDictionaryStatus {
    dictionary_status(&config.import_dir())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn copy_file_rejects_a_source_larger_than_the_import_limit() {
        let tmp = TempDir::new().unwrap();
        let source = tmp.path().join("huge.dict.yaml");
        let dest = tmp.path().join("copied.dict.yaml");
        let oversized = vec![b'a'; (MAX_IMPORT_FILE_BYTES as usize) + 1];
        fs::write(&source, oversized).unwrap();

        let err = copy_file(&source, &dest).unwrap_err().to_string();
        assert!(
            err.contains("过大") || err.contains("too large") || err.contains("File too large"),
            "unexpected error: {err}"
        );
        assert!(!dest.exists());
    }

    #[test]
    fn discard_partial_overlay_removes_a_truncated_regular_file() {
        let tmp = TempDir::new().unwrap();
        let dest = tmp.path().join("partial.dict.yaml");
        fs::write(&dest, "truncated").unwrap();
        discard_partial_overlay(&dest);
        assert!(!dest.exists());
    }

    fn staging_left(user_data_dir: &Path) -> bool {
        fs::read_dir(user_data_dir)
            .map(|entries| {
                entries.flatten().any(|entry| {
                    entry
                        .file_name()
                        .to_str()
                        .is_some_and(|name| name.starts_with(STAGING_PREFIX))
                })
            })
            .unwrap_or(false)
    }

    #[test]
    fn oversized_copy_after_collection_does_not_leave_staging() {
        let tmp = TempDir::new().unwrap();
        let shared = crate::resolve_shared_data_dir(None).unwrap();
        let config = UserDictionaryConfig::for_app_data_dir(shared, tmp.path());
        let source = tmp.path().join("user_custom.dict.yaml");
        fs::write(
            &source,
            "---\nname: user_custom\nversion: \"0.1\"\nsort: by_weight\n...\n你好\tni hao\t1000\n",
        )
        .unwrap();

        let grown = source.clone();
        TEST_AFTER_STAGING.with(|slot| {
            *slot.borrow_mut() = Some(Box::new(move || {
                let oversized = vec![b'a'; (MAX_IMPORT_FILE_BYTES as usize) + 1];
                fs::write(&grown, oversized).unwrap();
            }));
        });

        let err = import_user_dictionary(&config, &source)
            .expect_err("a source that grew after collection must fail the copy size check");
        let text = err.to_string();
        assert!(
            text.contains("过大") || text.contains("too large") || text.contains("File too large"),
            "unexpected error: {text}"
        );
        assert!(
            !staging_left(&config.user_data_dir),
            "failed oversized copy must not leave .import-staging-{{pid}}"
        );
    }
}
