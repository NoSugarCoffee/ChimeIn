//! Suggest personal-dictionary corrections from a short post-dictation edit.
//!
//! Callers pass only the original insertion and the later text of that same
//! span. This module never stores surrounding field text.

use crate::{
    dictionary::{EntrySource, PersonalDictionary},
    phonetics::{
        self, is_all_cjk, is_ascii_term, is_case_or_spacing_proper_noun_fix, is_cjk,
        is_cjk_stop_char, is_high_freq_habit_displaced, passes_phonetic_and_frequency_gate,
        word_weight,
    },
};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs,
    io::Write,
    ops::Range,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub const SCHEMA_VERSION: u32 = 2;
pub const MAX_PENDING: usize = 50;
pub const MAX_OBSERVED: usize = 100;
pub const MAX_DISMISSED: usize = 200;
pub const OBSERVED_TTL_SECS: i64 = 30 * 24 * 60 * 60;
pub const MIN_VOICE_EDIT_SEEN: u32 = 2;
pub const MAX_CJK_SPAN_CHARS: usize = 16;
pub const MAX_ASCII_SPAN_CHARS: usize = 24;
pub const MAX_SPAN_CHARS: usize = MAX_ASCII_SPAN_CHARS;
pub const MAX_ENGLISH_WORDS: usize = 2;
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditLearningStore {
    #[serde(default)]
    pub schema_version: u32,
    #[serde(default)]
    pub pending: Vec<EditSuggestion>,
    #[serde(default)]
    pub observed: Vec<EditSuggestion>,
    #[serde(default)]
    pub dismissed: Vec<DismissedPair>,
}

impl Default for EditLearningStore {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            pending: Vec::new(),
            observed: Vec::new(),
            dismissed: Vec::new(),
        }
    }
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
        store.sanitize_and_migrate(now_secs());
        Ok(store)
    }

    /// Re-validates stored suggestions against current high-precision filters
    /// and migrates legacy v1 queues into schema v2 without touching `dismissed`.
    pub fn sanitize_and_migrate(&mut self, now: i64) {
        let legacy = self.schema_version < SCHEMA_VERSION;

        // Drop expired or invalid entries from the hidden observation staging queue.
        let dismissed = &self.dismissed;
        self.observed.retain(|item| {
            let fresh =
                item.updated_at <= 0 || now.saturating_sub(item.updated_at) <= OBSERVED_TTL_SECS;
            fresh
                && keep_pair(&item.wrong, &item.right)
                && !dismissed
                    .iter()
                    .any(|d| d.wrong == item.wrong && d.right == item.right)
        });

        let mut kept_pending = Vec::with_capacity(self.pending.len());
        let old_pending = std::mem::take(&mut self.pending);
        for item in old_pending {
            let valid = match item.source {
                SuggestionKind::VoiceEdit => keep_pair(&item.wrong, &item.right),
                SuggestionKind::TypingHabit => keep_habit_pair(&item.wrong, &item.right),
            };
            if !valid {
                // Invalid legacy noise is dropped cleanly without suppressing future valid pairs.
                continue;
            }
            if legacy
                && item.source == SuggestionKind::VoiceEdit
                && item.seen_count < MIN_VOICE_EDIT_SEEN
                && !is_case_or_spacing_proper_noun_fix(&item.wrong, &item.right)
            {
                if let Some(existing) = self
                    .observed
                    .iter_mut()
                    .find(|obs| obs.wrong == item.wrong && obs.right == item.right)
                {
                    existing.seen_count = existing.seen_count.max(item.seen_count);
                    existing.updated_at = existing.updated_at.max(item.updated_at);
                } else {
                    self.observed.push(item);
                }
                continue;
            }
            kept_pending.push(item);
        }
        self.pending = kept_pending;
        self.schema_version = SCHEMA_VERSION;
        self.bound();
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

    /// Record filtered corrections. Returns true when pending or staged observations changed.
    ///
    /// General voice edits stage in `observed` on first sight and promote into the
    /// user-facing `pending` queue on the second observation (`MIN_VOICE_EDIT_SEEN = 2`).
    /// Exact ASCII case/spacing proper-noun fixes (e.g. `github -> GitHub`,
    /// `chime in -> ChimeIn`) fast-track directly to `pending`.
    pub fn observe(
        &mut self,
        original: &str,
        edited: &str,
        dictionary: &PersonalDictionary,
    ) -> bool {
        self.observe_at_time(original, edited, dictionary, now_secs())
    }

    fn observe_at_time(
        &mut self,
        original: &str,
        edited: &str,
        dictionary: &PersonalDictionary,
        now: i64,
    ) -> bool {
        let pairs = extract_corrections(original, edited);
        if pairs.is_empty() {
            return false;
        }
        self.prune_expired_observed(now);
        let mut changed = false;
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

            let fast_track = is_case_or_spacing_proper_noun_fix(&wrong, &right);
            let prior_count = if let Some(pos) = self
                .observed
                .iter()
                .position(|item| item.wrong == wrong && item.right == right)
            {
                self.observed.remove(pos).seen_count
            } else {
                0
            };
            let next_count = prior_count.saturating_add(1);
            let entry = EditSuggestion {
                wrong,
                right,
                seen_count: next_count,
                updated_at: now,
                source: SuggestionKind::VoiceEdit,
            };

            if fast_track || next_count >= MIN_VOICE_EDIT_SEEN {
                self.pending.push(entry);
            } else {
                self.observed.push(entry);
            }
            changed = true;
        }
        if changed {
            self.schema_version = SCHEMA_VERSION;
            self.sort_queues();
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
        self.observed
            .retain(|item| !(item.wrong == wrong && item.right == right));
        Ok(())
    }

    pub fn dismiss_suggestion(&mut self, wrong: &str, right: &str) -> bool {
        let before = self.pending.len();
        self.pending
            .retain(|item| !(item.wrong == wrong && item.right == right));
        self.observed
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
        if !keep_habit_pair(wrong, right)
            || self.is_dismissed(wrong, right)
            || already_effective(dictionary, wrong, right)
        {
            return false;
        }
        let now = now_secs();
        self.observed
            .retain(|item| !(item.wrong == wrong && item.right == right));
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
        self.schema_version = SCHEMA_VERSION;
        self.sort_queues();
        self.bound();
        true
    }

    fn prune_expired_observed(&mut self, now: i64) {
        self.observed.retain(|item| {
            item.updated_at <= 0 || now.saturating_sub(item.updated_at) <= OBSERVED_TTL_SECS
        });
    }

    fn sort_queues(&mut self) {
        let order = |a: &EditSuggestion, b: &EditSuggestion| {
            b.updated_at
                .cmp(&a.updated_at)
                .then(b.seen_count.cmp(&a.seen_count))
        };
        self.pending.sort_by(order);
        self.observed.sort_by(order);
    }

    fn bound(&mut self) {
        if self.pending.len() > MAX_PENDING {
            self.pending.truncate(MAX_PENDING);
        }
        if self.observed.len() > MAX_OBSERVED {
            self.observed.truncate(MAX_OBSERVED);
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
/// anchors, or when either side anchor is empty (start/end of document), growth
/// beyond `MAX_SPAN_CHARS` is rejected so continuations or appended messages are
/// never diffed against the original insertion.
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
    let span = field.get(start..end)?;
    if prefix.is_empty() || suffix.is_empty() {
        let inserted_len = inserted.chars().count();
        let span_len = span.chars().count();
        if span_len > inserted_len.saturating_add(MAX_SPAN_CHARS) || span_len > MAX_COMPARE_CHARS {
            return None;
        }
    }
    Some(span.to_owned())
}

/// Returns a local SHA-256 fingerprint of in-memory field text.
/// Used to detect field reversion/placeholder restoration without retaining surrounding text.
pub fn text_fingerprint(text: &str) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(text.as_bytes());
    hasher.finalize().into()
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
    if is_continuation(inserted, field) {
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
    let orig_chars = original.chars().count();
    let edit_chars = edited.chars().count();
    if orig_chars > MAX_COMPARE_CHARS || edit_chars > MAX_COMPARE_CHARS {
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
    let hunks = replacement_hunk_ranges(&left, &right);
    let substantive_hunks = hunks
        .iter()
        .filter(|h| !is_whitespace_hunk(&left, &right, h))
        .count();
    if substantive_hunks == 0
        || substantive_hunks > 2
        || (orig_chars <= 16 && substantive_hunks > 1)
    {
        return Vec::new();
    }

    let mut pairs = Vec::new();
    let mut seen = HashSet::new();
    for (idx, hunk) in hunks.iter().enumerate() {
        if is_whitespace_hunk(&left, &right, hunk) {
            continue;
        }
        let expanded = expand_cjk_hunk(&left, &right, &hunks, idx);
        let wrong = join_tokens(&left[expanded.left]).trim().to_owned();
        let right_text = join_tokens(&right[expanded.right]).trim().to_owned();
        if !keep_pair(&wrong, &right_text) {
            continue;
        }
        if seen.insert((wrong.clone(), right_text.clone())) {
            pairs.push((wrong, right_text));
        }
    }
    pairs
}

/// Validates a candidate `wrong -> right` pair for post-dictation voice learning.
pub(crate) fn keep_pair(wrong: &str, right: &str) -> bool {
    if !keep_pair_shape(wrong, right) {
        return false;
    }
    passes_phonetic_and_frequency_gate(wrong, right)
}

/// Validates a candidate `displaced -> spelling` pair from ChimeIn Inline typing habits.
/// Blocks common/high-frequency displaced words from becoming global dictation replacements.
pub(crate) fn keep_habit_pair(displaced: &str, spelling: &str) -> bool {
    if is_high_freq_habit_displaced(displaced) {
        return false;
    }
    keep_pair(displaced, spelling)
}

fn keep_pair_shape(wrong: &str, right: &str) -> bool {
    if wrong.is_empty() || right.is_empty() || wrong == right {
        return false;
    }
    if wrong.chars().any(char::is_control) || right.chars().any(char::is_control) {
        return false;
    }
    if !has_word_char(wrong) || !has_word_char(right) {
        return false;
    }
    if has_forbidden_term_punctuation(wrong) || has_forbidden_term_punctuation(right) {
        return false;
    }
    if has_mixed_language_prose(wrong) || has_mixed_language_prose(right) {
        return false;
    }

    let w_chars = wrong.chars().count();
    let r_chars = right.chars().count();
    // Never learn 1-character `wrong` rules (CJK or ASCII): global replacement would
    // corrupt unrelated words (e.g. `滑`, `吗`, `i`, `g`, `。`).
    if w_chars < 2 {
        return false;
    }
    if is_all_cjk(wrong) {
        if w_chars > MAX_CJK_SPAN_CHARS {
            return false;
        }
    } else if w_chars > MAX_ASCII_SPAN_CHARS {
        return false;
    }
    if is_all_cjk(right) {
        if r_chars > MAX_CJK_SPAN_CHARS {
            return false;
        }
    } else if r_chars > MAX_ASCII_SPAN_CHARS {
        return false;
    }
    if is_ascii_term(wrong) && wrong.chars().filter(|c| c.is_ascii_alphabetic()).count() < 2 {
        return false;
    }
    if !valid_english_word_count(wrong) || !valid_english_word_count(right) {
        return false;
    }
    if punctuation_or_space_only(wrong, right) {
        return false;
    }
    if temporal_or_numeric_rewrite(wrong, right) {
        return false;
    }
    if !passes_length_ratio(wrong, right) {
        return false;
    }
    true
}

fn has_word_char(s: &str) -> bool {
    s.chars().any(|c| c.is_alphabetic() || is_cjk(c))
}

fn is_clause_or_ui_punct(c: char) -> bool {
    matches!(
        c,
        '。' | '，'
            | '？'
            | '！'
            | '；'
            | '：'
            | '、'
            | '…'
            | '“'
            | '”'
            | '‘'
            | '’'
            | '（'
            | '）'
            | '【'
            | '】'
            | '《'
            | '》'
            | ','
            | '?'
            | '!'
            | ';'
            | ':'
            | '@'
            | '('
            | ')'
            | '['
            | ']'
            | '{'
            | '}'
            | '<'
            | '>'
            | '"'
            | '\''
            | '~'
            | '*'
            | '='
            | '\\'
            | '|'
    )
}

fn has_forbidden_term_punctuation(s: &str) -> bool {
    let chars: Vec<char> = s.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if is_clause_or_ui_punct(c) {
            return true;
        }
        // Dots are only valid internally inside version/product names like `Node.js` or `gpt-4.1`.
        if c == '.' {
            let prev_ok = i > 0 && chars[i - 1].is_ascii_alphanumeric();
            let next_ok = i + 1 < chars.len() && chars[i + 1].is_ascii_alphanumeric();
            if !(prev_ok && next_ok) {
                return true;
            }
        }
        // Slashes are only valid tightly inside acronyms like `CI/CD`, never `@ or /`.
        if c == '/' {
            let prev_ok = i > 0 && chars[i - 1].is_ascii_alphanumeric();
            let next_ok = i + 1 < chars.len() && chars[i + 1].is_ascii_alphanumeric();
            if !(prev_ok && next_ok) {
                return true;
            }
        }
    }
    false
}

fn has_mixed_language_prose(s: &str) -> bool {
    let has_cjk = s.chars().any(is_cjk);
    has_cjk && english_words(s) >= 2 && s.chars().any(char::is_whitespace)
}

fn valid_english_word_count(value: &str) -> bool {
    let words: Vec<&str> = value
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    if words.len() <= MAX_ENGLISH_WORDS {
        return true;
    }
    // Allow a 3-word TitleCase proper noun such as "Visual Studio Code",
    // while rejecting prose/placeholders such as "Add a comment" or "Ask anything or".
    words.len() == 3
        && words
            .iter()
            .all(|w| w.chars().next().is_some_and(|c| c.is_ascii_uppercase()))
}

fn passes_length_ratio(wrong: &str, right: &str) -> bool {
    if is_all_cjk(wrong) && is_all_cjk(right) {
        return wrong.chars().count().abs_diff(right.chars().count()) <= 1;
    }
    if is_ascii_term(wrong) && is_ascii_term(right) {
        let wl = phonetics::compact_ascii(wrong).len();
        let rl = phonetics::compact_ascii(right).len();
        let min_l = wl.min(rl);
        let max_l = wl.max(rl);
        return min_l >= 2 && max_l <= min_l.saturating_mul(2).saturating_add(2);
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
    if edited.starts_with(original) && edited.len() > original.len() {
        return true;
    }
    // ChimeIn appends trailing sentence punctuation by default (`omit_trailing_period = false`).
    // Backspacing that trailing punctuation and continuing to type/dictate is still a continuation,
    // never a replacement of the deleted punctuation mark.
    let core = original.trim_end_matches(|c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '。' | '.' | '！' | '!' | '？' | '?' | '，' | ',' | '；' | ';' | '…'
            )
    });
    !core.is_empty()
        && edited.starts_with(core)
        && edited.chars().count() > original.chars().count()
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

fn is_clean_single_term(value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.is_empty() || has_forbidden_term_punctuation(trimmed) {
        return false;
    }
    let chars = trimmed.chars().count();
    if is_all_cjk(trimmed) {
        return (2..=8).contains(&chars);
    }
    if is_ascii_term(trimmed) {
        return chars <= 16 && english_words(trimmed) <= 2;
    }
    chars <= 8 && !trimmed.chars().any(char::is_whitespace)
}

fn large_rewrite(original: &str, edited: &str) -> bool {
    let a: Vec<char> = original.chars().collect();
    let b: Vec<char> = edited.chars().collect();
    // Only clean single terms (e.g. `科瑟 -> Cursor`, `chaiming -> ChimeIn`) may undergo
    // a 0-LCS full replacement; clauses with punctuation or >2 words must keep >= 50% overlap.
    if is_clean_single_term(original) && is_clean_single_term(edited) {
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

#[derive(Clone, Debug, PartialEq, Eq)]
struct Hunk {
    left: Range<usize>,
    right: Range<usize>,
}

fn is_single_cjk_token(token: &str) -> bool {
    let mut chars = token.chars();
    matches!((chars.next(), chars.next()), (Some(c), None) if is_cjk(c))
}

fn is_whitespace_hunk(left: &[String], right: &[String], hunk: &Hunk) -> bool {
    left[hunk.left.clone()]
        .iter()
        .all(|t| t.chars().all(char::is_whitespace))
        && right[hunk.right.clone()]
            .iter()
            .all(|t| t.chars().all(char::is_whitespace))
}

fn join_tokens(tokens: &[String]) -> String {
    let mut out = String::new();
    for t in tokens {
        out.push_str(t);
    }
    out
}

fn replacement_hunk_ranges(left: &[String], right: &[String]) -> Vec<Hunk> {
    let table = lcs_table(left, right);
    let mut i = left.len();
    let mut j = right.len();
    let mut steps = Vec::new();
    while i > 0 || j > 0 {
        if i > 0 && j > 0 && left[i - 1] == right[j - 1] {
            steps.push(Step::Match(i - 1, j - 1));
            i -= 1;
            j -= 1;
        } else if j > 0 && (i == 0 || table[i][j - 1] >= table[i - 1][j]) {
            steps.push(Step::Insert(j - 1));
            j -= 1;
        } else {
            steps.push(Step::Delete(i - 1));
            i -= 1;
        }
    }
    steps.reverse();
    let mut hunks = Vec::new();
    let mut l_start = 0usize;
    let mut l_end = 0usize;
    let mut r_start = 0usize;
    let mut r_end = 0usize;
    let mut in_hunk = false;
    let flush = |in_hunk: &mut bool,
                 l_start: usize,
                 l_end: usize,
                 r_start: usize,
                 r_end: usize,
                 hunks: &mut Vec<Hunk>| {
        if *in_hunk && (l_start < l_end || r_start < r_end) {
            hunks.push(Hunk {
                left: l_start..l_end,
                right: r_start..r_end,
            });
        }
        *in_hunk = false;
    };
    for step in steps {
        match step {
            Step::Match(li, ri) => {
                flush(&mut in_hunk, l_start, l_end, r_start, r_end, &mut hunks);
                l_start = li + 1;
                l_end = li + 1;
                r_start = ri + 1;
                r_end = ri + 1;
            }
            Step::Delete(li) => {
                if !in_hunk {
                    l_start = li;
                    l_end = li + 1;
                    r_end = r_start;
                    in_hunk = true;
                } else {
                    l_end = li + 1;
                }
            }
            Step::Insert(ri) => {
                if !in_hunk {
                    l_end = l_start;
                    r_start = ri;
                    r_end = ri + 1;
                    in_hunk = true;
                } else {
                    r_end = ri + 1;
                }
            }
        }
    }
    flush(&mut in_hunk, l_start, l_end, r_start, r_end, &mut hunks);
    hunks
}

/// Expands a 1-char CJK replacement hunk (such as `非 -> 飞` inside `打开非书 -> 打开飞书`)
/// to its enclosing CJK word boundary (`非书 -> 飞书`) using the bundled dictionary and
/// proper-noun island segmentation, preventing dangerous single-character rules.
fn expand_cjk_hunk(left: &[String], right: &[String], hunks: &[Hunk], idx: usize) -> Hunk {
    let hunk = &hunks[idx];
    if hunk.left.len() != 1 || hunk.right.len() != 1 {
        return hunk.clone();
    }
    if !is_single_cjk_token(&left[hunk.left.start])
        || !is_single_cjk_token(&right[hunk.right.start])
    {
        return hunk.clone();
    }

    // Limit expansion so it never overlaps neighboring hunks.
    let min_l = if idx > 0 { hunks[idx - 1].left.end } else { 0 };
    let max_l = if idx + 1 < hunks.len() {
        hunks[idx + 1].left.start
    } else {
        left.len()
    };
    let min_r = if idx > 0 { hunks[idx - 1].right.end } else { 0 };
    let max_r = if idx + 1 < hunks.len() {
        hunks[idx + 1].right.start
    } else {
        right.len()
    };

    // Contiguous single-CJK-token run in `right` around the edit.
    let mut run_start = hunk.right.start;
    while run_start > min_r && is_single_cjk_token(&right[run_start - 1]) {
        run_start -= 1;
    }
    let mut run_end = hunk.right.end;
    while run_end < max_r && is_single_cjk_token(&right[run_end]) {
        run_end += 1;
    }
    if run_end - run_start < 2 {
        return hunk.clone();
    }

    let Some(seg) = enclosing_cjk_segment(right, run_start, run_end, hunk.right.start) else {
        return hunk.clone();
    };
    let seg_len = seg.end - seg.start;
    if !(2..=4).contains(&seg_len) {
        return hunk.clone();
    }

    let expand_left = hunk.right.start - seg.start;
    let expand_right = seg.end - hunk.right.end;
    if hunk.left.start < min_l + expand_left || hunk.left.end + expand_right > max_l {
        return hunk.clone();
    }

    let cand_l = (hunk.left.start - expand_left)..(hunk.left.end + expand_right);
    // Verify the surrounding expanded characters in `left` are identical CJK characters to `right`.
    for offset in 0..expand_left {
        let li = cand_l.start + offset;
        let ri = seg.start + offset;
        if !is_single_cjk_token(&left[li]) || left[li] != right[ri] {
            return hunk.clone();
        }
    }
    for offset in 0..expand_right {
        let li = hunk.left.end + offset;
        let ri = hunk.right.end + offset;
        if !is_single_cjk_token(&left[li]) || left[li] != right[ri] {
            return hunk.clone();
        }
    }

    Hunk {
        left: cand_l,
        right: seg,
    }
}

/// Segments `right[run_start..run_end]` (all single-CJK-char tokens) using greedy
/// longest-match against bundled `WORD_WEIGHTS` plus stop-character boundaries,
/// returning the enclosing multi-char dictionary word or unsegmented proper-noun island.
fn enclosing_cjk_segment(
    right: &[String],
    run_start: usize,
    run_end: usize,
    target: usize,
) -> Option<Range<usize>> {
    let mut segments: Vec<Range<usize>> = Vec::new();
    let mut i = run_start;
    while i < run_end {
        let ch = right[i].chars().next()?;
        if is_cjk_stop_char(ch) {
            segments.push(i..i + 1);
            i += 1;
            continue;
        }
        // Greedy longest-match dictionary word (4, 3, 2 chars).
        let mut matched_len = 0usize;
        let max_try = (run_end - i).min(4);
        for len in (2..=max_try).rev() {
            let candidate = join_tokens(&right[i..i + len]);
            if word_weight(&candidate).is_some() {
                matched_len = len;
                break;
            }
        }
        if matched_len >= 2 {
            segments.push(i..i + matched_len);
            i += matched_len;
            continue;
        }
        // Unmatched non-stop CJK character: group consecutive unmatched non-stop chars
        // into a proper-noun island (e.g. `飞书`, `知枢`).
        let island_start = i;
        i += 1;
        while i < run_end {
            let next_ch = right[i].chars().next()?;
            if is_cjk_stop_char(next_ch) {
                break;
            }
            let max_ahead = (run_end - i).min(4);
            let starts_dict_word = (2..=max_ahead)
                .rev()
                .any(|len| word_weight(&join_tokens(&right[i..i + len])).is_some());
            if starts_dict_word {
                break;
            }
            i += 1;
        }
        segments.push(island_start..i);
    }

    let seg_idx = segments
        .iter()
        .position(|seg| seg.start <= target && target < seg.end)?;
    let seg = segments[seg_idx].clone();
    if seg.end - seg.start >= 2 {
        return Some(seg);
    }

    // A lone unmatched non-stop CJK character (such as a surname before a common 2-char
    // given name like `黎` + `亮亮`) merges with one adjacent low-frequency non-stop segment
    // (preferring right-adjacent) to form a 2-3 char proper-noun span.
    let target_ch = right[target].chars().next()?;
    if is_cjk_stop_char(target_ch) {
        return Some(seg);
    }
    let can_merge = |neighbor: &Range<usize>| -> bool {
        let len = neighbor.end - neighbor.start;
        if !(1..=2).contains(&len) {
            return false;
        }
        if neighbor
            .clone()
            .any(|idx| right[idx].chars().next().is_some_and(is_cjk_stop_char))
        {
            return false;
        }
        let text = join_tokens(&right[neighbor.clone()]);
        word_weight(&text).is_none_or(|w| w < phonetics::TYPING_HABIT_HIGH_FREQ_WEIGHT)
    };
    if let Some(next) = segments.get(seg_idx + 1) {
        if can_merge(next) {
            return Some(seg.start..next.end);
        }
    }
    if seg_idx > 0 {
        let prev = &segments[seg_idx - 1];
        if can_merge(prev) {
            return Some(prev.start..seg.end);
        }
    }
    Some(seg)
}

enum Step {
    Match(usize, usize),
    Delete(usize),
    Insert(usize),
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
            pairs("chaiming", "ChimeIn"),
            vec![("chaiming".into(), "ChimeIn".into())]
        );
        assert_eq!(
            pairs("请打开科瑟", "请打开Cursor"),
            vec![("科瑟".into(), "Cursor".into())]
        );
    }

    #[test]
    fn expands_single_char_cjk_homophone_edits_to_word_boundaries() {
        assert_eq!(
            pairs("打开非书", "打开飞书"),
            vec![("非书".into(), "飞书".into())]
        );
        assert_eq!(
            pairs("请打开非书吧", "请打开飞书吧"),
            vec![("非书".into(), "飞书".into())]
        );
        assert_eq!(
            pairs("请布署服务", "请部署服务"),
            vec![("布署".into(), "部署".into())]
        );
        assert_eq!(
            pairs("发给李亮亮", "发给黎亮亮"),
            vec![("李亮亮".into(), "黎亮亮".into())]
        );
        assert_eq!(
            pairs("我看视屏", "我看视频"),
            vec![("视屏".into(), "视频".into())]
        );
    }

    #[test]
    fn blocks_all_thirteen_live_failure_patterns() {
        // Group A: post-send placeholder leaks (<= 8 char utterances diffed against placeholders)
        assert!(pairs("i g", "Ask anything, @ or /").is_empty());
        assert!(pairs("好了", "Add a comment…").is_empty());
        assert!(pairs("事情", "Ask anything, @ or /").is_empty());
        assert!(pairs("再来一次，没看", "Add a comment…").is_empty());
        assert!(pairs("看到", "Add a comment…").is_empty());
        assert!(pairs("怎么样了？", "Add a comment…").is_empty());
        assert!(pairs("如果不冲突的话。", "Ask anything, @ or /").is_empty());

        // Group B: trailing-period deletion continuation + pure-punct wrong + mid-typing
        assert!(pairs("测试一下。", "测试一下说 let your mind ch").is_empty());
        assert!(!keep_pair("。", "说 let your mind ch"));
        assert!(!keep_pair("Chaimy", "Cheim, my"));

        // Group C: semantic rewrite + 1-char CJK slicing + particle + multi-hunk
        assert!(pairs("可以滑吗", "可以删除te").is_empty());
        assert!(!keep_pair("滑", "删除"));
        assert!(!keep_pair("吗", "te"));
        assert!(!keep_pair("i", "Ask"));
        assert!(!keep_pair("g", "anything, @ or /"));

        // Group D: one-off typo (`chaiming -> chimr mzing`) stays out of user-facing pending on 1st sight
        let dict = PersonalDictionary::default();
        let mut store = EditLearningStore::default();
        store.observe("chaiming", "chimr mzing", &dict);
        assert!(store.pending.is_empty());
    }

    #[test]
    fn ignores_continuation_deletion_punctuation_and_rewrites() {
        assert!(pairs("你好", "你好世界").is_empty());
        assert!(pairs("你好。", "你好世界").is_empty());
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
        // Semantic CJK rewrites with no phonetic overlap are dropped.
        assert!(pairs("取消这个任务", "删除这个任务").is_empty());
        assert!(pairs("好的没问题", "行吧没问题").is_empty());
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
    fn anchors_crop_a_unique_span_and_reject_ambiguity_and_unbounded_growth() {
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
        assert!(anchorless_span("你好。", "你好继续输入").is_none());
        // Unbounded end-of-document growth when suffix is empty must be rejected.
        let long_tail = "请打开科瑟".to_owned() + &"新内容".repeat(20);
        assert!(crop_by_anchors(&long_tail, "请打开", "", false, "科瑟").is_none());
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
    fn voice_edits_stage_in_observed_and_promote_on_second_sight() {
        let mut dict = PersonalDictionary::default();
        dict.upsert("personal-1".into(), "GitHub".into(), vec![])
            .unwrap();
        let mut store = EditLearningStore::default();

        // First sight stages in hidden `observed`, keeping user-facing `pending` clean.
        assert!(store.observe("科瑟", "Cursor", &dict));
        assert!(store.pending.is_empty());
        assert_eq!(store.observed.len(), 1);
        assert_eq!(store.observed[0].seen_count, 1);

        // Second sight promotes into `pending` with seen_count = 2.
        assert!(store.observe("科瑟", "Cursor", &dict));
        assert!(store.observed.is_empty());
        assert_eq!(store.pending.len(), 1);
        assert_eq!(store.pending[0].seen_count, 2);

        // Exact case/spacing proper-noun fix fast-tracks immediately when not already effective.
        assert!(!store.observe("github", "GitHub", &dict));
        assert!(store.observe("chime in", "ChimeIn", &dict));
        assert!(store
            .pending
            .iter()
            .any(|item| item.wrong == "chime in" && item.right == "ChimeIn"));

        assert!(store.dismiss_suggestion("科瑟", "Cursor"));
        assert!(!store.observe("科瑟", "Cursor", &dict));
        assert!(!store.observe("科瑟", "Cursor", &dict));

        assert!(store.observe("莱姆", "Rime", &dict));
        assert!(store.observe("莱姆", "Rime", &dict));
        store.accept_suggestion("莱姆", "Rime", &mut dict).unwrap();
        assert!(!store
            .pending
            .iter()
            .any(|item| item.wrong == "莱姆" && item.right == "Rime"));
        assert_eq!(dict.apply("莱姆"), "Rime");

        assert!(store.observe("查米", "ChimeIn", &dict));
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
    fn v1_to_v2_load_purges_all_live_junk_entries_without_dismissing() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("edit_suggestions.json");
        let legacy_json = r#"{
          "pending": [
            {"wrong":"i","right":"Ask","seen_count":1,"updated_at":1798883852,"source":"voice_edit"},
            {"wrong":"g","right":"anything, @ or /","seen_count":1,"updated_at":1798883852,"source":"voice_edit"},
            {"wrong":"好了","right":"Add a comment…","seen_count":1,"updated_at":1798882455,"source":"voice_edit"},
            {"wrong":"事情","right":"Ask anything, @ or /","seen_count":1,"updated_at":1798882374,"source":"voice_edit"},
            {"wrong":"再来一次，没看","right":"Add a comment…","seen_count":1,"updated_at":1798882307,"source":"voice_edit"},
            {"wrong":"滑","right":"删除","seen_count":1,"updated_at":1798879829,"source":"voice_edit"},
            {"wrong":"吗","right":"te","seen_count":1,"updated_at":1798879829,"source":"voice_edit"},
            {"wrong":"看到","right":"Add a comment…","seen_count":1,"updated_at":1798879539,"source":"voice_edit"},
            {"wrong":"怎么样了？","right":"Add a comment…","seen_count":1,"updated_at":1798878813,"source":"voice_edit"},
            {"wrong":"。","right":"说 let your mind ch","seen_count":1,"updated_at":1798870944,"source":"voice_edit"},
            {"wrong":"如果不冲突的话。","right":"Ask anything, @ or /","seen_count":1,"updated_at":1798869219,"source":"voice_edit"},
            {"wrong":"chaiming","right":"chimr mzing","seen_count":1,"updated_at":1798867816,"source":"voice_edit"},
            {"wrong":"Chaimy","right":"Cheim, my","seen_count":1,"updated_at":1798867702,"source":"voice_edit"},
            {"wrong":"科瑟","right":"Cursor","seen_count":2,"updated_at":1798867000,"source":"voice_edit"}
          ],
          "dismissed": []
        }"#;
        std::fs::write(&path, legacy_json).unwrap();

        let loaded = EditLearningStore::load(&path).unwrap();
        assert_eq!(loaded.schema_version, SCHEMA_VERSION);
        assert!(loaded.dismissed.is_empty());
        // Only the genuine 2-sight pair remains in pending; all 13 live junk items are purged/demoted.
        assert_eq!(loaded.pending.len(), 1);
        assert_eq!(loaded.pending[0].wrong, "科瑟");
        assert_eq!(loaded.pending[0].right, "Cursor");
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
        dict.upsert("personal-1".into(), "Cursor".into(), vec!["可瑟".into()])
            .unwrap();
        let mut store = EditLearningStore::default();
        assert!(store.enqueue_habit("科瑟", "可瑟", 3, &dict));
        dict.save_atomic(&dict_path).unwrap();
        store.save_atomic(&learn_path).unwrap();

        let (accepted, remaining) =
            EditLearningStore::accept_at(&dict_path, &learn_path, "科瑟", "可瑟").unwrap();
        assert!(remaining.pending.is_empty());
        let entry = accepted
            .entries
            .iter()
            .find(|entry| entry.id == "personal-1")
            .unwrap();
        assert_eq!(entry.preferred, "Cursor");
        assert_eq!(entry.source, EntrySource::Manual);
        assert!(entry.aliases.iter().any(|alias| alias == "可瑟"));
        assert!(entry.voice_aliases.iter().any(|alias| alias == "科瑟"));
        assert_eq!(accepted.apply("科瑟"), "Cursor");
        assert_eq!(accepted.apply("可瑟"), "Cursor");
        assert!(!entry.ranking_forms().any(|form| form == "科瑟"));
    }

    #[test]
    fn locked_suggestion_update_keeps_an_existing_pending_pair() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("edit_suggestions.json");
        let dict = PersonalDictionary::default();
        let mut store = EditLearningStore::default();
        assert!(store.observe("科瑟", "Cursor", &dict));
        assert!(store.observe("科瑟", "Cursor", &dict));
        store.save_atomic(&path).unwrap();

        let (_, changed) = EditLearningStore::update_at(&path, |learn| {
            let a = learn.observe("莱姆", "Rime", &dict);
            let b = learn.observe("莱姆", "Rime", &dict);
            a || b
        })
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
            (format!("term{suffix}"), format!("Term{suffix}"))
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

    #[test]
    fn observed_entries_expire_after_thirty_days() {
        let dict = PersonalDictionary::default();
        let mut store = EditLearningStore::default();
        assert!(store.observe_at_time("科瑟", "Cursor", &dict, 1_000));
        assert_eq!(store.observed.len(), 1);
        assert!(store.pending.is_empty());

        // After 31 days, the stale first observation expires instead of promoting.
        let later = 1_000 + OBSERVED_TTL_SECS + 100;
        assert!(store.observe_at_time("科瑟", "Cursor", &dict, later));
        assert_eq!(store.observed.len(), 1);
        assert_eq!(store.observed[0].seen_count, 1);
        assert!(store.pending.is_empty());
    }
}
