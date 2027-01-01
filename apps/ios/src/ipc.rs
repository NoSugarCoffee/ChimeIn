//! Strongly typed, file-backed App Group IPC between the host app and keyboard.
//!
//! The protocol is local-only: handshake, personal dictionary snapshots, and
//! voice request/result messages. Payloads never contain URLs or audio.

#[cfg(any(test, feature = "app"))]
use crate::group;
use crate::group::ipc_dir;
use chimein_core::dictionary::PersonalDictionary;
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

pub const PROTOCOL_VERSION: u32 = 1;
pub const VOICE_TTL_MS: u64 = 90_000;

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
        let message = VoiceMessage {
            version: PROTOCOL_VERSION,
            id: Uuid::new_v4(),
            kind: VoiceKind::Request,
            status: VoiceStatus::Pending,
            text: None,
            updated_at_ms: now_ms(),
        };
        self.write_voice(&message)?;
        Ok(message)
    }

    pub fn complete_voice(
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
        self.write_voice(&message)?;
        Ok(message)
    }

    pub fn read_voice(&self) -> io::Result<Option<VoiceMessage>> {
        let message: Option<VoiceMessage> = read_json(&self.root.join("voice.json"))?;
        if let Some(message) = message.as_ref() {
            validate_voice(message)?;
        }
        Ok(message)
    }

    /// Drops an expired request or result so a later poll cannot insert it.
    #[cfg(any(test, feature = "keyboard"))]
    pub fn expire_stale_voice(&self) -> io::Result<Option<VoiceMessage>> {
        let Some(message) = self.read_voice()? else {
            return Ok(None);
        };
        if voice_is_fresh(&message) {
            return Ok(Some(message));
        }
        if matches!(
            message.status,
            VoiceStatus::Pending | VoiceStatus::Ready | VoiceStatus::MissingModel
        ) {
            let _ = self.complete_voice(message.id, VoiceStatus::Cancelled, None)?;
        }
        Ok(None)
    }

    fn write_voice(&self, message: &VoiceMessage) -> io::Result<()> {
        validate_voice(message)?;
        write_json(&self.root.join("voice.json"), message)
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
    use chimein_core::dictionary::DictionaryEntry;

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
