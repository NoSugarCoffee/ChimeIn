//! Exclusive updates for the small JSON files shared by the host and Inline.

use anyhow::Result;
use std::{
    fs,
    path::Path,
    sync::{Mutex, MutexGuard},
};

static PROCESS_GUARD: Mutex<()> = Mutex::new(());

/// Run `op` while this process and other ChimeIn processes are excluded from `path`.
///
/// `std::fs::File::lock` uses flock, which does not exclude threads in the
/// same process. The process mutex covers the host UI and its background writers;
/// the lock file covers ChimeIn Inline. The file lock waits instead of timing out.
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
    // A short timeout dropped habit and edit updates when Inline or the host
    // held the lock. These critical sections are small JSON reloads, so wait.
    lock.lock()?;
    Ok(lock)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs::File, thread, time::Duration};

    #[test]
    fn waits_for_a_held_lock_instead_of_dropping_the_update() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("dictionary.json");
        let lock_path = path.with_extension("lock");
        let held = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&lock_path)
            .unwrap();
        held.lock().unwrap();
        let waiter = thread::spawn({
            let path = path.clone();
            move || {
                with_exclusive_lock(&path, || Ok(())).expect("lock should become available");
            }
        });
        thread::sleep(Duration::from_millis(40));
        drop(held);
        waiter.join().unwrap();
    }
}
