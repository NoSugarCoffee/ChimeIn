//! Warm-session protocol shared by the host app and keyboard.
//!
//! Version 1 handshake and voice files stay unchanged. These extra App Group
//! records add hold-to-talk commands, heartbeat state, and a launch ticket.
//! Payloads never contain audio, clipboard text, or network URLs other than
//! the local `chimein://voice-session` opener.

use crate::ipc::PROTOCOL_VERSION;
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

#[cfg(any(test, feature = "app"))]
pub const DEFAULT_IDLE_TIMEOUT_SECS: u32 = 300;
pub const HEARTBEAT_GRACE_MS: u64 = 8_000;
#[cfg(any(test, feature = "app"))]
pub const LAUNCH_TICKET_TTL_MS: u64 = 90_000;
#[cfg(any(test, feature = "app"))]
pub const MAX_UTTERANCE_MS: u64 = 30_000;
pub const CMD_NOTIFICATION: &str = "com.chimein.ios.voice.cmd";
pub const STATE_NOTIFICATION: &str = "com.chimein.ios.voice.state";
pub const VOICE_SESSION_SOURCE: &str = "space";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecordingState {
    Idle,
    Listening,
    Transcribing,
    Ready,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WarmSessionState {
    pub version: u32,
    pub active: bool,
    pub expires_at: u64,
    pub heartbeat_at: u64,
    pub idle_timeout_secs: u32,
    pub recording_state: RecordingState,
    #[serde(default)]
    pub request_id: Option<Uuid>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum VoiceCommand {
    Start { request_id: Uuid },
    Stop { request_id: Uuid },
    Cancel { request_id: Uuid },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VoiceCommandEnvelope {
    pub version: u32,
    pub command: VoiceCommand,
    pub updated_at_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VoiceSessionTicket {
    pub version: u32,
    pub request_id: Uuid,
    pub source: String,
    pub created_at_ms: u64,
}

#[cfg(any(test, feature = "app"))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WarmSettings {
    pub idle_timeout_secs: u32,
}

#[cfg(any(test, feature = "app"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandEffect {
    Ignore,
    Start { request_id: Uuid },
    Stop { request_id: Uuid },
    Cancel { request_id: Uuid },
}

#[must_use]
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[cfg(any(test, feature = "app"))]
#[must_use]
pub fn inactive_state(now: u64, idle_timeout_secs: u32) -> WarmSessionState {
    WarmSessionState {
        version: PROTOCOL_VERSION,
        active: false,
        expires_at: now,
        heartbeat_at: now,
        idle_timeout_secs,
        recording_state: RecordingState::Idle,
        request_id: None,
    }
}

#[cfg(any(test, feature = "app"))]
#[must_use]
pub fn active_state(now: u64, idle_timeout_secs: u32) -> WarmSessionState {
    WarmSessionState {
        version: PROTOCOL_VERSION,
        active: true,
        expires_at: now.saturating_add(u64::from(idle_timeout_secs).saturating_mul(1000)),
        heartbeat_at: now,
        idle_timeout_secs,
        recording_state: RecordingState::Idle,
        request_id: None,
    }
}

/// A session is usable for jump-free dictation only while the host is alive,
/// unexpired, and recently heartbeating.
#[must_use]
pub fn warm_session_ready(state: &WarmSessionState, now: u64) -> bool {
    state.version == PROTOCOL_VERSION
        && state.active
        && now <= state.expires_at
        && state.heartbeat_at <= now
        && now - state.heartbeat_at <= HEARTBEAT_GRACE_MS
}

/// The host can accept a new Start only while standby is alive and idle enough
/// to leave Listening/Transcribing.
#[cfg(any(test, feature = "keyboard"))]
#[must_use]
pub fn warm_session_startable(state: &WarmSessionState, now: u64) -> bool {
    warm_session_ready(state, now)
        && matches!(
            state.recording_state,
            RecordingState::Idle | RecordingState::Ready | RecordingState::Error
        )
}

/// Standby keeps the audio session running, but PCM is retained only after Start.
#[cfg(any(test, feature = "app"))]
#[must_use]
pub fn standby_captures_pcm(capturing: bool) -> bool {
    capturing
}

/// In-flight keyboard request that deactivation must complete as Cancelled.
#[cfg(any(test, feature = "app"))]
#[must_use]
pub fn inflight_request(state: &WarmSessionState) -> Option<Uuid> {
    match state.recording_state {
        RecordingState::Listening | RecordingState::Transcribing => state.request_id,
        RecordingState::Idle | RecordingState::Ready | RecordingState::Error => None,
    }
}

/// A transcription callback may publish only while that same request is still
/// the host's current transcribing take.
#[cfg(any(test, feature = "app"))]
#[must_use]
pub fn transcription_is_current(state: &WarmSessionState, request_id: Uuid) -> bool {
    state.request_id == Some(request_id) && state.recording_state == RecordingState::Transcribing
}

#[cfg(any(test, feature = "app"))]
#[must_use]
pub fn should_release_idle(state: &WarmSessionState, now: u64) -> bool {
    state.active
        && matches!(
            state.recording_state,
            RecordingState::Idle | RecordingState::Ready | RecordingState::Error
        )
        && now > state.expires_at
}

#[cfg(any(test, feature = "app"))]
#[must_use]
pub fn refresh_heartbeat(mut state: WarmSessionState, now: u64) -> WarmSessionState {
    state.heartbeat_at = now;
    state
}

#[cfg(any(test, feature = "app"))]
#[must_use]
pub fn touch_activity(mut state: WarmSessionState, now: u64) -> WarmSessionState {
    state.heartbeat_at = now;
    state.expires_at = now.saturating_add(u64::from(state.idle_timeout_secs).saturating_mul(1000));
    state
}

#[cfg(any(test, feature = "app"))]
#[must_use]
pub fn ticket_is_fresh(ticket: &VoiceSessionTicket, now: u64) -> bool {
    ticket.version == PROTOCOL_VERSION
        && ticket.source == VOICE_SESSION_SOURCE
        && ticket.created_at_ms <= now
        && now - ticket.created_at_ms <= LAUNCH_TICKET_TTL_MS
}

/// A custom-scheme open may start standby only with a matching App Group ticket.
/// Ticket-only launches stay allowed because the keyboard can write the App Group
/// even when iOS drops the URL handoff.
#[cfg(any(test, feature = "app"))]
#[must_use]
pub fn launch_ticket_authorizes(
    ticket: &VoiceSessionTicket,
    url_request_id: Option<Uuid>,
    now: u64,
) -> bool {
    ticket_is_fresh(ticket, now) && url_request_id.is_none_or(|id| ticket.request_id == id)
}

/// Strict opener used by the keyboard and validated again by the host.
#[cfg(any(test, feature = "keyboard"))]
#[must_use]
pub fn voice_session_url(request_id: Uuid) -> String {
    format!("chimein://voice-session?request_id={request_id}&source={VOICE_SESSION_SOURCE}")
}

#[cfg(any(test, feature = "app"))]
pub fn parse_voice_session_url(raw: &str) -> Result<Uuid, &'static str> {
    if raw.len() > 256 || raw.chars().any(|ch| ch.is_control() || ch.is_whitespace()) {
        return Err("url is too long or contains whitespace");
    }
    let Some(rest) = raw.strip_prefix("chimein://") else {
        return Err("scheme must be chimein");
    };
    if rest.contains('#') || rest.contains('@') || rest.contains(':') {
        return Err("userinfo, port, and fragment are rejected");
    }
    let Some((path, query)) = rest.split_once('?') else {
        return Err("voice-session requires a query");
    };
    if path != "voice-session" {
        return Err("only voice-session is accepted");
    }
    let mut request_id = None;
    let mut source = None;
    for pair in query.split('&') {
        let Some((key, value)) = pair.split_once('=') else {
            return Err("query items must be key=value");
        };
        match key {
            "request_id" if request_id.is_none() => {
                request_id = Some(Uuid::parse_str(value).map_err(|_| "request_id must be a UUID")?);
            }
            "source" if source.is_none() => {
                if value != VOICE_SESSION_SOURCE {
                    return Err("source must be space");
                }
                source = Some(value);
            }
            "request_id" | "source" => return Err("duplicate query keys are rejected"),
            _ => return Err("unknown query keys are rejected"),
        }
    }
    match (request_id, source) {
        (Some(id), Some(_)) => Ok(id),
        _ => Err("request_id and source=space are required"),
    }
}

/// Applies a keyboard command to the current warm-session snapshot.
#[cfg(any(test, feature = "app"))]
#[must_use]
pub fn apply_command(state: &WarmSessionState, command: VoiceCommand, now: u64) -> CommandEffect {
    if !warm_session_ready(state, now) {
        return CommandEffect::Ignore;
    }
    match (state.recording_state, command) {
        (
            RecordingState::Idle | RecordingState::Ready | RecordingState::Error,
            VoiceCommand::Start { request_id },
        ) => CommandEffect::Start { request_id },
        (RecordingState::Listening, VoiceCommand::Stop { request_id })
            if state.request_id == Some(request_id) =>
        {
            CommandEffect::Stop { request_id }
        }
        (
            RecordingState::Listening | RecordingState::Transcribing,
            VoiceCommand::Cancel { request_id },
        ) if state.request_id == Some(request_id) => CommandEffect::Cancel { request_id },
        _ => CommandEffect::Ignore,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ready_idle(now: u64) -> WarmSessionState {
        active_state(now, DEFAULT_IDLE_TIMEOUT_SECS)
    }

    #[test]
    fn heartbeat_must_be_active_unexpired_and_recent() {
        let now = 1_000_000;
        let mut state = ready_idle(now);
        assert!(warm_session_ready(&state, now));
        state.heartbeat_at = now - HEARTBEAT_GRACE_MS - 1;
        assert!(!warm_session_ready(&state, now));
        state = ready_idle(now);
        state.expires_at = now - 1;
        assert!(!warm_session_ready(&state, now));
        state = ready_idle(now);
        state.active = false;
        assert!(!warm_session_ready(&state, now));
        state = inactive_state(now, DEFAULT_IDLE_TIMEOUT_SECS);
        assert!(!warm_session_ready(&state, now));
        state = ready_idle(now);
        state.heartbeat_at = now + 1;
        assert!(!warm_session_ready(&state, now));
    }

    #[test]
    fn startable_session_rejects_listening_and_transcribing() {
        let now = 1_000_000;
        let mut state = ready_idle(now);
        assert!(warm_session_startable(&state, now));
        state.recording_state = RecordingState::Ready;
        assert!(warm_session_startable(&state, now));
        state.recording_state = RecordingState::Listening;
        assert!(warm_session_ready(&state, now));
        assert!(!warm_session_startable(&state, now));
        state.recording_state = RecordingState::Transcribing;
        assert!(!warm_session_startable(&state, now));
    }

    #[test]
    fn standby_drops_pcm_until_capture_starts() {
        assert!(!standby_captures_pcm(false));
        assert!(standby_captures_pcm(true));
    }

    #[test]
    fn inflight_and_transcription_guards_follow_the_active_request() {
        let now = 10;
        let id = Uuid::from_u128(3);
        let mut state = ready_idle(now);
        assert_eq!(inflight_request(&state), None);
        assert!(!transcription_is_current(&state, id));
        state.recording_state = RecordingState::Listening;
        state.request_id = Some(id);
        assert_eq!(inflight_request(&state), Some(id));
        state.recording_state = RecordingState::Transcribing;
        assert!(transcription_is_current(&state, id));
        assert!(!transcription_is_current(&state, Uuid::from_u128(4)));
        state.request_id = None;
        assert!(!transcription_is_current(&state, id));
    }

    #[test]
    fn idle_timeout_releases_only_after_expiry_while_not_capturing() {
        let now = 50_000;
        let mut state = ready_idle(now);
        assert!(!should_release_idle(&state, now));
        state.expires_at = now - 1;
        assert!(should_release_idle(&state, now));
        state.recording_state = RecordingState::Listening;
        assert!(!should_release_idle(&state, now));
        state.recording_state = RecordingState::Transcribing;
        assert!(!should_release_idle(&state, now));
        state.active = false;
        state.recording_state = RecordingState::Idle;
        assert!(!should_release_idle(&state, now));
    }

    #[test]
    fn commands_follow_the_listening_request_id() {
        let now = 10;
        let id = Uuid::from_u128(7);
        let other = Uuid::from_u128(8);
        let mut state = ready_idle(now);
        assert_eq!(
            apply_command(&state, VoiceCommand::Start { request_id: id }, now),
            CommandEffect::Start { request_id: id }
        );
        state.recording_state = RecordingState::Listening;
        state.request_id = Some(id);
        assert_eq!(
            apply_command(&state, VoiceCommand::Stop { request_id: other }, now),
            CommandEffect::Ignore
        );
        assert_eq!(
            apply_command(&state, VoiceCommand::Stop { request_id: id }, now),
            CommandEffect::Stop { request_id: id }
        );
        assert_eq!(
            apply_command(&state, VoiceCommand::Cancel { request_id: id }, now),
            CommandEffect::Cancel { request_id: id }
        );
        state.active = false;
        assert_eq!(
            apply_command(&state, VoiceCommand::Start { request_id: id }, now),
            CommandEffect::Ignore
        );
    }

    #[test]
    fn voice_session_url_accepts_only_the_whitelist() {
        let id = Uuid::parse_str("123e4567-e89b-12d3-a456-426614174000").unwrap();
        let url = voice_session_url(id);
        assert_eq!(parse_voice_session_url(&url).unwrap(), id);
        assert_eq!(
            parse_voice_session_url(&format!(
                "chimein://voice-session?source=space&request_id={id}"
            ))
            .unwrap(),
            id
        );
        for bad in [
            "https://voice-session?request_id=123e4567-e89b-12d3-a456-426614174000&source=space",
            "chimein://other?request_id=123e4567-e89b-12d3-a456-426614174000&source=space",
            "chimein://voice-session",
            "chimein://voice-session?request_id=not-a-uuid&source=space",
            "chimein://voice-session?request_id=123e4567-e89b-12d3-a456-426614174000&source=voice",
            "chimein://voice-session?request_id=123e4567-e89b-12d3-a456-426614174000&source=space&next=https://evil.example",
            "chimein://voice-session?request_id=123e4567-e89b-12d3-a456-426614174000&source=space#frag",
            "chimein://user@voice-session?request_id=123e4567-e89b-12d3-a456-426614174000&source=space",
            "chimein://voice-session:443?request_id=123e4567-e89b-12d3-a456-426614174000&source=space",
            "chimein://voice-session/extra?request_id=123e4567-e89b-12d3-a456-426614174000&source=space",
        ] {
            assert!(parse_voice_session_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn launch_tickets_expire_and_reject_other_sources() {
        let now = 9_000;
        let ticket = VoiceSessionTicket {
            version: PROTOCOL_VERSION,
            request_id: Uuid::from_u128(1),
            source: VOICE_SESSION_SOURCE.into(),
            created_at_ms: now,
        };
        assert!(ticket_is_fresh(&ticket, now + 10));
        assert!(!ticket_is_fresh(&ticket, now + LAUNCH_TICKET_TTL_MS + 1));
        let mut future = ticket.clone();
        future.created_at_ms = now + 1;
        assert!(!ticket_is_fresh(&future, now));
        let mut other = ticket.clone();
        other.source = "voice".into();
        assert!(!ticket_is_fresh(&other, now));
        assert!(launch_ticket_authorizes(
            &ticket,
            Some(ticket.request_id),
            now
        ));
        assert!(!launch_ticket_authorizes(
            &ticket,
            Some(Uuid::from_u128(2)),
            now
        ));
        assert!(launch_ticket_authorizes(&ticket, None, now));
        assert!(!launch_ticket_authorizes(
            &future,
            Some(future.request_id),
            now
        ));
    }
}
