use super::{
    ax::{self, Changes, Editor, Focus, FocusResolution, Surface, Watch},
    diag, practice, shortcuts,
    target::{Permit, Route, Target},
    *,
};
use chimein_core::{
    input::{Composition, Edit},
    punctuation::{apply_trailing_punctuation, CaretContext},
    streaming::{PreviewThrottle, ThrottleDecision},
};
use chimein_macos::{
    hold::HeldKey,
    later,
    text::CopyOutcome,
    wire::{self, Op, Payload},
};
use std::{
    cell::Cell,
    rc::Rc,
    sync::Mutex,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Receipt {
    Field,
    Caption,
    Entered,
    Copied,
    CopiedFallback(Rejection),
    UncertainCopied,
    Local,
    Draft(Rejection),
    Uncertain,
    Denied,
    Interrupted,
    Cancelled,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Rejection {
    UnverifiedTarget,
    CopyFailed,
    Activity,
    InputSource,
    Unavailable,
    Expired,
    DurationLimit,
}

impl Rejection {
    pub fn receipt(self, may_have_written: bool) -> Receipt {
        if may_have_written {
            Receipt::Uncertain
        } else {
            Receipt::Draft(self)
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::UnverifiedTarget => "unverified-target",
            Self::CopyFailed => "copy-failed",
            Self::Activity => "activity",
            Self::InputSource => "input-source",
            Self::Unavailable => "unavailable",
            Self::Expired => "expired",
            Self::DurationLimit => "duration-limit",
        }
    }

    fn from_guard(reason: &str) -> Self {
        match reason {
            "input-source" => Self::InputSource,
            "key-down" | "other-repeat" | "click" => Self::Activity,
            _ => Self::UnverifiedTarget,
        }
    }
}

/// Automatically copies non-secure failed or unconfirmed transcripts to the local
/// pasteboard while strictly enforcing the 5 never-auto-copy boundaries:
/// 1. Secure input / password fields (`!allowed` or `Receipt::Denied`)
/// 2. User cancellation (`Receipt::Cancelled`)
/// 3. Empty / whitespace-only / NUL text
/// 4. Screen lock / quit (`Key::Purge`, which never reaches finalization)
/// 5. Successful direct insertion (`Receipt::Entered`), local results, or already-copied finals
fn apply_fallback_copy(
    receipt: Receipt,
    allowed: bool,
    text: &str,
    copy: impl FnOnce(&str) -> bool,
) -> Receipt {
    if !allowed {
        return Receipt::Denied;
    }
    match receipt {
        Receipt::Entered
        | Receipt::Copied
        | Receipt::CopiedFallback(_)
        | Receipt::UncertainCopied
        | Receipt::Local
        | Receipt::Denied
        | Receipt::Cancelled
        | Receipt::Field
        | Receipt::Caption => receipt,
        Receipt::Draft(cause) => {
            if text.trim().is_empty() || text.contains('\0') {
                return Receipt::Draft(Rejection::Unavailable);
            }
            if boundary(false, || copy(text)) {
                Receipt::CopiedFallback(cause)
            } else {
                Receipt::Draft(Rejection::CopyFailed)
            }
        }
        Receipt::Uncertain | Receipt::Interrupted => {
            if text.trim().is_empty() || text.contains('\0') {
                return Receipt::Uncertain;
            }
            if boundary(false, || copy(text)) {
                Receipt::UncertainCopied
            } else {
                Receipt::Uncertain
            }
        }
    }
}

static PERMIT: Permit = Permit::new();
static CARET: Mutex<(u64, CaretContext)> = Mutex::new((
    0,
    CaretContext {
        after_caret: None,
        single_line_field: false,
    },
));

pub fn caret_context(id: u64) -> CaretContext {
    CARET
        .lock()
        .ok()
        .filter(|guard| guard.0 == id)
        .map(|guard| guard.1.clone())
        .unwrap_or_else(CaretContext::clipboard)
}

fn store_caret(id: u64, context: CaretContext) {
    if let Ok(mut guard) = CARET.lock() {
        *guard = (id, context);
    }
}
thread_local! {
    static SEQUENCE:Cell<u64>=const{Cell::new(0)};
    static PENDING:RefCell<Option<PendingSnapshot>>=const{RefCell::new(None)};
    static CURRENT:RefCell<Option<Delivery>>=const{RefCell::new(None)};
    static ENTERED: RefCell<Option<(i32, objc2_core_foundation::CFRetained<objc2_application_services::AXUIElement>)>> =
        const { RefCell::new(None) };
    static WATCH: Cell<u64> = const { Cell::new(0) };
    static WATCH_ID: Cell<u64> = const { Cell::new(0) };
}

fn poll_watch_active(id: u64, watch: u64) -> bool {
    WATCH_ID.get() == id && WATCH.get() == watch
}

fn begin_poll_watch(id: u64) -> u64 {
    WATCH_ID.set(id);
    WATCH.get()
}

fn invalidate_poll_watch(id: u64) {
    if WATCH_ID.get() == id
        || POLL.with_borrow(|poll| poll.as_ref().is_some_and(|(ticket, ..)| *ticket == id))
        || CURRENT
            .with_borrow(|delivery| delivery.as_ref().is_some_and(|delivery| delivery.id == id))
    {
        WATCH.set(WATCH.get().wrapping_add(1));
        WATCH_ID.set(0);
        POLL.take();
        ENTERED.set(None);
    }
}

fn invalidate_any_poll_watch() {
    WATCH.set(WATCH.get().wrapping_add(1));
    WATCH_ID.set(0);
    POLL.take();
    ENTERED.set(None);
}

/// Destination whose write produced the latest `Receipt::Entered`, if any.
pub fn take_entered_target() -> Option<(
    i32,
    objc2_core_foundation::CFRetained<objc2_application_services::AXUIElement>,
)> {
    ENTERED.take()
}
enum Destination {
    Editor(Target<Editor>),
    Clipboard {
        focus: Focus,
        surface: Surface,
        generation: isize,
    },
}
impl Destination {
    fn matches(&self, original: bool) -> bool {
        match self {
            Self::Editor(target) => target.matches(original),
            Self::Clipboard { focus, surface, .. } => focus.matches(surface),
        }
    }
    fn inline_pid(&self) -> Option<i32> {
        match self {
            Self::Editor(t) if t.route() == Route::Inline => Some(t.host.pid()),
            _ => None,
        }
    }
    fn inline_had_marked(&self) -> bool {
        match self {
            Self::Editor(t) if t.route() == Route::Inline => t.had_marked(),
            _ => false,
        }
    }
    fn degrade_from_inline(&mut self) -> bool {
        match self {
            Self::Editor(t) => t.degrade_from_inline(),
            Self::Clipboard { .. } => false,
        }
    }
    fn refresh_after_inline_clear(&mut self) -> bool {
        match self {
            Self::Editor(t) => t.refresh_after_inline_clear(),
            Self::Clipboard { .. } => false,
        }
    }
}
struct External {
    target: Destination,
    changes: Rc<Changes>,
    clicks: u32,
    captured_at: Instant,
    _ax: Watch,
    _activation: Observer,
    _input: Distributed,
    _keys: shortcuts::Monitor,
}
impl External {
    fn capture_resolved(
        m: MainThreadMarker,
        app: Retained<NSRunningApplication>,
        held: Option<HeldKey>,
    ) -> Result<Option<Self>, Key> {
        let clicks = shortcuts::clicks();
        let changes = Rc::new(Changes::default());
        let flag = changes.invalid.clone();
        let activation = Observer::new(
            NSWorkspace::sharedWorkspace().notificationCenter(),
            unsafe { NSWorkspaceDidActivateApplicationNotification },
            move |_| {
                let _ = flag.set("application-change");
            },
        );
        let flag = changes.invalid.clone();
        let input = Distributed::new(m, &ax::input_notification(), move |_| {
            let _ = flag.set("input-source");
        });
        let flag = changes.invalid.clone();
        let Some(keys) = shortcuts::Monitor::global(NSEventMask::KeyDown, move |_, event| {
            shortcuts::guard_input(&flag, held, event);
        }) else {
            return Ok(None);
        };
        let Some(resolved) = Focus::capture_resolved(app) else {
            diag::record("capture_failed", &[("stage", "focus_capture")]);
            return Ok(None);
        };
        match resolved {
            FocusResolution::Protected => Err(Key::Protected),
            FocusResolution::Clipboard { focus, surface } => {
                let Some(observer) = Watch::new(m, &focus, false, changes.clone()) else {
                    return Ok(None);
                };
                let target = Destination::Clipboard {
                    focus,
                    surface,
                    generation: NSPasteboard::generalPasteboard().changeCount(),
                };
                Ok(Some(Self {
                    target,
                    changes,
                    clicks,
                    captured_at: Instant::now(),
                    _ax: observer,
                    _activation: activation,
                    _input: input,
                    _keys: keys,
                }))
            }
            FocusResolution::Editor { focus, facts } => {
                let Some(observer) = Watch::new(m, &focus, true, changes.clone()) else {
                    return Ok(None);
                };
                let Some((editor, caps)) = focus.into_editor_and_capabilities(m, &facts) else {
                    diag::record("capture_failed", &[("stage", "editor_identity")]);
                    return Ok(None);
                };
                let role = editor.role().to_owned();
                let Some(target) = Target::capture_from_capabilities(editor, caps) else {
                    diag::record(
                        "capture_failed",
                        &[("stage", "target_capture"), ("role", &role)],
                    );
                    return Ok(None);
                };
                Ok(Some(Self {
                    target: Destination::Editor(target),
                    changes,
                    clicks,
                    captured_at: Instant::now(),
                    _ax: observer,
                    _activation: activation,
                    _input: input,
                    _keys: keys,
                }))
            }
        }
    }
    fn unchanged(&self) -> bool {
        self.changes.invalid.get().is_none() && self.clicks == shortcuts::clicks()
    }
}
enum Origin {
    Local,
    External(Option<Box<External>>),
}

enum PendingSnapshot {
    Origin(Origin),
    Denied,
}

pub struct SnapshotPreflight {
    pub token: u64,
    app: Retained<NSRunningApplication>,
}

/// How long an immediately-captured `External` snapshot may skip redundant
/// re-verification IPCs in `Delivery::open` when `unchanged()` holds and
/// `secure_input()` is false.
const FRESH_SNAPSHOT_WINDOW: Duration = Duration::from_millis(50);

fn should_skip_open_reverify(
    unchanged: bool,
    elapsed: Duration,
    secure_input_enabled: bool,
) -> bool {
    unchanged && !secure_input_enabled && elapsed < FRESH_SNAPSHOT_WINDOW
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OwnAppRoute {
    Local,
    Protected,
    External,
}

/// The practice pad is the only local editor. Any other ChimeIn focus,
/// including a settings or dictionary field, uses the same external capture
/// as another app. A failed capture stays external so finish keeps a draft
/// instead of reporting a local success with no write.
fn own_app_route(pad_focused: bool, blocked: bool) -> OwnAppRoute {
    if pad_focused {
        OwnAppRoute::Local
    } else if blocked {
        OwnAppRoute::Protected
    } else {
        OwnAppRoute::External
    }
}

/// Fast, zero-AX-IPC preflight on the main thread so audio capture can spawn
/// immediately while `complete_snapshot` performs the AX target snapshot in parallel.
pub fn preflight_snapshot() -> Result<SnapshotPreflight, Key> {
    if chimein_macos::secure_input() {
        return Err(Key::Protected);
    }
    let app = ax::front().ok_or(Key::NeedsAccess)?;
    if app.processIdentifier() != std::process::id() as i32 && !ax::trusted() {
        return Err(Key::NeedsAccess);
    }
    let token = SEQUENCE.get().wrapping_add(1);
    SEQUENCE.set(token);
    PENDING.set(None);
    later(Duration::from_secs(2), move |_| {
        if SEQUENCE.get() == token {
            PENDING.take();
        }
    });
    Ok(SnapshotPreflight { token, app })
}

/// Completes the single-pass AX snapshot on the main thread right after
/// `HoldPress` / `HandsFreeToggle` has been dispatched to the UI task.
/// If a password/protected field is detected, records `PendingSnapshot::Denied`
/// so `delivery::start` cancels the in-flight capture fail-closed.
pub fn complete_snapshot(
    m: MainThreadMarker,
    preflight: SnapshotPreflight,
    held: Option<HeldKey>,
) -> Result<(), Key> {
    if SEQUENCE.get() != preflight.token {
        return Ok(());
    }
    let SnapshotPreflight { token, app } = preflight;
    if chimein_macos::secure_input() {
        PENDING.set(Some(PendingSnapshot::Denied));
        return Err(Key::Protected);
    }
    let result = if app.processIdentifier() == std::process::id() as i32 {
        let pad_focused = practice::pad_focused();
        // A focused practice pad is local. Do not query Accessibility for a
        // protected field on that path; preflight already rejected Secure Input.
        match own_app_route(pad_focused, false) {
            OwnAppRoute::Local => Ok(Origin::Local),
            OwnAppRoute::Protected => Err(Key::Protected),
            OwnAppRoute::External => External::capture_resolved(m, app, held)
                .map(|captured| Origin::External(captured.map(Box::new))),
        }
    } else {
        External::capture_resolved(m, app, held)
            .map(|captured| Origin::External(captured.map(Box::new)))
    };
    if SEQUENCE.get() != token {
        return Ok(());
    }
    match result {
        Ok(origin) => {
            PENDING.set(Some(PendingSnapshot::Origin(origin)));
            timing!("target_snapshot token={token}");
            Ok(())
        }
        Err(err) => {
            PENDING.set(Some(PendingSnapshot::Denied));
            Err(err)
        }
    }
}

#[derive(Default)]
struct Delivery {
    id: u64,
    external: bool,
    host: Option<Box<External>>,
    remote: Option<String>,
    local: Option<Composition<practice::Field>>,
    caret: CaretContext,
    changed: bool,
    wrote: bool,
    unsafe_write: bool,
    live: bool,
    previous: String,
    throttle: PreviewThrottle,
    flush_armed: bool,
    flush_generation: u64,
}
fn inform(id: u64, r: Receipt) {
    send(Message::Delivery(id, r))
}
impl Delivery {
    fn open(
        m: MainThreadMarker,
        id: u64,
        origin: Option<Origin>,
        live: bool,
        sample: bool,
    ) -> Result<Self, Receipt> {
        let external = matches!(origin, Some(Origin::External(_)));
        let mut local = None;
        let mut remote = None;
        let mut host = None;
        let mut changed = false;
        if let Some(Origin::External(captured)) = origin {
            if chimein_macos::secure_input() {
                return Err(Receipt::Denied);
            }
            let skip_reverify = captured.as_ref().is_some_and(|h| {
                should_skip_open_reverify(h.unchanged(), h.captured_at.elapsed(), false)
            });
            if !skip_reverify && ax::blocked() {
                return Err(Receipt::Denied);
            }
            host = captured;
            changed = if skip_reverify {
                false
            } else {
                !host
                    .as_ref()
                    .is_some_and(|h| h.unchanged() && h.target.matches(true))
            };
            if let Some(pid) = host
                .as_ref()
                .filter(|_| !changed)
                .and_then(|h| h.target.inline_pid())
            {
                let had_marked = host.as_ref().is_some_and(|h| h.target.inline_had_marked());
                if had_marked {
                    if let Some(h) = host.as_ref() {
                        h.changes.composing.set(true);
                    }
                }
                let session = NSUUID::UUID().UUIDString().to_string();
                let begin = wire::request(Payload {
                    op: Op::Begin,
                    session: session.clone(),
                    target: pid,
                    text: String::new(),
                });
                if had_marked {
                    // Begin can clear marked text while this thread is blocked on IPC.
                    // Keep suppressing AX value/selection callbacks until those queued
                    // notifications have been delivered on the main run loop.
                    if let Some(h) = host.as_mut() {
                        let refreshed = h.target.refresh_after_inline_clear();
                        h._ax.drain_pending();
                        h.changes.composing.set(false);
                        if begin == Edit::Applied && !refreshed {
                            let _ = wire::request(Payload {
                                op: Op::Cancel,
                                session: session.clone(),
                                target: pid,
                                text: String::new(),
                            });
                            changed = true;
                        }
                    }
                }
                if ax::blocked() {
                    if begin == Edit::Applied || begin == Edit::Uncertain {
                        let _ = wire::request(Payload {
                            op: Op::Cancel,
                            session,
                            target: pid,
                            text: String::new(),
                        });
                    }
                    return Err(Receipt::Denied);
                }
                if begin == Edit::Applied {
                    if !changed {
                        remote = Some(session);
                    }
                } else if begin == Edit::Uncertain {
                    // A timed-out Begin may still have installed the helper lease.
                    // Confirm cancellation before any non-inline write.
                    let cancelled = wire::request(Payload {
                        op: Op::Cancel,
                        session,
                        target: pid,
                        text: String::new(),
                    }) == Edit::Applied;
                    let degraded = cancelled
                        && host
                            .as_mut()
                            .is_some_and(|h| h.unchanged() && h.target.degrade_from_inline());
                    if !degraded {
                        changed = true;
                    }
                } else {
                    // Inline Begin failed (target did not activate ChimeIn Inline, IPC
                    // unavailable, or focus moved). Degrade immediately to floating HUD
                    // captions and ADR-0003 verified single-write delivery, or retain a
                    // 5-minute recoverable draft if no safe route exists.
                    let degraded = host
                        .as_mut()
                        .is_some_and(|h| h.unchanged() && h.target.degrade_from_inline());
                    if !degraded {
                        changed = true;
                    }
                }
            }
        } else if sample || origin.is_some() {
            local = practice::begin(m, sample, live);
        }
        if live {
            inform(
                id,
                if local.is_some() || remote.is_some() {
                    Receipt::Field
                } else {
                    Receipt::Caption
                },
            )
        }
        let caret = session_caret(host.as_deref(), local.is_some());
        store_caret(id, caret.clone());
        Ok(Self {
            id,
            external,
            host,
            remote,
            local,
            caret,
            changed,
            live,
            ..Self::default()
        })
    }
    fn transmit(&self, op: Op, text: String) -> Edit {
        let (Some(session), Some(pid)) = (
            &self.remote,
            self.host.as_ref().and_then(|h| h.target.inline_pid()),
        ) else {
            return Edit::Unavailable;
        };
        wire::request(Payload {
            op,
            text,
            session: session.clone(),
            target: pid,
        })
    }
    fn verify(&mut self) -> bool {
        if self.external && ax::blocked() {
            return false;
        }
        if let Some(h) = &self.host {
            self.changed |= !h.unchanged() || !h.target.matches(!self.wrote);
        }
        true
    }
    fn clear_throttle(&mut self) {
        self.throttle.clear();
        self.flush_armed = false;
        self.flush_generation = self.flush_generation.wrapping_add(1);
    }
    fn abort(&mut self) {
        self.clear_throttle();
        if let Some(mut c) = self.local.take() {
            practice::end(c.finish(None), true)
        } else if self.remote.is_some() {
            self.transmit(Op::Cancel, String::new());
        }
    }
    fn failed(&self) -> Receipt {
        if self.wrote || self.unsafe_write {
            diag::record("delivery_uncertain", &[("reason", "wrote-or-unsafe")]);
            Receipt::Uncertain
        } else {
            let reason = match &self.host {
                None => "no-target",
                Some(h) => h.changes.invalid.get().copied().unwrap_or_else(|| {
                    if h.clicks != shortcuts::clicks() {
                        "click"
                    } else {
                        "target-or-route"
                    }
                }),
            };
            let cause = Rejection::from_guard(reason);
            diag::record(
                "delivery_rejected",
                &[("reason", reason), ("rejection", cause.as_str())],
            );
            eprintln!("chimein: delivery rejected reason={reason}");
            Receipt::Draft(cause)
        }
    }
    fn apply_remote_update(&mut self, text: String) {
        self.previous = text.clone();
        if let Some(h) = &self.host {
            h.changes.composing.set(true);
            if self.transmit(Op::Update, text) == Edit::Applied {
                self.wrote = true;
            } else {
                self.unsafe_write = true;
            }
        }
    }
    fn update_remote_with(
        &mut self,
        text: String,
        now: Instant,
        send: impl FnOnce(&mut Self, String),
    ) -> Option<(u64, Duration)> {
        match self.throttle.submit(text, now) {
            ThrottleDecision::Ignore => None,
            ThrottleDecision::EmitNow(payload) => {
                self.flush_armed = false;
                self.flush_generation = self.flush_generation.wrapping_add(1);
                send(self, payload);
                None
            }
            ThrottleDecision::Defer(delay) => {
                if self.flush_armed {
                    None
                } else {
                    self.flush_armed = true;
                    self.flush_generation = self.flush_generation.wrapping_add(1);
                    Some((self.flush_generation, delay))
                }
            }
        }
    }
    fn flush_remote_with(
        &mut self,
        generation: u64,
        now: Instant,
        send: impl FnOnce(&mut Self, String),
    ) -> Option<(u64, Duration)> {
        if self.flush_generation != generation {
            return None;
        }
        self.flush_armed = false;
        if self.changed || self.unsafe_write {
            self.throttle.clear();
            return None;
        }
        if let Some(payload) = self.throttle.take_ready(now) {
            send(self, payload);
            return None;
        }
        if let Some(remaining) = self.throttle.remaining_delay(now) {
            self.flush_armed = true;
            self.flush_generation = self.flush_generation.wrapping_add(1);
            return Some((self.flush_generation, remaining));
        }
        None
    }
    fn update(&mut self, text: String) -> Result<Option<(u64, Duration)>, Receipt> {
        if !self.live || self.local.is_none() && self.remote.is_none() {
            return Ok(None);
        }
        if !self.verify() {
            return Err(Receipt::Denied);
        }
        if self.changed || self.unsafe_write {
            return Ok(None);
        }
        if let Some(c) = self.local.as_mut() {
            if self.previous == text {
                return Ok(None);
            }
            self.previous = text.clone();
            if c.preview(&text) != Edit::Applied {
                return Err(Receipt::Interrupted);
            }
            self.wrote = true;
            return Ok(None);
        }
        if self.remote.is_some() {
            return Ok(self.update_remote_with(text, Instant::now(), Self::apply_remote_update));
        }
        Ok(None)
    }
    fn rejection(&self, allowed: bool, text: &str) -> Option<Receipt> {
        if !allowed {
            return Some(Receipt::Denied);
        }
        if self.changed || self.unsafe_write {
            return Some(self.failed());
        }
        (text.is_empty() || text.contains('\0')).then(|| Rejection::Unavailable.receipt(self.wrote))
    }
    fn copy_final(
        &self,
        allowed: bool,
        text: &str,
        expired: impl FnOnce() -> Receipt,
        copy: impl FnOnce(&str) -> CopyOutcome,
    ) -> Receipt {
        if let Some(reason) = self.rejection(allowed, text) {
            return reason;
        }
        if self.wrote || self.remote.is_some() {
            return Receipt::Uncertain;
        }
        if text.trim().is_empty() {
            return Receipt::Draft(Rejection::Unavailable);
        }
        match boundary(CopyOutcome::Unconfirmed, || copy(text)) {
            CopyOutcome::Copied => Receipt::Copied,
            CopyOutcome::Unconfirmed => Receipt::Draft(Rejection::CopyFailed),
            CopyOutcome::Revoked => expired(),
        }
    }
    fn finish(
        mut self,
        text: String,
        deadline: Instant,
        pre_insert_hash: Option<[u8; 32]>,
    ) -> Option<Receipt> {
        self.clear_throttle();
        let allowed = self.verify();
        let claim = || PERMIT.claim(self.id, deadline);
        let wrote = self.wrote;
        let expired = || {
            if Instant::now() >= deadline {
                diag::record("delivery_rejected", &[("reason", "expired")]);
                eprintln!("chimein: delivery rejected reason=expired");
                Rejection::Expired.receipt(wrote)
            } else {
                Receipt::Cancelled
            }
        };
        let fallback = |receipt: Receipt, text: &str| {
            let Some(mtm) = MainThreadMarker::new() else {
                return receipt;
            };
            let board = NSPasteboard::generalPasteboard();
            let final_receipt = apply_fallback_copy(receipt, allowed, text, |value| {
                chimein_macos::text::copy_fallback(mtm, &board, value)
            });
            match final_receipt {
                Receipt::CopiedFallback(cause) => diag::record(
                    "delivery_fallback_copied",
                    &[("rejection", cause.as_str()), ("autocopied", "true")],
                ),
                Receipt::UncertainCopied => {
                    diag::record("delivery_uncertain", &[("autocopied", "true")])
                }
                Receipt::Draft(cause) => diag::record(
                    "delivery_fallback_failed",
                    &[("rejection", cause.as_str()), ("autocopied", "false")],
                ),
                Receipt::Uncertain => {
                    diag::record("delivery_uncertain", &[("autocopied", "false")])
                }
                Receipt::Denied => diag::record("delivery_denied", &[("reason", "protected")]),
                _ => {}
            }
            final_receipt
        };
        if let Some(host) = &self.host {
            if let Destination::Clipboard { generation, .. } = &host.target {
                self.changed |= !host.unchanged();
                let raw = self.copy_final(allowed, &text, expired, |text| {
                    chimein_macos::text::copy_final(
                        MainThreadMarker::new().unwrap(),
                        &NSPasteboard::generalPasteboard(),
                        *generation,
                        text,
                        claim,
                    )
                });
                return Some(fallback(raw, &text));
            }
        }
        if let Some(reason) = self.rejection(allowed, &text) {
            self.abort();
            return Some(fallback(reason, &text));
        }
        if (self.host.is_none() || self.remote.is_some()) && !claim() {
            self.abort();
            return Some(fallback(expired(), &text));
        }
        if let Some(mut edit) = self.local.take() {
            let r = edit.finish(Some(&text));
            practice::end(r, false);
            return Some(if r == Edit::Applied {
                Receipt::Entered
            } else {
                fallback(Receipt::Uncertain, &text)
            });
        }
        if !self.external {
            return Some(Receipt::Local);
        }
        let Some(h) = self.host.as_ref() else {
            return Some(fallback(Receipt::Draft(Rejection::UnverifiedTarget), &text));
        };
        if !h.unchanged() {
            self.abort();
            return Some(fallback(self.failed(), &text));
        }
        let Destination::Editor(target) = &h.target else {
            return Some(fallback(Receipt::Draft(Rejection::UnverifiedTarget), &text));
        };
        let remote = self.remote.is_some();
        let poll_text = if remote {
            text.clone()
        } else {
            target.prepared_text(&text).unwrap_or_else(|| text.clone())
        };
        let result = if remote {
            self.transmit(Op::Finish, text.clone())
        } else {
            target.write(&text, || h.unchanged(), claim)
        };
        let raw = match result {
            Edit::Applied => Receipt::Entered,
            Edit::Uncertain if !remote && target.pollable() => {
                let id = self.id;
                POLL.set(Some((id, self.host.take()?, poll_text, pre_insert_hash)));
                poll(id, 0, begin_poll_watch(id));
                return None;
            }
            Edit::Uncertain => Receipt::Uncertain,
            Edit::Interrupted | Edit::Guarded if remote => Receipt::Uncertain,
            Edit::Guarded => expired(),
            Edit::Unavailable => {
                diag::record(
                    "delivery_rejected",
                    &[("reason", "unavailable"), ("role", target.host.role())],
                );
                Rejection::Unavailable.receipt(self.wrote)
            }
            _ => self.failed(),
        };
        Some(fallback(raw, &text))
    }
}
type Poll = (u64, Box<External>, String, Option<[u8; 32]>);
thread_local! {static POLL:RefCell<Option<Poll>>=const{RefCell::new(None)};}
fn poll(id: u64, index: usize, watch: u64) {
    later(Duration::from_millis([90, 130, 160][index]), move |m| {
        if !poll_watch_active(id, watch)
            || !POLL.with_borrow(|p| p.as_ref().is_some_and(|(ticket, ..)| *ticket == id))
        {
            return;
        }
        let Some((_, host, text, pre_insert_hash)) = POLL.take() else {
            return;
        };
        let Destination::Editor(target) = &host.target else {
            WATCH_ID.set(0);
            return;
        };
        if boundary(false, || target.verified(&text)) {
            if !poll_watch_active(id, watch) {
                return;
            }
            WATCH_ID.set(0);
            if let Destination::Editor(target) = &host.target {
                let (pid, field) = target.host.learning_field();
                super::edit_learn::arm_verified_insertion(&text, pid, field, pre_insert_hash);
            }
            ENTERED.set(None);
            inform(id, Receipt::Entered)
        } else if index == 2 {
            WATCH_ID.set(0);
            ENTERED.set(None);
            let allowed = !ax::blocked();
            let board = NSPasteboard::generalPasteboard();
            let receipt = apply_fallback_copy(Receipt::Uncertain, allowed, &text, |value| {
                chimein_macos::text::copy_fallback(m, &board, value)
            });
            diag::record(
                "delivery_uncertain",
                &[
                    ("stage", "poll_timeout"),
                    (
                        "autocopied",
                        if receipt == Receipt::UncertainCopied {
                            "true"
                        } else {
                            "false"
                        },
                    ),
                ],
            );
            inform(id, receipt)
        } else {
            POLL.set(Some((id, host, text, pre_insert_hash)));
            poll(id, index + 1, watch)
        }
    })
}
pub fn revoke() {
    PERMIT.revoke();
    // Escape or lock can arrive between the shortcut snapshot and start.
    PENDING.take();
    invalidate_any_poll_watch();
}
fn take(id: u64) -> Option<Delivery> {
    CURRENT.with_borrow_mut(|d| {
        if d.as_ref().is_some_and(|v| v.id == id) {
            d.take()
        } else {
            None
        }
    })
}
fn stop(mut d: Delivery, r: Receipt) {
    PERMIT.cancel(d.id);
    shortcuts::listen_escape(false);
    d.abort();
    inform(d.id, r)
}
fn verify_later(id: u64) {
    later(Duration::from_millis(140), move |_| {
        if let Some(mut d) = take(id) {
            if d.verify() {
                CURRENT.set(Some(d));
                verify_later(id)
            } else {
                stop(d, Receipt::Denied)
            }
        }
    })
}
pub fn start(id: u64, live: bool, token: u64, sample: bool) {
    PERMIT.begin(id);
    store_caret(id, CaretContext::clipboard());
    on_main(move |m| {
        invalidate_any_poll_watch();
        if let Some(mut old) = CURRENT.take() {
            old.abort()
        }
        let pending = if token == 0 {
            None
        } else if token == SEQUENCE.get() {
            PENDING.take()
        } else {
            None
        };
        let origin = match pending {
            Some(PendingSnapshot::Denied) => {
                inform(id, Receipt::Denied);
                return;
            }
            Some(PendingSnapshot::Origin(origin)) => Some(origin),
            None if token != 0 => {
                inform(id, Receipt::Interrupted);
                return;
            }
            None => None,
        };
        match Delivery::open(m, id, origin, live, sample) {
            Ok(d) => {
                if d.external {
                    verify_later(id)
                }
                shortcuts::listen_escape(true);
                CURRENT.set(Some(d))
            }
            Err(r) => inform(id, r),
        }
    })
}
pub fn interrupt_practice() {
    let id = CURRENT.with_borrow(|d| d.as_ref().filter(|d| d.local.is_some()).map(|d| d.id));
    if let Some(d) = id.and_then(take) {
        stop(d, Receipt::Interrupted)
    }
}
pub fn idle() -> bool {
    CURRENT.with_borrow(Option::is_none)
}
fn schedule_flush(id: u64, generation: u64, delay: Duration) {
    later(delay, move |_| {
        if let Some(mut d) = take(id) {
            if d.flush_generation != generation {
                CURRENT.set(Some(d));
                return;
            }
            if !d.verify() {
                stop(d, Receipt::Denied);
                return;
            }
            let next =
                d.flush_remote_with(generation, Instant::now(), Delivery::apply_remote_update);
            CURRENT.set(Some(d));
            if let Some((next_gen, next_delay)) = next {
                schedule_flush(id, next_gen, next_delay);
            }
        }
    });
}
pub fn preview(id: u64, text: String) {
    on_main(move |_| {
        if let Some(mut d) = take(id) {
            match d.update(text) {
                Ok(scheduled) => {
                    CURRENT.set(Some(d));
                    if let Some((gen, delay)) = scheduled {
                        schedule_flush(id, gen, delay);
                    }
                }
                Err(r) => stop(d, r),
            }
        }
    })
}
pub fn cancel(id: u64) -> bool {
    let revoked = PERMIT.cancel(id);
    on_main(move |_| {
        // Finish can leave a delayed AX poll after CURRENT is gone. Drop that
        // watch so a late verified receipt cannot retain the entered field.
        invalidate_poll_watch(id);
        if let Some(d) = take(id) {
            stop(d, Receipt::Cancelled)
        }
    });
    revoked
}
fn session_caret(host: Option<&External>, local: bool) -> CaretContext {
    if let Some(host) = host {
        return match &host.target {
            Destination::Editor(target) => target.host.caret_context(),
            Destination::Clipboard { .. } => CaretContext::clipboard(),
        };
    }
    if local {
        practice::caret_context()
    } else {
        CaretContext::clipboard()
    }
}

pub fn finish_text(id: u64, text: &str, omit_trailing_period: bool) -> String {
    apply_trailing_punctuation(text, &caret_context(id), omit_trailing_period)
}

pub fn finish(id: u64, text: String, deadline: Instant, omit_trailing_period: bool) {
    on_main(move |_| {
        ENTERED.set(None);
        if let Some(d) = take(id) {
            shortcuts::listen_escape(false);
            let text = apply_trailing_punctuation(&text, &d.caret, omit_trailing_period);
            let (entered, inserted, pre_insert_hash) = match d.host.as_ref().map(|h| &h.target) {
                Some(Destination::Editor(target)) => {
                    let (pid, field) = target.host.learning_field();
                    let pre_hash = super::edit_learn::is_learn_enabled()
                        .then(|| ax::readable_value_hash(&field))
                        .flatten();
                    let expected = if d.remote.is_some() {
                        text.clone()
                    } else {
                        target.prepared_text(&text).unwrap_or_else(|| text.clone())
                    };
                    (Some((pid, field)), expected, pre_hash)
                }
                _ => (None, text.clone(), None),
            };
            let receipt = boundary(Some(Receipt::Uncertain), || {
                d.finish(text, deadline, pre_insert_hash)
            });
            PERMIT.cancel(id);
            if let Some(r) = receipt {
                if r == Receipt::Entered {
                    if let Some((pid, field)) = entered {
                        // Arm here. The UI task that receives the receipt is not
                        // the main thread, so a thread-local handoff is lost.
                        super::edit_learn::arm_verified_insertion(
                            &inserted,
                            pid,
                            field,
                            pre_insert_hash,
                        );
                    }
                }
                ENTERED.set(None);
                inform(id, r)
            }
        }
    })
}

/// Completes a 60-second duration-capped utterance: aborts any active host
/// composition without inserting and auto-copies to the clipboard for non-secure
/// external sessions.
pub fn finish_duration_cap(id: u64, text: String, omit_trailing_period: bool) {
    PERMIT.cancel(id);
    on_main(move |m| {
        invalidate_poll_watch(id);
        let (external, text) = if let Some(mut d) = take(id) {
            shortcuts::listen_escape(false);
            d.abort();
            let formatted = apply_trailing_punctuation(&text, &d.caret, omit_trailing_period);
            (d.external, formatted)
        } else {
            (true, text)
        };
        let allowed = !external || !ax::blocked();
        let receipt = if external {
            let board = NSPasteboard::generalPasteboard();
            apply_fallback_copy(
                Receipt::Draft(Rejection::DurationLimit),
                allowed,
                &text,
                |value| chimein_macos::text::copy_fallback(m, &board, value),
            )
        } else {
            Receipt::Draft(Rejection::DurationLimit)
        };
        diag::record(
            "delivery_duration_cap",
            &[(
                "autocopied",
                if matches!(receipt, Receipt::CopiedFallback(_)) {
                    "true"
                } else {
                    "false"
                },
            )],
        );
        inform(id, receipt);
    });
}

/// Handles a session write-permit timeout while awaiting host receipt: revokes
/// delivery and auto-copies the pending text to the clipboard unless a secure
/// boundary is active.
pub fn fallback_copy_on_timeout(id: u64, text: String, uncertain: bool) {
    PERMIT.cancel(id);
    on_main(move |m| {
        invalidate_poll_watch(id);
        let external = if let Some(mut d) = take(id) {
            shortcuts::listen_escape(false);
            d.abort();
            d.external
        } else {
            true
        };
        let allowed = !external || !ax::blocked();
        let raw = if uncertain {
            Receipt::Uncertain
        } else {
            Receipt::Draft(Rejection::Expired)
        };
        let board = NSPasteboard::generalPasteboard();
        let receipt = apply_fallback_copy(raw, allowed, &text, |value| {
            chimein_macos::text::copy_fallback(m, &board, value)
        });
        diag::record(
            "delivery_timeout",
            &[
                ("uncertain", if uncertain { "true" } else { "false" }),
                (
                    "autocopied",
                    if matches!(
                        receipt,
                        Receipt::CopiedFallback(_) | Receipt::UncertainCopied
                    ) {
                        "true"
                    } else {
                        "false"
                    },
                ),
            ],
        );
        inform(id, receipt);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PreviewRoute;
    use chimein_core::session::WRITE_PERMIT_LIMIT;

    #[test]
    fn timeout_distinguishes_unclaimed_finals_from_possible_writes() {
        let permit = Permit::new();
        for route in [PreviewRoute::Off, PreviewRoute::Caption] {
            permit.begin(1);
            assert_eq!(
                route.timeout_receipt(permit.cancel(1)),
                Receipt::Draft(Rejection::Expired)
            );
            assert!(!permit.claim(1, Instant::now() + WRITE_PERMIT_LIMIT));
            permit.begin(2);
            assert!(permit.claim(2, Instant::now() + WRITE_PERMIT_LIMIT));
            assert_eq!(route.timeout_receipt(permit.cancel(2)), Receipt::Uncertain);
        }
        for route in [PreviewRoute::Field, PreviewRoute::Pending(None)] {
            assert_eq!(route.timeout_receipt(true), Receipt::Uncertain);
        }
    }

    #[test]
    fn guard_labels_do_not_infer_a_specific_editor_or_claim_rollback() {
        for (reason, cause) in [
            ("input-source", Rejection::InputSource),
            ("key-down", Rejection::Activity),
            ("other-repeat", Rejection::Activity),
            ("click", Rejection::Activity),
            ("application-change", Rejection::UnverifiedTarget),
            ("ax-change", Rejection::UnverifiedTarget),
            ("target-or-route", Rejection::UnverifiedTarget),
            ("no-target", Rejection::UnverifiedTarget),
        ] {
            assert_eq!(Rejection::from_guard(reason), cause);
            assert_eq!(cause.receipt(true), Receipt::Uncertain);
            assert_eq!(cause.receipt(false), Receipt::Draft(cause));
        }
    }

    #[test]
    fn protection_at_finish_precedes_a_draft_or_unconfirmed_preview() {
        let mut d = Delivery {
            changed: true,
            ..Default::default()
        };
        assert_eq!(
            d.rejection(true, "final"),
            Some(Receipt::Draft(Rejection::UnverifiedTarget))
        );
        assert_eq!(d.rejection(false, "final"), Some(Receipt::Denied));
        d.unsafe_write = true;
        assert_eq!(d.rejection(true, "final"), Some(Receipt::Uncertain));
        assert_eq!(d.rejection(false, "final"), Some(Receipt::Denied));
    }

    #[test]
    fn clipboard_only_receives_the_processed_final_once_per_live_permit() {
        let permit = Permit::new();
        let contents = RefCell::new(Vec::new());
        let deadline = Instant::now() + WRITE_PERMIT_LIMIT;
        let mut d = Delivery {
            live: true,
            ..Default::default()
        };
        assert_eq!(d.update("preview".into()), Ok(None));
        assert!(!d.wrote);
        let finish = |id, text: &str| {
            d.copy_final(
                true,
                text,
                || Receipt::Cancelled,
                |value| {
                    if !permit.claim(id, deadline) {
                        return CopyOutcome::Revoked;
                    }
                    contents.borrow_mut().push(value.to_owned());
                    CopyOutcome::Copied
                },
            )
        };
        permit.begin(11);
        assert_eq!(finish(11, "Lisa 确认 API"), Receipt::Copied);
        assert_eq!(finish(11, "duplicate"), Receipt::Cancelled);
        permit.begin(12);
        permit.cancel(12);
        assert_eq!(finish(12, "cancelled"), Receipt::Cancelled);
        permit.begin(13);
        permit.revoke();
        assert_eq!(finish(13, "locked"), Receipt::Cancelled);
        permit.begin(14);
        assert_eq!(finish(11, "late"), Receipt::Cancelled);
        assert_eq!(finish(14, "第二句"), Receipt::Copied);
        assert_eq!(*contents.borrow(), ["Lisa 确认 API", "第二句"]);
    }

    #[test]
    fn clipboard_rejections_never_invoke_the_writer() {
        let check = |d: &Delivery, allowed, text: &str| {
            d.copy_final(
                allowed,
                text,
                || unreachable!(),
                |_| panic!("unexpected copy"),
            )
        };
        let mut d = Delivery::default();
        for text in ["", "  ", "invalid\0text"] {
            assert_eq!(
                check(&d, true, text),
                Receipt::Draft(Rejection::Unavailable)
            );
        }
        assert_eq!(check(&d, false, "protected"), Receipt::Denied);
        d.changed = true;
        assert_eq!(
            check(&d, true, "focus changed"),
            Receipt::Draft(Rejection::UnverifiedTarget)
        );
        d.changed = false;
        d.wrote = true;
        assert_eq!(check(&d, true, "preview written"), Receipt::Uncertain);
        d.wrote = false;
        d.unsafe_write = true;
        assert_eq!(check(&d, true, "receipt lost"), Receipt::Uncertain);
        assert_eq!(check(&d, false, "secure"), Receipt::Denied);
    }

    #[test]
    fn expired_or_failed_copy_is_a_recoverable_draft() {
        let d = Delivery::default();
        let permit = Permit::new();
        permit.begin(1);
        let expired = || Receipt::Draft(Rejection::Expired);
        assert_eq!(
            d.copy_final(true, "expired", expired, |_| {
                assert!(!permit.claim(1, Instant::now()));
                CopyOutcome::Revoked
            }),
            expired()
        );
        let attempts = Cell::new(0);
        assert_eq!(
            d.copy_final(true, "final", expired, |_| {
                attempts.set(attempts.get() + 1);
                CopyOutcome::Unconfirmed
            }),
            Receipt::Draft(Rejection::CopyFailed)
        );
        assert_eq!(attempts.get(), 1);
    }

    #[test]
    fn chimein_editor_outside_the_practice_pad_uses_external_capture() {
        assert_eq!(own_app_route(true, false), OwnAppRoute::Local);
        assert_eq!(own_app_route(true, true), OwnAppRoute::Local);
        assert_eq!(own_app_route(false, true), OwnAppRoute::Protected);
        assert_eq!(own_app_route(false, false), OwnAppRoute::External);
    }

    #[test]
    fn practice_pad_route_skips_the_blocked_accessibility_query() {
        let queried = Cell::new(false);
        let pad_focused = true;
        let blocked = !pad_focused && {
            queried.set(true);
            true
        };
        assert!(!queried.get());
        assert_eq!(own_app_route(pad_focused, blocked), OwnAppRoute::Local);

        let pad_focused = false;
        let blocked = !pad_focused && {
            queried.set(true);
            true
        };
        assert!(queried.get());
        assert_eq!(own_app_route(pad_focused, blocked), OwnAppRoute::Protected);
    }

    #[test]
    fn local_result_and_queued_finals() {
        let queue = |id| {
            PERMIT.begin(id);
            CURRENT.set(Some(Delivery {
                id,
                ..Delivery::default()
            }));
        };
        let finish =
            |id, text: &str, deadline| take(id).and_then(|d| d.finish(text.into(), deadline, None));
        let before = Instant::now() + WRITE_PERMIT_LIMIT;
        queue(300);
        assert_eq!(finish(300, "仅本地", before), Some(Receipt::Local));
        queue(301);
        PERMIT.cancel(301);
        assert_eq!(finish(301, "拒绝", before), Some(Receipt::Cancelled));
        queue(302);
        assert_eq!(
            finish(302, "逾期", Instant::now()),
            Some(Receipt::Draft(Rejection::Expired))
        );
        queue(304);
        assert_eq!(
            finish(304, "", before),
            Some(Receipt::Draft(Rejection::Unavailable))
        );
        queue(305);
        let mut previewed = take(305).unwrap();
        previewed.wrote = true;
        assert_eq!(
            previewed.finish("late".into(), Instant::now(), None),
            Some(Receipt::Uncertain)
        );
        queue(303);
        PERMIT.cancel(302);
        assert_eq!(finish(302, "迟到", before), None);
        assert_eq!(finish(303, "三点", before), Some(Receipt::Local));
        assert_eq!(finish(303, "重复", before), None);
    }

    #[test]
    fn inline_preview_throttles_rapid_revisions_and_drops_pending_on_abort() {
        let mut d = Delivery {
            id: 400,
            live: true,
            remote: Some("sess-1".into()),
            ..Delivery::default()
        };
        let mut sent = Vec::new();
        let t0 = Instant::now();

        // First partial emits immediately.
        assert_eq!(
            d.update_remote_with("今天".into(), t0, |_, text| sent.push(text)),
            None
        );
        assert_eq!(sent, ["今天"]);

        // Rapid revisions inside the 150 ms window schedule only one flush timer
        // and coalesce to the latest revised partial text.
        let scheduled = d
            .update_remote_with(
                "今天先不要，等利斯".into(),
                t0 + Duration::from_millis(30),
                |_, text| sent.push(text),
            )
            .expect("first deferred update should arm flush timer");
        assert_eq!(scheduled.1, Duration::from_millis(120));
        assert_eq!(
            d.update_remote_with(
                "今天先不要，等Lisa".into(),
                t0 + Duration::from_millis(80),
                |_, text| sent.push(text),
            ),
            None,
            "second deferred update reuses the already armed timer"
        );
        assert_eq!(sent, ["今天"]);

        // Flushing once the interval elapses delivers only the latest revised text.
        assert_eq!(
            d.flush_remote_with(scheduled.0, t0 + Duration::from_millis(150), |_, text| sent
                .push(text),),
            None
        );
        assert_eq!(sent, ["今天", "今天先不要，等Lisa"]);

        // Cancelling or finishing invalidates any pending deferred flush timer.
        let next = d
            .update_remote_with(
                "不应在取消后发送".into(),
                t0 + Duration::from_millis(180),
                |_, text| sent.push(text),
            )
            .expect("deferred update arms timer");
        d.clear_throttle();
        assert_eq!(
            d.flush_remote_with(next.0, t0 + Duration::from_secs(1), |_, text| sent
                .push(text),),
            None
        );
        assert_eq!(sent, ["今天", "今天先不要，等Lisa"]);
    }

    #[test]
    fn cancelled_poll_watch_rejects_a_late_entered_receipt() {
        WATCH.set(3);
        WATCH_ID.set(9);
        assert!(poll_watch_active(9, 3));
        invalidate_poll_watch(9);
        assert!(!poll_watch_active(9, 3));
        assert!(ENTERED.with_borrow(Option::is_none));
        assert!(POLL.with_borrow(Option::is_none));

        WATCH.set(4);
        WATCH_ID.set(10);
        invalidate_poll_watch(9);
        assert!(poll_watch_active(10, 4));
        invalidate_any_poll_watch();
        assert!(!poll_watch_active(10, 4));
    }

    #[test]
    fn caret_context_is_scoped_by_session_id() {
        store_caret(
            41,
            CaretContext {
                after_caret: Some("继续".into()),
                single_line_field: true,
            },
        );
        assert_eq!(finish_text(41, "先核对接口。", false), "先核对接口");
        // Another session must not inherit stale caret context from session 41.
        assert_eq!(finish_text(42, "先核对接口。", false), "先核对接口。");
        assert_eq!(finish_text(42, "先核对接口。", true), "先核对接口");
    }

    #[test]
    fn parallel_snapshot_denied_aborts_delivery_fail_closed() {
        SEQUENCE.set(77);
        PENDING.set(Some(PendingSnapshot::Denied));
        let taken = PENDING.take();
        assert!(matches!(taken, Some(PendingSnapshot::Denied)));
        // Fresh unchanged snapshot skips duplicate open re-verify, but secure input
        // or stale/changed state always forces full verification.
        assert!(should_skip_open_reverify(
            true,
            Duration::from_millis(5),
            false
        ));
        assert!(!should_skip_open_reverify(
            true,
            Duration::from_millis(5),
            true
        ));
        assert!(!should_skip_open_reverify(
            false,
            Duration::from_millis(5),
            false
        ));
        assert!(!should_skip_open_reverify(
            true,
            FRESH_SNAPSHOT_WINDOW,
            false
        ));
    }

    #[test]
    fn fallback_autocopy_copies_all_non_secure_failures_and_respects_all_five_boundaries() {
        // Every non-secure rejection auto-copies to clipboard when copy succeeds.
        for cause in [
            Rejection::UnverifiedTarget,
            Rejection::Activity,
            Rejection::InputSource,
            Rejection::Unavailable,
            Rejection::Expired,
            Rejection::DurationLimit,
            Rejection::CopyFailed,
        ] {
            let copied = RefCell::new(Vec::new());
            let receipt =
                apply_fallback_copy(Receipt::Draft(cause), true, "需要粘贴的文本", |t| {
                    copied.borrow_mut().push(t.to_owned());
                    true
                });
            assert_eq!(receipt, Receipt::CopiedFallback(cause));
            assert_eq!(*copied.borrow(), ["需要粘贴的文本"]);
        }

        // Uncertain writes also auto-copy so the user can paste immediately if missing.
        let copied = RefCell::new(Vec::new());
        assert_eq!(
            apply_fallback_copy(Receipt::Uncertain, true, "核对后再贴", |t| {
                copied.borrow_mut().push(t.to_owned());
                true
            }),
            Receipt::UncertainCopied
        );
        assert_eq!(*copied.borrow(), ["核对后再贴"]);

        // If NSPasteboard itself fails, fall back cleanly to 5-minute draft without claiming copied.
        assert_eq!(
            apply_fallback_copy(
                Receipt::Draft(Rejection::UnverifiedTarget),
                true,
                "粘贴板失败",
                |_| false
            ),
            Receipt::Draft(Rejection::CopyFailed)
        );
        assert_eq!(
            apply_fallback_copy(Receipt::Uncertain, true, "粘贴板失败", |_| false),
            Receipt::Uncertain
        );

        // Boundary 1: Secure Input / Password field -> NEVER copies.
        assert_eq!(
            apply_fallback_copy(
                Receipt::Draft(Rejection::UnverifiedTarget),
                false,
                "secret-password",
                |_| panic!("secure boundary must never copy")
            ),
            Receipt::Denied
        );
        assert_eq!(
            apply_fallback_copy(Receipt::Denied, true, "secret-password", |_| {
                panic!("denied receipt must never copy")
            }),
            Receipt::Denied
        );

        // Boundary 2: Cancelled -> NEVER copies.
        assert_eq!(
            apply_fallback_copy(Receipt::Cancelled, true, "cancelled", |_| {
                panic!("cancelled session must never copy")
            }),
            Receipt::Cancelled
        );

        // Boundary 3: Empty / whitespace-only / NUL -> NEVER touches clipboard.
        for empty in ["", "   ", "bad\0text"] {
            assert_eq!(
                apply_fallback_copy(
                    Receipt::Draft(Rejection::UnverifiedTarget),
                    true,
                    empty,
                    |_| panic!("empty/invalid text must never copy")
                ),
                Receipt::Draft(Rejection::Unavailable)
            );
        }

        // Boundary 5: Direct insertion succeeded (or Local / already Copied) -> NEVER overwrites clipboard.
        for untouched in [Receipt::Entered, Receipt::Local, Receipt::Copied] {
            assert_eq!(
                apply_fallback_copy(untouched, true, "already inserted", |_| {
                    panic!("direct insertion / local / copied must not invoke fallback copy")
                }),
                untouched
            );
        }
    }
}
