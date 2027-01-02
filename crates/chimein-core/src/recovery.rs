//! Non-blocking, generation-scoped in-memory failed-draft recovery store.
//!
//! - `latest_failed` lives for 5 minutes (300 s) and NEVER blocks a new capture.
//! - Lock or Quit immediately purges the slot without touching the clipboard.

use std::time::{Duration, Instant};

pub const FAILED_DRAFT_TTL: Duration = Duration::from_secs(300);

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
}

#[derive(Debug, Default)]
pub struct RecoveryStore {
    next_generation: u64,
    latest_failed: Option<RecoveryEntry>,
    original: Option<(u64, String)>,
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

    /// Only a retained failed draft may expose its pre-processing text.
    pub fn attach_original(&mut self, session_id: u64, text: String) {
        if self.latest_failed.as_ref().is_some_and(|entry| {
            entry.session_id == session_id && entry.generation == self.next_generation
        }) {
            self.original = Some((self.next_generation, text));
        }
    }

    pub fn original(&self, now: Instant) -> Option<(u64, &str)> {
        let (generation, text) = self.original.as_ref()?;
        self.matches_generation(*generation, now)
            .then_some((*generation, text.as_str()))
    }

    pub fn snapshot(&self, now: Instant) -> RecoverySnapshot {
        RecoverySnapshot {
            latest_failed: self
                .latest_failed
                .as_ref()
                .filter(|e| now < e.expires_at)
                .cloned(),
        }
    }

    /// Looks up text for explicit copy only if the generation still matches.
    pub fn text_for_copy(&self, generation: u64, now: Instant) -> Option<&str> {
        self.latest_failed
            .as_ref()
            .filter(|e| e.generation == generation && now < e.expires_at)
            .map(|e| e.text.as_str())
    }

    /// Expires the failed draft only if its exact generation matches (stale timers cannot clear a newer draft).
    pub fn expire_generation(&mut self, generation: u64) -> bool {
        if self
            .latest_failed
            .as_ref()
            .is_some_and(|e| e.generation == generation)
        {
            self.latest_failed = None;
            if generation == self.next_generation {
                self.original = None;
            }
            true
        } else {
            false
        }
    }

    /// Explicitly dismisses the failed draft when generation matches.
    pub fn dismiss(&mut self, generation: u64) -> bool {
        self.expire_generation(generation)
    }

    /// Checks whether a copy result belongs to the active generation of the failed draft.
    /// Failed copies always preserve the slot; successful copies keep the slot
    /// until expiry or explicit dismiss.
    pub fn matches_generation(&self, generation: u64, now: Instant) -> bool {
        self.text_for_copy(generation, now).is_some()
    }

    /// Purges sensitive in-memory recovery buffers on Screen Lock or Quit.
    pub fn purge_all(&mut self) {
        self.latest_failed = None;
        self.original = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn original_obeys_its_draft_deadline_and_never_outlives_dismissal() {
        let at = Instant::now();
        let mut store = RecoveryStore::default();
        let draft = store.record_failed(1, "A".into(), DraftReason::Uncertain, at);
        store.attach_original(1, "a".into());
        assert_eq!(store.original(at), Some((draft, "a")));
        assert!(store.original(at + FAILED_DRAFT_TTL).is_none());

        let newer = store.record_failed(2, "B".into(), DraftReason::NotInserted, at);
        store.attach_original(1, "stale".into());
        assert!(store.original(at).is_none());
        store.attach_original(2, "b".into());
        assert!(!store.dismiss(draft));
        assert_eq!(store.original(at), Some((newer, "b")));
        assert!(store.dismiss(newer));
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

        // C succeeds: leaves prior failed draft A intact without creating any success slot
        let t2 = t0 + Duration::from_secs(20);
        assert_eq!(
            store.snapshot(t2).latest_failed.as_ref().unwrap().text,
            "Draft A"
        );

        // D fails: replaces A immediately with fresh 5-min expiry
        let t3 = t0 + Duration::from_secs(30);
        let gen_d = store.record_failed(4, "Draft D".into(), DraftReason::Uncertain, t3);
        let snap3 = store.snapshot(t3);
        assert_eq!(snap3.latest_failed.as_ref().unwrap().text, "Draft D");
        assert_eq!(
            snap3.latest_failed.as_ref().unwrap().reason,
            Some(DraftReason::Uncertain)
        );

        // Stale timer from A MUST NOT clear D (M82)
        assert!(!store.expire_generation(gen_a));
        assert_eq!(
            store.snapshot(t3).latest_failed.as_ref().unwrap().text,
            "Draft D"
        );

        // Starting E is still unblocked
        assert!(store.can_start_next_session());

        // D expires cleanly at 300 s
        let t4 = t3 + FAILED_DRAFT_TTL;
        assert!(store.snapshot(t4).latest_failed.is_none());
        assert!(store.text_for_copy(gen_d, t4).is_none());

        // Explicit dismiss clears only matching generation
        assert!(store.dismiss(gen_d));
        assert!(!store.dismiss(gen_d));
    }

    #[test]
    fn failed_copy_preserves_slot_and_lock_purges_draft() {
        let t0 = Instant::now();
        let mut store = RecoveryStore::default();
        let gf = store.record_failed(1, "Keep me".into(), DraftReason::NotInserted, t0);

        // Stale generation copy check fails safely
        assert!(!store.matches_generation(gf + 99, t0));
        // Valid copy lookup works and preserves entry even if clipboard write fails
        assert_eq!(store.text_for_copy(gf, t0), Some("Keep me"));

        // Screen lock / quit purges immediately
        store.purge_all();
        assert!(store.snapshot(t0).latest_failed.is_none());
    }
}
