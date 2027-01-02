//! Platform-agnostic typing engine contract and `PersonalDictionary` candidate fusion.
//!
//! Shared by macOS (`ChimeIn Inline` IMK) and future iOS (`Keyboard.appex`) per ADR-0005.
//! Keeps keystroke handling, language-mode toggling, composition state, user dictionary
//! directory resolution, and personal term candidate boosting completely OS-agnostic.

use crate::dictionary::{DictionaryEntry, PersonalDictionary};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    time::Duration,
};

/// Default ChimeIn MIT-licensed Simplified Pinyin schema ID.
pub const DEFAULT_SCHEMA_ID: &str = "chimein_pinyin";

/// Subdirectory inside ChimeIn's app data directory for optional user-imported Rime files.
pub const USER_RIME_SUBDIR: &str = "rime";

/// Isolated subdirectory under [`USER_RIME_SUBDIR`] that stores validated user imports.
pub const USER_RIME_IMPORT_SUBDIR: &str = "user";

/// Active language mode of a [`TypingEngine`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TypingMode {
    #[default]
    Chinese,
    English,
}

impl TypingMode {
    /// Returns the opposite typing mode.
    #[must_use]
    pub const fn toggle(self) -> Self {
        match self {
            Self::Chinese => Self::English,
            Self::English => Self::Chinese,
        }
    }
}

/// Pure state machine for clean lone `Shift` tap detection.
///
/// A `Shift` tap toggles Chinese/English mode only when `Shift` is pressed and
/// released without any intervening key press or additional modifier chord
/// (e.g., `Shift+A`, `Shift+1`, `Cmd+Shift` must never flip mode).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShiftToggleTracker {
    pending: bool,
    other_modifiers_count: usize,
}

impl ShiftToggleTracker {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            pending: false,
            other_modifiers_count: 0,
        }
    }

    /// Record `Shift` modifier pressed.
    pub fn on_shift_down(&mut self) {
        self.pending = self.other_modifiers_count == 0;
    }

    /// Record any non-Shift key event (press or repeat) while tracking.
    pub fn on_other_key(&mut self) {
        self.pending = false;
    }

    /// Record an individual non-Shift modifier press (`held = true`) or release
    /// (`held = false`), tracking overlapping chords such as `Cmd+Ctrl+Shift`.
    pub fn on_other_modifier(&mut self, held: bool) {
        if held {
            self.other_modifiers_count = self.other_modifiers_count.saturating_add(1);
            self.pending = false;
        } else {
            self.other_modifiers_count = self.other_modifiers_count.saturating_sub(1);
        }
    }

    /// Update the aggregate state of all non-Shift modifiers at once (e.g., from
    /// macOS `NSEventModifierFlags`).
    pub fn set_other_modifiers_held(&mut self, any_held: bool) {
        if any_held {
            self.other_modifiers_count = self.other_modifiers_count.max(1);
            self.pending = false;
        } else {
            self.other_modifiers_count = 0;
        }
    }

    /// Record `Shift` modifier released. Returns `true` iff this completed a
    /// clean lone `Shift` tap.
    pub fn on_shift_up(&mut self) -> bool {
        let triggered = self.pending && self.other_modifiers_count == 0;
        self.pending = false;
        triggered
    }

    /// Record `Shift` released with its hold duration; rejects long holds
    /// exceeding `max_tap`.
    pub fn on_shift_up_within(&mut self, held: Duration, max_tap: Duration) -> bool {
        let triggered = self.on_shift_up();
        triggered && held <= max_tap
    }

    /// Clear any pending state (e.g., on focus change or session deactivate).
    pub fn reset(&mut self) {
        self.pending = false;
        self.other_modifiers_count = 0;
    }
}

/// Platform-agnostic keyboard input consumed by [`TypingEngine`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum KeyInput {
    Char(char),
    Backspace,
    Enter,
    Space,
    Escape,
    Tab,
    ArrowLeft,
    ArrowRight,
    ArrowUp,
    ArrowDown,
    PageUp,
    PageDown,
    /// Candidate selection digit `1..=9`.
    Digit(u8),
    /// Clean lone `Shift` tap toggling Chinese/English mode.
    Shift,
}

impl KeyInput {
    /// Converts a basic character into its corresponding [`KeyInput`].
    /// Digits `'1'..='9'` map to [`KeyInput::Digit`].
    #[must_use]
    pub fn from_char(ch: char) -> Self {
        match ch {
            ' ' => Self::Space,
            '\n' | '\r' => Self::Enter,
            '\t' => Self::Tab,
            '\x08' | '\x7f' => Self::Backspace,
            '\x1b' => Self::Escape,
            '1'..='9' => Self::Digit((ch as u8) - b'0'),
            other => Self::Char(other),
        }
    }
}

/// Provenance of a typing candidate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CandidateSource {
    Engine,
    PersonalDictionary,
}

/// Single candidate entry presented in a composition menu.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    pub text: String,
    pub comment: Option<String>,
    pub source: CandidateSource,
}

impl Candidate {
    #[must_use]
    pub fn engine(text: impl Into<String>, comment: Option<String>) -> Self {
        Self {
            text: text.into(),
            comment: comment.filter(|c| !c.is_empty()),
            source: CandidateSource::Engine,
        }
    }

    #[must_use]
    pub fn personal(text: impl Into<String>, comment: Option<String>) -> Self {
        Self {
            text: text.into(),
            comment: comment.filter(|c| !c.is_empty()),
            source: CandidateSource::PersonalDictionary,
        }
    }
}

/// Active pre-edit and candidate page snapshot returned while composing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompositionState {
    pub preedit: String,
    pub caret_utf16: usize,
    pub raw_input: String,
    pub candidates: Vec<Candidate>,
    pub highlighted_index: usize,
    pub page_no: usize,
    pub has_more: bool,
}

/// Result of handling a key event or candidate selection in [`TypingEngine`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TypingOutcome {
    /// Key was not consumed by the typing engine; forward directly to host app.
    PassThrough,
    /// Composition is active; render pre-edit and candidate list.
    Composing(CompositionState),
    /// Commit finalized text into the host app, optionally continuing with remaining pre-edit.
    Commit {
        text: String,
        next: Option<CompositionState>,
    },
    /// Active composition was cancelled and cleared.
    Cancelled,
}

/// Platform-agnostic typing engine seam implemented by `librime` and test doubles.
pub trait TypingEngine {
    fn process_key(&mut self, key: KeyInput) -> TypingOutcome;
    fn select_candidate(&mut self, index: usize) -> TypingOutcome;
    fn commit_raw(&mut self) -> Option<String>;
    fn reset(&mut self);
    fn mode(&self) -> TypingMode;
    fn set_mode(&mut self, mode: TypingMode);
}

/// Strictly local directory configuration for bundled Apache-2.0 schema/dict
/// and optional user-imported Rime dictionaries.
///
/// Never fetches remote dictionaries or touches the network.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserDictionaryConfig {
    /// Read-only bundled data directory containing ChimeIn's MIT schema and
    /// Apache-2.0 `pinyin_simp.dict.yaml`.
    pub shared_data_dir: PathBuf,
    /// Local user data directory (`<app_data_dir>/rime/`) where users may drop
    /// custom Rime schemas/dictionaries and where userdb/compiled artifacts live.
    pub user_data_dir: PathBuf,
    /// Optional prebuilt read-only Rime artifact directory (used when deployment
    /// runs out-of-process, e.g., iOS host app -> Keyboard Extension).
    pub prebuilt_data_dir: Option<PathBuf>,
    /// Active Rime schema ID (defaults to [`DEFAULT_SCHEMA_ID`]).
    pub schema_id: String,
}

impl UserDictionaryConfig {
    #[must_use]
    pub fn new(shared_data_dir: PathBuf, user_data_dir: PathBuf) -> Self {
        Self {
            shared_data_dir,
            user_data_dir,
            prebuilt_data_dir: None,
            schema_id: DEFAULT_SCHEMA_ID.to_owned(),
        }
    }

    /// Resolves the user Rime directory beneath a specific ChimeIn app data directory.
    #[must_use]
    pub fn for_app_data_dir(shared_data_dir: PathBuf, app_data_dir: &Path) -> Self {
        Self::new(shared_data_dir, app_data_dir.join(USER_RIME_SUBDIR))
    }

    /// Resolves the default local user Rime directory (`CHIMEIN_DATA_DIR/rime/`
    /// when `CHIMEIN_DATA_DIR` is set, otherwise `~/Library/Application Support/com.chimein.macos/rime/`).
    pub fn default_user_dir() -> Result<PathBuf> {
        Ok(crate::app_data_dir()?.join(USER_RIME_SUBDIR))
    }

    /// Builds a config pointing `user_data_dir` at [`Self::default_user_dir`].
    pub fn default_for_shared_dir(shared_data_dir: PathBuf) -> Result<Self> {
        Ok(Self::new(shared_data_dir, Self::default_user_dir()?))
    }

    #[must_use]
    pub fn with_prebuilt_dir(mut self, prebuilt_data_dir: PathBuf) -> Self {
        self.prebuilt_data_dir = Some(prebuilt_data_dir);
        self
    }

    #[must_use]
    pub fn with_schema_id(mut self, schema_id: impl Into<String>) -> Self {
        self.schema_id = schema_id.into();
        self
    }

    /// Isolated directory that stores a validated user import (`<user_data_dir>/user/`).
    #[must_use]
    pub fn import_dir(&self) -> PathBuf {
        self.user_data_dir.join(USER_RIME_IMPORT_SUBDIR)
    }

    /// Returns `true` if `user_data_dir` currently contains any local user
    /// dictionary or schema customization files (`.yaml` or `.txt`).
    #[must_use]
    pub fn has_user_overrides(&self) -> bool {
        let Ok(entries) = std::fs::read_dir(&self.user_data_dir) else {
            return false;
        };
        entries.flatten().any(|entry| {
            let path = entry.path();
            path.is_file()
                && matches!(
                    path.extension().and_then(|e| e.to_str()),
                    Some("yaml" | "yml" | "txt")
                )
        })
    }

    /// Returns `true` when a validated user import is recorded under [`Self::import_dir`].
    #[must_use]
    pub fn has_imported_dictionary(&self) -> bool {
        matches!(
            crate::rime_dict::dictionary_status(&self.import_dir()),
            crate::rime_dict::PinyinDictionaryStatus::Custom { .. }
        )
    }
}

/// Result of fusing [`PersonalDictionary`] entries with engine candidates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FusedCandidates {
    pub candidates: Vec<Candidate>,
    /// Parallel index map: `Some(i)` refers to `engine_candidates[i]`, while
    /// `None` denotes a candidate injected/promoted from [`PersonalDictionary`].
    pub engine_indices: Vec<Option<usize>>,
}

/// Ranks and merges matching [`PersonalDictionary`] entries into engine candidates.
#[derive(Clone, Debug, Default)]
pub struct PersonalDictionaryRanker {
    dictionary: PersonalDictionary,
}

impl PersonalDictionaryRanker {
    #[must_use]
    pub fn new(dictionary: PersonalDictionary) -> Self {
        Self { dictionary }
    }

    #[must_use]
    pub fn dictionary(&self) -> &PersonalDictionary {
        &self.dictionary
    }

    pub fn update_dictionary(&mut self, dictionary: PersonalDictionary) {
        self.dictionary = dictionary;
    }

    /// Boosts or injects matching [`PersonalDictionary`] entries ahead of engine
    /// candidates while deduplicating identical (or ASCII-case-equivalent) forms.
    #[must_use]
    pub fn fuse(&self, raw_input: &str, engine_candidates: Vec<Candidate>) -> Vec<Candidate> {
        self.fuse_with_mapping(raw_input, engine_candidates)
            .candidates
    }

    /// Same as [`Self::fuse`], additionally returning the index mapping back to
    /// `engine_candidates` so wrapper engines can route candidate selection accurately.
    #[must_use]
    pub fn fuse_with_mapping(
        &self,
        raw_input: &str,
        engine_candidates: Vec<Candidate>,
    ) -> FusedCandidates {
        if self.dictionary.entries.is_empty() && !self.dictionary.developer_enabled {
            let engine_indices = (0..engine_candidates.len()).map(Some).collect();
            return FusedCandidates {
                candidates: engine_candidates,
                engine_indices,
            };
        }

        let norm_raw = normalize_key(raw_input);
        let engine_lower: Vec<String> = engine_candidates
            .iter()
            .map(|c| c.text.to_lowercase())
            .collect();

        // Collect personal forms first so user entries shadow conflicting developer presets.
        let personal_forms: HashSet<String> = self
            .dictionary
            .entries
            .iter()
            .flat_map(entry_forms)
            .map(str::to_lowercase)
            .collect();

        let preset_iter = PersonalDictionary::developer_terms().iter().filter(|e| {
            self.dictionary.developer_enabled
                && !entry_forms(e).any(|f| personal_forms.contains(&f.to_lowercase()))
        });

        // (tier, is_preset, reverse use_count, tiebreak_rank, form_len, order, preferred)
        let mut matched: Vec<(u8, bool, u32, usize, usize, usize, String)> = Vec::new();
        for (order, (is_preset, entry)) in self
            .dictionary
            .entries
            .iter()
            .map(|e| (false, e))
            .chain(preset_iter.map(|e| (true, e)))
            .enumerate()
        {
            if let Some((tier, tiebreak, form_len)) =
                match_entry(entry, &norm_raw, raw_input, &engine_lower)
            {
                matched.push((
                    tier,
                    is_preset,
                    u32::MAX - entry.use_count,
                    tiebreak,
                    form_len,
                    order,
                    entry.preferred.clone(),
                ));
            }
        }

        if matched.is_empty() {
            let engine_indices = (0..engine_candidates.len()).map(Some).collect();
            return FusedCandidates {
                candidates: engine_candidates,
                engine_indices,
            };
        }

        matched.sort_by_key(|(tier, is_preset, rank, tiebreak, form_len, order, _)| {
            (*tier, *is_preset, *rank, *tiebreak, *form_len, *order)
        });

        let mut candidates = Vec::with_capacity(matched.len() + engine_candidates.len());
        let mut engine_indices = Vec::with_capacity(matched.len() + engine_candidates.len());
        let mut seen_exact: HashSet<String> = HashSet::new();
        let mut seen_ascii_lower: HashSet<String> = HashSet::new();

        for (_, _, _, _, _, _, preferred) in matched {
            if !seen_exact.insert(preferred.clone()) {
                continue;
            }
            if preferred.is_ascii() {
                seen_ascii_lower.insert(preferred.to_ascii_lowercase());
            }
            candidates.push(Candidate::personal(preferred, None));
            engine_indices.push(None);
        }

        for (idx, candidate) in engine_candidates.into_iter().enumerate() {
            if seen_exact.contains(&candidate.text) {
                continue;
            }
            if candidate.text.is_ascii()
                && seen_ascii_lower.contains(&candidate.text.to_ascii_lowercase())
            {
                continue;
            }
            seen_exact.insert(candidate.text.clone());
            if candidate.text.is_ascii() {
                seen_ascii_lower.insert(candidate.text.to_ascii_lowercase());
            }
            candidates.push(candidate);
            engine_indices.push(Some(idx));
        }

        FusedCandidates {
            candidates,
            engine_indices,
        }
    }
}

fn entry_forms(entry: &DictionaryEntry) -> impl Iterator<Item = &str> {
    entry.ranking_forms()
}

fn normalize_key(input: &str) -> String {
    input
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn match_entry(
    entry: &DictionaryEntry,
    norm_raw: &str,
    raw_input: &str,
    engine_lower: &[String],
) -> Option<(u8, usize, usize)> {
    let mut best: Option<(u8, usize, usize)> = None;
    let mut consider = |tier: u8, tiebreak: usize, form_len: usize| {
        let key = (tier, tiebreak, form_len);
        if best.is_none_or(|cur| key < cur) {
            best = Some(key);
        }
    };

    for (form_idx, form) in entry_forms(entry).enumerate() {
        let norm_form = normalize_key(form);
        if !norm_raw.is_empty() && norm_form == norm_raw {
            // Tier 0: exact match against typed raw Pinyin / ASCII input.
            consider(0, form_idx, form.len());
            continue;
        }

        let lower_form = form.to_lowercase();
        if let Some(engine_pos) = engine_lower.iter().position(|cand| cand == &lower_form) {
            // Tier 1: an engine candidate matches the entry's preferred form or alias.
            consider(1, engine_pos, form.len());
            continue;
        }

        if norm_raw.len() >= 2
            && raw_input.is_ascii()
            && norm_form.is_ascii()
            && norm_form.len() > norm_raw.len()
            && norm_form.starts_with(norm_raw)
        {
            // Tier 2: ASCII prefix match against raw input (e.g., "neb" -> "NebulaGraph").
            consider(2, form_idx, norm_form.len());
        }
    }

    best
}

#[derive(Clone, Debug)]
struct FusedPage {
    state: CompositionState,
    engine_indices: Vec<Option<usize>>,
    has_personal_candidates: bool,
    all_candidates: Vec<Candidate>,
    all_indices: Vec<Option<usize>>,
    window_start: usize,
    page_size: usize,
    engine_page_no: usize,
    engine_has_more: bool,
}

impl FusedPage {
    fn show_window(&mut self) {
        let end = (self.window_start + self.page_size).min(self.all_candidates.len());
        self.state.candidates = if self.window_start < self.all_candidates.len() {
            self.all_candidates[self.window_start..end].to_vec()
        } else {
            Vec::new()
        };
        self.engine_indices = if self.window_start < self.all_indices.len() {
            self.all_indices[self.window_start..end.min(self.all_indices.len())].to_vec()
        } else {
            Vec::new()
        };
        self.state.page_no = self.engine_page_no + self.window_start / self.page_size.max(1);
        self.state.has_more = end < self.all_candidates.len() || self.engine_has_more;
        if self.state.highlighted_index >= self.state.candidates.len() {
            self.state.highlighted_index = 0;
        }
    }

    fn can_page_fused(&self, next: bool) -> bool {
        if next {
            self.window_start + self.page_size < self.all_candidates.len()
        } else {
            self.window_start >= self.page_size
        }
    }

    fn page_fused(&mut self, next: bool) -> CompositionState {
        if next {
            self.window_start += self.page_size;
        } else {
            self.window_start = self.window_start.saturating_sub(self.page_size);
        }
        self.state.highlighted_index = 0;
        self.show_window();
        self.state.clone()
    }
}

/// Composable [`TypingEngine`] decorator that fuses [`PersonalDictionary`] matches
/// into the first page of candidates and routes selection accurately between personal
/// and underlying engine candidates.
pub struct PersonalDictionaryTypingEngine<E> {
    inner: E,
    ranker: PersonalDictionaryRanker,
    fused_page: Option<FusedPage>,
    page0_extra_pages: usize,
}

impl<E: TypingEngine> PersonalDictionaryTypingEngine<E> {
    #[must_use]
    pub fn new(inner: E, dictionary: PersonalDictionary) -> Self {
        Self {
            inner,
            ranker: PersonalDictionaryRanker::new(dictionary),
            fused_page: None,
            page0_extra_pages: 0,
        }
    }

    #[must_use]
    pub fn inner(&self) -> &E {
        &self.inner
    }

    pub fn inner_mut(&mut self) -> &mut E {
        self.fused_page = None;
        self.page0_extra_pages = 0;
        &mut self.inner
    }

    #[must_use]
    pub fn dictionary(&self) -> &PersonalDictionary {
        self.ranker.dictionary()
    }

    pub fn update_dictionary(&mut self, dictionary: PersonalDictionary) {
        self.ranker.update_dictionary(dictionary);
        self.fused_page = None;
        self.page0_extra_pages = 0;
    }

    fn apply_fusion(&mut self, state: CompositionState) -> CompositionState {
        if state.page_no != 0 {
            let mut state = state;
            state.page_no += self.page0_extra_pages;
            let engine_indices: Vec<Option<usize>> =
                (0..state.candidates.len()).map(Some).collect();
            self.fused_page = Some(FusedPage {
                state: state.clone(),
                engine_indices: engine_indices.clone(),
                has_personal_candidates: false,
                all_candidates: state.candidates.clone(),
                all_indices: engine_indices,
                window_start: 0,
                page_size: state.candidates.len().max(1),
                engine_page_no: state.page_no,
                engine_has_more: state.has_more,
            });
            return state;
        }

        let page_size = state.candidates.len().max(1);
        let engine_has_more = state.has_more;
        let fused = self
            .ranker
            .fuse_with_mapping(&state.raw_input, state.candidates.clone());
        let has_personal = fused
            .candidates
            .iter()
            .any(|c| c.source == CandidateSource::PersonalDictionary);
        let mut page = FusedPage {
            state,
            engine_indices: Vec::new(),
            has_personal_candidates: has_personal,
            all_candidates: fused.candidates,
            all_indices: fused.engine_indices,
            window_start: 0,
            page_size,
            engine_page_no: 0,
            engine_has_more,
        };
        if has_personal {
            // Highlight the top promoted personal entry on page 0.
            page.state.highlighted_index = 0;
        }
        page.show_window();
        self.page0_extra_pages = page.all_candidates.len().saturating_sub(1) / page.page_size;
        let visible = page.state.clone();
        self.fused_page = Some(page);
        visible
    }

    fn wrap_outcome(&mut self, outcome: TypingOutcome) -> TypingOutcome {
        match outcome {
            TypingOutcome::Composing(state) => TypingOutcome::Composing(self.apply_fusion(state)),
            TypingOutcome::Commit { text, next } => {
                let next = match next {
                    Some(state) => Some(self.apply_fusion(state)),
                    None => {
                        self.fused_page = None;
                        self.page0_extra_pages = 0;
                        None
                    }
                };
                TypingOutcome::Commit { text, next }
            }
            TypingOutcome::Cancelled => {
                self.fused_page = None;
                self.page0_extra_pages = 0;
                TypingOutcome::Cancelled
            }
            TypingOutcome::PassThrough => TypingOutcome::PassThrough,
        }
    }
}

impl<E: TypingEngine> TypingEngine for PersonalDictionaryTypingEngine<E> {
    fn process_key(&mut self, key: KeyInput) -> TypingOutcome {
        if let Some(page) = &mut self.fused_page {
            if page.has_personal_candidates {
                match key {
                    KeyInput::Space => {
                        let idx = page.state.highlighted_index;
                        return self.select_candidate(idx);
                    }
                    KeyInput::Digit(d @ 1..=9) => {
                        let idx = (d - 1) as usize;
                        if idx < page.state.candidates.len() {
                            return self.select_candidate(idx);
                        }
                        // Digits past the visible window must not fall through to the
                        // underlying engine page, which can still hold hidden candidates.
                        return TypingOutcome::Composing(page.state.clone());
                    }
                    KeyInput::ArrowDown if !page.state.candidates.is_empty() => {
                        page.state.highlighted_index =
                            (page.state.highlighted_index + 1) % page.state.candidates.len();
                        return TypingOutcome::Composing(page.state.clone());
                    }
                    KeyInput::ArrowUp if !page.state.candidates.is_empty() => {
                        let len = page.state.candidates.len();
                        page.state.highlighted_index =
                            (page.state.highlighted_index + len - 1) % len;
                        return TypingOutcome::Composing(page.state.clone());
                    }
                    _ => {}
                }
            }
            match key {
                KeyInput::PageDown if page.can_page_fused(true) => {
                    return TypingOutcome::Composing(page.page_fused(true));
                }
                KeyInput::PageUp if page.can_page_fused(false) => {
                    return TypingOutcome::Composing(page.page_fused(false));
                }
                _ => {}
            }
        }
        let outcome = self.inner.process_key(key);
        self.wrap_outcome(outcome)
    }

    fn select_candidate(&mut self, index: usize) -> TypingOutcome {
        if let Some(page) = self.fused_page.clone() {
            if let Some(mapping) = page.engine_indices.get(index) {
                match mapping {
                    None => {
                        let text = page.state.candidates[index].text.clone();
                        self.fused_page = None;
                        self.page0_extra_pages = 0;
                        self.inner.reset();
                        return TypingOutcome::Commit { text, next: None };
                    }
                    Some(engine_idx) => {
                        let outcome = self.inner.select_candidate(*engine_idx);
                        return self.wrap_outcome(outcome);
                    }
                }
            }
            if index >= page.state.candidates.len() {
                return TypingOutcome::Composing(page.state);
            }
        }
        let outcome = self.inner.select_candidate(index);
        self.wrap_outcome(outcome)
    }

    fn commit_raw(&mut self) -> Option<String> {
        self.fused_page = None;
        self.page0_extra_pages = 0;
        self.inner.commit_raw()
    }

    fn reset(&mut self) {
        self.fused_page = None;
        self.page0_extra_pages = 0;
        self.inner.reset();
    }

    fn mode(&self) -> TypingMode {
        self.inner.mode()
    }

    fn set_mode(&mut self, mode: TypingMode) {
        if mode == TypingMode::English {
            self.fused_page = None;
            self.page0_extra_pages = 0;
        }
        self.inner.set_mode(mode);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Mutex, OnceLock};

    static ENV_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

    /// Deterministic fake engine for testing the `TypingEngine` contract and fusion wrapper.
    #[derive(Default)]
    struct FakeTypingEngine {
        mode: TypingMode,
        raw: String,
        page_no: usize,
        highlighted: usize,
        page_size: usize,
        lexicon: Vec<(String, Vec<String>)>,
    }

    impl FakeTypingEngine {
        fn with_lexicon(entries: &[(&str, &[&str])]) -> Self {
            Self {
                mode: TypingMode::Chinese,
                raw: String::new(),
                page_no: 0,
                highlighted: 0,
                page_size: 3,
                lexicon: entries
                    .iter()
                    .map(|(k, v)| ((*k).to_owned(), v.iter().map(|s| (*s).to_owned()).collect()))
                    .collect(),
            }
        }

        fn all_candidates(&self) -> Vec<Candidate> {
            self.lexicon
                .iter()
                .find(|(k, _)| k == &self.raw)
                .map(|(_, vals)| {
                    vals.iter()
                        .map(|v| Candidate::engine(v.clone(), None))
                        .collect()
                })
                .unwrap_or_else(|| {
                    if self.raw.is_empty() {
                        Vec::new()
                    } else {
                        vec![Candidate::engine(self.raw.clone(), None)]
                    }
                })
        }

        fn current_state(&self) -> CompositionState {
            let all = self.all_candidates();
            let start = self.page_no * self.page_size;
            let end = (start + self.page_size).min(all.len());
            let candidates = if start < all.len() {
                all[start..end].to_vec()
            } else {
                Vec::new()
            };
            let has_more = end < all.len();
            CompositionState {
                preedit: self.raw.clone(),
                caret_utf16: self.raw.encode_utf16().count(),
                raw_input: self.raw.clone(),
                candidates,
                highlighted_index: self.highlighted,
                page_no: self.page_no,
                has_more,
            }
        }
    }

    impl TypingEngine for FakeTypingEngine {
        fn process_key(&mut self, key: KeyInput) -> TypingOutcome {
            if key == KeyInput::Shift {
                let raw = self.commit_raw();
                self.mode = self.mode.toggle();
                return match raw {
                    Some(text) => TypingOutcome::Commit { text, next: None },
                    None => TypingOutcome::PassThrough,
                };
            }

            if self.mode == TypingMode::English {
                return TypingOutcome::PassThrough;
            }

            match key {
                KeyInput::Char(c) if c.is_ascii_lowercase() => {
                    self.raw.push(c);
                    self.page_no = 0;
                    self.highlighted = 0;
                    TypingOutcome::Composing(self.current_state())
                }
                KeyInput::Backspace => {
                    if self.raw.is_empty() {
                        TypingOutcome::PassThrough
                    } else {
                        self.raw.pop();
                        self.page_no = 0;
                        self.highlighted = 0;
                        if self.raw.is_empty() {
                            TypingOutcome::Cancelled
                        } else {
                            TypingOutcome::Composing(self.current_state())
                        }
                    }
                }
                KeyInput::Escape => {
                    if self.raw.is_empty() {
                        TypingOutcome::PassThrough
                    } else {
                        self.reset();
                        TypingOutcome::Cancelled
                    }
                }
                KeyInput::Enter => match self.commit_raw() {
                    Some(text) => TypingOutcome::Commit { text, next: None },
                    None => TypingOutcome::PassThrough,
                },
                KeyInput::Space => {
                    if self.raw.is_empty() {
                        TypingOutcome::PassThrough
                    } else {
                        self.select_candidate(self.highlighted)
                    }
                }
                KeyInput::Digit(d @ 1..=9) => {
                    if self.raw.is_empty() {
                        TypingOutcome::PassThrough
                    } else {
                        self.select_candidate((d - 1) as usize)
                    }
                }
                KeyInput::PageDown => {
                    if self.raw.is_empty() {
                        return TypingOutcome::PassThrough;
                    }
                    let total = self.all_candidates().len();
                    if (self.page_no + 1) * self.page_size < total {
                        self.page_no += 1;
                        self.highlighted = 0;
                    }
                    TypingOutcome::Composing(self.current_state())
                }
                KeyInput::PageUp => {
                    if self.raw.is_empty() {
                        return TypingOutcome::PassThrough;
                    }
                    if self.page_no > 0 {
                        self.page_no -= 1;
                        self.highlighted = 0;
                    }
                    TypingOutcome::Composing(self.current_state())
                }
                _ => TypingOutcome::PassThrough,
            }
        }

        fn select_candidate(&mut self, index: usize) -> TypingOutcome {
            let state = self.current_state();
            if let Some(cand) = state.candidates.get(index) {
                let text = cand.text.clone();
                self.reset();
                TypingOutcome::Commit { text, next: None }
            } else if self.raw.is_empty() {
                TypingOutcome::PassThrough
            } else {
                TypingOutcome::Composing(state)
            }
        }

        fn commit_raw(&mut self) -> Option<String> {
            if self.raw.is_empty() {
                None
            } else {
                let out = std::mem::take(&mut self.raw);
                self.page_no = 0;
                self.highlighted = 0;
                Some(out)
            }
        }

        fn reset(&mut self) {
            self.raw.clear();
            self.page_no = 0;
            self.highlighted = 0;
        }

        fn mode(&self) -> TypingMode {
            self.mode
        }

        fn set_mode(&mut self, mode: TypingMode) {
            if mode == TypingMode::English {
                self.reset();
            }
            self.mode = mode;
        }
    }

    #[test]
    fn shift_tracker_flips_only_on_clean_lone_tap() {
        let mut tracker = ShiftToggleTracker::new();

        // Clean lone Shift press + release toggles mode.
        tracker.on_shift_down();
        assert!(tracker.on_shift_up());

        // Shift + letter chord must NOT toggle mode.
        tracker.on_shift_down();
        tracker.on_other_key();
        assert!(!tracker.on_shift_up());

        // Shift + Command chord must NOT toggle mode.
        tracker.on_shift_down();
        tracker.on_other_modifier(true);
        assert!(!tracker.on_shift_up());
        tracker.on_other_modifier(false);

        // Command held before Shift must NOT toggle mode.
        tracker.on_other_modifier(true);
        tracker.on_shift_down();
        assert!(!tracker.on_shift_up());
        tracker.on_other_modifier(false);

        // Overlapping multi-modifier chord (Cmd + Ctrl): releasing one while the
        // other remains held must STILL block Shift tap toggling.
        tracker.on_other_modifier(true); // Cmd down
        tracker.on_other_modifier(true); // Ctrl down
        tracker.on_other_modifier(false); // Ctrl up (Cmd still held)
        tracker.on_shift_down();
        assert!(!tracker.on_shift_up());
        tracker.on_other_modifier(false); // Cmd up
        tracker.on_shift_down();
        assert!(tracker.on_shift_up());

        // Aggregate modifier helper clears once all modifiers are released.
        tracker.set_other_modifiers_held(true);
        tracker.on_shift_down();
        assert!(!tracker.on_shift_up());
        tracker.set_other_modifiers_held(false);
        tracker.on_shift_down();
        assert!(tracker.on_shift_up());

        // Duration guard rejects long holds while allowing quick taps.
        tracker.on_shift_down();
        assert!(!tracker.on_shift_up_within(Duration::from_millis(600), Duration::from_millis(300)));
        tracker.on_shift_down();
        assert!(tracker.on_shift_up_within(Duration::from_millis(120), Duration::from_millis(300)));

        // Reset clears pending tap.
        tracker.on_shift_down();
        tracker.reset();
        assert!(!tracker.on_shift_up());
    }

    #[test]
    fn english_mode_passes_through_and_shift_commits_raw() {
        let mut engine = FakeTypingEngine::with_lexicon(&[("nihao", &["你好", "拟好"])]);
        assert_eq!(engine.mode(), TypingMode::Chinese);

        // Type "ni" in Chinese, then tap Shift: commits raw "ni" and flips to English.
        assert!(matches!(
            engine.process_key(KeyInput::Char('n')),
            TypingOutcome::Composing(_)
        ));
        assert!(matches!(
            engine.process_key(KeyInput::Char('i')),
            TypingOutcome::Composing(_)
        ));
        assert_eq!(
            engine.process_key(KeyInput::Shift),
            TypingOutcome::Commit {
                text: "ni".into(),
                next: None,
            }
        );
        assert_eq!(engine.mode(), TypingMode::English);

        // In English mode, keys pass straight through.
        assert_eq!(
            engine.process_key(KeyInput::Char('a')),
            TypingOutcome::PassThrough
        );
        assert_eq!(
            engine.process_key(KeyInput::Space),
            TypingOutcome::PassThrough
        );
        assert_eq!(
            engine.process_key(KeyInput::Enter),
            TypingOutcome::PassThrough
        );

        // Tap Shift again to return to Chinese mode.
        assert_eq!(
            engine.process_key(KeyInput::Shift),
            TypingOutcome::PassThrough
        );
        assert_eq!(engine.mode(), TypingMode::Chinese);
    }

    #[test]
    fn pagination_selection_escape_cancel_and_enter_raw_commit() {
        let mut engine =
            FakeTypingEngine::with_lexicon(&[("shi", &["是", "时", "事", "十", "市"])]);

        for ch in ['s', 'h', 'i'] {
            assert!(matches!(
                engine.process_key(KeyInput::Char(ch)),
                TypingOutcome::Composing(_)
            ));
        }

        // Page 0 has 3 candidates and has_more = true.
        let page1 = match engine.process_key(KeyInput::PageDown) {
            TypingOutcome::Composing(s) => s,
            other => panic!("expected Composing, got {other:?}"),
        };
        assert_eq!(page1.page_no, 1);
        assert!(!page1.has_more);
        assert_eq!(
            page1
                .candidates
                .iter()
                .map(|c| c.text.as_str())
                .collect::<Vec<_>>(),
            vec!["十", "市"]
        );

        // Select second candidate on page 1 -> "市".
        assert_eq!(
            engine.process_key(KeyInput::Digit(2)),
            TypingOutcome::Commit {
                text: "市".into(),
                next: None
            }
        );

        // Escape cancels active composition cleanly.
        engine.process_key(KeyInput::Char('s'));
        engine.process_key(KeyInput::Char('h'));
        assert_eq!(
            engine.process_key(KeyInput::Escape),
            TypingOutcome::Cancelled
        );
        assert_eq!(engine.commit_raw(), None);

        // Enter commits raw ASCII input.
        engine.process_key(KeyInput::Char('a'));
        engine.process_key(KeyInput::Char('p'));
        engine.process_key(KeyInput::Char('i'));
        assert_eq!(
            engine.process_key(KeyInput::Enter),
            TypingOutcome::Commit {
                text: "api".into(),
                next: None
            }
        );
    }

    #[test]
    fn personal_dictionary_ranker_boosts_aliases_prefixes_and_deduplicates() {
        let mut dict = PersonalDictionary::default();
        dict.upsert(
            "1".into(),
            "ChimeIn".into(),
            vec!["chime in".into(), "菜明".into()],
        )
        .unwrap();
        dict.upsert("2".into(), "NebulaGraph".into(), vec!["nebula".into()])
            .unwrap();
        let ranker = PersonalDictionaryRanker::new(dict);

        // Voice aliases stay out of pinyin ranking.
        let mut voiced = PersonalDictionary::default();
        voiced
            .learn_voice_alias(
                "Cursor",
                "科瑟",
                crate::dictionary::EntrySource::VoiceEdit,
                3,
            )
            .unwrap();
        let voiced = PersonalDictionaryRanker::new(voiced).fuse(
            "kese",
            vec![
                Candidate::engine("科瑟", None),
                Candidate::engine("可瑟", None),
            ],
        );
        assert_eq!(voiced[0].text, "科瑟");

        // 1. Exact raw input match boosts ChimeIn and deduplicates ASCII-case duplicate "chimein".
        let fused = ranker.fuse(
            "chimein",
            vec![
                Candidate::engine("chimein", None),
                Candidate::engine("吃没", None),
            ],
        );
        assert_eq!(fused.len(), 2);
        assert_eq!(fused[0], Candidate::personal("ChimeIn", None));
        assert_eq!(fused[1], Candidate::engine("吃没", None));

        // 2. Engine candidate alias match ("菜明" -> promotes "ChimeIn" while keeping "菜明" selectable).
        let alias_fused = ranker.fuse(
            "caiming",
            vec![
                Candidate::engine("才名", None),
                Candidate::engine("菜明", None),
            ],
        );
        assert_eq!(alias_fused[0], Candidate::personal("ChimeIn", None));
        assert_eq!(alias_fused[1], Candidate::engine("才名", None));
        assert_eq!(alias_fused[2], Candidate::engine("菜明", None));

        // 3. Prefix match ("neb" -> promotes "NebulaGraph") and deduplicates ASCII-case
        // duplicates among engine candidates ("Foo" vs "foo").
        let prefix_fused = ranker.fuse(
            "neb",
            vec![
                Candidate::engine("呢不", None),
                Candidate::engine("Foo", None),
                Candidate::engine("foo", None),
            ],
        );
        assert_eq!(prefix_fused.len(), 3);
        assert_eq!(prefix_fused[0], Candidate::personal("NebulaGraph", None));
        assert_eq!(prefix_fused[1], Candidate::engine("呢不", None));
        assert_eq!(prefix_fused[2], Candidate::engine("Foo", None));
    }

    #[test]
    fn personal_dictionary_wrapper_routes_selection_without_index_drift() {
        let mut dict = PersonalDictionary::default();
        dict.upsert(
            "1".into(),
            "ChimeIn".into(),
            vec!["chimein".into(), "菜明".into()],
        )
        .unwrap();

        let inner =
            FakeTypingEngine::with_lexicon(&[("caiming", &["才名", "菜明", "采明", "彩明"])]);
        let mut engine = PersonalDictionaryTypingEngine::new(inner, dict);

        let mut last = TypingOutcome::PassThrough;
        for ch in "caiming".chars() {
            last = engine.process_key(KeyInput::Char(ch));
        }
        let state = match last {
            TypingOutcome::Composing(s) => s,
            other => panic!("expected Composing, got {other:?}"),
        };
        assert_eq!(state.candidates[0].text, "ChimeIn");
        assert_eq!(
            state.candidates[0].source,
            CandidateSource::PersonalDictionary
        );
        assert_eq!(state.candidates[1].text, "才名");
        assert_eq!(state.candidates[1].source, CandidateSource::Engine);

        // Selecting index 0 (Space / Digit(1)) commits the PersonalDictionary candidate.
        assert_eq!(
            engine.process_key(KeyInput::Space),
            TypingOutcome::Commit {
                text: "ChimeIn".into(),
                next: None,
            }
        );

        // Type again, move down with ArrowDown to index 1 ("才名"), and commit via Space.
        for ch in "caiming".chars() {
            engine.process_key(KeyInput::Char(ch));
        }
        let moved = match engine.process_key(KeyInput::ArrowDown) {
            TypingOutcome::Composing(s) => s,
            other => panic!("expected Composing, got {other:?}"),
        };
        assert_eq!(moved.highlighted_index, 1);
        assert_eq!(
            engine.process_key(KeyInput::Space),
            TypingOutcome::Commit {
                text: "才名".into(),
                next: None,
            }
        );

        // Type again, verify Digit(3) maps to engine index 1 ("菜明"), NOT engine index 2 ("采明").
        for ch in "caiming".chars() {
            engine.process_key(KeyInput::Char(ch));
        }
        assert_eq!(
            engine.process_key(KeyInput::Digit(3)),
            TypingOutcome::Commit {
                text: "菜明".into(),
                next: None,
            }
        );

        // Verify page 1 does NOT re-inject page-0 PersonalDictionary entries.
        for ch in "caiming".chars() {
            engine.process_key(KeyInput::Char(ch));
        }
        let page1 = match engine.process_key(KeyInput::PageDown) {
            TypingOutcome::Composing(s) => s,
            other => panic!("expected Composing, got {other:?}"),
        };
        // Fusion can overflow the engine page; PageDown first reveals the leftover
        // engine candidate before advancing to the next engine page.
        assert_eq!(page1.candidates[0].text, "采明");
        assert_eq!(page1.candidates[0].source, CandidateSource::Engine);
        let page2 = match engine.process_key(KeyInput::PageDown) {
            TypingOutcome::Composing(s) => s,
            other => panic!("expected Composing, got {other:?}"),
        };
        assert_eq!(page2.page_no, 2);
        assert_eq!(page2.candidates.len(), 1);
        assert_eq!(page2.candidates[0].text, "彩明");
        assert_eq!(page2.candidates[0].source, CandidateSource::Engine);
    }

    #[test]
    fn fused_window_consumes_out_of_range_digits_without_selecting_hidden_candidates() {
        let mut dict = PersonalDictionary::default();
        dict.upsert(
            "1".into(),
            "ChimeIn".into(),
            vec!["chimein".into(), "菜明".into()],
        )
        .unwrap();

        let inner =
            FakeTypingEngine::with_lexicon(&[("caiming", &["才名", "菜明", "采明", "彩明"])]);
        let mut engine = PersonalDictionaryTypingEngine::new(inner, dict);

        for ch in "caiming".chars() {
            engine.process_key(KeyInput::Char(ch));
        }
        let overflow = match engine.process_key(KeyInput::PageDown) {
            TypingOutcome::Composing(s) => s,
            other => panic!("expected overflow page, got {other:?}"),
        };
        assert_eq!(overflow.candidates.len(), 1);
        assert_eq!(overflow.candidates[0].text, "采明");

        // Digit 2 is past the visible overflow window. The underlying engine page
        // still holds "菜明" at index 1 and must not commit it.
        let still = match engine.process_key(KeyInput::Digit(2)) {
            TypingOutcome::Composing(s) => s,
            other => panic!("out-of-range digit must stay composing, got {other:?}"),
        };
        assert_eq!(still.candidates[0].text, "采明");
        assert_eq!(
            engine.process_key(KeyInput::Digit(1)),
            TypingOutcome::Commit {
                text: "采明".into(),
                next: None,
            }
        );
    }

    #[test]
    fn user_dictionary_config_resolves_under_chimein_data_dir() {
        let _guard = ENV_LOCK.get_or_init(|| Mutex::new(())).lock().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let shared = tmp.path().join("shared");
        let prev = std::env::var_os("CHIMEIN_DATA_DIR");
        std::env::set_var("CHIMEIN_DATA_DIR", tmp.path());

        let cfg = UserDictionaryConfig::default_for_shared_dir(shared.clone()).unwrap();
        assert_eq!(cfg.shared_data_dir, shared);
        assert_eq!(cfg.user_data_dir, tmp.path().join("rime"));
        assert_eq!(cfg.schema_id, DEFAULT_SCHEMA_ID);
        assert!(!cfg.has_user_overrides());

        std::fs::create_dir_all(&cfg.user_data_dir).unwrap();
        std::fs::write(cfg.user_data_dir.join("default.custom.yaml"), "patch: {}\n").unwrap();
        assert!(cfg.has_user_overrides());

        match prev {
            Some(v) => std::env::set_var("CHIMEIN_DATA_DIR", v),
            None => std::env::remove_var("CHIMEIN_DATA_DIR"),
        }
    }

    #[test]
    fn key_input_from_char_maps_special_and_digit_keys() {
        assert_eq!(KeyInput::from_char('1'), KeyInput::Digit(1));
        assert_eq!(KeyInput::from_char('9'), KeyInput::Digit(9));
        assert_eq!(KeyInput::from_char('0'), KeyInput::Char('0'));
        assert_eq!(KeyInput::from_char(' '), KeyInput::Space);
        assert_eq!(KeyInput::from_char('\n'), KeyInput::Enter);
        assert_eq!(KeyInput::from_char('\t'), KeyInput::Tab);
        assert_eq!(KeyInput::from_char('\x1b'), KeyInput::Escape);
        assert_eq!(KeyInput::from_char('\x7f'), KeyInput::Backspace);
        assert_eq!(KeyInput::from_char('a'), KeyInput::Char('a'));
    }
}
