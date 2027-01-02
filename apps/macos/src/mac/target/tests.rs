use super::*;
use objc2_core_graphics::CGEventField;
use std::{cell::RefCell, time::Duration};

#[derive(Default)]
struct Fixture {
    caps: Capabilities,
    pid: u32,
    field: u32,
    window: u32,
    password: bool,
    secure: bool,
    denied: bool,
    post_denied: bool,
    insert_error: bool,
    insert_attempts: usize,
    changed: bool,
    blind: bool,
    writes: Vec<Vec<u16>>,
    pairs: usize,
}
type Fake = RefCell<Fixture>;
impl Host for Fake {
    fn valid(&self) -> bool {
        let f = self.borrow();
        f.pid == 0 && f.field == 0 && f.window == 0 && !f.password && !f.secure && !f.denied
    }
    fn capabilities(&self) -> Option<Capabilities> {
        Some(self.borrow().caps.clone())
    }
    fn read(&self, r: Range<usize>) -> Option<Vec<u16>> {
        if r.is_empty() {
            return Some(vec![]);
        }
        self.borrow().writes.first()?.get(r).map(<[_]>::to_vec)
    }
    fn can_post(&self) -> bool {
        !self.borrow().post_denied
    }
    fn post(&self, packet: &Packet) {
        let mut combined = Vec::new();
        for [down, up] in &packet.0 {
            let flags = CGEvent::flags(Some(down));
            assert_eq!(flags, CGEvent::flags(Some(up)));
            if flags == CGEventFlags::MaskShift {
                assert_eq!(
                    CGEvent::integer_value_field(Some(down), CGEventField::KeyboardEventKeycode),
                    KEY_RETURN as i64
                );
                assert_eq!(
                    CGEvent::integer_value_field(Some(up), CGEventField::KeyboardEventKeycode),
                    KEY_RETURN as i64
                );
                combined.push(b'\n' as u16);
            } else {
                assert!(flags.is_empty());
                let units = Packet::units(down);
                assert_eq!(units, Packet::units(up));
                combined.extend(units);
            }
            self.borrow_mut().pairs += 1;
        }
        self.borrow_mut().record(combined);
    }
    fn insert(&self, text: &str) -> bool {
        let mut f = self.borrow_mut();
        f.insert_attempts += 1;
        f.record(text.encode_utf16().collect());
        !f.insert_error
    }
}
impl Fixture {
    fn record(&mut self, units: Vec<u16>) {
        if !self.blind {
            self.caps.count = self.caps.count.map(|_| units.len());
            self.caps.selection = self
                .caps
                .selection
                .as_ref()
                .map(|_| units.len()..units.len());
        }
        self.writes.push(units)
    }
}

fn native() -> Capabilities {
    Capabilities {
        standard: true,
        focused: Some(true),
        writable: true,
        selection: Some(0..0),
        count: Some(0),
        ..Default::default()
    }
}
fn terminal() -> Capabilities {
    Capabilities {
        writable: false,
        value_writable: true,
        ..native()
    }
}
fn canvas() -> Capabilities {
    Capabilities {
        focused: Some(true),
        editable: Some(true),
        selected_empty: Some(true),
        ..Default::default()
    }
}
const LINE: &str = "确认 API 🌙 👩🏽‍💻";
fn exercise(
    caps: Capabilities,
    text: &str,
    change: impl Fn(&mut Fixture),
    expected: Edit,
    writes: usize,
) {
    let t = Target::capture(RefCell::new(Fixture {
        caps,
        ..Default::default()
    }))
    .unwrap();
    let permit = Permit::default();
    permit.begin(123);
    change(&mut t.host.borrow_mut());
    for attempt in 0..2 {
        let result = t.write(
            text,
            || !t.host.borrow().changed,
            || permit.claim(123, Instant::now() + Duration::from_secs(1)),
        );
        if attempt == 0 {
            let mut receipt = result;
            if result == Edit::Uncertain && t.pollable() {
                for _ in 0..3 {
                    if t.verified(text) {
                        receipt = Edit::Applied;
                        break;
                    }
                }
            }
            assert_eq!(receipt, expected)
        }
    }
    let f = t.host.borrow();
    assert_eq!(
        f.writes,
        vec![text.encode_utf16().collect::<Vec<_>>(); writes]
    );
    assert_eq!(f.pairs, if t.route().event() { writes } else { 0 })
}

#[test]
fn single_delivery() {
    for caps in [
        native(),
        Capabilities {
            web: true,
            ..native()
        },
        terminal(),
    ] {
        exercise(caps, LINE, |_| {}, Edit::Applied, 1)
    }
}

#[test]
fn interrupted() {
    let changes: [fn(&mut Fixture); 9] = [
        |f: &mut Fixture| f.field = 1,
        |f| f.window = 1,
        |f| f.pid = 1,
        |f| f.changed = true,
        |f| f.password = true,
        |f| f.secure = true,
        |f| f.denied = true,
        |f| f.caps.selection = Some(0..1),
        |f| f.caps.marked = true,
    ];
    for change in changes {
        exercise(terminal(), LINE, change, Edit::Interrupted, 0)
    }
    exercise(
        terminal(),
        LINE,
        |f| f.post_denied = true,
        Edit::Unavailable,
        0,
    );
}

#[test]
fn guarded_activation() {
    for f in [
        Fixture {
            password: true,
            caps: native(),
            ..Default::default()
        },
        Fixture {
            secure: true,
            caps: terminal(),
            ..Default::default()
        },
        Fixture {
            caps: Capabilities {
                writable: false,
                ..native()
            },
            ..Default::default()
        },
    ] {
        assert!(Target::capture(RefCell::new(f)).is_none())
    }
}

#[test]
fn uncertain_never_retries() {
    for caps in [
        canvas(),
        Capabilities {
            count: None,
            ..native()
        },
    ] {
        exercise(caps, LINE, |_| {}, Edit::Uncertain, 1)
    }
    for caps in [native(), terminal()] {
        exercise(caps, LINE, |f| f.blind = true, Edit::Uncertain, 1)
    }
    // A setter can time out after accepting the edit. Never try Unicode next.
    exercise(
        native(),
        LINE,
        |f| f.insert_error = true,
        Edit::Uncertain,
        1,
    );
}

#[test]
fn no_setter_requires_positive_evidence_even_when_focused() {
    for caps in [
        Capabilities {
            value_writable: false,
            ..terminal()
        },
        Capabilities {
            editable: None,
            ..canvas()
        },
        Capabilities {
            selected_empty: Some(false),
            ..canvas()
        },
    ] {
        assert!(Target::capture(RefCell::new(Fixture {
            caps,
            ..Default::default()
        }))
        .is_none());
    }
    // Custom/ProseMirror/Monaco/canvas inputs that return NoValue for both
    // AXSelectedTextRange and AXSelectedText still route to Unicode when
    // focused and explicitly editable or writable.
    for caps in [
        Capabilities {
            selected_empty: None,
            ..canvas()
        },
        Capabilities {
            selection: None,
            selected_empty: None,
            ..native()
        },
        Capabilities {
            selection: None,
            selected_empty: None,
            ..terminal()
        },
    ] {
        let target = Target::capture(RefCell::new(Fixture {
            caps,
            ..Default::default()
        }))
        .expect("focused editable/writable control without AX selection should use Unicode");
        assert_eq!(target.route(), Route::Unicode);
    }
}

#[test]
fn long_idle_before_release_does_not_spend_the_write_budget() {
    use chimein_core::{
        recovery::{DraftReason, RecoveryStore},
        session::{SessionEngine, StopReason, WRITE_PERMIT_LIMIT},
    };
    let mut session = SessionEngine::default();
    let idle = Instant::now();
    let previous = session.begin().unwrap();
    assert!(session.finishing(idle));
    session.submit("previous".into()).unwrap();
    let mut recovery = RecoveryStore::default();
    let (text, _) = session.ack(previous).unwrap();
    recovery.record_failed(previous, text, DraftReason::NotInserted, idle);
    let mut stop = idle + Duration::from_secs(3600);
    assert!(recovery.snapshot(stop).latest_failed.is_none());
    for late in [false, true] {
        let t = Target::capture(RefCell::new(Fixture {
            caps: native(),
            ..Default::default()
        }))
        .unwrap();
        let permit = Permit::new();
        let id = session.begin().unwrap();
        permit.begin(id);
        assert_eq!(session.remaining(stop), WRITE_PERMIT_LIMIT);
        assert!(session.stop(StopReason::UserRelease, stop));
        let now = if late {
            stop + WRITE_PERMIT_LIMIT
        } else {
            stop
        };
        assert!(session.finishing(now));
        let deadline = Instant::now() + session.remaining(now);
        let (text, _) = session.submit(LINE.into()).unwrap();
        let result = t.write(text, || true, || permit.claim(id, deadline));
        assert_eq!(result, if late { Edit::Guarded } else { Edit::Applied });
        assert_eq!(t.host.borrow().insert_attempts, usize::from(!late));
        assert!(session.ack(id).is_some());
        assert!(session.ack(id).is_none());
        stop = now + Duration::from_secs(10);
    }
}

#[test]
fn delayed_event_readback_only_polls_the_original_target() {
    let t = Target::capture(RefCell::new(Fixture {
        caps: terminal(),
        blind: true,
        ..Default::default()
    }))
    .unwrap();
    assert_eq!(t.write(LINE, || true, || true), Edit::Uncertain);
    assert!(t.pollable());
    assert!(!t.verified(LINE));
    let count = LINE.encode_utf16().count();
    t.host.borrow_mut().caps.count = Some(count);
    t.host.borrow_mut().caps.selection = Some(count..count);
    assert!(t.verified(LINE));
    t.host.borrow_mut().window = 1;
    assert!(!t.verified(LINE));
    assert_eq!(t.host.borrow().pairs, 1);
}

#[test]
fn terminal_never_executes() {
    for sep in [
        "\r", "\n", "\r\n", "\t", "\x1b", "\u{85}", "\u{2028}", "\u{2029}", "\u{f700}", "\0",
        "\u{7f}",
    ] {
        exercise(
            terminal(),
            &format!("测试{sep}✓"),
            |_| {},
            Edit::Unavailable,
            0,
        )
    }
    for text in ["", &"x".repeat(8193)] {
        exercise(terminal(), text, |_| {}, Edit::Unavailable, 0)
    }
}

#[test]
fn capabilities() {
    assert_eq!(native().route(true), Some(Route::Direct));
    assert_eq!(
        Capabilities {
            web: true,
            ..native()
        }
        .route(true),
        Some(Route::Web)
    );
    assert_eq!(
        Capabilities {
            inline: true,
            writable: false,
            selection: None,
            ..native()
        }
        .route(false),
        Some(Route::Inline)
    );
    assert_eq!(
        Capabilities {
            inline: true,
            marked: true,
            ..native()
        }
        .route(true),
        Some(Route::Inline)
    );
    assert_eq!(
        Capabilities {
            inline: true,
            marked: true,
            ..native()
        }
        .non_inline_route(true),
        None
    );
    for caps in [
        Capabilities {
            inline: true,
            selection: Some(0..3),
            ..native()
        },
        Capabilities {
            writable: false,
            standard: false,
            value_writable: true,
            ..native()
        },
        Capabilities {
            standard: false,
            writable: false,
            ..native()
        },
        Capabilities {
            focused: None,
            ..terminal()
        },
        Capabilities {
            focused: Some(false),
            ..native()
        },
        Capabilities {
            editable: Some(false),
            ..native()
        },
        Capabilities {
            selection: None,
            focused: None,
            ..native()
        },
        Capabilities {
            selected_empty: Some(false),
            ..canvas()
        },
        Capabilities {
            selection: Some(0..1),
            ..native()
        },
        Capabilities {
            marked: true,
            ..native()
        },
    ] {
        assert_eq!(caps.route(true), None)
    }
    assert_eq!(native().route(false), Some(Route::Unicode));
    for caps in [
        terminal(),
        canvas(),
        Capabilities {
            web: true,
            writable: false,
            editable: Some(true),
            ..native()
        },
        Capabilities {
            selection: None,
            selected_empty: Some(true),
            ..native()
        },
    ] {
        assert_eq!(caps.route(true), Some(Route::Unicode))
    }
}

#[test]
fn queued_cancel_expiry_and_stale_tickets() {
    let permit = Permit::default();
    let deadline = Instant::now() + Duration::from_secs(1);
    permit.begin(1);
    assert!(permit.cancel(1));
    assert!(!permit.cancel(1));
    assert!(!permit.claim(1, deadline));
    permit.begin(2);
    assert!(!permit.claim(2, Instant::now()));
    permit.begin(3);
    assert!(!permit.cancel(2));
    assert!(!permit.claim(2, deadline));
    assert!(permit.claim(3, deadline));
    assert!(!permit.cancel(3));
    assert!(!permit.claim(3, deadline));
    permit.begin(4);
    permit.revoke();
    assert!(!permit.claim(4, deadline));
}

#[test]
fn returning_to_an_identical_empty_field_does_not_restore_a_write() {
    for caps in [
        native(),
        Capabilities {
            web: true,
            ..native()
        },
        canvas(),
    ] {
        exercise(
            caps,
            LINE,
            |host| {
                host.field = 1;
                host.changed = true;
                host.field = 0;
            },
            Edit::Interrupted,
            0,
        );
    }
}

#[test]
fn inline_begin_failure_degrades_to_verified_non_inline_routes() {
    for (caps, expected_route) in [
        (
            Capabilities {
                inline: true,
                ..native()
            },
            Route::Direct,
        ),
        (
            Capabilities {
                inline: true,
                web: true,
                ..native()
            },
            Route::Web,
        ),
        (
            Capabilities {
                inline: true,
                ..terminal()
            },
            Route::Unicode,
        ),
    ] {
        let mut target = Target::capture(RefCell::new(Fixture {
            caps,
            ..Default::default()
        }))
        .unwrap();
        assert_eq!(target.route(), Route::Inline);
        assert!(target.degrade_from_inline());
        assert_eq!(target.route(), expected_route);
        assert!(target.matches(true));

        let permit = Permit::new();
        permit.begin(42);
        let result = target.write(
            LINE,
            || true,
            || permit.claim(42, Instant::now() + Duration::from_secs(1)),
        );
        let final_result = if result == Edit::Uncertain && target.pollable() {
            assert!(target.verified(LINE));
            Edit::Applied
        } else {
            result
        };
        assert_eq!(final_result, Edit::Applied);
        assert_eq!(target.host.borrow().writes.len(), 1);
    }
}

#[test]
fn inline_begin_failure_blocks_degrade_when_marked_focus_changed_or_ineligible() {
    // 1. Marked Pinyin pre-edit that failed to clear must never be overwritten via non-inline route.
    let mut marked = Target::capture(RefCell::new(Fixture {
        caps: Capabilities {
            inline: true,
            marked: true,
            ..native()
        },
        ..Default::default()
    }))
    .unwrap();
    assert!(marked.had_marked());
    assert!(!marked.degrade_from_inline());
    assert_eq!(marked.route(), Route::Inline);

    // 2. Focus change during Begin handshake refuses fallback.
    let mut moved = Target::capture(RefCell::new(Fixture {
        caps: Capabilities {
            inline: true,
            ..native()
        },
        ..Default::default()
    }))
    .unwrap();
    moved.host.borrow_mut().window = 1;
    assert!(!moved.degrade_from_inline());

    // 3. Inline-only target lacking non-inline selection evidence refuses fallback.
    let mut ineligible = Target::capture(RefCell::new(Fixture {
        caps: Capabilities {
            inline: true,
            writable: false,
            selection: None,
            ..native()
        },
        ..Default::default()
    }))
    .unwrap();
    assert!(!ineligible.degrade_from_inline());
}

#[test]
fn inline_refresh_after_pinyin_preedit_clear_revalidates_clean_target() {
    let mut target = Target::capture(RefCell::new(Fixture {
        caps: Capabilities {
            inline: true,
            marked: true,
            selection: Some(5..5),
            count: Some(5),
            ..native()
        },
        ..Default::default()
    }))
    .unwrap();
    assert!(target.had_marked());
    // Still marked -> refresh rejects.
    assert!(!target.refresh_after_inline_clear());
    // ChimeIn Inline cleared its Pinyin pre-edit -> refresh succeeds and matches(true) holds.
    {
        let mut f = target.host.borrow_mut();
        f.caps.marked = false;
        f.caps.selection = Some(0..0);
        f.caps.count = Some(0);
    }
    assert!(target.refresh_after_inline_clear());
    assert!(!target.had_marked());
    assert!(target.matches(true));
}

#[test]
fn capture_from_capabilities_matches_standard_capture_and_verifies_on_write() {
    let caps = native();
    let target = Target::capture_from_capabilities(
        RefCell::new(Fixture {
            caps: caps.clone(),
            ..Default::default()
        }),
        caps,
    )
    .expect("valid native capabilities should resolve to Direct");
    assert_eq!(target.route(), Route::Direct);
    assert!(target.matches(true));
    let permit = Permit::new();
    permit.begin(55);
    assert_eq!(
        target.write(
            LINE,
            || true,
            || permit.claim(55, Instant::now() + Duration::from_secs(1))
        ),
        Edit::Applied
    );
    assert_eq!(target.host.borrow().insert_attempts, 1);

    // Subsequent writes still enforce full Host::valid() checks.
    target.host.borrow_mut().password = true;
    assert!(!target.matches(true));
}

#[test]
fn web_multiline_segments_with_shift_return_and_rejects_dangerous_controls() {
    let web_caps = Capabilities {
        web: true,
        ..native()
    };
    let text = "发布前检查：\r\n1. 跑 Rust 单测\n2. 看 CI 是否全绿";
    let expected = "发布前检查：\n1. 跑 Rust 单测\n2. 看 CI 是否全绿";
    let target = Target::capture(RefCell::new(Fixture {
        caps: web_caps.clone(),
        ..Default::default()
    }))
    .unwrap();
    assert_eq!(target.route(), Route::Web);
    assert_eq!(target.prepared_text(text).as_deref(), Some(expected));

    let permit = Permit::new();
    permit.begin(7);
    let result = target.write(
        text,
        || true,
        || permit.claim(7, Instant::now() + Duration::from_secs(1)),
    );
    assert_eq!(result, Edit::Uncertain);
    assert!(target.pollable());
    assert!(target.verified(expected));
    let f = target.host.borrow();
    // 3 Unicode chunks + 2 Shift+Return newline pairs = 5 pairs total.
    assert_eq!(f.pairs, 5);
    assert_eq!(f.writes, vec![expected.encode_utf16().collect::<Vec<_>>()]);

    // Dangerous control characters (including bare \r, \t, \x1b, \0, \u{7f}) are still rejected on Route::Web.
    for bad in [
        "a\rb",
        "a\tb",
        "a\x1bb",
        "a\0b",
        "a\u{7f}b",
        "a\u{2028}b",
        "a\u{f700}b",
    ] {
        exercise(web_caps.clone(), bad, |_| {}, Edit::Unavailable, 0);
    }
}

#[test]
fn single_line_fields_collapse_newlines_to_single_space() {
    let single_direct = Capabilities {
        single_line: true,
        ..native()
    };
    let target = Target::capture(RefCell::new(Fixture {
        caps: single_direct,
        ..Default::default()
    }))
    .unwrap();
    assert_eq!(target.route(), Route::Direct);
    let permit = Permit::new();
    permit.begin(8);
    let res = target.write(
        "第一行\r\n\r\n第二行\n第三行",
        || true,
        || permit.claim(8, Instant::now() + Duration::from_secs(1)),
    );
    assert_eq!(res, Edit::Applied);
    assert_eq!(
        target.host.borrow().writes,
        vec!["第一行 第二行 第三行".encode_utf16().collect::<Vec<_>>()]
    );

    // Single-line Unicode route also collapses newlines safely and still rejects tabs/ESC.
    let single_unicode = Capabilities {
        single_line: true,
        ..terminal()
    };
    let t2 = Target::capture(RefCell::new(Fixture {
        caps: single_unicode.clone(),
        ..Default::default()
    }))
    .unwrap();
    assert_eq!(t2.prepared_text("foo\n\nbar").as_deref(), Some("foo bar"));
    assert_eq!(t2.prepared_text("foo\tbar"), None);
    assert_eq!(t2.prepared_text("\n\n"), None);
}
