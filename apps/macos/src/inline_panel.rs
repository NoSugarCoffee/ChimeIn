//! Pure Rust macOS frosted-glass candidate panel palette, layout, and screen placement.
//!
//! Consumes declarative Light and Dark theme tokens from `chimein_core::theme`
//! (defaulting to `AppearanceTheme::SystemNative`) and keeps all geometry, clamping,
//! and hit-testing OS-independent so it can be unit tested cleanly without a GUI session.

use chimein_core::{
    theme::{AppearanceMode, AppearanceTheme, MacCandidatePanelPalette, MacPanelMaterial, Rgba},
    typing::{CandidateSource, CompositionState},
};
use unicode_segmentation::UnicodeSegmentation;

/// Outer panel corner radius (`12 pt` native macOS popover radius).
pub const PANEL_CORNER_RADIUS: f64 = 12.0;
/// Highlighted candidate pill radius (`7 pt` control radius).
pub const PILL_CORNER_RADIUS: f64 = 7.0;
/// Outer padding inside the candidate panel.
pub const PANEL_PAD_X: f64 = 10.0;
pub const PANEL_PAD_Y: f64 = 8.0;
/// Vertical gap between caret rect and candidate panel.
pub const CARET_GAP: f64 = 6.0;
/// Minimum inset from screen visible edges.
pub const SCREEN_MARGIN: f64 = 8.0;

pub const PREEDIT_FONT_SIZE: f64 = 12.5;
pub const CANDIDATE_FONT_SIZE: f64 = 14.5;
pub const INDEX_FONT_SIZE: f64 = 12.0;

const HEADER_HEIGHT: f64 = 21.0;
const HEADER_DIVIDER_GAP: f64 = 7.0;
const ROW_HEIGHT: f64 = 29.0;
const PILL_PAD_X: f64 = 9.0;
const PILL_GAP: f64 = 5.0;
const INDEX_TEXT_GAP: f64 = 5.0;
const PERSONAL_DOT_SPACE: f64 = 9.0;
const PAGE_BUTTON_W: f64 = 19.0;
const PAGE_LABEL_GAP: f64 = 6.0;
const MIN_PANEL_WIDTH: f64 = 120.0;
const MAX_PANEL_WIDTH: f64 = 720.0;

/// Declarative frosted-glass candidate panel palette backed by `chimein_core::theme`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PanelPalette {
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

impl PanelPalette {
    #[must_use]
    pub const fn from_core(p: MacCandidatePanelPalette) -> Self {
        Self {
            material: p.material,
            surface_tint: p.surface_tint,
            border_outer: p.border_outer,
            border_inner_highlight: p.border_inner_highlight,
            divider: p.divider,
            text_primary: p.text_primary,
            text_secondary: p.text_secondary,
            accent_primary: p.accent_primary,
            highlight_fill: p.highlight_fill,
            highlight_text: p.highlight_text,
            highlight_index: p.highlight_index,
            status_local: p.status_local,
            status_local_on_highlight: p.status_local_on_highlight,
        }
    }

    #[must_use]
    pub const fn resolve(theme: AppearanceTheme, is_dark: bool) -> Self {
        Self::from_core(MacCandidatePanelPalette::resolve(
            theme,
            AppearanceMode::from_dark(is_dark),
        ))
    }

    #[must_use]
    pub const fn light() -> Self {
        Self::resolve(AppearanceTheme::SystemNative, false)
    }

    #[must_use]
    pub const fn dark() -> Self {
        Self::resolve(AppearanceTheme::SystemNative, true)
    }

    #[must_use]
    pub const fn for_dark_mode(is_dark: bool) -> Self {
        if is_dark {
            Self::dark()
        } else {
            Self::light()
        }
    }
}

/// Converts a 24-bit RGB hex value into normalized `(r, g, b)` channels in `0.0..=1.0`.
#[must_use]
pub fn hex_to_rgb(hex: u32) -> (f64, f64, f64) {
    let r = ((hex >> 16) & 0xff) as f64 / 255.0;
    let g = ((hex >> 8) & 0xff) as f64 / 255.0;
    let b = (hex & 0xff) as f64 / 255.0;
    (r, g, b)
}

/// Platform-independent rectangle (origin + size).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    #[must_use]
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    #[must_use]
    pub fn contains(&self, px: f64, py: f64) -> bool {
        px >= self.x && px <= self.x + self.width && py >= self.y && py <= self.y + self.height
    }

    #[must_use]
    pub fn is_zero(&self) -> bool {
        self.x == 0.0 && self.y == 0.0 && self.width == 0.0 && self.height == 0.0
    }
}

/// Computed layout for one horizontal candidate pill inside the panel (flipped top-left coordinates).
#[derive(Clone, Debug, PartialEq)]
pub struct CandidateCell {
    pub index: usize,
    pub key_label: String,
    pub text: String,
    pub comment: Option<String>,
    pub highlighted: bool,
    pub personal: bool,
    pub pill_rect: Rect,
    pub key_x: f64,
    pub text_x: f64,
    pub dot_center: Option<(f64, f64)>,
}

/// Computed layout for the pagination control in the header row.
#[derive(Clone, Debug, PartialEq)]
pub struct PageControl {
    pub page_number: usize,
    pub has_prev: bool,
    pub has_next: bool,
    pub prev_rect: Rect,
    pub next_rect: Rect,
    pub label: String,
    pub label_x: f64,
    pub label_y: f64,
}

/// Full visual layout snapshot for the candidate panel (top-left flipped coordinates).
#[derive(Clone, Debug, PartialEq)]
pub struct PanelLayout {
    pub width: f64,
    pub height: f64,
    pub preedit: String,
    pub preedit_x: f64,
    pub preedit_y: f64,
    pub divider_y: Option<f64>,
    pub row_y: f64,
    pub items: Vec<CandidateCell>,
    pub page: Option<PageControl>,
}

/// Interactive hit target inside the candidate panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelHit {
    Candidate(usize),
    PrevPage,
    NextPage,
}

impl PanelLayout {
    /// Returns the interactive target at `(x, y)` in flipped panel coordinates.
    #[must_use]
    pub fn hit_test(&self, x: f64, y: f64) -> Option<PanelHit> {
        if let Some(page) = &self.page {
            if page.has_prev && page.prev_rect.contains(x, y) {
                return Some(PanelHit::PrevPage);
            }
            if page.has_next && page.next_rect.contains(x, y) {
                return Some(PanelHit::NextPage);
            }
        }
        for cell in &self.items {
            if cell.pill_rect.contains(x, y) {
                return Some(PanelHit::Candidate(cell.index));
            }
        }
        None
    }
}

/// Heuristic text-width estimator used in headless/unit-test environments.
#[must_use]
pub fn estimate_text_width(text: &str, font_size: f64) -> f64 {
    text.chars()
        .map(|ch| {
            if ch.is_ascii() {
                font_size * 0.58
            } else {
                font_size * 1.02
            }
        })
        .sum()
}

fn fit_candidate_text(text: &str, max_width: f64, measure: impl Fn(&str) -> f64) -> String {
    if measure(text) <= max_width {
        return text.to_owned();
    }
    let ellipsis = "…";
    let mut fitted = String::new();
    for grapheme in text.graphemes(true) {
        let mut next = fitted.clone();
        next.push_str(grapheme);
        next.push_str(ellipsis);
        if measure(&next) > max_width {
            break;
        }
        fitted.push_str(grapheme);
    }
    if fitted.is_empty() {
        ellipsis.to_owned()
    } else {
        fitted.push_str(ellipsis);
        fitted
    }
}

/// Computes the horizontal candidate panel layout for an active [`CompositionState`].
///
/// Returns `None` if there is neither pre-edit text nor any candidates to display.
pub fn compute_panel_layout(
    state: &CompositionState,
    measure: impl Fn(&str, f64) -> f64,
) -> Option<PanelLayout> {
    compute_panel_layout_for_width(state, measure, MAX_PANEL_WIDTH)
}

/// Lays out the candidate panel against a concrete maximum width.
///
/// Callers shrink this width to the visible screen before drawing so pills wrap
/// inside the placed `NSPanel` instead of clipping against a pre-shrink layout.
pub fn compute_panel_layout_for_width(
    state: &CompositionState,
    measure: impl Fn(&str, f64) -> f64,
    max_width: f64,
) -> Option<PanelLayout> {
    let max_width = max_width.clamp(1.0, MAX_PANEL_WIDTH);
    let preedit_text = if state.preedit.is_empty() {
        state.raw_input.trim()
    } else {
        state.preedit.as_str()
    };
    if preedit_text.is_empty() && state.candidates.is_empty() {
        return None;
    }

    let show_page = state.page_no > 0 || state.has_more;
    let has_header = !preedit_text.is_empty() || show_page;

    let mut row_y = PANEL_PAD_Y;
    let mut divider_y = None;
    if has_header {
        divider_y = Some(PANEL_PAD_Y + HEADER_HEIGHT + 2.5);
        row_y = PANEL_PAD_Y + HEADER_HEIGHT + HEADER_DIVIDER_GAP;
    }

    let mut items = Vec::with_capacity(state.candidates.len());
    let mut cursor_x = PANEL_PAD_X;
    let max_content_right = (max_width - PANEL_PAD_X).max(PANEL_PAD_X + 12.0);
    let content_width = (max_content_right - PANEL_PAD_X).max(12.0);
    let mut row_right = PANEL_PAD_X;
    // Digit keys select 1-9; fusion paginates any overflow onto later pages.
    for (idx, cand) in state.candidates.iter().take(9).enumerate() {
        let key_label = format!("{}", idx + 1);
        let key_w = measure(&key_label, INDEX_FONT_SIZE).max(8.0);
        let personal = cand.source == CandidateSource::PersonalDictionary;
        let dot_extra = if personal { PERSONAL_DOT_SPACE } else { 0.0 };
        let reserved = PILL_PAD_X * 2.0 + key_w + INDEX_TEXT_GAP + dot_extra;
        let max_text_w = (content_width - reserved).max(12.0);
        let display_text = fit_candidate_text(&cand.text, max_text_w, |text| {
            measure(text, CANDIDATE_FONT_SIZE)
        });
        let text_w = measure(&display_text, CANDIDATE_FONT_SIZE).max(12.0);
        let pill_w = (PILL_PAD_X * 2.0 + key_w + INDEX_TEXT_GAP + text_w + dot_extra).ceil();

        if cursor_x > PANEL_PAD_X && cursor_x + pill_w > max_content_right {
            cursor_x = PANEL_PAD_X;
            row_y += ROW_HEIGHT + PILL_GAP;
        }

        let key_x = cursor_x + PILL_PAD_X;
        let text_x = key_x + key_w + INDEX_TEXT_GAP;
        let dot_center = personal.then_some((cursor_x + pill_w - PILL_PAD_X + 1.0, row_y + 7.5));

        let pill_rect = Rect::new(cursor_x, row_y, pill_w, ROW_HEIGHT);
        items.push(CandidateCell {
            index: idx,
            key_label,
            text: display_text,
            comment: cand.comment.clone(),
            highlighted: idx == state.highlighted_index,
            personal,
            pill_rect,
            key_x,
            text_x,
            dot_center,
        });
        cursor_x += pill_w + PILL_GAP;
        row_right = row_right.max(cursor_x - PILL_GAP);
    }

    let candidates_width = if items.is_empty() {
        0.0
    } else {
        row_right + PANEL_PAD_X
    };

    let preedit_display = if preedit_text.is_empty() {
        String::new()
    } else {
        fit_candidate_text(
            preedit_text,
            (max_width - PANEL_PAD_X * 2.0 - 52.0).max(24.0),
            |text| measure(text, PREEDIT_FONT_SIZE),
        )
    };
    let preedit_w = if preedit_display.is_empty() {
        0.0
    } else {
        measure(&preedit_display, PREEDIT_FONT_SIZE).ceil()
    };
    let page_label = if show_page {
        format!("{}", state.page_no + 1)
    } else {
        String::new()
    };
    let page_label_w = if show_page {
        measure(&page_label, PREEDIT_FONT_SIZE).max(10.0).ceil()
    } else {
        0.0
    };
    let page_block_w = if show_page {
        PAGE_BUTTON_W * 2.0 + page_label_w + PAGE_LABEL_GAP * 2.0
    } else {
        0.0
    };
    let header_width = if has_header {
        PANEL_PAD_X * 2.0
            + preedit_w
            + if show_page && !preedit_text.is_empty() {
                18.0
            } else {
                0.0
            }
            + page_block_w
    } else {
        0.0
    };

    let min_width = MIN_PANEL_WIDTH.min(max_width);
    let width = candidates_width
        .max(header_width)
        .clamp(min_width, max_width)
        .ceil();

    let height = if items.is_empty() {
        (PANEL_PAD_Y * 2.0 + HEADER_HEIGHT).ceil()
    } else {
        (row_y + ROW_HEIGHT + PANEL_PAD_Y).ceil()
    };

    let page = if show_page {
        let right_edge = width - PANEL_PAD_X;
        let next_rect = Rect::new(
            right_edge - PAGE_BUTTON_W,
            PANEL_PAD_Y,
            PAGE_BUTTON_W,
            HEADER_HEIGHT,
        );
        let label_x = next_rect.x - PAGE_LABEL_GAP - page_label_w;
        let prev_rect = Rect::new(
            label_x - PAGE_LABEL_GAP - PAGE_BUTTON_W,
            PANEL_PAD_Y,
            PAGE_BUTTON_W,
            HEADER_HEIGHT,
        );
        Some(PageControl {
            page_number: state.page_no + 1,
            has_prev: state.page_no > 0,
            has_next: state.has_more,
            prev_rect,
            next_rect,
            label: page_label,
            label_x,
            label_y: PANEL_PAD_Y + 2.5,
        })
    } else {
        None
    };

    Some(PanelLayout {
        width,
        height,
        preedit: preedit_display,
        preedit_x: PANEL_PAD_X,
        preedit_y: PANEL_PAD_Y + 2.0,
        divider_y: if items.is_empty() { None } else { divider_y },
        row_y,
        items,
        page,
    })
}

/// Positions the candidate panel relative to the IMK caret rect in macOS Cocoa
/// screen coordinates (origin at bottom-left, `+y` upward).
///
/// Places the panel directly below `caret` when space permits, flips above `caret`
/// when the bottom screen edge would clip it, and clamps inside `screen_visible`
/// so the panel never overflows any edge on single- or multi-monitor setups.
#[must_use]
pub fn place_panel_rect(caret: Rect, panel_w: f64, panel_h: f64, screen_visible: Rect) -> Rect {
    let panel_w = panel_w.min((screen_visible.width - SCREEN_MARGIN * 2.0).max(1.0));
    let panel_h = panel_h.min((screen_visible.height - SCREEN_MARGIN * 2.0).max(1.0));
    let min_x = screen_visible.x + SCREEN_MARGIN;
    let max_x = (screen_visible.x + screen_visible.width - panel_w - SCREEN_MARGIN).max(min_x);
    let min_y = screen_visible.y + SCREEN_MARGIN;
    let max_y = (screen_visible.y + screen_visible.height - panel_h - SCREEN_MARGIN).max(min_y);

    if caret.is_zero() {
        let fallback_x = (screen_visible.x + (screen_visible.width - panel_w) * 0.5)
            .clamp(min_x, max_x)
            .round();
        let fallback_y = (screen_visible.y + screen_visible.height * 0.25)
            .clamp(min_y, max_y)
            .round();
        return Rect::new(fallback_x, fallback_y, panel_w, panel_h);
    }

    let below_y = caret.y - CARET_GAP - panel_h;
    let above_y = caret.y + caret.height.max(16.0) + CARET_GAP;

    let y = if below_y >= min_y && below_y <= max_y {
        below_y
    } else if above_y >= min_y && above_y <= max_y {
        above_y
    } else {
        below_y.clamp(min_y, max_y)
    };

    let x = caret.x.clamp(min_x, max_x);
    Rect::new(x.round(), y.round(), panel_w, panel_h)
}

/// Pure state machine tracking candidate panel visibility, layout, theme, and appearance.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CandidatePanelState {
    pub visible: bool,
    pub dark_mode: bool,
    pub theme: AppearanceTheme,
    pub layout: Option<PanelLayout>,
}

impl CandidatePanelState {
    #[must_use]
    pub fn new(dark_mode: bool) -> Self {
        Self::with_theme(AppearanceTheme::default(), dark_mode)
    }

    #[must_use]
    pub fn with_theme(theme: AppearanceTheme, dark_mode: bool) -> Self {
        Self {
            visible: false,
            dark_mode,
            theme,
            layout: None,
        }
    }

    #[must_use]
    pub const fn palette(&self) -> PanelPalette {
        PanelPalette::resolve(self.theme, self.dark_mode)
    }

    pub fn set_dark_mode(&mut self, dark_mode: bool) {
        self.dark_mode = dark_mode;
    }

    pub fn set_theme(&mut self, theme: AppearanceTheme) {
        self.theme = theme;
    }

    /// Updates layout from an active [`CompositionState`]. Returns `true` if panel should be visible.
    pub fn show(&mut self, state: &CompositionState, measure: impl Fn(&str, f64) -> f64) -> bool {
        self.layout = compute_panel_layout(state, measure);
        self.visible = self.layout.is_some();
        self.visible
    }

    /// Deterministically hides and clears the candidate panel (e.g. on commit, cancel, or voice Begin).
    pub fn hide(&mut self) {
        self.visible = false;
        self.layout = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chimein_core::typing::Candidate;

    fn sample_state() -> CompositionState {
        CompositionState {
            preedit: "ni hao".into(),
            caret_utf16: 6,
            raw_input: "nihao".into(),
            candidates: vec![
                Candidate::personal("ChimeIn", None),
                Candidate::engine("你好", None),
                Candidate::engine("拟好", None),
            ],
            highlighted_index: 0,
            page_no: 0,
            has_more: true,
        }
    }

    #[test]
    fn palette_resolves_system_native_and_warm_paper_themes() {
        let light = PanelPalette::light();
        assert_eq!(light.material, MacPanelMaterial::Popover);
        assert_eq!(light.text_primary, 0x1d1d1f);
        assert_eq!(light.highlight_fill.rgb, 0x007aff);
        assert_eq!(light.highlight_text, 0xffffff);
        assert_eq!(light.status_local, 0x0d9488);

        let dark = PanelPalette::dark();
        assert_eq!(dark.material, MacPanelMaterial::Popover);
        assert_eq!(dark.text_primary, 0xf5f5f7);
        assert_eq!(dark.highlight_fill.rgb, 0x0a84ff);
        assert_eq!(dark.highlight_text, 0xffffff);
        assert_eq!(dark.status_local, 0x2dd4bf);

        let warm = PanelPalette::resolve(AppearanceTheme::ChamiWarmPaper, false);
        assert_ne!(warm.surface_tint.rgb, light.surface_tint.rgb);
    }

    #[test]
    fn layout_builds_horizontal_candidates_highlight_personal_dot_and_pagination() {
        let state = sample_state();
        let layout = compute_panel_layout(&state, estimate_text_width).expect("layout");
        assert_eq!(layout.preedit, "ni hao");
        assert_eq!(layout.items.len(), 3);
        assert!(layout.items[0].highlighted);
        assert!(layout.items[0].personal);
        assert!(layout.items[0].dot_center.is_some());
        assert!(!layout.items[1].highlighted);
        assert!(!layout.items[1].personal);
        assert!(layout.items[1].dot_center.is_none());

        // Horizontal ordering strictly left-to-right on the same row.
        assert!(layout.items[0].pill_rect.x < layout.items[1].pill_rect.x);
        assert!(layout.items[1].pill_rect.x < layout.items[2].pill_rect.x);
        assert_eq!(layout.items[0].pill_rect.y, layout.items[1].pill_rect.y);

        // Page indicator present because has_more == true.
        let page = layout.page.as_ref().expect("page control");
        assert_eq!(page.page_number, 1);
        assert!(!page.has_prev);
        assert!(page.has_next);

        // Hit testing locates candidate pills and active pagination buttons.
        let c1 = &layout.items[1].pill_rect;
        assert_eq!(
            layout.hit_test(c1.x + 5.0, c1.y + 5.0),
            Some(PanelHit::Candidate(1))
        );
        assert_eq!(
            layout.hit_test(page.next_rect.x + 4.0, page.next_rect.y + 4.0),
            Some(PanelHit::NextPage)
        );
        // Prev button disabled on page 0.
        assert_eq!(
            layout.hit_test(page.prev_rect.x + 4.0, page.prev_rect.y + 4.0),
            None
        );
    }

    #[test]
    fn placement_prefers_below_caret_flips_above_near_bottom_and_clamps_edges() {
        let screen = Rect::new(0.0, 40.0, 1440.0, 860.0);

        // Normal middle-of-screen caret -> directly below caret.
        let normal = place_panel_rect(Rect::new(300.0, 500.0, 2.0, 20.0), 260.0, 66.0, screen);
        assert_eq!(normal.x, 300.0);
        assert_eq!(normal.y, 500.0 - CARET_GAP - 66.0);

        // Caret near bottom of visible screen -> flips cleanly above caret.
        let near_bottom = place_panel_rect(Rect::new(300.0, 60.0, 2.0, 20.0), 260.0, 66.0, screen);
        assert_eq!(near_bottom.x, 300.0);
        assert_eq!(near_bottom.y, 60.0 + 20.0 + CARET_GAP);

        // Caret near right edge -> clamped horizontally inside screen_visible.
        let near_right = place_panel_rect(Rect::new(1380.0, 500.0, 2.0, 20.0), 260.0, 66.0, screen);
        assert_eq!(near_right.x, 1440.0 - 260.0 - SCREEN_MARGIN);
        assert_eq!(near_right.y, 500.0 - CARET_GAP - 66.0);

        // Secondary monitor with negative X coordinates.
        let left_display = Rect::new(-1920.0, 0.0, 1920.0, 1080.0);
        let on_left = place_panel_rect(
            Rect::new(-1950.0, 400.0, 2.0, 20.0),
            240.0,
            66.0,
            left_display,
        );
        assert_eq!(on_left.x, -1920.0 + SCREEN_MARGIN);

        // Zero caret rect -> safe fallback inside visible frame.
        let zero = place_panel_rect(Rect::default(), 240.0, 66.0, screen);
        assert!(zero.x >= screen.x + SCREEN_MARGIN);
        assert!(zero.y >= screen.y + SCREEN_MARGIN);
        assert!(zero.x + zero.width <= screen.x + screen.width - SCREEN_MARGIN);

        // Caret near the top must keep the panel inside the visible frame.
        let near_top = place_panel_rect(Rect::new(300.0, 880.0, 2.0, 20.0), 260.0, 66.0, screen);
        assert!(near_top.y >= screen.y + SCREEN_MARGIN);
        assert!(near_top.y + near_top.height <= screen.y + screen.height - SCREEN_MARGIN);

        // Oversized panels shrink to the visible width.
        let wide = place_panel_rect(Rect::new(40.0, 400.0, 2.0, 20.0), 2000.0, 66.0, screen);
        assert_eq!(wide.width, screen.width - SCREEN_MARGIN * 2.0);
        assert!(wide.x >= screen.x + SCREEN_MARGIN);
        assert!(wide.x + wide.width <= screen.x + screen.width - SCREEN_MARGIN + 0.1);
    }

    #[test]
    fn layout_reflows_to_available_width_after_screen_shrink() {
        let mut state = sample_state();
        state.candidates = vec![Candidate::personal(
            "A very long personal dictionary candidate that must stay clickable even when the label exceeds the panel maximum width by a wide margin",
            None,
        )];
        state.candidates.extend((0..8).map(|i| {
            Candidate::engine(format!("candidate-{i}-with-a-moderately-long-label"), None)
        }));

        let unconstrained = compute_panel_layout(&state, estimate_text_width).expect("layout");
        assert!(unconstrained.width > 360.0);

        let available = 360.0;
        let layout =
            compute_panel_layout_for_width(&state, estimate_text_width, available).expect("layout");
        assert!(layout.width <= available);
        for item in &layout.items {
            assert!(item.pill_rect.x >= PANEL_PAD_X);
            assert!(item.pill_rect.x + item.pill_rect.width <= layout.width - PANEL_PAD_X + 0.1);
            assert!(item.pill_rect.y + item.pill_rect.height <= layout.height);
        }
        assert!(layout
            .items
            .iter()
            .any(|item| item.pill_rect.y > layout.items[0].pill_rect.y));
    }

    #[test]
    fn fit_candidate_text_truncates_on_grapheme_cluster_boundaries() {
        let measure = |text: &str| text.chars().count() as f64 * 10.0;

        let combining = "e\u{0301}cole";
        let fitted = fit_candidate_text(combining, 25.0, measure);
        assert_ne!(fitted, "e…");
        assert!(
            fitted == "…" || fitted.starts_with("e\u{0301}"),
            "combining cluster was split: {fitted:?}"
        );
        assert!(!fitted.contains('\u{0301}') || fitted.contains("e\u{0301}"));

        let family = "A👨\u{200d}👩\u{200d}👧\u{200d}👦Z";
        let fitted_family = fit_candidate_text(family, 35.0, measure);
        assert!(
            !fitted_family.contains('👨')
                || fitted_family.contains("👨\u{200d}👩\u{200d}👧\u{200d}👦"),
            "emoji ZWJ sequence was split: {fitted_family:?}"
        );
        assert!(
            !fitted_family.contains('\u{200d}')
                || fitted_family.contains("👨\u{200d}👩\u{200d}👧\u{200d}👦")
        );
    }

    #[test]
    fn layout_truncates_and_wraps_long_candidates_inside_max_width() {
        let mut state = sample_state();
        state.candidates = vec![Candidate::personal(
            "A very long personal dictionary candidate that must stay clickable even when the label exceeds the panel maximum width by a wide margin",
            None,
        )];
        state.candidates.extend((0..8).map(|i| {
            Candidate::engine(format!("candidate-{i}-with-a-moderately-long-label"), None)
        }));
        let layout = compute_panel_layout(&state, estimate_text_width).expect("layout");
        assert_eq!(layout.items.len(), 9);
        assert!(layout.width <= MAX_PANEL_WIDTH);
        for item in &layout.items {
            assert!(item.pill_rect.x >= PANEL_PAD_X);
            assert!(item.pill_rect.x + item.pill_rect.width <= layout.width - PANEL_PAD_X + 0.1);
            assert!(item.pill_rect.y + item.pill_rect.height <= layout.height);
        }
        assert!(layout.items[0].text.ends_with('…'));
        assert!(layout
            .items
            .iter()
            .any(|item| item.pill_rect.y > layout.items[0].pill_rect.y));
    }

    #[test]
    fn panel_state_machine_shows_and_hides_deterministically() {
        let mut panel = CandidatePanelState::new(false);
        assert!(!panel.visible);
        assert_eq!(panel.theme, AppearanceTheme::SystemNative);
        assert!(panel.show(&sample_state(), estimate_text_width));
        assert!(panel.visible);
        assert!(panel.layout.is_some());

        panel.hide();
        assert!(!panel.visible);
        assert!(panel.layout.is_none());

        // Empty composition produces no visible panel.
        assert!(!panel.show(&CompositionState::default(), estimate_text_width));
        assert!(!panel.visible);
    }
}
