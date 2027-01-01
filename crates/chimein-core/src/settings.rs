//! Versioned local preferences and shortcut binding validation (M93-M102).

use crate::{connections::PrivacyConsent, i18n::Locale, writing::WritingConfig};
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub const PREFERENCES_SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShortcutKind {
    SoloModifier,
    FunctionKey,
    Chord,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShortcutBinding {
    pub kind: ShortcutKind,
    /// macOS virtual key code (e.g., 56 = Left Shift, 60 = Right Shift, 63 = Fn).
    pub key_code: u16,
    /// Bitmask of required modifiers (Shift=1, Control=2, Option=4, Command=8, Function=16).
    pub modifier_mask: u32,
    /// Optional side for solo modifiers ("left" / "right").
    pub side: Option<String>,
    /// Human-readable display label (rebuilt from current keyboard layout when displayed).
    pub label: String,
}

impl ShortcutBinding {
    pub fn left_shift() -> Self {
        Self {
            kind: ShortcutKind::SoloModifier,
            key_code: 56,
            modifier_mask: 1,
            side: Some("left".into()),
            label: "Left ⇧ Shift".into(),
        }
    }

    pub fn right_shift() -> Self {
        Self {
            kind: ShortcutKind::SoloModifier,
            key_code: 60,
            modifier_mask: 1,
            side: Some("right".into()),
            label: "Right ⇧ Shift".into(),
        }
    }

    pub fn fn_key() -> Self {
        Self {
            kind: ShortcutKind::SoloModifier,
            key_code: 63,
            modifier_mask: 16,
            side: None,
            label: "Fn (🌐)".into(),
        }
    }

    pub fn function_number(code: u16) -> Option<usize> {
        const KEYS: [u16; 20] = [
            122, 120, 99, 118, 96, 97, 98, 100, 101, 109, 103, 111, 105, 107, 113, 106, 64, 79, 80,
            90,
        ];
        KEYS.iter().position(|key| *key == code).map(|i| i + 1)
    }

    pub fn validate_with(&self, other: Option<&Self>) -> Result<()> {
        self.validate()?;
        if other.is_some_and(|b| self.conflicts_with(b)) {
            bail!("Hold and Hands-Free shortcuts must be different");
        }
        Ok(())
    }

    pub fn validate(&self) -> Result<()> {
        const VK_RETURN: u16 = 36;
        const VK_TAB: u16 = 48;
        const VK_SPACE: u16 = 49;
        const VK_ESC: u16 = 53;
        const VK_Q: u16 = 12;
        const VK_W: u16 = 13;
        const VK_C: u16 = 8;
        const VK_V: u16 = 9;
        const VK_X: u16 = 7;
        const VK_Z: u16 = 6;

        if matches!(self.key_code, VK_RETURN | VK_ESC) {
            bail!("Return and Escape cannot be bound as dictation shortcuts");
        }
        match self.kind {
            ShortcutKind::SoloModifier => {
                if self.modifier_mask == 0 {
                    bail!("Solo modifier requires a modifier flag");
                }
            }
            ShortcutKind::FunctionKey => {
                if Self::function_number(self.key_code).is_none() {
                    bail!("Unmodified non-function key cannot be bound");
                }
            }
            ShortcutKind::Chord => {
                if self.modifier_mask == 0 {
                    bail!("Unmodified text-producing keys cannot be bound");
                }
                let cmd_only = self.modifier_mask == 8;
                if cmd_only
                    && matches!(
                        self.key_code,
                        VK_Q | VK_W | VK_C | VK_V | VK_X | VK_Z | VK_TAB | VK_SPACE
                    )
                {
                    bail!("Reserved system shortcut cannot be bound");
                }
            }
        }
        Ok(())
    }

    pub fn conflicts_with(&self, other: &Self) -> bool {
        self.key_code == other.key_code
            && self.modifier_mask == other.modifier_mask
            && self.side == other.side
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preferences {
    pub schema_version: u32,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "read_ui_language"
    )]
    pub ui_language: Option<Locale>,
    pub selected_model_id: String,
    pub live_preview: bool,
    #[serde(default = "default_true")]
    pub auto_space_cjk: bool,
    pub hold_shortcut: Option<ShortcutBinding>,
    pub hands_free_shortcut: Option<ShortcutBinding>,
    /// `None` follows macOS System default input device.
    pub microphone_id: Option<String>,
    #[serde(default)]
    pub onboarding_completed: bool,
    // Older apps always saved completed=false, including for daily users.
    // Only an explicitly started guide may resume after a model or language save.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub onboarding_in_progress: bool,
    #[serde(default)]
    pub writing: WritingConfig,
    #[serde(default)]
    pub privacy_consent: PrivacyConsent,
}

fn default_true() -> bool {
    true
}

fn read_ui_language<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Locale>, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).ok())
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            schema_version: PREFERENCES_SCHEMA_VERSION,
            ui_language: None,
            selected_model_id: crate::registry::QWEN_MODEL_ID.into(),
            live_preview: false,
            auto_space_cjk: true,
            hold_shortcut: None,
            hands_free_shortcut: None,
            microphone_id: None,
            onboarding_completed: false,
            onboarding_in_progress: false,
            writing: WritingConfig::default(),
            privacy_consent: PrivacyConsent::default(),
        }
    }
}

impl Preferences {
    pub fn default_path() -> Result<PathBuf> {
        Ok(crate::app_data_dir()?.join("preferences.json"))
    }

    pub fn load(path: &Path) -> Result<Self> {
        if !path.is_file() {
            return Ok(Self::default());
        }
        let raw = fs::read_to_string(path)?;
        let prefs: Self = serde_json::from_str(&raw)?;
        Ok(prefs)
    }

    pub fn save_atomic(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("json.tmp");
        let bytes = serde_json::to_vec_pretty(self)?;
        fs::write(&tmp, bytes)?;
        fs::rename(&tmp, path)?;
        Ok(())
    }

    pub fn finish_onboarding(&mut self, path: &Path) -> Result<()> {
        let mut next = self.clone();
        next.onboarding_completed = true;
        next.onboarding_in_progress = false;
        next.save_atomic(path)?;
        *self = next;
        Ok(())
    }

    pub fn save_ui_language(&mut self, path: &Path, language: Option<Locale>) -> Result<()> {
        let mut next = self.clone();
        next.ui_language = language;
        next.save_atomic(path)?;
        *self = next;
        Ok(())
    }

    pub fn save_auto_space_cjk(&mut self, path: &Path, enabled: bool) -> Result<()> {
        let mut next = self.clone();
        next.auto_space_cjk = enabled;
        next.save_atomic(path)?;
        *self = next;
        Ok(())
    }

    pub fn set_hold_shortcut(&mut self, binding: Option<ShortcutBinding>) -> Result<()> {
        if let Some(ref b) = binding {
            b.validate_with(self.hands_free_shortcut.as_ref())?;
        }
        self.hold_shortcut = binding;
        Ok(())
    }

    pub fn set_hands_free_shortcut(&mut self, binding: Option<ShortcutBinding>) -> Result<()> {
        if let Some(ref b) = binding {
            b.validate_with(self.hold_shortcut.as_ref())?;
        }
        self.hands_free_shortcut = binding;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_install_starts_with_unbound_shortcuts_and_qwen_default() {
        let p = Preferences::default();
        assert_eq!(p.selected_model_id, crate::registry::QWEN_MODEL_ID);
        assert!(!p.live_preview);
        assert!(p.auto_space_cjk);
        assert!(p.hold_shortcut.is_none());
        assert!(p.hands_free_shortcut.is_none());
    }

    #[test]
    fn legacy_preferences_without_auto_space_cjk_default_to_true() {
        let mut legacy = serde_json::to_value(Preferences::default()).unwrap();
        legacy.as_object_mut().unwrap().remove("auto_space_cjk");
        let loaded: Preferences = serde_json::from_value(legacy).unwrap();
        assert!(loaded.auto_space_cjk);
    }

    #[test]
    fn save_auto_space_cjk_preserves_state_on_write_failure() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("preferences.json");
        let mut prefs = Preferences::default();
        prefs.save_atomic(&file).unwrap();
        assert!(prefs.auto_space_cjk);

        fs::create_dir(file.with_extension("json.tmp")).unwrap();
        assert!(prefs.save_auto_space_cjk(&file, false).is_err());
        assert!(prefs.auto_space_cjk);
        assert!(Preferences::load(&file).unwrap().auto_space_cjk);

        fs::remove_dir(file.with_extension("json.tmp")).unwrap();
        prefs.save_auto_space_cjk(&file, false).unwrap();
        assert!(!prefs.auto_space_cjk);
        assert!(!Preferences::load(&file).unwrap().auto_space_cjk);
    }

    #[test]
    fn rejects_duplicates_esc_return_and_reserved_chords() {
        let mut p = Preferences::default();
        p.set_hold_shortcut(Some(ShortcutBinding::left_shift()))
            .unwrap();

        // Duplicate with hold rejected
        assert!(p
            .set_hands_free_shortcut(Some(ShortcutBinding::left_shift()))
            .is_err());

        // Independent right shift allowed for hands-free
        p.set_hands_free_shortcut(Some(ShortcutBinding::right_shift()))
            .unwrap();

        // Esc / Return / Cmd+Q / unmodified 'a' rejected
        for bad in [
            ShortcutBinding {
                kind: ShortcutKind::Chord,
                key_code: 53,
                modifier_mask: 8,
                side: None,
                label: "Cmd+Esc".into(),
            },
            ShortcutBinding {
                kind: ShortcutKind::Chord,
                key_code: 12,
                modifier_mask: 8,
                side: None,
                label: "Cmd+Q".into(),
            },
            ShortcutBinding {
                kind: ShortcutKind::Chord,
                key_code: 0,
                modifier_mask: 0,
                side: None,
                label: "A".into(),
            },
        ] {
            assert!(p.set_hold_shortcut(Some(bad)).is_err());
        }

        // Clearing one leaves the other intact (M101)
        p.set_hold_shortcut(None).unwrap();
        assert!(p.hold_shortcut.is_none());
        assert_eq!(p.hands_free_shortcut, Some(ShortcutBinding::right_shift()));
    }

    #[test]
    fn language_round_trips_without_changing_other_preferences() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("preferences.json");
        let mut original = Preferences {
            selected_model_id: crate::registry::NEMOTRON_MODEL_ID.into(),
            live_preview: true,
            hold_shortcut: Some(ShortcutBinding::left_shift()),
            hands_free_shortcut: Some(ShortcutBinding::right_shift()),
            microphone_id: Some("Studio".into()),
            onboarding_completed: true,
            ..Default::default()
        };
        original.writing.translation_target = "Japanese".into();
        original.privacy_consent.allow_translate = true;
        original.save_atomic(&file).unwrap();
        let mut prefs = Preferences::load(&file).unwrap();
        assert_eq!(prefs.ui_language, None);
        let mut future = serde_json::to_value(&original).unwrap();
        future["ui_language"] = "unsupported".into();
        assert_eq!(
            serde_json::from_value::<Preferences>(future).unwrap(),
            original
        );
        for (choice, tag) in [
            (Some(Locale::ZhHans), Some("zh-Hans")),
            (Some(Locale::En), Some("en")),
            (None, None),
        ] {
            prefs.save_ui_language(&file, choice).unwrap();
            let json: serde_json::Value =
                serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
            assert_eq!(
                json.get("ui_language"),
                tag.map(serde_json::Value::from).as_ref()
            );
            prefs = Preferences::load(&file).unwrap();
            assert_eq!(
                prefs,
                Preferences {
                    ui_language: choice,
                    ..original.clone()
                }
            );
        }
        fs::create_dir(file.with_extension("json.tmp")).unwrap();
        assert!(prefs.save_ui_language(&file, Some(Locale::En)).is_err());
        assert_eq!(prefs, original);
        assert_eq!(Preferences::load(&file).unwrap(), original);
    }

    #[test]
    fn atomic_save_and_reload_preserves_preferences() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("preferences.json");
        let mut p = Preferences::default();
        p.set_hold_shortcut(Some(ShortcutBinding::left_shift()))
            .unwrap();
        p.microphone_id = Some("BuiltInMic".into());
        p.onboarding_completed = true;
        p.save_atomic(&file).unwrap();

        let loaded = Preferences::load(&file).unwrap();
        assert_eq!(loaded, p);
    }
}
