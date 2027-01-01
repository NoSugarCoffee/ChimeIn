//! Personal spellings and opt-in local presets for final transcripts.

mod import;
pub use import::{ImportPreview, RowStatus, MAX_FILE_BYTES};

use anyhow::{bail, ensure, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::OnceLock,
};

pub const MAX_ENTRIES: usize = 1000;
pub const MAX_ALIASES: usize = 16;
pub const MAX_CHARS: usize = 128;
pub const DEVELOPER_TSV: &str = include_str!("dictionary/developer.tsv");

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DictionaryEntry {
    pub id: String,
    pub preferred: String,
    pub aliases: Vec<String>,
}

impl DictionaryEntry {
    fn forms(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.preferred.as_str()).chain(self.aliases.iter().map(String::as_str))
    }

    fn checked(id: String, preferred: String, aliases: Vec<String>) -> Result<Self> {
        let preferred = preferred.trim().to_owned();
        ensure!(!preferred.is_empty() && !id.is_empty(), "Empty term or ID");
        let mut seen = HashSet::new();
        let mut clean = Vec::new();
        for a in &aliases {
            let a = a.trim();
            if a.is_empty() || a == preferred {
                continue;
            }
            ensure!(seen.insert(a.to_lowercase()), "Duplicate alias");
            ensure!(
                !preferred.eq_ignore_ascii_case("Claude Code")
                    || !matches!(a.to_ascii_lowercase().as_str(), "cloud code" | "cloudcode"),
                "Ambiguous cloud product"
            );
            clean.push(a.to_owned());
        }
        let entry = Self {
            id,
            preferred,
            aliases: clean,
        };
        ensure!(entry.aliases.len() <= MAX_ALIASES, "Too many aliases");
        ensure!(
            entry
                .forms()
                .all(|v| v.chars().count() <= MAX_CHARS && !v.chars().any(char::is_control)),
            "Invalid term"
        );
        Ok(entry)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonalDictionary {
    pub entries: Vec<DictionaryEntry>,
    #[serde(default)]
    pub developer_enabled: bool,
}

impl PersonalDictionary {
    pub fn default_path() -> Result<PathBuf> {
        Ok(crate::app_data_dir()?.join("dictionary.json"))
    }

    pub fn load(path: &Path) -> Result<Self> {
        let raw = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e.into()),
        };
        let dict: Self = serde_json::from_slice(&raw)?;
        let mut ids = HashSet::new();
        let mut forms = HashSet::new();
        for e in &dict.entries {
            ensure!(
                !e.id.is_empty() && ids.insert(&e.id) && !e.preferred.trim().is_empty(),
                "Invalid entry"
            );
            let keys: HashSet<_> = e.forms().map(str::to_lowercase).collect();
            ensure!(
                keys.into_iter()
                    .all(|key| !key.is_empty() && forms.insert(key)),
                "Invalid forms"
            );
        }
        Ok(dict)
    }

    pub fn save_atomic(&self, path: &Path) -> Result<()> {
        let parent = path.parent().unwrap_or(Path::new("."));
        fs::create_dir_all(parent)?;
        let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
        serde_json::to_writer_pretty(&mut tmp, self)?;
        tmp.flush()?;
        tmp.as_file().sync_all()?;
        tmp.persist(path)?;
        Ok(())
    }

    pub fn commit(&mut self, path: &Path, next: Self) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let lock = fs::File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path.with_extension("lock"))?;
        lock.try_lock()?;
        ensure!(Self::load(path)? == *self, "Dictionary changed on disk");
        next.save_atomic(path)?;
        *self = next;
        Ok(())
    }

    pub fn upsert(&mut self, id: String, preferred: String, aliases: Vec<String>) -> Result<()> {
        let entry = DictionaryEntry::checked(id, preferred, aliases)?;
        let keys: HashSet<_> = entry.forms().map(str::to_lowercase).collect();
        for existing in self.entries.iter().filter(|e| e.id != entry.id) {
            if existing.forms().any(|s| keys.contains(&s.to_lowercase())) {
                bail!("Term or alias in use");
            }
        }
        if let Some(pos) = self.entries.iter().position(|e| e.id == entry.id) {
            self.entries[pos] = entry;
        } else {
            ensure!(self.entries.len() < MAX_ENTRIES, "Dictionary full");
            self.entries.push(entry);
        }
        Ok(())
    }

    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.id != id);
        self.entries.len() != before
    }

    pub fn developer_terms() -> &'static [DictionaryEntry] {
        static TERMS: OnceLock<Vec<DictionaryEntry>> = OnceLock::new();
        TERMS.get_or_init(|| {
            Self::default()
                .preview(DEVELOPER_TSV.as_bytes())
                .expect("bundled terms")
                .merged
                .entries
        })
    }

    fn preset_rules() -> &'static PresetRules {
        static RULES: OnceLock<PresetRules> = OnceLock::new();
        RULES.get_or_init(|| {
            let terms = Self::developer_terms();
            let mut form_owner = HashMap::new();
            let mut by_first: HashMap<char, Vec<(usize, &'static str, &'static str)>> =
                HashMap::new();
            for (idx, entry) in terms.iter().enumerate() {
                for form in entry.forms() {
                    form_owner.insert(form.to_lowercase(), idx);
                    if let Some(c) = form.chars().next() {
                        by_first.entry(lower(c)).or_default().push((
                            idx,
                            form,
                            entry.preferred.as_str(),
                        ));
                    }
                }
            }
            for group in by_first.values_mut() {
                group.sort_by_key(|(_, form, _)| std::cmp::Reverse(form.len()));
            }
            PresetRules {
                form_owner,
                by_first,
            }
        })
    }

    /// Match original input once. Never apply another rule to a replacement.
    pub fn apply(&self, input: &str) -> String {
        if input.is_empty() || (self.entries.is_empty() && !self.developer_enabled) {
            return input.to_owned();
        }
        let presets = self.developer_enabled.then(Self::preset_rules);
        let mut personal_rules = HashMap::<char, Vec<(&str, &str)>>::new();
        let mut shadowed = HashSet::<usize>::new();
        if !self.entries.is_empty() {
            for entry in &self.entries {
                for form in entry.forms() {
                    if let Some(preset_index) = presets {
                        if let Some(&idx) = preset_index.form_owner.get(&form.to_lowercase()) {
                            shadowed.insert(idx);
                        }
                    }
                    if let Some(c) = form.chars().next() {
                        personal_rules
                            .entry(lower(c))
                            .or_default()
                            .push((form, entry.preferred.as_str()));
                    }
                }
            }
            for group in personal_rules.values_mut() {
                group.sort_by_key(|(form, _)| std::cmp::Reverse(form.len()));
            }
        }
        let mut out = String::with_capacity(input.len());
        let mut pos = 0;
        while pos < input.len() {
            let c = input[pos..].chars().next().unwrap();
            let key = lower(c);
            let hit = personal_rules
                .get(&key)
                .and_then(|group| {
                    group
                        .iter()
                        .find_map(|&(form, to)| match_end(input, pos, form).map(|end| (end, to)))
                })
                .or_else(|| {
                    presets
                        .and_then(|p| p.by_first.get(&key))
                        .and_then(|group| {
                            group.iter().find_map(|&(idx, form, to)| {
                                (!shadowed.contains(&idx))
                                    .then(|| match_end(input, pos, form).map(|end| (end, to)))
                                    .flatten()
                            })
                        })
                });
            if let Some((end, to)) = hit {
                out.push_str(to);
                pos = end;
            } else {
                out.push(c);
                pos += c.len_utf8();
            }
        }
        out
    }
}

struct PresetRules {
    form_owner: HashMap<String, usize>,
    by_first: HashMap<char, Vec<(usize, &'static str, &'static str)>>,
}

fn lower(c: char) -> char {
    c.to_lowercase().next().unwrap()
}

fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn match_end(input: &str, start: usize, form: &str) -> Option<usize> {
    if form.starts_with(word) && input[..start].ends_with(word) {
        return None;
    }
    let mut chars = input[start..].chars();
    for expected in form.chars() {
        if !expected.to_lowercase().eq(chars.next()?.to_lowercase()) {
            return None;
        }
    }
    if form.ends_with(word) && chars.as_str().starts_with(word) {
        return None;
    }
    Some(input.len() - chars.as_str().len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_colliding_aliases_and_preserves_unrelated_longer_words() {
        let mut dict = PersonalDictionary::default();
        dict.upsert(
            "1".into(),
            "ChimeIn".into(),
            vec!["chime in".into(), "菜明".into()],
        )
        .unwrap();
        dict.upsert("2".into(), "API".into(), vec!["api".into()])
            .unwrap();

        // Collision rejected (M117)
        assert!(dict
            .upsert("3".into(), "Other".into(), vec!["CHIME IN".into()])
            .is_err());
        assert!(dict.upsert("3".into(), "api".into(), vec![]).is_err());

        // Word-boundary safety: "capital" MUST NOT become "cAPItal", while "api" -> "API"
        let out = dict.apply("今天先确认 capital 的 api 文档，然后发给 菜明。");
        assert_eq!(out, "今天先确认 capital 的 API 文档，然后发给 ChimeIn。");

        // Deleting an entry stops applying its alias (M117)
        assert!(dict.remove("1"));
        let after_del = dict.apply("发给 菜明 和 api");
        assert_eq!(after_del, "发给 菜明 和 API");
    }

    #[test]
    fn atomic_persistence_round_trips() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("dictionary.json");
        let mut dict = PersonalDictionary::default();
        dict.upsert("k1".into(), "NebulaGraph".into(), vec!["nebula".into()])
            .unwrap();
        dict.save_atomic(&path).unwrap();
        let loaded = PersonalDictionary::load(&path).unwrap();
        assert_eq!(loaded, dict);
    }
}
