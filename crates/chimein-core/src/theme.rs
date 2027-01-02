//! Declarative cross-platform appearance and theme tokens shared by iOS and macOS.
//!
//! `AppearanceTheme::SystemNative` is the default and matches authentic Apple stock
//! iPhone keyboard proportions/colors on iOS and native frosted-glass (`NSVisualEffectView`)
//! candidate popovers on macOS. Additional subtle themes can be added declaratively
//! without coupling platform view code to hardcoded colors.

use serde::{Deserialize, Serialize};

/// Selectable visual theme family. Defaults to `SystemNative`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppearanceTheme {
    /// Authentic Apple stock iPhone keyboard + macOS native frosted-glass candidate panel.
    #[default]
    SystemNative,
    /// Subtle warm-paper palette demonstrating declarative theme extensibility.
    ChamiWarmPaper,
}

/// System light or dark appearance mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AppearanceMode {
    #[default]
    Light,
    Dark,
}

impl AppearanceMode {
    #[must_use]
    pub const fn from_dark(is_dark: bool) -> Self {
        if is_dark {
            Self::Dark
        } else {
            Self::Light
        }
    }

    #[must_use]
    pub const fn is_dark(self) -> bool {
        matches!(self, Self::Dark)
    }
}

/// 24-bit sRGB color with explicit alpha channel (`0.0..=1.0`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgba {
    pub rgb: u32,
    pub alpha: f64,
}

impl Rgba {
    #[must_use]
    pub const fn opaque(rgb: u32) -> Self {
        Self { rgb, alpha: 1.0 }
    }

    #[must_use]
    pub const fn with_alpha(rgb: u32, alpha: f64) -> Self {
        Self { rgb, alpha }
    }

    /// Returns normalized `(r, g, b, a)` channels in `0.0..=1.0`.
    #[must_use]
    pub fn channels(self) -> (f64, f64, f64, f64) {
        let r = ((self.rgb >> 16) & 0xff) as f64 / 255.0;
        let g = ((self.rgb >> 8) & 0xff) as f64 / 255.0;
        let b = (self.rgb & 0xff) as f64 / 255.0;
        (r, g, b, self.alpha.clamp(0.0, 1.0))
    }
}

/// Semantic color tokens for the iOS software keyboard.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IosKeyboardPalette {
    pub canvas: u32,
    pub strip_bg: u32,
    pub strip_separator: u32,
    pub key: u32,
    pub key_pressed: u32,
    pub function_key: u32,
    pub function_key_pressed: u32,
    pub shift_active: u32,
    pub shift_active_text: u32,
    pub space_key: u32,
    pub space_key_pressed: u32,
    pub key_shadow: Rgba,
    pub callout_bg: u32,
    pub callout_border: u32,
    pub callout_text: u32,
    pub candidate: u32,
    pub candidate_highlight: u32,
    pub candidate_highlight_text: u32,
    pub candidate_index: u32,
    pub text: u32,
    pub text_secondary: u32,
    pub accent: u32,
    pub voice: u32,
    pub voice_text: u32,
    pub voice_cancel: u32,
    pub voice_cancel_text: u32,
}

impl IosKeyboardPalette {
    #[must_use]
    pub const fn resolve(theme: AppearanceTheme, mode: AppearanceMode) -> Self {
        match (theme, mode) {
            (AppearanceTheme::SystemNative, AppearanceMode::Light) => Self {
                canvas: 0xd8dbe0,
                strip_bg: 0xd8dbe0,
                strip_separator: 0xc2c6ce,
                key: 0xffffff,
                key_pressed: 0xe4e7ec,
                function_key: 0xadb3bc,
                function_key_pressed: 0xffffff,
                shift_active: 0xffffff,
                shift_active_text: 0x000000,
                space_key: 0xffffff,
                space_key_pressed: 0xe4e7ec,
                key_shadow: Rgba::with_alpha(0x898a8d, 0.90),
                callout_bg: 0xffffff,
                callout_border: 0xc5c9d1,
                callout_text: 0x000000,
                candidate: 0xd8dbe0,
                candidate_highlight: 0xffffff,
                candidate_highlight_text: 0x0066d6,
                candidate_index: 0x5c626e,
                text: 0x000000,
                text_secondary: 0x5c626e,
                accent: 0x007aff,
                voice: 0x0d9488,
                voice_text: 0xffffff,
                voice_cancel: 0xdc2626,
                voice_cancel_text: 0xffffff,
            },
            (AppearanceTheme::SystemNative, AppearanceMode::Dark) => Self {
                canvas: 0x1c1c1e,
                strip_bg: 0x1c1c1e,
                strip_separator: 0x333336,
                key: 0x5c5c60,
                key_pressed: 0x76767a,
                function_key: 0x363638,
                function_key_pressed: 0x5c5c60,
                shift_active: 0xebebf0,
                shift_active_text: 0x1c1c1e,
                space_key: 0x5c5c60,
                space_key_pressed: 0x76767a,
                key_shadow: Rgba::with_alpha(0x000000, 0.65),
                callout_bg: 0x636366,
                callout_border: 0x7e7e82,
                callout_text: 0xffffff,
                candidate: 0x1c1c1e,
                candidate_highlight: 0x3a3a3c,
                candidate_highlight_text: 0xffffff,
                candidate_index: 0xaeaeb2,
                text: 0xffffff,
                text_secondary: 0xaeaeb2,
                accent: 0x0a84ff,
                voice: 0x2dd4bf,
                voice_text: 0x0b254a,
                voice_cancel: 0xff453a,
                voice_cancel_text: 0xffffff,
            },
            (AppearanceTheme::ChamiWarmPaper, AppearanceMode::Light) => Self {
                canvas: 0xe6e0d5,
                strip_bg: 0xe6e0d5,
                strip_separator: 0xcfc7b8,
                key: 0xfffdf8,
                key_pressed: 0xefe9dd,
                function_key: 0xcbc3b4,
                function_key_pressed: 0xfffdf8,
                shift_active: 0xfffdf8,
                shift_active_text: 0x1f1d1a,
                space_key: 0xfffdf8,
                space_key_pressed: 0xefe9dd,
                key_shadow: Rgba::with_alpha(0x9b9283, 0.90),
                callout_bg: 0xfffdf8,
                callout_border: 0xd4cbb9,
                callout_text: 0x1f1d1a,
                candidate: 0xe6e0d5,
                candidate_highlight: 0xfffdf8,
                candidate_highlight_text: 0x0b57d0,
                candidate_index: 0x686055,
                text: 0x1f1d1a,
                text_secondary: 0x686055,
                accent: 0x0b57d0,
                voice: 0x0d9488,
                voice_text: 0xffffff,
                voice_cancel: 0xdc2626,
                voice_cancel_text: 0xffffff,
            },
            (AppearanceTheme::ChamiWarmPaper, AppearanceMode::Dark) => Self {
                canvas: 0x1d1a17,
                strip_bg: 0x1d1a17,
                strip_separator: 0x35302a,
                key: 0x524c45,
                key_pressed: 0x6b635a,
                function_key: 0x34302b,
                function_key_pressed: 0x524c45,
                shift_active: 0xf2ece2,
                shift_active_text: 0x1d1a17,
                space_key: 0x524c45,
                space_key_pressed: 0x6b635a,
                key_shadow: Rgba::with_alpha(0x000000, 0.68),
                callout_bg: 0x5d564e,
                callout_border: 0x776f65,
                callout_text: 0xf7f3eb,
                candidate: 0x1d1a17,
                candidate_highlight: 0x3f3a34,
                candidate_highlight_text: 0xf7f3eb,
                candidate_index: 0xb5aba0,
                text: 0xf7f3eb,
                text_secondary: 0xb5aba0,
                accent: 0x8ab4f8,
                voice: 0x2dd4bf,
                voice_text: 0x0b254a,
                voice_cancel: 0xff453a,
                voice_cancel_text: 0xffffff,
            },
        }
    }
}

/// Authentic iPhone keyboard geometry and typography metrics in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IosKeyboardMetrics {
    pub total_height: f64,
    pub strip_height: f64,
    pub strip_bottom_gap: f64,
    pub outer_pad_x: f64,
    pub bottom_pad_y: f64,
    pub key_gap_x: f64,
    pub row_gap_y: f64,
    pub row3_side_gap_x: f64,
    pub key_corner_radius: f64,
    pub callout_corner_radius: f64,
    pub shadow_offset_y: f64,
    pub letter_font_size: f64,
    pub upper_letter_font_size: f64,
    pub function_font_size: f64,
    pub space_font_size: f64,
    pub strip_font_size: f64,
    pub candidate_font_size: f64,
    pub candidate_index_font_size: f64,
    pub callout_font_size: f64,
}

impl Default for IosKeyboardMetrics {
    fn default() -> Self {
        Self::iphone_native()
    }
}

impl IosKeyboardMetrics {
    /// Proportions tuned to Apple's stock iPhone 16/17 QWERTY keyboard:
    /// 44pt integrated candidate bar, 3pt side margins, 6pt inter-key gap,
    /// 11pt inter-row gap, ~43pt keycap height, 5pt corner radius, and 1pt lip shadow.
    #[must_use]
    pub const fn iphone_native() -> Self {
        Self {
            total_height: 266.0,
            strip_height: 44.0,
            strip_bottom_gap: 6.0,
            outer_pad_x: 3.0,
            bottom_pad_y: 4.0,
            key_gap_x: 6.0,
            row_gap_y: 11.0,
            row3_side_gap_x: 12.0,
            key_corner_radius: 5.0,
            callout_corner_radius: 8.0,
            shadow_offset_y: 1.0,
            letter_font_size: 22.5,
            upper_letter_font_size: 21.0,
            function_font_size: 15.0,
            space_font_size: 13.0,
            strip_font_size: 14.5,
            candidate_font_size: 17.0,
            candidate_index_font_size: 11.5,
            callout_font_size: 34.0,
        }
    }

    /// Standard 10-column letter key width for a keyboard view of `container_width`.
    #[must_use]
    pub fn letter_key_width(&self, container_width: f64) -> f64 {
        let usable = (container_width - self.outer_pad_x * 2.0 - self.key_gap_x * 9.0).max(100.0);
        usable / 10.0
    }

    /// Uniform keycap height computed from available height below the candidate bar.
    #[must_use]
    pub fn key_height(&self, container_height: f64) -> f64 {
        let keys_area = (container_height
            - self.strip_height
            - self.strip_bottom_gap
            - self.bottom_pad_y
            - self.row_gap_y * 3.0)
            .max(120.0);
        (keys_area / 4.0).floor()
    }

    /// Computes the elevated keycap pop-up callout rect `(x, y, w, h)` above a pressed key.
    ///
    /// Clamps horizontally inside `[4, container_width - w - 4]` and vertically to `y >= 2`
    /// so edge keys (`q`, `p`) and top-row keys remain cleanly inside the extension view.
    #[must_use]
    pub fn callout_rect(
        &self,
        key_x: f64,
        key_y: f64,
        key_w: f64,
        container_width: f64,
    ) -> (f64, f64, f64, f64) {
        let w = (key_w * 1.55).clamp(48.0, 62.0).round();
        let h = 54.0;
        let ideal_x = key_x + (key_w - w) * 0.5;
        let max_x = (container_width - w - 4.0).max(4.0);
        let x = ideal_x.clamp(4.0, max_x).round();
        let y = (key_y - h - 4.0).max(2.0).round();
        (x, y, w, h)
    }
}

/// Native macOS `NSVisualEffectMaterial` mapping for the floating candidate popover.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MacPanelMaterial {
    Popover,
    Menu,
    HudWindow,
}

/// Semantic frosted-glass palette for the macOS inline candidate panel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MacCandidatePanelPalette {
    pub material: MacPanelMaterial,
    pub surface_tint: Rgba,
    pub border_outer: Rgba,
    pub border_inner_highlight: Rgba,
    pub divider: Rgba,
    pub text_primary: u32,
    pub text_secondary: u32,
    pub accent_primary: u32,
    pub highlight_fill: Rgba,
    pub highlight_text: u32,
    pub highlight_index: Rgba,
    pub status_local: u32,
    pub status_local_on_highlight: u32,
}

impl MacCandidatePanelPalette {
    #[must_use]
    pub const fn resolve(theme: AppearanceTheme, mode: AppearanceMode) -> Self {
        match (theme, mode) {
            (AppearanceTheme::SystemNative, AppearanceMode::Light) => Self {
                material: MacPanelMaterial::Popover,
                surface_tint: Rgba::with_alpha(0xffffff, 0.30),
                border_outer: Rgba::with_alpha(0x000000, 0.12),
                border_inner_highlight: Rgba::with_alpha(0xffffff, 0.60),
                divider: Rgba::with_alpha(0x000000, 0.08),
                text_primary: 0x1d1d1f,
                text_secondary: 0x5c5c62,
                accent_primary: 0x007aff,
                highlight_fill: Rgba::opaque(0x007aff),
                highlight_text: 0xffffff,
                highlight_index: Rgba::with_alpha(0xffffff, 0.82),
                status_local: 0x0d9488,
                status_local_on_highlight: 0xa7f3d0,
            },
            (AppearanceTheme::SystemNative, AppearanceMode::Dark) => Self {
                material: MacPanelMaterial::Popover,
                surface_tint: Rgba::with_alpha(0x1e1e22, 0.24),
                border_outer: Rgba::with_alpha(0x000000, 0.45),
                border_inner_highlight: Rgba::with_alpha(0xffffff, 0.16),
                divider: Rgba::with_alpha(0xffffff, 0.10),
                text_primary: 0xf5f5f7,
                text_secondary: 0xa1a1a6,
                accent_primary: 0x0a84ff,
                highlight_fill: Rgba::opaque(0x0a84ff),
                highlight_text: 0xffffff,
                highlight_index: Rgba::with_alpha(0xffffff, 0.84),
                status_local: 0x2dd4bf,
                status_local_on_highlight: 0xcffafe,
            },
            (AppearanceTheme::ChamiWarmPaper, AppearanceMode::Light) => Self {
                material: MacPanelMaterial::Popover,
                surface_tint: Rgba::with_alpha(0xfaf6ee, 0.62),
                border_outer: Rgba::with_alpha(0x6d5f4b, 0.22),
                border_inner_highlight: Rgba::with_alpha(0xfffdf8, 0.70),
                divider: Rgba::with_alpha(0x6d5f4b, 0.12),
                text_primary: 0x1f1d1a,
                text_secondary: 0x686055,
                accent_primary: 0x0b57d0,
                highlight_fill: Rgba::opaque(0x0b57d0),
                highlight_text: 0xffffff,
                highlight_index: Rgba::with_alpha(0xffffff, 0.82),
                status_local: 0x0d9488,
                status_local_on_highlight: 0xa7f3d0,
            },
            (AppearanceTheme::ChamiWarmPaper, AppearanceMode::Dark) => Self {
                material: MacPanelMaterial::Popover,
                surface_tint: Rgba::with_alpha(0x221f1a, 0.56),
                border_outer: Rgba::with_alpha(0x000000, 0.50),
                border_inner_highlight: Rgba::with_alpha(0xf7e8d0, 0.14),
                divider: Rgba::with_alpha(0xf7e8d0, 0.10),
                text_primary: 0xf7f3eb,
                text_secondary: 0xb5aba0,
                accent_primary: 0x8ab4f8,
                highlight_fill: Rgba::opaque(0x1f4e8c),
                highlight_text: 0xf7f3eb,
                highlight_index: Rgba::with_alpha(0xf7f3eb, 0.82),
                status_local: 0x2dd4bf,
                status_local_on_highlight: 0xcffafe,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn relative_luminance(rgb: u32) -> f64 {
        let lin = |shift: u32| {
            let s = ((rgb >> shift) & 0xff) as f64 / 255.0;
            if s <= 0.03928 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(16) + 0.7152 * lin(8) + 0.0722 * lin(0)
    }

    fn contrast_ratio(a: u32, b: u32) -> f64 {
        let la = relative_luminance(a);
        let lb = relative_luminance(b);
        let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn default_theme_is_system_native() {
        assert_eq!(AppearanceTheme::default(), AppearanceTheme::SystemNative);
    }

    #[test]
    fn ios_palettes_separate_letter_keys_from_function_keys_and_meet_contrast() {
        for theme in [
            AppearanceTheme::SystemNative,
            AppearanceTheme::ChamiWarmPaper,
        ] {
            for mode in [AppearanceMode::Light, AppearanceMode::Dark] {
                let p = IosKeyboardPalette::resolve(theme, mode);
                assert_ne!(p.key, p.function_key);
                assert_ne!(p.key, p.canvas);
                assert_eq!(p.space_key, p.key);
                assert!(
                    contrast_ratio(p.text, p.key) >= 4.5,
                    "letter contrast too low for {theme:?} {mode:?}"
                );
                assert!(
                    contrast_ratio(p.text, p.function_key) >= 4.5,
                    "function contrast too low for {theme:?} {mode:?}"
                );
                assert!(
                    contrast_ratio(p.callout_text, p.callout_bg) >= 4.5,
                    "callout contrast too low for {theme:?} {mode:?}"
                );
                assert!(
                    contrast_ratio(p.candidate_highlight_text, p.candidate_highlight) >= 4.5,
                    "candidate highlight contrast too low for {theme:?} {mode:?}"
                );
                assert!(
                    contrast_ratio(p.voice_text, p.voice) >= 3.5,
                    "voice contrast too low for {theme:?} {mode:?}"
                );
            }
        }
    }

    #[test]
    fn iphone_metrics_match_stock_proportions_and_clamp_callouts() {
        let m = IosKeyboardMetrics::iphone_native();
        let w = m.letter_key_width(393.0);
        // 393 - 6 - 54 = 333 -> 33.3pt per letter key, matching iPhone 16/17.
        assert!((w - 33.3).abs() < 0.01);
        let h = m.key_height(m.total_height);
        assert!((41.0..=46.0).contains(&h), "unexpected key height {h}");

        // Left-edge 'q' key callout clamps inside x >= 4 and y >= 2.
        let (qx, qy, qw, qh) = m.callout_rect(3.0, 50.0, w, 393.0);
        assert!(qx >= 4.0);
        assert!(qy >= 2.0);
        assert!(qw > w);
        assert!(qh > h);

        // Right-edge 'p' key callout clamps inside right edge.
        let (px, _py, pw, _ph) = m.callout_rect(393.0 - 3.0 - w, 50.0, w, 393.0);
        assert!(px + pw <= 393.0 - 4.0);
    }

    #[test]
    fn mac_candidate_panel_palettes_use_native_popover_material() {
        for mode in [AppearanceMode::Light, AppearanceMode::Dark] {
            let p = MacCandidatePanelPalette::resolve(AppearanceTheme::SystemNative, mode);
            assert_eq!(p.material, MacPanelMaterial::Popover);
            assert!(p.surface_tint.alpha > 0.0 && p.surface_tint.alpha < 0.5);
            assert!(contrast_ratio(p.highlight_text, p.highlight_fill.rgb) >= 3.0);
        }
    }
}
