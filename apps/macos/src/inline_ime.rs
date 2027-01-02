//! Pure Rust IMK typing controller and single-owner voice arbitration state machine.
//!
//! Decoupled from AppKit / IMK FFI so every key mapping, Shift Chinese/English toggle,
//! candidate navigation sequence, and typing-vs-voice arbitration rule is deterministically
//! unit tested without a macOS GUI session.

use chimein_core::typing::{
    CompositionState, KeyInput, ShiftToggleTracker, TypingEngine, TypingMode, TypingOutcome,
};
use std::time::{Duration, Instant};

/// Maximum hold duration for a lone `Shift` tap to toggle Chinese/English mode.
/// Longer holds (e.g. hold-to-talk dictation shortcuts) never flip typing mode.
pub const SHIFT_TAP_MAX_HOLD: Duration = Duration::from_millis(450);

// macOS virtual key codes (HIToolbox/Events.h).
pub const KEY_RETURN: u16 = 36;
pub const KEY_TAB: u16 = 48;
pub const KEY_SPACE: u16 = 49;
pub const KEY_DELETE: u16 = 51;
pub const KEY_ESCAPE: u16 = 53;
pub const KEY_KEYPAD_ENTER: u16 = 76;
pub const KEY_PAGE_UP: u16 = 116;
pub const KEY_PAGE_DOWN: u16 = 121;
pub const KEY_LEFT_ARROW: u16 = 123;
pub const KEY_RIGHT_ARROW: u16 = 124;
pub const KEY_DOWN_ARROW: u16 = 125;
pub const KEY_UP_ARROW: u16 = 126;

/// Platform-independent snapshot of a macOS `NSEvent` keydown.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyEventInput {
    pub key_code: u16,
    pub chars: Option<String>,
    pub shift: bool,
    pub caps_lock: bool,
    pub command: bool,
    pub control: bool,
    pub option: bool,
}

impl KeyEventInput {
    #[must_use]
    pub fn has_non_shift_modifier(&self) -> bool {
        self.command || self.control || self.option
    }
}

/// Desired update to the IMK client's marked text and candidate panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MarkedUpdate {
    /// Clear active marked text (when not already replaced by `commit_text`) and hide panel.
    Clear,
    /// Show/update marked text (`preedit`) and candidate panel.
    Composing(CompositionState),
}

/// Deterministic actions emitted by [`InlineSession`] for the IMK shell to apply.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImeActions {
    /// Return value for `IMKInputController::handleEvent:client:`.
    pub consumed: bool,
    /// Text to commit via `insertText:replacementRange:`.
    pub commit_text: Option<String>,
    /// Update to marked text and candidate panel visibility.
    pub marked: Option<MarkedUpdate>,
    /// Set when a lone `Shift` tap toggled `TypingMode`.
    pub mode_changed: Option<TypingMode>,
    /// Set when a keydown interrupted an active voice lease; caller must cancel the lease.
    pub cancel_voice: bool,
    /// Candidate commit that may count toward a local typing habit.
    pub habit: Option<CommitHabit>,
}

/// Aggregate Inline selection. The shell stores counts only when the field is not secure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitHabit {
    pub spelling: String,
    pub displaced: String,
}

/// Single-owner coordinator over a [`TypingEngine`] and voice dictation leases.
pub struct InlineSession<E> {
    engine: E,
    shift_tracker: ShiftToggleTracker,
    shift_down_at: Option<Instant>,
    shift_held: bool,
    composing: Option<CompositionState>,
    /// First candidate on page 0 for the active composition.
    default_candidate: Option<String>,
    voice_active: bool,
}

impl<E: TypingEngine> InlineSession<E> {
    #[must_use]
    pub fn new(engine: E) -> Self {
        Self {
            engine,
            shift_tracker: ShiftToggleTracker::new(),
            shift_down_at: None,
            shift_held: false,
            composing: None,
            default_candidate: None,
            voice_active: false,
        }
    }

    #[must_use]
    pub fn engine(&self) -> &E {
        &self.engine
    }

    pub fn engine_mut(&mut self) -> &mut E {
        &mut self.engine
    }

    #[must_use]
    pub fn mode(&self) -> TypingMode {
        self.engine.mode()
    }

    /// Commits any active pre-edit, then switches Chinese and English typing.
    pub fn toggle_mode(&mut self) -> ImeActions {
        if self.voice_active {
            return ImeActions::default();
        }
        let mut actions = self.on_commit_composition();
        let next = self.engine.mode().toggle();
        self.engine.set_mode(next);
        actions.mode_changed = Some(next);
        actions
    }

    #[must_use]
    pub fn is_composing(&self) -> bool {
        self.composing.is_some()
    }

    #[must_use]
    pub fn is_voice_active(&self) -> bool {
        self.voice_active
    }

    #[must_use]
    pub fn composition(&self) -> Option<&CompositionState> {
        self.composing.as_ref()
    }

    /// Processes a macOS `NSEventType::FlagsChanged` event for clean lone `Shift`
    /// Chinese/English toggling.
    pub fn on_flags_changed(
        &mut self,
        shift_held: bool,
        other_mods_held: bool,
        now: Instant,
    ) -> ImeActions {
        if self.voice_active {
            // Never flip typing mode while voice dictation owns the field
            // (e.g. when the user holds/releases Right Shift for dictation).
            self.shift_tracker.reset();
            self.shift_down_at = None;
            self.shift_held = shift_held;
            return ImeActions::default();
        }

        self.shift_tracker.set_other_modifiers_held(other_mods_held);

        let mut actions = ImeActions::default();
        if !self.shift_held && shift_held {
            self.shift_tracker.on_shift_down();
            self.shift_down_at = Some(now);
        } else if self.shift_held && !shift_held {
            if let Some(down_at) = self.shift_down_at.take() {
                let held = now.saturating_duration_since(down_at);
                if self
                    .shift_tracker
                    .on_shift_up_within(held, SHIFT_TAP_MAX_HOLD)
                {
                    let outcome = self.engine.process_key(KeyInput::Shift);
                    actions = self.outcome_to_actions(outcome, false);
                    actions.mode_changed = Some(self.engine.mode());
                }
            }
        }
        self.shift_held = shift_held;
        actions
    }

    /// Processes a macOS `NSEventType::KeyDown` event.
    pub fn on_key_down(&mut self, event: &KeyEventInput) -> ImeActions {
        self.shift_tracker.on_other_key();

        if self.voice_active {
            self.voice_active = false;
            return ImeActions {
                consumed: event.key_code == KEY_ESCAPE,
                cancel_voice: true,
                ..ImeActions::default()
            };
        }

        if event.has_non_shift_modifier() {
            return ImeActions::default();
        }

        if self.engine.mode() == TypingMode::English {
            return ImeActions::default();
        }

        let Some(key) = translate_key(event, self.composing.is_some()) else {
            return ImeActions::default();
        };

        let before = self.composing.clone();
        let default_candidate = self.default_candidate.clone();
        let outcome = self.engine.process_key(key);
        let actions = self.outcome_to_actions(outcome, true);
        Self::with_habit(actions, before.as_ref(), default_candidate.as_deref())
    }

    /// Fallback handler for IMK clients invoking `inputText:client:` directly.
    pub fn on_input_text(&mut self, text: &str) -> ImeActions {
        self.shift_tracker.on_other_key();
        if self.voice_active {
            self.voice_active = false;
            return ImeActions {
                cancel_voice: true,
                ..ImeActions::default()
            };
        }
        if self.engine.mode() == TypingMode::English {
            return ImeActions::default();
        }
        let mut chars = text.chars();
        let Some(ch) = chars.next() else {
            return ImeActions::default();
        };
        if chars.next().is_some() {
            return ImeActions::default();
        }
        let composing = self.composing.is_some();
        let key = if composing {
            match ch {
                '-' => Some(KeyInput::PageUp),
                '=' => Some(KeyInput::PageDown),
                c if c.is_ascii() && !c.is_ascii_control() => Some(KeyInput::from_char(c)),
                _ => None,
            }
        } else if ch.is_ascii_lowercase() || is_chinese_punctuation(ch) {
            Some(KeyInput::Char(ch))
        } else {
            None
        };
        let Some(key) = key else {
            return ImeActions::default();
        };
        let before = self.composing.clone();
        let default_candidate = self.default_candidate.clone();
        let outcome = self.engine.process_key(key);
        let actions = self.outcome_to_actions(outcome, true);
        Self::with_habit(actions, before.as_ref(), default_candidate.as_deref())
    }

    /// Selects a candidate on the current page (e.g. via mouse click on the candidate panel).
    pub fn on_select_candidate(&mut self, index: usize) -> ImeActions {
        if self.voice_active || self.composing.is_none() {
            return ImeActions::default();
        }
        let before = self.composing.clone();
        let default_candidate = self.default_candidate.clone();
        let outcome = self.engine.select_candidate(index);
        let actions = self.outcome_to_actions(outcome, true);
        Self::with_habit(actions, before.as_ref(), default_candidate.as_deref())
    }

    /// Flips candidate page forward (`next = true`) or backward (`next = false`).
    pub fn on_page(&mut self, next: bool) -> ImeActions {
        if self.voice_active || self.composing.is_none() {
            return ImeActions::default();
        }
        let key = if next {
            KeyInput::PageDown
        } else {
            KeyInput::PageUp
        };
        let outcome = self.engine.process_key(key);
        self.outcome_to_actions(outcome, true)
    }

    /// Single-owner arbitration when the main ChimeIn app sends voice `Op::Begin`.
    ///
    /// Deterministically clears any active Pinyin pre-edit and marks voice as the
    /// sole marked-text owner. Returns `true` if a typing pre-edit was active and
    /// the IMK controller must clear the client's marked text and hide the candidate
    /// panel before acquiring the voice `Composition` lease.
    pub fn on_voice_begin(&mut self) -> bool {
        self.shift_tracker.reset();
        self.shift_down_at = None;
        let had_preedit = self.composing.take().is_some();
        self.default_candidate = None;
        if had_preedit {
            self.engine.reset();
        }
        self.voice_active = true;
        had_preedit
    }

    /// Restores normal typing ownership after voice dictation finishes, cancels, or fails `Begin`.
    pub fn on_voice_end(&mut self) {
        self.voice_active = false;
        self.shift_tracker.reset();
        self.shift_down_at = None;
    }

    /// Handles `IMKInputController::commitComposition:`.
    pub fn on_commit_composition(&mut self) -> ImeActions {
        self.shift_tracker.reset();
        self.shift_down_at = None;
        let had_preedit = self.composing.take().is_some();
        self.default_candidate = None;
        let raw = if had_preedit {
            self.engine.commit_raw()
        } else {
            None
        };
        if raw.is_some() || had_preedit {
            ImeActions {
                consumed: false,
                commit_text: raw,
                marked: Some(MarkedUpdate::Clear),
                ..ImeActions::default()
            }
        } else {
            ImeActions::default()
        }
    }

    /// Handles `IMKInputController::deactivateServer:` or controller ownership transfer.
    pub fn on_deactivate(&mut self) -> ImeActions {
        self.shift_tracker.reset();
        self.shift_down_at = None;
        self.voice_active = false;
        let had_preedit = self.composing.take().is_some();
        self.default_candidate = None;
        if had_preedit {
            self.engine.reset();
            ImeActions {
                marked: Some(MarkedUpdate::Clear),
                ..ImeActions::default()
            }
        } else {
            ImeActions::default()
        }
    }

    fn with_habit(
        mut actions: ImeActions,
        before: Option<&CompositionState>,
        default_candidate: Option<&str>,
    ) -> ImeActions {
        let Some(spelling) = actions.commit_text.as_deref() else {
            return actions;
        };
        // Partial-prefix commits (`TypingOutcome::Commit { next: Some(_), .. }`) keep
        // composition active; comparing the short prefix against the full-preedit
        // page-0 candidate would produce bogus pairs such as `我是一个 -> 我是`.
        if !matches!(actions.marked, Some(MarkedUpdate::Clear)) {
            return actions;
        }
        let Some(state) = before else {
            return actions;
        };
        // Enter and Shift commit the raw pinyin. That is not a candidate choice.
        if spelling == state.raw_input {
            return actions;
        }
        let Some(displaced) = default_candidate else {
            return actions;
        };
        if spelling != displaced {
            actions.habit = Some(CommitHabit {
                spelling: spelling.to_owned(),
                displaced: displaced.to_owned(),
            });
        }
        actions
    }

    fn remember_default(&mut self, state: &CompositionState) {
        if state.page_no == 0 {
            self.default_candidate = state
                .candidates
                .first()
                .map(|candidate| candidate.text.clone());
        }
    }

    fn outcome_to_actions(&mut self, outcome: TypingOutcome, consume_handled: bool) -> ImeActions {
        match outcome {
            TypingOutcome::PassThrough => ImeActions::default(),
            TypingOutcome::Composing(state) => {
                self.remember_default(&state);
                self.composing = Some(state.clone());
                ImeActions {
                    consumed: consume_handled,
                    marked: Some(MarkedUpdate::Composing(state)),
                    ..ImeActions::default()
                }
            }
            TypingOutcome::Commit { text, next } => match next {
                Some(next_state) => {
                    self.remember_default(&next_state);
                    self.composing = Some(next_state.clone());
                    ImeActions {
                        consumed: consume_handled,
                        commit_text: Some(text),
                        marked: Some(MarkedUpdate::Composing(next_state)),
                        ..ImeActions::default()
                    }
                }
                None => {
                    self.composing = None;
                    self.default_candidate = None;
                    ImeActions {
                        consumed: consume_handled,
                        commit_text: Some(text),
                        marked: Some(MarkedUpdate::Clear),
                        ..ImeActions::default()
                    }
                }
            },
            TypingOutcome::Cancelled => {
                self.composing = None;
                self.default_candidate = None;
                ImeActions {
                    consumed: consume_handled,
                    marked: Some(MarkedUpdate::Clear),
                    ..ImeActions::default()
                }
            }
        }
    }
}

fn translate_key(event: &KeyEventInput, composing: bool) -> Option<KeyInput> {
    match event.key_code {
        KEY_DELETE => return composing.then_some(KeyInput::Backspace),
        KEY_RETURN | KEY_KEYPAD_ENTER => return composing.then_some(KeyInput::Enter),
        KEY_SPACE => return composing.then_some(KeyInput::Space),
        KEY_ESCAPE => return composing.then_some(KeyInput::Escape),
        KEY_TAB => {
            return composing.then_some(if event.shift {
                KeyInput::PageUp
            } else {
                KeyInput::PageDown
            });
        }
        KEY_LEFT_ARROW => return composing.then_some(KeyInput::ArrowLeft),
        KEY_RIGHT_ARROW => return composing.then_some(KeyInput::ArrowRight),
        KEY_DOWN_ARROW => return composing.then_some(KeyInput::ArrowDown),
        KEY_UP_ARROW => return composing.then_some(KeyInput::ArrowUp),
        KEY_PAGE_UP => return composing.then_some(KeyInput::PageUp),
        KEY_PAGE_DOWN => return composing.then_some(KeyInput::PageDown),
        _ => {}
    }

    let chars = event.chars.as_deref()?;
    let mut iter = chars.chars();
    let ch = iter.next()?;
    if iter.next().is_some() {
        return None;
    }

    if event.caps_lock && ch.is_ascii_alphabetic() {
        return None;
    }

    if composing {
        match ch {
            '-' => Some(KeyInput::PageUp),
            '=' => Some(KeyInput::PageDown),
            '1'..='9' if !event.shift => Some(KeyInput::Digit((ch as u8) - b'0')),
            'a'..='z' | '\'' if !event.shift => Some(KeyInput::Char(ch)),
            c if c.is_ascii() && !c.is_ascii_control() => Some(KeyInput::Char(c)),
            _ => None,
        }
    } else if (ch.is_ascii_lowercase() && !event.shift) || is_chinese_punctuation(ch) {
        Some(KeyInput::Char(ch))
    } else {
        None
    }
}

fn is_chinese_punctuation(ch: char) -> bool {
    ch.is_ascii_punctuation()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chimein_core::typing::Candidate;

    struct FakeEngine {
        mode: TypingMode,
        raw: String,
        page_no: usize,
        highlighted: usize,
        page_size: usize,
    }

    impl FakeEngine {
        fn new() -> Self {
            Self {
                mode: TypingMode::Chinese,
                raw: String::new(),
                page_no: 0,
                highlighted: 0,
                page_size: 2,
            }
        }

        fn all_candidates(&self) -> Vec<Candidate> {
            match self.raw.as_str() {
                "" => Vec::new(),
                "ni" | "nihao" => ["你好", "拟好", "泥壕", "尼豪"]
                    .iter()
                    .map(|t| Candidate::engine(*t, None))
                    .collect(),
                other => vec![Candidate::engine(other, None)],
            }
        }

        fn state(&self) -> CompositionState {
            let all = self.all_candidates();
            let start = self.page_no * self.page_size;
            let end = (start + self.page_size).min(all.len());
            let candidates = if start < all.len() {
                all[start..end].to_vec()
            } else {
                Vec::new()
            };
            CompositionState {
                preedit: self.raw.clone(),
                caret_utf16: self.raw.encode_utf16().count(),
                raw_input: self.raw.clone(),
                candidates,
                highlighted_index: self.highlighted,
                page_no: self.page_no,
                has_more: end < all.len(),
            }
        }
    }

    impl TypingEngine for FakeEngine {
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
                    TypingOutcome::Composing(self.state())
                }
                KeyInput::Char(',') => TypingOutcome::Commit {
                    text: "，".into(),
                    next: None,
                },
                KeyInput::Char('/') => TypingOutcome::Commit {
                    text: "/".into(),
                    next: None,
                },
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
                            TypingOutcome::Composing(self.state())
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
                KeyInput::Space => self.select_candidate(self.highlighted),
                KeyInput::Digit(d @ 1..=9) => self.select_candidate((d - 1) as usize),
                KeyInput::PageDown => {
                    let s = self.state();
                    if s.has_more {
                        self.page_no += 1;
                        self.highlighted = 0;
                    }
                    TypingOutcome::Composing(self.state())
                }
                KeyInput::PageUp => {
                    if self.page_no > 0 {
                        self.page_no -= 1;
                        self.highlighted = 0;
                    }
                    TypingOutcome::Composing(self.state())
                }
                KeyInput::ArrowDown => {
                    let len = self.state().candidates.len();
                    if len > 0 {
                        self.highlighted = (self.highlighted + 1) % len;
                    }
                    TypingOutcome::Composing(self.state())
                }
                KeyInput::ArrowUp => {
                    let len = self.state().candidates.len();
                    if len > 0 {
                        self.highlighted = (self.highlighted + len - 1) % len;
                    }
                    TypingOutcome::Composing(self.state())
                }
                _ => TypingOutcome::PassThrough,
            }
        }

        fn select_candidate(&mut self, index: usize) -> TypingOutcome {
            let s = self.state();
            if let Some(c) = s.candidates.get(index) {
                let text = c.text.clone();
                self.reset();
                TypingOutcome::Commit { text, next: None }
            } else {
                TypingOutcome::PassThrough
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
            self.mode = mode;
        }
    }

    fn char_key(ch: char) -> KeyEventInput {
        KeyEventInput {
            chars: Some(ch.to_string()),
            ..Default::default()
        }
    }

    #[test]
    fn lone_shift_tap_toggles_mode_while_chords_and_long_holds_do_not() {
        let mut s = InlineSession::new(FakeEngine::new());
        let t0 = Instant::now();
        assert_eq!(s.mode(), TypingMode::Chinese);

        // Clean lone Shift tap -> English.
        assert_eq!(s.on_flags_changed(true, false, t0).mode_changed, None);
        let toggled = s.on_flags_changed(false, false, t0 + Duration::from_millis(120));
        assert_eq!(toggled.mode_changed, Some(TypingMode::English));
        assert_eq!(s.mode(), TypingMode::English);

        // English mode passes letters straight through.
        assert!(!s.on_key_down(&char_key('a')).consumed);

        // Shift + A chord must NOT toggle back to Chinese.
        let t1 = t0 + Duration::from_secs(1);
        s.on_flags_changed(true, false, t1);
        let _ = s.on_key_down(&KeyEventInput {
            chars: Some("A".into()),
            shift: true,
            ..Default::default()
        });
        let chord_up = s.on_flags_changed(false, false, t1 + Duration::from_millis(80));
        assert_eq!(chord_up.mode_changed, None);
        assert_eq!(s.mode(), TypingMode::English);

        // Cmd + Shift must NOT toggle mode.
        let t2 = t1 + Duration::from_secs(1);
        s.on_flags_changed(true, true, t2);
        let cmd_up = s.on_flags_changed(false, false, t2 + Duration::from_millis(80));
        assert_eq!(cmd_up.mode_changed, None);
        assert_eq!(s.mode(), TypingMode::English);

        // Long Shift hold (> 450 ms, e.g. hold-to-talk) must NOT toggle mode.
        let t3 = t2 + Duration::from_secs(1);
        s.on_flags_changed(true, false, t3);
        let long_up = s.on_flags_changed(false, false, t3 + Duration::from_millis(600));
        assert_eq!(long_up.mode_changed, None);
        assert_eq!(s.mode(), TypingMode::English);

        // Clean lone Shift tap -> back to Chinese.
        let t4 = t3 + Duration::from_secs(1);
        s.on_flags_changed(true, false, t4);
        let back = s.on_flags_changed(false, false, t4 + Duration::from_millis(90));
        assert_eq!(back.mode_changed, Some(TypingMode::Chinese));
        assert_eq!(s.mode(), TypingMode::Chinese);
    }

    #[test]
    fn chinese_typing_paging_arrows_tab_selection_and_shortcuts_passthrough() {
        let mut s = InlineSession::new(FakeEngine::new());

        // Type "ni" -> composing.
        assert!(s.on_key_down(&char_key('n')).consumed);
        let a = s.on_key_down(&char_key('i'));
        assert!(a.consumed);
        assert!(matches!(a.marked, Some(MarkedUpdate::Composing(ref st)) if st.page_no == 0));

        // Cmd+C passes through untouched.
        let cmd_c = s.on_key_down(&KeyEventInput {
            chars: Some("c".into()),
            command: true,
            ..Default::default()
        });
        assert!(!cmd_c.consumed);

        // '=' or Tab pages down to page 1.
        let page1 = s.on_key_down(&char_key('='));
        assert!(matches!(page1.marked, Some(MarkedUpdate::Composing(ref st)) if st.page_no == 1));

        // '-' or Shift+Tab pages back to page 0.
        let page0 = s.on_key_down(&KeyEventInput {
            key_code: KEY_TAB,
            shift: true,
            ..Default::default()
        });
        assert!(matches!(page0.marked, Some(MarkedUpdate::Composing(ref st)) if st.page_no == 0));

        // ArrowDown highlights candidate 1 ("拟好"), Space commits it.
        let down = s.on_key_down(&KeyEventInput {
            key_code: KEY_DOWN_ARROW,
            ..Default::default()
        });
        assert!(
            matches!(down.marked, Some(MarkedUpdate::Composing(ref st)) if st.highlighted_index == 1)
        );
        let committed = s.on_key_down(&KeyEventInput {
            key_code: KEY_SPACE,
            ..Default::default()
        });
        assert!(committed.consumed);
        assert_eq!(committed.commit_text.as_deref(), Some("拟好"));
        assert_eq!(committed.marked, Some(MarkedUpdate::Clear));
        assert!(!s.is_composing());
    }

    #[test]
    fn voice_begin_deterministically_clears_pinyin_preedit_and_restores_typing_after() {
        let mut s = InlineSession::new(FakeEngine::new());
        let t0 = Instant::now();

        // Start typing Pinyin pre-edit.
        assert!(s.on_key_down(&char_key('n')).consumed);
        assert!(s.on_key_down(&char_key('i')).consumed);
        assert!(s.is_composing());

        // Voice Begin arrives -> clears typing pre-edit and takes ownership.
        assert!(s.on_voice_begin());
        assert!(!s.is_composing());
        assert!(s.is_voice_active());

        // Shift release during voice dictation must NOT toggle Chinese/English mode.
        s.on_flags_changed(true, false, t0);
        let shift_up = s.on_flags_changed(false, false, t0 + Duration::from_millis(100));
        assert_eq!(shift_up.mode_changed, None);
        assert_eq!(s.mode(), TypingMode::Chinese);

        // Voice ends -> normal typing resumes in Chinese mode.
        s.on_voice_end();
        assert!(!s.is_voice_active());
        let next = s.on_key_down(&char_key('n'));
        assert!(next.consumed);
        assert!(s.is_composing());

        // Voice Begin again, then Escape cancels voice and consumes Esc.
        assert!(s.on_voice_begin());
        let esc = s.on_key_down(&KeyEventInput {
            key_code: KEY_ESCAPE,
            ..Default::default()
        });
        assert!(esc.cancel_voice);
        assert!(esc.consumed);
        assert!(!s.is_voice_active());

        // Direct inputText during voice also cancels the lease.
        let _ = s.on_voice_begin();
        assert!(s.is_voice_active());
        let typed = s.on_input_text("n");
        assert!(typed.cancel_voice);
        assert!(!s.is_voice_active());
    }

    #[test]
    fn idle_chinese_punctuation_and_caps_lock_follow_rime() {
        let mut s = InlineSession::new(FakeEngine::new());
        let slash = s.on_key_down(&char_key('/'));
        assert!(slash.consumed);
        assert_eq!(slash.commit_text.as_deref(), Some("/"));

        s.on_key_down(&char_key('n'));
        assert!(s.is_composing());
        let caps = s.on_key_down(&KeyEventInput {
            chars: Some("A".into()),
            caps_lock: true,
            ..Default::default()
        });
        assert!(!caps.consumed);
        assert!(s.is_composing());
    }

    #[test]
    fn shift_tap_during_preedit_commits_raw_ascii_and_switches_to_english() {
        let mut s = InlineSession::new(FakeEngine::new());
        let t0 = Instant::now();
        s.on_key_down(&char_key('a'));
        s.on_key_down(&char_key('p'));
        s.on_key_down(&char_key('i'));
        assert!(s.is_composing());

        s.on_flags_changed(true, false, t0);
        let res = s.on_flags_changed(false, false, t0 + Duration::from_millis(80));
        assert_eq!(res.commit_text.as_deref(), Some("api"));
        assert_eq!(res.marked, Some(MarkedUpdate::Clear));
        assert_eq!(res.mode_changed, Some(TypingMode::English));
        assert!(!s.is_composing());
        assert!(res.habit.is_none());
    }

    #[test]
    fn enter_raw_commit_is_not_a_typing_habit() {
        let mut s = InlineSession::new(FakeEngine::new());
        s.on_key_down(&char_key('n'));
        s.on_key_down(&char_key('i'));
        let committed = s.on_key_down(&KeyEventInput {
            key_code: KEY_RETURN,
            ..Default::default()
        });
        assert_eq!(committed.commit_text.as_deref(), Some("ni"));
        assert!(committed.habit.is_none());
    }

    #[test]
    fn paged_non_default_commit_keeps_the_page_zero_candidate() {
        let mut s = InlineSession::new(FakeEngine::new());
        s.on_key_down(&char_key('n'));
        s.on_key_down(&char_key('i'));
        let page1 = s.on_key_down(&char_key('='));
        assert!(matches!(
            page1.marked,
            Some(MarkedUpdate::Composing(ref state)) if state.page_no == 1
        ));
        let committed = s.on_key_down(&KeyEventInput {
            key_code: 0,
            chars: Some("2".into()),
            ..Default::default()
        });
        assert_eq!(committed.commit_text.as_deref(), Some("尼豪"));
        assert_eq!(
            committed.habit,
            Some(CommitHabit {
                spelling: "尼豪".into(),
                displaced: "你好".into(),
            })
        );
    }

    #[test]
    fn page_zero_default_commit_is_not_a_typing_habit() {
        let mut s = InlineSession::new(FakeEngine::new());
        s.on_key_down(&char_key('n'));
        s.on_key_down(&char_key('i'));
        let committed = s.on_key_down(&KeyEventInput {
            key_code: KEY_SPACE,
            ..Default::default()
        });
        assert_eq!(committed.commit_text.as_deref(), Some("你好"));
        assert!(committed.habit.is_none());
    }

    #[test]
    fn partial_prefix_commit_with_remaining_preedit_is_not_a_typing_habit() {
        struct PartialCommitEngine {
            step: u8,
        }
        impl TypingEngine for PartialCommitEngine {
            fn process_key(&mut self, key: KeyInput) -> TypingOutcome {
                match key {
                    KeyInput::Char(_) => {
                        self.step = 1;
                        TypingOutcome::Composing(CompositionState {
                            preedit: "wo shi yi ge".into(),
                            caret_utf16: 12,
                            raw_input: "woshiyige".into(),
                            candidates: vec![
                                Candidate::engine("我是一个", None),
                                Candidate::engine("我是", None),
                            ],
                            highlighted_index: 0,
                            page_no: 0,
                            has_more: false,
                        })
                    }
                    KeyInput::Digit(2) => self.select_candidate(1),
                    _ => TypingOutcome::PassThrough,
                }
            }
            fn select_candidate(&mut self, index: usize) -> TypingOutcome {
                if index == 1 {
                    TypingOutcome::Commit {
                        text: "我是".into(),
                        next: Some(CompositionState {
                            preedit: "yi ge".into(),
                            caret_utf16: 5,
                            raw_input: "yige".into(),
                            candidates: vec![Candidate::engine("一个", None)],
                            highlighted_index: 0,
                            page_no: 0,
                            has_more: false,
                        }),
                    }
                } else {
                    TypingOutcome::PassThrough
                }
            }
            fn commit_raw(&mut self) -> Option<String> {
                None
            }
            fn reset(&mut self) {
                self.step = 0;
            }
            fn mode(&self) -> TypingMode {
                TypingMode::Chinese
            }
            fn set_mode(&mut self, _: TypingMode) {}
        }

        let mut s = InlineSession::new(PartialCommitEngine { step: 0 });
        s.on_key_down(&char_key('w'));
        let partial = s.on_key_down(&char_key('2'));
        assert_eq!(partial.commit_text.as_deref(), Some("我是"));
        assert!(matches!(partial.marked, Some(MarkedUpdate::Composing(_))));
        assert!(
            partial.habit.is_none(),
            "partial prefix commit must never emit a habit pair against the full-preedit default"
        );
    }
}
