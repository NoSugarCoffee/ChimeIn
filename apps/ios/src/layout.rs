//! 26-key Chinese/English layout, page switching, and globe-key policy.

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
