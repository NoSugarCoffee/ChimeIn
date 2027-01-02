//! Keyboard dictation uses the shared trailing-period rules.
//!
//! Search and URL traits are the generic single-line signal. A refused
//! document, including secure and password fields, never supplies `after_caret`.

use chimein_core::punctuation::{apply_trailing_punctuation, clip_after_caret, CaretContext};

/// `UIReturnKeyGoogle`, `UIReturnKeySearch`, `UIReturnKeyYahoo`, `UIReturnKeyGo`.
const RETURN_SINGLE_LINE: [isize; 4] = [1, 2, 6, 8];
/// `UIKeyboardTypeURL`, `UIKeyboardTypeWebSearch`.
const KEYBOARD_SINGLE_LINE: [isize; 2] = [3, 10];

pub fn single_line_field(return_key: isize, keyboard_type: isize) -> bool {
    RETURN_SINGLE_LINE.contains(&return_key) || KEYBOARD_SINGLE_LINE.contains(&keyboard_type)
}

pub fn caret_context(
    readable: bool,
    after: Option<&str>,
    return_key: isize,
    keyboard_type: isize,
) -> CaretContext {
    if !readable {
        return CaretContext::clipboard();
    }
    CaretContext {
        after_caret: after.map(clip_after_caret),
        single_line_field: single_line_field(return_key, keyboard_type),
    }
}

pub fn finish_voice_text(
    text: &str,
    readable: bool,
    after: Option<&str>,
    return_key: isize,
    keyboard_type: isize,
) -> String {
    apply_trailing_punctuation(
        text,
        &caret_context(readable, after, return_key, keyboard_type),
        false,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insertion_before_existing_text_drops_the_statement_period() {
        assert_eq!(
            finish_voice_text("先核对接口。", true, Some("再决定"), 0, 0),
            "先核对接口"
        );
    }

    #[test]
    fn search_and_url_fields_drop_the_statement_period() {
        assert_eq!(
            finish_voice_text("发布说明。", true, Some(""), 6, 0),
            "发布说明"
        );
        assert_eq!(
            finish_voice_text("release notes.", true, None, 0, 3),
            "release notes"
        );
        assert!(!single_line_field(0, 0));
        assert!(!single_line_field(7, 0));
    }

    #[test]
    fn unread_or_secure_documents_keep_the_period() {
        assert_eq!(
            finish_voice_text("今天开会。", false, Some("后面"), 6, 10),
            "今天开会。"
        );
        assert_eq!(
            caret_context(false, Some("secret"), 6, 3),
            CaretContext::clipboard()
        );
    }
}
