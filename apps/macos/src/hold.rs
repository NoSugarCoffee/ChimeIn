use objc2_app_kit::{NSEvent, NSEventType};
use std::sync::OnceLock;

#[derive(Clone, Copy, PartialEq)]
pub struct HeldKey {
    generation: u64,
    code: u16,
    flags: usize,
    started: f64,
}

impl HeldKey {
    pub fn new(code: u16, flags: usize, started: f64, generation: u64) -> Self {
        Self {
            generation,
            code,
            flags,
            started,
        }
    }

    fn owns_repeat(
        self,
        active: Option<Self>,
        event: &NSEvent,
        down: impl FnOnce(u16) -> bool,
    ) -> bool {
        active == Some(self)
            && event.timestamp() > self.started
            && event.keyCode() == self.code
            && event.modifierFlags().0 == self.flags
            && down(self.code)
    }
}

pub fn guard_key_down(
    rejected: &OnceLock<&'static str>,
    captured: Option<HeldKey>,
    active: Option<HeldKey>,
    event: &NSEvent,
    down: impl FnOnce(u16) -> bool,
) {
    let repeat = event.r#type() == NSEventType::KeyDown && event.isARepeat();
    if repeat && captured.is_some_and(|key| key.owns_repeat(active, event, down)) {
        return;
    }
    let _ = rejected.set(if repeat { "other-repeat" } else { "key-down" });
}
