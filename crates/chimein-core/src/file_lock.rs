//! Exclusive updates for the small JSON files shared by the host and Inline.

use anyhow::{bail, Result};
use std::{
    fs,
    path::Path,
    sync::{Mutex, MutexGuard},
    thread,
    time::Duration,
};

static PROCESS_GUARD: Mutex<()> = Mutex::new(());

/// Run `op` while this process and other ChimeIn processes are excluded from `path`.
///
/// `std::fs::File::try_lock` uses flock, which does not exclude threads in the
/// same process. The process mutex covers the host UI and its background writers;
/// the lock file covers ChimeIn Inline.
pub fn with_exclusive_lock<T>(path: &Path, op: impl FnOnce() -> Result<T>) -> Result<T> {
    let _process = lock_process();
    let _file = lock_file(path)?;
    op()
}

/// Hold two files in a fixed order so accept can update the dictionary and the
/// suggestion queue without racing a writer that takes only one of them.
pub fn with_exclusive_locks<T>(
    first: &Path,
    second: &Path,
    op: impl FnOnce() -> Result<T>,
) -> Result<T> {
    let _process = lock_process();
    let (earlier, later) = if first <= second {
        (first, second)
    } else {
        (second, first)
    };
    let _first = lock_file(earlier)?;
    let _second = if earlier == later {
        None
    } else {
        Some(lock_file(later)?)
    };
    op()
}

fn lock_process() -> MutexGuard<'static, ()> {
    PROCESS_GUARD
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn lock_file(path: &Path) -> Result<fs::File> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let lock = fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path.with_extension("lock"))?;
    for _ in 0..50 {
        match lock.try_lock() {
            Ok(()) => return Ok(lock),
            Err(fs::TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(10)),
            Err(fs::TryLockError::Error(err)) => return Err(err.into()),
        }
    }
    bail!("Timed out waiting for {}", path.display());
}
