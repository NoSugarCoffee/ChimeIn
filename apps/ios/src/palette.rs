//! Semantic keyboard colors from `DESIGN.md` §3 Light and Dark tokens.

/// Keyboard surface, key, and candidate colors for one appearance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyboardPalette {
    pub canvas: u32,
    pub key: u32,
    pub function_key: u32,
    pub candidate: u32,
    pub candidate_highlight: u32,
    pub candidate_highlight_text: u32,
    pub text: u32,
    pub text_secondary: u32,
    pub accent: u32,
    pub voice: u32,
    pub voice_text: u32,
}

impl KeyboardPalette {
    #[must_use]
    pub const fn light() -> Self {
        Self {
            canvas: 0xeef3fa,
            key: 0xffffff,
            function_key: 0xf8fafd,
            candidate: 0xffffff,
            candidate_highlight: 0xd3e3fd,
            candidate_highlight_text: 0x0842a0,
            text: 0x182436,
            text_secondary: 0x4b5b73,
            accent: 0x0b57d0,
            voice: 0x0d9488,
            voice_text: 0xffffff,
        }
    }

    #[must_use]
    pub const fn dark() -> Self {
        Self {
            canvas: 0x0b0f18,
            key: 0x151d2b,
            function_key: 0x1b2436,
            candidate: 0x151d2b,
            candidate_highlight: 0x12386b,
            candidate_highlight_text: 0xc2e0ff,
            text: 0xf1f5fb,
            text_secondary: 0x9fb0c9,
            accent: 0x8ab4f8,
            voice: 0x2dd4bf,
            voice_text: 0x0b254a,
        }
    }

    #[must_use]
    pub const fn for_dark(dark: bool) -> Self {
        if dark {
            Self::dark()
        } else {
            Self::light()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_and_dark_palettes_follow_design_tokens() {
        let light = KeyboardPalette::light();
        let dark = KeyboardPalette::dark();
        assert_eq!(light.canvas, 0xeef3fa);
        assert_eq!(light.key, 0xffffff);
        assert_eq!(light.candidate_highlight, 0xd3e3fd);
        assert_eq!(light.voice, 0x0d9488);
        assert_eq!(dark.canvas, 0x0b0f18);
        assert_eq!(dark.key, 0x151d2b);
        assert_eq!(dark.candidate_highlight, 0x12386b);
        assert_eq!(dark.voice, 0x2dd4bf);
        assert_ne!(light.text, dark.text);
        assert_eq!(KeyboardPalette::for_dark(false), light);
        assert_eq!(KeyboardPalette::for_dark(true), dark);
    }
}
