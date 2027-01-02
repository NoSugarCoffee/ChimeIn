//! Versioned local preferences and shortcut binding validation (M93-M102).

use crate::{
    connections::{ConnectionProfile, PrivacyConsent},
    i18n::Locale,
    writing::WritingConfig,
};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::{
    fmt, fs,
    path::{Path, PathBuf},
};

pub const PREFERENCES_SCHEMA_VERSION: u32 = 3;

/// Modifier bitmask constants stored in [`ShortcutBinding::modifier_mask`].
pub const MOD_SHIFT: u32 = 1 << 0;
pub const MOD_CONTROL: u32 = 1 << 1;
pub const MOD_OPTION: u32 = 1 << 2;
pub const MOD_COMMAND: u32 = 1 << 3;
pub const MOD_FUNCTION: u32 = 1 << 4;
pub const MOD_STANDARD_MASK: u32 = MOD_SHIFT | MOD_CONTROL | MOD_OPTION | MOD_COMMAND;
pub const MOD_ALL_MASK: u32 = MOD_STANDARD_MASK | MOD_FUNCTION;

const VK_RETURN: u16 = 36;
const VK_TAB: u16 = 48;
const VK_SPACE: u16 = 49;
const VK_BACKSPACE: u16 = 51;
const VK_ESC: u16 = 53;
const VK_CAPS_LOCK: u16 = 57;
const VK_KP_ENTER: u16 = 76;
const VK_Q: u16 = 12;
const VK_W: u16 = 13;
const VK_C: u16 = 8;
const VK_V: u16 = 9;
const VK_X: u16 = 7;
const VK_Z: u16 = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShortcutKind {
    SoloModifier,
    ModifierCombo,
    FunctionKey,
    Chord,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShortcutValidationError {
    /// Bare printable/typing key (e.g. A, Space, Return, Backspace) or Shift-only typing chord.
    UnsafeKey,
    /// Reserved key (Esc, Return, Caps Lock) or reserved system chord (Cmd+Q/W/C/V/X/Z/Tab/Space).
    Reserved,
    /// Malformed modifier mask or keycode for the declared shortcut kind.
    InvalidCombination,
    /// Exact same shortcut is already assigned to the other dictation mode.
    Conflict,
}

impl fmt::Display for ShortcutValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsafeKey => {
                write!(
                    f,
                    "Unmodified typing keys or Shift-only text chords cannot be bound"
                )
            }
            Self::Reserved => {
                write!(f, "Reserved key or system shortcut cannot be bound")
            }
            Self::InvalidCombination => {
                write!(f, "Invalid modifier or key combination")
            }
            Self::Conflict => {
                write!(f, "Hold and Hands-Free shortcuts must be different")
            }
        }
    }
}

impl std::error::Error for ShortcutValidationError {}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShortcutBinding {
    pub kind: ShortcutKind,
    /// macOS virtual key code (e.g., 56 = Left Shift, 60 = Right Shift, 63 = Fn, 0 for ModifierCombo).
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
            modifier_mask: MOD_SHIFT,
            side: Some("left".into()),
            label: "Left ⇧ Shift".into(),
        }
    }

    pub fn right_shift() -> Self {
        Self {
            kind: ShortcutKind::SoloModifier,
            key_code: 60,
            modifier_mask: MOD_SHIFT,
            side: Some("right".into()),
            label: "Right ⇧ Shift".into(),
        }
    }

    pub fn left_control() -> Self {
        Self {
            kind: ShortcutKind::SoloModifier,
            key_code: 59,
            modifier_mask: MOD_CONTROL,
            side: Some("left".into()),
            label: "Left ⌃ Control".into(),
        }
    }

    pub fn right_control() -> Self {
        Self {
            kind: ShortcutKind::SoloModifier,
            key_code: 62,
            modifier_mask: MOD_CONTROL,
            side: Some("right".into()),
            label: "Right ⌃ Control".into(),
        }
    }

    pub fn left_option() -> Self {
        Self {
            kind: ShortcutKind::SoloModifier,
            key_code: 58,
            modifier_mask: MOD_OPTION,
            side: Some("left".into()),
            label: "Left ⌥ Option".into(),
        }
    }

    pub fn right_option() -> Self {
        Self {
            kind: ShortcutKind::SoloModifier,
            key_code: 61,
            modifier_mask: MOD_OPTION,
            side: Some("right".into()),
            label: "Right ⌥ Option".into(),
        }
    }

    pub fn left_command() -> Self {
        Self {
            kind: ShortcutKind::SoloModifier,
            key_code: 55,
            modifier_mask: MOD_COMMAND,
            side: Some("left".into()),
            label: "Left ⌘ Command".into(),
        }
    }

    pub fn right_command() -> Self {
        Self {
            kind: ShortcutKind::SoloModifier,
            key_code: 54,
            modifier_mask: MOD_COMMAND,
            side: Some("right".into()),
            label: "Right ⌘ Command".into(),
        }
    }

    pub fn fn_key() -> Self {
        Self {
            kind: ShortcutKind::SoloModifier,
            key_code: 63,
            modifier_mask: MOD_FUNCTION,
            side: None,
            label: "Fn (🌐)".into(),
        }
    }

    pub fn solo_from_key_code(key_code: u16) -> Option<Self> {
        Some(match key_code {
            54 => Self::right_command(),
            55 => Self::left_command(),
            56 => Self::left_shift(),
            58 => Self::left_option(),
            59 => Self::left_control(),
            60 => Self::right_shift(),
            61 => Self::right_option(),
            62 => Self::right_control(),
            63 => Self::fn_key(),
            _ => return None,
        })
    }

    pub fn modifier_combo(
        modifier_mask: u32,
    ) -> std::result::Result<Self, ShortcutValidationError> {
        let mask = modifier_mask & MOD_ALL_MASK;
        if modifier_mask & !MOD_ALL_MASK != 0 || mask.count_ones() < 2 {
            return Err(ShortcutValidationError::InvalidCombination);
        }
        let label = Self::format_modifier_glyphs(mask).join("+");
        Ok(Self {
            kind: ShortcutKind::ModifierCombo,
            key_code: 0,
            modifier_mask: mask,
            side: None,
            label,
        })
    }

    pub fn function_key(key_code: u16) -> std::result::Result<Self, ShortcutValidationError> {
        let Some(n) = Self::function_number(key_code) else {
            return Err(ShortcutValidationError::UnsafeKey);
        };
        Ok(Self {
            kind: ShortcutKind::FunctionKey,
            key_code,
            modifier_mask: 0,
            side: None,
            label: format!("F{n}"),
        })
    }

    pub fn chord(
        key_code: u16,
        modifier_mask: u32,
        key_label: Option<&str>,
    ) -> std::result::Result<Self, ShortcutValidationError> {
        if modifier_mask & !MOD_ALL_MASK != 0 {
            return Err(ShortcutValidationError::InvalidCombination);
        }
        let mask = if Self::is_fn_implicit_key(key_code) {
            modifier_mask & MOD_STANDARD_MASK
        } else {
            modifier_mask & MOD_ALL_MASK
        };
        let mut parts = Self::format_modifier_glyphs(mask);
        let key_token = Self::canonical_key_token(key_code, key_label);
        parts.push(key_token);
        let binding = Self {
            kind: ShortcutKind::Chord,
            key_code,
            modifier_mask: mask,
            side: None,
            label: parts.join("+"),
        };
        binding.validate_binding()?;
        Ok(binding)
    }

    pub fn is_modifier_key(code: u16) -> bool {
        matches!(code, 54..=63)
    }

    /// Keys for which macOS automatically sets `NSEventModifierFlags::Function` / `MaskSecondaryFn`.
    pub fn is_fn_implicit_key(code: u16) -> bool {
        Self::function_number(code).is_some()
            || matches!(
                code,
                114 | 115 | 116 | 117 | 119 | 121 | 123 | 124 | 125 | 126
            )
    }

    pub fn function_number(code: u16) -> Option<usize> {
        const KEYS: [u16; 20] = [
            122, 120, 99, 118, 96, 97, 98, 100, 101, 109, 103, 111, 105, 107, 113, 106, 64, 79, 80,
            90,
        ];
        KEYS.iter().position(|key| *key == code).map(|i| i + 1)
    }

    pub fn effective_chord_mask(&self) -> u32 {
        if Self::is_fn_implicit_key(self.key_code) {
            self.modifier_mask & MOD_STANDARD_MASK
        } else {
            self.modifier_mask & MOD_ALL_MASK
        }
    }

    pub fn format_modifier_glyphs(modifier_mask: u32) -> Vec<String> {
        [
            (MOD_FUNCTION, "Fn"),
            (MOD_CONTROL, "⌃"),
            (MOD_OPTION, "⌥"),
            (MOD_SHIFT, "⇧"),
            (MOD_COMMAND, "⌘"),
        ]
        .into_iter()
        .filter(|(bit, _)| modifier_mask & bit != 0)
        .map(|(_, glyph)| glyph.to_owned())
        .collect()
    }

    pub fn key_name(key_code: u16) -> Option<&'static str> {
        match key_code {
            0 => Some("A"),
            1 => Some("S"),
            2 => Some("D"),
            3 => Some("F"),
            4 => Some("H"),
            5 => Some("G"),
            6 => Some("Z"),
            7 => Some("X"),
            8 => Some("C"),
            9 => Some("V"),
            11 => Some("B"),
            12 => Some("Q"),
            13 => Some("W"),
            14 => Some("E"),
            15 => Some("R"),
            16 => Some("Y"),
            17 => Some("T"),
            18 => Some("1"),
            19 => Some("2"),
            20 => Some("3"),
            21 => Some("4"),
            22 => Some("6"),
            23 => Some("5"),
            24 => Some("="),
            25 => Some("9"),
            26 => Some("7"),
            27 => Some("-"),
            28 => Some("8"),
            29 => Some("0"),
            30 => Some("]"),
            31 => Some("O"),
            32 => Some("U"),
            33 => Some("["),
            34 => Some("I"),
            35 => Some("P"),
            36 => Some("↩"),
            37 => Some("L"),
            38 => Some("J"),
            39 => Some("'"),
            40 => Some("K"),
            41 => Some(";"),
            42 => Some("\\"),
            43 => Some(","),
            44 => Some("/"),
            45 => Some("N"),
            46 => Some("M"),
            47 => Some("."),
            48 => Some("⇥"),
            49 => Some("Space"),
            50 => Some("`"),
            51 => Some("⌫"),
            53 => Some("⎋"),
            76 => Some("⌤"),
            115 => Some("↖"),
            116 => Some("⇞"),
            117 => Some("⌦"),
            119 => Some("↘"),
            121 => Some("⇟"),
            123 => Some("←"),
            124 => Some("→"),
            125 => Some("↓"),
            126 => Some("↑"),
            _ => None,
        }
    }

    fn canonical_key_token(key_code: u16, key_label: Option<&str>) -> String {
        if let Some(n) = Self::function_number(key_code) {
            return format!("F{n}");
        }
        if matches!(
            key_code,
            36 | 48 | 49 | 51 | 53 | 76 | 115 | 116 | 117 | 119 | 121 | 123 | 124 | 125 | 126
        ) {
            if let Some(name) = Self::key_name(key_code) {
                return name.to_owned();
            }
        }
        if let Some(custom) = key_label
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.chars().all(char::is_control))
        {
            return custom.to_uppercase();
        }
        Self::key_name(key_code)
            .map(str::to_owned)
            .unwrap_or_else(|| format!("Key{key_code}"))
    }

    fn stored_key_token(&self) -> Option<&str> {
        let trimmed = self.label.trim();
        if trimmed.is_empty() {
            return None;
        }
        let token = trimmed
            .rsplit(['+', ' '])
            .find(|part| !part.is_empty())
            .filter(|part| !matches!(*part, "⌃" | "⌥" | "⇧" | "⌘" | "Fn"))?;
        Some(token)
    }

    /// Canonical macOS keycap display string for both Simplified Chinese (`zh-Hans`) and English (`en`).
    pub fn display_label(&self, locale: Locale) -> String {
        let zh = locale == Locale::ZhHans;
        match self.kind {
            ShortcutKind::SoloModifier => {
                if self.key_code == 63 || self.modifier_mask == MOD_FUNCTION {
                    return "Fn (🌐)".into();
                }
                let base = Self::solo_from_key_code(self.key_code)
                    .map(|b| b.label)
                    .unwrap_or_else(|| {
                        if !self.label.trim().is_empty() {
                            self.label.clone()
                        } else {
                            let side = match self.side.as_deref() {
                                Some("left") => "Left ",
                                Some("right") => "Right ",
                                _ => "",
                            };
                            let name = match self.modifier_mask {
                                MOD_SHIFT => "⇧ Shift",
                                MOD_CONTROL => "⌃ Control",
                                MOD_OPTION => "⌥ Option",
                                MOD_COMMAND => "⌘ Command",
                                _ => "Modifier",
                            };
                            format!("{side}{name}")
                        }
                    });
                if zh {
                    base.replace("Left ", "左 ").replace("Right ", "右 ")
                } else {
                    base
                }
            }
            ShortcutKind::ModifierCombo => {
                Self::format_modifier_glyphs(self.modifier_mask & MOD_ALL_MASK).join("+")
            }
            ShortcutKind::FunctionKey => {
                if let Some(n) = Self::function_number(self.key_code) {
                    format!("F{n}")
                } else {
                    self.label.clone()
                }
            }
            ShortcutKind::Chord => {
                let mut parts = Self::format_modifier_glyphs(self.effective_chord_mask());
                parts.push(Self::canonical_key_token(
                    self.key_code,
                    self.stored_key_token(),
                ));
                parts.join("+")
            }
        }
    }

    pub fn validate_binding_with(
        &self,
        other: Option<&Self>,
    ) -> std::result::Result<(), ShortcutValidationError> {
        self.validate_binding()?;
        if other.is_some_and(|b| self.conflicts_with(b)) {
            return Err(ShortcutValidationError::Conflict);
        }
        Ok(())
    }

    pub fn validate_binding(&self) -> std::result::Result<(), ShortcutValidationError> {
        if self.modifier_mask & !MOD_ALL_MASK != 0 {
            return Err(ShortcutValidationError::InvalidCombination);
        }
        match self.kind {
            ShortcutKind::SoloModifier => {
                if self.key_code == VK_CAPS_LOCK {
                    return Err(ShortcutValidationError::Reserved);
                }
                if !matches!(
                    (self.key_code, self.modifier_mask),
                    (54 | 55, MOD_COMMAND)
                        | (56 | 60, MOD_SHIFT)
                        | (58 | 61, MOD_OPTION)
                        | (59 | 62, MOD_CONTROL)
                        | (63, MOD_FUNCTION)
                ) {
                    return Err(ShortcutValidationError::InvalidCombination);
                }
            }
            ShortcutKind::ModifierCombo => {
                if self.key_code != 0 || self.side.is_some() || self.modifier_mask.count_ones() < 2
                {
                    return Err(ShortcutValidationError::InvalidCombination);
                }
            }
            ShortcutKind::FunctionKey => {
                if matches!(self.key_code, VK_RETURN | VK_KP_ENTER | VK_ESC) {
                    return Err(ShortcutValidationError::Reserved);
                }
                if Self::function_number(self.key_code).is_none() {
                    return Err(ShortcutValidationError::UnsafeKey);
                }
                if self.modifier_mask & MOD_STANDARD_MASK != 0 {
                    return Err(ShortcutValidationError::InvalidCombination);
                }
            }
            ShortcutKind::Chord => {
                if matches!(
                    self.key_code,
                    VK_RETURN | VK_KP_ENTER | VK_ESC | VK_CAPS_LOCK
                ) {
                    return Err(ShortcutValidationError::Reserved);
                }
                if Self::is_modifier_key(self.key_code) {
                    return Err(ShortcutValidationError::InvalidCombination);
                }
                let mask = self.effective_chord_mask();
                if mask == 0 {
                    return Err(ShortcutValidationError::UnsafeKey);
                }
                if mask == MOD_SHIFT && Self::function_number(self.key_code).is_none() {
                    return Err(ShortcutValidationError::UnsafeKey);
                }
                let cmd_only = mask == MOD_COMMAND;
                if cmd_only
                    && matches!(
                        self.key_code,
                        VK_Q | VK_W | VK_C | VK_V | VK_X | VK_Z | VK_TAB | VK_SPACE | VK_BACKSPACE
                    )
                {
                    return Err(ShortcutValidationError::Reserved);
                }
            }
        }
        Ok(())
    }

    pub fn validate_with(&self, other: Option<&Self>) -> Result<()> {
        self.validate_binding_with(other)
            .map_err(anyhow::Error::from)
    }

    pub fn validate(&self) -> Result<()> {
        self.validate_binding().map_err(anyhow::Error::from)
    }

    pub fn conflicts_with(&self, other: &Self) -> bool {
        match (self.kind, other.kind) {
            (ShortcutKind::SoloModifier, ShortcutKind::SoloModifier) => {
                self.key_code == other.key_code
                    && self.modifier_mask == other.modifier_mask
                    && self.side == other.side
            }
            (ShortcutKind::ModifierCombo, ShortcutKind::ModifierCombo) => {
                let a = self.modifier_mask & MOD_ALL_MASK;
                let b = other.modifier_mask & MOD_ALL_MASK;
                // Equal sets or strict subset/prefix overlaps would trigger one combo on the way to the other.
                (a & b) == a || (a & b) == b
            }
            (ShortcutKind::ModifierCombo, ShortcutKind::Chord) => {
                let combo = self.modifier_mask & MOD_ALL_MASK;
                let chord = other.effective_chord_mask();
                combo != 0 && (chord & combo) == combo
            }
            (ShortcutKind::Chord, ShortcutKind::ModifierCombo) => {
                let combo = other.modifier_mask & MOD_ALL_MASK;
                let chord = self.effective_chord_mask();
                combo != 0 && (chord & combo) == combo
            }
            (ShortcutKind::FunctionKey, ShortcutKind::FunctionKey) => {
                self.key_code == other.key_code
            }
            (ShortcutKind::Chord, ShortcutKind::Chord) => {
                self.key_code == other.key_code
                    && self.effective_chord_mask() == other.effective_chord_mask()
            }
            _ => false,
        }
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
    /// Incremental live preview for Qwen3-ASR 0.6B. Clean profiles default on.
    /// A missing field stays off so an older preferences file is not rewritten.
    #[serde(default)]
    pub qwen_live_preview: bool,
    #[serde(default = "default_true")]
    pub auto_space_cjk: bool,
    /// Drop a trailing statement period on finished dictation. Default off.
    /// Missing keys in older preferences stay off.
    #[serde(default)]
    pub omit_trailing_period: bool,
    /// Learn correction suggestions from local post-dictation edits. Default on.
    #[serde(default = "default_true")]
    pub learn_from_post_dictation_edits: bool,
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
            qwen_live_preview: true,
            auto_space_cjk: true,
            omit_trailing_period: false,
            learn_from_post_dictation_edits: true,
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WritingMigrationResult {
    /// True if any writing toggle or privacy consent field was adjusted.
    pub changed: bool,
    /// True if a legacy schema (< 3) had an AND-blocked (Organize, ProofreadEn) pair
    /// whose cloud consent was cleared so upgrading never silently begins sending text.
    pub cleared_legacy_and_blocked: bool,
}

impl Preferences {
    pub fn default_path() -> Result<PathBuf> {
        Ok(crate::app_data_dir()?.join("preferences.json"))
    }

    pub fn load(path: &Path) -> Result<Self> {
        let (prefs, _) = Self::load_with_raw_schema(path)?;
        Ok(prefs)
    }

    fn load_with_raw_schema(path: &Path) -> Result<(Self, u32)> {
        if !path.is_file() {
            return Ok((Self::default(), PREFERENCES_SCHEMA_VERSION));
        }
        let raw = fs::read_to_string(path)?;
        let value: serde_json::Value = serde_json::from_str(&raw)?;
        let mut prefs: Self = serde_json::from_value(value.clone())?;
        let raw_schema = prefs.schema_version;
        prefs.migrate_legacy_preview_flags(&value);
        prefs.schema_version = PREFERENCES_SCHEMA_VERSION;
        Ok((prefs, raw_schema))
    }

    /// Loads preferences and safely reconciles writing features against `PrivacyConsent`
    /// and the active connection so upgrading or stale config files NEVER increase cloud sending.
    pub fn load_and_reconcile(
        path: &Path,
        active_conn: Option<&ConnectionProfile>,
    ) -> Result<(Self, WritingMigrationResult)> {
        let (mut prefs, raw_schema) = Self::load_with_raw_schema(path)?;
        let result = prefs.reconcile_writing_and_consent(active_conn, raw_schema < 3);
        Ok((prefs, result))
    }

    /// Ensures `writing` and `privacy_consent` are mutually consistent and fail-closed.
    ///
    /// When `legacy_and_gate` is true (profiles upgraded from schema < 3), any combination
    /// where `Organize` and `ProofreadEn` previously blocked each other via the old
    /// `org_ok && en_ok` AND-gate has its cloud grant cleared instead of silently starting
    /// to transmit on upgrade.
    pub fn reconcile_writing_and_consent(
        &mut self,
        active_conn: Option<&ConnectionProfile>,
        legacy_and_gate: bool,
    ) -> WritingMigrationResult {
        let before_writing = self.writing.clone();
        let before_consent = self.privacy_consent.clone();
        let mut cleared_legacy_and_blocked = false;

        match active_conn {
            Some(conn) if !conn.requires_cloud_consent() => {
                // Legacy local loopback connections never hold cloud consent grants.
                self.privacy_consent.revoke_all();
            }
            cloud_or_none => {
                let binding_ok = cloud_or_none.is_some_and(|conn| {
                    self.privacy_consent.authorized_connection_id.as_deref()
                        == Some(conn.id.as_str())
                        && self
                            .privacy_consent
                            .authorized_destination_fingerprint
                            .as_deref()
                            == Some(conn.destination_fingerprint().as_str())
                });

                let prior_org = binding_ok && self.privacy_consent.allow_organize;
                let prior_en = binding_ok && self.privacy_consent.allow_proofread_en;
                let prior_tr = binding_ok && self.privacy_consent.allow_translate;

                let old_and_blocked = self.writing.smart_organization
                    && self.writing.english_proofread
                    && (prior_org != prior_en);

                let (keep_org_cloud, keep_en_cloud) = if legacy_and_gate && old_and_blocked {
                    cleared_legacy_and_blocked = true;
                    (false, false)
                } else {
                    (
                        self.writing.smart_organization && prior_org,
                        self.writing.english_proofread && prior_en,
                    )
                };
                let keep_tr_cloud = self.writing.explicit_translation && prior_tr;

                // Clean Up Speech keeps running locally if it was on without cloud consent;
                // Proofread English and Translate require cloud consent and turn off cleanly.
                self.writing.english_proofread = keep_en_cloud;
                self.writing.explicit_translation = keep_tr_cloud;

                self.privacy_consent.allow_organize = keep_org_cloud;
                self.privacy_consent.allow_proofread_en = keep_en_cloud;
                self.privacy_consent.allow_translate = keep_tr_cloud;
                if !self.privacy_consent.any_cloud_enabled() {
                    self.privacy_consent.authorized_connection_id = None;
                    self.privacy_consent.authorized_destination_fingerprint = None;
                }
            }
        }

        WritingMigrationResult {
            changed: self.writing != before_writing || self.privacy_consent != before_consent,
            cleared_legacy_and_blocked,
        }
    }

    /// Schema 1 stored `live_preview` as a shared switch. A missing
    /// `qwen_live_preview` stays off, and a leftover `live_preview=true` on a
    /// non-Nemotron selection must not enable Nemotron after the next switch.
    fn migrate_legacy_preview_flags(&mut self, raw: &serde_json::Value) {
        if self.schema_version >= 2 {
            return;
        }
        if raw.get("qwen_live_preview").is_none() {
            self.qwen_live_preview = false;
        }
        if self.selected_model_id != crate::registry::NEMOTRON_MODEL_ID {
            self.live_preview = false;
        }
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

    pub fn save_omit_trailing_period(&mut self, path: &Path, enabled: bool) -> Result<()> {
        let mut next = self.clone();
        next.omit_trailing_period = enabled;
        next.save_atomic(path)?;
        *self = next;
        Ok(())
    }

    pub fn save_learn_from_post_dictation_edits(
        &mut self,
        path: &Path,
        enabled: bool,
    ) -> Result<()> {
        let mut next = self.clone();
        next.learn_from_post_dictation_edits = enabled;
        next.save_atomic(path)?;
        *self = next;
        Ok(())
    }

    pub fn save_live_preview(
        &mut self,
        path: &Path,
        live_preview: bool,
        qwen_live_preview: bool,
    ) -> Result<()> {
        let mut next = self.clone();
        next.live_preview = live_preview;
        next.qwen_live_preview = qwen_live_preview;
        next.save_atomic(path)?;
        *self = next;
        Ok(())
    }

    /// Whether live preview is actively enabled for the given loaded ASR capabilities.
    pub fn live_preview_enabled_for(&self, caps: &crate::recognizer::AsrCapabilities) -> bool {
        if caps.native_streaming {
            self.live_preview
        } else if caps.incremental_live_preview {
            self.qwen_live_preview
        } else {
            false
        }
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
        assert!(p.qwen_live_preview);
        assert!(p.auto_space_cjk);
        assert!(!p.omit_trailing_period);
        assert!(p.learn_from_post_dictation_edits);
        assert!(p.hold_shortcut.is_none());
        assert!(p.hands_free_shortcut.is_none());
    }

    #[test]
    fn legacy_preferences_without_qwen_live_preview_default_to_false() {
        let mut legacy = serde_json::to_value(Preferences::default()).unwrap();
        legacy.as_object_mut().unwrap().remove("qwen_live_preview");
        let loaded: Preferences = serde_json::from_value(legacy).unwrap();
        assert!(!loaded.qwen_live_preview);
        assert!(!loaded.live_preview);
    }

    #[test]
    fn load_keeps_omitted_qwen_live_preview_off_and_does_not_enable_nemotron() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("preferences.json");
        let legacy = serde_json::json!({
            "schema_version": 1,
            "selected_model_id": crate::registry::QWEN_MODEL_ID,
            "live_preview": true,
            "hold_shortcut": null,
            "hands_free_shortcut": null,
            "microphone_id": null,
            "onboarding_completed": true
        });
        fs::write(&file, serde_json::to_vec_pretty(&legacy).unwrap()).unwrap();

        let loaded = Preferences::load(&file).unwrap();
        assert!(!loaded.qwen_live_preview);
        assert!(!loaded.live_preview);
        assert_eq!(loaded.schema_version, PREFERENCES_SCHEMA_VERSION);

        let reloaded = Preferences::load(&file).unwrap();
        assert!(!reloaded.qwen_live_preview);
        assert!(!reloaded.live_preview);
    }

    #[test]
    fn load_clears_coupled_qwen_live_preview_from_nemotron_flag() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("preferences.json");
        let coupled = serde_json::json!({
            "schema_version": 1,
            "selected_model_id": crate::registry::QWEN_MODEL_ID,
            "live_preview": true,
            "qwen_live_preview": true,
            "hold_shortcut": null,
            "hands_free_shortcut": null,
            "microphone_id": null,
            "onboarding_completed": true
        });
        fs::write(&file, serde_json::to_vec_pretty(&coupled).unwrap()).unwrap();

        let loaded = Preferences::load(&file).unwrap();
        assert!(loaded.qwen_live_preview);
        assert!(!loaded.live_preview);
    }

    #[test]
    fn load_keeps_nemotron_live_preview_when_nemotron_is_selected() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("preferences.json");
        let nemotron = serde_json::json!({
            "schema_version": 1,
            "selected_model_id": crate::registry::NEMOTRON_MODEL_ID,
            "live_preview": true,
            "hold_shortcut": null,
            "hands_free_shortcut": null,
            "microphone_id": null,
            "onboarding_completed": true
        });
        fs::write(&file, serde_json::to_vec_pretty(&nemotron).unwrap()).unwrap();

        let loaded = Preferences::load(&file).unwrap();
        assert!(loaded.live_preview);
        assert!(!loaded.qwen_live_preview);
    }

    #[test]
    fn schema_two_keeps_independent_nemotron_preview_after_qwen_switch() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("preferences.json");
        let prefs = Preferences {
            selected_model_id: crate::registry::QWEN_MODEL_ID.into(),
            live_preview: true,
            qwen_live_preview: true,
            ..Preferences::default()
        };
        prefs.save_atomic(&file).unwrap();
        let loaded = Preferences::load(&file).unwrap();
        assert_eq!(loaded.schema_version, PREFERENCES_SCHEMA_VERSION);
        assert!(loaded.live_preview);
        assert!(loaded.qwen_live_preview);
    }

    #[test]
    fn missing_preferences_file_defaults_qwen_live_preview_on() {
        let tmp = tempfile::tempdir().unwrap();
        let loaded = Preferences::load(&tmp.path().join("preferences.json")).unwrap();
        assert!(loaded.qwen_live_preview);
        assert!(!loaded.live_preview);
    }

    #[test]
    fn saved_qwen_live_preview_false_survives_reload() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("preferences.json");
        let mut prefs = Preferences::default();
        prefs.save_live_preview(&file, false, false).unwrap();
        let reloaded = Preferences::load(&file).unwrap();
        assert!(!reloaded.qwen_live_preview);
        assert!(!reloaded.live_preview);
    }

    #[test]
    fn save_live_preview_preserves_state_on_write_failure_and_checks_capabilities() {
        use crate::recognizer::{AsrCapabilities, Locality};

        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("preferences.json");
        let mut prefs = Preferences {
            live_preview: false,
            qwen_live_preview: false,
            ..Preferences::default()
        };
        prefs.save_atomic(&file).unwrap();

        fs::create_dir(file.with_extension("json.tmp")).unwrap();
        assert!(prefs.save_live_preview(&file, true, true).is_err());
        assert!(!prefs.live_preview);
        assert!(!prefs.qwen_live_preview);
        assert!(!Preferences::load(&file).unwrap().qwen_live_preview);

        fs::remove_dir(file.with_extension("json.tmp")).unwrap();
        prefs.save_live_preview(&file, true, true).unwrap();
        assert!(prefs.live_preview);
        assert!(prefs.qwen_live_preview);
        let reloaded = Preferences::load(&file).unwrap();
        assert!(reloaded.live_preview);
        assert!(reloaded.qwen_live_preview);

        let qwen_caps = AsrCapabilities {
            id: crate::registry::QWEN_MODEL_ID.into(),
            native_streaming: false,
            incremental_live_preview: true,
            supports_hotwords: false,
            locality: Locality::Local,
        };
        let nemotron_caps = AsrCapabilities {
            id: crate::registry::NEMOTRON_MODEL_ID.into(),
            native_streaming: true,
            incremental_live_preview: false,
            supports_hotwords: false,
            locality: Locality::Local,
        };
        let batch_caps = AsrCapabilities {
            id: crate::registry::SENSEVOICE_SMALL_MODEL_ID.into(),
            native_streaming: false,
            incremental_live_preview: false,
            supports_hotwords: false,
            locality: Locality::Local,
        };
        assert!(reloaded.live_preview_enabled_for(&qwen_caps));
        assert!(reloaded.live_preview_enabled_for(&nemotron_caps));
        assert!(!reloaded.live_preview_enabled_for(&batch_caps));

        let off_qwen = Preferences {
            live_preview: true,
            qwen_live_preview: false,
            ..Default::default()
        };
        assert!(!off_qwen.live_preview_enabled_for(&qwen_caps));
        assert!(off_qwen.live_preview_enabled_for(&nemotron_caps));
    }

    #[test]
    fn legacy_preferences_without_auto_space_cjk_default_to_true() {
        let mut legacy = serde_json::to_value(Preferences::default()).unwrap();
        legacy.as_object_mut().unwrap().remove("auto_space_cjk");
        let loaded: Preferences = serde_json::from_value(legacy).unwrap();
        assert!(loaded.auto_space_cjk);
    }

    #[test]
    fn legacy_preferences_without_omit_trailing_period_default_to_false() {
        let mut legacy = serde_json::to_value(Preferences::default()).unwrap();
        legacy
            .as_object_mut()
            .unwrap()
            .remove("omit_trailing_period");
        let loaded: Preferences = serde_json::from_value(legacy).unwrap();
        assert!(!loaded.omit_trailing_period);
    }

    #[test]
    fn legacy_preferences_without_learn_from_edits_default_to_true() {
        let mut legacy = serde_json::to_value(Preferences::default()).unwrap();
        legacy
            .as_object_mut()
            .unwrap()
            .remove("learn_from_post_dictation_edits");
        let loaded: Preferences = serde_json::from_value(legacy).unwrap();
        assert!(loaded.learn_from_post_dictation_edits);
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

    #[test]
    fn legacy_preferences_json_deserializes_with_full_compatibility() {
        let legacy_json = r#"{
            "schema_version": 1,
            "selected_model_id": "qwen3-asr-0.6b",
            "live_preview": false,
            "hold_shortcut": {
                "kind": "solo_modifier",
                "key_code": 61,
                "modifier_mask": 4,
                "side": "right",
                "label": "Right ⌥ Option"
            },
            "hands_free_shortcut": {
                "kind": "chord",
                "key_code": 2,
                "modifier_mask": 4,
                "side": null,
                "label": "⌥ D"
            },
            "microphone_id": null,
            "onboarding_completed": true
        }"#;
        let prefs: Preferences = serde_json::from_str(legacy_json).unwrap();
        let hold = prefs.hold_shortcut.unwrap();
        assert_eq!(hold, ShortcutBinding::right_option());
        assert_eq!(hold.display_label(Locale::En), "Right ⌥ Option");
        assert_eq!(hold.display_label(Locale::ZhHans), "右 ⌥ Option");
        let toggle = prefs.hands_free_shortcut.unwrap();
        assert_eq!(toggle.kind, ShortcutKind::Chord);
        assert_eq!(toggle.display_label(Locale::En), "⌥+D");
        assert_eq!(toggle.display_label(Locale::ZhHans), "⌥+D");
        assert!(hold.validate_with(Some(&toggle)).is_ok());

        for (code, mask, side, expected_en, expected_zh) in [
            (63, MOD_FUNCTION, None, "Fn (🌐)", "Fn (🌐)"),
            (56, MOD_SHIFT, Some("left"), "Left ⇧ Shift", "左 ⇧ Shift"),
            (
                54,
                MOD_COMMAND,
                Some("right"),
                "Right ⌘ Command",
                "右 ⌘ Command",
            ),
        ] {
            let raw = serde_json::json!({
                "kind": "solo_modifier",
                "key_code": code,
                "modifier_mask": mask,
                "side": side,
                "label": expected_en
            });
            let binding: ShortcutBinding = serde_json::from_value(raw).unwrap();
            assert!(binding.validate().is_ok());
            assert_eq!(binding.display_label(Locale::En), expected_en);
            assert_eq!(binding.display_label(Locale::ZhHans), expected_zh);
        }
    }

    #[test]
    fn modifier_combos_chords_and_function_keys_round_trip_and_format() {
        let ctrl_opt = ShortcutBinding::modifier_combo(MOD_CONTROL | MOD_OPTION).unwrap();
        assert_eq!(ctrl_opt.kind, ShortcutKind::ModifierCombo);
        assert_eq!(ctrl_opt.display_label(Locale::En), "⌃+⌥");
        assert_eq!(ctrl_opt.display_label(Locale::ZhHans), "⌃+⌥");

        let cmd_opt = ShortcutBinding::modifier_combo(MOD_COMMAND | MOD_OPTION).unwrap();
        assert_eq!(cmd_opt.display_label(Locale::En), "⌥+⌘");

        let ctrl_shift = ShortcutBinding::modifier_combo(MOD_CONTROL | MOD_SHIFT).unwrap();
        assert_eq!(ctrl_shift.display_label(Locale::En), "⌃+⇧");

        let fn_opt = ShortcutBinding::modifier_combo(MOD_FUNCTION | MOD_OPTION).unwrap();
        assert_eq!(fn_opt.display_label(Locale::En), "Fn+⌥");
        assert_eq!(fn_opt.display_label(Locale::ZhHans), "Fn+⌥");

        let opt_space = ShortcutBinding::chord(49, MOD_OPTION, None).unwrap();
        assert_eq!(opt_space.display_label(Locale::En), "⌥+Space");
        assert_eq!(opt_space.display_label(Locale::ZhHans), "⌥+Space");

        let cmd_shift_d = ShortcutBinding::chord(2, MOD_COMMAND | MOD_SHIFT, Some("d")).unwrap();
        assert_eq!(cmd_shift_d.display_label(Locale::En), "⇧+⌘+D");

        let ctrl_space = ShortcutBinding::chord(49, MOD_CONTROL, None).unwrap();
        assert_eq!(ctrl_space.display_label(Locale::En), "⌃+Space");

        let f5 = ShortcutBinding::function_key(96).unwrap();
        assert_eq!(f5.display_label(Locale::En), "F5");
        assert_eq!(f5.display_label(Locale::ZhHans), "F5");

        let shift_f5 = ShortcutBinding::chord(96, MOD_SHIFT | MOD_FUNCTION, None).unwrap();
        assert_eq!(shift_f5.modifier_mask, MOD_SHIFT);
        assert_eq!(shift_f5.display_label(Locale::En), "⇧+F5");

        // Non-US layout character preserved in canonical display
        let non_us = ShortcutBinding::chord(33, MOD_OPTION, Some("ü")).unwrap();
        assert_eq!(non_us.display_label(Locale::En), "⌥+Ü");

        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("preferences.json");
        let mut prefs = Preferences::default();
        prefs.set_hold_shortcut(Some(ctrl_opt.clone())).unwrap();
        prefs
            .set_hands_free_shortcut(Some(opt_space.clone()))
            .unwrap();
        prefs.save_atomic(&file).unwrap();
        let loaded = Preferences::load(&file).unwrap();
        assert_eq!(loaded.hold_shortcut, Some(ctrl_opt));
        assert_eq!(loaded.hands_free_shortcut, Some(opt_space));
    }

    #[test]
    fn validates_unsafe_bare_keys_shift_only_chords_reserved_and_conflicts() {
        // Bare typing keys (A, Space, Enter, Backspace, Tab) rejected
        for code in [0u16, 49, 51, 48] {
            let as_chord = ShortcutBinding {
                kind: ShortcutKind::Chord,
                key_code: code,
                modifier_mask: 0,
                side: None,
                label: String::new(),
            };
            assert_eq!(
                as_chord.validate_binding(),
                Err(ShortcutValidationError::UnsafeKey)
            );
            let as_fn = ShortcutBinding {
                kind: ShortcutKind::FunctionKey,
                key_code: code,
                modifier_mask: 0,
                side: None,
                label: String::new(),
            };
            assert_eq!(
                as_fn.validate_binding(),
                Err(ShortcutValidationError::UnsafeKey)
            );
        }

        // Return, Keypad Enter, Esc alone or with modifiers rejected as Reserved
        for code in [36u16, 76, 53] {
            for mask in [0, MOD_OPTION, MOD_COMMAND] {
                let b = ShortcutBinding {
                    kind: ShortcutKind::Chord,
                    key_code: code,
                    modifier_mask: mask,
                    side: None,
                    label: String::new(),
                };
                assert_eq!(b.validate_binding(), Err(ShortcutValidationError::Reserved));
            }
        }

        // Shift-only typing keys rejected, but Shift+F5 allowed
        assert_eq!(
            ShortcutBinding::chord(0, MOD_SHIFT, Some("a")),
            Err(ShortcutValidationError::UnsafeKey)
        );
        assert_eq!(
            ShortcutBinding::chord(49, MOD_SHIFT, None),
            Err(ShortcutValidationError::UnsafeKey)
        );
        assert!(ShortcutBinding::chord(96, MOD_SHIFT, None).is_ok());

        // Unknown modifier bits rejected in chord() before Fn normalization
        assert_eq!(
            ShortcutBinding::chord(49, MOD_OPTION | (1 << 5), None),
            Err(ShortcutValidationError::InvalidCombination)
        );
        assert_eq!(
            ShortcutBinding::chord(96, MOD_OPTION | (1 << 8), None),
            Err(ShortcutValidationError::InvalidCombination)
        );

        // Solo modifier key-code-to-mask mismatches rejected
        for (code, wrong_mask) in [
            (56u16, MOD_OPTION),
            (60, MOD_CONTROL),
            (58, MOD_COMMAND),
            (55, MOD_SHIFT),
            (63, MOD_OPTION),
        ] {
            let bad_solo = ShortcutBinding {
                kind: ShortcutKind::SoloModifier,
                key_code: code,
                modifier_mask: wrong_mask,
                side: None,
                label: String::new(),
            };
            assert_eq!(
                bad_solo.validate_binding(),
                Err(ShortcutValidationError::InvalidCombination)
            );
        }

        // Single-bit modifier combo rejected
        assert_eq!(
            ShortcutBinding::modifier_combo(MOD_OPTION),
            Err(ShortcutValidationError::InvalidCombination)
        );
        assert_eq!(
            ShortcutBinding::modifier_combo(0),
            Err(ShortcutValidationError::InvalidCombination)
        );

        // Conflict checks: ModifierCombo prefix overlaps with Chords or superset ModifierCombos MUST conflict
        let ctrl_opt = ShortcutBinding::modifier_combo(MOD_CONTROL | MOD_OPTION).unwrap();
        let ctrl_opt_shift =
            ShortcutBinding::modifier_combo(MOD_CONTROL | MOD_OPTION | MOD_SHIFT).unwrap();
        let opt_cmd = ShortcutBinding::modifier_combo(MOD_OPTION | MOD_COMMAND).unwrap();
        let ctrl_opt_a = ShortcutBinding::chord(0, MOD_CONTROL | MOD_OPTION, Some("A")).unwrap();
        let ctrl_opt_shift_a =
            ShortcutBinding::chord(0, MOD_CONTROL | MOD_OPTION | MOD_SHIFT, Some("A")).unwrap();
        let opt_space = ShortcutBinding::chord(49, MOD_OPTION, None).unwrap();
        let ctrl_space = ShortcutBinding::chord(49, MOD_CONTROL, None).unwrap();

        assert!(ctrl_opt.conflicts_with(&ctrl_opt_a));
        assert!(ctrl_opt_a.conflicts_with(&ctrl_opt));
        assert!(ctrl_opt.conflicts_with(&ctrl_opt_shift_a));
        assert!(ctrl_opt_shift_a.conflicts_with(&ctrl_opt));
        assert!(ctrl_opt.conflicts_with(&ctrl_opt_shift));
        assert!(ctrl_opt_shift.conflicts_with(&ctrl_opt));
        assert_eq!(
            ctrl_opt.validate_binding_with(Some(&ctrl_opt_a)),
            Err(ShortcutValidationError::Conflict)
        );
        assert_eq!(
            ctrl_opt.validate_binding_with(Some(&ctrl_opt)),
            Err(ShortcutValidationError::Conflict)
        );

        // Disjoint / non-prefix combinations remain allowed together
        assert!(!ctrl_opt.conflicts_with(&opt_space));
        assert!(!ctrl_opt.conflicts_with(&ctrl_space));
        assert!(!ctrl_opt.conflicts_with(&opt_cmd));
        assert!(ctrl_opt.validate_with(Some(&opt_space)).is_ok());
        assert!(ctrl_opt.validate_with(Some(&opt_cmd)).is_ok());

        // Chord conflict normalizes implicit Fn bit on function keys
        let opt_f5_a = ShortcutBinding {
            kind: ShortcutKind::Chord,
            key_code: 96,
            modifier_mask: MOD_OPTION,
            side: None,
            label: "⌥+F5".into(),
        };
        let opt_f5_b = ShortcutBinding {
            kind: ShortcutKind::Chord,
            key_code: 96,
            modifier_mask: MOD_OPTION | MOD_FUNCTION,
            side: None,
            label: "⌥+F5".into(),
        };
        assert!(opt_f5_a.conflicts_with(&opt_f5_b));
    }

    #[test]
    fn legacy_writing_and_consent_migration_never_increases_cloud_sending() {
        use crate::connections::ProviderKind;

        let conn = ConnectionProfile {
            id: "or-1".into(),
            name: "OpenRouter".into(),
            kind: ProviderKind::OpenAiCompatible,
            base_url: "https://openrouter.ai/api/v1".into(),
            model: "openai/gpt-4.1-mini".into(),
        };

        // Test all 64 (8 feature x 8 consent) combinations on legacy schema v2
        for f_bits in 0u8..8 {
            for c_bits in 0u8..8 {
                let f_org = (f_bits & 1) != 0;
                let f_en = (f_bits & 2) != 0;
                let f_tr = (f_bits & 4) != 0;
                let c_org = (c_bits & 1) != 0;
                let c_en = (c_bits & 2) != 0;
                let c_tr = (c_bits & 4) != 0;

                // Old runtime sent organize/proofread ONLY if (!f_org || c_org) && (!f_en || c_en)
                let old_and_ok = (!f_org || c_org) && (!f_en || c_en);
                let old_could_send_org = f_org && old_and_ok;
                let old_could_send_en = f_en && old_and_ok;
                let old_could_send_tr = f_tr && c_tr;

                let mut prefs = Preferences {
                    schema_version: 2,
                    writing: WritingConfig {
                        smart_organization: f_org,
                        english_proofread: f_en,
                        explicit_translation: f_tr,
                        translation_target: "Japanese".into(),
                    },
                    privacy_consent: PrivacyConsent {
                        allow_organize: c_org,
                        allow_proofread_en: c_en,
                        allow_translate: c_tr,
                        authorized_connection_id: Some(conn.id.clone()),
                        authorized_destination_fingerprint: Some(conn.destination_fingerprint()),
                    },
                    ..Default::default()
                };

                let res = prefs.reconcile_writing_and_consent(Some(&conn), true);

                let new_sends_org =
                    prefs.writing.smart_organization && prefs.privacy_consent.allow_organize;
                let new_sends_en =
                    prefs.writing.english_proofread && prefs.privacy_consent.allow_proofread_en;
                let new_sends_tr =
                    prefs.writing.explicit_translation && prefs.privacy_consent.allow_translate;

                // Core safety invariant: migration NEVER enables cloud sending for any feature
                // that could not send before!
                assert!(
                    !new_sends_org || old_could_send_org,
                    "Organize unexpectedly gained cloud send for f={f_bits:03b} c={c_bits:03b}"
                );
                assert!(
                    !new_sends_en || old_could_send_en,
                    "ProofreadEn unexpectedly gained cloud send for f={f_bits:03b} c={c_bits:03b}"
                );
                assert!(
                    !new_sends_tr || old_could_send_tr,
                    "Translate unexpectedly gained cloud send for f={f_bits:03b} c={c_bits:03b}"
                );

                // Feature=off & consent=on -> consent cleared
                if !f_org {
                    assert!(!prefs.privacy_consent.allow_organize);
                }
                if !f_en {
                    assert!(!prefs.privacy_consent.allow_proofread_en);
                }
                if !f_tr {
                    assert!(!prefs.privacy_consent.allow_translate);
                }

                // Feature=on & consent=off -> Clean Up stays local, Proofread/Translate turn off
                assert_eq!(prefs.writing.smart_organization, f_org);
                assert_eq!(
                    prefs.writing.english_proofread,
                    prefs.privacy_consent.allow_proofread_en
                );
                assert_eq!(
                    prefs.writing.explicit_translation,
                    prefs.privacy_consent.allow_translate
                );

                // Translation target is preserved
                assert_eq!(prefs.writing.translation_target, "Japanese");

                // When all cloud consents are off, destination binding is cleared
                if !prefs.privacy_consent.any_cloud_enabled() {
                    assert!(prefs.privacy_consent.authorized_connection_id.is_none());
                    assert!(prefs
                        .privacy_consent
                        .authorized_destination_fingerprint
                        .is_none());
                }

                // Specifically verify AND-blocked detection
                let expected_and_blocked = f_org && f_en && (c_org != c_en);
                assert_eq!(res.cleared_legacy_and_blocked, expected_and_blocked);
            }
        }

        // Schema v3 preserves intentional Local Clean Up + Cloud Proofread English across restarts
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("preferences.json");
        let mut v3 = Preferences {
            writing: WritingConfig {
                smart_organization: true,
                english_proofread: true,
                explicit_translation: false,
                translation_target: "English".into(),
            },
            privacy_consent: PrivacyConsent {
                allow_organize: false,
                allow_proofread_en: true,
                allow_translate: false,
                authorized_connection_id: Some(conn.id.clone()),
                authorized_destination_fingerprint: Some(conn.destination_fingerprint()),
            },
            ..Default::default()
        };
        v3.save_atomic(&file).unwrap();
        let (reloaded, res) = Preferences::load_and_reconcile(&file, Some(&conn)).unwrap();
        assert!(!res.changed);
        assert!(!res.cleared_legacy_and_blocked);
        assert!(reloaded.writing.smart_organization);
        assert!(!reloaded.privacy_consent.allow_organize);
        assert!(reloaded.writing.english_proofread);
        assert!(reloaded.privacy_consent.allow_proofread_en);

        // Mismatched destination clears all cloud consent and turns off Proofread/Translate
        let other_conn = ConnectionProfile {
            model: "openai/gpt-4o-mini".into(),
            ..conn.clone()
        };
        let (reconciled, mismatch_res) =
            Preferences::load_and_reconcile(&file, Some(&other_conn)).unwrap();
        assert!(mismatch_res.changed);
        assert!(reconciled.writing.smart_organization);
        assert!(!reconciled.writing.english_proofread);
        assert!(!reconciled.privacy_consent.any_cloud_enabled());
        assert!(reconciled
            .privacy_consent
            .authorized_connection_id
            .is_none());

        // Writing a v2 file on disk and loading with load_and_reconcile triggers legacy AND-gate
        v3.schema_version = 2;
        v3.save_atomic(&file).unwrap();
        let (migrated, v2_res) = Preferences::load_and_reconcile(&file, Some(&conn)).unwrap();
        assert!(v2_res.changed);
        assert!(v2_res.cleared_legacy_and_blocked);
        assert!(migrated.writing.smart_organization);
        assert!(!migrated.writing.english_proofread);
        assert!(!migrated.privacy_consent.allow_proofread_en);
    }
}
