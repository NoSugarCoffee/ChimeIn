//! Keyboard voice-loop state: request, wait, insert once, cancel, and expire.

use uuid::Uuid;

/// Visible voice-loop phase on the keyboard strip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VoicePhase {
    Idle,
    NeedsAccess,
    NeedsModel,
    Requested {
        id: Uuid,
        document: Option<String>,
    },
    Ready {
        id: Uuid,
        text: String,
        document: Option<String>,
    },
    Inserted {
        id: Uuid,
    },
}

/// What the keyboard shell should do after a voice-loop transition.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VoiceEffect {
    None,
    PublishRequest,
    Cancel { id: Uuid },
    Insert { id: Uuid, text: String },
}

/// Keyboard-side dictation loop that never talks to the network.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VoiceLoop {
    phase: VoicePhase,
}

impl Default for VoiceLoop {
    fn default() -> Self {
        Self {
            phase: VoicePhase::Idle,
        }
    }
}

impl VoiceLoop {
    #[must_use]
    pub fn phase(&self) -> &VoicePhase {
        &self.phase
    }

    /// Starts a request, cancels an outstanding one, or asks the host to download a model.
    pub fn on_voice_tap(
        &mut self,
        open_access: bool,
        model_ready: bool,
        document: Option<String>,
    ) -> VoiceEffect {
        match &self.phase {
            VoicePhase::Requested { id, .. } => {
                let id = *id;
                self.phase = VoicePhase::Idle;
                return VoiceEffect::Cancel { id };
            }
            VoicePhase::Ready { id, text, .. } => {
                return VoiceEffect::Insert {
                    id: *id,
                    text: text.clone(),
                };
            }
            _ => {}
        }
        if !open_access {
            self.phase = VoicePhase::NeedsAccess;
            return VoiceEffect::None;
        }
        if !model_ready {
            self.phase = VoicePhase::NeedsModel;
            return VoiceEffect::None;
        }
        let id = Uuid::new_v4();
        self.phase = VoicePhase::Requested {
            id,
            document: document.clone(),
        };
        VoiceEffect::PublishRequest
    }

    /// Starts a request that another control already assigned, such as Space hold-to-talk.
    /// A ready voice-key result stays in place. An in-flight request ID is returned so
    /// the caller can cancel it before binding the new take.
    pub fn begin_bound_request(&mut self, id: Uuid, document: Option<String>) -> Option<Uuid> {
        if matches!(self.phase, VoicePhase::Ready { .. }) {
            return None;
        }
        let previous = match &self.phase {
            VoicePhase::Requested { id: previous, .. } if *previous != id => Some(*previous),
            _ => None,
        };
        self.phase = VoicePhase::Requested { id, document };
        previous
    }

    #[must_use]
    pub fn has_ready_result(&self) -> bool {
        matches!(self.phase, VoicePhase::Ready { .. })
    }

    pub fn mark_needs_access(&mut self) -> Option<Uuid> {
        self.mark_blocked(VoicePhase::NeedsAccess)
    }

    pub fn mark_needs_model(&mut self) -> Option<Uuid> {
        self.mark_blocked(VoicePhase::NeedsModel)
    }

    fn mark_blocked(&mut self, phase: VoicePhase) -> Option<Uuid> {
        if matches!(self.phase, VoicePhase::Ready { .. }) {
            return None;
        }
        let previous = match &self.phase {
            VoicePhase::Requested { id, .. } => Some(*id),
            _ => None,
        };
        self.phase = phase;
        previous
    }

    /// Records the identifier assigned by App Group IPC after a request is written.
    #[cfg(test)]
    pub fn bind_request_id(&mut self, id: Uuid) {
        if let VoicePhase::Requested { document, .. } = &self.phase {
            self.phase = VoicePhase::Requested {
                id,
                document: document.clone(),
            };
        }
    }

    /// Applies a fresh host result. Auto-inserts only on the requesting field.
    pub fn on_host_result(
        &mut self,
        id: Uuid,
        text: String,
        current_document: Option<&str>,
        fresh: bool,
    ) -> VoiceEffect {
        if !fresh {
            return self.expire();
        }
        if matches!(self.phase, VoicePhase::Inserted { id: spent } if spent == id) {
            return VoiceEffect::None;
        }
        let document = match &self.phase {
            VoicePhase::Requested {
                id: pending,
                document,
            } if *pending == id => document.clone(),
            VoicePhase::Ready {
                id: ready,
                document,
                ..
            } if *ready == id => document.clone(),
            VoicePhase::Requested { .. }
            | VoicePhase::Ready { .. }
            | VoicePhase::Inserted { .. } => {
                return VoiceEffect::None;
            }
            VoicePhase::Idle | VoicePhase::NeedsAccess | VoicePhase::NeedsModel => None,
        };
        let same_field = document
            .as_deref()
            .zip(current_document)
            .is_some_and(|(requested, current)| requested == current);
        self.phase = VoicePhase::Ready {
            id,
            text: text.clone(),
            document: document.clone(),
        };
        if same_field {
            VoiceEffect::Insert { id, text }
        } else {
            VoiceEffect::None
        }
    }

    /// Inserts a ready result once. A second tap is ignored.
    pub fn on_insert_tap(&mut self) -> VoiceEffect {
        match &self.phase {
            VoicePhase::Ready { id, text, .. } => VoiceEffect::Insert {
                id: *id,
                text: text.clone(),
            },
            _ => VoiceEffect::None,
        }
    }

    /// Marks a result as spent so a later poll cannot insert it again.
    pub fn mark_inserted(&mut self, id: Uuid) {
        self.phase = VoicePhase::Inserted { id };
    }

    pub fn expire(&mut self) -> VoiceEffect {
        match self.phase {
            VoicePhase::Requested { id, .. } | VoicePhase::Ready { id, .. } => {
                self.phase = VoicePhase::Idle;
                VoiceEffect::Cancel { id }
            }
            _ => {
                self.phase = VoicePhase::Idle;
                VoiceEffect::None
            }
        }
    }

    /// Field switches keep a ready result for an explicit tap and never auto-insert.
    pub fn on_field_changed(&mut self) {
        if let VoicePhase::Ready { id, text, .. } = &self.phase {
            self.phase = VoicePhase::Ready {
                id: *id,
                text: text.clone(),
                document: None,
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voice_loop_requests_inserts_once_and_honors_cancel_and_expiry() {
        let mut loop_ = VoiceLoop::default();
        assert_eq!(
            loop_.on_voice_tap(false, true, Some("doc".into())),
            VoiceEffect::None
        );
        assert_eq!(loop_.phase(), &VoicePhase::NeedsAccess);
        assert_eq!(
            loop_.on_voice_tap(true, false, Some("doc".into())),
            VoiceEffect::None
        );
        assert_eq!(loop_.phase(), &VoicePhase::NeedsModel);

        assert_eq!(
            loop_.on_voice_tap(true, true, Some("doc".into())),
            VoiceEffect::PublishRequest
        );
        let id = match loop_.phase() {
            VoicePhase::Requested { id, .. } => *id,
            other => panic!("expected request, got {other:?}"),
        };
        loop_.bind_request_id(id);
        assert_eq!(
            loop_.on_voice_tap(true, true, Some("doc".into())),
            VoiceEffect::Cancel { id }
        );
        assert_eq!(loop_.phase(), &VoicePhase::Idle);

        let _ = loop_.on_voice_tap(true, true, Some("doc".into()));
        let id = match loop_.phase() {
            VoicePhase::Requested { id, .. } => *id,
            other => panic!("expected request, got {other:?}"),
        };
        let insert = loop_.on_host_result(id, "请 Lisa 确认 API。".into(), Some("doc"), true);
        assert_eq!(
            insert,
            VoiceEffect::Insert {
                id,
                text: "请 Lisa 确认 API。".into()
            }
        );
        loop_.mark_inserted(id);
        assert_eq!(
            loop_.on_host_result(id, "请 Lisa 确认 API。".into(), Some("doc"), true),
            VoiceEffect::None
        );
        assert_eq!(loop_.on_insert_tap(), VoiceEffect::None);

        let _ = loop_.on_voice_tap(true, true, Some("doc".into()));
        let id = match loop_.phase() {
            VoicePhase::Requested { id, .. } => *id,
            other => panic!("expected request, got {other:?}"),
        };
        assert_eq!(
            loop_.on_host_result(id, "下一句".into(), Some("other"), true),
            VoiceEffect::None
        );
        loop_.on_field_changed();
        assert_eq!(
            loop_.on_insert_tap(),
            VoiceEffect::Insert {
                id,
                text: "下一句".into()
            }
        );
        assert!(matches!(loop_.expire(), VoiceEffect::Cancel { .. }));
        assert_eq!(loop_.phase(), &VoicePhase::Idle);
        assert_eq!(
            loop_.on_host_result(id, "过期".into(), Some("doc"), false),
            VoiceEffect::None
        );
    }

    #[test]
    fn pending_request_ignores_a_late_result_with_another_id() {
        let mut loop_ = VoiceLoop::default();
        let _ = loop_.on_voice_tap(true, true, Some("doc".into()));
        let pending = match loop_.phase() {
            VoicePhase::Requested { id, .. } => *id,
            other => panic!("expected request, got {other:?}"),
        };
        let stale = Uuid::new_v4();
        assert_eq!(
            loop_.on_host_result(stale, "旧结果".into(), Some("doc"), true),
            VoiceEffect::None
        );
        assert_eq!(
            loop_.phase(),
            &VoicePhase::Requested {
                id: pending,
                document: Some("doc".into()),
            }
        );
    }

    #[test]
    fn cancel_and_insert_still_work_when_access_or_model_status_flips() {
        let mut loop_ = VoiceLoop::default();
        let _ = loop_.on_voice_tap(true, true, Some("doc".into()));
        let id = match loop_.phase() {
            VoicePhase::Requested { id, .. } => *id,
            other => panic!("expected request, got {other:?}"),
        };
        assert_eq!(
            loop_.on_voice_tap(false, false, Some("doc".into())),
            VoiceEffect::Cancel { id }
        );
        assert_eq!(loop_.phase(), &VoicePhase::Idle);

        let _ = loop_.on_voice_tap(true, true, Some("doc".into()));
        let id = match loop_.phase() {
            VoicePhase::Requested { id, .. } => *id,
            other => panic!("expected request, got {other:?}"),
        };
        assert_eq!(
            loop_.on_host_result(id, "请确认".into(), Some("other"), true),
            VoiceEffect::None
        );
        assert_eq!(
            loop_.on_voice_tap(false, false, Some("doc".into())),
            VoiceEffect::Insert {
                id,
                text: "请确认".into()
            }
        );
    }

    #[test]
    fn space_hold_preserves_ready_and_cancels_an_in_flight_voice_key_request() {
        let mut loop_ = VoiceLoop::default();
        let _ = loop_.on_voice_tap(true, true, Some("doc".into()));
        let pending = match loop_.phase() {
            VoicePhase::Requested { id, .. } => *id,
            other => panic!("expected request, got {other:?}"),
        };
        let space = Uuid::from_u128(9);
        assert_eq!(
            loop_.begin_bound_request(space, Some("doc".into())),
            Some(pending)
        );
        assert_eq!(
            loop_.phase(),
            &VoicePhase::Requested {
                id: space,
                document: Some("doc".into()),
            }
        );

        let insert = loop_.on_host_result(space, "空格结果".into(), Some("doc"), true);
        assert_eq!(
            insert,
            VoiceEffect::Insert {
                id: space,
                text: "空格结果".into()
            }
        );
        assert!(loop_.has_ready_result());
        assert_eq!(
            loop_.begin_bound_request(Uuid::from_u128(10), Some("doc".into())),
            None
        );
        assert!(matches!(loop_.phase(), VoicePhase::Ready { id, .. } if *id == space));
        assert_eq!(loop_.mark_needs_access(), None);
        assert!(matches!(loop_.phase(), VoicePhase::Ready { id, .. } if *id == space));
        assert_eq!(loop_.mark_needs_model(), None);
        assert!(matches!(loop_.phase(), VoicePhase::Ready { id, .. } if *id == space));
    }
}
