//! Material 3 Expressive semantic color tokens (Light & Dark) matching `DESIGN.md` §3.

use nsh_core::prelude::*;

#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub surface_canvas: u32,
    pub surface_rail: u32,
    pub surface_card: u32,
    pub surface_card_elevated: u32,
    pub border_subtle: u32,
    pub border_card: u32,
    pub text_primary: u32,
    pub text_secondary: u32,
    pub switch_off: u32,
    pub switch_edge: u32,
    pub switch_thumb_edge: u32,
    pub switch_disabled_edge: u32,
    pub accent_primary: u32,
    pub accent_on_primary: u32,
    pub accent_tonal: u32,
    pub accent_on_tonal: u32,
    pub status_local: u32,
    pub status_recovery: u32,
    pub status_error: u32,
}

impl Palette {
    pub const fn light() -> Self {
        Self {
            surface_canvas: 0xeef3fa,
            surface_rail: 0xf4f7fc,
            surface_card: 0xffffff,
            surface_card_elevated: 0xf8fafd,
            border_subtle: 0xe1e8f2,
            border_card: 0xd5e0f0,
            text_primary: 0x182436,
            text_secondary: 0x4b5b73,
            switch_off: 0xc3c6cb,
            switch_edge: 0x72757a,
            switch_thumb_edge: 0x606367,
            switch_disabled_edge: 0x292c30,
            accent_primary: 0x0b57d0,
            accent_on_primary: 0xffffff,
            accent_tonal: 0xd3e3fd,
            accent_on_tonal: 0x0842a0,
            status_local: 0x0d9488,
            status_recovery: 0xb45309,
            status_error: 0xb91c1c,
        }
    }

    pub const fn dark() -> Self {
        Self {
            surface_canvas: 0x0b0f18,
            surface_rail: 0x111724,
            surface_card: 0x151d2b,
            surface_card_elevated: 0x1b2436,
            border_subtle: 0x202b40,
            border_card: 0x273650,
            text_primary: 0xf1f5fb,
            text_secondary: 0x9fb0c9,
            switch_off: 0xb9bcc2,
            switch_edge: 0xb9bcc2,
            switch_thumb_edge: 0x151d2b,
            switch_disabled_edge: 0x94989e,
            accent_primary: 0x8ab4f8,
            accent_on_primary: 0x0b254a,
            accent_tonal: 0x12386b,
            accent_on_tonal: 0xc2e0ff,
            status_local: 0x2dd4bf,
            status_recovery: 0xfbbf24,
            status_error: 0xf87171,
        }
    }

    pub const fn for_dark_mode(is_dark: bool) -> Self {
        if is_dark {
            Self::dark()
        } else {
            Self::light()
        }
    }
}

/// Converts a 24-bit RGB hex value + alpha `[0, 1]` into an NSH `Hsla` color for Canvas painting.
pub fn rgba_hex(hex: u32, alpha: f32) -> Hsla {
    let r = ((hex >> 16) & 0xff) as f32 / 255.0;
    let g = ((hex >> 8) & 0xff) as f32 / 255.0;
    let b = (hex & 0xff) as f32 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) * 0.5;
    let delta = max - min;
    let (h, s) = if delta < 1e-6 {
        (0.0, 0.0)
    } else {
        let s = delta / (1.0 - (2.0 * l - 1.0).abs());
        let h_raw = if (max - r).abs() < 1e-6 {
            ((g - b) / delta) % 6.0
        } else if (max - g).abs() < 1e-6 {
            (b - r) / delta + 2.0
        } else {
            (r - g) / delta + 4.0
        };
        let mut h = h_raw / 6.0;
        if h < 0.0 {
            h += 1.0;
        }
        (h, s)
    };
    hsla(
        h,
        s.clamp(0.0, 1.0),
        l.clamp(0.0, 1.0),
        alpha.clamp(0.0, 1.0),
    )
}
