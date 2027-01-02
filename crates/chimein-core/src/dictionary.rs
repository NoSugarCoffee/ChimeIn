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

/// Where a personal term came from. Older `dictionary.json` files omit the field.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntrySource {
    #[default]
    Manual,
    VoiceEdit,
    TypingHabit,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DictionaryEntry {
    pub id: String,
    pub preferred: String,
    /// Shared spellings used by dictation replacement and pinyin ranking.
    pub aliases: Vec<String>,
    #[serde(default)]
    pub source: EntrySource,
    #[serde(default)]
    pub use_count: u32,
    /// Mishearing forms. Dictation may replace them. Pinyin ranking ignores them.
    #[serde(default)]
    pub voice_aliases: Vec<String>,
}

impl DictionaryEntry {
    fn forms(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.preferred.as_str())
            .chain(self.aliases.iter().map(String::as_str))
            .chain(self.voice_aliases.iter().map(String::as_str))
    }

    /// Forms that may boost or inject a pinyin candidate.
    pub fn ranking_forms(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.preferred.as_str()).chain(self.aliases.iter().map(String::as_str))
    }

    fn checked(id: String, preferred: String, aliases: Vec<String>) -> Result<Self> {
        Self::checked_with(id, preferred, aliases, Vec::new(), EntrySource::Manual, 0)
    }

    fn checked_with(
        id: String,
        preferred: String,
        aliases: Vec<String>,
        voice_aliases: Vec<String>,
        source: EntrySource,
        use_count: u32,
    ) -> Result<Self> {
        let preferred = preferred.trim().to_owned();
        ensure!(!preferred.is_empty() && !id.is_empty(), "Empty term or ID");
        let mut seen = HashSet::new();
        let clean = clean_aliases(&preferred, &aliases, &mut seen)?;
        let voice = clean_aliases(&preferred, &voice_aliases, &mut seen)?;
        let entry = Self {
            id,
            preferred,
            aliases: clean,
            source,
            use_count,
            voice_aliases: voice,
        };
        ensure!(entry.aliases.len() <= MAX_ALIASES, "Too many aliases");
        ensure!(
            entry.voice_aliases.len() <= MAX_ALIASES,
            "Too many voice aliases"
        );
        ensure!(
            entry
                .forms()
                .all(|v| v.chars().count() <= MAX_CHARS && !v.chars().any(char::is_control)),
            "Invalid term"
        );
        Ok(entry)
    }
}

fn clean_aliases(
    preferred: &str,
    aliases: &[String],
    seen: &mut HashSet<String>,
) -> Result<Vec<String>> {
    let mut clean = Vec::new();
    for a in aliases {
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
    Ok(clean)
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
            ensure!(
                e.aliases.len() <= MAX_ALIASES && e.voice_aliases.len() <= MAX_ALIASES,
                "Too many aliases"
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
        crate::file_lock::with_exclusive_lock(path, || {
            ensure!(Self::load(path)? == *self, "Dictionary changed on disk");
            next.save_atomic(path)?;
            *self = next;
            Ok(())
        })
    }

    /// Reload, record one use, and save while other writers are excluded.
    pub fn record_use_at(path: &Path, preferred: &str) -> Result<Self> {
        crate::file_lock::with_exclusive_lock(path, || {
            let mut dict = Self::load(path)?;
            if dict.record_use(preferred) {
                dict.save_atomic(path)?;
            }
            Ok(dict)
        })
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
            let previous = &self.entries[pos];
            let mut entry = entry;
            entry.source = previous.source;
            entry.use_count = previous.use_count;
            entry.voice_aliases = previous.voice_aliases.clone();
            let rebuilt = DictionaryEntry::checked_with(
                entry.id,
                entry.preferred,
                entry.aliases,
                entry.voice_aliases,
                entry.source,
                entry.use_count,
            )?;
            self.entries[pos] = rebuilt;
        } else {
            ensure!(self.entries.len() < MAX_ENTRIES, "Dictionary full");
            self.entries.push(entry);
        }
        Ok(())
    }

    /// Record one local use of a preferred spelling. Missing terms are ignored.
    pub fn record_use(&mut self, preferred: &str) -> bool {
        let Some(entry) = self
            .entries
            .iter_mut()
            .find(|entry| entry.preferred.eq_ignore_ascii_case(preferred))
        else {
            return false;
        };
        entry.use_count = entry.use_count.saturating_add(1);
        true
    }

    /// Add a dictation-only mishearing alias and raise the local use count.
    pub fn learn_voice_alias(
        &mut self,
        preferred: &str,
        voice_alias: &str,
        source: EntrySource,
        use_count: u32,
    ) -> Result<()> {
        let preferred = preferred.trim();
        let voice_alias = voice_alias.trim();
        ensure!(!preferred.is_empty(), "Empty term");
        if let Some(entry) = self.entries.iter().find(|entry| {
            entry.preferred.eq_ignore_ascii_case(preferred)
                || entry
                    .aliases
                    .iter()
                    .chain(entry.voice_aliases.iter())
                    .any(|alias| alias.eq_ignore_ascii_case(preferred))
        }) {
            let id = entry.id.clone();
            let kept_preferred = entry.preferred.clone();
            let aliases = entry.aliases.clone();
            let mut voice_aliases = entry.voice_aliases.clone();
            let kept_source = entry.source;
            let kept_count = entry.use_count.max(use_count);
            if !voice_alias.is_empty()
                && !kept_preferred.eq_ignore_ascii_case(voice_alias)
                && !aliases
                    .iter()
                    .chain(voice_aliases.iter())
                    .any(|alias| alias.eq_ignore_ascii_case(voice_alias))
            {
                voice_aliases.push(voice_alias.to_owned());
            }
            let rebuilt = DictionaryEntry::checked_with(
                id.clone(),
                kept_preferred,
                aliases,
                voice_aliases,
                kept_source,
                kept_count,
            )?;
            let keys: HashSet<_> = rebuilt.forms().map(str::to_lowercase).collect();
            for existing in self.entries.iter().filter(|entry| entry.id != id) {
                if existing
                    .forms()
                    .any(|form| keys.contains(&form.to_lowercase()))
                {
                    bail!("Term or alias in use");
                }
            }
            let pos = self
                .entries
                .iter()
                .position(|entry| entry.id == id)
                .expect("entry id");
            self.entries[pos] = rebuilt;
            return Ok(());
        }
        let id = (1..)
            .map(|n| format!("personal-{n}"))
            .find(|id| !self.entries.iter().any(|entry| &entry.id == id))
            .unwrap();
        let voice_aliases = if voice_alias.is_empty() || voice_alias.eq_ignore_ascii_case(preferred)
        {
            Vec::new()
        } else {
            vec![voice_alias.to_owned()]
        };
        let entry = DictionaryEntry::checked_with(
            id,
            preferred.to_owned(),
            Vec::new(),
            voice_aliases,
            source,
            use_count.max(1),
        )?;
        let keys: HashSet<_> = entry.forms().map(str::to_lowercase).collect();
        for existing in &self.entries {
            if existing
                .forms()
                .any(|form| keys.contains(&form.to_lowercase()))
            {
                bail!("Term or alias in use");
            }
        }
        ensure!(self.entries.len() < MAX_ENTRIES, "Dictionary full");
        self.entries.push(entry);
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

    #[test]
    fn voice_alias_corrects_dictation_without_becoming_a_standard_alias() {
        let mut dict = PersonalDictionary::default();
        dict.learn_voice_alias("Cursor", "科瑟", EntrySource::VoiceEdit, 1)
            .unwrap();
        let entry = &dict.entries[0];
        assert_eq!(entry.source, EntrySource::VoiceEdit);
        assert_eq!(entry.use_count, 1);
        assert!(entry.aliases.is_empty());
        assert_eq!(dict.apply("科瑟"), "Cursor");
        let raw = serde_json::to_value(&dict).unwrap();
        assert_eq!(raw["entries"][0]["source"], "voice_edit");
    }

    #[test]
    fn locked_use_count_keeps_a_later_unrelated_entry() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("dictionary.json");
        let mut dict = PersonalDictionary::default();
        dict.upsert("1".into(), "Cursor".into(), vec![]).unwrap();
        dict.save_atomic(&path).unwrap();

        let mut other = PersonalDictionary::load(&path).unwrap();
        let mut next = other.clone();
        next.upsert("2".into(), "NebulaGraph".into(), vec![])
            .unwrap();
        other.commit(&path, next).unwrap();

        let updated = PersonalDictionary::record_use_at(&path, "Cursor").unwrap();
        assert_eq!(updated.entries.len(), 2);
        assert!(updated
            .entries
            .iter()
            .any(|entry| entry.preferred == "NebulaGraph"));
        assert_eq!(
            updated
                .entries
                .iter()
                .find(|entry| entry.preferred == "Cursor")
                .unwrap()
                .use_count,
            1
        );
    }

    #[test]
    fn concurrent_use_counts_do_not_lose_updates() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("dictionary.json");
        let mut dict = PersonalDictionary::default();
        dict.upsert("1".into(), "Cursor".into(), vec![]).unwrap();
        dict.save_atomic(&path).unwrap();
        std::thread::scope(|scope| {
            for _ in 0..2 {
                let path = path.clone();
                scope.spawn(move || {
                    for _ in 0..20 {
                        PersonalDictionary::record_use_at(&path, "Cursor").unwrap();
                    }
                });
            }
        });
        let loaded = PersonalDictionary::load(&path).unwrap();
        assert_eq!(loaded.entries[0].use_count, 40);
    }

    #[test]
    fn import_preview_must_be_rebuilt_after_dictionary_metadata_changes() {
        let mut dict = PersonalDictionary::default();
        dict.upsert("1".into(), "Cursor".into(), vec![]).unwrap();
        let preview = dict.preview(b"NebulaGraph\n").unwrap();
        assert!(dict.record_use("Cursor"));
        let rebuilt = dict.preview(b"NebulaGraph\n").unwrap();
        assert_ne!(preview.merged, rebuilt.merged);
        assert_eq!(
            rebuilt
                .merged
                .entries
                .iter()
                .find(|entry| entry.preferred == "Cursor")
                .unwrap()
                .use_count,
            1
        );
    }

    #[test]
    fn older_dictionary_json_loads_as_manual_entries() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("dictionary.json");
        std::fs::write(
            &path,
            r#"{"entries":[{"id":"1","preferred":"Cursor","aliases":["科瑟"]}],"developer_enabled":false}"#,
        )
        .unwrap();
        let dict = PersonalDictionary::load(&path).unwrap();
        assert_eq!(dict.entries[0].source, EntrySource::Manual);
        assert_eq!(dict.entries[0].use_count, 0);
        assert!(dict.entries[0].voice_aliases.is_empty());
        assert_eq!(dict.apply("科瑟"), "Cursor");
    }
}
