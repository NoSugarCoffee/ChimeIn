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
    let mut path_run: Option<PathRun> = None;
    let mut unclosed_fence_min = usize::MAX;

    while i < input.len() {
        if bytes[i] == b'`' {
            let ticks = count_backticks(bytes, i);
            let can_match = ticks < 3 || ticks < unclosed_fence_min;
            if can_match {
                if let Some(end) = find_closing_backticks(input, i + ticks, ticks) {
                    spans.push(i..end);
                    prev_char = Some('`');
                    i = end;
                    continue;
                } else if ticks >= 3 {
                    unclosed_fence_min = unclosed_fence_min.min(ticks);
                }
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

        if let Some(end) = match_file_path(input, i, prev_char, &mut path_run) {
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
            if (ticks >= 3 && run >= ticks) || (ticks < 3 && run == ticks) {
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

fn scan_url_tail(input: &str, start: usize, from: usize) -> usize {
    let mut paren_depth = 0usize;
    let mut end = from;
    for (rel, ch) in input[from..].char_indices() {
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
        end = from + rel + ch.len_utf8();
    }

    while end > from {
        let last = input[start..end].chars().next_back().unwrap();
        if matches!(last, '.' | ',' | ';' | ':' | '!' | '?') {
            end -= last.len_utf8();
        } else {
            break;
        }
    }
    end
}

fn match_url(input: &str, start: usize, prev_char: Option<char>) -> Option<usize> {
    if prev_char.is_some_and(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    let rest = &input[start..];
    if let Some(scheme_len) = ["https://", "http://", "ftp://", "file://", "mailto:"]
        .iter()
        .find(|p| starts_with_ascii_ci(rest, p))
        .map(|p| p.len())
    {
        let end = scan_url_tail(input, start, start + scheme_len);
        if end <= start + scheme_len {
            return None;
        }
        if starts_with_ascii_ci(rest, "mailto:") && !input[start + scheme_len..end].contains('@') {
            return None;
        }
        return Some(end);
    }

    // Bare host URLs starting with `www.` (e.g. `www.example.com/测试1`)
    if prev_char != Some('.') && starts_with_ascii_ci(rest, "www.") {
        let mut host_end = scan_domain_end(input, start, 3)?;
        if input.as_bytes().get(host_end) == Some(&b':') {
            let port_digits = input[host_end + 1..]
                .bytes()
                .take_while(|b| b.is_ascii_digit())
                .count();
            if port_digits > 0 {
                host_end += 1 + port_digits;
            }
        }
        let end = if matches!(input.as_bytes().get(host_end), Some(b'/' | b'?' | b'#')) {
            scan_url_tail(input, start, host_end)
        } else {
            host_end
        };
        return Some(end);
    }

    None
}

/// Scans dot-separated domain labels starting at `domain_start`.
/// Non-final labels may include CJK/IDN characters; the final TLD must be at
/// least 2 ASCII letters so trailing CJK prose after `.com` (e.g.
/// `alice@example.com确认` or `www.example.com看看`) is not swallowed.
fn scan_domain_end(input: &str, domain_start: usize, min_labels: usize) -> Option<usize> {
    if domain_start >= input.len() {
        return None;
    }
    let bytes = input.as_bytes();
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

    if labels.len() < min_labels {
        return None;
    }
    let &(tld_start, tld_end, tld_alpha) = labels.last()?;
    if !tld_alpha || (tld_end - tld_start) < 2 {
        return None;
    }
    Some(tld_end)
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

    scan_domain_end(input, j + 1, 2)
}

/// Cached metadata for a single maximal non-stop path run (`start..raw_end`),
/// computed once per run so path matching stays strictly O(n) even on
/// adversarial inputs like `中a中a...` or `做A/B测试和...`.
struct PathRun {
    start: usize,
    raw_end: usize,
    end: usize,
    last_slash: Option<usize>,
    has_ext: bool,
    min_relative_start: usize,
}

fn build_path_run(input: &str, run_start: usize) -> PathRun {
    let mut raw_end = run_start;
    for (rel, ch) in input[run_start..].char_indices() {
        if is_path_stop(ch) || ch == ':' {
            break;
        }
        raw_end = run_start + rel + ch.len_utf8();
    }

    let mut end = raw_end;
    while end > run_start + 1 {
        let slice = &input[run_start..end];
        if slice.ends_with('.') && !slice.ends_with("..") {
            end -= 1;
        } else {
            break;
        }
    }
    end = trim_cjk_after_extension(input, run_start, end);

    let slice = &input[run_start..end];
    let Some(last_slash_rel) = slice.rfind('/') else {
        return PathRun {
            start: run_start,
            raw_end,
            end,
            last_slash: None,
            has_ext: false,
            min_relative_start: end,
        };
    };
    let last_slash = run_start + last_slash_rel;
    let has_ext = has_file_extension(slice);

    let mut min_rel = run_start;
    if let Some(ds_rel) = slice.rfind("//") {
        min_rel = min_rel.max(run_start + ds_rel + 2);
    }
    if !has_ext {
        if let Some((cjk_rel, ch)) = slice
            .char_indices()
            .rev()
            .find(|&(_, ch)| is_cjk_ideograph(ch))
        {
            min_rel = min_rel.max(run_start + cjk_rel + ch.len_utf8());
        }
    } else {
        let mut seg_start = run_start;
        for seg in slice.split('/') {
            if has_ascii_cjk_ascii_run(seg) {
                if let Some((cjk_rel, ch)) = seg
                    .char_indices()
                    .rev()
                    .find(|&(_, ch)| is_cjk_ideograph(ch))
                {
                    min_rel = min_rel.max(seg_start + cjk_rel + ch.len_utf8());
                }
            }
            seg_start += seg.len() + 1;
        }
    }
    if min_rel > last_slash {
        min_rel = end;
    }

    PathRun {
        start: run_start,
        raw_end,
        end,
        last_slash: Some(last_slash),
        has_ext,
        min_relative_start: min_rel,
    }
}

fn match_file_path(
    input: &str,
    start: usize,
    prev_char: Option<char>,
    path_run: &mut Option<PathRun>,
) -> Option<usize> {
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

    let first = rest.chars().next()?;
    if is_path_stop(first) || first == ':' {
        return None;
    }

    let needs_rebuild = match path_run {
        Some(run) => start < run.start || start >= run.raw_end,
        None => true,
    };
    if needs_rebuild {
        *path_run = Some(build_path_run(input, start));
    }
    let run = path_run.as_mut().unwrap();
    let last_slash = run.last_slash?;
    if start > last_slash || start >= run.end {
        return None;
    }

    // Form B: Home / relative-dot paths (`~/...`, `./...`, `../...`)
    if !prev_char.is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '/' | '_'))
        && (rest.starts_with("~/") || rest.starts_with("./") || rest.starts_with("../"))
    {
        let prefix_len = if rest.starts_with("../") { 3 } else { 2 };
        if run.end >= start + prefix_len {
            return Some(run.end);
        }
    }

    // Form C: Unix absolute paths (`/Users/...`, `/tmp/foo/bar`, `/项目/文件1`)
    if bytes[0] == b'/' && !prev_char.is_some_and(|c| c.is_ascii_alphanumeric()) {
        let next = rest[1..].chars().next()?;
        let valid_first = next.is_ascii_alphanumeric()
            || matches!(next, '.' | '_' | '-')
            || (is_cjk_ideograph(next) && !prev_char.is_some_and(is_cjk_ideograph));
        if !valid_first {
            return None;
        }
        if last_slash > start || run.has_ext {
            return Some(run.end);
        }
        return None;
    }

    // Form D: Relative slash paths (`apps/macos/src/main.rs`, `docs/mac-v1-spec.md`)
    if start < run.min_relative_start {
        return None;
    }
    if prev_char.is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-')) {
        return None;
    }
    if !(first.is_ascii_alphanumeric() || matches!(first, '_' | '-')) {
        return None;
    }

    if run.has_ext {
        return Some(run.end);
    }

    let slice = &input[start..run.end];
    let has_two_slashes = slice
        .find('/')
        .is_some_and(|first_rel| start + first_rel < last_slash);
    let has_ascii_alpha = slice.bytes().any(|b| b.is_ascii_alphabetic());
    if (has_two_slashes || slice.ends_with('/')) && has_ascii_alpha {
        return Some(run.end);
    }

    // No shorter suffix in this non-extension run can add slashes or ASCII letters.
    run.min_relative_start = run.end;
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

        // Bare `www.` URLs stay intact
        assert_spaced("www.example.com/测试1", "www.example.com/测试1");
        assert_spaced(
            "访问www.example.com/测试1/v2，再看PR #52",
            "访问 www.example.com/测试1/v2，再看 PR #52",
        );
        assert_spaced("访问www.example.com看看", "访问 www.example.com 看看");
        assert_spaced(
            "打开 www.example.com:8080/测试1?q=中文2 详情",
            "打开 www.example.com:8080/测试1?q=中文2 详情",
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
        assert_spaced("/项目/文件1", "/项目/文件1");
        assert_spaced("打开 /项目/文件1 查看", "打开 /项目/文件1 查看");
        assert_spaced("路径：/项目1/报告2026.pdf", "路径：/项目1/报告2026.pdf");

        // Slash-separated prose terms are NOT misclassified as file paths
        assert_spaced("做A/B测试和iOS/macOS开发", "做 A/B 测试和 iOS/macOS 开发");
        assert_spaced("支持中/英/日3种语言", "支持中/英/日 3 种语言");
        assert_spaced("实现增/删/改/查API权限", "实现增/删/改/查 API 权限");
        assert_spaced(
            "做A/B测试和修改apps/macos/src/main.rs文件",
            "做 A/B 测试和修改 apps/macos/src/main.rs 文件",
        );
        assert_spaced(
            "于2026/01/01上线TCP/IP协议",
            "于 2026/01/01 上线 TCP/IP 协议",
        );

        // Inline code and fenced code blocks (including longer closing fences) stay intact
        assert_spaced("调用 `foo测试1bar` 函数", "调用 `foo测试1bar` 函数");
        assert_spaced(
            "调用 ``带`反引号`的测试1`` 函数",
            "调用 ``带`反引号`的测试1`` 函数",
        );
        assert_spaced(
            "看代码：\n```rust\nlet x = \"测试123\";\n```\n然后升级v2版本",
            "看代码：\n```rust\nlet x = \"测试123\";\n```\n然后升级 v2 版本",
        );
        assert_spaced(
            "看代码：\n```rust\nlet x = \"测试1\";\n````\n然后升级v2版本",
            "看代码：\n```rust\nlet x = \"测试1\";\n````\n然后升级 v2 版本",
        );
    }

    #[test]
    fn linear_time_on_long_alternating_inputs() {
        let start = std::time::Instant::now();
        let alternating = "中a".repeat(20_000);
        let expected_alt = format!("{}a", "中 a ".repeat(19_999) + "中 ");
        assert_eq!(apply_cjk_spacing(&alternating), expected_alt);

        let slashy = "做A/B测试和".repeat(5_000);
        let expected_slashy = "做 A/B 测试和".repeat(5_000);
        assert_eq!(apply_cjk_spacing(&slashy), expected_slashy);

        assert!(
            start.elapsed() < std::time::Duration::from_secs(1),
            "spacing took too long: {:?}",
            start.elapsed()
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
