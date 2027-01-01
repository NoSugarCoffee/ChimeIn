//! Non-blocking, generation-scoped two-slot in-memory recovery store.
//!
//! - `latest_failed` lives for 5 minutes (300 s) and NEVER blocks a new capture.
//! - `latest_succeeded` lives independently for 60 seconds.
//! - Lock or Quit immediately purges both slots without touching the clipboard.

use std::time::{Duration, Instant};

pub const FAILED_DRAFT_TTL: Duration = Duration::from_secs(300);
pub const SUCCEEDED_RESULT_TTL: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecoverySlotKind {
    FailedDraft,
    RecentSuccess,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DraftReason {
    /// No write reached the host (e.g., focus lost, timeout before write, or 60 s cap).
    NotInserted,
    /// A write request left the process without readback confirmation; never auto-retry.
    Uncertain,
    /// Stopped at the 60-second recording cap; kept for manual review only.
    DurationLimit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveryEntry {
    pub generation: u64,
    pub session_id: u64,
    pub text: String,
    pub reason: Option<DraftReason>,
    pub expires_at: Instant,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecoverySnapshot {
    pub latest_failed: Option<RecoveryEntry>,
    pub latest_succeeded: Option<RecoveryEntry>,
}

#[derive(Debug, Default)]
pub struct RecoveryStore {
    next_generation: u64,
    latest_failed: Option<RecoveryEntry>,
    latest_succeeded: Option<RecoveryEntry>,
    original: Option<(RecoverySlotKind, u64, String)>,
}

impl RecoveryStore {
    /// Recording a new utterance is NEVER blocked by an uncleared failed draft.
    pub fn can_start_next_session(&self) -> bool {
        true
    }

    pub fn record_failed(
        &mut self,
        session_id: u64,
        text: String,
        reason: DraftReason,
        now: Instant,
    ) -> u64 {
        self.original = None;
        self.next_generation += 1;
        let gen = self.next_generation;
        self.latest_failed = Some(RecoveryEntry {
            generation: gen,
            session_id,
            text,
            reason: Some(reason),
            expires_at: now + FAILED_DRAFT_TTL,
        });
        gen
    }

    pub fn record_succeeded(&mut self, session_id: u64, text: String, now: Instant) -> u64 {
        self.original = None;
        self.next_generation += 1;
        let gen = self.next_generation;
        self.latest_succeeded = Some(RecoveryEntry {
            generation: gen,
            session_id,
            text,
            reason: None,
            expires_at: now + SUCCEEDED_RESULT_TTL,
        });
        gen
    }

    /// Only a retained result may expose its pre-processing text.
    pub fn attach_original(&mut self, session_id: u64, text: String) {
        for (kind, slot) in [
            (RecoverySlotKind::FailedDraft, &self.latest_failed),
            (RecoverySlotKind::RecentSuccess, &self.latest_succeeded),
        ] {
            if slot.as_ref().is_some_and(|entry| {
                entry.session_id == session_id && entry.generation == self.next_generation
            }) {
                self.original = Some((kind, self.next_generation, text));
                return;
            }
        }
    }

    pub fn original(&self, now: Instant) -> Option<(RecoverySlotKind, u64, &str)> {
        let (kind, generation, text) = self.original.as_ref()?;
        self.matches_generation(*kind, *generation, now).then_some((
            *kind,
            *generation,
            text.as_str(),
        ))
    }

    pub fn snapshot(&self, now: Instant) -> RecoverySnapshot {
        RecoverySnapshot {
            latest_failed: self
                .latest_failed
                .as_ref()
                .filter(|e| now < e.expires_at)
                .cloned(),
            latest_succeeded: self
                .latest_succeeded
                .as_ref()
                .filter(|e| now < e.expires_at)
                .cloned(),
        }
    }

    /// Looks up text for explicit copy only if the generation still matches.
    pub fn text_for_copy(
        &self,
        kind: RecoverySlotKind,
        generation: u64,
        now: Instant,
    ) -> Option<&str> {
        let slot = match kind {
            RecoverySlotKind::FailedDraft => self.latest_failed.as_ref(),
            RecoverySlotKind::RecentSuccess => self.latest_succeeded.as_ref(),
        };
        slot.filter(|e| e.generation == generation && now < e.expires_at)
            .map(|e| e.text.as_str())
    }

    /// Expires a slot only if its exact generation matches (stale timers cannot clear a newer draft).
    pub fn expire_generation(&mut self, kind: RecoverySlotKind, generation: u64) -> bool {
        let slot = match kind {
            RecoverySlotKind::FailedDraft => &mut self.latest_failed,
            RecoverySlotKind::RecentSuccess => &mut self.latest_succeeded,
        };
        if slot.as_ref().is_some_and(|e| e.generation == generation) {
            *slot = None;
            if generation == self.next_generation {
                self.original = None;
            }
            true
        } else {
            false
        }
    }

    /// Explicitly dismisses one slot without touching the other.
    pub fn dismiss(&mut self, kind: RecoverySlotKind, generation: u64) -> bool {
        self.expire_generation(kind, generation)
    }

    /// Checks whether a copy result belongs to the active generation of a slot.
    /// Failed copies always preserve the slot; successful copies keep the slot
    /// until expiry or explicit dismiss (never mutating the other slot).
    pub fn matches_generation(
        &self,
        kind: RecoverySlotKind,
        generation: u64,
        now: Instant,
    ) -> bool {
        self.text_for_copy(kind, generation, now).is_some()
    }

    /// Purges all sensitive in-memory recovery buffers on Screen Lock or Quit.
    pub fn purge_all(&mut self) {
        self.latest_failed = None;
        self.latest_succeeded = None;
        self.original = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn original_obeys_its_result_deadline_and_never_outlives_dismissal() {
        use RecoverySlotKind::*;
        let at = Instant::now();
        let mut store = RecoveryStore::default();
        let draft = store.record_failed(1, "A".into(), DraftReason::Uncertain, at);
        store.attach_original(1, "a".into());
        assert_eq!(store.original(at), Some((FailedDraft, draft, "a")));
        assert!(store.original(at + FAILED_DRAFT_TTL).is_none());
        let recent = store.record_succeeded(2, "B".into(), at);
        store.attach_original(1, "stale".into());
        assert!(store.original(at).is_none());
        store.attach_original(2, "b".into());
        assert!(store.dismiss(FailedDraft, draft));
        assert_eq!(store.original(at), Some((RecentSuccess, recent, "b")));
        assert!(store.original(at + SUCCEEDED_RESULT_TTL).is_none());
        assert!(store.dismiss(RecentSuccess, recent));
        assert!(store.original(at).is_none());
        store.attach_original(3, "denied".into());
        assert!(store.original(at).is_none());
    }

    #[test]
    fn acceptance_sequence_a_cancel_b_succeed_c_fail_d_never_blocks() {
        let t0 = Instant::now();
        let mut store = RecoveryStore::default();

        // A fails
        let gen_a = store.record_failed(1, "Draft A".into(), DraftReason::NotInserted, t0);
        assert!(store.can_start_next_session());
        assert_eq!(
            store.snapshot(t0).latest_failed.as_ref().unwrap().text,
            "Draft A"
        );

        // B starts & cancels: store untouched
        let t1 = t0 + Duration::from_secs(10);
        assert!(store.can_start_next_session());
        assert_eq!(
            store.snapshot(t1).latest_failed.as_ref().unwrap().text,
            "Draft A"
        );

        // C succeeds: updates latest_succeeded, leaves A intact!
        let t2 = t0 + Duration::from_secs(20);
        let gen_c = store.record_succeeded(3, "Success C".into(), t2);
        let snap2 = store.snapshot(t2);
        assert_eq!(snap2.latest_failed.as_ref().unwrap().text, "Draft A");
        assert_eq!(snap2.latest_succeeded.as_ref().unwrap().text, "Success C");

        // D fails: replaces A immediately with fresh 5-min expiry; C stays intact!
        let t3 = t0 + Duration::from_secs(30);
        let gen_d = store.record_failed(4, "Draft D".into(), DraftReason::Uncertain, t3);
        let snap3 = store.snapshot(t3);
        assert_eq!(snap3.latest_failed.as_ref().unwrap().text, "Draft D");
        assert_eq!(
            snap3.latest_failed.as_ref().unwrap().reason,
            Some(DraftReason::Uncertain)
        );
        assert_eq!(snap3.latest_succeeded.as_ref().unwrap().text, "Success C");

        // Stale timer from A MUST NOT clear D (M82)
        assert!(!store.expire_generation(RecoverySlotKind::FailedDraft, gen_a));
        assert_eq!(
            store.snapshot(t3).latest_failed.as_ref().unwrap().text,
            "Draft D"
        );

        // C expires after 60 s (at t2 + 60 = t0 + 80), while D lives until t3 + 300 = t0 + 330
        let t4 = t2 + SUCCEEDED_RESULT_TTL;
        let snap4 = store.snapshot(t4);
        assert!(snap4.latest_succeeded.is_none());
        assert_eq!(snap4.latest_failed.as_ref().unwrap().text, "Draft D");
        assert!(store
            .text_for_copy(RecoverySlotKind::RecentSuccess, gen_c, t4)
            .is_none());

        // Starting E is still unblocked
        assert!(store.can_start_next_session());

        // Explicit dismiss clears only D when generation matches
        assert!(store.dismiss(RecoverySlotKind::FailedDraft, gen_d));
        assert!(store.snapshot(t4).latest_failed.is_none());
    }

    #[test]
    fn failed_copy_preserves_slot_and_lock_purges_both() {
        let t0 = Instant::now();
        let mut store = RecoveryStore::default();
        let gf = store.record_failed(1, "Keep me".into(), DraftReason::NotInserted, t0);
        let gs = store.record_succeeded(2, "Recent".into(), t0);

        // Stale generation copy check fails safely
        assert!(!store.matches_generation(RecoverySlotKind::FailedDraft, gf + 99, t0));
        // Valid copy lookup works and preserves entry even if clipboard write fails
        assert_eq!(
            store.text_for_copy(RecoverySlotKind::FailedDraft, gf, t0),
            Some("Keep me")
        );
        assert_eq!(
            store.text_for_copy(RecoverySlotKind::RecentSuccess, gs, t0),
            Some("Recent")
        );

        // Screen lock / quit purges both immediately
        store.purge_all();
        let snap = store.snapshot(t0);
        assert!(snap.latest_failed.is_none());
        assert!(snap.latest_succeeded.is_none());
    }
}
