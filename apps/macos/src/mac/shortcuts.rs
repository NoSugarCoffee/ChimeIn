use super::*;
use chimein_core::settings::{Preferences, ShortcutBinding as Binding, ShortcutKind};
use chimein_macos::{
    hold::{guard_key_down, HeldKey},
    later,
};
use objc2_core_graphics::{
    CGEventFlags, CGEventSource as Source, CGEventSourceStateID as SourceId, CGEventType,
};
use std::{cell::Cell, time::Duration};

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
fn capture_key(e: &NSEvent) -> Option<Binding> {
    let key_code = e.keyCode();
    let modifier_mask = mask(e.modifierFlags().0) & 15;
    let function = Binding::function_number(key_code);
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
        e.charactersIgnoringModifiers()
            .map(|s| s.to_string().to_uppercase())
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
    armed: bool,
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
        self.armed = false;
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
                    self.armed = true
                } else if self.armed {
                    self.armed = false;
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
    static RECORDING:Cell<bool>=const{Cell::new(false)};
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
    match delivery::snapshot(m, held) {
        Ok(token) => {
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
    if RECORDING.get() {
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
            let baseline = activity();
            let (id, observed) =
                KEYS.with_borrow(|k| (k.generation, k.hold.as_ref().is_some_and(physically_down)));
            later(Duration::from_millis(250), move |m| {
                let down = KEYS.with_borrow(|k| k.hold.as_ref().is_some_and(physically_down));
                if KEYS.with_borrow_mut(|k| {
                    id == k.generation && k.arm(observed, down, activity() == baseline)
                }) {
                    trigger(m, false, down)
                }
            })
        }
        Some(Trigger::Start) => trigger(m, false, true),
        Some(Trigger::Stop) => emit(Key::Released),
        Some(Trigger::Toggle) => trigger(m, true, false),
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
        if !demo() {
            let mut monitors = Vec::new();
            if enabled {
                monitors.extend(Monitor::global(event_mask(), |m, e| {
                    handle(m, e);
                }));
            }
            monitors.extend(Monitor::local(event_mask(), handle));
            MONITORS.set(monitors);
        }
    })
}

struct Recorder {
    zh: bool,
    current: Option<Binding>,
    other: Option<Binding>,
    pending: Option<Binding>,
    recording: bool,
    display: Retained<NSTextField>,
    feedback: Retained<NSTextField>,
    button: Retained<NSButton>,
}
impl Recorder {
    fn show(&self, text: &str, color: Retained<NSColor>) {
        self.feedback.setTextColor(Some(&color));
        self.feedback.setStringValue(&ns(text))
    }
    fn set_recording(&mut self, active: bool) {
        self.pending = None;
        self.recording = active;
        self.button.setTitle(&ns(if active {
            pick(self.zh, "请按键…", "Press key…")
        } else {
            pick(self.zh, "开始录制", "Record")
        }));
        if active {
            self.show(
                pick(
                    self.zh,
                    "请按下并松开想绑定的键（Esc 退出录制）",
                    "Press and release your shortcut (Esc to cancel)",
                ),
                NSColor::systemBlueColor(),
            )
        }
    }
    fn select(&mut self, b: Option<Binding>, preset: bool) {
        self.set_recording(false);
        let Some(b) = b else {
            self.show(
                pick(
                    self.zh,
                    "不支持单独绑定普通字符键",
                    "Unmodified text keys cannot be bound.",
                ),
                NSColor::systemRedColor(),
            );
            return;
        };
        if let Err(e) = b.validate_with(self.other.as_ref()) {
            self.show(
                pick(
                    self.zh,
                    "快捷键无效、已被系统保留或与另一项听写快捷键重复",
                    &e.to_string(),
                ),
                NSColor::systemRedColor(),
            );
            return;
        }
        self.display.setStringValue(&ns(&b.label));
        self.show(
            &format!(
                "{} {} · {}",
                if preset {
                    pick(self.zh, "已选择", "Selected")
                } else {
                    pick(self.zh, "已捕获", "Captured")
                },
                b.label,
                pick(self.zh, "请试按确认", "Test press to confirm")
            ),
            NSColor::systemGreenColor(),
        );
        self.current = Some(b)
    }
    fn event(&mut self, e: &NSEvent) -> bool {
        let ty = e.r#type();
        let code = e.keyCode();
        let flags = e.modifierFlags().0;
        if self.recording {
            if ty == NSEventType::KeyDown && code == 53 {
                self.set_recording(false);
                self.show(
                    pick(self.zh, "已取消录制", "Recording cancelled"),
                    NSColor::secondaryLabelColor(),
                );
            } else if ty == NSEventType::FlagsChanged {
                if let Some(b) = solo(code) {
                    if solo_down(&b, flags) {
                        self.pending = Some(b)
                    } else if self.pending.as_ref() == Some(&b) {
                        self.select(Some(b), false)
                    }
                }
            } else if ty == NSEventType::KeyDown {
                self.select(capture_key(e), false)
            }
            return true;
        }
        let Some(b) = self.current.as_ref().filter(|b| b.key_code == code) else {
            return false;
        };
        let is_solo = b.kind == ShortcutKind::SoloModifier;
        let down = if is_solo && ty == NSEventType::FlagsChanged {
            solo_down(b, flags)
        } else if ty == NSEventType::KeyDown && matches_down(b, code, flags) {
            true
        } else if !is_solo && ty == NSEventType::KeyUp {
            false
        } else {
            return false;
        };
        if down {
            self.show(
                &format!(
                    "{} {}",
                    pick(self.zh, "试按：已按下", "Test: Pressed"),
                    b.label
                ),
                NSColor::systemBlueColor(),
            )
        } else {
            self.show(
                &format!(
                    "{} {} ✓",
                    pick(self.zh, "试按：已松开", "Test: Released"),
                    b.label
                ),
                NSColor::systemGreenColor(),
            )
        }
        !is_solo
    }
}

struct Recording;
impl Drop for Recording {
    fn drop(&mut self) {
        RECORDING.set(false)
    }
}
pub fn record(hands_free: bool, zh: bool) {
    on_main(move |m| {
        if RECORDING.replace(true) {
            return;
        }
        let _recording = Recording;
        reset();
        let (current, other) = KEYS.with_borrow(|k| {
            if hands_free {
                (k.toggle.clone(), k.hold.clone())
            } else {
                (k.hold.clone(), k.toggle.clone())
            }
        });
        let p = |cn, en| pick(zh, cn, en);
        let a=dialogs::alert(m,if hands_free{p("设置免提切换快捷键","Set Hands-Free Shortcut")}else{p("设置长按听写快捷键","Set Hold-to-Speak Shortcut")},p("点击「开始录制」后按下目标按键（支持左/右修饰键、Fn、F 功能键或组合键）。可在下方试按确认，不开启麦克风。按 Esc 取消录制。","Click Record, then press a side-specific modifier, Fn, function key, or chord. Test press below without opening the microphone. Press Esc to stop recording."),&[p("保存","Save"),p("清除绑定","Clear"),p("取消","Cancel")]);
        let view = NSView::initWithFrame(NSView::alloc(m), rect(0., 0., 320., 112.));
        let display = NSTextField::labelWithString(
            &ns(current
                .as_ref()
                .map(|b| b.label.as_str())
                .unwrap_or(p("未绑定", "Not set"))),
            m,
        );
        display.setFrame(rect(0., 78., 205., 26.));
        view.addSubview(&display);
        let button = unsafe {
            NSButton::buttonWithTitle_target_action(&ns(p("开始录制", "Record")), None, None, m)
        };
        button.setFrame(rect(210., 76., 110., 28.));
        view.addSubview(&button);
        let feedback = NSTextField::labelWithString(
            &ns(p(
                "试按区域：按下已选快捷键会显示按下/松开状态",
                "Test area: press your shortcut to see Down / Up feedback",
            )),
            m,
        );
        feedback.setFrame(rect(0., 42., 320., 28.));
        feedback.setFont(Some(&NSFont::systemFontOfSize(11.5)));
        feedback.setLineBreakMode(NSLineBreakMode::ByWordWrapping);
        view.addSubview(&feedback);
        let presets = dialogs::popup(
            m,
            rect(0., 4., 320., 26.),
            &[
                p(
                    "快速预设（或直接点击上方录制任意键）…",
                    "Quick presets (or click Record above)…",
                ),
                "Left ⇧ Shift",
                "Right ⇧ Shift",
                "Fn (🌐)",
            ],
        );
        view.addSubview(&presets);
        a.setAccessoryView(Some(&view));
        let recorder = Rc::new(RefCell::new(Recorder {
            zh,
            current,
            other,
            pending: None,
            recording: false,
            display,
            feedback,
            button: button.clone(),
        }));
        let r = recorder.clone();
        let start = Action::new(m, move |_| {
            let mut r = r.borrow_mut();
            let active = !r.recording;
            r.set_recording(active)
        });
        let r = recorder.clone();
        let choices = presets.clone();
        let preset = Action::new(m, move |_| {
            let b = match choices.indexOfSelectedItem() {
                1 => Binding::left_shift(),
                2 => Binding::right_shift(),
                3 => Binding::fn_key(),
                _ => return,
            };
            r.borrow_mut().select(Some(b), true)
        });
        unsafe {
            button.setTarget(Some(&start));
            button.setAction(Some(sel!(invoke:)));
            presets.setTarget(Some(&preset));
            presets.setAction(Some(sel!(invoke:)));
        }
        let r = recorder.clone();
        let _monitor = Monitor::local(event_mask(), move |_, e| r.borrow_mut().event(e));
        let res = a.runModal();
        let binding = if res == NSAlertFirstButtonReturn {
            recorder.borrow().current.clone()
        } else if res == NSAlertSecondButtonReturn {
            None
        } else {
            return;
        };
        send(Message::ShortcutSaved {
            is_hands_free: hands_free,
            binding,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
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
}
