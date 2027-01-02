//! iOS keyboard palette adapter backed by `chimein_core::theme`.

use chimein_core::theme::{
    AppearanceMode, AppearanceTheme, IosKeyboardMetrics, IosKeyboardPalette,
};

/// Active iOS keyboard color tokens (defaults to `AppearanceTheme::SystemNative`).
pub type KeyboardPalette = IosKeyboardPalette;

/// Active iOS keyboard layout metrics.
pub type KeyboardMetrics = IosKeyboardMetrics;

/// Resolves the iOS keyboard palette for the given appearance and theme.
#[must_use]
pub const fn palette_for(theme: AppearanceTheme, dark: bool) -> KeyboardPalette {
    IosKeyboardPalette::resolve(theme, AppearanceMode::from_dark(dark))
}

/// Resolves the default `SystemNative` keyboard palette for Light or Dark mode.
#[cfg(test)]
#[must_use]
pub const fn system_palette(dark: bool) -> KeyboardPalette {
    palette_for(AppearanceTheme::SystemNative, dark)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_native_light_and_dark_palettes_match_iphone_hierarchy() {
        let light = system_palette(false);
        let dark = system_palette(true);
        assert_eq!(light.canvas, 0xd8dbe0);
        assert_eq!(light.key, 0xffffff);
        assert_eq!(light.function_key, 0xadb3bc);
        assert_eq!(light.space_key, light.key);
        assert_eq!(light.voice, 0x0d9488);

        assert_eq!(dark.canvas, 0x1c1c1e);
        assert_eq!(dark.key, 0x5c5c60);
        assert_eq!(dark.function_key, 0x363638);
        assert_eq!(dark.space_key, dark.key);
        assert_eq!(dark.voice, 0x2dd4bf);
        assert_ne!(light.text, dark.text);
        assert_ne!(
            palette_for(AppearanceTheme::SystemNative, false).canvas,
            palette_for(AppearanceTheme::ChamiWarmPaper, false).canvas
        );
    }
}
