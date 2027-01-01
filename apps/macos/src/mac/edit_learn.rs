//! Short-lived in-memory watch of a verified cross-app insertion.
//!
//! The snapshot keeps only the inserted text and short anchors. The host field
//! value is read, cropped, and dropped. Failures abandon the snapshot.

use super::ax;
use chimein_core::{
    dictionary::PersonalDictionary,
    edit_learning::{anchors_around, crop_by_anchors, EditLearningStore},
};
use objc2_application_services::AXUIElement;
use objc2_core_foundation::CFRetained;
use std::{
    cell::{Cell, RefCell},
    time::Duration,
};

const WATCH: Duration = Duration::from_secs(9);
const POLL: Duration = Duration::from_millis(400);
const MAX_INSERT_CHARS: usize = 500;

struct Snapshot {
    pid: i32,
    field: CFRetained<AXUIElement>,
    inserted: String,
    prefix: String,
    suffix: String,
    only_insertion: bool,
}

thread_local! {
    static SNAPSHOT: RefCell<Option<Snapshot>> = const { RefCell::new(None) };
    static GENERATION: Cell<u64> = const { Cell::new(0) };
}

/// Arm after a verified external insertion when learning is enabled.
pub fn arm(inserted: &str, enabled: bool) {
    finish();
    if !enabled || inserted.is_empty() || inserted.chars().count() > MAX_INSERT_CHARS {
        return;
    }
    let Some((pid, field, value)) = ax::readable_focused_value() else {
        return;
    };
    let Some((prefix, suffix, only_insertion)) = anchors_around(&value, inserted) else {
        return;
    };
    drop(value);
    SNAPSHOT.set(Some(Snapshot {
        pid,
        field,
        inserted: inserted.to_owned(),
        prefix,
        suffix,
        only_insertion,
    }));
    let generation = GENERATION.get().saturating_add(1);
    GENERATION.set(generation);
    schedule_poll(generation, 0);
    chimein_macos::later(WATCH, move |_| {
        if GENERATION.get() == generation {
            finish();
        }
    });
}

/// Evaluate the current snapshot, persist suggestions, and drop memory state.
pub fn finish() {
    GENERATION.set(GENERATION.get().saturating_add(1));
    let Some(snapshot) = SNAPSHOT.take() else {
        return;
    };
    let Some(value) = ax::readable_value(&snapshot.field) else {
        return;
    };
    let Some(edited) = crop_by_anchors(
        &value,
        &snapshot.prefix,
        &snapshot.suffix,
        snapshot.only_insertion,
    ) else {
        return;
    };
    drop(value);
    if edited == snapshot.inserted {
        return;
    }
    let Ok(dict_path) = PersonalDictionary::default_path() else {
        return;
    };
    let Ok(store_path) = EditLearningStore::default_path() else {
        return;
    };
    let dict = PersonalDictionary::load(&dict_path).unwrap_or_default();
    let mut store = EditLearningStore::load(&store_path).unwrap_or_default();
    if store.observe(&snapshot.inserted, &edited, &dict) {
        let _ = store.save_atomic(&store_path);
        crate::send(crate::Message::EditLearningUpdated);
    }
}

pub fn on_focus_change() {
    let lost = SNAPSHOT.with_borrow(|snapshot| {
        snapshot
            .as_ref()
            .is_some_and(|snapshot| !ax::focused_field_matches(snapshot.pid, &snapshot.field))
    });
    if lost {
        finish();
    }
}

fn schedule_poll(generation: u64, ticks: u32) {
    chimein_macos::later(POLL, move |_| {
        if GENERATION.get() != generation || SNAPSHOT.with_borrow(Option::is_none) {
            return;
        }
        on_focus_change();
        if GENERATION.get() == generation && SNAPSHOT.with_borrow(Option::is_some) && ticks < 24 {
            schedule_poll(generation, ticks + 1);
        }
    });
}
