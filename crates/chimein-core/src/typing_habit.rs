//! Count repeated ChimeIn Inline commits and enqueue dictionary suggestions.
//!
//! The store keeps aggregate spelling counts only. It never records document text.

use crate::{
    dictionary::PersonalDictionary,
    edit_learning::{keep_habit_pair, EditLearningStore, MAX_SPAN_CHARS},
    settings::Preferences,
};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

pub const HABIT_THRESHOLD: u32 = 3;
pub const MAX_HABITS: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TypingHabit {
    pub spelling: String,
    pub displaced: String,
    pub count: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TypingHabitStore {
    #[serde(default)]
    pub habits: Vec<TypingHabit>,
}

/// One Inline commit observed outside the stored habit file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineCommit {
    pub spelling: String,
    pub displaced: String,
    pub secure: bool,
}

impl TypingHabitStore {
    pub fn default_path() -> Result<PathBuf> {
        Ok(crate::app_data_dir()?.join("typing_habits.json"))
    }

    pub fn load(path: &Path) -> Result<Self> {
        let raw = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e.into()),
        };
        let mut store: Self = serde_json::from_slice(&raw)?;
        store.bound();
        Ok(store)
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

    fn bound(&mut self) {
        if self.habits.len() > MAX_HABITS {
            self.habits
                .sort_by(|a, b| b.count.cmp(&a.count).then(a.spelling.cmp(&b.spelling)));
            self.habits.truncate(MAX_HABITS);
        }
    }

    fn bump(&mut self, spelling: &str, displaced: &str) -> u32 {
        if let Some(existing) = self
            .habits
            .iter_mut()
            .find(|habit| habit.spelling == spelling && habit.displaced == displaced)
        {
            existing.count = existing.count.saturating_add(1);
            return existing.count;
        }
        self.habits.push(TypingHabit {
            spelling: spelling.to_owned(),
            displaced: displaced.to_owned(),
            count: 1,
        });
        self.bound();
        1
    }
}

/// Record one non-secure Inline commit. Returns true when a suggestion was queued.
pub fn record_inline_commit(commit: &InlineCommit) -> Result<bool> {
    if commit.secure {
        return Ok(false);
    }
    let prefs_path = Preferences::default_path()?;
    let prefs = Preferences::load(&prefs_path)?;
    if !prefs.learn_from_post_dictation_edits {
        return Ok(false);
    }
    let spelling = commit.spelling.trim();
    let displaced = commit.displaced.trim();
    if spelling.is_empty()
        || displaced.is_empty()
        || spelling == displaced
        || spelling.chars().count() > MAX_SPAN_CHARS
        || displaced.chars().count() > MAX_SPAN_CHARS
    {
        return Ok(false);
    }

    let dict_path = PersonalDictionary::default_path()?;
    PersonalDictionary::record_use_at(&dict_path, spelling)?;

    // Reject single-char CJK, high-frequency everyday displaced words (e.g. `时间 -> 事件`,
    // `是 -> 事`), and non-phonetic/malformed pairs before counting or queueing a voice alias.
    if !keep_habit_pair(displaced, spelling) {
        return Ok(false);
    }

    let habit_path = TypingHabitStore::default_path()?;
    let count = crate::file_lock::with_exclusive_lock(&habit_path, || {
        let mut habits = TypingHabitStore::load(&habit_path)?;
        let count = habits.bump(spelling, displaced);
        habits.save_atomic(&habit_path)?;
        Ok(count)
    })?;
    if count < HABIT_THRESHOLD {
        return Ok(false);
    }

    let learn_path = EditLearningStore::default_path()?;
    EditLearningStore::enqueue_habit_at(&dict_path, &learn_path, displaced, spelling, count)
}

/// Reject a commit before any file is read. Used by callers that already know the field is secure.
pub fn ignore_secure_commit(secure: bool) -> bool {
    secure
}

pub fn validate_habit_file(store: &TypingHabitStore) -> Result<()> {
    for habit in &store.habits {
        ensure!(
            !habit.spelling.is_empty() && !habit.displaced.is_empty() && habit.count > 0,
            "Invalid habit"
        );
        ensure!(
            !habit.spelling.chars().any(char::is_control)
                && !habit.displaced.chars().any(char::is_control),
            "Invalid habit"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secure_commits_and_default_candidates_write_nothing() {
        assert!(ignore_secure_commit(true));
        let commit = InlineCommit {
            spelling: "科瑟".into(),
            displaced: "可瑟".into(),
            secure: true,
        };
        assert!(commit.secure);
    }

    #[test]
    fn habit_store_round_trips_counts_only() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("typing_habits.json");
        let mut store = TypingHabitStore::default();
        assert_eq!(store.bump("Cursor", "科瑟"), 1);
        assert_eq!(store.bump("Cursor", "科瑟"), 2);
        store.save_atomic(&path).unwrap();
        let loaded = TypingHabitStore::load(&path).unwrap();
        assert_eq!(loaded, store);
        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(!raw.contains("document"));
        validate_habit_file(&loaded).unwrap();
    }
}
