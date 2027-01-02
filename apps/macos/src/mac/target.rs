use chimein_core::input::{Edit, Insertion};
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::{CGEvent, CGEventFlags};
use std::{
    ops::Range,
    sync::atomic::{AtomicU64, Ordering},
    time::Instant,
};

#[derive(Default)]
pub struct Permit(AtomicU64);
impl Permit {
    pub const fn new() -> Self {
        Self(AtomicU64::new(0))
    }
    pub fn begin(&self, id: u64) {
        self.0.store(id, Ordering::SeqCst)
    }
    /// True only if this call revoked a still-unclaimed write.
    pub fn cancel(&self, id: u64) -> bool {
        id != 0
            && self
                .0
                .compare_exchange(id, 0, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
    }
    pub fn revoke(&self) {
        self.begin(0)
    }
    pub fn claim(&self, id: u64, deadline: Instant) -> bool {
        id != 0
            && self
                .0
                .compare_exchange(id, 0, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
            && Instant::now() < deadline
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    Inline,
    Direct,
    Web,
    Unicode,
}
impl Route {
    pub fn event(self) -> bool {
        matches!(self, Self::Web | Self::Unicode)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Capabilities {
    pub standard: bool,
    pub web: bool,
    pub single_line: bool,
    pub inline: bool,
    pub writable: bool,
    pub value_writable: bool,
    pub editable: Option<bool>,
    pub focused: Option<bool>,
    pub marked: bool,
    pub selection: Option<Range<usize>>,
    pub selected_empty: Option<bool>,
    pub count: Option<usize>,
}
impl Capabilities {
    fn common_eligible(&self) -> bool {
        self.focused != Some(false)
            && self.editable != Some(false)
            && self.selected_empty != Some(false)
            && !self.selection.as_ref().is_some_and(|s| {
                s.start != s.end
                    || s.start >= 100_000_000
                    || self.count.is_some_and(|n| s.start > n)
            })
            && !self.count.is_some_and(|n| n > 100_000_000)
    }

    pub(crate) fn non_inline_route(&self, readable: bool) -> Option<Route> {
        let explicit = self.editable == Some(true);
        let focused = self.focused == Some(true);
        if self.marked || !self.common_eligible() {
            return None;
        }
        if self.selection.is_some() && self.writable && readable && (self.standard || focused) {
            return Some(if self.web { Route::Web } else { Route::Direct });
        }
        (focused && (self.writable || explicit || self.standard && self.value_writable))
            .then_some(Route::Unicode)
    }

    fn route(&self, readable: bool) -> Option<Route> {
        let explicit = self.editable == Some(true);
        if !self.common_eligible() {
            return None;
        }
        if self.inline {
            // ChimeIn Inline owns its own Pinyin pre-edit and clears it atomically
            // during single-owner voice `Begin` arbitration (ADR-0005).
            return (self.standard || self.writable || explicit).then_some(Route::Inline);
        }
        self.non_inline_route(readable)
    }
}

const KEY_RETURN: u16 = 36;

fn is_disallowed_control(c: char, allow_newline: bool) -> bool {
    if allow_newline && c == '\n' {
        return false;
    }
    c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{f700}'..='\u{f8ff}')
}

fn collapse_newlines_to_space(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_break = false;
    for ch in text.chars() {
        if ch == '\n' {
            if !in_break {
                out.push(' ');
                in_break = true;
            }
        } else {
            in_break = false;
            out.push(ch);
        }
    }
    out
}

pub struct Packet(Vec<[CFRetained<CGEvent>; 2]>);
impl Packet {
    fn unicode_pair(text: &str) -> Option<[CFRetained<CGEvent>; 2]> {
        let units: Vec<_> = text.encode_utf16().take(8193).collect();
        if units.is_empty() || units.len() > 8192 {
            return None;
        }
        let pair = [
            CGEvent::new_keyboard_event(None, 0, true)?,
            CGEvent::new_keyboard_event(None, 0, false)?,
        ];
        for event in &pair {
            CGEvent::set_flags(Some(event), CGEventFlags::empty());
            unsafe {
                CGEvent::keyboard_set_unicode_string(Some(event), units.len() as _, units.as_ptr())
            }
            if Self::units(event) != units {
                return None;
            }
        }
        Some(pair)
    }

    fn shift_return_pair() -> Option<[CFRetained<CGEvent>; 2]> {
        let pair = [
            CGEvent::new_keyboard_event(None, KEY_RETURN, true)?,
            CGEvent::new_keyboard_event(None, KEY_RETURN, false)?,
        ];
        for event in &pair {
            CGEvent::set_flags(Some(event), CGEventFlags::MaskShift);
        }
        Some(pair)
    }

    fn new(text: &str) -> Option<Self> {
        if text.is_empty() || text.chars().any(|c| is_disallowed_control(c, false)) {
            return None;
        }
        if text.encode_utf16().take(8193).count() > 8192 {
            return None;
        }
        Some(Self(vec![Self::unicode_pair(text)?]))
    }

    fn new_multiline_web(text: &str) -> Option<Self> {
        if text.is_empty() || text.chars().any(|c| is_disallowed_control(c, true)) {
            return None;
        }
        if text.encode_utf16().take(8193).count() > 8192 {
            return None;
        }
        if !text.contains('\n') {
            return Self::new(text);
        }
        let mut pairs = Vec::new();
        for (idx, segment) in text.split('\n').enumerate() {
            if idx > 0 {
                pairs.push(Self::shift_return_pair()?);
            }
            if !segment.is_empty() {
                pairs.push(Self::unicode_pair(segment)?);
            }
        }
        (!pairs.is_empty()).then_some(Self(pairs))
    }

    fn units(event: &CGEvent) -> Vec<u16> {
        let mut n = 0;
        let mut units = vec![0u16; 8192];
        unsafe {
            CGEvent::keyboard_get_unicode_string(
                Some(event),
                units.len() as _,
                &mut n,
                units.as_mut_ptr(),
            )
        }
        units.truncate(n as usize);
        units
    }
    pub fn post(&self, pid: i32) {
        for pair in &self.0 {
            for e in pair {
                CGEvent::post_to_pid(pid, Some(e))
            }
        }
    }
}

pub trait Host {
    fn valid(&self) -> bool;
    fn capabilities(&self) -> Option<Capabilities>;
    fn read(&self, range: Range<usize>) -> Option<Vec<u16>>;
    fn can_post(&self) -> bool;
    fn post(&self, packet: &Packet);
    fn insert(&self, text: &str) -> bool;
}

#[derive(PartialEq, Eq)]
struct State {
    caps: Capabilities,
    route: Route,
    before: Option<Insertion>,
}
impl State {
    #[cfg(test)]
    fn capture(host: &impl Host) -> Option<Self> {
        Self::capture_with_inline(host, true)
    }

    fn capture_with_inline(host: &impl Host, allow_inline: bool) -> Option<Self> {
        if !host.valid() {
            return None;
        }
        let caps = host.capabilities()?;
        let before = match (&caps.selection, caps.count) {
            (Some(r), Some(n)) if r.is_empty() => {
                Insertion::capture(n, r.start, |range| host.read(range))
            }
            _ => None,
        };
        let route = if allow_inline {
            caps.route(before.is_some())?
        } else {
            caps.non_inline_route(before.is_some())?
        };
        Some(Self {
            caps,
            route,
            before,
        })
    }
}

pub struct Target<H> {
    pub host: H,
    state: State,
}
impl<H: Host> Target<H> {
    #[cfg(test)]
    pub fn capture(host: H) -> Option<Self> {
        let state = State::capture(&host)?;
        Some(Self { host, state })
    }

    /// Captures a target from an already-validated single-pass snapshot whose
    /// `Capabilities` were read during focus resolution, avoiding duplicate
    /// validation IPCs at activation. All later `matches()`, `verified()`, and
    /// `write()` calls still run full `Host::valid()` and `Host::capabilities()`.
    pub fn capture_from_capabilities(host: H, caps: Capabilities) -> Option<Self> {
        let before = match (&caps.selection, caps.count) {
            (Some(r), Some(n)) if r.is_empty() => {
                Insertion::capture(n, r.start, |range| host.read(range))
            }
            _ => None,
        };
        let route = caps.route(before.is_some())?;
        Some(Self {
            host,
            state: State {
                caps,
                route,
                before,
            },
        })
    }
    pub fn route(&self) -> Route {
        self.state.route
    }
    pub fn had_marked(&self) -> bool {
        self.state.caps.marked
    }
    /// Downgrades an unstarted `Route::Inline` target to its verified non-inline
    /// ADR-0003 delivery route (`Direct`, `Web`, or `Unicode`) when inline `Begin`
    /// fails. Returns `false` if the target changed, had marked text, or has no
    /// safe non-inline route.
    pub fn degrade_from_inline(&mut self) -> bool {
        if self.state.route != Route::Inline || self.state.caps.marked {
            return false;
        }
        let Some(fallback) = State::capture_with_inline(&self.host, false) else {
            return false;
        };
        if fallback.caps != self.state.caps || fallback.before != self.state.before {
            return false;
        }
        self.state = fallback;
        true
    }
    /// Re-snapshots an inline target immediately after `ChimeIn Inline` cleared
    /// its own Pinyin pre-edit during `Op::Begin` single-owner arbitration.
    pub fn refresh_after_inline_clear(&mut self) -> bool {
        if self.state.route != Route::Inline {
            return false;
        }
        let Some(next) = State::capture_with_inline(&self.host, true) else {
            return false;
        };
        if next.route != Route::Inline || next.caps.marked {
            return false;
        }
        self.state = next;
        true
    }
    pub fn matches(&self, original: bool) -> bool {
        if original {
            State::capture_with_inline(&self.host, self.state.route == Route::Inline).as_ref()
                == Some(&self.state)
        } else {
            self.host.valid()
        }
    }
    pub fn pollable(&self) -> bool {
        self.route().event() && self.state.before.is_some()
    }
    pub fn verified(&self, text: &str) -> bool {
        let Some(before) = &self.state.before else {
            return false;
        };
        if !self.host.valid() {
            return false;
        }
        let Some(c) = self.host.capabilities() else {
            return false;
        };
        let (Some(n), Some(r)) = (c.count, c.selection) else {
            return false;
        };
        r.is_empty()
            && !c.marked
            && c.focused != Some(false)
            && before.confirms(text, n, r.start, self.state.caps.web, |range| {
                self.host.read(range)
            })
    }
    pub fn prepared_text(&self, text: &str) -> Option<String> {
        if text.is_empty() || text.contains('\0') {
            return None;
        }
        if self.state.caps.single_line {
            let normalized = text.replace("\r\n", "\n");
            if normalized.chars().any(|c| is_disallowed_control(c, true)) {
                return None;
            }
            let collapsed = collapse_newlines_to_space(&normalized);
            return (!collapsed.trim().is_empty()).then_some(collapsed);
        }
        match self.route() {
            Route::Web => {
                let normalized = text.replace("\r\n", "\n");
                if normalized.chars().any(|c| is_disallowed_control(c, true)) {
                    return None;
                }
                Some(normalized)
            }
            Route::Direct => Some(text.replace("\r\n", "\n")),
            Route::Unicode => Some(text.to_owned()),
            Route::Inline => None,
        }
    }

    pub fn write(
        &self,
        text: &str,
        unchanged: impl FnOnce() -> bool,
        claim: impl FnOnce() -> bool,
    ) -> Edit {
        if self.route() == Route::Inline {
            return Edit::Unavailable;
        }
        let Some(prepared) = self.prepared_text(text) else {
            return Edit::Unavailable;
        };
        let packet = if self.route().event() {
            let built = if self.route() == Route::Web && !self.state.caps.single_line {
                Packet::new_multiline_web(&prepared)
            } else {
                Packet::new(&prepared)
            };
            let Some(p) = built.filter(|_| self.host.can_post()) else {
                return Edit::Unavailable;
            };
            Some(p)
        } else {
            None
        };
        if !self.matches(true) || !self.host.valid() || !unchanged() {
            return Edit::Interrupted;
        }
        if !claim() {
            return Edit::Guarded;
        }
        if let Some(packet) = packet {
            self.host.post(&packet);
            Edit::Uncertain
        } else if self.host.insert(&prepared) && self.verified(&prepared) {
            Edit::Applied
        } else {
            Edit::Uncertain
        }
    }
}

#[cfg(test)]
mod tests;
