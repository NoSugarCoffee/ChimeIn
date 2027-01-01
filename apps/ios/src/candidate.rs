use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

pub const LIFETIME: i32 = 90;

#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct Candidate {
    pub id: Uuid,
    pub text: String,
    created: f64,
    uptime: f64,
}

pub(crate) fn allowed(text: &str) -> bool {
    text.len() <= 4096
        && !text.trim().is_empty()
        && !text.chars().any(|c| {
            c.is_control() || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
}

pub(crate) fn contains_url_like(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    if lower.contains("://") || lower.contains("www.") {
        return true;
    }
    lower.split_whitespace().any(|token| {
        let token = token.trim_matches(|c: char| {
            matches!(c, ',' | '.' | ';' | '!' | '?' | '"' | '\'' | '。' | '，')
        });
        if token.starts_with("mailto:") || token.starts_with("tel:") {
            return true;
        }
        token.contains('.') && token.contains('/') && !token.starts_with('/')
    })
}

/// Shared offer and IPC text policy: the candidate rules plus URL rejection.
pub(crate) fn offered_text_allowed(text: &str) -> bool {
    allowed(text) && !contains_url_like(text)
}

fn now() -> (f64, f64) {
    let wall = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64();
    #[cfg(target_os = "ios")]
    let uptime = objc2_foundation::NSProcessInfo::processInfo().systemUptime();
    #[cfg(not(target_os = "ios"))]
    let uptime = wall;
    (wall, uptime)
}

impl Candidate {
    #[cfg(any(test, feature = "app", feature = "fixture"))]
    pub(crate) fn new(text: &str) -> Self {
        let (created, uptime) = now();
        Self {
            id: Uuid::new_v4(),
            text: text.to_owned(),
            created,
            uptime,
        }
    }

    fn seconds_at(&self, (wall, uptime): (f64, f64)) -> i32 {
        let ages = [wall - self.created, uptime - self.uptime];
        if ages.iter().any(|age| !(0.0..LIFETIME as f64).contains(age)) {
            return 0;
        }
        LIFETIME - ages[0].max(ages[1]).floor() as i32
    }
    pub fn remaining(&self) -> i32 {
        self.seconds_at(now())
    }
}

pub struct OfferFile(PathBuf);
impl OfferFile {
    #[cfg(target_os = "ios")]
    pub fn shared() -> io::Result<Self> {
        let root = crate::group::shared_root()?;
        Ok(Self(root.join("Library/Caches/chimein-offer-v1")))
    }

    fn read(&self) -> io::Result<Option<Candidate>> {
        let data = match fs::read(&self.0) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            other => other?,
        };
        let item: Candidate = serde_json::from_slice(&data)?;
        Ok((offered_text_allowed(&item.text) && item.remaining() > 0).then_some(item))
    }
}

#[cfg(any(test, feature = "app", feature = "fixture"))]
impl OfferFile {
    pub fn revoke(&self) -> io::Result<()> {
        match fs::remove_file(&self.0) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    }
    pub fn publish(&self, text: &str) -> io::Result<()> {
        self.revoke()?;
        if !offered_text_allowed(text) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let candidate = Candidate::new(text);
        fs::create_dir_all(self.0.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
        let bytes = serde_json::to_vec(&candidate)?;
        #[cfg(target_os = "ios")]
        {
            use objc2_foundation::{NSData, NSDataWritingOptions as Options, NSString};
            let path = NSString::from_str(self.0.to_str().ok_or(io::ErrorKind::InvalidInput)?);
            NSData::with_bytes(&bytes)
                .writeToFile_options_error(&path, Options::Atomic | Options::FileProtectionComplete)
                .map_err(|_| io::ErrorKind::PermissionDenied)?;
        }
        #[cfg(not(target_os = "ios"))]
        {
            let tmp = self.0.with_extension("pending");
            fs::write(&tmp, bytes)?;
            fs::rename(tmp, &self.0)?;
        }
        Ok(())
    }

    #[cfg(feature = "app")]
    pub fn remaining(&self) -> io::Result<i32> {
        if let Some(item) = self.read()? {
            return Ok(item.remaining());
        }
        self.revoke()?;
        Ok(0)
    }
}

#[cfg(any(test, feature = "keyboard", feature = "fixture"))]
pub struct Inbox {
    pub file: OfferFile,
    receipts: PathBuf,
}

#[cfg(any(test, feature = "keyboard", feature = "fixture"))]
impl Inbox {
    #[cfg(target_os = "ios")]
    pub fn open() -> io::Result<Self> {
        use objc2_foundation::{
            NSFileManager, NSNumber, NSSearchPathDirectory, NSSearchPathDomainMask, NSString,
            NSURLIsExcludedFromBackupKey, NSURL,
        };
        let file = OfferFile::shared()?;
        let path = NSFileManager::defaultManager()
            .URLForDirectory_inDomain_appropriateForURL_create_error(
                NSSearchPathDirectory::ApplicationSupportDirectory,
                NSSearchPathDomainMask::UserDomainMask,
                None,
                true,
            )
            .ok()
            .and_then(|u| u.path())
            .ok_or(io::ErrorKind::PermissionDenied)?;
        let receipts = PathBuf::from(path.to_string()).join("ChimeInClaims");
        fs::create_dir_all(&receipts)?;
        let url = NSURL::fileURLWithPath_isDirectory(
            &NSString::from_str(receipts.to_str().ok_or(io::ErrorKind::InvalidInput)?),
            true,
        );
        // Foundation specifies an NSNumber boolean for this URL resource key.
        unsafe {
            url.setResourceValue_forKey_error(
                Some(&NSNumber::new_bool(true)),
                NSURLIsExcludedFromBackupKey,
            )
        }
        .map_err(|_| io::ErrorKind::PermissionDenied)?;
        Ok(Self { file, receipts })
    }

    fn receipt(&self, item: &Candidate) -> PathBuf {
        // Preserve UUID spelling used by previously installed keyboards.
        self.receipts.join(item.id.to_string().to_ascii_uppercase())
    }

    pub fn preview(&self) -> io::Result<Option<Candidate>> {
        let Some(item) = self.file.read()? else {
            return Ok(None);
        };
        Ok((!self.receipt(&item).try_exists()?).then_some(item))
    }

    pub fn claim(&self, item: &Candidate) -> io::Result<bool> {
        use std::os::unix::fs::OpenOptionsExt;
        if self.file.read()?.as_ref() != Some(item) {
            return Ok(false);
        }
        let path = self.receipt(item);
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
        {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return Ok(false),
            other => drop(other?),
        }
        prune(&self.receipts, &path);
        Ok(self.file.read()?.as_ref() == Some(item))
    }
}

#[cfg(any(test, feature = "keyboard", feature = "fixture"))]
fn prune(dir: &std::path::Path, current: &std::path::Path) {
    let Ok(items) = fs::read_dir(dir) else { return };
    for entry in items.flatten() {
        if entry.path() != current
            && entry
                .metadata()
                .and_then(|m| m.created())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age > std::time::Duration::from_secs(86400))
        {
            let _ = fs::remove_file(entry.path());
        }
    }
}

#[cfg(any(test, feature = "fixture"))]
pub fn check_claims(inbox: &Inbox) {
    inbox.file.publish("第一句").unwrap();
    let first = inbox.preview().unwrap().unwrap();
    inbox.file.publish("请 Lisa 确认 API。").unwrap();
    assert!(!inbox.claim(&first).unwrap());
    let current = inbox.preview().unwrap().unwrap();
    std::thread::scope(|scope| {
        let claims: Vec<_> = (0..12)
            .map(|_| scope.spawn(|| inbox.claim(&current).unwrap()))
            .collect();
        assert_eq!(
            claims
                .into_iter()
                .map(|t| t.join().unwrap())
                .filter(|&won| won)
                .count(),
            1
        );
    });
    assert!(inbox.preview().unwrap().is_none());
    inbox.file.publish("第三句").unwrap();
    let revoked = inbox.preview().unwrap().unwrap();
    inbox.file.revoke().unwrap();
    assert!(!inbox.claim(&revoked).unwrap());
    assert!(inbox.file.publish("send\n").is_err());
    assert!(inbox.preview().unwrap().is_none());
    assert!(inbox.file.publish("https://example.invalid/audio").is_err());
    assert!(inbox.preview().unwrap().is_none());
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn original_wire_format_and_both_clocks() {
        let item: Candidate = serde_json::from_str(
            r#"{"id":"EC0E7DB7-01AF-4B78-9344-12484001E592","created":123,"uptime":6,"text":"请 Lisa 确认 API。"}"#,
        ).unwrap();
        assert_eq!(item.seconds_at((123., 6.)), 90);
        assert_eq!(item.seconds_at((146., 95.1)), 1);
        for age in [90., 101., -1., f64::NAN] {
            assert_eq!(item.seconds_at((123. + age, 7.)), 0);
            assert_eq!(item.seconds_at((124., 6. + age)), 0);
        }
    }
    #[test]
    fn atomic_claim_and_revocation() {
        let dir = std::env::temp_dir().join(Uuid::new_v4().to_string());
        fs::create_dir(&dir).unwrap();
        let inbox = Inbox {
            file: OfferFile(dir.join("offer")),
            receipts: dir.clone(),
        };
        check_claims(&inbox);
        #[cfg(feature = "app")]
        assert_eq!(inbox.file.remaining().unwrap(), 0);
        fs::write(&inbox.file.0, b"invalid").unwrap();
        assert!(inbox.preview().is_err());
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn never_inject_return_or_direction_controls() {
        assert!(allowed("请 Lisa 确认 API。"));
        assert!(offered_text_allowed("请 Lisa 确认 API。"));
        for text in [" ", "yes\n", "no\r", "\t", "a\u{202e}b", &"a".repeat(4097)] {
            assert!(!allowed(text));
            assert!(!offered_text_allowed(text));
        }
        for text in [
            "https://example.invalid/audio",
            "mailto:user@example.invalid",
            "www.example.invalid",
            "example.invalid/audio",
        ] {
            assert!(allowed(text), "{text}");
            assert!(!offered_text_allowed(text), "{text}");
        }
    }
}
