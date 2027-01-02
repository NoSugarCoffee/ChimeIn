//! Pure incremental live-preview stabilization, windowing, and inline update throttling.
//!
//! Keeps streaming state transitions, prefix revision, pause-aware window rolling,
//! and 120–180 ms IMK `setMarkedText` throttling deterministic and OS-agnostic.

use std::time::{Duration, Instant};

/// Audio sample rate expected by all local ASR engines (16 kHz mono f32).
pub const SAMPLE_RATE_HZ: usize = 16_000;

/// Throttle interval for external `ChimeIn Inline` IMK `setMarkedText` updates.
/// Sits in the middle of the 120–180 ms target window to prevent DOM/IME churn
/// in web and Electron editors while keeping visual updates snappy.
pub const INLINE_PREVIEW_THROTTLE: Duration = Duration::from_millis(150);

/// Minimum accumulated speech audio before running the first Qwen3-ASR partial decode (700 ms).
pub const INCREMENTAL_MIN_INITIAL_SAMPLES: usize = SAMPLE_RATE_HZ * 700 / 1000;

/// Minimum additional audio before running each subsequent partial decode (400 ms).
pub const INCREMENTAL_MIN_STEP_SAMPLES: usize = SAMPLE_RATE_HZ * 400 / 1000;

/// Minimum elapsed time between consecutive incremental decode starts (350 ms).
pub const INCREMENTAL_MIN_INTERVAL: Duration = Duration::from_millis(350);

/// Active preview window length at which long utterances roll into a locked prefix (14 s).
pub const INCREMENTAL_WINDOW_ROLL_TRIGGER: usize = SAMPLE_RATE_HZ * 14;

/// Relative search range `[8 s, 12 s]` inside a rolling window for the quietest split point.
pub const INCREMENTAL_ROLL_SEARCH_START: usize = SAMPLE_RATE_HZ * 8;
pub const INCREMENTAL_ROLL_SEARCH_END: usize = SAMPLE_RATE_HZ * 12;

/// Frame size used to locate the lowest-RMS pause when rolling a long window (160 ms).
pub const INCREMENTAL_PAUSE_FRAME_SAMPLES: usize = SAMPLE_RATE_HZ * 160 / 1000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThrottleDecision {
    /// Identical to the last emitted text with no newer revision to send.
    Ignore,
    /// Emit this text to the inline IMK helper immediately.
    EmitNow(String),
    /// Coalesced as pending; caller should flush after this remaining delay.
    Defer(Duration),
}

/// Time-based coalescing throttle for external IMK `setMarkedText` updates.
///
/// The first non-empty update emits immediately; subsequent rapid revisions
/// within `interval` are coalesced to the latest text and flushed once the
/// window elapses. Calling [`Self::clear`] on finish or cancel discards any
/// deferred update so stale previews can never land after termination.
#[derive(Clone, Debug)]
pub struct PreviewThrottle {
    interval: Duration,
    last_sent_at: Option<Instant>,
    last_sent_text: String,
    pending: Option<String>,
}

impl Default for PreviewThrottle {
    fn default() -> Self {
        Self::new(INLINE_PREVIEW_THROTTLE)
    }
}

impl PreviewThrottle {
    pub fn new(interval: Duration) -> Self {
        Self {
            interval,
            last_sent_at: None,
            last_sent_text: String::new(),
            pending: None,
        }
    }

    pub fn interval(&self) -> Duration {
        self.interval
    }

    pub fn has_pending(&self) -> bool {
        self.pending.is_some()
    }

    pub fn submit(&mut self, text: String, now: Instant) -> ThrottleDecision {
        // Empty revisions must not start the throttle clock or clear marked text.
        if text.trim().is_empty() {
            return ThrottleDecision::Ignore;
        }
        if self.pending.is_none() && self.last_sent_at.is_some() && self.last_sent_text == text {
            return ThrottleDecision::Ignore;
        }
        match self.last_sent_at {
            None => {
                self.last_sent_at = Some(now);
                self.last_sent_text = text.clone();
                self.pending = None;
                ThrottleDecision::EmitNow(text)
            }
            Some(prev) => {
                let elapsed = now.saturating_duration_since(prev);
                if elapsed >= self.interval {
                    self.pending = None;
                    if self.last_sent_text == text {
                        ThrottleDecision::Ignore
                    } else {
                        self.last_sent_at = Some(now);
                        self.last_sent_text = text.clone();
                        ThrottleDecision::EmitNow(text)
                    }
                } else {
                    let remaining = self.interval - elapsed;
                    if self.last_sent_text == text {
                        // A revision returned to what is already displayed; drop any older pending text.
                        self.pending = None;
                        return ThrottleDecision::Ignore;
                    }
                    self.pending = Some(text);
                    ThrottleDecision::Defer(remaining)
                }
            }
        }
    }

    /// Returns the latest coalesced text if the throttle interval has elapsed.
    pub fn take_ready(&mut self, now: Instant) -> Option<String> {
        self.pending.as_ref()?;
        if let Some(prev) = self.last_sent_at {
            if now.saturating_duration_since(prev) < self.interval {
                return None;
            }
        }
        let next = self.pending.take()?;
        if next.trim().is_empty() || next == self.last_sent_text {
            return None;
        }
        self.last_sent_at = Some(now);
        self.last_sent_text = next.clone();
        Some(next)
    }

    /// Remaining wait before a pending update becomes ready, if any.
    pub fn remaining_delay(&self, now: Instant) -> Option<Duration> {
        self.pending.as_ref()?;
        let Some(prev) = self.last_sent_at else {
            return Some(Duration::ZERO);
        };
        let elapsed = now.saturating_duration_since(prev);
        Some(self.interval.saturating_sub(elapsed))
    }

    /// Discards any pending deferred preview without touching the sent history.
    pub fn clear(&mut self) {
        self.pending = None;
    }
}

/// Stabilized live preview split into visually confirmed (`fixed`) and
/// tentative (`tail`) spans for the HUD capsule and inline `setMarkedText`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewUpdate {
    pub fixed: String,
    pub tail: String,
}

impl PreviewUpdate {
    pub fn full_text(&self) -> String {
        let mut out = String::with_capacity(self.fixed.len() + self.tail.len());
        out.push_str(&self.fixed);
        out.push_str(&self.tail);
        out
    }
}

/// LocalAgreement-2 stabilizer for windowed incremental Qwen3-ASR decoding.
///
/// Supports:
/// - Confirming the longest common prefix across consecutive hypotheses (`fixed`)
///   while rendering the newer suffix as tentative (`tail`).
/// - Local prefix revision: when later acoustic context revises earlier characters
///   in the active window (e.g. phonetic Chinese corrected to an English term),
///   `fixed` cleanly updates to reflect the revised text.
/// - Long-utterance prefix locking via [`Self::lock_segment`] when the preview
///   window rolls forward past 14 seconds.
#[derive(Clone, Debug, Default)]
pub struct IncrementalPreviewStabilizer {
    locked_prefix: String,
    last_window_hypothesis: String,
    last_emitted: Option<PreviewUpdate>,
    /// One punctuation or final-character bounce is held so the caption does not flicker.
    held_revision: bool,
}

impl IncrementalPreviewStabilizer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn locked_prefix(&self) -> &str {
        &self.locked_prefix
    }

    /// Locks a completed earlier window segment before advancing `window_start`.
    /// Completed window text keeps its punctuation; only live partials hide a
    /// trailing mark that may still bounce.
    pub fn lock_segment(&mut self, raw_segment: &str) {
        let cleaned = raw_segment.trim();
        if !cleaned.is_empty() {
            append_segment(&mut self.locked_prefix, cleaned);
        }
        self.last_window_hypothesis.clear();
        self.held_revision = false;
    }

    /// Processes a new partial decode of the current active window and returns
    /// an updated `(fixed, tail)` pair if the user-visible preview changed.
    pub fn push_partial(&mut self, raw: &str) -> Option<PreviewUpdate> {
        let normalized = normalize_partial(raw);
        if normalized.is_empty() {
            return None;
        }
        let lcp_len = if self.last_window_hypothesis.is_empty() {
            0
        } else {
            common_prefix_boundary(&self.last_window_hypothesis, normalized)
        };
        let window_fixed = &normalized[..lcp_len];
        let window_tail = strip_leading_preview_punct(&normalized[lcp_len..]);

        let mut fixed = self.locked_prefix.clone();
        let tail = if !window_fixed.is_empty() {
            append_segment(&mut fixed, window_fixed);
            window_tail.to_owned()
        } else if !fixed.is_empty() && needs_ascii_space(&fixed, window_tail) {
            fixed.push(' ');
            window_tail.to_owned()
        } else {
            window_tail.to_owned()
        };

        self.last_window_hypothesis.clear();
        self.last_window_hypothesis.push_str(normalized);

        let update = PreviewUpdate { fixed, tail };
        if self.last_emitted.as_ref() == Some(&update) {
            self.held_revision = false;
            return None;
        }
        if let Some(previous) = &self.last_emitted {
            if !self.held_revision
                && preview_revision_is_unstable(&previous.full_text(), &update.full_text())
            {
                self.held_revision = true;
                return None;
            }
        }
        self.held_revision = false;
        self.last_emitted = Some(update.clone());
        Some(update)
    }

    pub fn reset(&mut self) {
        self.locked_prefix.clear();
        self.last_window_hypothesis.clear();
        self.last_emitted = None;
        self.held_revision = false;
    }
}

/// Strips outer whitespace and a trailing run of unstable preview punctuation.
/// Ellipsis stays, so an unfinished `"..."` does not collapse into a period.
fn normalize_partial(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.ends_with("...") || trimmed.ends_with('…') {
        return trimmed;
    }
    let mut end = trimmed.len();
    while let Some(ch) = trimmed[..end].chars().next_back() {
        if is_preview_boundary_punct(ch) {
            end -= ch.len_utf8();
        } else {
            break;
        }
    }
    trimmed[..end].trim_end()
}

/// Hides a tentative punctuation mark that opens the unconfirmed tail.
/// Word separators stay in place so `hello` growing to `hello world` keeps the space.
fn strip_leading_preview_punct(tail: &str) -> &str {
    let mut rest = tail;
    loop {
        if rest.starts_with("...") || rest.starts_with('…') {
            return rest;
        }
        let Some(ch) = rest.chars().next() else {
            return rest;
        };
        if is_preview_boundary_punct(ch) {
            rest = &rest[ch.len_utf8()..];
        } else {
            return rest;
        }
    }
}

fn is_preview_boundary_punct(ch: char) -> bool {
    matches!(
        ch,
        '。' | '！' | '？' | '，' | '、' | '；' | '：' | '.' | ',' | '!' | '?' | ';' | ':'
    )
}

fn preview_content(text: &str) -> String {
    text.chars()
        .filter(|ch| !ch.is_whitespace() && !is_preview_boundary_punct(*ch))
        .collect()
}

/// A bounce that only changes punctuation, or replaces the final character.
fn preview_revision_is_unstable(previous: &str, next: &str) -> bool {
    if previous == next {
        return false;
    }
    let before = preview_content(previous);
    let after = preview_content(next);
    if before == after {
        return true;
    }
    let mut before_chars = before.chars();
    let mut after_chars = after.chars();
    loop {
        match (before_chars.next(), after_chars.next()) {
            (Some(left), Some(right)) if left == right => {}
            (Some(_), Some(_)) => {
                return before_chars.next().is_none() && after_chars.next().is_none();
            }
            _ => return false,
        }
    }
}

fn is_ascii_word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '\'' || c == '-'
}

fn needs_ascii_space(left: &str, right: &str) -> bool {
    let Some(last) = left.chars().next_back() else {
        return false;
    };
    let Some(first) = right.chars().next() else {
        return false;
    };
    if last.is_whitespace() || first.is_whitespace() {
        return false;
    }
    // Locked windows keep trailing marks. ASCII sentence punctuation still needs a
    // gap before the next English word; CJK marks already separate the clauses.
    (last.is_ascii_alphanumeric() || is_ascii_preview_boundary_punct(last))
        && first.is_ascii_alphanumeric()
}

fn is_ascii_preview_boundary_punct(ch: char) -> bool {
    matches!(ch, '.' | ',' | '!' | '?' | ';' | ':')
}

fn append_segment(target: &mut String, segment: &str) {
    if segment.is_empty() {
        return;
    }
    if needs_ascii_space(target, segment) {
        target.push(' ');
    }
    target.push_str(segment);
}

/// Returns the byte length of the longest common prefix of `a` and `b`
/// without splitting a UTF-8 scalar value or splitting mid-ASCII word.
pub fn common_prefix_boundary(a: &str, b: &str) -> usize {
    let mut byte_len = 0;
    for (ca, cb) in a.chars().zip(b.chars()) {
        if ca != cb {
            break;
        }
        byte_len += ca.len_utf8();
    }
    if byte_len == 0 {
        return 0;
    }
    // Avoid splitting an ASCII word across fixed/tail (e.g. "AP" vs "API").
    let next_a_word = a[byte_len..].chars().next().is_some_and(is_ascii_word_char);
    let next_b_word = b[byte_len..].chars().next().is_some_and(is_ascii_word_char);
    if next_a_word || next_b_word {
        while let Some(ch) = a[..byte_len].chars().next_back() {
            if is_ascii_word_char(ch) {
                byte_len -= ch.len_utf8();
            } else {
                break;
            }
        }
    }
    byte_len
}

/// Pure cadence helper deciding when the incremental preview worker should
/// trigger its next decode or roll its window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IncrementalAction {
    Wait,
    RollWindow { cut_sample: usize },
    DecodeWindow,
}

pub fn next_incremental_action(
    total_samples: usize,
    window_start: usize,
    last_decoded_samples: usize,
    has_decoded: bool,
    since_last_decode: Duration,
    samples: &[f32],
) -> IncrementalAction {
    let window_len = total_samples.saturating_sub(window_start);
    let new_samples = total_samples.saturating_sub(last_decoded_samples);

    if !has_decoded {
        if window_len >= INCREMENTAL_MIN_INITIAL_SAMPLES {
            return IncrementalAction::DecodeWindow;
        }
        return IncrementalAction::Wait;
    }

    if since_last_decode < INCREMENTAL_MIN_INTERVAL {
        return IncrementalAction::Wait;
    }

    if window_len >= INCREMENTAL_WINDOW_ROLL_TRIGGER {
        let search_start = window_start + INCREMENTAL_ROLL_SEARCH_START;
        let search_end = (window_start + INCREMENTAL_ROLL_SEARCH_END).min(total_samples);
        let cut_sample = find_quiet_split_sample(
            samples,
            search_start,
            search_end,
            INCREMENTAL_PAUSE_FRAME_SAMPLES,
        );
        if cut_sample > window_start {
            return IncrementalAction::RollWindow { cut_sample };
        }
    }

    if new_samples >= INCREMENTAL_MIN_STEP_SAMPLES {
        IncrementalAction::DecodeWindow
    } else {
        IncrementalAction::Wait
    }
}

/// Finds the sample offset (end of the lowest-energy frame) within
/// `[search_start, search_end]` so long-utterance window rolling prefers a
/// natural speech pause over splitting mid-word.
pub fn find_quiet_split_sample(
    samples: &[f32],
    search_start: usize,
    search_end: usize,
    frame_samples: usize,
) -> usize {
    let start = search_start.min(samples.len());
    let end = search_end.min(samples.len());
    if end <= start || frame_samples == 0 || end - start < frame_samples {
        return end;
    }
    let step = (frame_samples / 2).max(1);
    let mut best_pos = end;
    let mut best_energy = f64::INFINITY;
    let mut pos = start;
    while pos + frame_samples <= end {
        let energy: f64 = samples[pos..pos + frame_samples]
            .iter()
            .map(|&s| {
                let v = f64::from(s);
                v * v
            })
            .sum();
        if energy < best_energy {
            best_energy = energy;
            best_pos = pos + frame_samples / 2;
        }
        pos += step;
    }
    best_pos
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_throttle_window_stays_within_120_to_180_ms_and_coalesces_revisions() {
        assert!(INLINE_PREVIEW_THROTTLE >= Duration::from_millis(120));
        assert!(INLINE_PREVIEW_THROTTLE <= Duration::from_millis(180));

        let t0 = Instant::now();
        let mut throttle = PreviewThrottle::default();

        // First frame emits immediately with zero artificial lag.
        assert_eq!(
            throttle.submit("今天".into(), t0),
            ThrottleDecision::EmitNow("今天".into())
        );
        // Exact duplicate is ignored.
        assert_eq!(
            throttle.submit("今天".into(), t0 + Duration::from_millis(20)),
            ThrottleDecision::Ignore
        );
        // Rapid revisions inside the 150 ms window coalesce to the latest text.
        assert_eq!(
            throttle.submit("今天先".into(), t0 + Duration::from_millis(40)),
            ThrottleDecision::Defer(Duration::from_millis(110))
        );
        assert_eq!(
            throttle.submit("今天先不要".into(), t0 + Duration::from_millis(90)),
            ThrottleDecision::Defer(Duration::from_millis(60))
        );
        assert!(throttle.has_pending());
        assert_eq!(throttle.take_ready(t0 + Duration::from_millis(149)), None);
        assert_eq!(
            throttle.take_ready(t0 + Duration::from_millis(150)),
            Some("今天先不要".into())
        );
        assert!(!throttle.has_pending());

        // Reverting back to the already-displayed text cancels pending work.
        assert_eq!(
            throttle.submit("今天先不要发".into(), t0 + Duration::from_millis(180)),
            ThrottleDecision::Defer(Duration::from_millis(120))
        );
        assert_eq!(
            throttle.submit("今天先不要".into(), t0 + Duration::from_millis(200)),
            ThrottleDecision::Ignore
        );
        assert!(!throttle.has_pending());

        // Clear drops any pending revision immediately (cancel / finish safety).
        assert_eq!(
            throttle.submit("今天先不要发布".into(), t0 + Duration::from_millis(210)),
            ThrottleDecision::Defer(Duration::from_millis(90))
        );
        throttle.clear();
        assert!(!throttle.has_pending());
        assert_eq!(throttle.take_ready(t0 + Duration::from_secs(1)), None);
    }

    #[test]
    fn inline_throttle_ignores_empty_submissions_without_starting_the_clock() {
        let t0 = Instant::now();
        let mut throttle = PreviewThrottle::default();

        assert_eq!(throttle.submit(String::new(), t0), ThrottleDecision::Ignore);
        assert_eq!(
            throttle.submit("   ".into(), t0 + Duration::from_millis(10)),
            ThrottleDecision::Ignore
        );
        assert_eq!(
            throttle.submit("今天".into(), t0 + Duration::from_millis(20)),
            ThrottleDecision::EmitNow("今天".into())
        );
        assert_eq!(
            throttle.submit(String::new(), t0 + Duration::from_millis(30)),
            ThrottleDecision::Ignore
        );
        assert!(!throttle.has_pending());
        assert_eq!(throttle.take_ready(t0 + Duration::from_millis(200)), None);
    }

    #[test]
    fn stabilizer_confirms_prefix_strips_flickering_period_and_allows_local_revision() {
        let mut s = IncrementalPreviewStabilizer::new();

        // First partial is all tentative, with dangling period stripped.
        let p1 = s.push_partial("今天先不。").unwrap();
        assert_eq!(p1.fixed, "");
        assert_eq!(p1.tail, "今天先不");

        // Second partial confirms the matching prefix and advances tail.
        let p2 = s.push_partial("今天先不要发布这个。").unwrap();
        assert_eq!(p2.fixed, "今天先不");
        assert_eq!(p2.tail, "要发布这个");

        // Second identical hypothesis promotes the tentative tail into fixed,
        // and a third identical hypothesis produces no redundant event.
        let p2_confirm = s.push_partial("今天先不要发布这个。").unwrap();
        assert_eq!(p2_confirm.fixed, "今天先不要发布这个");
        assert_eq!(p2_confirm.tail, "");
        assert_eq!(s.push_partial("今天先不要发布这个。"), None);

        // Acoustic context revises an earlier phonetic guess ("利斯" -> "Lisa").
        let p3 = s.push_partial("今天先不要发布这个版本，等利斯").unwrap();
        assert_eq!(p3.fixed, "今天先不要发布这个");
        assert_eq!(p3.tail, "版本，等利斯");

        let p4 = s
            .push_partial("今天先不要发布这个版本，等利斯确认")
            .unwrap();
        assert_eq!(p4.fixed, "今天先不要发布这个版本，等利斯");
        assert_eq!(p4.tail, "确认");

        let p5 = s
            .push_partial("今天先不要发布这个版本，等Lisa确认一下")
            .unwrap();
        assert_eq!(p5.fixed, "今天先不要发布这个版本，等");
        assert_eq!(p5.tail, "Lisa确认一下");
        assert_eq!(p5.full_text(), "今天先不要发布这个版本，等Lisa确认一下");
    }

    #[test]
    fn stabilizer_avoids_splitting_english_words_and_handles_window_roll() {
        assert_eq!(common_prefix_boundary("check AP", "check API"), 6);
        assert_eq!(common_prefix_boundary("hello world", "hello world"), 11);

        let mut s = IncrementalPreviewStabilizer::new();
        let _ = s.push_partial("check AP").unwrap();
        let p2 = s.push_partial("check API").unwrap();
        assert_eq!(p2.fixed, "check ");
        assert_eq!(p2.tail, "API");

        // Lock first window segment and continue with the next window.
        s.lock_segment("check API");
        let p3 = s.push_partial("tomorrow").unwrap();
        assert_eq!(p3.fixed, "check API ");
        assert_eq!(p3.tail, "tomorrow");
        assert_eq!(p3.full_text(), "check API tomorrow");

        // A rolled window keeps completed punctuation at the boundary.
        let mut rolled = IncrementalPreviewStabilizer::new();
        rolled.lock_segment("Ship the API.");
        let next = rolled.push_partial("Then tell Lisa").unwrap();
        assert_eq!(next.fixed, "Ship the API. ");
        assert_eq!(next.tail, "Then tell Lisa");
        assert_eq!(next.full_text(), "Ship the API. Then tell Lisa");
        assert_eq!(rolled.locked_prefix(), "Ship the API.");
        let mut marks = IncrementalPreviewStabilizer::new();
        marks.lock_segment("Wait, Lisa!");
        assert_eq!(marks.locked_prefix(), "Wait, Lisa!");
        marks.lock_segment("Really?");
        assert_eq!(marks.locked_prefix(), "Wait, Lisa! Really?");

        // CJK punctuation already ends the clause, so a following ASCII word
        // must not gain an ASCII space at the window boundary.
        let mut mixed = IncrementalPreviewStabilizer::new();
        mixed.lock_segment("你好。");
        let mixed_next = mixed.push_partial("world").unwrap();
        assert_eq!(mixed_next.full_text(), "你好。world");
        assert_eq!(mixed.locked_prefix(), "你好。");
        mixed.lock_segment("world");
        assert_eq!(mixed.locked_prefix(), "你好。world");

        let mut chinese = IncrementalPreviewStabilizer::new();
        chinese.lock_segment("你好。");
        let chinese_next = chinese.push_partial("世界").unwrap();
        assert_eq!(chinese_next.full_text(), "你好。世界");

        // Empty or punctuation-only partials are ignored.
        assert_eq!(s.push_partial("   "), None);
        assert_eq!(s.push_partial("。"), None);

        let mut ellipsis = IncrementalPreviewStabilizer::new();
        assert_eq!(
            ellipsis.push_partial("明天再说...").unwrap().full_text(),
            "明天再说..."
        );
    }

    #[test]
    fn stabilizer_hides_boundary_punctuation_and_holds_one_final_character_bounce() {
        let mut s = IncrementalPreviewStabilizer::new();
        let first = s.push_partial("今天先不要发布这个版本").unwrap();
        assert_eq!(first.full_text(), "今天先不要发布这个版本");

        // A premature sentence mark at the start of the new tail stays hidden.
        let bounced = s
            .push_partial("今天先不要发布这个版本。Don't listen")
            .unwrap();
        assert!(!bounced.full_text().contains('。'));
        assert!(bounced.full_text().contains("Don't listen"));

        let mut stable = IncrementalPreviewStabilizer::new();
        assert_eq!(
            stable.push_partial("明天再决").unwrap().full_text(),
            "明天再决"
        );
        // Replacing only the final character is held for one partial.
        assert_eq!(stable.push_partial("明天再定"), None);
        assert_eq!(
            stable.push_partial("明天再定").unwrap().full_text(),
            "明天再定"
        );
        // Growth still appears immediately.
        assert_eq!(
            stable.push_partial("明天再决定").unwrap().full_text(),
            "明天再决定"
        );

        let mut words = IncrementalPreviewStabilizer::new();
        assert_eq!(words.push_partial("hello").unwrap().full_text(), "hello");
        assert_eq!(
            words.push_partial("hello world").unwrap().full_text(),
            "hello world"
        );
    }

    #[test]
    fn quiet_split_prefers_silence_gap_and_scheduler_rolls_long_windows() {
        // 15 seconds of speech with a clear 0.5 s pause centered at 10.0 s.
        let mut samples = vec![0.35_f32; SAMPLE_RATE_HZ * 15];
        let pause_start = SAMPLE_RATE_HZ * 9_750 / 1000;
        let pause_end = SAMPLE_RATE_HZ * 10_250 / 1000;
        for s in &mut samples[pause_start..pause_end] {
            *s = 0.001;
        }

        let cut = find_quiet_split_sample(
            &samples,
            INCREMENTAL_ROLL_SEARCH_START,
            INCREMENTAL_ROLL_SEARCH_END,
            INCREMENTAL_PAUSE_FRAME_SAMPLES,
        );
        assert!(
            (pause_start..=pause_end).contains(&cut),
            "expected split inside pause [{pause_start}, {pause_end}], got {cut}"
        );

        assert_eq!(
            next_incremental_action(
                INCREMENTAL_MIN_INITIAL_SAMPLES - 1,
                0,
                0,
                false,
                Duration::ZERO,
                &samples
            ),
            IncrementalAction::Wait
        );
        assert_eq!(
            next_incremental_action(
                INCREMENTAL_MIN_INITIAL_SAMPLES,
                0,
                0,
                false,
                Duration::ZERO,
                &samples
            ),
            IncrementalAction::DecodeWindow
        );
        assert_eq!(
            next_incremental_action(
                INCREMENTAL_WINDOW_ROLL_TRIGGER,
                0,
                INCREMENTAL_WINDOW_ROLL_TRIGGER - INCREMENTAL_MIN_STEP_SAMPLES,
                true,
                INCREMENTAL_MIN_INTERVAL,
                &samples
            ),
            IncrementalAction::RollWindow { cut_sample: cut }
        );
    }
}
