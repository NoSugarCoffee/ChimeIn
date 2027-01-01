//! Deterministic local CJK–Latin and CJK–Digit spacing ("盘古之白").
//!
//! Inserts a single ASCII space (`' '`) at boundaries between CJK ideographs and
//! ASCII Latin letters or digits while leaving URLs, email addresses, file
//! paths, inline/fenced code spans, punctuation, units, and existing whitespace
//! intact. Runs 100% offline in linear time and is strictly idempotent.

use std::ops::Range;

/// Returns `true` for Han / CJK ideographs covered by automatic spacing:
/// CJK Unified Ideographs (`U+4E00..=U+9FFF`), Extension A (`U+3400..=U+4DBF`),
/// and Compatibility Ideographs (`U+F900..=U+FAFF`).
#[inline]
pub fn is_cjk_ideograph(c: char) -> bool {
    matches!(
        c,
        '\u{4E00}'..='\u{9FFF}' | '\u{3400}'..='\u{4DBF}' | '\u{F900}'..='\u{FAFF}'
    )
}

#[inline]
fn is_spacing_ascii(c: char) -> bool {
    c.is_ascii_alphanumeric()
}

#[inline]
fn needs_space_between(left: char, right: char) -> bool {
    (is_cjk_ideograph(left) && is_spacing_ascii(right))
        || (is_spacing_ascii(left) && is_cjk_ideograph(right))
}

#[inline]
fn is_cjk_punct(c: char) -> bool {
    matches!(
        c,
        '，' | '。'
            | '！'
            | '？'
            | '；'
            | '：'
            | '（'
            | '）'
            | '【'
            | '】'
            | '《'
            | '》'
            | '「'
            | '」'
            | '『'
            | '』'
            | '“'
            | '”'
            | '‘'
            | '’'
            | '、'
            | '—'
            | '…'
            | '·'
            | '～'
    )
}

#[inline]
fn is_email_local_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '%' | '+' | '-')
}

#[inline]
fn is_path_stop(c: char) -> bool {
    c.is_whitespace()
        || is_cjk_punct(c)
        || matches!(
            c,
            '(' | ')'
                | '['
                | ']'
                | '{'
                | '}'
                | '<'
                | '>'
                | '"'
                | '\''
                | '`'
                | ','
                | ';'
                | '!'
                | '?'
        )
}

/// Inserts a single ASCII space between CJK ideographs and adjacent ASCII Latin
/// letters or digits while protecting URLs, email addresses, file paths, and
/// backtick code spans.
///
/// Applying this function twice always yields the exact same output.
pub fn apply_cjk_spacing(input: &str) -> String {
    if input.is_empty() || input.is_ascii() {
        return input.to_owned();
    }

    let protected = find_protected_spans(input);
    let mut out = String::with_capacity(input.len() + 16);
    let mut cursor = 0usize;
    let mut last_emitted: Option<char> = None;

    for span in protected {
        if cursor < span.start {
            emit_unprotected(&input[cursor..span.start], &mut out, &mut last_emitted);
        }
        let slice = &input[span.clone()];
        if let (Some(prev), Some(first)) = (last_emitted, slice.chars().next()) {
            if needs_space_between(prev, first) {
                out.push(' ');
            }
        }
        out.push_str(slice);
        last_emitted = slice.chars().next_back();
        cursor = span.end;
    }

    if cursor < input.len() {
        emit_unprotected(&input[cursor..], &mut out, &mut last_emitted);
    }

    out
}

fn emit_unprotected(slice: &str, out: &mut String, last_emitted: &mut Option<char>) {
    for ch in slice.chars() {
        if let Some(prev) = *last_emitted {
            if needs_space_between(prev, ch) {
                out.push(' ');
            }
        }
        out.push(ch);
        *last_emitted = Some(ch);
    }
}

fn find_protected_spans(input: &str) -> Vec<Range<usize>> {
    let bytes = input.as_bytes();
    let mut spans = Vec::new();
    let mut i = 0usize;
    let mut prev_char: Option<char> = None;

    while i < input.len() {
        if bytes[i] == b'`' {
            let ticks = count_backticks(bytes, i);
            if let Some(end) = find_closing_backticks(input, i + ticks, ticks) {
                spans.push(i..end);
                prev_char = Some('`');
                i = end;
                continue;
            }
            prev_char = Some('`');
            i += ticks;
            continue;
        }

        if let Some(end) = match_url(input, i, prev_char) {
            spans.push(i..end);
            prev_char = input[i..end].chars().next_back();
            i = end;
            continue;
        }

        if let Some(end) = match_email(input, i, prev_char) {
            spans.push(i..end);
            prev_char = input[i..end].chars().next_back();
            i = end;
            continue;
        }

        if let Some(end) = match_file_path(input, i, prev_char) {
            spans.push(i..end);
            prev_char = input[i..end].chars().next_back();
            i = end;
            continue;
        }

        let ch = input[i..].chars().next().unwrap();
        prev_char = Some(ch);
        i += ch.len_utf8();
    }

    spans
}

fn count_backticks(bytes: &[u8], start: usize) -> usize {
    let mut n = 0;
    while start + n < bytes.len() && bytes[start + n] == b'`' {
        n += 1;
    }
    n
}

fn find_closing_backticks(input: &str, from: usize, ticks: usize) -> Option<usize> {
    let bytes = input.as_bytes();
    let stop_on_blank_line = ticks < 3;
    let mut j = from;
    while j < bytes.len() {
        if stop_on_blank_line && bytes[j] == b'\n' && bytes.get(j + 1) == Some(&b'\n') {
            return None;
        }
        if bytes[j] == b'`' {
            let run = count_backticks(bytes, j);
            if run == ticks {
                return Some(j + run);
            }
            j += run;
            continue;
        }
        j += 1;
    }
    None
}

fn starts_with_ascii_ci(s: &str, prefix: &str) -> bool {
    s.len() >= prefix.len()
        && s.is_char_boundary(prefix.len())
        && s[..prefix.len()].eq_ignore_ascii_case(prefix)
}

fn match_url(input: &str, start: usize, prev_char: Option<char>) -> Option<usize> {
    if prev_char.is_some_and(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    let rest = &input[start..];
    let scheme_len = ["https://", "http://", "ftp://", "file://", "mailto:"]
        .iter()
        .find(|p| starts_with_ascii_ci(rest, p))
        .map(|p| p.len())?;

    let mut paren_depth = 0usize;
    let mut end = start + scheme_len;
    for (rel, ch) in input[start + scheme_len..].char_indices() {
        if ch.is_whitespace()
            || is_cjk_punct(ch)
            || matches!(
                ch,
                '"' | '\'' | '`' | '<' | '>' | '[' | ']' | '{' | '}' | '|'
            )
        {
            break;
        }
        if ch == '(' {
            paren_depth += 1;
        } else if ch == ')' {
            if paren_depth == 0 {
                break;
            }
            paren_depth -= 1;
        }
        end = start + scheme_len + rel + ch.len_utf8();
    }

    while end > start + scheme_len {
        let last = input[start..end].chars().next_back().unwrap();
        if matches!(last, '.' | ',' | ';' | ':' | '!' | '?') {
            end -= last.len_utf8();
        } else {
            break;
        }
    }

    if end <= start + scheme_len {
        return None;
    }
    if starts_with_ascii_ci(rest, "mailto:") && !input[start + scheme_len..end].contains('@') {
        return None;
    }
    Some(end)
}

fn match_email(input: &str, start: usize, prev_char: Option<char>) -> Option<usize> {
    if prev_char.is_some_and(is_email_local_char) {
        return None;
    }
    let bytes = input.as_bytes();
    if !bytes[start].is_ascii_alphanumeric() {
        return None;
    }

    let mut j = start;
    while j < bytes.len() && is_email_local_char(bytes[j] as char) {
        j += 1;
    }
    if j == start || !bytes[j - 1].is_ascii_alphanumeric() || bytes.get(j) != Some(&b'@') {
        return None;
    }

    let domain_start = j + 1;
    if domain_start >= input.len() {
        return None;
    }

    // Parse dot-separated domain labels. Non-final labels may include CJK/IDN
    // characters; the final TLD must be at least 2 ASCII letters so trailing
    // CJK prose after `.com` (e.g. `alice@example.com确认`) is not swallowed.
    let mut labels: Vec<(usize, usize, bool)> = Vec::new();
    let mut cur = domain_start;
    while cur < input.len() {
        let label_start = cur;
        let mut all_ascii_alpha = true;
        let mut label_end = label_start;
        for (rel, ch) in input[label_start..].char_indices() {
            if ch.is_ascii_alphabetic() {
                label_end = label_start + rel + ch.len_utf8();
            } else if ch.is_ascii_digit() || ch == '-' || is_cjk_ideograph(ch) {
                all_ascii_alpha = false;
                label_end = label_start + rel + ch.len_utf8();
            } else {
                break;
            }
        }
        if label_end == label_start {
            break;
        }
        let label_str = &input[label_start..label_end];
        if label_str.starts_with('-') || label_str.ends_with('-') {
            break;
        }

        // If this label is preceded by a dot and starts with ASCII letters
        // immediately followed by CJK prose (e.g. `com确认`), split off the
        // ASCII TLD prefix cleanly.
        if !labels.is_empty() && !all_ascii_alpha {
            let ascii_prefix_len = label_str
                .bytes()
                .take_while(|b| b.is_ascii_alphabetic())
                .count();
            if ascii_prefix_len >= 2
                && label_str[ascii_prefix_len..]
                    .chars()
                    .next()
                    .is_some_and(is_cjk_ideograph)
            {
                let tld_end = label_start + ascii_prefix_len;
                labels.push((label_start, tld_end, true));
                break;
            }
        }

        labels.push((label_start, label_end, all_ascii_alpha));
        cur = label_end;
        if bytes.get(cur) == Some(&b'.') {
            cur += 1;
        } else {
            break;
        }
    }

    if labels.len() < 2 {
        return None;
    }
    let &(tld_start, tld_end, tld_alpha) = labels.last()?;
    if !tld_alpha || (tld_end - tld_start) < 2 {
        return None;
    }
    Some(tld_end)
}

fn match_file_path(input: &str, start: usize, prev_char: Option<char>) -> Option<usize> {
    let rest = &input[start..];
    let bytes = rest.as_bytes();

    // Form A: Windows drive path (e.g. `C:\Users\alice\file.txt`)
    if bytes.len() >= 4
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && bytes[2] == b'\\'
        && !prev_char.is_some_and(|c| c.is_ascii_alphanumeric())
    {
        let end = scan_path_end(input, start, true);
        if end > start + 3 {
            return Some(end);
        }
    }

    // Form B: Home / relative-dot paths (`~/...`, `./...`, `../...`)
    if !prev_char.is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '/' | '_'))
        && (rest.starts_with("~/") || rest.starts_with("./") || rest.starts_with("../"))
    {
        let prefix_len = if rest.starts_with("../") { 3 } else { 2 };
        let end = scan_path_end(input, start, false);
        if end >= start + prefix_len {
            return Some(end);
        }
    }

    // Form C: Unix absolute paths (`/Users/...`, `/tmp/foo/bar`)
    if bytes[0] == b'/' && !prev_char.is_some_and(|c| c.is_ascii_alphanumeric()) {
        let next = rest[1..].chars().next()?;
        if !(next.is_ascii_alphanumeric() || matches!(next, '.' | '_' | '-')) {
            return None;
        }
        let end = scan_path_end(input, start, false);
        let slice = &input[start..end];
        let slashes = slice.bytes().filter(|&b| b == b'/').count();
        if slashes >= 2 || has_file_extension(slice) {
            return Some(end);
        }
        return None;
    }

    // Form D: Relative slash paths (`apps/macos/src/main.rs`, `docs/mac-v1-spec.md`)
    if prev_char.is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-')) {
        return None;
    }
    let first = rest.chars().next()?;
    if !(first.is_ascii_alphanumeric() || matches!(first, '_' | '-')) {
        return None;
    }

    let end = scan_path_end(input, start, false);
    let slice = &input[start..end];
    if !slice.contains('/') || slice.contains("//") {
        return None;
    }
    let slashes = slice.bytes().filter(|&b| b == b'/').count();
    let has_ascii_alpha = slice.bytes().any(|b| b.is_ascii_alphabetic());
    let has_cjk = slice.chars().any(is_cjk_ideograph);

    if has_cjk {
        if has_file_extension(slice) && !slice.split('/').any(has_ascii_cjk_ascii_run) {
            return Some(end);
        }
        return None;
    }

    if (slashes >= 2 && has_ascii_alpha)
        || has_file_extension(slice)
        || (slice.ends_with('/') && has_ascii_alpha)
    {
        return Some(end);
    }

    None
}

/// Returns `true` if a path segment transitions ASCII -> CJK -> ASCII
/// (e.g. `B测试和修改apps`), which indicates Chinese prose connecting two
/// separate tokens rather than a single directory or filename.
fn has_ascii_cjk_ascii_run(segment: &str) -> bool {
    let mut state = 0u8;
    for ch in segment.chars() {
        if ch.is_ascii_alphanumeric() {
            if state == 2 {
                return true;
            }
            state = 1;
        } else if is_cjk_ideograph(ch) && state >= 1 {
            state = 2;
        }
    }
    false
}

fn scan_path_end(input: &str, start: usize, allow_colon_drive: bool) -> usize {
    let mut end = start;
    for (rel, ch) in input[start..].char_indices() {
        if is_path_stop(ch) || (ch == ':' && !(allow_colon_drive && rel == 1)) {
            break;
        }
        end = start + rel + ch.len_utf8();
    }

    // Trim trailing sentence period unless it's `..` or `...`
    while end > start + 1 {
        let slice = &input[start..end];
        if slice.ends_with('.') && !slice.ends_with("..") {
            end -= 1;
        } else {
            break;
        }
    }

    trim_cjk_after_extension(input, start, end)
}

/// If the final path segment ends with `.<ext><CJK...>` (e.g. `main.rs文件`),
/// trim the trailing CJK prose so the file path ends cleanly at `.rs`.
fn trim_cjk_after_extension(input: &str, start: usize, end: usize) -> usize {
    let slice = &input[start..end];
    let seg_offset = slice.rfind(['/', '\\']).map(|pos| pos + 1).unwrap_or(0);
    let seg = &slice[seg_offset..];
    let Some(dot_rel) = seg.rfind('.') else {
        return end;
    };
    let after_dot = &seg[dot_rel + 1..];
    let ext_len = after_dot
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric())
        .count();
    if ext_len == 0 || ext_len > 8 || ext_len == after_dot.len() {
        return end;
    }
    let ext = &after_dot[..ext_len];
    let trailing = &after_dot[ext_len..];
    if ext.bytes().any(|b| b.is_ascii_alphabetic())
        && trailing.chars().next().is_some_and(is_cjk_ideograph)
    {
        return start + seg_offset + dot_rel + 1 + ext_len;
    }
    end
}

fn has_file_extension(path: &str) -> bool {
    let seg = path
        .rsplit_once(['/', '\\'])
        .map(|(_, tail)| tail)
        .unwrap_or(path);
    let Some((stem, ext)) = seg.rsplit_once('.') else {
        return false;
    };
    !stem.is_empty()
        && !ext.is_empty()
        && ext.len() <= 8
        && ext.bytes().all(|b| b.is_ascii_alphanumeric())
        && ext.bytes().any(|b| b.is_ascii_alphabetic())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_spaced(input: &str, expected: &str) {
        let once = apply_cjk_spacing(input);
        assert_eq!(once, expected, "input: {input:?}");
        let twice = apply_cjk_spacing(&once);
        assert_eq!(twice, once, "must be idempotent for: {input:?}");
    }

    #[test]
    fn mixed_chinese_and_digits() {
        assert_spaced("明天3点核对20条日志", "明天 3 点核对 20 条日志");
        assert_spaced("共12项用例", "共 12 项用例");
        assert_spaced("第1步到第3步", "第 1 步到第 3 步");
    }

    #[test]
    fn mixed_chinese_and_english() {
        assert_spaced("把PR合到main分支", "把 PR 合到 main 分支");
        assert_spaced(
            "今天先不要发布这个版本，等Lisa确认一下API，明天再决定要不要上线。",
            "今天先不要发布这个版本，等 Lisa 确认一下 API，明天再决定要不要上线。",
        );
        assert_spaced("用Claude Code写Rust代码", "用 Claude Code 写 Rust 代码");
    }

    #[test]
    fn numbers_with_units_decimals_versions_and_technical_tokens() {
        assert_spaced(
            "升级到v0.9.0大约2.5GB占比100%",
            "升级到 v0.9.0 大约 2.5GB 占比 100%",
        );
        assert_spaced(
            "明天10:30核对PR #52和API-v2的UTF-8编码",
            "明天 10:30 核对 PR #52 和 API-v2 的 UTF-8 编码",
        );
        assert_spaced(
            "在macOS 15和iPhone 16 Pro上圆周率3.14保留20%余量",
            "在 macOS 15 和 iPhone 16 Pro 上圆周率 3.14 保留 20%余量",
        );
    }

    #[test]
    fn fullwidth_and_halfwidth_punctuation_and_quotes() {
        assert_spaced(
            "不要发布，明天看「API」文档（v2）。",
            "不要发布，明天看「API」文档（v2）。",
        );
        assert_spaced("测试(API)", "测试(API)");
        assert_spaced("测试（API）", "测试（API）");
        assert_spaced("这是“v0.9.0”版本，对吧？", "这是“v0.9.0”版本，对吧？");
        assert_spaced("第1步(确认API)完成", "第 1 步(确认 API)完成");
    }

    #[test]
    fn protects_urls_emails_file_paths_and_code_spans() {
        // URLs with CJK inside stay intact
        assert_spaced(
            "请查看 https://example.com/测试123/v2?q=中文1 详情",
            "请查看 https://example.com/测试123/v2?q=中文1 详情",
        );
        assert_spaced(
            "访问https://zh.wikipedia.org/wiki/UTF-8编码，再看PR #52",
            "访问 https://zh.wikipedia.org/wiki/UTF-8编码，再看 PR #52",
        );
        assert_spaced(
            "见（https://example.com/文档2）",
            "见（https://example.com/文档2）",
        );

        // Emails stay intact
        assert_spaced(
            "发邮件给 alice@example.com 确认",
            "发邮件给 alice@example.com 确认",
        );
        assert_spaced(
            "联系alice.bob+1@example.com确认",
            "联系 alice.bob+1@example.com 确认",
        );
        assert_spaced("发给user@测试1.com确认", "发给 user@测试1.com 确认");

        // File paths stay intact inside while allowing clean boundaries
        assert_spaced(
            "打开 /Users/alice/项目2026/README.md 查看",
            "打开 /Users/alice/项目2026/README.md 查看",
        );
        assert_spaced(
            "修改apps/macos/src/main.rs文件",
            "修改 apps/macos/src/main.rs 文件",
        );
        assert_spaced(
            "检查 apps/macos/测试1/main.rs 和 ./scripts/测试2.py 路径",
            "检查 apps/macos/测试1/main.rs 和 ./scripts/测试2.py 路径",
        );
        assert_spaced(
            "打开 ~/Library/项目1/config.json 确认",
            "打开 ~/Library/项目1/config.json 确认",
        );

        // Slash-separated prose terms are NOT misclassified as file paths
        assert_spaced("做A/B测试和iOS/macOS开发", "做 A/B 测试和 iOS/macOS 开发");
        assert_spaced(
            "做A/B测试和修改apps/macos/src/main.rs文件",
            "做 A/B 测试和修改 apps/macos/src/main.rs 文件",
        );
        assert_spaced(
            "于2026/01/01上线TCP/IP协议",
            "于 2026/01/01 上线 TCP/IP 协议",
        );

        // Inline code and fenced code blocks stay intact
        assert_spaced("调用 `foo测试1bar` 函数", "调用 `foo测试1bar` 函数");
        assert_spaced(
            "看代码：\n```rust\nlet x = \"测试123\";\n```\n然后升级v2版本",
            "看代码：\n```rust\nlet x = \"测试123\";\n```\n然后升级 v2 版本",
        );
    }

    #[test]
    fn preserves_existing_spaces_newlines_indentation_and_numbered_lists() {
        assert_spaced("明天 3 点核对 API", "明天 3 点核对 API");
        assert_spaced("明天  3  点", "明天  3  点");
        assert_spaced(
            "今天有三件事：\n1. 确认预算\n2. 联系Lisa\n3. 更新API文档。",
            "今天有三件事：\n1. 确认预算\n2. 联系 Lisa\n3. 更新 API 文档。",
        );
        assert_spaced("  缩进2格\n\t制表符3格", "  缩进 2 格\n\t制表符 3 格");
        assert_spaced("", "");
        assert_spaced("   \n\t ", "   \n\t ");
        assert_spaced("Pure ASCII text 123!", "Pure ASCII text 123!");
    }

    #[test]
    fn covers_cjk_extension_a_and_compatibility_ideographs() {
        assert_spaced("\u{3400}abc\u{3400}", "\u{3400} abc \u{3400}");
        assert_spaced("\u{F900}123\u{F900}", "\u{F900} 123 \u{F900}");
    }
}
