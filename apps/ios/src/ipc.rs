//! Strongly typed, file-backed App Group IPC between the host app and keyboard.
//!
//! The protocol is local-only: handshake, personal dictionary snapshots, and
//! voice request/result messages. Payloads never contain URLs or audio.

#[cfg(any(test, feature = "app"))]
use crate::group;
use crate::group::ipc_dir;
#[cfg(any(test, feature = "keyboard"))]
use crate::warm::VoiceCommand;
use crate::warm::{VoiceCommandEnvelope, VoiceSessionTicket, WarmSessionState};
#[cfg(any(test, feature = "app"))]
use crate::warm::{WarmSettings, DEFAULT_IDLE_TIMEOUT_SECS};
use chimein_core::dictionary::PersonalDictionary;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

pub const PROTOCOL_VERSION: u32 = 1;
pub const VOICE_TTL_MS: u64 = 90_000;
const MAX_PENDING_COMMANDS: usize = 32;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct VoiceCommandQueue {
    version: u32,
    commands: Vec<VoiceCommandEnvelope>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Role {
    Host,
    Keyboard,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Handshake {
    pub version: u32,
    pub role: Role,
    pub open_access: bool,
    pub dictionary_ready: bool,
    pub rime_ready: bool,
    pub model_ready: bool,
    pub updated_at_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DictionarySnapshot {
    pub version: u32,
    pub dictionary: PersonalDictionary,
    pub updated_at_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum VoiceKind {
    Request,
    Result,
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum VoiceStatus {
    Pending,
    Ready,
    MissingModel,
    Failed,
    Cancelled,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceMessage {
    pub version: u32,
    pub id: Uuid,
    pub kind: VoiceKind,
    pub status: VoiceStatus,
    pub text: Option<String>,
    pub updated_at_ms: u64,
}

#[derive(Clone, Debug)]
pub struct Bus {
    root: PathBuf,
}

impl Bus {
    pub fn open(group_root: impl AsRef<Path>) -> io::Result<Self> {
        let root = ipc_dir(group_root.as_ref());
        fs::create_dir_all(&root)?;
        Ok(Self { root })
    }

    pub fn publish_handshake(&self, handshake: &Handshake) -> io::Result<()> {
        validate_handshake(handshake)?;
        write_json(&self.path("handshake", handshake.role), handshake)
    }

    pub fn read_handshake(&self, role: Role) -> io::Result<Option<Handshake>> {
        read_json(&self.path("handshake", role)).and_then(|value| {
            if let Some(handshake) = value.as_ref() {
                validate_handshake(handshake)?;
            }
            Ok(value)
        })
    }

    #[cfg(any(test, feature = "app"))]
    pub fn publish_dictionary(&self, dictionary: PersonalDictionary) -> io::Result<()> {
        let snapshot = DictionarySnapshot {
            version: PROTOCOL_VERSION,
            dictionary,
            updated_at_ms: now_ms(),
        };
        write_json(&self.root.join("dictionary.json"), &snapshot)?;
        write_json(
            &group::dictionary_path(self.root.parent().unwrap_or(&self.root)),
            &snapshot.dictionary,
        )
    }

    pub fn read_dictionary(&self) -> io::Result<Option<DictionarySnapshot>> {
        let snapshot: Option<DictionarySnapshot> = read_json(&self.root.join("dictionary.json"))?;
        if let Some(snapshot) = snapshot.as_ref() {
            if snapshot.version != PROTOCOL_VERSION {
                return Err(io::ErrorKind::InvalidData.into());
            }
        }
        Ok(snapshot)
    }

    #[cfg(any(test, feature = "keyboard"))]
    pub fn request_voice(&self) -> io::Result<VoiceMessage> {
        self.request_voice_with_id(Uuid::new_v4())
    }

    #[cfg(any(test, feature = "keyboard"))]
    pub fn request_voice_with_id(&self, id: Uuid) -> io::Result<VoiceMessage> {
        self.with_voice_lock(|| {
            let message = VoiceMessage {
                version: PROTOCOL_VERSION,
                id,
                kind: VoiceKind::Request,
                status: VoiceStatus::Pending,
                text: None,
                updated_at_ms: now_ms(),
            };
            self.write_voice_unlocked(&message)?;
            Ok(message)
        })
    }

    pub fn complete_voice(
        &self,
        id: Uuid,
        status: VoiceStatus,
        text: Option<String>,
    ) -> io::Result<VoiceMessage> {
        self.with_voice_lock(|| self.complete_voice_unlocked(id, status, text))
    }

    /// Completes a keyboard request only while that same pending ID is still current.
    #[cfg(test)]
    pub fn complete_pending_voice(&self, text: &str) -> io::Result<Option<VoiceMessage>> {
        self.with_voice_lock(|| self.complete_pending_voice_unlocked(None, text))
    }

    /// Completes only the pending request that started this host take.
    #[cfg(any(test, feature = "app"))]
    pub fn complete_pending_voice_for(
        &self,
        id: Uuid,
        text: &str,
    ) -> io::Result<Option<VoiceMessage>> {
        self.with_voice_lock(|| self.complete_pending_voice_unlocked(Some(id), text))
    }

    #[cfg(any(test, feature = "app"))]
    fn complete_pending_voice_unlocked(
        &self,
        expected: Option<Uuid>,
        text: &str,
    ) -> io::Result<Option<VoiceMessage>> {
        let Some(current) = self.read_voice_unlocked()? else {
            return Ok(None);
        };
        if current.kind != VoiceKind::Request
            || current.status != VoiceStatus::Pending
            || !voice_is_fresh(&current)
            || !voice_text_allowed(text)
            || expected.is_some_and(|id| id != current.id)
        {
            return Ok(None);
        }
        self.complete_voice_unlocked(current.id, VoiceStatus::Ready, Some(text.to_owned()))
            .map(Some)
    }

    /// Withdraws a share or finished result. A fresh keyboard request stays pending
    /// so the host take that follows can still complete that same ID.
    #[cfg(any(test, feature = "app"))]
    pub fn revoke_share_keeping_pending_request(&self) -> io::Result<()> {
        self.with_voice_lock(|| {
            let Some(current) = self.read_voice_unlocked()? else {
                return Ok(());
            };
            if current.kind == VoiceKind::Request
                && current.status == VoiceStatus::Pending
                && voice_is_fresh(&current)
            {
                return Ok(());
            }
            self.complete_voice_unlocked(current.id, VoiceStatus::Cancelled, None)?;
            Ok(())
        })
    }

    /// Rewrites a fresh Ready result. Expired or rejected edits cancel the offer.
    #[cfg(any(test, feature = "app"))]
    pub fn update_ready_voice_text(&self, text: &str) -> io::Result<Option<VoiceMessage>> {
        self.with_voice_lock(|| {
            let Some(current) = self.read_voice_unlocked()? else {
                return Ok(None);
            };
            if current.status != VoiceStatus::Ready {
                return Ok(Some(current));
            }
            if voice_is_fresh(&current) && voice_text_allowed(text) {
                return self
                    .complete_voice_unlocked(current.id, VoiceStatus::Ready, Some(text.to_owned()))
                    .map(Some);
            }
            self.complete_voice_unlocked(current.id, VoiceStatus::Cancelled, None)
                .map(Some)
        })
    }

    pub fn read_voice(&self) -> io::Result<Option<VoiceMessage>> {
        self.with_voice_lock(|| self.read_voice_unlocked())
    }

    /// Drops an expired request or result so a later poll cannot insert it.
    #[cfg(any(test, feature = "keyboard"))]
    pub fn expire_stale_voice(&self) -> io::Result<Option<VoiceMessage>> {
        self.with_voice_lock(|| {
            let Some(message) = self.read_voice_unlocked()? else {
                return Ok(None);
            };
            if voice_is_fresh(&message) {
                return Ok(Some(message));
            }
            if matches!(
                message.status,
                VoiceStatus::Pending | VoiceStatus::Ready | VoiceStatus::MissingModel
            ) {
                let latest = self.read_voice_unlocked()?;
                if latest.as_ref().is_some_and(|current| {
                    current.id == message.id
                        && current.updated_at_ms == message.updated_at_ms
                        && current.status == message.status
                        && !voice_is_fresh(current)
                }) {
                    let _ =
                        self.complete_voice_unlocked(message.id, VoiceStatus::Cancelled, None)?;
                } else if latest.as_ref().is_some_and(voice_is_fresh) {
                    return Ok(latest);
                }
            }
            Ok(None)
        })
    }

    fn complete_voice_unlocked(
        &self,
        id: Uuid,
        status: VoiceStatus,
        text: Option<String>,
    ) -> io::Result<VoiceMessage> {
        if matches!(status, VoiceStatus::Ready) {
            let text = text.as_deref().unwrap_or("");
            if text.trim().is_empty() {
                return Err(io::ErrorKind::InvalidInput.into());
            }
        }
        let message = VoiceMessage {
            version: PROTOCOL_VERSION,
            id,
            kind: if status == VoiceStatus::Cancelled {
                VoiceKind::Cancel
            } else {
                VoiceKind::Result
            },
            status,
            text,
            updated_at_ms: now_ms(),
        };
        self.write_voice_unlocked(&message)?;
        Ok(message)
    }

    #[cfg(test)]
    fn write_voice(&self, message: &VoiceMessage) -> io::Result<()> {
        self.with_voice_lock(|| self.write_voice_unlocked(message))
    }

    fn write_voice_unlocked(&self, message: &VoiceMessage) -> io::Result<()> {
        validate_voice(message)?;
        write_json(&self.root.join("voice.json"), message)
    }

    fn read_voice_unlocked(&self) -> io::Result<Option<VoiceMessage>> {
        let message: Option<VoiceMessage> = read_json(&self.root.join("voice.json"))?;
        if let Some(message) = message.as_ref() {
            validate_voice(message)?;
        }
        Ok(message)
    }

    fn with_voice_lock<T>(&self, op: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
        let _guard = VoiceLock::acquire(&self.root.join("voice.lock"))?;
        op()
    }

    #[cfg(any(test, feature = "app"))]
    pub fn publish_warm_state(&self, state: &WarmSessionState) -> io::Result<()> {
        if state.version != PROTOCOL_VERSION {
            return Err(io::ErrorKind::InvalidData.into());
        }
        write_json(&self.root.join("warm.json"), state)
    }

    #[cfg(any(test, feature = "keyboard"))]
    pub fn read_warm_state(&self) -> io::Result<Option<WarmSessionState>> {
        let state: Option<WarmSessionState> = read_json(&self.root.join("warm.json"))?;
        if state
            .as_ref()
            .is_some_and(|state| state.version != PROTOCOL_VERSION)
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(state)
    }

    #[cfg(any(test, feature = "keyboard"))]
    pub fn publish_command(&self, command: VoiceCommand) -> io::Result<VoiceCommandEnvelope> {
        self.with_cmd_lock(|| {
            let envelope = VoiceCommandEnvelope {
                version: PROTOCOL_VERSION,
                command,
                updated_at_ms: now_ms(),
            };
            let mut queue = self.read_command_queue_unlocked()?;
            if queue.commands.len() >= MAX_PENDING_COMMANDS {
                return Err(io::ErrorKind::WouldBlock.into());
            }
            queue.commands.push(envelope.clone());
            write_json(&self.root.join("voice-cmd.json"), &queue)?;
            Ok(envelope)
        })
    }

    /// Consumes every queued hold-to-talk command in publication order so a
    /// quick Stop cannot hide an unread Start.
    #[cfg(any(test, feature = "app"))]
    pub fn take_commands(&self) -> io::Result<Vec<VoiceCommandEnvelope>> {
        self.with_cmd_lock(|| {
            let queue = self.read_command_queue_unlocked()?;
            if queue.commands.is_empty() {
                return Ok(Vec::new());
            }
            let path = self.root.join("voice-cmd.json");
            let _ = fs::remove_file(&path);
            Ok(queue.commands)
        })
    }

    fn read_command_queue_unlocked(&self) -> io::Result<VoiceCommandQueue> {
        let Some(queue) = read_json::<VoiceCommandQueue>(&self.root.join("voice-cmd.json"))? else {
            return Ok(VoiceCommandQueue {
                version: PROTOCOL_VERSION,
                commands: Vec::new(),
            });
        };
        if queue.version != PROTOCOL_VERSION
            || queue.commands.len() > MAX_PENDING_COMMANDS
            || queue
                .commands
                .iter()
                .any(|envelope| envelope.version != PROTOCOL_VERSION)
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(queue)
    }

    fn with_cmd_lock<T>(&self, op: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
        let _guard = VoiceLock::acquire(&self.root.join("voice-cmd.lock"))?;
        op()
    }

    #[cfg(any(test, feature = "keyboard"))]
    pub fn publish_launch_ticket(&self, ticket: &VoiceSessionTicket) -> io::Result<()> {
        if ticket.version != PROTOCOL_VERSION || ticket.source != crate::warm::VOICE_SESSION_SOURCE
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        write_json(&self.root.join("voice-launch.json"), ticket)
    }

    #[cfg(any(test, feature = "app"))]
    pub fn read_launch_ticket(&self) -> io::Result<Option<VoiceSessionTicket>> {
        let ticket: Option<VoiceSessionTicket> = read_json(&self.root.join("voice-launch.json"))?;
        Ok(ticket.filter(|ticket| {
            ticket.version == PROTOCOL_VERSION && ticket.source == crate::warm::VOICE_SESSION_SOURCE
        }))
    }

    #[cfg(any(test, feature = "app"))]
    pub fn take_launch_ticket(&self) -> io::Result<Option<VoiceSessionTicket>> {
        let ticket = self.read_launch_ticket()?;
        if ticket.is_some() {
            let _ = fs::remove_file(self.root.join("voice-launch.json"));
        }
        Ok(ticket)
    }

    #[cfg(any(test, feature = "app"))]
    pub fn read_warm_settings(&self) -> io::Result<WarmSettings> {
        Ok(
            read_json(&self.root.join("warm-settings.json"))?.unwrap_or(WarmSettings {
                idle_timeout_secs: DEFAULT_IDLE_TIMEOUT_SECS,
            }),
        )
    }

    #[cfg(test)]
    pub fn publish_warm_settings(&self, settings: &WarmSettings) -> io::Result<()> {
        if settings.idle_timeout_secs == 0 || settings.idle_timeout_secs > 3600 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        write_json(&self.root.join("warm-settings.json"), settings)
    }

    fn path(&self, prefix: &str, role: Role) -> PathBuf {
        let name = match role {
            Role::Host => "host",
            Role::Keyboard => "keyboard",
        };
        self.root.join(format!("{prefix}-{name}.json"))
    }
}

fn validate_handshake(handshake: &Handshake) -> io::Result<()> {
    if handshake.version != PROTOCOL_VERSION {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(())
}

fn validate_voice(message: &VoiceMessage) -> io::Result<()> {
    if message.version != PROTOCOL_VERSION {
        return Err(io::ErrorKind::InvalidData.into());
    }
    if let Some(text) = message.text.as_deref() {
        if !voice_text_allowed(text) {
            return Err(io::ErrorKind::InvalidData.into());
        }
    }
    Ok(())
}

pub fn voice_text_allowed(text: &str) -> bool {
    crate::candidate::offered_text_allowed(text)
}

pub fn voice_is_fresh(message: &VoiceMessage) -> bool {
    now_ms().saturating_sub(message.updated_at_ms) <= VOICE_TTL_MS
}

fn write_json(path: &Path, value: &impl Serialize) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let bytes = serde_json::to_vec(value)?;
    let tmp = path.with_extension(format!("{}.pending", Uuid::new_v4()));
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path)?;
    Ok(())
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> io::Result<Option<T>> {
    match fs::read(path) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        other => Ok(Some(serde_json::from_slice(&other?)?)),
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

struct VoiceLock {
    file: File,
}

impl VoiceLock {
    fn acquire(path: &Path) -> io::Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .open(path)?;
        lock_exclusive(&file)?;
        Ok(Self { file })
    }
}

impl Drop for VoiceLock {
    fn drop(&mut self) {
        let _ = unlock(&self.file);
    }
}

fn lock_exclusive(file: &File) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::io::AsRawFd;
        let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) };
        if rc == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }
    #[cfg(not(unix))]
    {
        let _ = file;
        Ok(())
    }
}

fn unlock(file: &File) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::io::AsRawFd;
        let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_UN) };
        if rc == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }
    #[cfg(not(unix))]
    {
        let _ = file;
        Ok(())
    }
}

#[cfg(any(test, feature = "app"))]
pub fn host_handshake(dictionary_ready: bool, rime_ready: bool, model_ready: bool) -> Handshake {
    Handshake {
        version: PROTOCOL_VERSION,
        role: Role::Host,
        open_access: true,
        dictionary_ready,
        rime_ready,
        model_ready,
        updated_at_ms: now_ms(),
    }
}

pub fn keyboard_handshake(open_access: bool) -> Handshake {
    Handshake {
        version: PROTOCOL_VERSION,
        role: Role::Keyboard,
        open_access,
        dictionary_ready: false,
        rime_ready: false,
        model_ready: false,
        updated_at_ms: now_ms(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chimein_core::dictionary::{DictionaryEntry, EntrySource};

    #[test]
    fn handshake_dictionary_and_voice_round_trip_without_network_payloads() {
        let dir = tempfile::tempdir().unwrap();
        let bus = Bus::open(dir.path()).unwrap();

        bus.publish_handshake(&host_handshake(true, true, false))
            .unwrap();
        bus.publish_handshake(&keyboard_handshake(true)).unwrap();
        let host = bus.read_handshake(Role::Host).unwrap().unwrap();
        let keyboard = bus.read_handshake(Role::Keyboard).unwrap().unwrap();
        assert!(host.rime_ready && host.dictionary_ready && !host.model_ready);
        assert!(keyboard.open_access);

        let dictionary = PersonalDictionary {
            entries: vec![DictionaryEntry {
                id: "api".into(),
                preferred: "API".into(),
                aliases: vec!["api".into()],
                source: EntrySource::Manual,
                use_count: 0,
                voice_aliases: Vec::new(),
            }],
            developer_enabled: false,
        };
        bus.publish_dictionary(dictionary.clone()).unwrap();
        assert_eq!(
            bus.read_dictionary().unwrap().unwrap().dictionary,
            dictionary
        );

        let request = bus.request_voice().unwrap();
        assert_eq!(request.kind, VoiceKind::Request);
        let result = bus
            .complete_voice(
                request.id,
                VoiceStatus::Ready,
                Some("请 Lisa 确认 API。".into()),
            )
            .unwrap();
        assert_eq!(bus.read_voice().unwrap().unwrap(), result);

        let encoded = serde_json::to_string(&result).unwrap();
        assert!(!encoded.contains("http"));
        assert!(!encoded.contains("audio"));
    }

    #[test]
    fn rejects_unknown_protocol_versions_and_url_payloads() {
        let dir = tempfile::tempdir().unwrap();
        let bus = Bus::open(dir.path()).unwrap();
        let mut handshake = host_handshake(false, false, false);
        handshake.version = 99;
        assert!(bus.publish_handshake(&handshake).is_err());

        let message = VoiceMessage {
            version: PROTOCOL_VERSION,
            id: Uuid::new_v4(),
            kind: VoiceKind::Result,
            status: VoiceStatus::Ready,
            text: Some("https://example.invalid/audio".into()),
            updated_at_ms: now_ms(),
        };
        assert!(bus.write_voice(&message).is_err());

        for text in [
            "mailto:user@example.invalid",
            "www.example.invalid",
            "example.invalid/audio",
        ] {
            let blocked = VoiceMessage {
                text: Some(text.into()),
                ..message.clone()
            };
            assert!(bus.write_voice(&blocked).is_err(), "{text}");
        }
        assert!(voice_text_allowed("请 Lisa 确认 API。"));
        assert!(!voice_text_allowed("yes\n"));
    }

    #[test]
    fn expired_voice_results_are_cancelled_and_cannot_be_reused() {
        let dir = tempfile::tempdir().unwrap();
        let bus = Bus::open(dir.path()).unwrap();
        let request = bus.request_voice().unwrap();
        let mut stale = bus
            .complete_voice(request.id, VoiceStatus::Ready, Some("过期结果".into()))
            .unwrap();
        stale.updated_at_ms = stale.updated_at_ms.saturating_sub(VOICE_TTL_MS + 1);
        bus.write_voice(&stale).unwrap();
        assert!(bus.expire_stale_voice().unwrap().is_none());
        let cancelled = bus.read_voice().unwrap().unwrap();
        assert_eq!(cancelled.status, VoiceStatus::Cancelled);
        assert_eq!(cancelled.id, request.id);
    }

    #[test]
    fn expire_stale_voice_does_not_clobber_a_concurrent_ready_write() {
        let dir = tempfile::tempdir().unwrap();
        let bus = Bus::open(dir.path()).unwrap();
        for _ in 0..32 {
            let request = bus.request_voice().unwrap();
            let mut stale = bus
                .complete_voice(request.id, VoiceStatus::Ready, Some("过期结果".into()))
                .unwrap();
            stale.updated_at_ms = stale.updated_at_ms.saturating_sub(VOICE_TTL_MS + 1);
            bus.write_voice(&stale).unwrap();
            let start = std::sync::Barrier::new(2);
            std::thread::scope(|scope| {
                let expire_bus = bus.clone();
                let write_bus = bus.clone();
                let start = &start;
                let id = request.id;
                scope.spawn(move || {
                    start.wait();
                    let _ = expire_bus.expire_stale_voice();
                });
                scope.spawn(move || {
                    start.wait();
                    write_bus
                        .complete_voice(id, VoiceStatus::Ready, Some("新结果".into()))
                        .unwrap();
                });
            });
            let current = bus.read_voice().unwrap().unwrap();
            assert_eq!(current.status, VoiceStatus::Ready);
            assert_eq!(current.text.as_deref(), Some("新结果"));
        }
    }

    #[test]
    fn expire_stale_voice_keeps_a_newer_ready_result() {
        let dir = tempfile::tempdir().unwrap();
        let bus = Bus::open(dir.path()).unwrap();
        let request = bus.request_voice().unwrap();
        let mut stale = bus
            .complete_voice(request.id, VoiceStatus::Ready, Some("过期结果".into()))
            .unwrap();
        stale.updated_at_ms = stale.updated_at_ms.saturating_sub(VOICE_TTL_MS + 1);
        bus.write_voice(&stale).unwrap();
        let fresh = bus
            .complete_voice(request.id, VoiceStatus::Ready, Some("新结果".into()))
            .unwrap();
        let kept = bus.expire_stale_voice().unwrap().unwrap();
        assert_eq!(kept.status, VoiceStatus::Ready);
        assert_eq!(kept.text.as_deref(), Some("新结果"));
        assert_eq!(kept.updated_at_ms, fresh.updated_at_ms);
    }

    #[test]
    fn pending_completion_does_not_overwrite_a_keyboard_cancel() {
        let dir = tempfile::tempdir().unwrap();
        let bus = Bus::open(dir.path()).unwrap();
        let request = bus.request_voice().unwrap();
        bus.complete_voice(request.id, VoiceStatus::Cancelled, None)
            .unwrap();
        assert!(bus
            .complete_pending_voice("请 Lisa 确认 API。")
            .unwrap()
            .is_none());
        let current = bus.read_voice().unwrap().unwrap();
        assert_eq!(current.status, VoiceStatus::Cancelled);
        assert_eq!(current.id, request.id);

        let newer = bus.request_voice().unwrap();
        assert!(bus
            .complete_pending_voice_for(request.id, "旧转写")
            .unwrap()
            .is_none());
        let current = bus.read_voice().unwrap().unwrap();
        assert_eq!(current.id, newer.id);
        assert_eq!(current.status, VoiceStatus::Pending);
    }

    #[test]
    fn starting_a_take_keeps_a_fresh_keyboard_request_pending() {
        let dir = tempfile::tempdir().unwrap();
        let bus = Bus::open(dir.path()).unwrap();
        let request = bus.request_voice().unwrap();
        bus.revoke_share_keeping_pending_request().unwrap();
        let current = bus.read_voice().unwrap().unwrap();
        assert_eq!(current.id, request.id);
        assert_eq!(current.status, VoiceStatus::Pending);
        let ready = bus
            .complete_pending_voice_for(request.id, "请确认")
            .unwrap()
            .unwrap();
        assert_eq!(ready.status, VoiceStatus::Ready);
        assert_eq!(ready.id, request.id);

        bus.revoke_share_keeping_pending_request().unwrap();
        let cancelled = bus.read_voice().unwrap().unwrap();
        assert_eq!(cancelled.status, VoiceStatus::Cancelled);
        assert_eq!(cancelled.id, request.id);
    }

    #[test]
    fn rejected_or_expired_ready_edits_cancel_the_old_offer() {
        let dir = tempfile::tempdir().unwrap();
        let bus = Bus::open(dir.path()).unwrap();
        let request = bus.request_voice().unwrap();
        bus.complete_voice(
            request.id,
            VoiceStatus::Ready,
            Some("请 Lisa 确认 API。".into()),
        )
        .unwrap();
        let cancelled = bus
            .update_ready_voice_text("https://example.invalid/audio")
            .unwrap()
            .unwrap();
        assert_eq!(cancelled.status, VoiceStatus::Cancelled);

        let request = bus.request_voice().unwrap();
        let mut stale = bus
            .complete_voice(request.id, VoiceStatus::Ready, Some("过期结果".into()))
            .unwrap();
        stale.updated_at_ms = stale.updated_at_ms.saturating_sub(VOICE_TTL_MS + 1);
        bus.write_voice(&stale).unwrap();
        let expired = bus.update_ready_voice_text("新编辑").unwrap().unwrap();
        assert_eq!(expired.status, VoiceStatus::Cancelled);
        assert_ne!(expired.text.as_deref(), Some("新编辑"));
    }

    #[test]
    fn warm_session_commands_and_launch_tickets_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let bus = Bus::open(dir.path()).unwrap();
        let now = crate::warm::now_ms();
        let state = crate::warm::active_state(now, DEFAULT_IDLE_TIMEOUT_SECS);
        bus.publish_warm_state(&state).unwrap();
        assert_eq!(bus.read_warm_state().unwrap().unwrap(), state);
        assert!(crate::warm::warm_session_ready(
            &bus.read_warm_state().unwrap().unwrap(),
            now
        ));

        let id = Uuid::new_v4();
        let request = bus.request_voice_with_id(id).unwrap();
        assert_eq!(request.id, id);
        bus.publish_command(crate::warm::VoiceCommand::Start { request_id: id })
            .unwrap();
        bus.publish_command(crate::warm::VoiceCommand::Stop { request_id: id })
            .unwrap();
        bus.publish_command(crate::warm::VoiceCommand::Cancel { request_id: id })
            .unwrap();
        let queued = bus.take_commands().unwrap();
        assert_eq!(
            queued
                .iter()
                .map(|envelope| envelope.command)
                .collect::<Vec<_>>(),
            vec![
                crate::warm::VoiceCommand::Start { request_id: id },
                crate::warm::VoiceCommand::Stop { request_id: id },
                crate::warm::VoiceCommand::Cancel { request_id: id },
            ]
        );
        assert!(bus.take_commands().unwrap().is_empty());

        let ticket = VoiceSessionTicket {
            version: PROTOCOL_VERSION,
            request_id: id,
            source: crate::warm::VOICE_SESSION_SOURCE.into(),
            created_at_ms: now,
        };
        bus.publish_launch_ticket(&ticket).unwrap();
        assert_eq!(bus.read_launch_ticket().unwrap().unwrap(), ticket);
        assert_eq!(bus.take_launch_ticket().unwrap().unwrap(), ticket);
        assert!(bus.take_launch_ticket().unwrap().is_none());

        let encoded = serde_json::to_string(&state).unwrap();
        assert!(!encoded.contains("audio"));
        assert!(!encoded.contains("http"));

        assert_eq!(
            bus.read_warm_settings().unwrap().idle_timeout_secs,
            DEFAULT_IDLE_TIMEOUT_SECS
        );
        bus.publish_warm_settings(&WarmSettings {
            idle_timeout_secs: 120,
        })
        .unwrap();
        assert_eq!(bus.read_warm_settings().unwrap().idle_timeout_secs, 120);
        assert!(bus
            .publish_warm_settings(&WarmSettings {
                idle_timeout_secs: 0,
            })
            .is_err());
    }

    #[test]
    fn concurrent_json_writes_use_unique_temporary_files() {
        let dir = tempfile::tempdir().unwrap();
        let bus = Bus::open(dir.path()).unwrap();
        let start = std::sync::Barrier::new(8);
        std::thread::scope(|scope| {
            for index in 0..8 {
                let bus = bus.clone();
                let start = &start;
                scope.spawn(move || {
                    start.wait();
                    bus.publish_handshake(&host_handshake(true, index % 2 == 0, false))
                        .unwrap();
                });
            }
        });
        let handshake = bus.read_handshake(Role::Host).unwrap().unwrap();
        assert!(handshake.dictionary_ready);
        let leftovers: Vec<_> = fs::read_dir(dir.path().join("ipc"))
            .unwrap()
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().contains("pending"))
            .collect();
        assert!(leftovers.is_empty());
    }
}
