//! Microphone preference, hotplug fallback, and level normalization.
//!
//! Capture stays closed until Try dictation or a dictation shortcut starts a
//! session. A missing preferred device falls back to the system default without
//! forgetting the preference, so the preferred device can return on replug.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MicDevice {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MicRoute {
    /// Persisted preference. `None` follows the system default.
    pub preferred_id: Option<String>,
    /// Device passed to the recorder. `None` opens the current system default.
    pub capture_id: Option<String>,
    pub fallback: bool,
    pub label_zh: String,
    pub label_en: String,
}

impl MicRoute {
    pub fn label(&self, zh: bool) -> &str {
        if zh {
            &self.label_zh
        } else {
            &self.label_en
        }
    }
}

fn default_name(devices: &[MicDevice]) -> &str {
    devices
        .iter()
        .find(|device| device.is_default)
        .or_else(|| devices.first())
        .map(|device| device.name.as_str())
        .unwrap_or("Built-in")
}

/// Resolve the device used for the next recording.
///
/// A missing preferred id falls back to the system default and keeps the
/// preference so a later reconnect can restore it. Manual selection replaces
/// the preference through the caller.
pub fn reconcile(preferred_id: Option<&str>, devices: &[MicDevice]) -> MicRoute {
    let default = default_name(devices);
    if let Some(id) = preferred_id {
        if let Some(found) = devices.iter().find(|device| device.id == id) {
            return MicRoute {
                preferred_id: Some(id.to_owned()),
                capture_id: Some(id.to_owned()),
                fallback: false,
                label_zh: found.name.clone(),
                label_en: found.name.clone(),
            };
        }
        return MicRoute {
            preferred_id: Some(id.to_owned()),
            capture_id: None,
            fallback: true,
            label_zh: format!("已回退至系统默认 · {default}"),
            label_en: format!("Fell back to system default · {default}"),
        };
    }
    MicRoute {
        preferred_id: None,
        capture_id: None,
        fallback: false,
        label_zh: format!("系统默认 · {default}"),
        label_en: format!("System default · {default}"),
    }
}

fn ids_match(preferred: &str, recorder_id: &str) -> bool {
    recorder_id == preferred
        || recorder_id
            .strip_prefix("coreaudio:")
            .is_some_and(|uid| uid == preferred)
        || preferred
            .strip_prefix("coreaudio:")
            .is_some_and(|uid| uid == recorder_id)
}

/// Map a persisted AVCapture unique ID to a handy-recorder device id.
///
/// A missing device returns `None` so the next open uses the system default
/// instead of failing on a stale id.
pub fn recorder_id(preferred_id: Option<&str>, recorder_ids: &[String]) -> Option<String> {
    let preferred = preferred_id?;
    recorder_ids
        .iter()
        .find(|id| ids_match(preferred, id))
        .cloned()
}

/// RMS of samples in `[-1, 1]`. Empty input is silence.
pub fn pcm_rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let power = samples.iter().map(|sample| sample * sample).sum::<f32>() / samples.len() as f32;
    power.sqrt()
}

/// Map RMS to a meter level in `[0, 1]`.
///
/// Values at or below the noise floor stay dark. Speech rises quickly and
/// full-scale input clamps at 1. The live overlay still uses spectrum gain;
/// this curve is the PCM normalization contract covered by unit tests.
#[cfg_attr(not(test), allow(dead_code))]
pub fn normalize_level(rms: f32) -> f32 {
    if !rms.is_finite() || rms <= 0.02 {
        return 0.0;
    }
    ((rms - 0.02) / 0.28).clamp(0.0, 1.0).powf(0.65)
}

/// Device id a live session should keep open.
///
/// A missing preferred device records from the current system default.
pub fn active_device_id(preferred_id: Option<&str>, devices: &[MicDevice]) -> Option<String> {
    let route = reconcile(preferred_id, devices);
    route.capture_id.or_else(|| {
        devices
            .iter()
            .find(|device| device.is_default)
            .or_else(|| devices.first())
            .map(|device| device.id.clone())
    })
}

/// True when the device a session opened is no longer in the input list.
pub fn recording_device_missing(recording_id: Option<&str>, devices: &[MicDevice]) -> bool {
    match recording_id {
        Some(id) => devices.iter().all(|device| device.id != id),
        None => devices.is_empty(),
    }
}

/// Map a handy-recorder device id onto the AVCapture unique ID used by the
/// session loss check. Recorder ids may carry a `coreaudio:` prefix.
pub fn listed_id_for_opened(opened_id: &str, devices: &[MicDevice]) -> Option<String> {
    devices
        .iter()
        .find(|device| device.id == opened_id || ids_match(&device.id, opened_id))
        .map(|device| device.id.clone())
}

/// True when a background microphone list is still the latest requested snapshot.
pub fn mic_snapshot_is_current(snapshot_gen: u64, latest_gen: u64) -> bool {
    snapshot_gen == latest_gen
}

/// Existing overlay meter: RMS of spectrum buckets, lightly gained and clamped.
pub fn spectrum_meter_level(levels: &[f32]) -> f32 {
    if levels.is_empty() {
        return 0.0;
    }
    (pcm_rms(levels) * 1.15).min(1.0)
}

/// One-pole smoothing so the settings meter moves without jumping.
pub fn smooth_level(previous: f32, next: f32) -> f32 {
    let previous = if previous.is_finite() {
        previous.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let next = if next.is_finite() {
        next.clamp(0.0, 1.0)
    } else {
        0.0
    };
    previous * 0.62 + next * 0.38
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mic(id: &str, name: &str, is_default: bool) -> MicDevice {
        MicDevice {
            id: id.into(),
            name: name.into(),
            is_default,
        }
    }

    fn devices() -> Vec<MicDevice> {
        vec![
            mic("BuiltInMicrophoneDevice", "MacBook Pro Microphone", true),
            mic("usb-wireless", "Wireless Mic Rx", false),
        ]
    }

    #[test]
    fn missing_preferred_device_falls_back_to_system_default_and_keeps_preference() {
        let route = reconcile(
            Some("usb-wireless"),
            &[mic(
                "BuiltInMicrophoneDevice",
                "MacBook Pro Microphone",
                true,
            )],
        );
        assert_eq!(route.preferred_id.as_deref(), Some("usb-wireless"));
        assert_eq!(route.capture_id, None);
        assert!(route.fallback);
        assert_eq!(route.label_zh, "已回退至系统默认 · MacBook Pro Microphone");
        assert_eq!(
            route.label_en,
            "Fell back to system default · MacBook Pro Microphone"
        );
    }

    #[test]
    fn preferred_device_returns_after_reconnect_when_user_did_not_reselect() {
        let gone = reconcile(
            Some("usb-wireless"),
            &[mic(
                "BuiltInMicrophoneDevice",
                "MacBook Pro Microphone",
                true,
            )],
        );
        let back = reconcile(gone.preferred_id.as_deref(), &devices());
        assert!(!back.fallback);
        assert_eq!(back.capture_id.as_deref(), Some("usb-wireless"));
        assert_eq!(back.label_en, "Wireless Mic Rx");
    }

    #[test]
    fn manual_reselection_replaces_the_preferred_device() {
        let chosen = reconcile(Some("BuiltInMicrophoneDevice"), &devices());
        assert_eq!(
            chosen.preferred_id.as_deref(),
            Some("BuiltInMicrophoneDevice")
        );
        assert_eq!(
            chosen.capture_id.as_deref(),
            Some("BuiltInMicrophoneDevice")
        );
        assert!(!chosen.fallback);
    }

    #[test]
    fn system_default_preference_follows_the_current_default_device() {
        let route = reconcile(None, &devices());
        assert_eq!(route.preferred_id, None);
        assert_eq!(route.capture_id, None);
        assert!(!route.fallback);
        assert_eq!(route.label_zh, "系统默认 · MacBook Pro Microphone");
        assert_eq!(route.label_en, "System default · MacBook Pro Microphone");
    }

    #[test]
    fn recorder_id_accepts_avcapture_uid_and_coreaudio_prefixed_id() {
        let ids = vec![
            "coreaudio:BuiltInMicrophoneDevice".into(),
            "coreaudio:usb-wireless".into(),
        ];
        assert_eq!(
            recorder_id(Some("usb-wireless"), &ids).as_deref(),
            Some("coreaudio:usb-wireless")
        );
        assert_eq!(
            recorder_id(Some("coreaudio:usb-wireless"), &ids).as_deref(),
            Some("coreaudio:usb-wireless")
        );
        assert_eq!(recorder_id(Some("missing"), &ids), None);
        assert_eq!(recorder_id(None, &ids), None);
    }

    #[test]
    fn pcm_rms_is_zero_for_silence_and_matches_a_constant_signal() {
        assert_eq!(pcm_rms(&[]), 0.0);
        assert_eq!(pcm_rms(&[0.0, 0.0, 0.0]), 0.0);
        let rms = pcm_rms(&[0.5, -0.5, 0.5, -0.5]);
        assert!((rms - 0.5).abs() < 1e-6);
    }

    #[test]
    fn normalize_level_clamps_and_lifts_speech_above_the_noise_floor() {
        assert_eq!(normalize_level(0.0), 0.0);
        assert_eq!(normalize_level(f32::NAN), 0.0);
        assert!(normalize_level(0.01) < normalize_level(0.2));
        assert_eq!(normalize_level(2.0), 1.0);
        assert!(normalize_level(0.2) > 0.3);
    }

    #[test]
    fn spectrum_meter_level_matches_the_overlay_gain_and_clamp() {
        assert_eq!(spectrum_meter_level(&[]), 0.0);
        assert_eq!(spectrum_meter_level(&[0.0, 0.0]), 0.0);
        let level = spectrum_meter_level(&[0.5, 0.5]);
        assert!((level - 0.575).abs() < 1e-5);
        assert_eq!(spectrum_meter_level(&[1.0, 1.0]), 1.0);
    }

    #[test]
    fn smooth_level_moves_toward_the_new_sample_without_jumping() {
        let smoothed = smooth_level(0.0, 1.0);
        assert!(smoothed > 0.0 && smoothed < 1.0);
        assert_eq!(smooth_level(0.4, 0.4), 0.4);
    }

    #[test]
    fn disconnect_of_an_unused_device_does_not_end_the_active_session() {
        let remaining = [mic(
            "BuiltInMicrophoneDevice",
            "MacBook Pro Microphone",
            true,
        )];
        assert!(!recording_device_missing(
            Some("BuiltInMicrophoneDevice"),
            &remaining
        ));
        assert!(recording_device_missing(Some("usb-wireless"), &remaining));
        assert!(recording_device_missing(None, &[]));
        assert_eq!(
            active_device_id(Some("usb-wireless"), &remaining).as_deref(),
            Some("BuiltInMicrophoneDevice")
        );
        assert_eq!(
            active_device_id(Some("usb-wireless"), &devices()).as_deref(),
            Some("usb-wireless")
        );
    }

    #[test]
    fn opened_recorder_id_maps_back_to_the_listed_avcapture_id() {
        assert_eq!(
            listed_id_for_opened("coreaudio:BuiltInMicrophoneDevice", &devices()).as_deref(),
            Some("BuiltInMicrophoneDevice")
        );
        assert_eq!(
            listed_id_for_opened("usb-wireless", &devices()).as_deref(),
            Some("usb-wireless")
        );
        assert_eq!(listed_id_for_opened("coreaudio:gone", &devices()), None);
    }

    #[test]
    fn stale_microphone_snapshot_is_discarded() {
        assert!(mic_snapshot_is_current(3, 3));
        assert!(!mic_snapshot_is_current(2, 3));
    }
}
