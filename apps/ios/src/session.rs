//! iOS typing session that exposes `chimein-core` Shift tracking, personal
//! dictionary fusion, and the optional librime-backed engine to the host and
//! keyboard.

use crate::rime;
#[cfg(any(test, feature = "app", feature = "keyboard"))]
use chimein_core::typing::UserDictionaryConfig;
use chimein_core::{
    dictionary::PersonalDictionary,
    typing::{
        KeyInput, PersonalDictionaryTypingEngine, ShiftToggleTracker, TypingEngine, TypingMode,
        TypingOutcome,
    },
};
use std::path::Path;

pub struct TypingSession {
    engine: Option<PersonalDictionaryTypingEngine<rime::Engine>>,
    shift: ShiftToggleTracker,
    mode: TypingMode,
}

impl TypingSession {
    pub fn new(dictionary: PersonalDictionary) -> Self {
        Self {
            engine: None,
            shift: ShiftToggleTracker::new(),
            mode: TypingMode::Chinese,
        }
        .with_dictionary(dictionary)
    }

    fn with_dictionary(mut self, dictionary: PersonalDictionary) -> Self {
        if let Some(engine) = self.engine.as_mut() {
            engine.update_dictionary(dictionary);
        }
        self
    }

    #[cfg(any(test, feature = "app", feature = "keyboard"))]
    pub fn open_rime(
        &mut self,
        config: UserDictionaryConfig,
        dictionary: PersonalDictionary,
    ) -> anyhow::Result<()> {
        let engine = rime::Engine::open(config)?;
        self.engine = Some(PersonalDictionaryTypingEngine::new(engine, dictionary));
        if let Some(engine) = self.engine.as_mut() {
            engine.set_mode(self.mode);
        }
        Ok(())
    }

    #[cfg(any(test, feature = "keyboard"))]
    pub fn update_dictionary(&mut self, dictionary: PersonalDictionary) {
        if let Some(engine) = self.engine.as_mut() {
            engine.update_dictionary(dictionary);
        }
    }

    #[cfg(any(test, feature = "keyboard"))]
    pub fn ready(&self) -> bool {
        self.engine.is_some()
    }

    #[cfg(any(test, feature = "app", feature = "keyboard"))]
    pub fn mode(&self) -> TypingMode {
        self.engine
            .as_ref()
            .map(TypingEngine::mode)
            .unwrap_or(self.mode)
    }

    pub fn on_shift_down(&mut self) {
        self.shift.on_shift_down();
    }

    pub fn on_shift_up(&mut self) -> bool {
        self.shift.on_shift_up()
    }

    /// Finish a clean Shift tap by committing any active composition, then
    /// toggling Chinese/English through the engine.
    pub fn finish_shift_tap(&mut self) -> TypingOutcome {
        if !self.on_shift_up() {
            return TypingOutcome::PassThrough;
        }
        if let Some(engine) = self.engine.as_mut() {
            let outcome = engine.process_key(KeyInput::Shift);
            self.mode = engine.mode();
            outcome
        } else {
            self.toggle_mode();
            TypingOutcome::PassThrough
        }
    }

    pub fn toggle_mode(&mut self) {
        self.set_mode(self.mode.toggle());
    }

    pub fn set_mode(&mut self, mode: TypingMode) {
        self.mode = mode;
        if let Some(engine) = self.engine.as_mut() {
            engine.set_mode(mode);
        }
    }

    pub fn process_char(&mut self, ch: char) -> TypingOutcome {
        self.process_key(KeyInput::from_char(ch))
    }

    pub fn process_key(&mut self, key: KeyInput) -> TypingOutcome {
        if key != KeyInput::Shift {
            self.shift.on_other_key();
        }
        match self.engine.as_mut() {
            Some(engine) => engine.process_key(key),
            None => TypingOutcome::PassThrough,
        }
    }

    #[cfg(any(test, feature = "keyboard"))]
    pub fn select_candidate(&mut self, index: usize) -> TypingOutcome {
        match self.engine.as_mut() {
            Some(engine) => engine.select_candidate(index),
            None => TypingOutcome::PassThrough,
        }
    }

    #[cfg(any(test, feature = "keyboard"))]
    pub fn page(&mut self, down: bool) -> TypingOutcome {
        self.process_key(if down {
            KeyInput::PageDown
        } else {
            KeyInput::PageUp
        })
    }

    #[cfg(any(test, feature = "keyboard"))]
    pub fn commit_raw(&mut self) -> Option<String> {
        self.engine.as_mut().and_then(TypingEngine::commit_raw)
    }

    #[cfg(any(test, feature = "keyboard"))]
    pub fn reset(&mut self) {
        self.shift.reset();
        if let Some(engine) = self.engine.as_mut() {
            engine.reset();
        }
    }

    #[cfg(any(test, feature = "keyboard"))]
    pub fn close_rime(&mut self) {
        self.engine = None;
        self.shift.reset();
    }
}

#[cfg(any(test, feature = "app", feature = "keyboard"))]
pub fn load_dictionary(path: &Path) -> PersonalDictionary {
    PersonalDictionary::load(path).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chimein_core::typing::TypingOutcome;

    #[test]
    fn shift_toggle_and_missing_engine_pass_keys_through() {
        let mut session = TypingSession::new(PersonalDictionary::default());
        assert!(!session.ready());
        session.on_shift_down();
        assert!(matches!(
            session.finish_shift_tap(),
            TypingOutcome::PassThrough
        ));
        assert_eq!(session.mode(), TypingMode::English);
        assert_eq!(session.process_char('n'), TypingOutcome::PassThrough);
        session.set_mode(TypingMode::Chinese);
        assert_eq!(session.mode(), TypingMode::Chinese);
    }

    #[test]
    fn shift_chord_does_not_toggle_mode() {
        let mut session = TypingSession::new(PersonalDictionary::default());
        session.on_shift_down();
        assert_eq!(session.process_char('a'), TypingOutcome::PassThrough);
        assert!(matches!(
            session.finish_shift_tap(),
            TypingOutcome::PassThrough
        ));
        assert_eq!(session.mode(), TypingMode::Chinese);
    }

    #[test]
    fn missing_engine_passes_page_select_and_raw_commit() {
        let mut session = TypingSession::new(PersonalDictionary::default());
        assert!(!session.ready());
        assert_eq!(session.page(true), TypingOutcome::PassThrough);
        assert_eq!(session.page(false), TypingOutcome::PassThrough);
        assert_eq!(session.select_candidate(0), TypingOutcome::PassThrough);
        assert_eq!(session.commit_raw(), None);
        session.reset();
        assert_eq!(session.mode(), TypingMode::Chinese);
    }

    #[cfg(chimein_rime_linked)]
    #[test]
    fn mode_set_before_rime_open_is_kept_when_the_engine_starts() {
        use chimein_core::typing::UserDictionaryConfig;
        let _lock = crate::rime::test_runtime_lock();
        let shared = crate::rime::bundled_data_dir(None).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut session = TypingSession::new(PersonalDictionary::default());
        session.set_mode(TypingMode::English);
        session
            .open_rime(
                UserDictionaryConfig::new(shared, dir.path().join("rime")),
                PersonalDictionary::default(),
            )
            .unwrap();
        assert_eq!(session.mode(), TypingMode::English);
        assert_eq!(session.process_char('n'), TypingOutcome::PassThrough);
        session.set_mode(TypingMode::Chinese);
        assert!(matches!(
            session.process_char('n'),
            TypingOutcome::Composing(_)
        ));
    }

    #[cfg(chimein_rime_linked)]
    #[test]
    fn linked_rime_pages_selects_and_commits_raw_pinyin() {
        use chimein_core::typing::UserDictionaryConfig;
        let _lock = crate::rime::test_runtime_lock();
        let shared = crate::rime::bundled_data_dir(None).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut session = TypingSession::new(PersonalDictionary::default());
        session
            .open_rime(
                UserDictionaryConfig::new(shared, dir.path().join("rime")),
                PersonalDictionary::default(),
            )
            .unwrap();
        assert!(session.ready());
        for ch in ['n', 'i', 'h', 'a', 'o'] {
            let outcome = session.process_char(ch);
            assert!(
                matches!(outcome, TypingOutcome::Composing(_)),
                "pinyin {ch} should compose, got {outcome:?}"
            );
        }
        let before_page = match session.page(false) {
            TypingOutcome::Composing(state) => state.page_no,
            other => panic!("first page should stay composing, got {other:?}"),
        };
        let page1 = session.page(true);
        match page1 {
            TypingOutcome::Composing(state) => {
                assert!(!state.candidates.is_empty());
                assert!(
                    state.page_no > before_page,
                    "PageDown did not advance to another page"
                );
            }
            other => panic!("page should stay composing, got {other:?}"),
        }
        let page_back = session.page(false);
        match page_back {
            TypingOutcome::Composing(state) => {
                assert_eq!(state.page_no, before_page);
            }
            other => panic!("PageUp should return to the first page, got {other:?}"),
        }
        let selected = session.select_candidate(0);
        match selected {
            TypingOutcome::Commit { text, .. } => assert!(!text.is_empty()),
            TypingOutcome::Composing(state) => assert!(!state.candidates.is_empty()),
            other => panic!("candidate select should commit or continue, got {other:?}"),
        }

        for ch in ['n', 'i'] {
            let _ = session.process_char(ch);
        }
        let raw = session.commit_raw().expect("raw pinyin commit");
        assert_eq!(raw, "ni");
        session.reset();
        session.toggle_mode();
        assert_eq!(session.mode(), TypingMode::English);
        assert_eq!(session.process_char('A'), TypingOutcome::PassThrough);
    }
}
