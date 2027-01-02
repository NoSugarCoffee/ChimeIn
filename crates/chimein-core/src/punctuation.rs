//! Trailing statement-period handling for finished dictation.
//!
//! Three independent rules may drop a final `。` or a single ASCII `.`:
//! insertion before existing text, a single-line search or address field, and
//! the optional `omit_trailing_period` preference. Question marks, exclamation
//! marks, ellipses, decimals, versions, extensions and abbreviations stay.

/// Short host context captured before preview text changes the field.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CaretContext {
    /// Up to a few characters after the caret. `None` means the host did not
    /// expose a readable suffix, including clipboard delivery and secure fields.
    pub after_caret: Option<String>,
    /// True for a generic single-line, search or address control.
    pub single_line_field: bool,
}

impl CaretContext {
    /// No editor is focused. Only the user preference may drop a period.
    pub fn clipboard() -> Self {
        Self {
            after_caret: None,
            single_line_field: false,
        }
    }
}

/// Keep the suffix short so a host read cannot pull a whole document.
pub const AFTER_CARET_LIMIT: usize = 8;

/// Truncate a host suffix to [`AFTER_CARET_LIMIT`] Unicode scalars.
pub fn clip_after_caret(text: &str) -> String {
    text.chars().take(AFTER_CARET_LIMIT).collect()
}

/// Apply the three trailing-period rules to a finished dictation string.
pub fn apply_trailing_punctuation(
    text: &str,
    caret: &CaretContext,
    omit_trailing_period: bool,
) -> String {
    let mut out = text.to_string();
    if omit_trailing_period || caret.single_line_field || insertion_before_existing(caret) {
        strip_statement_period(&mut out);
    }
    if let Some(after) = caret.after_caret.as_deref() {
        strip_duplicate_ender(&mut out, after);
    }
    out
}

fn insertion_before_existing(caret: &CaretContext) -> bool {
    caret
        .after_caret
        .as_deref()
        .and_then(first_same_line_significant)
        .is_some()
}

fn first_same_line_significant(text: &str) -> Option<char> {
    for ch in text.chars() {
        if matches!(ch, '\n' | '\r' | '\u{2028}' | '\u{2029}') {
            return None;
        }
        if !ch.is_whitespace() {
            return Some(ch);
        }
    }
    None
}

fn is_cjk(ch: char) -> bool {
    matches!(
        ch,
        '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}'
    )
}

fn is_boundary_punct(ch: char) -> bool {
    matches!(
        ch,
        '。' | '.'
            | '，'
            | ','
            | '、'
            | '；'
            | ';'
            | '：'
            | ':'
            | '？'
            | '?'
            | '！'
            | '!'
            | '）'
            | ')'
            | '”'
            | '」'
            | '》'
            | ']'
            | '}'
    )
}

fn strip_statement_period(text: &mut String) {
    if text.ends_with('。') && !text.ends_with("。。") {
        text.pop();
        return;
    }
    if text.ends_with('.') && !text.ends_with("..") && !keeps_ascii_period(text) {
        text.pop();
    }
}

fn keeps_ascii_period(text: &str) -> bool {
    let Some(stem) = text.strip_suffix('.') else {
        return true;
    };
    let token = stem
        .rsplit(|ch: char| ch.is_whitespace() || (is_boundary_punct(ch) && ch != '.') || is_cjk(ch))
        .next()
        .unwrap_or("");
    if token.is_empty() {
        return false;
    }
    let lower = token.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "dr" | "mr"
            | "mrs"
            | "ms"
            | "jr"
            | "sr"
            | "vs"
            | "etc"
            | "eg"
            | "ie"
            | "inc"
            | "ltd"
            | "st"
            | "no"
            | "prof"
            | "phd"
            | "approx"
            | "u.s"
            | "u.k"
            | "e.g"
            | "i.e"
            | "a.m"
            | "p.m"
            | "ph.d"
    ) || is_initialism(token)
}

fn is_initialism(token: &str) -> bool {
    let mut parts = token.split('.');
    let Some(first) = parts.next() else {
        return false;
    };
    if first.len() != 1 || !first.as_bytes()[0].is_ascii_alphabetic() {
        return false;
    }
    let mut saw_dot = false;
    for part in parts {
        saw_dot = true;
        if part.len() != 1 || !part.as_bytes()[0].is_ascii_alphabetic() {
            return false;
        }
    }
    saw_dot
}

fn strip_duplicate_ender(text: &mut String, after: &str) {
    let Some(last) = text.chars().last() else {
        return;
    };
    let Some(next) = after.chars().next() else {
        return;
    };
    let duplicate = matches!(
        (last, next),
        ('?' | '？', '?' | '？') | ('!' | '！', '!' | '！')
    );
    if duplicate {
        text.pop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(after: Option<&str>, single_line: bool) -> CaretContext {
        CaretContext {
            after_caret: after.map(str::to_string),
            single_line_field: single_line,
        }
    }

    fn apply(text: &str, after: Option<&str>, single_line: bool, omit: bool) -> String {
        apply_trailing_punctuation(text, &ctx(after, single_line), omit)
    }

    #[test]
    fn chinese_prefix_insertion_drops_the_statement_period() {
        assert_eq!(
            apply("先核对接口。", Some("再决定"), false, false),
            "先核对接口"
        );
    }

    #[test]
    fn english_mid_sentence_insertion_drops_the_statement_period() {
        assert_eq!(
            apply("check the API.", Some(" tomorrow"), false, false),
            "check the API"
        );
    }

    #[test]
    fn existing_punctuation_or_symbols_after_the_caret_drop_the_period() {
        assert_eq!(apply("核对一下。", Some("。"), false, false), "核对一下");
        assert_eq!(
            apply("check this.", Some(", please"), false, false),
            "check this"
        );
        assert_eq!(apply("Done.", Some(" 🎉"), false, false), "Done");
        assert_eq!(apply("Done.", Some(" @alice"), false, false), "Done");
        assert_eq!(apply("Done.", Some(" — thanks"), false, false), "Done");
        assert_eq!(apply("完成了。", Some("🎉"), false, false), "完成了");
        assert_eq!(apply("通知一下。", Some("@王五"), false, false), "通知一下");
        assert_eq!(apply("等等。", Some("——马上"), false, false), "等等");
    }

    #[test]
    fn matching_question_or_exclamation_after_the_caret_is_not_doubled() {
        assert_eq!(apply("可以吗？", Some("？继续"), false, false), "可以吗");
        assert_eq!(apply("可以吗？", Some("? next"), false, false), "可以吗");
        assert_eq!(apply("Ready?", Some("? next"), false, false), "Ready");
        assert_eq!(apply("太好了！", Some("！"), false, false), "太好了");
        assert_eq!(apply("Stop!", Some("!"), false, false), "Stop");
        assert_eq!(apply("Stop!", Some("！"), false, false), "Stop");
    }

    #[test]
    fn empty_multiline_field_or_end_of_line_before_next_paragraph_keeps_the_period() {
        assert_eq!(apply("今天开会。", Some(""), false, false), "今天开会。");
        assert_eq!(
            apply("今天开会。", Some("\n辛苦大家了。"), false, false),
            "今天开会。"
        );
        assert_eq!(
            apply("Done.", Some("\r\n🎉 next line"), false, false),
            "Done."
        );
        assert_eq!(
            apply("今天开会。", Some("  \n下一段"), false, false),
            "今天开会。"
        );
        assert_eq!(apply("Ship it.", None, false, false), "Ship it.");
    }

    #[test]
    fn single_line_search_field_drops_the_statement_period() {
        assert_eq!(apply("发布说明。", Some(""), true, false), "发布说明");
        assert_eq!(apply("release notes.", None, true, false), "release notes");
    }

    #[test]
    fn omit_trailing_period_preference_drops_periods_and_keeps_other_marks() {
        assert_eq!(apply("今天开会。", Some(""), false, true), "今天开会");
        assert_eq!(apply("Ship it.", None, false, true), "Ship it");
        assert_eq!(apply("可以吗？", None, false, true), "可以吗？");
        assert_eq!(apply("太好了！", None, false, true), "太好了！");
        assert_eq!(apply("Ready?", None, false, false), "Ready?");
        assert_eq!(apply("等等...", None, false, true), "等等...");
        assert_eq!(apply("等等……", None, false, true), "等等……");
    }

    #[test]
    fn versions_decimals_extensions_and_abbreviations_are_preserved() {
        for text in [
            "v0.16.1", "3.14", "main.rs", "Dr.", "U.S.", "U.S.A.", "A.I.", "Ph.D.", "e.g.",
        ] {
            assert_eq!(apply(text, Some(" next"), true, true), text, "{text}");
        }
        assert_eq!(apply("See Dr.", Some(" Li"), false, false), "See Dr.");
        assert_eq!(
            apply("Use API v0.16.1.", Some(""), false, true),
            "Use API v0.16.1"
        );
        assert_eq!(apply("Meet at 3.14.", None, false, true), "Meet at 3.14");
        assert_eq!(
            apply("Open main.rs.", Some(""), false, true),
            "Open main.rs"
        );
        assert_eq!(
            apply("Visit example.com.", None, true, false),
            "Visit example.com"
        );
    }

    #[test]
    fn clipboard_delivery_ignores_unread_context() {
        assert_eq!(
            apply_trailing_punctuation("今天开会。", &CaretContext::clipboard(), false),
            "今天开会。"
        );
        assert_eq!(
            apply_trailing_punctuation("今天开会。", &CaretContext::clipboard(), true),
            "今天开会"
        );
    }

    #[test]
    fn after_caret_clip_keeps_a_short_suffix() {
        assert_eq!(clip_after_caret("abcdefghijk"), "abcdefgh");
    }
}
