//! Pure dictation session state machine.
//!
//! Every session owns a monotonically increasing `SessionId` and at most one
//! write permit. All timing is driven by explicit `Instant` parameters so every
//! transition, deadline, and race can be tested deterministically.

use std::time::{Duration, Instant};

pub const WRITE_PERMIT_LIMIT: Duration = Duration::from_secs(5);
/// Extended write permit window when an authorized LLM post-processing call
/// (8 s HTTP timeout) is active for the session.
pub const LLM_WRITE_PERMIT_LIMIT: Duration = Duration::from_secs(12);
pub const INITIAL_SILENCE_LIMIT: Duration = Duration::from_secs(5);
pub const DURATION_WARNING_AT: Duration = Duration::from_secs(50);
pub const MAX_RECORDING_DURATION: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopReason {
    UserRelease,
    DurationCap,
    MicDisconnected,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Stage {
    Idle,
    Recording,
    Stopping(StopReason),
    Transcribing(StopReason),
    AwaitingReceipt { text: String, draft_only: bool },
}

#[derive(Debug)]
pub struct SessionEngine {
    id: u64,
    stage: Stage,
    stopped_at: Option<Instant>,
    write_permit_limit: Duration,
}

impl Default for SessionEngine {
    fn default() -> Self {
        Self {
            id: 0,
            stage: Stage::Idle,
            stopped_at: None,
            write_permit_limit: WRITE_PERMIT_LIMIT,
        }
    }
}

impl SessionEngine {
    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn active(&self) -> bool {
        !matches!(self.stage, Stage::Idle)
    }

    pub fn recording(&self) -> bool {
        matches!(self.stage, Stage::Recording)
    }

    pub fn awaiting_receipt(&self) -> bool {
        matches!(self.stage, Stage::AwaitingReceipt { .. })
    }

    pub fn awaiting_text(&self) -> Option<&str> {
        match &self.stage {
            Stage::AwaitingReceipt { text, .. } => Some(text.as_str()),
            _ => None,
        }
    }

    pub fn accepts_audio(&self, id: u64) -> bool {
        self.id == id && self.active() && !self.awaiting_receipt()
    }

    pub fn begin(&mut self) -> Option<u64> {
        self.begin_with_limit(WRITE_PERMIT_LIMIT)
    }

    pub fn begin_with_limit(&mut self, limit: Duration) -> Option<u64> {
        if self.active() {
            return None;
        }
        self.id += 1;
        self.stage = Stage::Recording;
        self.stopped_at = None;
        self.write_permit_limit = limit;
        Some(self.id)
    }

    pub fn write_permit_limit(&self) -> Duration {
        self.write_permit_limit
    }

    pub fn stop(&mut self, reason: StopReason, now: Instant) -> bool {
        if !self.recording() {
            return false;
        }
        self.stopped_at = Some(now);
        self.stage = Stage::Stopping(reason);
        true
    }

    pub fn finishing(&mut self, now: Instant) -> bool {
        let reason = match self.stage {
            Stage::Recording => StopReason::UserRelease,
            Stage::Stopping(r) => r,
            _ => return false,
        };
        self.stopped_at.get_or_insert(now);
        self.stage = Stage::Transcribing(reason);
        true
    }

    pub fn is_draft_only(&self) -> bool {
        matches!(
            self.stage,
            Stage::Stopping(StopReason::DurationCap)
                | Stage::Transcribing(StopReason::DurationCap)
                | Stage::AwaitingReceipt {
                    draft_only: true,
                    ..
                }
        )
    }

    pub fn remaining(&self, now: Instant) -> Duration {
        self.stopped_at.map_or(self.write_permit_limit, |t| {
            self.write_permit_limit
                .saturating_sub(now.saturating_duration_since(t))
        })
    }

    /// Consumes `Transcribing` and enters `AwaitingReceipt`.
    /// Returns `(text, draft_only)` on the first final transcript only.
    pub fn submit(&mut self, text: String) -> Option<(&str, bool)> {
        let reason = match self.stage {
            Stage::Transcribing(r) => r,
            _ => return None,
        };
        let draft_only = reason == StopReason::DurationCap;
        self.stage = Stage::AwaitingReceipt { text, draft_only };
        match &self.stage {
            Stage::AwaitingReceipt { text, draft_only } => Some((text.as_str(), *draft_only)),
            _ => None,
        }
    }

    /// Completes the session on a matching terminal host receipt or expiry.
    pub fn ack(&mut self, id: u64) -> Option<(String, bool)> {
        if self.id != id || !self.awaiting_receipt() {
            return None;
        }
        match std::mem::replace(&mut self.stage, Stage::Idle) {
            Stage::AwaitingReceipt { text, draft_only } => Some((text, draft_only)),
            _ => None,
        }
    }

    /// Cancels any session before a write has been dispatched to the host.
    /// Once `AwaitingReceipt`, returns `false` so callers wait for real evidence
    /// rather than falsely claiming rollback.
    pub fn cancel(&mut self) -> bool {
        if !self.accepts_audio(self.id) {
            return false;
        }
        self.stage = Stage::Idle;
        true
    }

    /// Forget sensitive text on lock or quit, even if a host receipt is pending.
    /// Keep the ticket counter so a late reply cannot match the next session.
    pub fn purge(&mut self) {
        self.stage = Stage::Idle;
        self.stopped_at = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn final_requests_exactly_one_write_and_waits_for_receipt() {
        let t0 = Instant::now();
        let mut s = SessionEngine::default();
        let id = s.begin().expect("begin");
        assert!(s.stop(StopReason::UserRelease, t0));
        assert!(!s.stop(StopReason::UserRelease, t0));
        assert!(s.finishing(t0));
        assert!(!s.finishing(t0));
        assert_eq!(s.submit("3 PM".into()), Some(("3 PM", false)));
        assert_eq!(s.submit("duplicate".into()), None);
        assert!(s.begin().is_none());
        assert!(!s.accepts_audio(id));
        assert_eq!(s.ack(id), Some(("3 PM".into(), false)));
        assert!(s.ack(id).is_none());
        assert!(s.begin().is_some());
    }

    #[test]
    fn cancellation_prevents_late_audio_and_stale_receipts() {
        let t0 = Instant::now();
        let mut s = SessionEngine::default();
        let id1 = s.begin().unwrap();
        assert!(s.finishing(t0));
        assert!(s.cancel());
        assert!(s.submit("late".into()).is_none());
        let id2 = s.begin().unwrap();
        assert!(!s.accepts_audio(id1));
        assert!(s.finishing(t0));
        assert_eq!(s.submit("new".into()), Some(("new", false)));
        assert!(s.ack(id1).is_none());
        assert_eq!(s.ack(id2), Some(("new".into(), false)));
    }

    #[test]
    fn cancellation_in_flight_does_not_claim_rollback() {
        let t0 = Instant::now();
        let mut s = SessionEngine::default();
        let id = s.begin().unwrap();
        s.finishing(t0);
        s.submit("check".into());
        assert!(!s.cancel());
        assert!(s.begin().is_none());
        assert!(s.awaiting_receipt());
        assert_eq!(s.ack(id), Some(("check".into(), false)));
    }

    #[test]
    fn purge_discards_a_pending_final_and_fences_late_receipts() {
        let mut s = SessionEngine::default();
        let old = s.begin().unwrap();
        s.finishing(Instant::now());
        s.submit("old".into());
        s.purge();
        assert!(s.ack(old).is_none());
        let next = s.begin().unwrap();
        s.finishing(Instant::now());
        s.submit("new".into());
        assert!(s.ack(old).is_none());
        assert_eq!(s.ack(next), Some(("new".into(), false)));
    }

    #[test]
    fn release_sets_the_only_write_deadline() {
        let t0 = Instant::now();
        let mut s = SessionEngine::default();
        s.begin().unwrap();
        assert!(s.stop(StopReason::UserRelease, t0));
        let t_late = t0 + WRITE_PERMIT_LIMIT;
        assert!(s.finishing(t_late));
        assert!(s.remaining(t_late).is_zero());
        assert!(s.cancel());
        s.begin().unwrap();
        assert_eq!(s.remaining(t_late), WRITE_PERMIT_LIMIT);
    }

    #[test]
    fn duration_cap_marks_session_draft_only() {
        let t0 = Instant::now();
        let mut s = SessionEngine::default();
        let id = s.begin().unwrap();
        assert!(s.stop(StopReason::DurationCap, t0));
        assert!(s.is_draft_only());
        assert!(s.finishing(t0));
        assert_eq!(s.submit("long speech".into()), Some(("long speech", true)));
        assert_eq!(s.ack(id), Some(("long speech".into(), true)));
    }

    #[test]
    fn llm_write_permit_limit_covers_eight_second_completion_without_expiring() {
        let t0 = Instant::now();
        let mut s = SessionEngine::default();
        let id = s.begin_with_limit(LLM_WRITE_PERMIT_LIMIT).unwrap();
        assert_eq!(s.write_permit_limit(), LLM_WRITE_PERMIT_LIMIT);
        assert!(s.stop(StopReason::UserRelease, t0));
        let t_8s = t0 + Duration::from_secs(8);
        assert!(s.finishing(t_8s));
        assert_eq!(s.remaining(t_8s), Duration::from_secs(4));
        assert_eq!(
            s.submit("整理后的文本".into()),
            Some(("整理后的文本", false))
        );
        assert_eq!(s.ack(id), Some(("整理后的文本".into(), false)));

        // Local-only session still uses the 5-second default limit.
        let local = s.begin().unwrap();
        assert_eq!(s.write_permit_limit(), WRITE_PERMIT_LIMIT);
        assert!(s.stop(StopReason::UserRelease, t0));
        assert!(s.remaining(t0 + WRITE_PERMIT_LIMIT).is_zero());
        assert!(s.cancel());
        assert_ne!(local, id);
    }
}
