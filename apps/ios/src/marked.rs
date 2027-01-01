//! Deterministic marked-text lifetime for the iOS document proxy.

/// Tracks whether the keyboard currently owns marked pre-edit text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MarkedSession {
    composing: bool,
    updating_proxy: bool,
}

/// Cleanup the shell must apply to `UITextDocumentProxy`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkedCleanup {
    None,
    Unmark,
}

impl MarkedSession {
    #[must_use]
    pub const fn composing(self) -> bool {
        self.composing
    }

    #[must_use]
    pub const fn updating_proxy(self) -> bool {
        self.updating_proxy
    }

    pub fn begin_proxy_update(&mut self) {
        self.updating_proxy = true;
    }

    pub fn end_proxy_update(&mut self) {
        self.updating_proxy = false;
    }

    pub fn set_composing(&mut self, composing: bool) {
        self.composing = composing;
    }

    /// Field switches and keyboard dismissal always drop leftover composition.
    pub fn on_focus_lost(&mut self) -> MarkedCleanup {
        if self.updating_proxy {
            return MarkedCleanup::None;
        }
        let cleanup = if self.composing {
            MarkedCleanup::Unmark
        } else {
            MarkedCleanup::None
        };
        self.composing = false;
        cleanup
    }

    /// A host selection change while composing is treated as an abandoned field.
    pub fn on_selection_changed(&mut self) -> MarkedCleanup {
        self.on_focus_lost()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn field_switch_and_dismiss_clear_marked_text_once() {
        let mut session = MarkedSession::default();
        session.set_composing(true);
        assert_eq!(session.on_focus_lost(), MarkedCleanup::Unmark);
        assert!(!session.composing());
        assert_eq!(session.on_focus_lost(), MarkedCleanup::None);

        session.set_composing(true);
        session.begin_proxy_update();
        assert_eq!(session.on_selection_changed(), MarkedCleanup::None);
        assert!(session.composing());
        session.end_proxy_update();
        assert_eq!(session.on_selection_changed(), MarkedCleanup::Unmark);
        assert!(!session.composing());
    }
}
