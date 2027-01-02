pub mod hold;
pub mod inline_ime;
pub mod inline_panel;
pub mod menu;
pub mod text;
pub mod wire;

use dispatch2::DispatchQueue;
use objc2::{rc::autoreleasepool, MainThreadMarker};
use std::{
    panic::{catch_unwind, AssertUnwindSafe},
    time::Duration,
};

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn IsSecureEventInputEnabled() -> bool;
}

pub fn secure_input() -> bool {
    unsafe { IsSecureEventInputEnabled() }
}

pub fn boundary<T>(fallback: T, f: impl FnOnce() -> T) -> T {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or(fallback)
}

pub fn on_main(f: impl FnOnce(MainThreadMarker) + Send + 'static) {
    DispatchQueue::main().exec_async(move || {
        boundary((), || {
            autoreleasepool(|_| f(MainThreadMarker::new().unwrap()))
        })
    })
}

/// Run `f` on the main thread and wait. The UI task is not the main thread, and
/// `dispatch_sync` onto the current main queue would deadlock.
pub fn on_main_sync(f: impl FnOnce(MainThreadMarker) + Send) {
    if let Some(marker) = MainThreadMarker::new() {
        boundary((), || f(marker));
        return;
    }
    DispatchQueue::main().exec_sync(move || {
        boundary((), || {
            autoreleasepool(|_| f(MainThreadMarker::new().unwrap()))
        })
    })
}

pub fn later(delay: Duration, f: impl FnOnce(MainThreadMarker) + Send + 'static) {
    if let Ok(deadline) = delay.try_into() {
        let _ = DispatchQueue::main().after(deadline, move || {
            boundary((), || {
                autoreleasepool(|_| f(MainThreadMarker::new().unwrap()))
            })
        });
    }
}
