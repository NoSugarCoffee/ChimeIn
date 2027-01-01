//! Local Rime dictionary import validation, isolated storage, and status.
//!
//! These helpers never touch the network and never write into the bundled
//! Apache-2.0 shared data directory. Deployment probing lives in `chimein-rime`.

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Component, Path, PathBuf},
};

/// Maximum size of a single imported Rime source file.
pub const MAX_IMPORT_FILE_BYTES: u64 = 32 * 1024 * 1024;
/// Maximum combined size of one import.
pub const MAX_IMPORT_TOTAL_BYTES: u64 = 128 * 1024 * 1024;
/// Maximum number of files accepted from one import.
pub const MAX_IMPORT_FILES: usize = 256;
/// Manifest written beside a validated import.
pub const IMPORT_MANIFEST_NAME: &str = "import.json";

/// Persisted record of an activated user import.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportManifest {
    pub display_name: String,
    pub schema_id: String,
    pub overlay_files: Vec<String>,
    /// Pre-existing user Rime files moved aside before an overlay write.
    #[serde(default)]
    pub preserved_files: Vec<String>,
}

/// User-visible status of the Pinyin typing dictionary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PinyinDictionaryStatus {
    Bundled,
    Custom { display_name: String },
}

/// Bilingual, user-readable import or load failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DictionaryMessage {
    pub zh: String,
    pub en: String,
}

impl DictionaryMessage {
    #[must_use]
    pub fn new(zh: impl Into<String>, en: impl Into<String>) -> Self {
        Self {
            zh: zh.into(),
            en: en.into(),
        }
    }

    #[must_use]
    pub fn pick(&self, zh: bool) -> &str {
        if zh {
            &self.zh
        } else {
            &self.en
        }
    }
}

impl std::fmt::Display for DictionaryMessage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} / {}", self.zh, self.en)
    }
}

impl std::error::Error for DictionaryMessage {}

/// One source file accepted for import: absolute source path and relative destination.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportFile {
    pub source: PathBuf,
    pub relative: PathBuf,
    pub bytes: u64,
}

/// Returns `true` when `relative` stays inside the import root with no `..` or prefix.
#[must_use]
pub fn is_safe_relative_path(relative: &Path) -> bool {
    if relative.as_os_str().is_empty() || relative.is_absolute() {
        return false;
    }
    relative.components().all(|component| match component {
        Component::Normal(name) => {
            let text = name.to_string_lossy();
            !text.is_empty() && text != "." && text != ".." && !text.contains('\0')
        }
        _ => false,
    })
}

/// File chosen through the settings panel: `.dict.yaml` or `.schema.yaml`.
#[must_use]
pub fn is_importable_file_name(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| {
            let lower = name.to_ascii_lowercase();
            lower.ends_with(".dict.yaml") || lower.ends_with(".schema.yaml")
        })
}

/// Source files copied from a user directory.
#[must_use]
pub fn is_rime_source_file(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|ext| ext.to_str()).map(str::to_ascii_lowercase),
        Some(ext) if matches!(ext.as_str(), "yaml" | "yml" | "txt")
    )
}

fn is_plugin_or_binary(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|ext| ext.to_str()).map(str::to_ascii_lowercase),
        Some(ext) if matches!(
            ext.as_str(),
            "lua" | "so" | "dylib" | "dll" | "exe" | "bin" | "octagram" | "gram"
        )
    )
}

fn dict_error(message: DictionaryMessage) -> anyhow::Error {
    anyhow::Error::new(message)
}

fn reject_symlink(path: &Path) -> Result<()> {
    let meta =
        fs::symlink_metadata(path).with_context(|| format!("cannot stat {}", path.display()))?;
    if meta.file_type().is_symlink() {
        return Err(dict_error(DictionaryMessage::new(
            format!("拒绝符号链接：{}", path.display()),
            format!("Refusing symbolic link: {}", path.display()),
        )));
    }
    Ok(())
}

/// Rejects a symlink at `path` when the path exists.
pub fn reject_symlink_if_present(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(_) => reject_symlink(path),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err).with_context(|| format!("cannot stat {}", path.display())),
    }
}

fn ensure_under_root(root: &Path, path: &Path) -> Result<PathBuf> {
    let canonical_root =
        fs::canonicalize(root).with_context(|| format!("cannot resolve {}", root.display()))?;
    let canonical =
        fs::canonicalize(path).with_context(|| format!("cannot resolve {}", path.display()))?;
    if !canonical.starts_with(&canonical_root) {
        return Err(dict_error(DictionaryMessage::new(
            "拒绝路径穿越：导入文件必须位于所选目录内。",
            "Refusing path traversal: imported files must stay inside the selected directory.",
        )));
    }
    Ok(canonical)
}

fn check_file_size(path: &Path, bytes: u64) -> Result<()> {
    if bytes > MAX_IMPORT_FILE_BYTES {
        return Err(dict_error(DictionaryMessage::new(
            format!(
                "文件过大：{}（上限 {} MiB）。",
                path.display(),
                MAX_IMPORT_FILE_BYTES / (1024 * 1024)
            ),
            format!(
                "File too large: {} (limit {} MiB).",
                path.display(),
                MAX_IMPORT_FILE_BYTES / (1024 * 1024)
            ),
        )));
    }
    Ok(())
}

fn collect_dir_files(root: &Path, current: &Path, out: &mut Vec<ImportFile>) -> Result<()> {
    reject_symlink(current)?;
    let entries = fs::read_dir(current)
        .with_context(|| format!("cannot read directory {}", current.display()))?;
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        reject_symlink(&path)?;
        let meta = entry.metadata()?;
        if meta.is_dir() {
            collect_dir_files(root, &path, out)?;
            continue;
        }
        if !meta.is_file() {
            continue;
        }
        if is_plugin_or_binary(&path) {
            return Err(dict_error(DictionaryMessage::new(
                    format!(
                        "不支持的插件或二进制文件：{}。ChimeIn 仅导入本地 Rime YAML/TXT 词库。",
                        path.file_name().and_then(|n| n.to_str()).unwrap_or("?")
                    ),
                    format!(
                        "Unsupported plugin or binary file: {}. ChimeIn imports local Rime YAML/TXT dictionaries only.",
                        path.file_name().and_then(|n| n.to_str()).unwrap_or("?")
                    ),
                )));
        }
        if !is_rime_source_file(&path) {
            continue;
        }
        let relative = path
            .strip_prefix(root)
            .context("imported path escaped the selected directory")?
            .to_path_buf();
        if !is_safe_relative_path(&relative) {
            return Err(dict_error(DictionaryMessage::new(
                "拒绝路径穿越：导入文件名包含非法路径。",
                "Refusing path traversal: an imported file name is not a safe relative path.",
            )));
        }
        let _ = ensure_under_root(root, &path)?;
        check_file_size(&path, meta.len())?;
        out.push(ImportFile {
            source: path,
            relative,
            bytes: meta.len(),
        });
        if out.len() > MAX_IMPORT_FILES {
            return Err(dict_error(DictionaryMessage::new(
                format!("文件过多：一次最多导入 {MAX_IMPORT_FILES} 个词库文件。"),
                format!(
                    "Too many files: import at most {MAX_IMPORT_FILES} dictionary files at once."
                ),
            )));
        }
    }
    Ok(())
}

/// Collects a safe file list from a user-selected file or directory.
pub fn collect_import_files(source: &Path) -> Result<Vec<ImportFile>> {
    if source.as_os_str().is_empty() {
        return Err(dict_error(DictionaryMessage::new(
            "未选择词库文件或目录。",
            "No dictionary file or directory was selected.",
        )));
    }
    if source
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(dict_error(DictionaryMessage::new(
            "拒绝路径穿越：所选路径包含 `..`。",
            "Refusing path traversal: the selected path contains `..`.",
        )));
    }
    reject_symlink(source)?;
    let meta = fs::symlink_metadata(source)
        .with_context(|| format!("cannot stat {}", source.display()))?;
    let mut files = Vec::new();
    if meta.is_file() {
        if !is_importable_file_name(source) {
            return Err(dict_error(DictionaryMessage::new(
                "请选择 `.dict.yaml`、`.schema.yaml` 文件或包含这些文件的目录。",
                "Choose a `.dict.yaml` or `.schema.yaml` file, or a directory that contains them.",
            )));
        }
        check_file_size(source, meta.len())?;
        let name = source
            .file_name()
            .context("selected file has no name")?
            .to_owned();
        files.push(ImportFile {
            source: source.to_path_buf(),
            relative: PathBuf::from(name),
            bytes: meta.len(),
        });
    } else if meta.is_dir() {
        collect_dir_files(source, source, &mut files)?;
        if files.is_empty() {
            return Err(dict_error(DictionaryMessage::new(
                "所选目录中没有可导入的 Rime YAML/TXT 词库文件。",
                "The selected directory contains no importable Rime YAML/TXT dictionary files.",
            )));
        }
    } else {
        return Err(dict_error(DictionaryMessage::new(
            "请选择本地文件或目录。",
            "Choose a local file or directory.",
        )));
    }

    let total: u64 = files.iter().map(|file| file.bytes).sum();
    if total > MAX_IMPORT_TOTAL_BYTES {
        return Err(dict_error(DictionaryMessage::new(
            format!(
                "导入总大小超过上限 {} MiB。",
                MAX_IMPORT_TOTAL_BYTES / (1024 * 1024)
            ),
            format!(
                "Import exceeds the {} MiB total size limit.",
                MAX_IMPORT_TOTAL_BYTES / (1024 * 1024)
            ),
        )));
    }
    files.sort_by(|a, b| a.relative.cmp(&b.relative));
    Ok(files)
}

/// Reads `name:` from a Rime YAML header, if present.
#[must_use]
pub fn yaml_header_name(text: &str) -> Option<String> {
    yaml_header_field(text, "name")
}

/// Reads `schema_id:` from a Rime schema header, if present.
#[must_use]
pub fn yaml_schema_id(text: &str) -> Option<String> {
    yaml_header_field(text, "schema_id")
}

fn yaml_header_field(text: &str, key: &str) -> Option<String> {
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed == "..." {
            break;
        }
        let Some(rest) = trimmed.strip_prefix(key) else {
            continue;
        };
        let rest = rest.trim_start();
        let Some(value) = rest.strip_prefix(':') else {
            continue;
        };
        let value = yaml_scalar_value(value);
        if !value.is_empty() {
            return Some(value);
        }
    }
    None
}

fn yaml_scalar_value(raw: &str) -> String {
    let raw = raw.trim();
    if raw.is_empty() {
        return String::new();
    }
    let quote = raw.as_bytes()[0];
    if quote == b'\'' {
        // YAML single-quoted scalars escape a quote by doubling it; backslash is literal.
        let mut value = String::new();
        let mut chars = raw[1..].chars().peekable();
        while let Some(ch) = chars.next() {
            if ch == '\'' {
                if chars.peek() == Some(&'\'') {
                    chars.next();
                    value.push('\'');
                    continue;
                }
                break;
            }
            value.push(ch);
        }
        return value;
    }
    if quote == b'"' {
        let mut value = String::new();
        let mut chars = raw[1..].chars();
        while let Some(ch) = chars.next() {
            if ch == '"' {
                break;
            }
            if ch == '\\' {
                if let Some(escaped) = chars.next() {
                    value.push(escaped);
                }
                continue;
            }
            value.push(ch);
        }
        return value;
    }
    let uncommented = match raw.find(" #") {
        Some(index) => &raw[..index],
        None if raw.starts_with('#') => "",
        None => raw,
    };
    uncommented.trim().to_owned()
}

fn require_regular_overlay(import_dir: &Path, relative: &str) -> Result<()> {
    if !is_safe_relative_path(Path::new(relative)) {
        bail!("import manifest contains an unsafe overlay path");
    }
    reject_symlink_if_present(import_dir)?;
    let mut current = import_dir.to_path_buf();
    for component in Path::new(relative).components() {
        current.push(component);
        reject_symlink_if_present(&current)?;
    }
    let meta = fs::symlink_metadata(&current)
        .with_context(|| format!("imported overlay is missing: {}", current.display()))?;
    if !meta.is_file() {
        bail!(
            "imported overlay is not a regular file: {}",
            current.display()
        );
    }
    Ok(())
}

/// Returns `true` when every manifest overlay is an existing regular file.
#[must_use]
pub fn overlay_files_are_present(import_dir: &Path, manifest: &ImportManifest) -> bool {
    !manifest.overlay_files.is_empty()
        && manifest
            .overlay_files
            .iter()
            .all(|relative| require_regular_overlay(import_dir, relative).is_ok())
}

/// Loads the import manifest from an isolated import directory.
pub fn read_manifest(import_dir: &Path) -> Result<ImportManifest> {
    reject_symlink(import_dir)?;
    let path = import_dir.join(IMPORT_MANIFEST_NAME);
    reject_symlink(&path)?;
    let bytes = fs::read(&path).with_context(|| format!("cannot read {}", path.display()))?;
    let manifest: ImportManifest =
        serde_json::from_slice(&bytes).with_context(|| format!("invalid {}", path.display()))?;
    if manifest.display_name.trim().is_empty()
        || manifest.schema_id.trim().is_empty()
        || manifest.overlay_files.is_empty()
    {
        bail!("import manifest is incomplete");
    }
    for file in manifest
        .overlay_files
        .iter()
        .chain(manifest.preserved_files.iter())
    {
        if !is_safe_relative_path(Path::new(file)) {
            bail!("import manifest contains an unsafe overlay path");
        }
    }
    Ok(manifest)
}

/// Writes the import manifest atomically.
pub fn write_manifest(import_dir: &Path, manifest: &ImportManifest) -> Result<()> {
    fs::create_dir_all(import_dir)?;
    let path = import_dir.join(IMPORT_MANIFEST_NAME);
    let tmp = import_dir.join("import.json.tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(manifest)?)?;
    fs::rename(&tmp, &path)?;
    Ok(())
}

/// Current Pinyin dictionary status for the settings page.
#[must_use]
pub fn dictionary_status(import_dir: &Path) -> PinyinDictionaryStatus {
    match read_manifest(import_dir) {
        Ok(manifest) if overlay_files_are_present(import_dir, &manifest) => {
            PinyinDictionaryStatus::Custom {
                display_name: manifest.display_name,
            }
        }
        _ => PinyinDictionaryStatus::Bundled,
    }
}

/// Display name derived from the selected source and collected files.
#[must_use]
pub fn display_name_for(source: &Path, files: &[ImportFile]) -> String {
    for file in files {
        if file
            .relative
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.to_ascii_lowercase().ends_with(".dict.yaml"))
        {
            if let Ok(text) = fs::read_to_string(&file.source) {
                if let Some(name) = yaml_header_name(&text) {
                    return name;
                }
            }
        }
    }
    source
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("custom")
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    use tempfile::TempDir;

    #[test]
    fn rejects_parent_components_and_absolute_relative_paths() {
        assert!(!is_safe_relative_path(Path::new("../escape.dict.yaml")));
        assert!(!is_safe_relative_path(Path::new("/tmp/abs.dict.yaml")));
        assert!(!is_safe_relative_path(Path::new("foo/../../x.dict.yaml")));
        assert!(is_safe_relative_path(Path::new("pinyin.dict.yaml")));
        assert!(is_safe_relative_path(Path::new("cn_dicts/base.dict.yaml")));
    }

    #[test]
    fn collects_dict_file_and_rejects_other_extensions() {
        let tmp = TempDir::new().unwrap();
        let dict = tmp.path().join("custom.dict.yaml");
        fs::write(&dict, "---\nname: custom\n...\n你好\tni hao\n").unwrap();
        let files = collect_import_files(&dict).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].relative, PathBuf::from("custom.dict.yaml"));

        let txt = tmp.path().join("notes.txt");
        fs::write(&txt, "nope").unwrap();
        let err = collect_import_files(&txt).unwrap_err().to_string();
        assert!(err.contains(".dict.yaml") || err.contains("dict.yaml"));
    }

    #[test]
    fn rejects_symlink_escape_and_parent_dir_source() {
        let tmp = TempDir::new().unwrap();
        let outside = tmp.path().join("outside.dict.yaml");
        fs::write(&outside, "---\nname: outside\n...\n").unwrap();
        let dir = tmp.path().join("pack");
        fs::create_dir(&dir).unwrap();
        symlink(&outside, dir.join("linked.dict.yaml")).unwrap();
        let err = collect_import_files(&dir).unwrap_err().to_string();
        assert!(err.contains("符号链接") || err.contains("symbolic link"));

        let sneaky = tmp.path().join("pack").join("..").join("outside.dict.yaml");
        let err = collect_import_files(&sneaky).unwrap_err().to_string();
        assert!(err.contains("..") || err.contains("穿越") || err.contains("traversal"));
    }

    #[test]
    fn rejects_plugin_files_inside_a_directory() {
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path().join("ice");
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("custom.dict.yaml"), "---\nname: custom\n...\n").unwrap();
        fs::write(dir.join("helper.lua"), "-- plugin").unwrap();
        let err = collect_import_files(&dir).unwrap_err().to_string();
        assert!(err.contains("lua") || err.contains("插件") || err.contains("plugin"));
    }

    #[test]
    fn parses_yaml_header_name_and_schema_id() {
        let dict = "---\nname: user_custom\nversion: \"1\"\n...\n词\tci\n";
        assert_eq!(yaml_header_name(dict).as_deref(), Some("user_custom"));
        let schema = "schema:\n  schema_id: luna_pinyin\n  name: Luna\n";
        assert_eq!(yaml_schema_id(schema).as_deref(), Some("luna_pinyin"));
        let commented = "schema:\n  schema_id: my_schema # comment\n  name: \"My Schema\" # keep\n";
        assert_eq!(yaml_schema_id(commented).as_deref(), Some("my_schema"));
        assert_eq!(yaml_header_name(commented).as_deref(), Some("My Schema"));
        let quoted_hash = "schema_id: \"my # schema\" # comment\n";
        assert_eq!(yaml_schema_id(quoted_hash).as_deref(), Some("my # schema"));
        let single_quoted = "name: 'Bob''s Dictionary'\n";
        assert_eq!(
            yaml_header_name(single_quoted).as_deref(),
            Some("Bob's Dictionary")
        );
        let single_backslash = "name: 'Bob\\s Dictionary'\n";
        assert_eq!(
            yaml_header_name(single_backslash).as_deref(),
            Some("Bob\\s Dictionary")
        );
    }

    #[test]
    fn rejects_symlinked_overlay_parent_directory() {
        let tmp = TempDir::new().unwrap();
        let outside = tmp.path().join("outside");
        fs::create_dir(&outside).unwrap();
        fs::write(
            outside.join("custom.dict.yaml"),
            "---\nname: outside\n...\n",
        )
        .unwrap();
        let import_dir = tmp.path().join("user");
        fs::create_dir(&import_dir).unwrap();
        symlink(&outside, import_dir.join("nested")).unwrap();
        fs::write(
            import_dir.join(IMPORT_MANIFEST_NAME),
            r#"{"display_name":"custom","schema_id":"chimein_pinyin","overlay_files":["nested/custom.dict.yaml"]}"#,
        )
        .unwrap();
        assert!(!overlay_files_are_present(
            &import_dir,
            &read_manifest(&import_dir).unwrap()
        ));
        assert_eq!(
            dictionary_status(&import_dir),
            PinyinDictionaryStatus::Bundled
        );
    }

    #[test]
    fn rejects_symlink_import_root_before_reading_manifest() {
        let tmp = TempDir::new().unwrap();
        let real = tmp.path().join("real");
        fs::create_dir(&real).unwrap();
        fs::write(
            real.join(IMPORT_MANIFEST_NAME),
            r#"{"display_name":"custom","schema_id":"chimein_pinyin","overlay_files":["custom.dict.yaml"]}"#,
        )
        .unwrap();
        fs::write(real.join("custom.dict.yaml"), "---\nname: custom\n...\n").unwrap();
        let linked = tmp.path().join("user");
        symlink(&real, &linked).unwrap();
        let err = read_manifest(&linked).unwrap_err().to_string();
        assert!(err.contains("符号链接") || err.contains("symbolic link"));
        assert_eq!(dictionary_status(&linked), PinyinDictionaryStatus::Bundled);
    }

    #[test]
    fn status_is_bundled_when_manifest_overlays_are_missing() {
        let tmp = TempDir::new().unwrap();
        fs::write(
            tmp.path().join(IMPORT_MANIFEST_NAME),
            r#"{"display_name":"custom","schema_id":"chimein_pinyin","overlay_files":["custom.dict.yaml"]}"#,
        )
        .unwrap();
        assert_eq!(
            dictionary_status(tmp.path()),
            PinyinDictionaryStatus::Bundled
        );
        fs::write(
            tmp.path().join("custom.dict.yaml"),
            "---\nname: custom\n...\n",
        )
        .unwrap();
        assert_eq!(
            dictionary_status(tmp.path()),
            PinyinDictionaryStatus::Custom {
                display_name: "custom".into()
            }
        );
    }
}
