//! Short-lived in-memory watch of a verified cross-app insertion.
//!
//! The snapshot keeps only the inserted text and short anchors. The host field
//! value is read, cropped, and dropped. Failures abandon the snapshot.

use super::ax;
use chimein_core::{
    dictionary::PersonalDictionary,
    edit_learning::{anchors_around, crop_by_anchors, EditLearningStore},
    settings::Preferences,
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
///
/// The snapshot is bound to the field that produced the verified write. If that
/// field is no longer focused, learning is not armed.
pub fn arm(inserted: &str, enabled: bool, pid: i32, field: CFRetained<AXUIElement>) {
    finish();
    if !enabled || inserted.is_empty() || inserted.chars().count() > MAX_INSERT_CHARS {
        return;
    }
    if !ax::focused_field_matches(pid, &field) {
        return;
    }
    let Some(value) = ax::readable_value(&field) else {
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

/// Arm from the main-thread delivery path. The UI task cannot read the entered
/// field: that handoff lives in main-thread state, and the receipt is handled
/// off the main thread.
pub fn arm_verified_insertion(inserted: &str, pid: i32, field: CFRetained<AXUIElement>) {
    let enabled = Preferences::default_path()
        .ok()
        .and_then(|path| Preferences::load(&path).ok())
        .is_some_and(|prefs| prefs.learn_from_post_dictation_edits);
    arm(inserted, enabled, pid, field);
}

/// Evaluate the watch on the main thread. Callers on the UI task must wait so a
/// later insertion cannot arm before the previous watch is closed.
pub fn finish_on_main() {
    chimein_macos::on_main_sync(|_| finish());
}

/// Drop the watch on the main thread.
pub fn cancel_on_main() {
    chimein_macos::on_main_sync(|_| cancel());
}

/// Drop the in-memory snapshot without reading the field or saving suggestions.
pub fn cancel() {
    GENERATION.set(GENERATION.get().saturating_add(1));
    SNAPSHOT.take();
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
        &snapshot.inserted,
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
    let Ok(dict) = PersonalDictionary::load(&dict_path) else {
        return;
    };
    let Ok(mut store) = EditLearningStore::load(&store_path) else {
        return;
    };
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
