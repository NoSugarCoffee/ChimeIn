//! Space-key short press versus hold-to-talk. Composition keeps the existing
//! commit-on-release feel and never starts dictation.

use uuid::Uuid;

pub const LONG_PRESS_MS: u64 = 350;
pub const SWIPE_CANCEL_POINTS: f64 = 40.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpacePhase {
    Idle,
    Down {
        started_at_ms: u64,
        composing: bool,
        start_y: i32,
    },
    Listening {
        request_id: Uuid,
        start_y: i32,
    },
    Locked,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpaceEffect {
    None,
    ShortPress,
    NeedAccess,
    NeedModel,
    Start { request_id: Uuid },
    Stop { request_id: Uuid },
    Cancel { request_id: Uuid },
    OpenHost { request_id: Uuid },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpaceGesture {
    phase: SpacePhase,
}

impl Default for SpaceGesture {
    fn default() -> Self {
        Self {
            phase: SpacePhase::Idle,
        }
    }
}

impl SpaceGesture {
    #[must_use]
    pub fn phase(&self) -> &SpacePhase {
        &self.phase
    }

    pub fn on_down(&mut self, now_ms: u64, composing: bool, start_y: i32) -> SpaceEffect {
        if matches!(
            self.phase,
            SpacePhase::Listening { .. } | SpacePhase::Locked
        ) {
            return SpaceEffect::None;
        }
        self.phase = SpacePhase::Down {
            started_at_ms: now_ms,
            composing,
            start_y,
        };
        SpaceEffect::None
    }

    pub fn on_hold(
        &mut self,
        now_ms: u64,
        open_access: bool,
        model_ready: bool,
        warm_ready: bool,
    ) -> SpaceEffect {
        let SpacePhase::Down {
            started_at_ms,
            composing,
            start_y,
        } = self.phase
        else {
            return SpaceEffect::None;
        };
        if composing || now_ms.saturating_sub(started_at_ms) < LONG_PRESS_MS {
            return SpaceEffect::None;
        }
        if !open_access {
            self.phase = SpacePhase::Locked;
            return SpaceEffect::NeedAccess;
        }
        if !model_ready {
            self.phase = SpacePhase::Locked;
            return SpaceEffect::NeedModel;
        }
        let request_id = Uuid::new_v4();
        if warm_ready {
            self.phase = SpacePhase::Listening {
                request_id,
                start_y,
            };
            SpaceEffect::Start { request_id }
        } else {
            self.phase = SpacePhase::Locked;
            SpaceEffect::OpenHost { request_id }
        }
    }

    #[must_use]
    pub fn should_haptic_after(effect: &SpaceEffect) -> bool {
        matches!(
            effect,
            SpaceEffect::NeedAccess
                | SpaceEffect::NeedModel
                | SpaceEffect::Start { .. }
                | SpaceEffect::OpenHost { .. }
        )
    }

    pub fn on_swipe(&mut self, current_y: i32) -> SpaceEffect {
        let SpacePhase::Listening { start_y, .. } = self.phase else {
            return SpaceEffect::None;
        };
        if (start_y - current_y) as f64 >= SWIPE_CANCEL_POINTS {
            self.cancel()
        } else {
            SpaceEffect::None
        }
    }

    pub fn on_up(&mut self) -> SpaceEffect {
        match self.phase {
            SpacePhase::Down { .. } => {
                self.phase = SpacePhase::Idle;
                SpaceEffect::ShortPress
            }
            SpacePhase::Listening { request_id, .. } => {
                self.phase = SpacePhase::Idle;
                SpaceEffect::Stop { request_id }
            }
            SpacePhase::Locked => {
                self.phase = SpacePhase::Idle;
                SpaceEffect::None
            }
            SpacePhase::Idle => SpaceEffect::None,
        }
    }

    pub fn cancel(&mut self) -> SpaceEffect {
        match self.phase {
            SpacePhase::Listening { request_id, .. } => {
                self.phase = SpacePhase::Idle;
                SpaceEffect::Cancel { request_id }
            }
            SpacePhase::Down { .. } | SpacePhase::Locked => {
                self.phase = SpacePhase::Idle;
                SpaceEffect::None
            }
            SpacePhase::Idle => SpaceEffect::None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_press_keeps_the_existing_space_release() {
        let mut gesture = SpaceGesture::default();
        assert_eq!(gesture.on_down(0, false, 100), SpaceEffect::None);
        assert_eq!(gesture.on_hold(200, true, true, true), SpaceEffect::None);
        assert_eq!(gesture.on_up(), SpaceEffect::ShortPress);
        assert_eq!(gesture.phase(), &SpacePhase::Idle);
    }

    #[test]
    fn composing_never_starts_hold_to_talk() {
        let mut gesture = SpaceGesture::default();
        let _ = gesture.on_down(0, true, 80);
        assert_eq!(gesture.on_hold(400, true, true, true), SpaceEffect::None);
        assert_eq!(gesture.on_up(), SpaceEffect::ShortPress);
    }

    #[test]
    fn long_press_starts_listening_and_release_does_not_insert_space() {
        let mut gesture = SpaceGesture::default();
        let _ = gesture.on_down(1_000, false, 120);
        let effect = gesture.on_hold(1_350, true, true, true);
        let request_id = match effect {
            SpaceEffect::Start { request_id } => request_id,
            other => panic!("expected start, got {other:?}"),
        };
        assert!(SpaceGesture::should_haptic_after(&SpaceEffect::Start {
            request_id
        }));
        assert_eq!(gesture.on_up(), SpaceEffect::Stop { request_id });
        assert_eq!(gesture.on_up(), SpaceEffect::None);
    }

    #[test]
    fn missing_access_or_model_locks_the_touch_without_inserting_space() {
        let mut gesture = SpaceGesture::default();
        let _ = gesture.on_down(0, false, 10);
        assert_eq!(
            gesture.on_hold(350, false, true, true),
            SpaceEffect::NeedAccess
        );
        assert_eq!(gesture.on_up(), SpaceEffect::None);

        let _ = gesture.on_down(0, false, 10);
        assert_eq!(
            gesture.on_hold(350, true, false, true),
            SpaceEffect::NeedModel
        );
        assert_eq!(gesture.on_up(), SpaceEffect::None);
    }

    #[test]
    fn inactive_warm_session_opens_the_host_and_locks_release() {
        let mut gesture = SpaceGesture::default();
        let _ = gesture.on_down(0, false, 10);
        let effect = gesture.on_hold(350, true, true, false);
        assert!(matches!(effect, SpaceEffect::OpenHost { .. }));
        assert_eq!(gesture.on_up(), SpaceEffect::None);
    }

    #[test]
    fn swipe_cancel_and_keyboard_dismiss_drop_the_utterance() {
        let mut gesture = SpaceGesture::default();
        let _ = gesture.on_down(0, false, 200);
        let SpaceEffect::Start { request_id } = gesture.on_hold(350, true, true, true) else {
            panic!("expected listening");
        };
        assert_eq!(gesture.on_swipe(170), SpaceEffect::None);
        assert_eq!(gesture.on_swipe(150), SpaceEffect::Cancel { request_id });
        assert_eq!(gesture.on_up(), SpaceEffect::None);

        let _ = gesture.on_down(0, false, 200);
        let SpaceEffect::Start { request_id } = gesture.on_hold(350, true, true, true) else {
            panic!("expected listening");
        };
        assert_eq!(gesture.cancel(), SpaceEffect::Cancel { request_id });
        assert_eq!(gesture.on_up(), SpaceEffect::None);
    }
}
