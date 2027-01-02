//! Keyboard dictation uses the shared trailing-period rules.
//!
//! `UITextDocumentProxy` does not expose whether the host control is a
//! single-line `UITextField` or a multiline `UITextView`, and multiline text
//! views may set search-like `UIReturnKeyType` values. Only dedicated
//! single-line address/search keyboard traits (`UIKeyboardTypeURL` and
//! `UIKeyboardTypeWebSearch`) without line breaks in the surrounding context
//! classify as `single_line_field`. A refused document, including secure and
//! password fields, never supplies `before` or `after` context.

use chimein_core::punctuation::{apply_trailing_punctuation, clip_after_caret, CaretContext};

/// `UIKeyboardTypeURL` (3), `UIKeyboardTypeWebSearch` (10).
const KEYBOARD_SINGLE_LINE: [isize; 2] = [3, 10];

fn has_line_break(text: Option<&str>) -> bool {
    text.is_some_and(|s| {
        s.chars()
            .any(|ch| matches!(ch, '\n' | '\r' | '\u{2028}' | '\u{2029}'))
    })
}

pub fn single_line_field(keyboard_type: isize, before: Option<&str>, after: Option<&str>) -> bool {
    KEYBOARD_SINGLE_LINE.contains(&keyboard_type)
        && !has_line_break(before)
        && !has_line_break(after)
}

pub fn caret_context(
    readable: bool,
    before: Option<&str>,
    after: Option<&str>,
    keyboard_type: isize,
) -> CaretContext {
    if !readable {
        return CaretContext::clipboard();
    }
    CaretContext {
        after_caret: after.map(clip_after_caret),
        single_line_field: single_line_field(keyboard_type, before, after),
    }
}

pub fn finish_voice_text(
    text: &str,
    readable: bool,
    before: Option<&str>,
    after: Option<&str>,
    keyboard_type: isize,
) -> String {
    apply_trailing_punctuation(
        text,
        &caret_context(readable, before, after, keyboard_type),
        false,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insertion_before_existing_text_drops_the_statement_period() {
        assert_eq!(
            finish_voice_text("先核对接口。", true, None, Some("再决定"), 0),
            "先核对接口"
        );
    }

    #[test]
    fn url_and_web_search_keyboard_types_drop_the_statement_period() {
        assert_eq!(
            finish_voice_text("发布说明。", true, Some(""), Some(""), 10),
            "发布说明"
        );
        assert_eq!(
            finish_voice_text("release notes.", true, None, None, 3),
            "release notes"
        );
        assert!(!single_line_field(0, None, None));
        assert!(!single_line_field(7, None, None));
    }

    #[test]
    fn default_keyboard_and_multiline_contexts_keep_the_statement_period() {
        // A multiline UITextView with a default keyboard type (even if it sets
        // UIReturnKeySearch or UIReturnKeyGo) must not be misclassified as single-line.
        assert_eq!(
            finish_voice_text("今天开会。", true, Some(""), Some(""), 0),
            "今天开会。"
        );
        // Existing line breaks in surrounding context override single-line keyboard traits.
        assert_eq!(
            finish_voice_text("今天开会。", true, Some("第一行\n"), Some(""), 10),
            "今天开会。"
        );
        assert_eq!(
            finish_voice_text("今天开会。", true, Some(""), Some("\n第二行"), 3),
            "今天开会。"
        );
    }

    #[test]
    fn unread_or_secure_documents_keep_the_period() {
        assert_eq!(
            finish_voice_text("今天开会。", false, Some("prefix"), Some("后面"), 10),
            "今天开会。"
        );
        assert_eq!(
            caret_context(false, Some("prefix"), Some("secret"), 3),
            CaretContext::clipboard()
        );
    }
}
