use super::*;
use crate::shortcut_ui::Action;
use chimein_core::settings::{Preferences, ShortcutBinding as Binding, ShortcutKind};
use chimein_macos::{
    hold::{guard_key_down, HeldKey},
    later,
};
use objc2_core_graphics::{
    CGEventFlags, CGEventSource as Source, CGEventSourceStateID as SourceId, CGEventType,
};
use std::time::Duration;

const SESSION: SourceId = SourceId::CombinedSessionState;
pub fn clicks() -> u32 {
    [
        CGEventType::LeftMouseDown,
        CGEventType::RightMouseDown,
        CGEventType::OtherMouseDown,
    ]
    .into_iter()
    .map(|event| Source::counter_for_event_type(SESSION, event))
    .fold(0, u32::wrapping_add)
}
fn activity() -> u32 {
    clicks().wrapping_add(Source::counter_for_event_type(
        SESSION,
        CGEventType::KeyDown,
    ))
}
pub struct Monitor(Retained<AnyObject>);
impl Monitor {
    pub fn global(
        mask: NSEventMask,
        f: impl Fn(MainThreadMarker, &NSEvent) + 'static,
    ) -> Option<Self> {
        let b = RcBlock::new(move |e: NonNull<NSEvent>| {
            boundary((), || {
                if let Some(m) = MainThreadMarker::new() {
                    f(m, unsafe { e.as_ref() })
                }
            })
        });
        NSEvent::addGlobalMonitorForEventsMatchingMask_handler(mask, &b).map(Self)
    }
    pub fn local(
        mask: NSEventMask,
        f: impl Fn(MainThreadMarker, &NSEvent) -> bool + 'static,
    ) -> Option<Self> {
        let b = RcBlock::new(move |e: NonNull<NSEvent>| {
            if boundary(false, || {
                MainThreadMarker::new().is_some_and(|m| f(m, unsafe { e.as_ref() }))
            }) {
                std::ptr::null_mut()
            } else {
                e.as_ptr()
            }
        });
        unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &b) }.map(Self)
    }
}
impl Drop for Monitor {
    fn drop(&mut self) {
        unsafe { NSEvent::removeMonitor(&self.0) }
    }
}

fn mask(flags: usize) -> u32 {
    ((flags >> 17) & 15) as u32 | (((flags >> 23) & 1) as u32) << 4
}
fn sides(key: u16) -> (usize, usize) {
    match key {
        56 => (2, 4),
        60 => (4, 2),
        59 => (1, 0x2000),
        62 => (0x2000, 1),
        58 => (32, 64),
        61 => (64, 32),
        55 => (8, 16),
        54 => (16, 8),
        _ => (0, 0),
    }
}
fn solo_down(b: &Binding, flags: usize) -> bool {
    let (bit, other) = sides(b.key_code);
    mask(flags) & b.modifier_mask == b.modifier_mask
        && (flags & (bit | other) == 0 || flags & (bit | other) == bit)
}
fn matches_down(b: &Binding, code: u16, flags: usize) -> bool {
    b.kind != ShortcutKind::SoloModifier
        && code == b.key_code
        && mask(flags) & 15 == b.modifier_mask & 15
}
fn physically_down(b: &Binding) -> bool {
    if b.key_code == 63 {
        Source::flags_state(SESSION).contains(CGEventFlags::MaskSecondaryFn)
    } else {
        Source::key_state(SESSION, b.key_code)
    }
}
fn solo(code: u16) -> Option<Binding> {
    let (modifier_mask, name) = match code {
        56 => return Some(Binding::left_shift()),
        60 => return Some(Binding::right_shift()),
        63 => return Some(Binding::fn_key()),
        58 | 61 => (4, "⌥ Option"),
        59 | 62 => (2, "⌃ Control"),
        55 | 54 => (8, "⌘ Command"),
        _ => return None,
    };
    let side = if matches!(code, 58 | 59 | 55) {
        "Left"
    } else {
        "Right"
    };
    Some(Binding {
        kind: ShortcutKind::SoloModifier,
        key_code: code,
        modifier_mask,
        side: Some(side.to_lowercase()),
        label: format!("{side} {name}"),
    })
}
fn capture_key(
    key_code: u16,
    flags: usize,
    characters: impl FnOnce() -> Option<String>,
) -> Option<Binding> {
    let modifier_mask = mask(flags) & 15;
    let function = Binding::function_number(key_code);
    if modifier_mask == 1 && function.is_none() {
        return None;
    }
    let kind = if modifier_mask != 0 {
        ShortcutKind::Chord
    } else if function.is_some() {
        ShortcutKind::FunctionKey
    } else {
        return None;
    };
    let mut parts: Vec<_> = [(2, "⌃"), (4, "⌥"), (1, "⇧"), (8, "⌘")]
        .into_iter()
        .filter(|(bit, _)| modifier_mask & bit != 0)
        .map(|(_, v)| v.to_owned())
        .collect();
    parts.push(if let Some(n) = function {
        format!("F{n}")
    } else if key_code == 49 {
        "Space".into()
    } else {
        characters()
            .map(|s| s.to_uppercase())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("Key{key_code}"))
    });
    Some(Binding {
        kind,
        key_code,
        modifier_mask,
        side: None,
        label: parts.join(" "),
    })
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
enum Phase {
    #[default]
    Idle,
    Waiting,
    Ignored,
    Listening,
}
#[derive(Default)]
struct Keys {
    hold: Option<Binding>,
    toggle: Option<Binding>,
    generation: u64,
    held: Option<HeldKey>,
    phase: Phase,
    toggle_pressed: Option<f64>,
}
#[derive(PartialEq, Debug)]
enum Trigger {
    Arm,
    Start,
    Stop,
    Toggle,
}
impl Keys {
    fn clear(&mut self) {
        self.held = None;
        self.phase = Phase::Idle;
        self.toggle_pressed = None;
        self.generation = self.generation.wrapping_add(1)
    }
    fn release(&mut self) -> Option<Trigger> {
        let active = self.phase == Phase::Listening;
        self.clear();
        active.then_some(Trigger::Stop)
    }
    fn arm(&mut self, observed: bool, down: bool, unchanged: bool) -> bool {
        if self.phase != Phase::Waiting {
            return false;
        }
        if observed && !down {
            self.clear();
            return false;
        }
        self.phase = if unchanged {
            Phase::Listening
        } else {
            Phase::Ignored
        };
        unchanged
    }
    fn observe(&mut self, e: &NSEvent) -> Option<Trigger> {
        let ty = e.r#type();
        self.event(
            ty,
            e.keyCode(),
            e.modifierFlags().0,
            ty == NSEventType::KeyDown && e.isARepeat(),
            e.timestamp(),
        )
    }
    fn event(
        &mut self,
        ty: NSEventType,
        code: u16,
        flags: usize,
        repeat: bool,
        time: f64,
    ) -> Option<Trigger> {
        if ty == NSEventType::FlagsChanged {
            self.held = None;
        }
        if self.toggle_pressed.is_some()
            && (ty != NSEventType::FlagsChanged
                || self.toggle.as_ref().is_none_or(|b| code != b.key_code))
        {
            self.toggle_pressed = None;
        }
        if repeat {
            return None;
        }
        if let Some(b) = &self.hold {
            if b.kind == ShortcutKind::SoloModifier && ty == NSEventType::FlagsChanged {
                if self.phase == Phase::Waiting
                    && (code != b.key_code || mask(flags) & !b.modifier_mask != 0)
                {
                    self.phase = Phase::Ignored
                }
                if code == b.key_code {
                    if !solo_down(b, flags) {
                        return self.release();
                    }
                    if self.phase == Phase::Idle {
                        if mask(flags) == b.modifier_mask {
                            self.phase = Phase::Waiting;
                            return Some(Trigger::Arm);
                        }
                        self.phase = Phase::Ignored
                    }
                }
            } else if b.kind != ShortcutKind::SoloModifier {
                if ty == NSEventType::KeyDown
                    && self.phase == Phase::Idle
                    && matches_down(b, code, flags)
                {
                    self.phase = Phase::Listening;
                    self.held = Some(HeldKey::new(code, flags, time, self.generation));
                    return Some(Trigger::Start);
                }
                if ty == NSEventType::KeyUp && b.key_code == code {
                    return self.release();
                }
            }
        }
        if let Some(b) = &self.toggle {
            if b.kind == ShortcutKind::SoloModifier
                && ty == NSEventType::FlagsChanged
                && code == b.key_code
            {
                if solo_down(b, flags) && mask(flags) == b.modifier_mask {
                    self.toggle_pressed = Some(time)
                } else if let Some(pressed) = self.toggle_pressed.take() {
                    timing!("toggle_press event_us={:.0}", pressed * 1e6);
                    return Some(Trigger::Toggle);
                }
            }
            if ty == NSEventType::KeyDown && matches_down(b, code, flags) {
                return Some(Trigger::Toggle);
            }
        }
        None
    }
}
thread_local! {
    static KEYS:RefCell<Keys>=RefCell::new(Keys::default());
    static RECORDER: RefCell<Option<Recorder>> = const { RefCell::new(None) };
    static MONITORS:RefCell<Vec<Monitor>>=const{RefCell::new(Vec::new())};
}
pub fn label(zh: bool) -> String {
    KEYS.with_borrow(|k| {
        k.hold
            .as_ref()
            .or(k.toggle.as_ref())
            .map(|b| b.label.clone())
            .unwrap_or_else(|| {
                pick(zh, "按钮或已设置的快捷键", "the button or your shortcut").into()
            })
    })
}
pub fn reset() {
    KEYS.with_borrow_mut(Keys::clear)
}
fn watch_release(generation: u64) {
    later(Duration::from_millis(80), move |_| {
        let action = KEYS.with_borrow_mut(|k| {
            if generation != k.generation || k.phase != Phase::Listening {
                return None;
            }
            if k.hold.as_ref().is_some_and(physically_down) {
                Some(false)
            } else {
                k.release();
                Some(true)
            }
        });
        match action {
            Some(true) => emit(Key::Released),
            Some(false) => watch_release(generation),
            None => {}
        }
    })
}
pub(super) fn guard_input(
    rejected: &std::sync::OnceLock<&'static str>,
    held: Option<HeldKey>,
    e: &NSEvent,
) {
    let active = KEYS.with(|keys| keys.try_borrow().ok().and_then(|keys| keys.held));
    guard_key_down(rejected, held, active, e, |code| {
        Source::key_state(SESSION, code)
            && mask(Source::flags_state(SESSION).0 as usize) & 15 == mask(e.modifierFlags().0) & 15
    });
}
fn trigger(m: MainThreadMarker, toggle: bool, watch: bool) {
    let held = if toggle {
        None
    } else {
        KEYS.with_borrow(|k| k.held)
    };
    timing!("shortcut_recognized toggle={toggle}");
    match delivery::snapshot(m, held) {
        Ok(token) => {
            timing!("target_snapshot token={token}");
            send(if toggle {
                Message::HandsFreeToggle(token)
            } else {
                Message::HoldPress(token)
            });
            if watch {
                watch_release(KEYS.with_borrow(|k| k.generation))
            }
        }
        Err(e) => {
            if !toggle {
                KEYS.with_borrow_mut(|k| {
                    k.held = None;
                    k.phase = Phase::Ignored;
                })
            }
            emit(e)
        }
    }
}
fn handle(m: MainThreadMarker, e: &NSEvent) -> bool {
    if RECORDER.with_borrow(Option::is_some) {
        return false;
    }
    let ty = e.r#type();
    if ty == NSEventType::KeyDown && e.keyCode() == 53 {
        emit(Key::Cancel);
        return true;
    }
    let action = KEYS.with_borrow_mut(|k| k.observe(e));
    match action {
        Some(Trigger::Arm) => {
            let pressed = e.timestamp();
            let baseline = activity();
            let (id, observed) =
                KEYS.with_borrow(|k| (k.generation, k.hold.as_ref().is_some_and(physically_down)));
            later(Duration::from_millis(250), move |m| {
                let down = KEYS.with_borrow(|k| k.hold.as_ref().is_some_and(physically_down));
                if KEYS.with_borrow_mut(|k| {
                    id == k.generation && k.arm(observed, down, activity() == baseline)
                }) {
                    timing!("hold_press event_us={:.0}", pressed * 1e6);
                    trigger(m, false, down)
                }
            })
        }
        Some(Trigger::Start) => {
            timing!("hold_press event_us={:.0}", e.timestamp() * 1e6);
            trigger(m, false, true)
        }
        Some(Trigger::Stop) => emit(Key::Released),
        Some(Trigger::Toggle) => {
            timing!("toggle_event event_us={:.0}", e.timestamp() * 1e6);
            trigger(m, true, false)
        }
        None => {}
    }
    false
}
fn event_mask() -> NSEventMask {
    NSEventMask::FlagsChanged | NSEventMask::KeyDown | NSEventMask::KeyUp
}
pub fn install(_: MainThreadMarker) {
    if !demo() {
        escape::install()
    }
}
fn demo() -> bool {
    std::env::args().any(|a| a == "--showcase" || a == "--inline-demo")
}
pub fn listen_escape(active: bool) {
    if !demo() {
        escape::listen(active)
    }
}
pub fn apply(prefs: &Preferences) {
    let hold = prefs.hold_shortcut.clone();
    let toggle = prefs.hands_free_shortcut.clone();
    on_main(move |_| {
        let enabled = hold.is_some() || toggle.is_some();
        KEYS.with_borrow_mut(|k| {
            k.clear();
            k.hold = hold;
            k.toggle = toggle;
        });
        MONITORS.take();
        let mut monitors = Vec::new();
        let live = !demo();
        if live && enabled {
            monitors.extend(Monitor::global(event_mask(), |m, e| {
                handle(m, e);
            }));
        }
        let clicks =
            NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown | NSEventMask::OtherMouseDown;
        monitors.extend(Monitor::local(event_mask() | clicks, move |m, e| {
            if matches!(
                e.r#type(),
                NSEventType::LeftMouseDown
                    | NSEventType::RightMouseDown
                    | NSEventType::OtherMouseDown
            ) {
                blur();
                return false;
            }
            if RECORDER.with_borrow(Option::is_some) {
                return capture(e);
            }
            live && handle(m, e)
        }));
        MONITORS.set(monitors);
    })
}

#[derive(Default)]
struct Recorder {
    candidate: Option<Binding>,
    key: Option<u16>,
    started: bool,
    invalid: bool,
}

impl Recorder {
    fn event(
        &mut self,
        ty: NSEventType,
        code: u16,
        flags: usize,
        repeat: bool,
        characters: impl FnOnce() -> Option<String>,
    ) -> Option<Action> {
        if repeat {
            return None;
        }
        let mods = mask(flags);
        if ty == NSEventType::KeyDown {
            if code == 53 || (code == 48 && mods & !1 == 0) {
                return Some(Action::Cancel);
            }
            self.started = true;
            if self.key.is_some()
                || self
                    .candidate
                    .as_ref()
                    .is_some_and(|b| b.kind != ShortcutKind::SoloModifier)
            {
                self.invalid = true;
            }
            self.key = Some(code);
            self.candidate = capture_key(code, flags, characters);
            self.invalid |= self.candidate.is_none();
        } else if ty == NSEventType::KeyUp {
            if self.key != Some(code) {
                return None;
            }
            self.key = None;
        } else if ty == NSEventType::FlagsChanged {
            let b = solo(code)?;
            if solo_down(&b, flags) {
                if !self.started && mods == b.modifier_mask {
                    self.candidate = Some(b);
                } else if self.key.is_none() {
                    self.candidate = None;
                }
                self.started = true;
            }
        }
        if self.started
            && self.key.is_none()
            && mods & 15 == 0
            && !(ty == NSEventType::FlagsChanged && mods & 16 != 0)
        {
            let result = if self.invalid {
                None
            } else {
                self.candidate.take()
            };
            return Some(Action::Release(result));
        }
        self.candidate
            .as_ref()
            .map(|b| Action::Preview(b.label.clone()))
    }
}

fn capture(e: &NSEvent) -> bool {
    let ty = e.r#type();
    let code = e.keyCode();
    let flags = e.modifierFlags().0;
    let action = RECORDER.with_borrow_mut(|recorder| {
        recorder.as_mut()?.event(
            ty,
            code,
            flags,
            ty == NSEventType::KeyDown && e.isARepeat(),
            || e.charactersIgnoringModifiers().map(|s| s.to_string()),
        )
    });
    if let Some(action) = action {
        if !matches!(action, Action::Preview(_)) {
            RECORDER.take();
        }
        send(Message::Shortcut(action));
    }
    !(ty == NSEventType::KeyDown && code == 48 && mask(flags) & !1 == 0)
}

pub fn blur() {
    if RECORDER.take().is_some() {
        send(Message::Shortcut(Action::Cancel));
    }
}

pub fn record() {
    on_main(|m| {
        if !demo() && NSApplication::sharedApplication(m).keyWindow().is_none() {
            send(Message::Shortcut(Action::Cancel));
            return;
        }
        reset();
        RECORDER.set(Some(Recorder::default()));
    })
}

pub fn cancel_recording() {
    on_main(|_| {
        RECORDER.take();
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn right_shift_hold_and_release_have_no_repeat_exemption() {
        let mut keys = Keys {
            hold: Some(Binding::right_shift()),
            ..Default::default()
        };
        let flags = (1 << 17) | 4;
        for start in [1.0, 3601.0] {
            assert_eq!(
                keys.event(NSEventType::FlagsChanged, 60, flags, false, start),
                Some(Trigger::Arm)
            );
            assert!(keys.arm(true, true, true));
            assert!(keys.held.is_none());
            assert_eq!(
                keys.event(NSEventType::FlagsChanged, 60, 0, false, start + 8.0),
                Some(Trigger::Stop)
            );
            assert!(keys.held.is_none());
        }
    }

    #[test]
    fn tap_activity_and_missing_release() {
        let mut keys = Keys {
            hold: Some(Binding::fn_key()),
            ..Default::default()
        };
        let press =
            |keys: &mut Keys| keys.event(NSEventType::FlagsChanged, 63, 1 << 23, false, 1.0);
        let release = |keys: &mut Keys| keys.event(NSEventType::FlagsChanged, 63, 0, false, 1.5);
        assert_eq!(press(&mut keys), Some(Trigger::Arm));
        assert_eq!(release(&mut keys), None);
        assert!(!keys.arm(true, false, true));
        press(&mut keys);
        assert!(!keys.arm(true, true, false));
        assert_eq!(release(&mut keys), None);
        press(&mut keys);
        assert!(keys.arm(true, true, true));
        assert!(keys.held.is_none());
        assert_eq!(release(&mut keys), Some(Trigger::Stop));
        press(&mut keys);
        assert!(keys.arm(true, true, true));
        assert_eq!(keys.release(), Some(Trigger::Stop));
        assert_eq!(release(&mut keys), None);
        assert!(solo_down(&Binding::left_shift(), (1 << 17) | 2));
        assert!(!solo_down(&Binding::left_shift(), (1 << 17) | 4));
        assert!(solo_down(&Binding::right_shift(), (1 << 17) | 4));
        assert!(!solo_down(&Binding::right_shift(), (1 << 17) | 2));
    }
    #[test]
    fn hold_identity_ends_on_release_reset_or_modifier_change() {
        let mut k = Keys {
            hold: Some(Binding {
                key_code: 38,
                kind: ShortcutKind::Chord,
                modifier_mask: 14,
                side: None,
                label: String::new(),
            }),
            ..Default::default()
        };
        let flags = 14 << 17;
        let press = |k: &mut Keys| k.event(NSEventType::KeyDown, 38, flags, false, 1.0);
        assert_eq!(press(&mut k), Some(Trigger::Start));
        let first = k.held.unwrap();
        assert_eq!(k.event(NSEventType::KeyDown, 38, flags, true, 2.0), None);
        assert!(k.held == Some(first));
        assert_eq!(
            k.event(NSEventType::KeyUp, 38, flags, false, 3.0),
            Some(Trigger::Stop)
        );
        assert!(k.held.is_none());
        assert_eq!(press(&mut k), Some(Trigger::Start));
        assert!(k.held.unwrap() != first);
        for mods in [0, flags] {
            assert_eq!(
                k.event(NSEventType::FlagsChanged, 55, mods, false, 2.0),
                None
            );
            assert!(k.held.is_none());
        }
        assert_eq!(
            k.event(NSEventType::KeyUp, 38, 0, false, 3.0),
            Some(Trigger::Stop)
        );
        assert_eq!(press(&mut k), Some(Trigger::Start));
        k.clear();
        assert!(k.held.is_none());
        assert_eq!(press(&mut k), Some(Trigger::Start));
        assert_eq!(k.release(), Some(Trigger::Stop));
        assert!(k.held.is_none());
    }
    #[test]
    fn toggle_once_per_press_and_validate() {
        let b = Binding {
            key_code: 2,
            kind: ShortcutKind::Chord,
            modifier_mask: 4,
            side: None,
            label: "⌥ D".into(),
        };
        let mut k = Keys {
            toggle: Some(b.clone()),
            ..Default::default()
        };
        for repeat in [false, true, false] {
            assert_eq!(
                k.event(NSEventType::KeyDown, 2, 1 << 19, repeat, 1.0),
                (!repeat).then_some(Trigger::Toggle)
            )
        }
        assert!(k.held.is_none());
        assert!(b.validate_with(Some(&Binding::left_shift())).is_ok());
        assert!(b.validate_with(Some(&b)).is_err());
        for code in [53, 12] {
            assert!(Binding {
                key_code: code,
                modifier_mask: 8,
                ..b.clone()
            }
            .validate()
            .is_err())
        }
    }

    fn input(r: &mut Recorder, ty: NSEventType, code: u16, flags: usize) -> Option<Action> {
        r.event(ty, code, flags, false, || Some("d".into()))
    }

    #[test]
    fn solo_capture_requires_release_and_preserves_the_side() {
        for code in [54, 55, 56, 60, 58, 61, 59, 62, 63] {
            let binding = solo(code).unwrap();
            let flags = if code == 63 {
                1 << 23
            } else {
                (binding.modifier_mask as usize) << 17 | sides(code).0
            };
            let mut r = Recorder::default();
            assert!(
                matches!(input(&mut r, NSEventType::FlagsChanged, code, flags), Some(Action::Preview(label)) if label == binding.label)
            );
            assert!(
                matches!(input(&mut r, NSEventType::FlagsChanged, code, 0), Some(Action::Release(Some(b))) if b == binding)
            );
        }
    }

    #[test]
    fn chord_waits_for_both_releases_in_either_order() {
        let option = 1 << 19;
        for modifier_first in [true, false] {
            let mut r = Recorder::default();
            input(&mut r, NSEventType::FlagsChanged, 58, option);
            assert!(
                matches!(input(&mut r, NSEventType::KeyDown, 2, option), Some(Action::Preview(label)) if label == "⌥ D")
            );
            assert!(r
                .event(NSEventType::KeyDown, 2, option, true, || unreachable!())
                .is_none());
            let result = if modifier_first {
                assert!(matches!(
                    input(&mut r, NSEventType::FlagsChanged, 58, 0),
                    Some(Action::Preview(_))
                ));
                input(&mut r, NSEventType::KeyUp, 2, 0)
            } else {
                assert!(matches!(
                    input(&mut r, NSEventType::KeyUp, 2, option),
                    Some(Action::Preview(_))
                ));
                input(&mut r, NSEventType::FlagsChanged, 58, 0)
            };
            assert!(
                matches!(result, Some(Action::Release(Some(b))) if b.key_code == 2 && b.modifier_mask == 4)
            );
        }
    }

    #[test]
    fn function_repeat_typing_and_cancellation() {
        let mut r = Recorder::default();
        let flags = 1 << 23;
        assert!(
            matches!(input(&mut r, NSEventType::KeyDown, 97, flags), Some(Action::Preview(label)) if label == "F6")
        );
        assert!(r
            .event(NSEventType::KeyDown, 97, flags, true, || unreachable!())
            .is_none());
        assert!(
            matches!(input(&mut r, NSEventType::KeyUp, 97, flags), Some(Action::Release(Some(b))) if b.kind == ShortcutKind::FunctionKey)
        );
        for flags in [0, 1 << 17] {
            let mut r = Recorder::default();
            input(&mut r, NSEventType::KeyDown, 2, flags);
            assert!(matches!(
                input(&mut r, NSEventType::KeyUp, 2, 0),
                Some(Action::Release(None))
            ));
        }
        for code in [48, 53] {
            let mut r = Recorder::default();
            input(&mut r, NSEventType::FlagsChanged, 56, 1 << 17);
            assert!(matches!(
                input(&mut r, NSEventType::KeyDown, code, 1 << 17),
                Some(Action::Cancel)
            ));
        }
    }

    #[test]
    fn solo_toggle_ignores_typing_and_other_modifiers() {
        let mut k = Keys {
            toggle: Some(Binding::left_shift()),
            ..Default::default()
        };
        let shift = 1 << 17;
        for (ty, code, flags, repeat) in [
            (NSEventType::KeyDown, 2, shift, false),
            (NSEventType::KeyDown, 2, shift, true),
            (NSEventType::FlagsChanged, 58, shift | (1 << 19), false),
        ] {
            assert_eq!(
                k.event(NSEventType::FlagsChanged, 56, shift, false, 1.),
                None
            );
            assert_eq!(k.event(ty, code, flags, repeat, 2.), None);
            assert_eq!(k.event(NSEventType::FlagsChanged, 56, 0, false, 3.), None);
        }
        k.event(NSEventType::FlagsChanged, 56, shift, false, 4.);
        assert_eq!(
            k.event(NSEventType::FlagsChanged, 56, 0, false, 5.),
            Some(Trigger::Toggle)
        );
    }

    #[test]
    fn recorded_hold_starts_once_and_keeps_its_identity_during_repeat() {
        for (code, flags) in [(97, 1 << 23), (2, 1 << 19)] {
            let mut r = Recorder::default();
            input(&mut r, NSEventType::KeyDown, code, flags);
            let Some(Action::Release(Some(binding))) = input(&mut r, NSEventType::KeyUp, code, 0)
            else {
                panic!("expected a binding")
            };
            let mut k = Keys {
                hold: Some(binding),
                ..Default::default()
            };
            assert_eq!(
                k.event(NSEventType::KeyDown, code, flags, false, 1.),
                Some(Trigger::Start)
            );
            let held = k.held.unwrap();
            for i in 2..14 {
                assert_eq!(
                    k.event(NSEventType::KeyDown, code, flags, true, i as f64),
                    None
                );
                assert!(k.held == Some(held));
            }
            assert_eq!(
                k.event(NSEventType::KeyUp, code, flags, false, 14.),
                Some(Trigger::Stop)
            );
            assert!(k.held.is_none());
        }
    }
}
