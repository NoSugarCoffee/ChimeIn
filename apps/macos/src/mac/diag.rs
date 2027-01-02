//! Privacy-safe, bounded diagnostic log for macOS delivery failures.
//!
//! Writes structured single-line metadata records (event, stage, reason, AXRole,
//! AXError code, route, outcome) to `~/Library/Logs/ChimeIn/delivery.log` — or
//! `$CHIMEIN_DATA_DIR/logs/delivery.log` during isolated test/verification runs.
//! Never logs spoken/written transcript text, surrounding field content, window
//! titles, document URLs, or API keys.

use std::{
    fs::{self, OpenOptions},
    io::Write,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

const MAX_LOG_BYTES: u64 = 256 * 1024;
static LOG_LOCK: Mutex<()> = Mutex::new(());

pub fn log_path() -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("CHIMEIN_DATA_DIR") {
        let trimmed = dir.trim();
        if !trimmed.is_empty() {
            return Some(PathBuf::from(trimmed).join("logs").join("delivery.log"));
        }
    }
    let home = std::env::home_dir()?;
    Some(home.join("Library/Logs/ChimeIn/delivery.log"))
}

fn sanitize_token(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(64));
    for ch in raw.chars().take(64) {
        if ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.') {
            out.push(ch);
        }
    }
    if out.is_empty() {
        "none".into()
    } else {
        out
    }
}

fn write_line_to(path: &Path, line: &str) {
    let _guard = LOG_LOCK.lock().ok();
    let Some(parent) = path.parent() else {
        return;
    };
    if fs::create_dir_all(parent).is_err() {
        return;
    }
    if let Ok(meta) = fs::metadata(path) {
        if meta.len() >= MAX_LOG_BYTES {
            let rotated = path.with_extension("log.1");
            let _ = fs::rename(path, rotated);
        }
    }
    let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) else {
        return;
    };
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    let _ = writeln!(file, "{line}");
}

pub fn record(event: &str, fields: &[(&str, &str)]) {
    let Some(path) = log_path() else {
        return;
    };
    let ts_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let mut line = format!("ts_ms={ts_ms} event={}", sanitize_token(event));
    for (key, value) in fields {
        line.push(' ');
        line.push_str(&sanitize_token(key));
        line.push('=');
        line.push_str(&sanitize_token(value));
    }
    write_line_to(&path, &line);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_strips_free_text_and_control_characters() {
        assert_eq!(sanitize_token("AXTextArea"), "AXTextArea");
        assert_eq!(sanitize_token("-25200"), "-25200");
        assert_eq!(sanitize_token("ax-change"), "ax-change");
        assert_eq!(
            sanitize_token("secret text\nwith spaces"),
            "secrettextwithspaces"
        );
        assert_eq!(sanitize_token("中文"), "none");
    }

    #[test]
    fn bounded_log_rotates_when_exceeding_limit() {
        let dir = std::env::temp_dir().join(format!("chimein-diag-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("delivery.log");
        let rotated = dir.join("delivery.log.1");

        // Pre-fill above MAX_LOG_BYTES to force rotation on next write.
        fs::create_dir_all(&dir).unwrap();
        fs::write(&path, vec![b'x'; (MAX_LOG_BYTES + 16) as usize]).unwrap();

        write_line_to(
            &path,
            "ts_ms=1 event=capture_failed stage=selection ax_err=-25200",
        );
        assert!(rotated.is_file());
        let contents = fs::read_to_string(&path).unwrap();
        assert!(contents.contains("event=capture_failed"));
        assert!(contents.contains("ax_err=-25200"));
        let _ = fs::remove_dir_all(&dir);
    }
}
