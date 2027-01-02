//! Suggest personal-dictionary corrections from a short post-dictation edit.
//!
//! Callers pass only the original insertion and the later text of that same
//! span. This module never stores surrounding field text.

use crate::dictionary::{EntrySource, PersonalDictionary};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    io::Write,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub const MAX_PENDING: usize = 50;
pub const MAX_DISMISSED: usize = 200;
pub const MAX_SPAN_CHARS: usize = 32;
pub const MAX_ENGLISH_WORDS: usize = 4;
/// Caps both compared spans before any LCS table is allocated.
pub const MAX_COMPARE_CHARS: usize = 512;
const ANCHOR_CHARS: usize = 16;

/// Origin of a pending suggestion. Older queues omit the field and stay voice edits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SuggestionKind {
    #[default]
    VoiceEdit,
    TypingHabit,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditSuggestion {
    pub wrong: String,
    pub right: String,
    pub seen_count: u32,
    pub updated_at: i64,
    #[serde(default)]
    pub source: SuggestionKind,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DismissedPair {
    pub wrong: String,
    pub right: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditLearningStore {
    #[serde(default)]
    pub pending: Vec<EditSuggestion>,
    #[serde(default)]
    pub dismissed: Vec<DismissedPair>,
}

impl EditLearningStore {
    pub fn default_path() -> Result<PathBuf> {
        Ok(crate::app_data_dir()?.join("edit_suggestions.json"))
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

    /// Reload the queue, apply `update`, and save while other writers are excluded.
    pub fn update_at(path: &Path, update: impl FnOnce(&mut Self) -> bool) -> Result<(Self, bool)> {
        crate::file_lock::with_exclusive_lock(path, || {
            let mut store = Self::load(path)?;
            let changed = update(&mut store);
            if changed {
                store.save_atomic(path)?;
            }
            Ok((store, changed))
        })
    }

    /// Load the dictionary and queue together, then record a post-dictation edit.
    pub fn observe_at(
        dict_path: &Path,
        learn_path: &Path,
        inserted: &str,
        edited: &str,
    ) -> Result<bool> {
        crate::file_lock::with_exclusive_locks(dict_path, learn_path, || {
            let dictionary = PersonalDictionary::load(dict_path)?;
            let mut store = Self::load(learn_path)?;
            let changed = store.observe(inserted, edited, &dictionary);
            if changed {
                store.save_atomic(learn_path)?;
            }
            Ok(changed)
        })
    }

    /// Load the dictionary and queue together, then queue one habit pair.
    pub fn enqueue_habit_at(
        dict_path: &Path,
        learn_path: &Path,
        wrong: &str,
        right: &str,
        seen_count: u32,
    ) -> Result<bool> {
        crate::file_lock::with_exclusive_locks(dict_path, learn_path, || {
            let dictionary = PersonalDictionary::load(dict_path)?;
            let mut store = Self::load(learn_path)?;
            let queued = store.enqueue_habit(wrong, right, seen_count, &dictionary);
            if queued {
                store.save_atomic(learn_path)?;
            }
            Ok(queued)
        })
    }

    /// Accept one pending pair against the dictionary and queue saved together.
    pub fn accept_at(
        dict_path: &Path,
        learn_path: &Path,
        wrong: &str,
        right: &str,
    ) -> Result<(PersonalDictionary, Self)> {
        crate::file_lock::with_exclusive_locks(dict_path, learn_path, || {
            let mut dictionary = PersonalDictionary::load(dict_path)?;
            let previous = dictionary.clone();
            let mut store = Self::load(learn_path)?;
            store.accept_suggestion(wrong, right, &mut dictionary)?;
            dictionary.save_atomic(dict_path)?;
            if let Err(err) = store.save_atomic(learn_path) {
                if let Err(rollback) = previous.save_atomic(dict_path) {
                    anyhow::bail!(
                        "Suggestion save failed ({err}); dictionary rollback failed ({rollback})"
                    );
                }
                return Err(err);
            }
            Ok((dictionary, store))
        })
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

    /// Record filtered corrections. Returns true when pending changed.
    pub fn observe(
        &mut self,
        original: &str,
        edited: &str,
        dictionary: &PersonalDictionary,
    ) -> bool {
        let pairs = extract_corrections(original, edited);
        let mut changed = false;
        let now = now_secs();
        for (wrong, right) in pairs {
            if self.is_dismissed(&wrong, &right) || already_effective(dictionary, &wrong, &right) {
                continue;
            }
            if let Some(existing) = self
                .pending
                .iter_mut()
                .find(|item| item.wrong == wrong && item.right == right)
            {
                existing.seen_count = existing.seen_count.saturating_add(1);
                existing.updated_at = now;
                changed = true;
                continue;
            }
            self.pending.push(EditSuggestion {
                wrong,
                right,
                seen_count: 1,
                updated_at: now,
                source: SuggestionKind::VoiceEdit,
            });
            changed = true;
        }
        if changed {
            self.pending.sort_by(|a, b| {
                b.updated_at
                    .cmp(&a.updated_at)
                    .then(b.seen_count.cmp(&a.seen_count))
            });
            self.bound();
        }
        changed
    }

    pub fn accept_suggestion(
        &mut self,
        wrong: &str,
        right: &str,
        dictionary: &mut PersonalDictionary,
    ) -> Result<()> {
        let wrong = wrong.trim();
        let right = right.trim();
        ensure!(!wrong.is_empty() && !right.is_empty(), "Empty correction");
        let Some(pending) = self
            .pending
            .iter()
            .find(|item| item.wrong == wrong && item.right == right)
        else {
            anyhow::bail!("Suggestion is not pending");
        };
        let source = match pending.source {
            SuggestionKind::VoiceEdit => EntrySource::VoiceEdit,
            SuggestionKind::TypingHabit => EntrySource::TypingHabit,
        };
        let use_count = pending.seen_count;
        merge_into_dictionary(dictionary, wrong, right, source, use_count)?;
        self.pending
            .retain(|item| !(item.wrong == wrong && item.right == right));
        Ok(())
    }

    pub fn dismiss_suggestion(&mut self, wrong: &str, right: &str) -> bool {
        let before = self.pending.len();
        self.pending
            .retain(|item| !(item.wrong == wrong && item.right == right));
        if self.pending.len() == before {
            return false;
        }
        if !self.is_dismissed(wrong, right) {
            self.dismissed.push(DismissedPair {
                wrong: wrong.to_owned(),
                right: right.to_owned(),
            });
        }
        self.bound();
        true
    }

    pub fn clear_pending(&mut self) {
        let pending = std::mem::take(&mut self.pending);
        for item in pending {
            if !self.is_dismissed(&item.wrong, &item.right) {
                self.dismissed.push(DismissedPair {
                    wrong: item.wrong,
                    right: item.right,
                });
            }
        }
        self.bound();
    }

    fn is_dismissed(&self, wrong: &str, right: &str) -> bool {
        self.dismissed
            .iter()
            .any(|item| item.wrong == wrong && item.right == right)
    }

    /// Queue a typing-habit pair on the same review list as post-dictation edits.
    pub fn enqueue_habit(
        &mut self,
        wrong: &str,
        right: &str,
        seen_count: u32,
        dictionary: &PersonalDictionary,
    ) -> bool {
        let wrong = wrong.trim();
        let right = right.trim();
        if !keep_pair(wrong, right)
            || self.is_dismissed(wrong, right)
            || already_effective(dictionary, wrong, right)
        {
            return false;
        }
        let now = now_secs();
        if let Some(existing) = self
            .pending
            .iter_mut()
            .find(|item| item.wrong == wrong && item.right == right)
        {
            existing.seen_count = existing.seen_count.max(seen_count);
            existing.updated_at = now;
            existing.source = SuggestionKind::TypingHabit;
        } else {
            self.pending.push(EditSuggestion {
                wrong: wrong.to_owned(),
                right: right.to_owned(),
                seen_count,
                updated_at: now,
                source: SuggestionKind::TypingHabit,
            });
        }
        self.pending.sort_by(|a, b| {
            b.updated_at
                .cmp(&a.updated_at)
                .then(b.seen_count.cmp(&a.seen_count))
        });
        self.bound();
        true
    }

    fn bound(&mut self) {
        if self.pending.len() > MAX_PENDING {
            self.pending.truncate(MAX_PENDING);
        }
        if self.dismissed.len() > MAX_DISMISSED {
            let drop = self.dismissed.len() - MAX_DISMISSED;
            self.dismissed.drain(..drop);
        }
    }
}

/// Crop the edited insertion using short anchors captured after delivery.
///
/// `only_insertion` means the field contained exactly the inserted text. With no
/// anchors, a later append cannot be separated from a correction, so that case
/// is skipped unless the later value stays a bounded in-place edit.
pub fn crop_by_anchors(
    field: &str,
    prefix: &str,
    suffix: &str,
    only_insertion: bool,
    inserted: &str,
) -> Option<String> {
    if only_insertion {
        return anchorless_span(inserted, field);
    }
    let start = if prefix.is_empty() {
        0
    } else {
        unique_find(field, prefix)? + prefix.len()
    };
    let end = if suffix.is_empty() {
        field.len()
    } else {
        let rest = field.get(start..)?;
        start + unique_find(rest, suffix)?
    };
    field.get(start..end).map(str::to_owned)
}

/// Short prefix and suffix around a uniquely located insertion.
pub fn anchors_around(field: &str, inserted: &str) -> Option<(String, String, bool)> {
    if inserted.is_empty() {
        return None;
    }
    let start = unique_find(field, inserted)?;
    let end = start + inserted.len();
    let prefix = tail_chars(&field[..start], ANCHOR_CHARS);
    let suffix = head_chars(&field[end..], ANCHOR_CHARS);
    let only_insertion = start == 0 && end == field.len();
    Some((prefix, suffix, only_insertion))
}

/// Return a later empty-field value only when it is still a bounded edit of the
/// original insertion. Appends and correction-plus-typing are rejected.
pub fn anchorless_span(inserted: &str, field: &str) -> Option<String> {
    if inserted.is_empty() || field.is_empty() {
        return None;
    }
    if field == inserted {
        return Some(field.to_owned());
    }
    if field.starts_with(inserted) {
        return None;
    }
    let inserted_len = inserted.chars().count();
    let field_len = field.chars().count();
    if field_len > inserted_len.saturating_add(MAX_SPAN_CHARS) || field_len > MAX_COMPARE_CHARS {
        return None;
    }
    Some(field.to_owned())
}

/// Extract high-signal `wrong -> right` pairs from one insertion and its later span.
pub fn extract_corrections(original: &str, edited: &str) -> Vec<(String, String)> {
    if original.is_empty() || original == edited {
        return Vec::new();
    }
    if original.chars().count() > MAX_COMPARE_CHARS || edited.chars().count() > MAX_COMPARE_CHARS {
        return Vec::new();
    }
    if is_continuation(original, edited) || deleted_only(original, edited) {
        return Vec::new();
    }
    if punctuation_or_space_only(original, edited) {
        return Vec::new();
    }
    if large_rewrite(original, edited) {
        return Vec::new();
    }
    let left = tokenize(original);
    let right = tokenize(edited);
    if left.is_empty() || right.is_empty() {
        return Vec::new();
    }
    let mut pairs = Vec::new();
    let mut seen = HashSet::new();
    for (wrong, right) in replacement_hunks(&left, &right) {
        let wrong = wrong.trim().to_owned();
        let right = right.trim().to_owned();
        if !keep_pair(&wrong, &right) {
            continue;
        }
        if seen.insert((wrong.clone(), right.clone())) {
            pairs.push((wrong, right));
        }
    }
    pairs
}

fn keep_pair(wrong: &str, right: &str) -> bool {
    if wrong.is_empty() || right.is_empty() || wrong == right {
        return false;
    }
    if wrong.chars().count() > MAX_SPAN_CHARS || right.chars().count() > MAX_SPAN_CHARS {
        return false;
    }
    if english_words(wrong) > MAX_ENGLISH_WORDS || english_words(right) > MAX_ENGLISH_WORDS {
        return false;
    }
    if punctuation_or_space_only(wrong, right) {
        return false;
    }
    if temporal_or_numeric_rewrite(wrong, right) {
        return false;
    }
    true
}

fn already_effective(dictionary: &PersonalDictionary, wrong: &str, right: &str) -> bool {
    dictionary.apply(wrong) == right
}

fn merge_into_dictionary(
    dictionary: &mut PersonalDictionary,
    wrong: &str,
    right: &str,
    source: EntrySource,
    use_count: u32,
) -> Result<()> {
    dictionary.learn_voice_alias(right, wrong, source, use_count)
}

fn is_continuation(original: &str, edited: &str) -> bool {
    edited.starts_with(original) && edited.len() > original.len()
}

fn deleted_only(original: &str, edited: &str) -> bool {
    if edited.chars().count() >= original.chars().count() {
        return false;
    }
    subsequence(edited, original)
}

fn subsequence(small: &str, large: &str) -> bool {
    let mut rest = large.chars();
    small.chars().all(|need| rest.any(|c| c == need))
}

fn punctuation_or_space_only(original: &str, edited: &str) -> bool {
    let strip = |s: &str| {
        s.chars()
            .filter(|c| c.is_alphanumeric())
            .collect::<String>()
    };
    strip(original) == strip(edited)
}

fn large_rewrite(original: &str, edited: &str) -> bool {
    let a: Vec<char> = original.chars().collect();
    let b: Vec<char> = edited.chars().collect();
    // Short spans can be a full token replacement such as 科瑟 -> Cursor.
    if a.len() <= 8 {
        return false;
    }
    let kept = char_lcs_len(&a, &b);
    kept * 2 < a.len()
}

fn temporal_or_numeric_rewrite(wrong: &str, right: &str) -> bool {
    if numeric_token(wrong) && numeric_token(right) {
        return true;
    }
    let left = canonical_time(wrong);
    let right_time = canonical_time(right);
    left.is_some() && right_time.is_some()
}

fn numeric_token(value: &str) -> bool {
    let mut saw_digit = false;
    for c in value.chars() {
        if c.is_numeric() || chinese_numeral(c) {
            saw_digit = true;
        } else if !(c.is_whitespace() || matches!(c, ',' | '.' | '-' | ':' | '/')) {
            return false;
        }
    }
    saw_digit
}

fn chinese_numeral(c: char) -> bool {
    matches!(
        c,
        '零' | '〇'
            | '一'
            | '二'
            | '三'
            | '四'
            | '五'
            | '六'
            | '七'
            | '八'
            | '九'
            | '十'
            | '百'
            | '千'
            | '万'
            | '萬'
            | '亿'
            | '億'
            | '两'
            | '兩'
    )
}

fn canonical_time(value: &str) -> Option<&'static str> {
    let key = value.trim().to_lowercase();
    const WORDS: &[(&str, &str)] = &[
        ("今天", "today"),
        ("明天", "tomorrow"),
        ("昨天", "yesterday"),
        ("前天", "day-before"),
        ("后天", "day-after"),
        ("today", "today"),
        ("tomorrow", "tomorrow"),
        ("yesterday", "yesterday"),
        ("周一", "mon"),
        ("周二", "tue"),
        ("周三", "wed"),
        ("周四", "thu"),
        ("周五", "fri"),
        ("周六", "sat"),
        ("周日", "sun"),
        ("周天", "sun"),
        ("星期一", "mon"),
        ("星期二", "tue"),
        ("星期三", "wed"),
        ("星期四", "thu"),
        ("星期五", "fri"),
        ("星期六", "sat"),
        ("星期日", "sun"),
        ("星期天", "sun"),
        ("礼拜一", "mon"),
        ("礼拜二", "tue"),
        ("礼拜三", "wed"),
        ("礼拜四", "thu"),
        ("礼拜五", "fri"),
        ("礼拜六", "sat"),
        ("礼拜日", "sun"),
        ("礼拜天", "sun"),
        ("monday", "mon"),
        ("tuesday", "tue"),
        ("wednesday", "wed"),
        ("thursday", "thu"),
        ("friday", "fri"),
        ("saturday", "sat"),
        ("sunday", "sun"),
    ];
    WORDS
        .iter()
        .find(|(word, _)| *word == key)
        .map(|(_, canon)| *canon)
}

fn english_words(value: &str) -> usize {
    value
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .count()
}

fn time_words() -> &'static [&'static str] {
    &[
        "星期一",
        "星期二",
        "星期三",
        "星期四",
        "星期五",
        "星期六",
        "星期日",
        "星期天",
        "礼拜一",
        "礼拜二",
        "礼拜三",
        "礼拜四",
        "礼拜五",
        "礼拜六",
        "礼拜日",
        "礼拜天",
        "周一",
        "周二",
        "周三",
        "周四",
        "周五",
        "周六",
        "周日",
        "周天",
        "今天",
        "明天",
        "昨天",
        "前天",
        "后天",
    ]
}

fn tokenize(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = input;
    while !rest.is_empty() {
        if let Some(word) = time_words()
            .iter()
            .copied()
            .find(|word| rest.starts_with(word))
        {
            out.push(word.to_owned());
            rest = &rest[word.len()..];
            continue;
        }
        let c = rest.chars().next().unwrap();
        if c.is_whitespace() {
            let mut token = String::new();
            while let Some(next) = rest.chars().next() {
                if !next.is_whitespace() {
                    break;
                }
                token.push(next);
                rest = &rest[next.len_utf8()..];
            }
            out.push(token);
        } else if c.is_ascii_alphanumeric() || c == '_' {
            let mut token = String::new();
            while let Some(next) = rest.chars().next() {
                if !(next.is_ascii_alphanumeric() || next == '_') {
                    break;
                }
                token.push(next);
                rest = &rest[next.len_utf8()..];
            }
            out.push(token);
        } else {
            out.push(c.to_string());
            rest = &rest[c.len_utf8()..];
        }
    }
    out
}

fn replacement_hunks(left: &[String], right: &[String]) -> Vec<(String, String)> {
    let table = lcs_table(left, right);
    let mut i = left.len();
    let mut j = right.len();
    let mut steps = Vec::new();
    while i > 0 || j > 0 {
        if i > 0 && j > 0 && left[i - 1] == right[j - 1] {
            steps.push(Step::Match);
            i -= 1;
            j -= 1;
        } else if j > 0 && (i == 0 || table[i][j - 1] >= table[i - 1][j]) {
            steps.push(Step::Insert(right[j - 1].clone()));
            j -= 1;
        } else {
            steps.push(Step::Delete(left[i - 1].clone()));
            i -= 1;
        }
    }
    steps.reverse();
    let mut hunks = Vec::new();
    let mut wrong = String::new();
    let mut replacement = String::new();
    let flush =
        |wrong: &mut String, replacement: &mut String, hunks: &mut Vec<(String, String)>| {
            if !wrong.is_empty() || !replacement.is_empty() {
                hunks.push((std::mem::take(wrong), std::mem::take(replacement)));
            }
        };
    for step in steps {
        match step {
            Step::Match => flush(&mut wrong, &mut replacement, &mut hunks),
            Step::Delete(token) => wrong.push_str(&token),
            Step::Insert(token) => replacement.push_str(&token),
        }
    }
    flush(&mut wrong, &mut replacement, &mut hunks);
    hunks
}

enum Step {
    Match,
    Delete(String),
    Insert(String),
}

fn lcs_table(left: &[String], right: &[String]) -> Vec<Vec<usize>> {
    let mut table = vec![vec![0; right.len() + 1]; left.len() + 1];
    for i in 1..=left.len() {
        for j in 1..=right.len() {
            table[i][j] = if left[i - 1] == right[j - 1] {
                table[i - 1][j - 1] + 1
            } else {
                table[i - 1][j].max(table[i][j - 1])
            };
        }
    }
    table
}

fn char_lcs_len(left: &[char], right: &[char]) -> usize {
    let mut prev = vec![0; right.len() + 1];
    let mut cur = vec![0; right.len() + 1];
    for &a in left {
        for (j, &b) in right.iter().enumerate() {
            cur[j + 1] = if a == b {
                prev[j] + 1
            } else {
                prev[j + 1].max(cur[j])
            };
        }
        std::mem::swap(&mut prev, &mut cur);
        cur.fill(0);
    }
    prev[right.len()]
}

fn unique_find(haystack: &str, needle: &str) -> Option<usize> {
    if needle.is_empty() {
        return None;
    }
    let mut found = None;
    let mut from = 0;
    while let Some(rel) = haystack.get(from..)?.find(needle) {
        let at = from + rel;
        if found.is_some() {
            return None;
        }
        found = Some(at);
        let Some(step) = haystack[at..].chars().next() else {
            break;
        };
        from = at + step.len_utf8();
        if from >= haystack.len() {
            break;
        }
    }
    found
}

fn tail_chars(value: &str, count: usize) -> String {
    let chars: Vec<char> = value.chars().collect();
    let start = chars.len().saturating_sub(count);
    chars[start..].iter().collect()
}

fn head_chars(value: &str, count: usize) -> String {
    value.chars().take(count).collect()
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(original: &str, edited: &str) -> Vec<(String, String)> {
        extract_corrections(original, edited)
    }

    #[test]
    fn keeps_mixed_language_and_spelling_corrections() {
        assert_eq!(
            pairs("科瑟", "Cursor"),
            vec![("科瑟".into(), "Cursor".into())]
        );
        assert_eq!(pairs("莱姆", "Rime"), vec![("莱姆".into(), "Rime".into())]);
        assert_eq!(
            pairs("查米", "ChimeIn"),
            vec![("查米".into(), "ChimeIn".into())]
        );
        assert_eq!(
            pairs("github", "GitHub"),
            vec![("github".into(), "GitHub".into())]
        );
        assert_eq!(
            pairs("kubernets", "Kubernetes"),
            vec![("kubernets".into(), "Kubernetes".into())]
        );
        assert_eq!(
            pairs("请打开科瑟", "请打开Cursor"),
            vec![("科瑟".into(), "Cursor".into())]
        );
    }

    #[test]
    fn ignores_continuation_deletion_punctuation_and_rewrites() {
        assert!(pairs("你好", "你好世界").is_empty());
        assert!(pairs("你好世界", "你好").is_empty());
        assert!(pairs("Hello", "Hello!").is_empty());
        assert!(pairs("你好，世界", "你好 世界").is_empty());
        assert!(pairs(
            "今天我们讨论一下项目进度和下周安排",
            "明天去公园散步然后回家吃饭休息"
        )
        .is_empty());
        assert!(pairs(
            "short",
            "this replacement is far too long to learn as one token group"
        )
        .is_empty());
    }

    #[test]
    fn filters_numeric_and_calendar_rewrites() {
        assert!(pairs("12", "13").is_empty());
        assert!(pairs("十二", "十三").is_empty());
        assert!(pairs("二十", "三十").is_empty());
        assert!(pairs("周二", "周三").is_empty());
        assert!(pairs("星期一", "星期二").is_empty());
        assert!(pairs("今天", "明天").is_empty());
        assert!(pairs("Friday", "Monday").is_empty());
    }

    #[test]
    fn anchors_crop_a_unique_span_and_reject_ambiguity() {
        let (prefix, suffix, only) = anchors_around("请打开科瑟。", "科瑟").unwrap();
        assert_eq!(prefix, "请打开");
        assert_eq!(suffix, "。");
        assert!(!only);
        assert_eq!(
            crop_by_anchors("请打开Cursor。", &prefix, &suffix, only, "科瑟").as_deref(),
            Some("Cursor")
        );
        assert!(anchors_around("科瑟和科瑟", "科瑟").is_none());
        assert!(anchors_around("aaa", "aa").is_none());
        assert_eq!(
            crop_by_anchors("Cursor", "", "", true, "科瑟").as_deref(),
            Some("Cursor")
        );
        assert!(crop_by_anchors("科瑟后来又打了字", "", "", true, "科瑟").is_none());
        assert!(anchorless_span("科瑟", "科瑟继续输入").is_none());
    }

    #[test]
    fn caps_compare_spans_before_lcs() {
        let long = "字".repeat(MAX_COMPARE_CHARS + 1);
        assert!(pairs("科瑟", &long).is_empty());
        assert!(pairs(&long, "Cursor").is_empty());
    }

    #[test]
    fn malformed_store_is_rejected() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("edit_suggestions.json");
        std::fs::write(&path, b"{not json").unwrap();
        assert!(EditLearningStore::load(&path).is_err());
    }

    #[test]
    fn observe_dedupes_skips_dictionary_and_dismissed_then_accepts() {
        let mut dict = PersonalDictionary::default();
        dict.upsert("personal-1".into(), "GitHub".into(), vec![])
            .unwrap();
        let mut store = EditLearningStore::default();
        assert!(store.observe("科瑟", "Cursor", &dict));
        assert!(store.observe("科瑟", "Cursor", &dict));
        assert_eq!(store.pending.len(), 1);
        assert_eq!(store.pending[0].seen_count, 2);
        assert!(!store.observe("github", "GitHub", &dict));
        assert!(store.dismiss_suggestion("科瑟", "Cursor"));
        assert!(!store.observe("科瑟", "Cursor", &dict));
        assert!(store.observe("莱姆", "Rime", &dict));
        store.accept_suggestion("莱姆", "Rime", &mut dict).unwrap();
        assert!(store.pending.is_empty());
        assert_eq!(dict.apply("莱姆"), "Rime");
        assert!(store.observe("查米", "ChimeIn", &dict));
        dict.upsert("personal-9".into(), "ChimeIn".into(), vec![])
            .unwrap();
        store
            .accept_suggestion("查米", "ChimeIn", &mut dict)
            .unwrap();
        let entry = dict
            .entries
            .iter()
            .find(|entry| entry.preferred == "ChimeIn")
            .unwrap();
        assert!(entry.voice_aliases.iter().any(|alias| alias == "查米"));
        assert!(!entry.aliases.iter().any(|alias| alias == "查米"));
        assert_eq!(entry.source, EntrySource::Manual);
    }

    #[test]
    fn accept_at_rolls_back_the_dictionary_when_the_suggestion_save_fails() {
        let tmp = tempfile::tempdir().unwrap();
        let dict_dir = tmp.path().join("dict");
        let learn_dir = tmp.path().join("learn");
        std::fs::create_dir_all(&dict_dir).unwrap();
        std::fs::create_dir_all(&learn_dir).unwrap();
        let dict_path = dict_dir.join("dictionary.json");
        let learn_path = learn_dir.join("edit_suggestions.json");
        let dict = PersonalDictionary::default();
        let mut store = EditLearningStore::default();
        assert!(store.observe("科瑟", "Cursor", &dict));
        dict.save_atomic(&dict_path).unwrap();
        store.save_atomic(&learn_path).unwrap();
        let before = PersonalDictionary::load(&dict_path).unwrap();

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut permissions = std::fs::metadata(&learn_dir).unwrap().permissions();
            permissions.set_mode(0o555);
            std::fs::set_permissions(&learn_dir, permissions).unwrap();
        }
        let result = EditLearningStore::accept_at(&dict_path, &learn_path, "科瑟", "Cursor");
        let mut permissions = std::fs::metadata(&learn_dir).unwrap().permissions();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            permissions.set_mode(0o755);
        }
        #[cfg(not(unix))]
        permissions.set_readonly(false);
        std::fs::set_permissions(&learn_dir, permissions).unwrap();

        assert!(result.is_err());
        assert_eq!(PersonalDictionary::load(&dict_path).unwrap(), before);
        assert_eq!(
            EditLearningStore::load(&learn_path).unwrap().pending.len(),
            1
        );
    }

    #[test]
    fn atomic_store_round_trip_and_bounds() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("edit_suggestions.json");
        let mut store = EditLearningStore::default();
        let dict = PersonalDictionary::default();
        store.observe("科瑟", "Cursor", &dict);
        store.save_atomic(&path).unwrap();
        let loaded = EditLearningStore::load(&path).unwrap();
        assert_eq!(loaded, store);
        store.clear_pending();
        assert!(store.pending.is_empty());
        assert_eq!(store.dismissed.len(), 1);
    }

    #[test]
    fn observe_at_after_accept_does_not_requeue_an_effective_pair() {
        let tmp = tempfile::tempdir().unwrap();
        let dict_path = tmp.path().join("dictionary.json");
        let learn_path = tmp.path().join("edit_suggestions.json");
        let dict = PersonalDictionary::default();
        let mut store = EditLearningStore::default();
        assert!(store.observe("科瑟", "Cursor", &dict));
        dict.save_atomic(&dict_path).unwrap();
        store.save_atomic(&learn_path).unwrap();

        EditLearningStore::accept_at(&dict_path, &learn_path, "科瑟", "Cursor").unwrap();
        assert!(!EditLearningStore::observe_at(&dict_path, &learn_path, "科瑟", "Cursor").unwrap());
        assert!(EditLearningStore::load(&learn_path)
            .unwrap()
            .pending
            .is_empty());
        assert_eq!(
            PersonalDictionary::load(&dict_path).unwrap().apply("科瑟"),
            "Cursor"
        );
    }

    #[test]
    fn enqueue_habit_at_after_accept_does_not_requeue_an_effective_pair() {
        let tmp = tempfile::tempdir().unwrap();
        let dict_path = tmp.path().join("dictionary.json");
        let learn_path = tmp.path().join("edit_suggestions.json");
        let dict = PersonalDictionary::default();
        let mut store = EditLearningStore::default();
        assert!(store.enqueue_habit("吃没", "ChimeIn", 3, &dict));
        dict.save_atomic(&dict_path).unwrap();
        store.save_atomic(&learn_path).unwrap();

        EditLearningStore::accept_at(&dict_path, &learn_path, "吃没", "ChimeIn").unwrap();
        assert!(!EditLearningStore::enqueue_habit_at(
            &dict_path,
            &learn_path,
            "吃没",
            "ChimeIn",
            3
        )
        .unwrap());
        assert!(EditLearningStore::load(&learn_path)
            .unwrap()
            .pending
            .is_empty());
    }

    #[test]
    fn accepting_an_existing_alias_keeps_the_preferred_spelling() {
        let tmp = tempfile::tempdir().unwrap();
        let dict_path = tmp.path().join("dictionary.json");
        let learn_path = tmp.path().join("edit_suggestions.json");
        let mut dict = PersonalDictionary::default();
        dict.upsert("personal-1".into(), "Cursor".into(), vec!["光标".into()])
            .unwrap();
        let mut store = EditLearningStore::default();
        assert!(store.enqueue_habit("科瑟", "光标", 3, &dict));
        dict.save_atomic(&dict_path).unwrap();
        store.save_atomic(&learn_path).unwrap();

        let (accepted, remaining) =
            EditLearningStore::accept_at(&dict_path, &learn_path, "科瑟", "光标").unwrap();
        assert!(remaining.pending.is_empty());
        let entry = accepted
            .entries
            .iter()
            .find(|entry| entry.id == "personal-1")
            .unwrap();
        assert_eq!(entry.preferred, "Cursor");
        assert_eq!(entry.source, EntrySource::Manual);
        assert!(entry.aliases.iter().any(|alias| alias == "光标"));
        assert!(entry.voice_aliases.iter().any(|alias| alias == "科瑟"));
        assert_eq!(accepted.apply("科瑟"), "Cursor");
        assert_eq!(accepted.apply("光标"), "Cursor");
        assert!(!entry.ranking_forms().any(|form| form == "科瑟"));
    }

    #[test]
    fn locked_suggestion_update_keeps_an_existing_pending_pair() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("edit_suggestions.json");
        let dict = PersonalDictionary::default();
        let mut store = EditLearningStore::default();
        assert!(store.observe("科瑟", "Cursor", &dict));
        store.save_atomic(&path).unwrap();

        let (_, changed) =
            EditLearningStore::update_at(&path, |learn| learn.observe("莱姆", "Rime", &dict))
                .unwrap();
        assert!(changed);
        let loaded = EditLearningStore::load(&path).unwrap();
        assert_eq!(loaded.pending.len(), 2);
        assert!(loaded
            .pending
            .iter()
            .any(|item| item.wrong == "科瑟" && item.right == "Cursor"));
        assert!(loaded
            .pending
            .iter()
            .any(|item| item.wrong == "莱姆" && item.right == "Rime"));
    }

    #[test]
    fn dismissed_history_keeps_only_the_latest_200_pairs() {
        let dict = PersonalDictionary::default();
        let mut store = EditLearningStore::default();
        let pair = |index: usize| {
            let mut n = index;
            let mut suffix = String::new();
            loop {
                suffix.push(char::from(b'a' + (n % 26) as u8));
                n /= 26;
                if n == 0 {
                    break;
                }
            }
            (format!("wrong{suffix}"), format!("Right{suffix}"))
        };
        for index in 0..=MAX_DISMISSED {
            let (wrong, right) = pair(index);
            assert!(store.observe(&wrong, &right, &dict), "{wrong} -> {right}");
            assert!(store.dismiss_suggestion(&wrong, &right));
        }
        assert_eq!(store.dismissed.len(), MAX_DISMISSED);
        let (oldest_wrong, oldest_right) = pair(0);
        let (kept_wrong, kept_right) = pair(1);
        let (newest_wrong, newest_right) = pair(MAX_DISMISSED);
        assert!(store.observe(&oldest_wrong, &oldest_right, &dict));
        assert!(!store.observe(&kept_wrong, &kept_right, &dict));
        assert!(!store.observe(&newest_wrong, &newest_right, &dict));
    }
}
