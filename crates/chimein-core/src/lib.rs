pub mod connections;
pub mod dictionary;
pub mod edit_learning;
pub mod file_lock;
pub mod i18n;
pub mod input;
pub mod phonetics;
pub mod processor;
pub mod punctuation;
pub mod recognizer;
pub mod recovery;
pub mod registry;
pub mod rime_dict;
pub mod session;
pub mod settings;
pub mod spacing;
pub mod streaming;
pub mod theme;
pub mod typing;
pub mod typing_habit;
pub mod writing;

use anyhow::{Context, Result};
use std::path::PathBuf;

/// Returns ChimeIn's application data directory.
/// Honors `CHIMEIN_DATA_DIR` when set and non-empty so verification runs can
/// isolate preferences, dictionary, connections, and managed models without
/// touching the user's live profile.
pub fn app_data_dir() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("CHIMEIN_DATA_DIR") {
        if !dir.is_empty() {
            return Ok(PathBuf::from(dir));
        }
    }
    let home = PathBuf::from(std::env::var_os("HOME").context("HOME is not set")?);
    Ok(home.join("Library/Application Support/com.chimein.macos"))
}
