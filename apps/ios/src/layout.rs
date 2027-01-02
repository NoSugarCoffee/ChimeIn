//! 26-key Chinese/English layout, page switching, globe-key policy, and
//! authentic iPhone-native keycap geometry.

use chimein_core::theme::IosKeyboardMetrics;

/// Visible key page on the software keyboard.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Letters,
    Numbers,
    Symbols,
}

/// Mutable layout flags that the keyboard shell renders.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayoutState {
    pub page: Page,
    pub upper: bool,
    pub chinese: bool,
}

impl Default for LayoutState {
    fn default() -> Self {
        Self {
            page: Page::Letters,
            upper: false,
            chinese: true,
        }
    }
}

/// Result of pressing a layout or modifier key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutAction {
    None,
    Relayout,
    ToggleMode,
}

/// Visual and behavioral role of a single keycap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyRole {
    /// Letter, digit, or punctuation keycap with elevated press callout.
    Character,
    /// Shift keycap (highlights when `LayoutState::upper` is active).
    Shift,
    /// Backspace / delete keycap with hold-to-repeat.
    Delete,
    /// Mode/page/globe functional keycap (`123`, `ABC`, `#+=`, `中/英`, `🌐`).
    Function,
    /// Primary Space / hold-to-talk voice bar.
    Space,
    /// Return / newline keycap.
    Return,
}

/// Platform-independent rectangle in points (top-left origin).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeyRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl KeyRect {
    #[must_use]
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

/// One placed keycap with its logical key token, visual role, and exact frame.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyPlacement {
    pub key: String,
    pub role: KeyRole,
    pub rect: KeyRect,
}

impl LayoutState {
    /// Applies Shift, page, and language keys. Letter keys are left unchanged.
    pub fn apply_control(&mut self, key: &str) -> LayoutAction {
        match key {
            "⇧" => {
                if self.page == Page::Letters {
                    self.upper = !self.upper;
                    LayoutAction::Relayout
                } else {
                    LayoutAction::None
                }
            }
            "123" => {
                self.page = Page::Numbers;
                self.upper = false;
                LayoutAction::Relayout
            }
            "#+=" => {
                self.page = Page::Symbols;
                self.upper = false;
                LayoutAction::Relayout
            }
            "ABC" => {
                self.page = Page::Letters;
                self.upper = false;
                LayoutAction::Relayout
            }
            "中/英" => {
                self.chinese = !self.chinese;
                self.upper = false;
                self.page = Page::Letters;
                LayoutAction::ToggleMode
            }
            _ => LayoutAction::None,
        }
    }

    /// After an English letter insert, Shift is one-shot unless already consumed.
    pub fn consume_shift_after_letter(&mut self) -> bool {
        if self.page == Page::Letters && !self.chinese && self.upper {
            self.upper = false;
            true
        } else {
            false
        }
    }
}

/// Three letter or symbol rows, excluding the bottom control row.
#[must_use]
pub fn character_rows(state: LayoutState) -> [Vec<String>; 3] {
    match state.page {
        Page::Letters => [
            letter_row("qwertyuiop", state.upper),
            letter_row("asdfghjkl", state.upper),
            {
                let mut row = vec!["⇧".into()];
                row.extend(letter_row("zxcvbnm", state.upper));
                row.push("⌫".into());
                row
            },
        ],
        Page::Numbers => [chars("1234567890"), chars("-/:;()$&@\""), {
            let mut row = vec!["#+=".into()];
            row.extend(chars(".,?!'"));
            row.push("⌫".into());
            row
        }],
        Page::Symbols => [chars("[]{}#%^*+="), chars("_\\|~<>€£¥•"), {
            let mut row = vec!["123".into()];
            row.extend(chars(".,?!'"));
            row.push("⌫".into());
            row
        }],
    }
}

/// Bottom row. The globe key is present only when UIKit asks for it.
#[must_use]
pub fn bottom_row(state: LayoutState, needs_globe: bool) -> Vec<String> {
    let mut row = Vec::new();
    if needs_globe {
        row.push("🌐".into());
    }
    row.push(match state.page {
        Page::Letters => "123".into(),
        Page::Numbers | Page::Symbols => "ABC".into(),
    });
    row.push("中/英".into());
    row.push(if state.chinese {
        "空格".into()
    } else {
        "Space".into()
    });
    row.push(if state.chinese {
        "，".into()
    } else {
        ",".into()
    });
    row.push(if state.chinese {
        "。".into()
    } else {
        ".".into()
    });
    row.push("↵".into());
    row
}

/// Classifies a logical key token into its visual/behavioral [`KeyRole`].
#[must_use]
pub fn key_role(key: &str) -> KeyRole {
    match key {
        "⇧" => KeyRole::Shift,
        "⌫" => KeyRole::Delete,
        "123" | "ABC" | "#+=" | "中/英" | "🌐" => KeyRole::Function,
        "空格" | "Space" => KeyRole::Space,
        "↵" => KeyRole::Return,
        _ => KeyRole::Character,
    }
}

/// Computes authentic Apple stock iPhone keyboard keycap frames for all 4 rows.
///
/// - Row 0: 10 equal keys spanning `[outer_pad_x, width - outer_pad_x]`.
/// - Row 1: 9 equal letter keys of identical width to Row 0, centered symmetrically
///   (or 10 equal symbol keys on Numbers/Symbols pages).
/// - Row 2: 7 centered letter keys of identical width to Row 0, flanked by wider
///   symmetric `⇧` and `⌫` functional keys separated by `row3_side_gap_x` (12pt);
///   on Numbers/Symbols pages, 5 wider punctuation keys flanked by `#+=`/`123` and `⌫`.
/// - Row 3: Proportional bottom row giving the Space bar generous center width.
#[must_use]
pub fn compute_keyboard_layout(
    width: f64,
    height: f64,
    state: LayoutState,
    needs_globe: bool,
    metrics: IosKeyboardMetrics,
) -> Vec<KeyPlacement> {
    let width = width.max(240.0);
    let height = height.max(metrics.total_height.min(200.0));
    let key_w = metrics.letter_key_width(width);
    let key_h = metrics.key_height(height);
    let gap = metrics.key_gap_x;
    let pad_x = metrics.outer_pad_x;
    let row0_y = metrics.strip_height + metrics.strip_bottom_gap;

    let [row0, row1, row2] = character_rows(state);
    let row3 = bottom_row(state, needs_globe);
    let mut out = Vec::with_capacity(row0.len() + row1.len() + row2.len() + row3.len());

    // Row 0: 10 equal keys.
    for (i, key) in row0.into_iter().enumerate() {
        let x = pad_x + (i as f64) * (key_w + gap);
        let role = key_role(&key);
        out.push(KeyPlacement {
            key,
            role,
            rect: KeyRect::new(x, row0_y, key_w, key_h),
        });
    }

    // Row 1: 9 centered keys of exact `key_w` (Letters) or 10 equal keys (Numbers/Symbols).
    let row1_y = row0_y + key_h + metrics.row_gap_y;
    let row1_count = row1.len() as f64;
    let row1_total_w = row1_count * key_w + (row1_count - 1.0).max(0.0) * gap;
    let row1_start_x = ((width - row1_total_w) * 0.5).max(pad_x);
    for (i, key) in row1.into_iter().enumerate() {
        let x = row1_start_x + (i as f64) * (key_w + gap);
        let role = key_role(&key);
        out.push(KeyPlacement {
            key,
            role,
            rect: KeyRect::new(x, row1_y, key_w, key_h),
        });
    }

    // Row 2: [left func] + center character keys + [right delete].
    let row2_y = row1_y + key_h + metrics.row_gap_y;
    if row2.len() >= 3 {
        let left_key = row2[0].clone();
        let right_key = row2[row2.len() - 1].clone();
        let middle = &row2[1..row2.len() - 1];
        let side_gap = metrics.row3_side_gap_x;

        // Compute symmetric side key width based on the 7-letter iPhone proportion.
        let seven_letters_w = 7.0 * key_w + 6.0 * gap;
        let seven_start_x = (width - seven_letters_w) * 0.5;
        let side_w = (seven_start_x - side_gap - pad_x).max(key_w * 1.15);

        let left_role = key_role(&left_key);
        out.push(KeyPlacement {
            key: left_key,
            role: left_role,
            rect: KeyRect::new(pad_x, row2_y, side_w, key_h),
        });

        let center_start_x = pad_x + side_w + side_gap;
        let center_end_x = width - pad_x - side_w - side_gap;
        let center_span = (center_end_x - center_start_x).max(key_w);
        let mid_count = middle.len() as f64;
        let mid_key_w = if middle.len() == 7 {
            key_w
        } else {
            ((center_span - (mid_count - 1.0).max(0.0) * gap) / mid_count).max(key_w)
        };
        let mid_total_w = mid_count * mid_key_w + (mid_count - 1.0).max(0.0) * gap;
        let mid_start_x = (width - mid_total_w) * 0.5;

        for (i, key) in middle.iter().enumerate() {
            let x = mid_start_x + (i as f64) * (mid_key_w + gap);
            let role = key_role(key);
            out.push(KeyPlacement {
                key: key.clone(),
                role,
                rect: KeyRect::new(x, row2_y, mid_key_w, key_h),
            });
        }

        let right_role = key_role(&right_key);
        out.push(KeyPlacement {
            key: right_key,
            role: right_role,
            rect: KeyRect::new(width - pad_x - side_w, row2_y, side_w, key_h),
        });
    }

    // Row 3: Bottom control row with generous Space bar.
    let row3_y = row2_y + key_h + metrics.row_gap_y;
    let scale = (width / 393.0).clamp(0.80, 1.40);
    let total_gaps = (row3.len().saturating_sub(1) as f64) * gap;
    let usable = (width - pad_x * 2.0 - total_gaps).max(160.0);

    let mut fixed_sum = 0.0;
    let base_widths: Vec<Option<f64>> = row3
        .iter()
        .map(|k| {
            let w = match k.as_str() {
                "🌐" => Some(35.0 * scale),
                "123" | "ABC" => Some((if needs_globe { 38.0 } else { 42.0 }) * scale),
                "中/英" => Some((if needs_globe { 40.0 } else { 44.0 }) * scale),
                "空格" | "Space" => None,
                "，" | "," | "。" | "." => Some((if needs_globe { 27.0 } else { 30.0 }) * scale),
                "↵" => Some((if needs_globe { 48.0 } else { 52.0 }) * scale),
                _ => Some(key_w),
            };
            if let Some(val) = w {
                fixed_sum += val;
            }
            w
        })
        .collect();

    let min_space = 112.0_f64.min(usable * 0.42);
    let remaining = usable - fixed_sum;
    let (fixed_scale, space_w) = if remaining >= min_space {
        (1.0, remaining)
    } else if fixed_sum > 0.0 {
        let ratio = ((usable - min_space) / fixed_sum).clamp(0.5, 1.0);
        (ratio, (usable - fixed_sum * ratio).max(min_space))
    } else {
        (1.0, usable)
    };

    let mut cursor_x = pad_x;
    for (i, key) in row3.into_iter().enumerate() {
        let w = match base_widths[i] {
            Some(bw) => bw * fixed_scale,
            None => space_w,
        };
        let role = key_role(&key);
        out.push(KeyPlacement {
            key,
            role,
            rect: KeyRect::new(cursor_x, row3_y, w, key_h),
        });
        cursor_x += w + gap;
    }

    out
}

fn letter_row(letters: &str, upper: bool) -> Vec<String> {
    letters
        .chars()
        .map(|ch| if upper { ch.to_ascii_uppercase() } else { ch }.to_string())
        .collect()
}

fn chars(value: &str) -> Vec<String> {
    value.chars().map(|ch| ch.to_string()).collect()
}

/// Direct inserts that must finish an active Pinyin composition first.
/// Digits 1-9 stay candidate selectors while composing.
#[must_use]
pub fn interrupts_composition(label: &str) -> bool {
    let mut chars = label.chars();
    let Some(ch) = chars.next() else {
        return false;
    };
    if chars.next().is_some() || matches!(ch, '⌫' | '↵') {
        return false;
    }
    !ch.is_ascii_alphabetic() && !matches!(ch, '1'..='9')
}

/// Candidate chip text. Personal-dictionary hits carry a compact badge.
#[must_use]
pub fn candidate_label(index: usize, text: &str, personal: bool) -> String {
    if personal {
        format!("{} {} ·", index + 1, text)
    } else {
        format!("{} {}", index + 1, text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qwerty_pages_cover_letters_numbers_symbols_and_globe_policy() {
        let mut state = LayoutState {
            chinese: true,
            ..LayoutState::default()
        };
        let letters = character_rows(state);
        assert_eq!(letters[0].concat(), "qwertyuiop");
        assert_eq!(letters[1].concat(), "asdfghjkl");
        assert_eq!(letters[2].first().map(String::as_str), Some("⇧"));
        assert_eq!(letters[2].last().map(String::as_str), Some("⌫"));

        let bottom = bottom_row(state, false);
        assert!(!bottom.iter().any(|key| key == "🌐"));
        assert!(bottom.iter().any(|key| key == "中/英"));
        assert!(bottom.iter().any(|key| key == "空格"));
        let with_globe = bottom_row(state, true);
        assert_eq!(with_globe.first().map(String::as_str), Some("🌐"));

        assert_eq!(state.apply_control("123"), LayoutAction::Relayout);
        assert_eq!(state.page, Page::Numbers);
        let numbers = character_rows(state);
        assert_eq!(numbers[0].concat(), "1234567890");
        assert_eq!(numbers[2].first().map(String::as_str), Some("#+="));
        assert_eq!(state.apply_control("#+="), LayoutAction::Relayout);
        assert_eq!(state.page, Page::Symbols);
        assert_eq!(
            character_rows(state)[2].first().map(String::as_str),
            Some("123")
        );
        assert_eq!(state.apply_control("ABC"), LayoutAction::Relayout);
        assert_eq!(state.page, Page::Letters);

        assert_eq!(state.apply_control("⇧"), LayoutAction::Relayout);
        assert!(state.upper);
        assert_eq!(character_rows(state)[0].concat(), "QWERTYUIOP");
        assert_eq!(state.apply_control("中/英"), LayoutAction::ToggleMode);
        assert!(!state.chinese);
        assert!(!state.upper);
        assert_eq!(
            bottom_row(state, false)
                .into_iter()
                .find(|key| key == "Space" || key == "空格")
                .as_deref(),
            Some("Space")
        );
        state.upper = true;
        assert!(state.consume_shift_after_letter());
        assert!(!state.upper);
    }

    #[test]
    fn iphone_geometry_keeps_uniform_letter_widths_centered_rows_and_wide_space() {
        let metrics = IosKeyboardMetrics::iphone_native();
        let width = 393.0;
        let height = metrics.total_height;
        let state = LayoutState::default();
        let placed = compute_keyboard_layout(width, height, state, false, metrics);

        let find = |k: &str| {
            placed
                .iter()
                .find(|p| p.key == k)
                .unwrap_or_else(|| panic!("missing key {k}"))
        };

        // Row 0, Row 1, and Row 2 letters all share identical iPhone letter key width.
        let q = find("q").rect;
        let a = find("a").rect;
        let l = find("l").rect;
        let z = find("z").rect;
        let m = find("m").rect;
        assert!((q.width - a.width).abs() < 0.01);
        assert!((q.width - z.width).abs() < 0.01);

        // Row 1 (asdfghjkl) is symmetrically inset on left and right.
        let left_inset = a.x;
        let right_inset = width - (l.x + l.width);
        assert!((left_inset - right_inset).abs() < 0.1);
        assert!(left_inset > q.x + 15.0);

        // Shift and Delete are wider than letter keys and symmetric with ~12pt inner gap.
        let shift = find("⇧").rect;
        let del = find("⌫").rect;
        assert!(shift.width > q.width * 1.25);
        assert!((shift.width - del.width).abs() < 0.1);
        assert!((z.x - (shift.x + shift.width) - metrics.row3_side_gap_x).abs() < 0.5);
        assert!((del.x - (m.x + m.width) - metrics.row3_side_gap_x).abs() < 0.5);

        // Space bar is wide and generous.
        let space = find("空格").rect;
        assert!(space.width >= 150.0, "space width {}", space.width);

        // Zero overlap across all keys and strictly inside bounds.
        for (i, a) in placed.iter().enumerate() {
            assert!(a.rect.x >= 0.0);
            assert!(a.rect.x + a.rect.width <= width + 0.5);
            assert!(a.rect.y >= metrics.strip_height);
            assert!(a.rect.y + a.rect.height <= height + 0.5);
            for b in &placed[i + 1..] {
                let x_overlap = a.rect.x < b.rect.x + b.rect.width - 0.1
                    && b.rect.x < a.rect.x + a.rect.width - 0.1;
                let y_overlap = a.rect.y < b.rect.y + b.rect.height - 0.1
                    && b.rect.y < a.rect.y + a.rect.height - 0.1;
                assert!(
                    !(x_overlap && y_overlap),
                    "overlap between {:?} and {:?}",
                    a,
                    b
                );
            }
        }

        // Also check with globe enabled and on Numbers/Symbols pages.
        for (page, globe) in [
            (Page::Letters, true),
            (Page::Numbers, false),
            (Page::Symbols, true),
        ] {
            let s = LayoutState {
                page,
                upper: false,
                chinese: true,
            };
            let keys = compute_keyboard_layout(width, height, s, globe, metrics);
            let sp = keys.iter().find(|p| p.role == KeyRole::Space).unwrap();
            assert!(
                sp.rect.width >= 120.0,
                "space width on {page:?} globe={globe}: {}",
                sp.rect.width
            );
        }
    }

    #[test]
    fn personal_candidates_keep_a_visible_badge() {
        assert_eq!(candidate_label(0, "你好", false), "1 你好");
        assert_eq!(candidate_label(0, "ChimeIn", true), "1 ChimeIn ·");
    }

    #[test]
    fn chinese_punctuation_interrupts_an_active_composition() {
        assert!(interrupts_composition("，"));
        assert!(interrupts_composition("。"));
        assert!(interrupts_composition(","));
        assert!(interrupts_composition("."));
        assert!(interrupts_composition("-"));
        assert!(interrupts_composition("["));
        assert!(interrupts_composition("$"));
        assert!(interrupts_composition("0"));
        assert!(!interrupts_composition("1"));
        assert!(!interrupts_composition("n"));
        assert!(!interrupts_composition("空格"));
        assert!(!interrupts_composition("↵"));
        assert!(!interrupts_composition("⌫"));
    }
}
