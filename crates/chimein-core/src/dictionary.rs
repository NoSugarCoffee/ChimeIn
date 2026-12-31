//! Personal Dictionary (`F8`, `M117`).
//!
//! Stores preferred terms and optional aliases, rejects colliding aliases across
//! entries, and applies replacements strictly on word boundaries so unrelated
//! longer words are never corrupted.

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DictionaryEntry {
    pub id: String,
    pub preferred: String,
    pub aliases: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonalDictionary {
    pub entries: Vec<DictionaryEntry>,
}

impl PersonalDictionary {
    pub fn default_path() -> Result<PathBuf> {
        let home = PathBuf::from(std::env::var_os("HOME").context("HOME is not set")?);
        Ok(home.join("Library/Application Support/com.chimein.macos/dictionary.json"))
    }

    pub fn load(path: &Path) -> Result<Self> {
        if !path.is_file() {
            return Ok(Self::default());
        }
        let raw = fs::read_to_string(path)?;
        Ok(serde_json::from_str(&raw)?)
    }

    pub fn save_atomic(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        fs::rename(&tmp, path)?;
        Ok(())
    }

    /// Adds or updates an entry while rejecting empty terms and any alias collision
    /// with another entry's aliases or preferred form (`M117`).
    pub fn upsert(&mut self, id: String, preferred: String, aliases: Vec<String>) -> Result<()> {
        let preferred = preferred.trim().to_owned();
        if preferred.is_empty() {
            bail!("Preferred term cannot be empty");
        }
        let mut clean_aliases = Vec::new();
        let mut local_seen = HashSet::new();
        for a in aliases {
            let trimmed = a.trim();
            if trimmed.is_empty() {
                continue;
            }
            let key = trimmed.to_lowercase();
            if trimmed == preferred {
                continue;
            }
            if !local_seen.insert(key) {
                bail!("Duplicate alias inside entry: {trimmed}");
            }
            clean_aliases.push(trimmed.to_owned());
        }

        // Check collisions against every other existing entry
        for existing in self.entries.iter().filter(|e| e.id != id) {
            if existing.preferred.eq_ignore_ascii_case(&preferred) {
                bail!("Preferred term already exists: {preferred}");
            }
            for a in &clean_aliases {
                if existing.preferred.eq_ignore_ascii_case(a)
                    || existing.aliases.iter().any(|ea| ea.eq_ignore_ascii_case(a))
                {
                    bail!("Alias collides with existing dictionary entry: {a}");
                }
            }
            for ea in &existing.aliases {
                if ea.eq_ignore_ascii_case(&preferred) {
                    bail!("Preferred term collides with existing alias: {preferred}");
                }
            }
        }

        let entry = DictionaryEntry {
            id: id.clone(),
            preferred,
            aliases: clean_aliases,
        };
        if let Some(pos) = self.entries.iter().position(|e| e.id == id) {
            self.entries[pos] = entry;
        } else {
            self.entries.push(entry);
        }
        Ok(())
    }

    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.id != id);
        self.entries.len() != before
    }

    /// Returns preferred terms for LLM spelling hints.
    pub fn preferred_terms(&self) -> Vec<String> {
        self.entries.iter().map(|e| e.preferred.clone()).collect()
    }

    /// Applies deterministic alias replacements while preserving ASCII word boundaries.
    /// Longer aliases are matched first to prevent partial prefix clobbering.
    pub fn apply(&self, input: &str) -> String {
        if self.entries.is_empty() || input.is_empty() {
            return input.to_owned();
        }
        let mut pairs: Vec<(&str, &str)> = Vec::new();
        for e in &self.entries {
            pairs.push((e.preferred.as_str(), e.preferred.as_str()));
            for a in &e.aliases {
                pairs.push((a.as_str(), e.preferred.as_str()));
            }
        }
        pairs.sort_by(|a, b| b.0.len().cmp(&a.0.len()));

        let mut text = input.to_owned();
        for (alias, preferred) in pairs {
            text = replace_respecting_ascii_boundaries(&text, alias, preferred);
        }
        text
    }
}

fn is_ascii_word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn replace_respecting_ascii_boundaries(haystack: &str, needle: &str, replacement: &str) -> String {
    if needle.is_empty() {
        return haystack.to_owned();
    }
    let needle_lower = needle.to_lowercase();
    let needle_starts_ascii = needle
        .chars()
        .next()
        .is_some_and(is_ascii_word_char);
    let needle_ends_ascii = needle
        .chars()
        .last()
        .is_some_and(is_ascii_word_char);

    let mut out = String::with_capacity(haystack.len());
    let mut cursor = 0;
    let bytes = haystack.as_bytes();

    while cursor < haystack.len() {
        let rest = &haystack[cursor..];
        let matched_len = if rest.len() >= needle.len() {
            // Check case-insensitive match at current char boundary
            let mut end = 0;
            let mut matched = true;
            let mut h_chars = rest.chars();
            let mut n_chars = needle_lower.chars();
            loop {
                match (n_chars.next(), h_chars.next()) {
                    (Some(nc), Some(hc)) => {
                        if hc.to_lowercase().next() != Some(nc) {
                            matched = false;
                            break;
                        }
                        end += hc.len_utf8();
                    }
                    (None, _) => break,
                    (Some(_), None) => {
                        matched = false;
                        break;
                    }
                }
            }
            if matched { Some(end) } else { None }
        } else {
            None
        };

        if let Some(len) = matched_len {
            let prev_char = haystack[..cursor].chars().next_back();
            let next_char = haystack[cursor + len..].chars().next();
            let left_ok = !needle_starts_ascii || !prev_char.is_some_and(is_ascii_word_char);
            let right_ok = !needle_ends_ascii || !next_char.is_some_and(is_ascii_word_char);
            if left_ok && right_ok {
                out.push_str(replacement);
                cursor += len;
                continue;
            }
        }

        // Advance one UTF-8 char
        let ch = haystack[cursor..].chars().next().unwrap();
        let ch_len = ch.len_utf8();
        debug_assert!(cursor + ch_len <= bytes.len());
        out.push(ch);
        cursor += ch_len;
    }
    out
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
        assert!(dict
            .upsert("3".into(), "api".into(), vec![])
            .is_err());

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
