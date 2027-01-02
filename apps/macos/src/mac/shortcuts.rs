use super::*;
use crate::shortcut_ui::Action;
use chimein_core::{
    i18n::Locale,
    settings::{
        Preferences, ShortcutBinding as Binding, ShortcutKind, ShortcutValidationError,
        MOD_ALL_MASK, MOD_SHIFT, MOD_STANDARD_MASK,
    },
};
use chimein_macos::{
    hold::{guard_key_down, HeldKey},
    later,
};
use objc2_core_foundation::{
    kCFRunLoopCommonModes, CFMachPort, CFRetained, CFRunLoop, CFRunLoopSource,
};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventMask, CGEventSource as Source,
    CGEventSourceStateID as SourceId, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement,
    CGEventTapProxy, CGEventType,
};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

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

pub fn key_downs() -> u32 {
    Source::counter_for_event_type(SESSION, CGEventType::KeyDown)
}

fn activity() -> u32 {
    clicks().wrapping_add(key_downs())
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

/// Active `CGEventTap` attached to the main `CFRunLoop` so triggered non-modifier
/// shortcut events and their key-repeats can be suppressed globally before reaching
/// the focused application.
struct EventTap {
    port: CFRetained<CFMachPort>,
    source: CFRetained<CFRunLoopSource>,
}

impl EventTap {
    fn new() -> Option<Self> {
        let event_mask: CGEventMask = (1u64 << CGEventType::KeyDown.0)
            | (1u64 << CGEventType::KeyUp.0)
            | (1u64 << CGEventType::FlagsChanged.0);
        let port = unsafe {
            CGEvent::tap_create(
                CGEventTapLocation::SessionEventTap,
                CGEventTapPlacement::HeadInsertEventTap,
                CGEventTapOptions::Default,
                event_mask,
                Some(tap_callback),
                std::ptr::null_mut(),
            )
        }?;
        let source = CFMachPort::new_run_loop_source(None, Some(&port), 0)?;
        let run_loop = CFRunLoop::main()?;
        unsafe {
            run_loop.add_source(Some(&source), kCFRunLoopCommonModes);
        }
        CGEvent::tap_enable(&port, true);
        Some(Self { port, source })
    }
}

impl Drop for EventTap {
    fn drop(&mut self) {
        CGEvent::tap_enable(&self.port, false);
        if let Some(run_loop) = CFRunLoop::main() {
            unsafe {
                run_loop.remove_source(Some(&self.source), kCFRunLoopCommonModes);
            }
        }
        self.port.invalidate();
    }
}

unsafe extern "C-unwind" fn tap_callback(
    _proxy: CGEventTapProxy,
    ty: CGEventType,
    event: NonNull<CGEvent>,
    _user_info: *mut std::ffi::c_void,
) -> *mut CGEvent {
    boundary(event.as_ptr(), || {
        if ty == CGEventType::TapDisabledByTimeout || ty == CGEventType::TapDisabledByUserInput {
            TAP.with_borrow(|tap| {
                if let Some(tap) = tap {
                    CGEvent::tap_enable(&tap.port, true);
                }
            });
            recover_after_interrupt();
            return event.as_ptr();
        }
        if RECORDER.with_borrow(Option::is_some) {
            return event.as_ptr();
        }
        let Some(m) = MainThreadMarker::new() else {
            return event.as_ptr();
        };
        let ev = unsafe { event.as_ref() };
        let ns_ty = match ty {
            CGEventType::KeyDown => NSEventType::KeyDown,
            CGEventType::KeyUp => NSEventType::KeyUp,
            CGEventType::FlagsChanged => NSEventType::FlagsChanged,
            _ => return event.as_ptr(),
        };
        let code =
            CGEvent::integer_value_field(Some(ev), CGEventField::KeyboardEventKeycode) as u16;
        let flags = CGEvent::flags(Some(ev)).0 as usize;
        let repeat = ty == CGEventType::KeyDown
            && CGEvent::integer_value_field(Some(ev), CGEventField::KeyboardEventAutorepeat) != 0;
        let time = CGEvent::timestamp(Some(ev)) as f64 / 1e9;
        if handle_raw(m, ns_ty, code, flags, repeat, time) {
            std::ptr::null_mut()
        } else {
            event.as_ptr()
        }
    })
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
    match b.kind {
        ShortcutKind::FunctionKey => code == b.key_code && (mask(flags) & MOD_STANDARD_MASK) == 0,
        ShortcutKind::Chord => {
            let relevant = if Binding::is_fn_implicit_key(code) {
                MOD_STANDARD_MASK
            } else {
                MOD_ALL_MASK
            };
            code == b.key_code && (mask(flags) & relevant) == b.effective_chord_mask()
        }
        ShortcutKind::SoloModifier | ShortcutKind::ModifierCombo => false,
    }
}

fn physically_down(b: &Binding) -> bool {
    match b.kind {
        ShortcutKind::SoloModifier => {
            if b.key_code == 63 {
                Source::flags_state(SESSION).contains(CGEventFlags::MaskSecondaryFn)
            } else {
                Source::key_state(SESSION, b.key_code)
            }
        }
        ShortcutKind::ModifierCombo => {
            let live = mask(Source::flags_state(SESSION).0 as usize);
            (live & b.modifier_mask) == b.modifier_mask
        }
        ShortcutKind::FunctionKey => Source::key_state(SESSION, b.key_code),
        ShortcutKind::Chord => {
            let required = b.effective_chord_mask();
            let live = mask(Source::flags_state(SESSION).0 as usize);
            Source::key_state(SESSION, b.key_code) && (live & required) == required
        }
    }
}

fn capture_key(
    key_code: u16,
    flags: usize,
    characters: impl FnOnce() -> Option<String>,
) -> Result<Binding, ShortcutValidationError> {
    let raw_mods = mask(flags);
    if Binding::is_fn_implicit_key(key_code) {
        let mods = raw_mods & MOD_STANDARD_MASK;
        if mods == 0 {
            Binding::function_key(key_code)
        } else {
            Binding::chord(key_code, mods, None)
        }
    } else {
        let mods = raw_mods & MOD_ALL_MASK;
        if mods == 0 {
            if matches!(key_code, 36 | 76 | 53 | 57) {
                Err(ShortcutValidationError::Reserved)
            } else {
                Err(ShortcutValidationError::UnsafeKey)
            }
        } else {
            let ch = characters();
            Binding::chord(key_code, mods, ch.as_deref())
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
enum Phase {
    #[default]
    Idle,
    Waiting,
    Ignored,
    Listening,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Trigger {
    Arm,
    Start,
    Stop,
    Toggle,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
struct Outcome {
    trigger: Option<Trigger>,
    suppress: bool,
}

#[derive(Default)]
struct Keys {
    hold: Option<Binding>,
    toggle: Option<Binding>,
    generation: u64,
    held: Option<HeldKey>,
    phase: Phase,
    toggle_pressed: Option<f64>,
    toggle_combo_latched: bool,
    /// Non-modifier keycode whose `KeyDown` was swallowed so autorepeats and `KeyUp`
    /// are also swallowed without leaking characters or orphan key-ups into editors.
    swallowed_key: Option<u16>,
}

impl Keys {
    fn clear(&mut self) {
        self.held = None;
        self.phase = Phase::Idle;
        self.toggle_pressed = None;
        self.toggle_combo_latched = false;
        self.generation = self.generation.wrapping_add(1);
    }

    fn clear_all(&mut self) {
        self.clear();
        self.swallowed_key = None;
    }

    fn release(&mut self) -> Option<Trigger> {
        let active = self.phase == Phase::Listening;
        self.clear();
        active.then_some(Trigger::Stop)
    }

    fn cancel_on_escape(&mut self, session_active: bool) -> bool {
        if session_active || self.phase != Phase::Idle {
            self.clear();
            true
        } else {
            false
        }
    }

    /// Stops and clears any active hold, waiting arming state, or toggle latch when
    /// the foreground application changes so recording never continues across app switches.
    fn sync_after_focus_change(&mut self, swallowed_down: bool) -> Option<Trigger> {
        if !swallowed_down {
            self.swallowed_key = None;
        }
        self.toggle_pressed = None;
        self.toggle_combo_latched = false;
        match self.phase {
            Phase::Listening => self.release(),
            Phase::Waiting | Phase::Ignored => {
                self.clear();
                None
            }
            Phase::Idle => None,
        }
    }

    /// Reconciles key state after the OS temporarily disables the event tap.
    fn sync_after_tap_disabled(
        &mut self,
        hold_down: bool,
        swallowed_down: bool,
    ) -> Option<Trigger> {
        if !swallowed_down {
            self.swallowed_key = None;
        }
        self.toggle_pressed = None;
        self.toggle_combo_latched = false;
        match self.phase {
            Phase::Waiting | Phase::Ignored => {
                self.clear();
                None
            }
            Phase::Listening if !hold_down => self.release(),
            _ => None,
        }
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

    fn event(
        &mut self,
        ty: NSEventType,
        code: u16,
        flags: usize,
        repeat: bool,
        time: f64,
    ) -> Outcome {
        if ty == NSEventType::KeyDown && !repeat && self.swallowed_key == Some(code) {
            // A fresh non-repeat press replaces any previously tracked swallow state.
            self.swallowed_key = None;
        }

        if ty == NSEventType::FlagsChanged {
            self.held = None;
        }
        if self.toggle_pressed.is_some()
            && (ty != NSEventType::FlagsChanged
                || self.toggle.as_ref().is_none_or(|b| code != b.key_code))
        {
            self.toggle_pressed = None;
        }
        if self.phase == Phase::Waiting && ty == NSEventType::KeyDown {
            self.phase = Phase::Ignored;
        }

        if ty == NSEventType::KeyDown && repeat {
            let suppress = self.swallowed_key == Some(code)
                || self
                    .hold
                    .as_ref()
                    .is_some_and(|b| matches_down(b, code, flags))
                || self
                    .toggle
                    .as_ref()
                    .is_some_and(|b| matches_down(b, code, flags));
            return Outcome {
                trigger: None,
                suppress,
            };
        }

        if ty == NSEventType::FlagsChanged {
            if let Some(b) = &self.toggle {
                if b.kind == ShortcutKind::ModifierCombo
                    && (mask(flags) & b.modifier_mask) != b.modifier_mask
                {
                    self.toggle_combo_latched = false;
                }
            }
        }

        if let Some(b) = self.hold.clone() {
            match b.kind {
                ShortcutKind::SoloModifier => {
                    if ty == NSEventType::FlagsChanged {
                        if self.phase == Phase::Waiting
                            && (code != b.key_code || mask(flags) & !b.modifier_mask != 0)
                        {
                            self.phase = Phase::Ignored;
                        }
                        if code == b.key_code {
                            if !solo_down(&b, flags) {
                                return Outcome {
                                    trigger: self.release(),
                                    suppress: false,
                                };
                            }
                            if self.phase == Phase::Idle {
                                if mask(flags) == b.modifier_mask {
                                    self.phase = Phase::Waiting;
                                    return Outcome {
                                        trigger: Some(Trigger::Arm),
                                        suppress: false,
                                    };
                                }
                                self.phase = Phase::Ignored;
                            }
                        } else if mask(flags) == 0 {
                            if self.phase == Phase::Listening {
                                return Outcome {
                                    trigger: self.release(),
                                    suppress: false,
                                };
                            }
                            if self.phase != Phase::Idle {
                                self.clear();
                            }
                        }
                    }
                }
                ShortcutKind::ModifierCombo => {
                    if ty == NSEventType::FlagsChanged {
                        let cur = mask(flags);
                        let required = b.modifier_mask & MOD_ALL_MASK;
                        let all_held = (cur & required) == required;
                        match self.phase {
                            Phase::Idle if cur == required => {
                                self.phase = Phase::Listening;
                                return Outcome {
                                    trigger: Some(Trigger::Start),
                                    suppress: false,
                                };
                            }
                            Phase::Listening if !all_held => {
                                return Outcome {
                                    trigger: self.release(),
                                    suppress: false,
                                };
                            }
                            Phase::Ignored if !all_held => {
                                self.clear();
                            }
                            _ => {}
                        }
                    }
                }
                ShortcutKind::Chord | ShortcutKind::FunctionKey => {
                    if ty == NSEventType::KeyDown
                        && self.phase == Phase::Idle
                        && matches_down(&b, code, flags)
                    {
                        self.phase = Phase::Listening;
                        self.held = Some(HeldKey::new(code, flags, time, self.generation));
                        self.swallowed_key = Some(code);
                        return Outcome {
                            trigger: Some(Trigger::Start),
                            suppress: true,
                        };
                    }
                    if ty == NSEventType::KeyUp && b.key_code == code {
                        let was_swallowed = self.swallowed_key == Some(code);
                        if was_swallowed {
                            self.swallowed_key = None;
                        }
                        let trigger = self.release();
                        return Outcome {
                            trigger,
                            suppress: was_swallowed || trigger.is_some(),
                        };
                    }
                    if ty == NSEventType::FlagsChanged && b.kind == ShortcutKind::Chord {
                        let required = b.effective_chord_mask();
                        let mods_held = (mask(flags) & required) == required;
                        if self.phase == Phase::Listening && !mods_held {
                            return Outcome {
                                trigger: self.release(),
                                suppress: false,
                            };
                        }
                        if self.phase == Phase::Ignored && !mods_held {
                            self.clear();
                        }
                    }
                }
            }
        }

        if let Some(b) = self.toggle.clone() {
            match b.kind {
                ShortcutKind::SoloModifier => {
                    if ty == NSEventType::FlagsChanged && code == b.key_code {
                        if solo_down(&b, flags) && mask(flags) == b.modifier_mask {
                            self.toggle_pressed = Some(time);
                        } else if let Some(pressed) = self.toggle_pressed.take() {
                            timing!("toggle_press event_us={:.0}", pressed * 1e6);
                            return Outcome {
                                trigger: Some(Trigger::Toggle),
                                suppress: false,
                            };
                        }
                    }
                }
                ShortcutKind::ModifierCombo => {
                    if ty == NSEventType::FlagsChanged {
                        let cur = mask(flags);
                        let required = b.modifier_mask & MOD_ALL_MASK;
                        if !self.toggle_combo_latched && cur == required {
                            self.toggle_combo_latched = true;
                            return Outcome {
                                trigger: Some(Trigger::Toggle),
                                suppress: false,
                            };
                        }
                    }
                }
                ShortcutKind::Chord | ShortcutKind::FunctionKey => {
                    if ty == NSEventType::KeyDown && matches_down(&b, code, flags) {
                        self.swallowed_key = Some(code);
                        return Outcome {
                            trigger: Some(Trigger::Toggle),
                            suppress: true,
                        };
                    }
                    if ty == NSEventType::KeyUp && self.swallowed_key == Some(code) {
                        self.swallowed_key = None;
                        return Outcome {
                            trigger: None,
                            suppress: true,
                        };
                    }
                }
            }
        }

        if ty == NSEventType::KeyUp && self.swallowed_key == Some(code) {
            self.swallowed_key = None;
            return Outcome {
                trigger: None,
                suppress: true,
            };
        }

        Outcome::default()
    }
}

static SESSION_ACTIVE: AtomicBool = AtomicBool::new(false);
static TAP_ACTIVE: AtomicBool = AtomicBool::new(false);

thread_local! {
    static KEYS: RefCell<Keys> = RefCell::new(Keys::default());
    static RECORDER: RefCell<Option<Recorder>> = const { RefCell::new(None) };
    static MONITORS: RefCell<Vec<Monitor>> = const { RefCell::new(Vec::new()) };
    static TAP: RefCell<Option<EventTap>> = const { RefCell::new(None) };
}

pub fn label(zh: bool) -> String {
    let locale = if zh { Locale::ZhHans } else { Locale::En };
    KEYS.with_borrow(|k| {
        k.hold
            .as_ref()
            .or(k.toggle.as_ref())
            .map(|b| b.display_label(locale))
            .unwrap_or_else(|| {
                pick(zh, "按钮或已设置的快捷键", "the button or your shortcut").into()
            })
    })
}

pub fn reset() {
    KEYS.with_borrow_mut(Keys::clear);
}

fn recover_after_interrupt() {
    let stopped = KEYS.with_borrow_mut(|k| {
        let hold_down = k.hold.as_ref().is_some_and(physically_down);
        let swallowed_down = k
            .swallowed_key
            .is_some_and(|code| Source::key_state(SESSION, code));
        k.sync_after_tap_disabled(hold_down, swallowed_down) == Some(Trigger::Stop)
    });
    if stopped {
        emit(Key::Released);
    }
}

pub fn on_focus_change() {
    let stopped = KEYS.with_borrow_mut(|k| {
        let swallowed_down = k
            .swallowed_key
            .is_some_and(|code| Source::key_state(SESSION, code));
        k.sync_after_focus_change(swallowed_down) == Some(Trigger::Stop)
    });
    if stopped {
        emit(Key::Released);
    }
}

pub fn has_active_tap() -> bool {
    TAP_ACTIVE.load(Ordering::Relaxed)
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
    match delivery::preflight_snapshot() {
        Ok(preflight) => {
            let token = preflight.token;
            // Send immediately so the UI task spawns audio capture in parallel
            // while the main thread completes the AX target snapshot. GCD main
            // queue FIFO ensures `complete_snapshot` finishes before `delivery::start`.
            send(if toggle {
                Message::HandsFreeToggle(token)
            } else {
                Message::HoldPress(token)
            });
            match delivery::complete_snapshot(m, preflight, held) {
                Ok(()) => {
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

fn handle_raw(
    m: MainThreadMarker,
    ty: NSEventType,
    code: u16,
    flags: usize,
    repeat: bool,
    time: f64,
) -> bool {
    if RECORDER.with_borrow(Option::is_some) {
        return false;
    }
    if ty == NSEventType::KeyDown && !repeat && code == 53 {
        let active = SESSION_ACTIVE.load(Ordering::Relaxed);
        if KEYS.with_borrow_mut(|k| k.cancel_on_escape(active)) {
            emit(Key::Cancel);
            return true;
        }
        return false;
    }
    let outcome = KEYS.with_borrow_mut(|k| k.event(ty, code, flags, repeat, time));
    match outcome.trigger {
        Some(Trigger::Arm) => {
            let pressed = time;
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
            timing!("hold_press event_us={:.0}", time * 1e6);
            trigger(m, false, true)
        }
        Some(Trigger::Stop) => emit(Key::Released),
        Some(Trigger::Toggle) => {
            timing!("toggle_event event_us={:.0}", time * 1e6);
            trigger(m, true, false)
        }
        None => {}
    }
    outcome.suppress
}

fn handle(m: MainThreadMarker, e: &NSEvent) -> bool {
    let ty = e.r#type();
    handle_raw(
        m,
        ty,
        e.keyCode(),
        e.modifierFlags().0,
        ty == NSEventType::KeyDown && e.isARepeat(),
        e.timestamp(),
    )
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
    SESSION_ACTIVE.store(active, Ordering::Relaxed);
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
            let keep_swallowed = k
                .swallowed_key
                .filter(|&code| Source::key_state(SESSION, code));
            k.clear_all();
            k.swallowed_key = keep_swallowed;
            k.hold = hold;
            k.toggle = toggle;
        });
        TAP.take();
        TAP_ACTIVE.store(false, Ordering::Relaxed);
        MONITORS.take();
        let mut monitors = Vec::new();
        let live = !demo();
        let tap_active = if live && enabled {
            let tap = EventTap::new();
            let active = tap.is_some();
            TAP.set(tap);
            TAP_ACTIVE.store(active, Ordering::Relaxed);
            if !active {
                // Accessibility is not granted yet; keep read-only fallback monitor
                // so solo modifiers / practice still observe events until AX is enabled.
                monitors.extend(Monitor::global(event_mask(), |m, e| {
                    handle(m, e);
                }));
            }
            active
        } else {
            false
        };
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
            // When the CGEventTap is active it already sees and swallows local events.
            live && !tap_active && handle(m, e)
        }));
        MONITORS.set(monitors);
    })
}

#[derive(Default)]
struct Recorder {
    solo: Option<Binding>,
    peak_mods: u32,
    started: bool,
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
            if code == 53 || (code == 48 && mods & !MOD_SHIFT == 0) {
                return Some(Action::Cancel);
            }
            // Commit modifier + key (and function key) combos immediately on keydown.
            return Some(Action::Commit(capture_key(code, flags, characters)));
        }
        if ty == NSEventType::KeyUp {
            return None;
        }
        if ty == NSEventType::FlagsChanged {
            if mods != 0 {
                if !self.started {
                    self.started = true;
                    self.peak_mods = mods;
                    if mods.count_ones() == 1 {
                        self.solo = Binding::solo_from_key_code(code)
                            .filter(|b| solo_down(b, flags) && b.modifier_mask == mods);
                    }
                } else if mods.count_ones() >= 2 {
                    if mods.count_ones() >= self.peak_mods.count_ones() {
                        self.peak_mods = mods;
                    }
                    self.solo = None;
                }
            }
            if self.started && mods == 0 {
                let result = if self.peak_mods.count_ones() >= 2 {
                    Binding::modifier_combo(self.peak_mods)
                } else if let Some(binding) = self.solo.take() {
                    Ok(binding)
                } else {
                    Err(ShortcutValidationError::InvalidCombination)
                };
                return Some(Action::Commit(result));
            }
            if self.peak_mods.count_ones() >= 2 {
                return Binding::modifier_combo(self.peak_mods)
                    .ok()
                    .map(Action::Preview);
            }
            return self.solo.clone().map(Action::Preview);
        }
        None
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
            if ty == NSEventType::KeyDown && matches!(action, Action::Commit(_)) {
                // Swallow the trailing autorepeat / KeyUp of the just-recorded key.
                KEYS.with_borrow_mut(|k| k.swallowed_key = Some(code));
            }
        }
        send(Message::Shortcut(action));
    }
    !(ty == NSEventType::KeyDown && code == 48 && mask(flags) & !MOD_SHIFT == 0)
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
    use chimein_core::settings::{MOD_COMMAND, MOD_CONTROL, MOD_FUNCTION, MOD_OPTION};

    const FLAG_SHIFT: usize = 1 << 17;
    const FLAG_CTRL: usize = 1 << 18;
    const FLAG_OPT: usize = 1 << 19;
    const FLAG_CMD: usize = 1 << 20;
    const FLAG_FN: usize = 1 << 23;

    #[test]
    fn right_shift_hold_and_release_have_no_repeat_exemption() {
        let mut keys = Keys {
            hold: Some(Binding::right_shift()),
            ..Default::default()
        };
        let flags = FLAG_SHIFT | 4;
        for start in [1.0, 3601.0] {
            assert_eq!(
                keys.event(NSEventType::FlagsChanged, 60, flags, false, start),
                Outcome {
                    trigger: Some(Trigger::Arm),
                    suppress: false
                }
            );
            assert!(keys.arm(true, true, true));
            assert!(keys.held.is_none());
            assert_eq!(
                keys.event(NSEventType::FlagsChanged, 60, 0, false, start + 8.0),
                Outcome {
                    trigger: Some(Trigger::Stop),
                    suppress: false
                }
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
        let press = |keys: &mut Keys| {
            keys.event(NSEventType::FlagsChanged, 63, FLAG_FN, false, 1.0)
                .trigger
        };
        let release = |keys: &mut Keys| {
            keys.event(NSEventType::FlagsChanged, 63, 0, false, 1.5)
                .trigger
        };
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
        assert!(solo_down(&Binding::left_shift(), FLAG_SHIFT | 2));
        assert!(!solo_down(&Binding::left_shift(), FLAG_SHIFT | 4));
        assert!(solo_down(&Binding::right_shift(), FLAG_SHIFT | 4));
        assert!(!solo_down(&Binding::right_shift(), FLAG_SHIFT | 2));
    }

    #[test]
    fn multi_modifier_hold_starts_when_all_held_and_stops_on_first_release_or_escape() {
        for (combo_mask, flags_a, flags_all, flags_b) in [
            (
                MOD_CONTROL | MOD_OPTION,
                FLAG_CTRL,
                FLAG_CTRL | FLAG_OPT,
                FLAG_OPT,
            ),
            (
                MOD_COMMAND | MOD_OPTION,
                FLAG_CMD,
                FLAG_CMD | FLAG_OPT,
                FLAG_OPT,
            ),
            (
                MOD_CONTROL | MOD_SHIFT,
                FLAG_CTRL,
                FLAG_CTRL | FLAG_SHIFT,
                FLAG_SHIFT,
            ),
            (
                MOD_FUNCTION | MOD_OPTION,
                FLAG_FN,
                FLAG_FN | FLAG_OPT,
                FLAG_OPT,
            ),
        ] {
            let mut k = Keys {
                hold: Some(Binding::modifier_combo(combo_mask).unwrap()),
                ..Default::default()
            };
            // Holding only first modifier does not trigger
            assert_eq!(
                k.event(NSEventType::FlagsChanged, 59, flags_a, false, 1.0),
                Outcome::default()
            );
            // Adding second modifier completes exact combo -> starts immediately
            assert_eq!(
                k.event(NSEventType::FlagsChanged, 58, flags_all, false, 1.1),
                Outcome {
                    trigger: Some(Trigger::Start),
                    suppress: false
                }
            );
            // Releasing either modifier immediately stops
            assert_eq!(
                k.event(NSEventType::FlagsChanged, 59, flags_b, false, 2.0),
                Outcome {
                    trigger: Some(Trigger::Stop),
                    suppress: false
                }
            );
            // Releasing the remaining modifier does NOT double-stop
            assert_eq!(
                k.event(NSEventType::FlagsChanged, 58, 0, false, 2.1),
                Outcome::default()
            );

            // Esc cancels cleanly without leaving stuck state
            assert_eq!(
                k.event(NSEventType::FlagsChanged, 58, flags_all, false, 3.0)
                    .trigger,
                Some(Trigger::Start)
            );
            assert!(k.cancel_on_escape(true));
            assert_eq!(k.phase, Phase::Idle);
            assert_eq!(
                k.event(NSEventType::FlagsChanged, 58, 0, false, 3.2),
                Outcome::default()
            );
            // Fresh press works immediately after Esc
            assert_eq!(
                k.event(NSEventType::FlagsChanged, 58, flags_all, false, 4.0)
                    .trigger,
                Some(Trigger::Start)
            );
        }
    }

    #[test]
    fn multi_modifier_toggle_triggers_once_on_press_without_release_double_trigger() {
        let mut k = Keys {
            toggle: Some(Binding::modifier_combo(MOD_CONTROL | MOD_OPTION).unwrap()),
            ..Default::default()
        };
        assert_eq!(
            k.event(NSEventType::FlagsChanged, 59, FLAG_CTRL, false, 1.0),
            Outcome::default()
        );
        assert_eq!(
            k.event(
                NSEventType::FlagsChanged,
                58,
                FLAG_CTRL | FLAG_OPT,
                false,
                1.1
            ),
            Outcome {
                trigger: Some(Trigger::Toggle),
                suppress: false
            }
        );
        // Pressing and releasing an extra modifier while still holding ⌃+⌥ must NOT double-trigger
        assert_eq!(
            k.event(
                NSEventType::FlagsChanged,
                56,
                FLAG_CTRL | FLAG_OPT | FLAG_SHIFT,
                false,
                1.2
            ),
            Outcome::default()
        );
        assert_eq!(
            k.event(
                NSEventType::FlagsChanged,
                56,
                FLAG_CTRL | FLAG_OPT,
                false,
                1.3
            ),
            Outcome::default()
        );
        // Releasing required modifiers does NOT trigger on release
        assert_eq!(
            k.event(NSEventType::FlagsChanged, 58, FLAG_CTRL, false, 1.4),
            Outcome::default()
        );
        assert_eq!(
            k.event(NSEventType::FlagsChanged, 59, 0, false, 1.5),
            Outcome::default()
        );
        // Next press toggles again cleanly
        assert_eq!(
            k.event(
                NSEventType::FlagsChanged,
                58,
                FLAG_CTRL | FLAG_OPT,
                false,
                2.0
            ),
            Outcome {
                trigger: Some(Trigger::Toggle),
                suppress: false
            }
        );
    }

    #[test]
    fn chord_hold_suppresses_key_and_repeats_and_stops_on_key_or_modifier_release() {
        let opt_space = Binding::chord(49, MOD_OPTION, None).unwrap();
        let mut k = Keys {
            hold: Some(opt_space),
            ..Default::default()
        };

        // Press Option+Space -> starts and swallows Space keydown
        assert_eq!(
            k.event(NSEventType::KeyDown, 49, FLAG_OPT, false, 1.0),
            Outcome {
                trigger: Some(Trigger::Start),
                suppress: true
            }
        );
        let first = k.held.unwrap();

        // Key-repeat events are suppressed and do NOT re-trigger
        for t in [1.4, 1.5, 1.6] {
            assert_eq!(
                k.event(NSEventType::KeyDown, 49, FLAG_OPT, true, t),
                Outcome {
                    trigger: None,
                    suppress: true
                }
            );
            assert!(k.held == Some(first));
        }

        // Releasing Space stops and swallows matching KeyUp
        assert_eq!(
            k.event(NSEventType::KeyUp, 49, FLAG_OPT, false, 2.0),
            Outcome {
                trigger: Some(Trigger::Stop),
                suppress: true
            }
        );
        assert!(k.held.is_none());

        // Second hold: release Option BEFORE releasing Space
        assert_eq!(
            k.event(NSEventType::KeyDown, 49, FLAG_OPT, false, 3.0),
            Outcome {
                trigger: Some(Trigger::Start),
                suppress: true
            }
        );
        assert!(k.held.unwrap() != first);
        // Releasing Option immediately emits Stop
        assert_eq!(
            k.event(NSEventType::FlagsChanged, 58, 0, false, 3.5),
            Outcome {
                trigger: Some(Trigger::Stop),
                suppress: false
            }
        );
        assert!(k.held.is_none());
        // Stray Space autorepeat & Space KeyUp right after releasing Option are STILL swallowed
        assert_eq!(
            k.event(NSEventType::KeyDown, 49, 0, true, 3.55),
            Outcome {
                trigger: None,
                suppress: true
            }
        );
        assert_eq!(
            k.event(NSEventType::KeyUp, 49, 0, false, 3.6),
            Outcome {
                trigger: None,
                suppress: true
            }
        );
        // Subsequent normal Space typing passes through untouched
        assert_eq!(
            k.event(NSEventType::KeyDown, 49, 0, false, 4.0),
            Outcome {
                trigger: None,
                suppress: false
            }
        );
    }

    #[test]
    fn chord_toggle_swallows_trigger_repeats_and_keyup_without_double_trigger() {
        let cmd_shift_d = Binding::chord(2, MOD_COMMAND | MOD_SHIFT, Some("D")).unwrap();
        let mut k = Keys {
            toggle: Some(cmd_shift_d),
            ..Default::default()
        };
        let flags = FLAG_CMD | FLAG_SHIFT;
        // Exact combo press triggers Toggle and swallows 'D'
        assert_eq!(
            k.event(NSEventType::KeyDown, 2, flags, false, 1.0),
            Outcome {
                trigger: Some(Trigger::Toggle),
                suppress: true
            }
        );
        // Autorepeats are swallowed and do NOT double-toggle
        for t in [1.3, 1.4] {
            assert_eq!(
                k.event(NSEventType::KeyDown, 2, flags, true, t),
                Outcome {
                    trigger: None,
                    suppress: true
                }
            );
        }
        // KeyUp is swallowed and does NOT double-toggle
        assert_eq!(
            k.event(NSEventType::KeyUp, 2, flags, false, 1.5),
            Outcome {
                trigger: None,
                suppress: true
            }
        );
        // Modifier release does NOT double-toggle
        assert_eq!(
            k.event(NSEventType::FlagsChanged, 55, 0, false, 1.6),
            Outcome::default()
        );
        // Unrelated 'D' without modifiers passes through
        assert_eq!(
            k.event(NSEventType::KeyDown, 2, 0, false, 2.0),
            Outcome::default()
        );
        // Wrong modifier combination (Option+D) does not trigger or swallow
        assert_eq!(
            k.event(NSEventType::KeyDown, 2, FLAG_OPT, false, 2.1),
            Outcome::default()
        );
        assert!(k.held.is_none());
    }

    #[test]
    fn focus_change_flag_reset_and_escape_leave_no_stuck_state() {
        let mut k = Keys {
            hold: Some(Binding::modifier_combo(MOD_CONTROL | MOD_OPTION).unwrap()),
            toggle: Some(Binding::chord(49, MOD_OPTION, None).unwrap()),
            ..Default::default()
        };
        // Esc when idle does NOT cancel or swallow
        assert!(!k.cancel_on_escape(false));

        // Start hold, then simulate focus change while trigger is STILL physically down:
        // active hold must still stop and clear cleanly across an app switch.
        assert_eq!(
            k.event(
                NSEventType::FlagsChanged,
                58,
                FLAG_CTRL | FLAG_OPT,
                false,
                1.0
            )
            .trigger,
            Some(Trigger::Start)
        );
        assert_eq!(k.sync_after_focus_change(true), Some(Trigger::Stop));
        assert_eq!(k.phase, Phase::Idle);

        // Tap-disabled reconciliation keeps hold while keys remain physically down and stops once released.
        assert_eq!(
            k.event(
                NSEventType::FlagsChanged,
                58,
                FLAG_CTRL | FLAG_OPT,
                false,
                1.5
            )
            .trigger,
            Some(Trigger::Start)
        );
        assert_eq!(k.sync_after_tap_disabled(true, false), None);
        assert_eq!(k.phase, Phase::Listening);
        assert_eq!(k.sync_after_tap_disabled(false, false), Some(Trigger::Stop));
        assert_eq!(k.phase, Phase::Idle);

        // Start hold, then simulate OS modifier flags reset to 0
        assert_eq!(
            k.event(
                NSEventType::FlagsChanged,
                58,
                FLAG_CTRL | FLAG_OPT,
                false,
                2.0
            )
            .trigger,
            Some(Trigger::Start)
        );
        assert_eq!(
            k.event(NSEventType::FlagsChanged, 0, 0, false, 2.1),
            Outcome {
                trigger: Some(Trigger::Stop),
                suppress: false
            }
        );
        assert_eq!(k.phase, Phase::Idle);
    }

    fn input(r: &mut Recorder, ty: NSEventType, code: u16, flags: usize) -> Option<Action> {
        r.event(ty, code, flags, false, || Some("d".into()))
    }

    #[test]
    fn solo_capture_requires_release_and_preserves_the_side() {
        for code in [54, 55, 56, 60, 58, 61, 59, 62, 63] {
            let binding = Binding::solo_from_key_code(code).unwrap();
            let flags = if code == 63 {
                FLAG_FN
            } else {
                (binding.modifier_mask as usize) << 17 | sides(code).0
            };
            let mut r = Recorder::default();
            assert!(
                matches!(input(&mut r, NSEventType::FlagsChanged, code, flags), Some(Action::Preview(b)) if b == binding)
            );
            assert!(
                matches!(input(&mut r, NSEventType::FlagsChanged, code, 0), Some(Action::Commit(Ok(b))) if b == binding)
            );
        }
    }

    #[test]
    fn multi_modifier_capture_commits_peak_modifier_set_on_release() {
        let mut r = Recorder::default();
        // Press Ctrl
        assert!(matches!(
            input(&mut r, NSEventType::FlagsChanged, 59, FLAG_CTRL | 1),
            Some(Action::Preview(b)) if b == Binding::left_control()
        ));
        // Add Option -> preview switches to ⌃+⌥
        assert!(matches!(
            input(
                &mut r,
                NSEventType::FlagsChanged,
                58,
                FLAG_CTRL | FLAG_OPT | 1 | 32
            ),
            Some(Action::Preview(b)) if b.kind == ShortcutKind::ModifierCombo && b.label == "⌃+⌥"
        ));
        // Release Option first -> preview STILL keeps peak ⌃+⌥
        assert!(matches!(
            input(&mut r, NSEventType::FlagsChanged, 58, FLAG_CTRL | 1),
            Some(Action::Preview(b)) if b.kind == ShortcutKind::ModifierCombo && b.label == "⌃+⌥"
        ));
        // Release Ctrl -> commits peak ⌃+⌥
        assert!(matches!(
            input(&mut r, NSEventType::FlagsChanged, 59, 0),
            Some(Action::Commit(Ok(b))) if b.kind == ShortcutKind::ModifierCombo
                && b.modifier_mask == (MOD_CONTROL | MOD_OPTION)
                && b.label == "⌃+⌥"
        ));

        // Fn + Option peak combo
        let mut r2 = Recorder::default();
        input(&mut r2, NSEventType::FlagsChanged, 63, FLAG_FN);
        assert!(matches!(
            input(&mut r2, NSEventType::FlagsChanged, 58, FLAG_FN | FLAG_OPT),
            Some(Action::Preview(b)) if b.label == "Fn+⌥"
        ));
        input(&mut r2, NSEventType::FlagsChanged, 58, FLAG_FN);
        assert!(matches!(
            input(&mut r2, NSEventType::FlagsChanged, 63, 0),
            Some(Action::Commit(Ok(b))) if b.kind == ShortcutKind::ModifierCombo && b.label == "Fn+⌥"
        ));

        // Switching pairs (hold ⌃+⌥, release ⌥, press ⇧, release all) commits ⌃+⇧
        let mut r3 = Recorder::default();
        input(&mut r3, NSEventType::FlagsChanged, 59, FLAG_CTRL | 1);
        assert!(matches!(
            input(&mut r3, NSEventType::FlagsChanged, 58, FLAG_CTRL | FLAG_OPT | 1 | 32),
            Some(Action::Preview(b)) if b.label == "⌃+⌥"
        ));
        assert!(matches!(
            input(&mut r3, NSEventType::FlagsChanged, 58, FLAG_CTRL | 1),
            Some(Action::Preview(b)) if b.label == "⌃+⌥"
        ));
        assert!(matches!(
            input(&mut r3, NSEventType::FlagsChanged, 56, FLAG_CTRL | FLAG_SHIFT | 1 | 2),
            Some(Action::Preview(b)) if b.label == "⌃+⇧"
        ));
        assert!(matches!(
            input(&mut r3, NSEventType::FlagsChanged, 56, FLAG_CTRL | 1),
            Some(Action::Preview(b)) if b.label == "⌃+⇧"
        ));
        assert!(matches!(
            input(&mut r3, NSEventType::FlagsChanged, 59, 0),
            Some(Action::Commit(Ok(b)))
                if b.kind == ShortcutKind::ModifierCombo
                    && b.modifier_mask == (MOD_CONTROL | MOD_SHIFT)
                    && b.label == "⌃+⇧"
        ));
    }

    #[test]
    fn chord_and_function_keys_commit_immediately_on_keydown() {
        // Option + Space
        let mut r = Recorder::default();
        input(&mut r, NSEventType::FlagsChanged, 58, FLAG_OPT | 32);
        assert!(matches!(
            r.event(NSEventType::KeyDown, 49, FLAG_OPT, false, || Some(" ".into())),
            Some(Action::Commit(Ok(b)))
                if b.kind == ShortcutKind::Chord
                    && b.key_code == 49
                    && b.modifier_mask == MOD_OPTION
                    && b.label == "⌥+Space"
        ));

        // Cmd + Shift + D
        let mut r2 = Recorder::default();
        assert!(matches!(
            r2.event(NSEventType::KeyDown, 2, FLAG_CMD | FLAG_SHIFT, false, || Some("d".into())),
            Some(Action::Commit(Ok(b)))
                if b.kind == ShortcutKind::Chord
                    && b.key_code == 2
                    && b.modifier_mask == (MOD_COMMAND | MOD_SHIFT)
                    && b.label == "⇧+⌘+D"
        ));

        // F5 with implicit macOS Fn flag
        let mut r3 = Recorder::default();
        assert!(matches!(
            r3.event(NSEventType::KeyDown, 96, FLAG_FN, false, || None),
            Some(Action::Commit(Ok(b)))
                if b.kind == ShortcutKind::FunctionKey
                    && b.key_code == 96
                    && b.modifier_mask == 0
                    && b.label == "F5"
        ));
    }

    #[test]
    fn recorder_rejects_unsafe_keys_and_cancels_on_escape_or_tab() {
        // Bare A, Space, Backspace, and Shift+D rejected immediately as UnsafeKey
        for (code, flags) in [
            (0u16, 0usize),
            (49, 0),
            (51, 0),
            (2, FLAG_SHIFT),
            (49, FLAG_SHIFT),
        ] {
            let mut r = Recorder::default();
            assert!(matches!(
                input(&mut r, NSEventType::KeyDown, code, flags),
                Some(Action::Commit(Err(ShortcutValidationError::UnsafeKey)))
            ));
        }

        // Return and Cmd+Q rejected as Reserved
        for (code, flags) in [(36u16, 0usize), (12, FLAG_CMD), (49, FLAG_CMD)] {
            let mut r = Recorder::default();
            assert!(matches!(
                input(&mut r, NSEventType::KeyDown, code, flags),
                Some(Action::Commit(Err(ShortcutValidationError::Reserved)))
            ));
        }

        // Esc and plain/Shift Tab cancel without changing bindings
        for (code, flags) in [(53u16, 0usize), (53, FLAG_OPT), (48, 0), (48, FLAG_SHIFT)] {
            let mut r = Recorder::default();
            input(&mut r, NSEventType::FlagsChanged, 56, FLAG_SHIFT);
            assert!(matches!(
                input(&mut r, NSEventType::KeyDown, code, flags),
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
        for (ty, code, flags, repeat) in [
            (NSEventType::KeyDown, 2, FLAG_SHIFT, false),
            (NSEventType::KeyDown, 2, FLAG_SHIFT, true),
            (NSEventType::FlagsChanged, 58, FLAG_SHIFT | FLAG_OPT, false),
        ] {
            assert_eq!(
                k.event(NSEventType::FlagsChanged, 56, FLAG_SHIFT, false, 1.)
                    .trigger,
                None
            );
            assert_eq!(k.event(ty, code, flags, repeat, 2.).trigger, None);
            assert_eq!(
                k.event(NSEventType::FlagsChanged, 56, 0, false, 3.).trigger,
                None
            );
        }
        k.event(NSEventType::FlagsChanged, 56, FLAG_SHIFT, false, 4.);
        assert_eq!(
            k.event(NSEventType::FlagsChanged, 56, 0, false, 5.),
            Outcome {
                trigger: Some(Trigger::Toggle),
                suppress: false
            }
        );
    }

    #[test]
    fn recorded_hold_starts_once_and_keeps_its_identity_during_repeat() {
        for (code, flags) in [(97, FLAG_FN), (2, FLAG_OPT)] {
            let mut r = Recorder::default();
            let Some(Action::Commit(Ok(binding))) =
                input(&mut r, NSEventType::KeyDown, code, flags)
            else {
                panic!("expected immediate binding on keydown")
            };
            let mut k = Keys {
                hold: Some(binding),
                ..Default::default()
            };
            assert_eq!(
                k.event(NSEventType::KeyDown, code, flags, false, 1.),
                Outcome {
                    trigger: Some(Trigger::Start),
                    suppress: true
                }
            );
            let held = k.held.unwrap();
            for i in 2..14 {
                assert_eq!(
                    k.event(NSEventType::KeyDown, code, flags, true, i as f64),
                    Outcome {
                        trigger: None,
                        suppress: true
                    }
                );
                assert!(k.held == Some(held));
            }
            assert_eq!(
                k.event(NSEventType::KeyUp, code, flags, false, 14.),
                Outcome {
                    trigger: Some(Trigger::Stop),
                    suppress: true
                }
            );
            assert!(k.held.is_none());
        }
    }
}
