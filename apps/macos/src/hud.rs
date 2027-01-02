//! Material 3 Expressive Light & Dark Floating Voice Capsule (`DESIGN.md` §§3-6).
//!
//! - Solid blue-white tonal pill in Light Mode (`#ffffff` + `#bfd6fa` border)
//! - Cobalt-slate tonal pill in Dark Mode (`#182234` + `#3c5d91` border)
//! - 7 rounded cobalt/teal waveform bars (`#0d9488` / `#2dd4bf` center harmonic peak)
//! - 160 ms Finishing delay so fast finals skip expansion cleanly
//! - Quiet exit without intrusive success checkmarks; Reduce Motion static fallback

use crate::theme::rgba_hex;
use chimein_core::i18n::{Locale, Strings};
use nsh_core::{
    canvas::{CanvasTextAlign, CanvasTextBaseline, LineCap},
    desktop::{WindowAttributes, WindowKind, WindowLevel, WindowPosition},
    element::desktop::{displays, open_window, window},
    prelude::*,
};
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Overlay {
    Wave,
    Live,
}

const WIDTH: f32 = 440.0;
const HEIGHT: f32 = 90.0;
const ROOM: f32 = 234.0;
const FONT: &str = "500 14px system-ui";
const LABEL: &str = "500 13px system-ui";
const HOLD: f32 = 0.85;
const SHRINK: f32 = 0.35;
const DELAY: f32 = 0.16;
const WAVE_WIDTH: f32 = 96.0;
const WAVE_HEIGHT: f32 = 34.0;
const LIVE_MIN: f32 = 132.0;
const PROGRESS_WIDTH: f32 = 154.0;
const PROGRESS_HEIGHT: f32 = 34.0;
const TEXT_LEFT: f32 = 36.0;
const TEXT_RIGHT: f32 = 14.0;
const LIVE_WIDTH: f32 = ROOM + TEXT_LEFT + TEXT_RIGHT;
const BAR_STEP: f32 = 5.6;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    Listening,
    Loading,
    Missing,
    NotReady,
    Finishing,
    Done,
    Cancelled,
    Failed,
    TimedOut,
    SilentExit,
    Copied,
    ReadyToPaste,
    CopiedFallback,
    UncertainCopied,
    CopyDraftFailed,
    CopyFailed,
    Protected,
    NeedsAccess,
    CheckTarget,
    DraftOnly,
    DurationWarning,
    DurationCapped,
}

impl Phase {
    pub fn notice(self, locale: Locale) -> Option<&'static str> {
        let s = Strings::new(locale);
        Some(match self {
            Self::Loading => s.loading_model(),
            Self::Missing => s.model_missing(),
            Self::NotReady => s.mic_not_ready(),
            Self::Copied => s.copied(),
            Self::ReadyToPaste => s.ready_to_paste(),
            Self::CopiedFallback => s.not_inserted_copied(),
            Self::UncertainCopied => s.unconfirmed_copied(),
            Self::CopyDraftFailed => s.copy_draft_failed(),
            Self::CopyFailed => s.copy_failed(),
            Self::Protected => s.protected_input(),
            Self::NeedsAccess => s.needs_accessibility(),
            Self::CheckTarget => s.check_before_pasting(),
            Self::DraftOnly => s.copy_draft_hint(),
            Self::TimedOut => s.timeout_no_final(),
            Self::DurationWarning => s.warning_10s(),
            Self::DurationCapped => s.duration_cap_draft(),
            Self::SilentExit => s.no_speech(),
            Self::Failed => s.mic_unavailable(),
            _ => return None,
        })
    }

    fn is_recovery_amber(self) -> bool {
        matches!(
            self,
            Self::CopiedFallback
                | Self::UncertainCopied
                | Self::CopyDraftFailed
                | Self::DraftOnly
                | Self::CheckTarget
                | Self::DurationWarning
                | Self::DurationCapped
        )
    }

    fn fade(self, has_caption: bool) -> (f32, f32) {
        match self {
            Self::Cancelled => (0.0, 0.16),
            Self::Done => (if has_caption { HOLD } else { 0.0 }, SHRINK),
            Self::Copied | Self::ReadyToPaste => (1.25, 0.30),
            Self::SilentExit => (1.10, 0.28),
            Self::CopiedFallback
            | Self::UncertainCopied
            | Self::CheckTarget
            | Self::DraftOnly
            | Self::CopyDraftFailed => (3.5, 0.34),
            _ => (2.10, 0.34),
        }
    }
}

#[derive(Default)]
struct Caption {
    fixed: String,
    tail: String,
    fixed_width: f32,
    width: f32,
    offset: f32,
}

impl Caption {
    fn layout(fixed: &str, tail: &str, measure: impl Fn(&str) -> f32) -> Self {
        let normalize = |s: &str| {
            s.replace("\r\n", " ")
                .replace(['\r', '\n', '\t', '\u{2028}', '\u{2029}'], " ")
        };
        let a = normalize(fixed);
        let text = format!("{}{}", a, normalize(tail));
        let start = text
            .grapheme_indices(true)
            .rev()
            .nth(159)
            .map_or(0, |(i, _)| i);
        let visible = &text[start..];
        let indices: Vec<_> = visible.grapheme_indices(true).map(|(i, _)| i).collect();
        let split = indices
            .iter()
            .copied()
            .find(|i| start + i >= a.len())
            .unwrap_or(visible.len());
        let (fixed, tail) = visible.split_at(split);
        let fixed_width = measure(fixed);
        let width = fixed_width + measure(tail);
        let mut offset = 0.0;
        if width > ROOM {
            let lo = indices.partition_point(|&i| measure(&visible[i..]) > ROOM);
            let mut pos = lo;
            while let Some(&i) = indices.get(pos) {
                let c = visible[i..].chars().next().unwrap();
                let in_word = c.is_ascii_alphabetic()
                    && visible[..i].ends_with(|c: char| c.is_ascii_alphabetic());
                if !in_word
                    && !c.is_ascii_punctuation()
                    && !"，。！？、：；）】》”…".contains(c)
                    && !c.is_whitespace()
                {
                    break;
                }
                pos += 1;
            }
            let suffix = indices
                .get(pos)
                .or_else(|| indices.get(lo))
                .map_or(0.0, |&i| measure(&visible[i..]));
            offset = (width - suffix.min(ROOM)).max(0.0);
        }
        Self {
            fixed: fixed.into(),
            tail: tail.into(),
            fixed_width,
            width,
            offset,
        }
    }
}

fn clamp(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}
fn smooth(x: f32) -> f32 {
    let t = clamp(x);
    t * t * (3.0 - 2.0 * t)
}
fn ease(x: f32) -> f32 {
    let t = clamp(x);
    clamp(1.0 - (1.0 + 7.0 * t) * (-7.0 * t).exp() + 0.007295 * t)
}
fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
fn voice_level(level: f32) -> f32 {
    let v = clamp(level);
    let gate = smooth((v - 0.025) / (0.12 - 0.025));
    gate * (v + 0.7 * v * (1.0 - v))
}

const WAVE_TRAVEL: f32 = 10.6;
const BADGE_TRAVEL: f32 = 8.4;
const WAVE_STEP: f32 = 0.044;
const CAPTION_STEP: f32 = 0.070;
const LEAD: f32 = 0.032;
const HISTORY: f32 = LEAD + 8.0 * WAVE_STEP + 0.12;

#[derive(Default)]
struct Envelope {
    shown: f32,
}

impl Envelope {
    fn update(&mut self, level: f32, dt: f32) -> f32 {
        let target = voice_level(level);
        let tau = if target > self.shown { 0.027 } else { 0.064 };
        self.shown = mix(self.shown, target, 1.0 - (-dt / tau).exp());
        if self.shown < 0.002 {
            self.shown = 0.0;
        }
        self.shown
    }
}

fn wave_travel(distance: f32) -> f32 {
    (0.46 + 0.54 * (distance * std::f32::consts::FRAC_PI_2).cos()) * WAVE_TRAVEL
}

struct Band {
    start: Instant,
    phase: Phase,
    reduced: bool,
    dark: bool,
    locale: Locale,
    ended: Option<f32>,
    released: Option<f32>,
    envelope: Envelope,
    samples: std::collections::VecDeque<(f32, f32)>,
    caption: Caption,
    layout: Option<Overlay>,
    ready: bool,
    painted: std::cell::Cell<bool>,
    revised: f32,
    old_offset: f32,
    width_from: f32,
    width_to: f32,
    growing_since: f32,
    notice_width: f32,
}

impl Band {
    fn new(reduced: bool, dark: bool, locale: Locale, layout: Option<Overlay>) -> Self {
        Self {
            start: Instant::now(),
            phase: Phase::Listening,
            reduced,
            dark,
            locale,
            ended: None,
            released: None,
            envelope: Envelope::default(),
            samples: Default::default(),
            caption: Caption::default(),
            layout,
            ready: false,
            painted: std::cell::Cell::new(false),
            revised: 0.0,
            old_offset: 0.0,
            width_from: LIVE_MIN,
            width_to: LIVE_MIN,
            growing_since: 0.0,
            notice_width: 0.0,
        }
    }

    fn time(&self) -> f32 {
        self.start.elapsed().as_secs_f32()
    }

    fn meter(&mut self, now: f32, v: f32) {
        if self.released.is_some() || !v.is_finite() {
            return;
        }
        let dt = self
            .samples
            .back()
            .map_or(0.032, |(t, _)| (now - t).max(0.0));
        let level = self.envelope.update(v, dt);
        self.samples.push_back((now, level));
        while self.samples.len() > 2 && self.samples[1].0 < now - HISTORY {
            self.samples.pop_front();
        }
    }

    fn amplitude(&self, t: f32) -> f32 {
        let Some(i) = self.samples.iter().rposition(|&(s, _)| s <= t) else {
            return 0.0;
        };
        let (at, v) = self.samples[i];
        if let Some(&(next, u)) = self.samples.get(i + 1) {
            mix(v, u, clamp((t - at) / (next - at).max(0.0001)))
        } else {
            v * (1.0 - smooth((t - at - 0.05) / 0.10))
        }
    }

    fn pulse(&self, now: f32, index: f32) -> f32 {
        let delay = if self.reduced {
            0.0
        } else if self.layout == Some(Overlay::Live) {
            (1.0 - index) * CAPTION_STEP
        } else {
            (3.0 - index) * WAVE_STEP
        };
        self.amplitude(now - LEAD - delay)
    }

    fn live_width(&self, now: f32) -> f32 {
        let t = (now - self.growing_since) / 0.24;
        if self.reduced || t >= 1.0 {
            self.width_to
        } else {
            mix(self.width_from, self.width_to, ease(t))
        }
    }

    fn scroll(&self, t: f32) -> f32 {
        mix(
            self.old_offset,
            self.caption.offset,
            if self.reduced {
                1.0
            } else {
                ease((t - self.revised) / 0.19)
            },
        )
    }

    fn revise(&mut self, now: f32, next: Caption) {
        if self.ended.is_some()
            || (self.caption.fixed == next.fixed && self.caption.tail == next.tail)
        {
            return;
        }
        let required = (TEXT_LEFT + next.width + TEXT_RIGHT).min(LIVE_WIDTH);
        if required > self.width_to {
            self.width_from = self.live_width(now);
            self.width_to = required;
            self.growing_since = now;
        }
        let old = self.scroll(now);
        self.old_offset = if (0.0..180.0).contains(&(next.offset - old)) {
            old
        } else {
            next.offset
        };
        self.caption = next;
        self.revised = now;
    }

    fn transition(&mut self, now: f32, phase: Phase) {
        if self.ended.is_some() {
            return;
        }
        self.phase = phase;
        self.released.get_or_insert(now);
        if phase != Phase::Finishing {
            self.ended = Some(now);
        }
    }

    fn expired(&self, now: f32) -> bool {
        let (delay, duration) = self.phase.fade(self.layout == Some(Overlay::Live));
        self.ended
            .is_some_and(|end| now - end >= delay + duration + 0.04)
    }

    fn primary_ink(&self, alpha: f32) -> Hsla {
        rgba_hex(if self.dark { 0xf1f5fb } else { 0x182436 }, alpha)
    }

    fn secondary_ink(&self, alpha: f32) -> Hsla {
        rgba_hex(if self.dark { 0x9fb0c9 } else { 0x4b5b73 }, alpha)
    }

    fn accent_color(&self, alpha: f32) -> Hsla {
        rgba_hex(if self.dark { 0x8ab4f8 } else { 0x0b57d0 }, alpha)
    }

    fn teal_color(&self, alpha: f32) -> Hsla {
        rgba_hex(if self.dark { 0x2dd4bf } else { 0x0d9488 }, alpha)
    }

    fn paint(&self, now: f32) -> Painter {
        let strings = Strings::new(self.locale);
        let after = self.ended.map_or(-1.0, |t| now - t);
        let (delay, duration) = self.phase.fade(self.layout == Some(Overlay::Live));
        let fade = smooth((after - delay) / duration);
        let alpha = smooth(now / 0.10) * (1.0 - fade);
        if alpha <= 0.0 || self.layout.is_none() {
            return Painter::new();
        }
        if !self.painted.replace(true) {
            timing!("hud_first_paint ready={}", self.ready);
        }
        let p = Painter::new().translate(WIDTH * 0.5, HEIGHT * 0.5);

        if let Some(title) = self.phase.notice(self.locale) {
            let w = (self.notice_width + 40.0).max(PROGRESS_WIDTH);
            let amber = self.phase.is_recovery_amber();
            let text_col = if amber {
                rgba_hex(if self.dark { 0xfbbf24 } else { 0xb45309 }, alpha)
            } else {
                self.primary_ink(alpha)
            };
            return body(
                p,
                w,
                PROGRESS_HEIGHT,
                PROGRESS_HEIGHT / 2.0,
                self.dark,
                amber,
                alpha,
            )
            .font(LABEL)
            .text_baseline(CanvasTextBaseline::Middle)
            .fill_color(text_col)
            .fill_text(title, -self.notice_width / 2.0, 0.0);
        }

        if self.phase == Phase::Listening && !self.ready && self.layout == Some(Overlay::Wave) {
            return body(
                p,
                WAVE_WIDTH,
                WAVE_HEIGHT,
                WAVE_HEIGHT / 2.0,
                self.dark,
                false,
                alpha,
            )
            .font(LABEL)
            .text_align(CanvasTextAlign::Center)
            .text_baseline(CanvasTextBaseline::Middle)
            .fill_color(self.secondary_ink(alpha))
            .fill_text(strings.preparing(), 0.0, 0.0);
        }

        let cancelling = self.phase == Phase::Cancelled;
        let quiet = self.released.map_or(0.0, |t| smooth((now - t) / 0.16));
        let progress = self.released.filter(|_| !cancelling).map_or(0.0, |t| {
            smooth((self.ended.unwrap_or(now) - t - DELAY) / 0.14)
        });
        let expand = if self.reduced {
            if progress >= 0.5 {
                1.0
            } else {
                0.0
            }
        } else {
            smooth(progress / 0.55)
        };
        let settled = smooth(after / 0.18);
        let waiting = progress * (1.0 - settled);
        let withdraw = progress + (1.0 - progress) * settled;
        let shrink = if self.reduced { 0.0 } else { fade };

        if self.layout == Some(Overlay::Live) {
            let line = self.live_width(now);
            let width = mix(
                mix(line, line.max(PROGRESS_WIDTH), expand),
                PROGRESS_HEIGHT,
                shrink,
            );
            let radius = PROGRESS_HEIGHT / 2.0;
            let p = rounded(
                body(p, width, PROGRESS_HEIGHT, radius, self.dark, false, alpha),
                width,
                PROGRESS_HEIGHT,
                radius,
            )
            .clip();
            let center = -width / 2.0 + 18.0;
            let p = self.bars(p, now, center, 1.0, quiet, withdraw.max(shrink), alpha);
            let p = spinner(
                p,
                center,
                now,
                self.reduced,
                self.accent_color(waiting * alpha),
            );
            let left = -width / 2.0 + TEXT_LEFT;
            let right = width / 2.0 - TEXT_RIGHT;
            let opacity = alpha
                * (1.0
                    - if cancelling {
                        smooth(after / 0.13)
                    } else {
                        smooth((after - HOLD) / 0.24)
                    });
            if left >= right || opacity <= 0.0 {
                return p;
            }
            let x = left - self.scroll(now);
            let ink = opacity * (1.0 - smooth(waiting / 0.55));
            let p = p
                .begin_path()
                .rect(rect(left, -15.0, right, 15.0))
                .clip()
                .font(FONT)
                .text_baseline(CanvasTextBaseline::Middle);
            let p = if self.caption.fixed.is_empty() && self.caption.tail.is_empty() {
                let hint = if self.ready {
                    strings.listening()
                } else {
                    strings.preparing()
                };
                p.fill_color(self.secondary_ink(ink))
                    .fill_text(hint, left, 0.0)
            } else {
                p.fill_color(self.primary_ink(ink))
                    .fill_text(&self.caption.fixed, x, 0.0)
                    .fill_color(self.secondary_ink(ink))
                    .fill_text(&self.caption.tail, x + self.caption.fixed_width, 0.0)
            };
            if waiting > 0.5 {
                p.fill_color(self.secondary_ink(opacity * smooth((waiting - 0.5) / 0.5)))
                    .fill_text(strings.transcribing(), left, 0.0)
            } else {
                p
            }
        } else {
            let enter = if self.reduced {
                1.0
            } else {
                ease((now - 0.05) / 0.25)
            };
            let height = mix(WAVE_HEIGHT, PROGRESS_HEIGHT, expand);
            let width = mix(mix(WAVE_WIDTH, PROGRESS_WIDTH, expand), height, shrink);
            let p = body(p, width, height, height / 2.0, self.dark, false, alpha);
            let p = self.bars(p, now, 0.0, enter, quiet, withdraw, alpha);
            let a = alpha * smooth((progress - 0.5) / 0.5) * (1.0 - settled);
            if a <= 0.0 {
                return p;
            }
            let center = -width / 2.0 + 21.0;
            spinner(p, center, now, self.reduced, self.accent_color(a))
                .font(LABEL)
                .text_baseline(CanvasTextBaseline::Middle)
                .fill_color(self.primary_ink(a))
                .fill_text(strings.transcribing(), center + 16.0, 0.0)
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn bars(
        &self,
        mut p: Painter,
        now: f32,
        cx: f32,
        enter: f32,
        quiet: f32,
        withdraw: f32,
        alpha: f32,
    ) -> Painter {
        p = p.line_width(2.5).line_cap(LineCap::Round);
        let live = self.layout == Some(Overlay::Live);
        // DESIGN.md §5: 7 rounded bars in Wave mode, 3 compact bars in Live Caption badge
        let (side, spacing, rest) = if live {
            (1i32, 4.4 * (1.0 - 0.6 * withdraw), 1.0 - 0.7 * quiet)
        } else {
            (3i32, BAR_STEP * (1.0 - withdraw), 1.2)
        };
        for i in -side..=side {
            let d = i as f32;
            let u = d.abs() / (side as f32).max(1.0);
            let travel = if live {
                (1.0 - d.abs() * 0.22) * BADGE_TRAVEL
            } else {
                wave_travel(u) * enter
            };
            let h = rest + travel * self.pulse(now, d) * (1.0 - quiet);
            let x = cx + d * spacing;
            let a = alpha * (0.96 - 0.28 * u) * enter * (1.0 - withdraw);
            if a > 0.0 {
                // Center harmonic peak accented in Acoustic Teal (#0d9488 / #2dd4bf)
                let col = if i == 0 {
                    self.teal_color(a)
                } else {
                    self.accent_color(a)
                };
                p = p
                    .begin_path()
                    .move_to(x, -h)
                    .line_to(x, h)
                    .stroke_color(col)
                    .stroke();
            }
        }
        p
    }
}

fn rect(l: f32, t: f32, r: f32, b: f32) -> Bounds<Points> {
    Bounds::from_corners(point(px(l), px(t)), point(px(r), px(b)))
}

fn rounded(p: Painter, w: f32, h: f32, radius: f32) -> Painter {
    p.begin_path()
        .round_rect(rect(-w / 2.0, -h / 2.0, w / 2.0, h / 2.0), px(radius))
}

fn body(
    mut p: Painter,
    width: f32,
    height: f32,
    radius: f32,
    dark: bool,
    amber: bool,
    a: f32,
) -> Painter {
    let fill_hex = match (dark, amber) {
        (false, false) => 0xffffff,
        (false, true) => 0xfefce8,
        (true, false) => 0x182234,
        (true, true) => 0x2a2315,
    };
    let border_hex = match (dark, amber) {
        (false, false) => 0xbfd6fa,
        (false, true) => 0xf59e0b,
        (true, false) => 0x3c5d91,
        (true, true) => 0xfbbf24,
    };
    let shadow_col = if dark {
        rgba_hex(0x000000, 0.48 * a)
    } else {
        rgba_hex(0x0b57d0, 0.16 * a)
    };
    p = rounded(p.save(), width, height, radius)
        .shadow(shadow_col, px(12.0), point(px(0.0), px(4.0)))
        .fill_color(rgba_hex(fill_hex, a))
        .fill()
        .restore();
    rounded(p, width, height, radius)
        .stroke_color(rgba_hex(border_hex, 0.92 * a))
        .line_width(1.0)
        .stroke()
}

fn spinner(p: Painter, x: f32, t: f32, reduced: bool, color: Hsla) -> Painter {
    if color.a <= 0.0 {
        return p;
    }
    let start = if reduced {
        -std::f32::consts::FRAC_PI_2
    } else {
        t * 5.8
    };
    p.begin_path()
        .arc(x, 0.0, 6.2, start, start + 4.45)
        .line_cap(LineCap::Round)
        .line_width(1.9)
        .stroke_color(color)
        .stroke()
}

#[derive(Default)]
pub struct Hud {
    scene: Rc<RefCell<Option<Band>>>,
    locale: Rc<RefCell<Locale>>,
    frame: Rc<RefCell<Option<Signal<u64>>>>,
}

impl Hud {
    pub fn new(locale: Locale) -> Self {
        Self {
            scene: Rc::new(RefCell::new(None)),
            locale: Rc::new(RefCell::new(locale)),
            frame: Rc::new(RefCell::new(None)),
        }
    }

    /// Triggers an immediate canvas redraw on the next UI frame instead of
    /// waiting for the 16 ms (or 100 ms Reduce Motion) animation timer tick.
    fn bump(&self) {
        if let Some(frame) = *self.frame.borrow() {
            frame.set(frame.get_untracked().wrapping_add(1));
        }
    }

    pub fn set_locale(&self, locale: Locale) {
        *self.locale.borrow_mut() = locale;
        if let Some(band) = self.scene.borrow_mut().as_mut() {
            band.locale = locale;
            if let Some(label) = band.phase.notice(locale) {
                band.notice_width = measure_text(LABEL, label).0;
            }
        }
    }

    pub fn begin(&self, layout: Option<Overlay>, dark: bool) {
        let locale = *self.locale.borrow();
        let already_open = self
            .scene
            .replace(Some(Band::new(reduce_motion(), dark, locale, layout)))
            .is_some();
        if already_open {
            self.bump();
            return;
        }
        let mut attrs = WindowAttributes::default();
        attrs.level = Some(WindowLevel::AboveDock);
        let frame = signal(0u64);
        self.frame.replace(Some(frame));
        let paint = self.scene.clone();
        let pos = position();
        let overlay = window()
            .id("chimein-hud")
            .kind(WindowKind::Overlay)
            .title("ChimeIn HUD")
            .default_size(size(px(WIDTH), px(HEIGHT)))
            .default_position(pos)
            .attributes(attrs)
            .content(move || {
                let scene = paint.clone();
                canvas(move || {
                    frame.get();
                    let s = scene.borrow();
                    s.as_ref().map_or_else(Painter::new, |b| b.paint(b.time()))
                })
                .w(px(WIDTH))
                .h(px(HEIGHT))
            });
        let Some(handle) = open_window(overlay) else {
            eprintln!("chimein: open_window(chimein-hud) returned None (overlay unavailable)");
            self.scene.replace(None);
            self.frame.replace(None);
            return;
        };
        let scene = self.scene.clone();
        let frame_slot = self.frame.clone();
        spawn(async move {
            loop {
                let reduced = {
                    let current = scene.borrow();
                    let Some(band) = current.as_ref() else { break };
                    if band.expired(band.time()) {
                        break;
                    }
                    band.reduced
                };
                timer(Duration::from_millis(if reduced { 100 } else { 16 })).await;
                frame.set(frame.get_untracked().wrapping_add(1));
            }
            scene.replace(None);
            frame_slot.replace(None);
            handle.close();
        });
    }

    pub fn resolve(&self, layout: Option<Overlay>) {
        if let Some(b) = self.scene.borrow_mut().as_mut() {
            if b.layout.is_none() && b.ended.is_none() {
                b.layout = layout;
            }
        }
        self.bump();
    }

    pub fn ready(&self) {
        if let Some(b) = self.scene.borrow_mut().as_mut() {
            b.ready = true;
        }
        self.bump();
    }

    pub fn meter(&self, v: f32) {
        if let Some(b) = self.scene.borrow_mut().as_mut() {
            b.meter(b.time(), v);
        }
    }

    pub fn preview(&self, fixed: &str, tail: &str) {
        let mut current = self.scene.borrow_mut();
        let Some(b) = current.as_mut() else { return };
        if b.ended.is_some() || b.layout != Some(Overlay::Live) {
            return;
        }
        b.revise(
            b.time(),
            Caption::layout(fixed, tail, |s| measure_text(FONT, s).0),
        );
    }

    pub fn phase(&self, phase: Phase, dark: bool) {
        let locale = *self.locale.borrow();
        if phase.notice(locale).is_some() {
            self.begin(Some(Overlay::Wave), dark);
        }
        if let Some(b) = self.scene.borrow_mut().as_mut() {
            if let Some(label) = phase.notice(locale) {
                b.notice_width = measure_text(LABEL, label).0;
            }
            b.transition(b.time(), phase);
        }
    }
}

fn position() -> WindowPosition {
    let pointer = crate::mac::pointer();
    let screens = displays();
    let display = screens
        .iter()
        .find(|d| {
            let b = d.bounds;
            pointer.is_some_and(|(x, y)| {
                x >= b.origin.x.0
                    && x < b.origin.x.0 + b.size.width.0
                    && y >= b.origin.y.0
                    && y < b.origin.y.0 + b.size.height.0
            })
        })
        .or_else(|| screens.iter().find(|d| d.primary));
    let Some(display) = display else {
        return WindowPosition::Center;
    };
    let b = display.visible_bounds;
    WindowPosition::At(point(
        px((b.origin.x.0 + (b.size.width.0 - WIDTH) * 0.5).round()),
        px((b.origin.y.0 + b.size.height.0 - HEIGHT - 16.0).round()),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nsh_core::canvas::{CanvasOp, Drawing, PathOp};

    fn caption(a: &str, b: &str) -> Caption {
        Caption::layout(a, b, |text| text.graphemes(true).count() as f32 * 10.0)
    }

    fn texts(d: &Drawing) -> Vec<&str> {
        d.ops
            .iter()
            .filter_map(|op| match op {
                CanvasOp::FillText { text, .. } if !text.is_empty() => Some(text.as_ref()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn wave_renders_seven_bars_and_responds_to_audio() {
        let mut b = Band::new(false, false, Locale::En, Some(Overlay::Wave));
        assert_eq!(texts(&b.paint(0.3).finish()), ["Preparing…"]);
        b.ready = true;
        let quiet = b.paint(0.5).finish();
        let line_count = quiet
            .ops
            .iter()
            .filter(|op| matches!(op, CanvasOp::Path(PathOp::LineTo(..))))
            .count();
        assert_eq!(
            line_count, 7,
            "DESIGN.md specifies 7 rounded bars in Wave mode"
        );
        assert!(texts(&quiet).is_empty());

        b.meter(0.53, 0.85);
        assert_ne!(b.paint(0.62).finish(), quiet);
        b.transition(0.70, Phase::Done);
        assert!(b.expired(1.15));
        assert!(b.paint(1.15).finish().ops.is_empty());
    }

    #[test]
    fn finishing_delays_160ms_so_fast_results_skip_expansion() {
        for dark in [false, true] {
            let mut b = Band::new(false, dark, Locale::En, Some(Overlay::Wave));
            b.transition(1.0, Phase::Finishing);
            assert!(!texts(&b.paint(1.14).finish()).contains(&"Transcribing…"));
            assert!(texts(&b.paint(1.45).finish()).contains(&"Transcribing…"));
            b.transition(1.50, Phase::Done);
            assert!(b.expired(2.0));
        }
    }

    #[test]
    fn language_change_keeps_the_current_scene_and_caption() {
        let hud = Hud::new(Locale::En);
        let mut band = Band::new(false, false, Locale::En, Some(Overlay::Live));
        band.revise(0.1, caption("Lisa", " 的 API"));
        band.transition(1.0, Phase::Finishing);
        let start = band.start;
        hud.scene.replace(Some(band));
        for locale in [Locale::ZhHans, Locale::En] {
            hud.set_locale(locale);
            let scene = hud.scene.borrow();
            let band = scene.as_ref().unwrap();
            assert_eq!(band.start, start);
            assert_eq!(band.phase, Phase::Finishing);
            assert_eq!(band.locale, locale);
            assert_eq!(band.caption.fixed, "Lisa");
            assert_eq!(band.caption.tail, " 的 API");
        }
    }

    #[test]
    fn bilingual_notices_and_reduced_motion_work_cleanly() {
        for locale in [Locale::ZhHans, Locale::En] {
            let mut b = Band::new(true, true, locale, Some(Overlay::Wave));
            b.notice_width = 140.0;
            b.transition(0.0, Phase::DraftOnly);
            assert_eq!(
                texts(&b.paint(0.5).finish()),
                [Phase::DraftOnly.notice(locale).unwrap()]
            );
            assert!(!b.expired(3.0));
            assert!(b.expired(4.0));
        }

        let mut rm = Band::new(true, false, Locale::ZhHans, Some(Overlay::Live));
        rm.revise(0.2, caption(&"字".repeat(56), "API"));
        assert_eq!(rm.scroll(0.2), rm.caption.offset);
    }

    #[test]
    fn automatic_copy_has_distinct_bilingual_receipts() {
        for (locale, success, fallback, uncertain, failure) in [
            (
                Locale::En,
                "Copied · Ready to paste",
                "Not inserted · Copied (⌘V to paste)",
                "Unconfirmed · Copied (check field before pasting)",
                "Copy failed · Draft kept for 5 min",
            ),
            (
                Locale::ZhHans,
                "已复制，可直接粘贴",
                "未能直接写入，已复制到剪贴板（⌘V 粘贴）",
                "写入未确认，已复制（粘贴前请核对输入框）",
                "复制失败 · 草稿保留 5 分钟",
            ),
        ] {
            for (phase, text, amber) in [
                (Phase::ReadyToPaste, success, false),
                (Phase::CopiedFallback, fallback, true),
                (Phase::UncertainCopied, uncertain, true),
                (Phase::CopyDraftFailed, failure, true),
            ] {
                let mut band = Band::new(false, false, locale, Some(Overlay::Wave));
                band.transition(0., phase);
                assert_eq!(texts(&band.paint(0.5).finish()), [text]);
                assert_eq!(phase.is_recovery_amber(), amber);
            }
        }
    }

    #[test]
    fn recovery_notices_point_to_copy_only_when_nothing_was_written() {
        for (locale, copy, check, timeout) in [
            (
                Locale::En,
                "Copy draft from menu bar (5 min)",
                "Check original field before pasting",
                "Timed out",
            ),
            (
                Locale::ZhHans,
                "5 分钟内从菜单栏复制草稿",
                "粘贴前请先核对原输入框",
                "处理超时",
            ),
        ] {
            for (phase, hint) in [
                (Phase::DraftOnly, copy),
                (Phase::CheckTarget, check),
                (Phase::TimedOut, timeout),
            ] {
                let mut band = Band::new(false, false, locale, Some(Overlay::Wave));
                band.transition(0., phase);
                let frame = band.paint(0.5).finish();
                let labels = texts(&frame);
                assert_eq!(labels.len(), 1);
                assert!(labels[0].contains(hint));
                assert_eq!(labels[0].contains(copy), phase == Phase::DraftOnly);
                assert_ne!(labels[0], Strings::new(locale).mic_unavailable());
            }
        }
    }

    #[test]
    fn caption_preserves_grapheme_boundaries_on_emoji_and_mixed_text() {
        let c = caption("e", "\u{301}🤝");
        assert_eq!(c.fixed, "e\u{301}");
        assert_eq!(c.tail, "🤝");
        let long = caption("请 Lisa 确认一下 ", "API backward compatibility");
        assert_eq!(
            format!("{}{}", long.fixed, long.tail),
            "请 Lisa 确认一下 API backward compatibility"
        );
    }
}
