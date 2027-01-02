//! Short-lived in-memory watch of a verified cross-app insertion.
//!
//! The snapshot keeps only the inserted text, short anchors, and a pre-insertion
//! SHA-256 fingerprint (never surrounding field text). Polling cancels immediately
//! on message send / clear / placeholder restoration and only records quiescent,
//! non-composing edits so mid-word or active-IME text is never captured.

use super::{
    ax::{self, LearningFieldState},
    shortcuts,
};
use chimein_core::{
    dictionary::PersonalDictionary,
    edit_learning::{anchors_around, crop_by_anchors, text_fingerprint, EditLearningStore},
};
use objc2_application_services::AXUIElement;
use objc2_core_foundation::CFRetained;
use std::{
    cell::{Cell, RefCell},
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
    thread::JoinHandle,
    time::Duration,
};

static WRITER: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);

static LEARN_ENABLED: AtomicBool = AtomicBool::new(true);

/// Cache the learning switch so delivery does not read preferences on the main thread.
pub fn set_learn_enabled(enabled: bool) {
    LEARN_ENABLED.store(enabled, Ordering::Relaxed);
}

pub fn is_learn_enabled() -> bool {
    LEARN_ENABLED.load(Ordering::Relaxed)
}

const WATCH: Duration = Duration::from_secs(9);
const EXTEND_WATCH: Duration = Duration::from_secs(4);
const POLL: Duration = Duration::from_millis(400);
/// Consecutive 400 ms ticks (~1.6 s) with unchanged value, unchanged keydown count,
/// and no active IME marked text before an edit is considered quiescent.
const QUIESCE_TICKS: u8 = 4;
/// Minimum quiet ticks (~0.8 s) to accept a fresh edit on focus loss or next dictation.
const INTERRUPT_QUIESCE_TICKS: u8 = 2;
const MAX_POLL_TICKS: u32 = 34; // ~13.6 s ceiling covering 9 s + 4 s extension
const MAX_INSERT_CHARS: usize = 500;

#[derive(Clone, Debug, PartialEq, Eq)]
enum PollOutcome {
    Continue,
    Commit(String),
    Cancel,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum DeadlineOutcome {
    Extend,
    Commit(String),
    Cancel,
}

struct WatchTracker {
    inserted: String,
    prefix: String,
    suffix: String,
    only_insertion: bool,
    pre_insert_hash: Option<[u8; 32]>,
    last_value_hash: [u8; 32],
    last_keydowns: u32,
    stable_ticks: u8,
    last_stable_edited: Option<String>,
    extended: bool,
}

impl WatchTracker {
    fn new(
        inserted: String,
        prefix: String,
        suffix: String,
        only_insertion: bool,
        pre_insert_hash: Option<[u8; 32]>,
        initial_value: &str,
        initial_keydowns: u32,
    ) -> Self {
        Self {
            inserted,
            prefix,
            suffix,
            only_insertion,
            pre_insert_hash,
            last_value_hash: text_fingerprint(initial_value),
            last_keydowns: initial_keydowns,
            stable_ticks: 0,
            last_stable_edited: None,
            extended: false,
        }
    }

    fn cropped_edit(&self, value: &str) -> Option<String> {
        let edited = crop_by_anchors(
            value,
            &self.prefix,
            &self.suffix,
            self.only_insertion,
            &self.inserted,
        )?;
        (edited != self.inserted).then_some(edited)
    }

    fn on_poll(&mut self, state: &LearningFieldState, keydowns: u32) -> PollOutcome {
        if state.is_empty_or_placeholder(self.pre_insert_hash) {
            return match self.last_stable_edited.take() {
                Some(edited) => PollOutcome::Commit(edited),
                None => PollOutcome::Cancel,
            };
        }

        let hash = text_fingerprint(&state.value);
        if state.is_composing || hash != self.last_value_hash || keydowns != self.last_keydowns {
            self.last_value_hash = hash;
            self.last_keydowns = keydowns;
            self.stable_ticks = 0;
            return PollOutcome::Continue;
        }

        self.stable_ticks = self.stable_ticks.saturating_add(1);
        if self.stable_ticks >= QUIESCE_TICKS {
            if let Some(cropped) = crop_by_anchors(
                &state.value,
                &self.prefix,
                &self.suffix,
                self.only_insertion,
                &self.inserted,
            ) {
                if cropped == self.inserted {
                    self.last_stable_edited = None;
                } else {
                    self.last_stable_edited = Some(cropped);
                }
            }
        }
        PollOutcome::Continue
    }

    fn on_deadline(
        &mut self,
        state: Option<&LearningFieldState>,
        keydowns: u32,
    ) -> DeadlineOutcome {
        if let Some(state) = state {
            if state.is_empty_or_placeholder(self.pre_insert_hash) {
                return match self.last_stable_edited.take() {
                    Some(edited) => DeadlineOutcome::Commit(edited),
                    None => DeadlineOutcome::Cancel,
                };
            }
            let hash = text_fingerprint(&state.value);
            let actively_editing = state.is_composing
                || hash != self.last_value_hash
                || keydowns != self.last_keydowns
                || self.stable_ticks < QUIESCE_TICKS;
            if actively_editing {
                if !self.extended {
                    self.extended = true;
                    self.last_value_hash = hash;
                    self.last_keydowns = keydowns;
                    self.stable_ticks = 0;
                    return DeadlineOutcome::Extend;
                }
                return match self.last_stable_edited.take() {
                    Some(edited) => DeadlineOutcome::Commit(edited),
                    None => DeadlineOutcome::Cancel,
                };
            }
            if let Some(edited) = self.cropped_edit(&state.value) {
                return DeadlineOutcome::Commit(edited);
            }
        }
        match self.last_stable_edited.take() {
            Some(edited) => DeadlineOutcome::Commit(edited),
            None => DeadlineOutcome::Cancel,
        }
    }

    fn on_interrupt(
        &mut self,
        state: Option<&LearningFieldState>,
        keydowns: u32,
    ) -> Option<String> {
        if let Some(state) = state {
            if !state.is_empty_or_placeholder(self.pre_insert_hash)
                && !state.is_composing
                && text_fingerprint(&state.value) == self.last_value_hash
                && keydowns == self.last_keydowns
                && self.stable_ticks >= INTERRUPT_QUIESCE_TICKS
            {
                if let Some(edited) = self.cropped_edit(&state.value) {
                    return Some(edited);
                }
            }
        }
        self.last_stable_edited.take()
    }
}

struct Snapshot {
    pid: i32,
    field: CFRetained<AXUIElement>,
    tracker: WatchTracker,
}

thread_local! {
    static SNAPSHOT: RefCell<Option<Snapshot>> = const { RefCell::new(None) };
    static GENERATION: Cell<u64> = const { Cell::new(0) };
}

/// Arm after a verified external insertion when learning is enabled.
///
/// The snapshot is bound to the field that produced the verified write. If that
/// field is no longer focused, learning is not armed.
pub fn arm(
    inserted: &str,
    enabled: bool,
    pid: i32,
    field: CFRetained<AXUIElement>,
    pre_insert_hash: Option<[u8; 32]>,
) {
    finish();
    if !enabled || inserted.is_empty() || inserted.chars().count() > MAX_INSERT_CHARS {
        return;
    }
    if !ax::focused_field_matches(pid, &field) {
        return;
    }
    let Some(state) = ax::read_learning_state(&field) else {
        return;
    };
    if state.is_composing || state.is_empty_or_placeholder(pre_insert_hash) {
        return;
    }
    let Some((prefix, suffix, only_insertion)) = anchors_around(&state.value, inserted) else {
        return;
    };
    let tracker = WatchTracker::new(
        inserted.to_owned(),
        prefix,
        suffix,
        only_insertion,
        pre_insert_hash,
        &state.value,
        shortcuts::key_downs(),
    );
    drop(state);
    SNAPSHOT.set(Some(Snapshot {
        pid,
        field,
        tracker,
    }));
    let generation = GENERATION.get().saturating_add(1);
    GENERATION.set(generation);
    schedule_poll(generation, 0);
    schedule_deadline(generation, WATCH);
}

/// Arm from the main-thread delivery path. The UI task cannot read the entered
/// field: that handoff lives in main-thread state, and the receipt is handled
/// off the main thread.
pub fn arm_verified_insertion(
    inserted: &str,
    pid: i32,
    field: CFRetained<AXUIElement>,
    pre_insert_hash: Option<[u8; 32]>,
) {
    arm(
        inserted,
        LEARN_ENABLED.load(Ordering::Relaxed),
        pid,
        field,
        pre_insert_hash,
    );
}

/// Evaluate the watch on the main thread. Shutdown and purge wait so pending
/// writes finish before teardown.
pub fn finish_on_main() {
    chimein_macos::on_main_sync(|_| {
        finish();
        join_writer();
    });
}

/// Evaluate any prior edit-learning watch asynchronously on the main thread
/// without blocking dictation startup on AX reads or disk writer joins.
/// GCD main-queue FIFO still guarantees the prior watch closes before the new
/// dictation's `Delivery::finish` can arm a fresh watch.
pub fn finish_async() {
    chimein_macos::on_main(|_| {
        finish();
    });
}

/// Drop the watch on the main thread.
pub fn cancel_on_main() {
    chimein_macos::on_main_sync(|_| {
        cancel();
        join_writer();
    });
}

/// Drop the in-memory snapshot without reading the field or saving suggestions.
pub fn cancel() {
    GENERATION.set(GENERATION.get().saturating_add(1));
    SNAPSHOT.take();
}

/// Evaluate the current snapshot on focus loss, next dictation, or quit.
/// Only commits quiescent, non-composing, non-placeholder edits.
pub fn finish() {
    GENERATION.set(GENERATION.get().saturating_add(1));
    let Some(mut snapshot) = SNAPSHOT.take() else {
        return;
    };
    let state = ax::read_learning_state(&snapshot.field);
    let keydowns = shortcuts::key_downs();
    let Some(edited) = snapshot.tracker.on_interrupt(state.as_ref(), keydowns) else {
        return;
    };
    spawn_persist(snapshot.tracker.inserted, edited);
}

fn schedule_deadline(generation: u64, delay: Duration) {
    chimein_macos::later(delay, move |_| {
        if GENERATION.get() != generation {
            return;
        }
        let Some(mut snapshot) = SNAPSHOT.take() else {
            return;
        };
        let state = ax::focused_field_matches(snapshot.pid, &snapshot.field)
            .then(|| ax::read_learning_state(&snapshot.field))
            .flatten();
        let keydowns = shortcuts::key_downs();
        match snapshot.tracker.on_deadline(state.as_ref(), keydowns) {
            DeadlineOutcome::Extend => {
                SNAPSHOT.set(Some(snapshot));
                schedule_deadline(generation, EXTEND_WATCH);
            }
            DeadlineOutcome::Commit(edited) => {
                GENERATION.set(GENERATION.get().saturating_add(1));
                spawn_persist(snapshot.tracker.inserted, edited);
            }
            DeadlineOutcome::Cancel => {
                GENERATION.set(GENERATION.get().saturating_add(1));
            }
        }
    });
}

fn spawn_persist(inserted: String, edited: String) {
    if edited == inserted {
        return;
    }
    let prev = WRITER
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .take();
    let handle = std::thread::spawn(move || {
        // Serialize behind any previous writer off the main thread so hotkey
        // startup and UI events never stall on disk I/O.
        if let Some(prev) = prev {
            let _ = prev.join();
        }
        persist_edit(&inserted, &edited);
    });
    *WRITER
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(handle);
}

fn join_writer() {
    let handle = WRITER
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .take();
    if let Some(handle) = handle {
        let _ = handle.join();
    }
}

fn persist_edit(inserted: &str, edited: &str) {
    let Ok(dict_path) = PersonalDictionary::default_path() else {
        return;
    };
    let Ok(store_path) = EditLearningStore::default_path() else {
        return;
    };
    for attempt in 0..3 {
        match EditLearningStore::observe_at(&dict_path, &store_path, inserted, edited) {
            Ok(changed) => {
                if changed {
                    crate::send(crate::Message::EditLearningUpdated);
                }
                return;
            }
            Err(_) if attempt < 2 => std::thread::sleep(Duration::from_millis(20)),
            Err(_) => return,
        }
    }
}

pub fn on_focus_change() {
    let lost = SNAPSHOT.with_borrow(|snapshot| {
        snapshot
            .as_ref()
            .is_some_and(|snapshot| !ax::focused_field_matches(snapshot.pid, &snapshot.field))
    });
    if lost {
        finish();
    }
}

fn poll_once(generation: u64) {
    if GENERATION.get() != generation {
        return;
    }
    let Some(mut snapshot) = SNAPSHOT.take() else {
        return;
    };
    if !ax::focused_field_matches(snapshot.pid, &snapshot.field) {
        GENERATION.set(GENERATION.get().saturating_add(1));
        if let Some(edited) = snapshot.tracker.last_stable_edited.take() {
            spawn_persist(snapshot.tracker.inserted, edited);
        }
        return;
    }
    let Some(state) = ax::read_learning_state(&snapshot.field) else {
        // Unreadable or newly secure field: drop watch safely without storing anything.
        GENERATION.set(GENERATION.get().saturating_add(1));
        return;
    };
    let keydowns = shortcuts::key_downs();
    match snapshot.tracker.on_poll(&state, keydowns) {
        PollOutcome::Continue => {
            SNAPSHOT.set(Some(snapshot));
        }
        PollOutcome::Commit(edited) => {
            GENERATION.set(GENERATION.get().saturating_add(1));
            spawn_persist(snapshot.tracker.inserted, edited);
        }
        PollOutcome::Cancel => {
            GENERATION.set(GENERATION.get().saturating_add(1));
        }
    }
}

fn schedule_poll(generation: u64, ticks: u32) {
    chimein_macos::later(POLL, move |_| {
        if GENERATION.get() != generation || SNAPSHOT.with_borrow(Option::is_none) {
            return;
        }
        poll_once(generation);
        if GENERATION.get() == generation
            && SNAPSHOT.with_borrow(Option::is_some)
            && ticks < MAX_POLL_TICKS
        {
            schedule_poll(generation, ticks + 1);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field_state(
        value: &str,
        placeholder: Option<&str>,
        chars: Option<usize>,
        composing: bool,
    ) -> LearningFieldState {
        LearningFieldState {
            value: value.to_owned(),
            placeholder: placeholder.map(str::to_owned),
            number_of_characters: chars,
            is_composing: composing,
        }
    }

    #[test]
    fn cancels_immediately_when_composer_reverts_to_placeholder_after_send() {
        let placeholder = "Ask anything, @ or /";
        let pre_hash = Some(text_fingerprint(placeholder));
        let mut tracker = WatchTracker::new(
            "如果不冲突的话。".into(),
            String::new(),
            String::new(),
            true,
            pre_hash,
            "如果不冲突的话。",
            10,
        );

        // User presses Enter without editing -> composer reverts to CSS ::before placeholder
        // even when AXPlaceholderValue is None.
        let sent = field_state(placeholder, None, Some(20), false);
        assert_eq!(tracker.on_poll(&sent, 11), PollOutcome::Cancel);

        // Also catches AXPlaceholderValue match and AXNumberOfCharacters == 0 without pre_hash.
        let mut tracker2 = WatchTracker::new(
            "好了".into(),
            String::new(),
            String::new(),
            true,
            None,
            "好了",
            10,
        );
        let ax_placeholder = field_state("Add a comment…", Some("Add a comment…"), Some(14), false);
        assert_eq!(tracker2.on_poll(&ax_placeholder, 11), PollOutcome::Cancel);

        let mut tracker3 = WatchTracker::new(
            "好了".into(),
            String::new(),
            String::new(),
            true,
            None,
            "好了",
            10,
        );
        let zero_chars = field_state("Add a comment…", None, Some(0), false);
        assert_eq!(tracker3.on_poll(&zero_chars, 11), PollOutcome::Cancel);
    }

    #[test]
    fn captures_quiescent_edit_even_if_user_then_sends_message() {
        let placeholder = "Ask anything, @ or /";
        let pre_hash = Some(text_fingerprint(placeholder));
        let mut tracker = WatchTracker::new(
            "请打开科瑟。".into(),
            String::new(),
            String::new(),
            true,
            pre_hash,
            "请打开科瑟。",
            10,
        );

        // User edits 科瑟 -> Cursor, then pauses for 4 quiet ticks (1.6 s).
        let edited = field_state("请打开Cursor。", Some(placeholder), Some(10), false);
        assert_eq!(tracker.on_poll(&edited, 18), PollOutcome::Continue); // change resets ticks
        for _ in 0..QUIESCE_TICKS {
            assert_eq!(tracker.on_poll(&edited, 18), PollOutcome::Continue);
        }

        // User presses Enter to send -> composer reverts to placeholder -> commits clean edit!
        let sent = field_state(placeholder, Some(placeholder), Some(0), false);
        assert_eq!(
            tracker.on_poll(&sent, 19),
            PollOutcome::Commit("请打开Cursor。".into())
        );
    }

    #[test]
    fn never_captures_mid_typing_or_active_ime_preedit_at_deadline_or_interrupt() {
        let mut tracker = WatchTracker::new(
            "请打开科瑟。".into(),
            String::new(),
            String::new(),
            true,
            None,
            "请打开科瑟。",
            10,
        );

        // User is actively composing Pinyin preedit ("te") when 9 s deadline arrives.
        let composing = field_state("请打开te。", None, Some(6), true);
        assert_eq!(tracker.on_poll(&composing, 12), PollOutcome::Continue);
        // First deadline extends once instead of slicing mid-composition.
        assert_eq!(
            tracker.on_deadline(Some(&composing), 12),
            DeadlineOutcome::Extend
        );
        // Still composing after extension -> cancels cleanly instead of saving junk.
        assert_eq!(
            tracker.on_deadline(Some(&composing), 12),
            DeadlineOutcome::Cancel
        );

        // Unstable mid-word keystrokes on focus switch / next hotkey interrupt are dropped.
        let mut tracker2 = WatchTracker::new(
            "chaiming".into(),
            String::new(),
            String::new(),
            true,
            None,
            "chaiming",
            20,
        );
        let mid_word = field_state("chimr mzing", None, Some(11), false);
        assert_eq!(tracker2.on_poll(&mid_word, 28), PollOutcome::Continue);
        assert_eq!(tracker2.on_interrupt(Some(&mid_word), 29), None);
    }
}
