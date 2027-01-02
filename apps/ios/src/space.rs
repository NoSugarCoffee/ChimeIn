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
        cancel_armed: bool,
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
    Busy,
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
        warm_startable: bool,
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
        if warm_ready && !warm_startable {
            self.phase = SpacePhase::Locked;
            return SpaceEffect::Busy;
        }
        let request_id = Uuid::new_v4();
        if warm_ready {
            self.phase = SpacePhase::Listening {
                request_id,
                start_y,
                cancel_armed: false,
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
                | SpaceEffect::Busy
        )
    }

    #[must_use]
    pub fn cancel_armed(&self) -> bool {
        matches!(
            self.phase,
            SpacePhase::Listening {
                cancel_armed: true,
                ..
            }
        )
    }

    pub fn on_swipe(&mut self, current_y: i32) -> SpaceEffect {
        let SpacePhase::Listening {
            start_y,
            cancel_armed,
            ..
        } = &mut self.phase
        else {
            return SpaceEffect::None;
        };
        // Arm cancel while the finger stays in the swipe zone; release confirms it.
        *cancel_armed = (*start_y - current_y) as f64 >= SWIPE_CANCEL_POINTS;
        SpaceEffect::None
    }

    pub fn on_up(&mut self, now_ms: u64) -> SpaceEffect {
        match self.phase {
            SpacePhase::Down {
                started_at_ms,
                composing,
                ..
            } => {
                self.phase = SpacePhase::Idle;
                // A late timer must not turn a qualifying hold into a typed space.
                if !composing && now_ms.saturating_sub(started_at_ms) >= LONG_PRESS_MS {
                    SpaceEffect::None
                } else {
                    SpaceEffect::ShortPress
                }
            }
            SpacePhase::Listening {
                request_id,
                cancel_armed,
                ..
            } => {
                self.phase = SpacePhase::Idle;
                if cancel_armed {
                    SpaceEffect::Cancel { request_id }
                } else {
                    SpaceEffect::Stop { request_id }
                }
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

/// Visible Space title and VoiceOver label share one phase so listening never
/// keeps the idle "hold to speak" prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpaceKeyCopy {
    pub title: &'static str,
    pub accessibility_label: &'static str,
}

#[must_use]
pub fn space_key_copy(chinese: bool, listening: bool, cancel_armed: bool) -> SpaceKeyCopy {
    if cancel_armed {
        if chinese {
            SpaceKeyCopy {
                title: "松手取消",
                accessibility_label: "松手取消",
            }
        } else {
            SpaceKeyCopy {
                title: "Release to cancel",
                accessibility_label: "Release to cancel",
            }
        }
    } else if listening {
        if chinese {
            SpaceKeyCopy {
                title: "松手结束 · 上滑取消",
                accessibility_label: "松手结束 · 上滑取消",
            }
        } else {
            SpaceKeyCopy {
                title: "Release to finish · Slide up to cancel",
                accessibility_label: "Release to finish · Slide up to cancel",
            }
        }
    } else if chinese {
        SpaceKeyCopy {
            title: "空格 · 长按语音",
            accessibility_label: "空格，长按说话",
        }
    } else {
        SpaceKeyCopy {
            title: "Space · Hold to speak",
            accessibility_label: "Space, hold to speak",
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
        assert_eq!(
            gesture.on_hold(200, true, true, true, true),
            SpaceEffect::None
        );
        assert_eq!(gesture.on_up(200), SpaceEffect::ShortPress);
        assert_eq!(gesture.phase(), &SpacePhase::Idle);
    }

    #[test]
    fn composing_never_starts_hold_to_talk() {
        let mut gesture = SpaceGesture::default();
        let _ = gesture.on_down(0, true, 80);
        assert_eq!(
            gesture.on_hold(400, true, true, true, true),
            SpaceEffect::None
        );
        assert_eq!(gesture.on_up(400), SpaceEffect::ShortPress);
    }

    #[test]
    fn long_press_starts_listening_and_release_does_not_insert_space() {
        let mut gesture = SpaceGesture::default();
        let _ = gesture.on_down(1_000, false, 120);
        let effect = gesture.on_hold(1_350, true, true, true, true);
        let request_id = match effect {
            SpaceEffect::Start { request_id } => request_id,
            other => panic!("expected start, got {other:?}"),
        };
        assert!(SpaceGesture::should_haptic_after(&SpaceEffect::Start {
            request_id
        }));
        assert_eq!(gesture.on_up(1_400), SpaceEffect::Stop { request_id });
        assert_eq!(gesture.on_up(1_410), SpaceEffect::None);
    }

    #[test]
    fn missing_access_or_model_locks_the_touch_without_inserting_space() {
        let mut gesture = SpaceGesture::default();
        let _ = gesture.on_down(0, false, 10);
        assert_eq!(
            gesture.on_hold(350, false, true, true, true),
            SpaceEffect::NeedAccess
        );
        assert_eq!(gesture.on_up(360), SpaceEffect::None);

        let _ = gesture.on_down(0, false, 10);
        assert_eq!(
            gesture.on_hold(350, true, false, true, true),
            SpaceEffect::NeedModel
        );
        assert_eq!(gesture.on_up(360), SpaceEffect::None);
    }

    #[test]
    fn inactive_warm_session_opens_the_host_and_locks_release() {
        let mut gesture = SpaceGesture::default();
        let _ = gesture.on_down(0, false, 10);
        let effect = gesture.on_hold(350, true, true, false, false);
        assert!(matches!(effect, SpaceEffect::OpenHost { .. }));
        assert_eq!(gesture.on_up(360), SpaceEffect::None);
    }

    #[test]
    fn swipe_cancel_and_keyboard_dismiss_drop_the_utterance() {
        let mut gesture = SpaceGesture::default();
        let _ = gesture.on_down(0, false, 200);
        let SpaceEffect::Start { request_id } = gesture.on_hold(350, true, true, true, true) else {
            panic!("expected listening");
        };
        assert_eq!(gesture.on_swipe(170), SpaceEffect::None);
        assert!(!gesture.cancel_armed());
        assert_eq!(gesture.on_swipe(150), SpaceEffect::None);
        assert!(gesture.cancel_armed());
        assert_eq!(gesture.on_swipe(180), SpaceEffect::None);
        assert!(!gesture.cancel_armed());
        assert_eq!(gesture.on_swipe(150), SpaceEffect::None);
        assert_eq!(gesture.on_up(400), SpaceEffect::Cancel { request_id });
        assert_eq!(gesture.on_up(410), SpaceEffect::None);

        let _ = gesture.on_down(0, false, 200);
        let SpaceEffect::Start { request_id } = gesture.on_hold(350, true, true, true, true) else {
            panic!("expected listening");
        };
        assert_eq!(gesture.cancel(), SpaceEffect::Cancel { request_id });
        assert_eq!(gesture.on_up(400), SpaceEffect::None);
    }

    #[test]
    fn late_hold_timer_does_not_insert_space_after_350ms() {
        let mut gesture = SpaceGesture::default();
        let _ = gesture.on_down(0, false, 10);
        assert_eq!(gesture.on_up(350), SpaceEffect::None);
        assert_eq!(gesture.phase(), &SpacePhase::Idle);
    }

    #[test]
    fn busy_host_locks_a_second_hold_without_opening_the_app() {
        let mut gesture = SpaceGesture::default();
        let _ = gesture.on_down(0, false, 10);
        assert_eq!(
            gesture.on_hold(350, true, true, true, false),
            SpaceEffect::Busy
        );
        assert_eq!(gesture.on_up(360), SpaceEffect::None);
    }

    #[test]
    fn space_key_copy_tracks_idle_listening_and_cancel_in_both_languages() {
        let idle_zh = space_key_copy(true, false, false);
        assert_eq!(idle_zh.title, "空格 · 长按语音");
        assert_eq!(idle_zh.accessibility_label, "空格，长按说话");
        let idle_en = space_key_copy(false, false, false);
        assert_eq!(idle_en.title, "Space · Hold to speak");
        assert_eq!(idle_en.accessibility_label, "Space, hold to speak");

        let listen_zh = space_key_copy(true, true, false);
        assert_eq!(listen_zh.title, "松手结束 · 上滑取消");
        assert_eq!(listen_zh.accessibility_label, "松手结束 · 上滑取消");
        let listen_en = space_key_copy(false, true, false);
        assert_eq!(listen_en.title, "Release to finish · Slide up to cancel");
        assert_eq!(
            listen_en.accessibility_label,
            "Release to finish · Slide up to cancel"
        );

        let cancel_zh = space_key_copy(true, true, true);
        assert_eq!(cancel_zh.title, "松手取消");
        assert_eq!(cancel_zh.accessibility_label, "松手取消");
        let cancel_en = space_key_copy(false, true, true);
        assert_eq!(cancel_en.title, "Release to cancel");
        assert_eq!(cancel_en.accessibility_label, "Release to cancel");
    }
}
