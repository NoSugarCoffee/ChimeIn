//! Pure-Rust phonetic similarity and CJK word-frequency gates for edit learning.
//!
//! Uses a compact static lookup table generated at build time from the bundled
//! Apache-2.0 `pinyin_simp.dict.yaml` dictionary (zero external runtime crates).

include!(concat!(env!("OUT_DIR"), "/pinyin_table.rs"));

/// Minimum `pinyin_simp.dict.yaml` frequency weight above which a common Chinese
/// word must not be auto-suggested as a global post-dictation `wrong` replacement.
pub const VOICE_EDIT_HIGH_FREQ_WEIGHT: u32 = 10_000;

/// Minimum `pinyin_simp.dict.yaml` frequency weight above which a displaced Pinyin
/// candidate must not be promoted into a global voice-dictation `voice_alias`.
pub const TYPING_HABIT_HIGH_FREQ_WEIGHT: u32 = 5_000;

pub const MIN_CJK_PINYIN_SIMILARITY: f32 = 0.75;
pub const MIN_EN_SIMILARITY: f32 = 0.55;
pub const MIN_CJK_EN_SIMILARITY: f32 = 0.35;

/// True for CJK Unified Ideographs (and Extension A / Compatibility Ideographs).
pub fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF)
}

pub fn is_all_cjk(s: &str) -> bool {
    !s.is_empty() && s.chars().all(is_cjk)
}

pub fn is_ascii_term(s: &str) -> bool {
    !s.is_empty() && s.is_ascii() && s.chars().any(|c| c.is_ascii_alphabetic())
}

/// Returns up to two primary Pinyin syllables for a CJK character.
pub fn char_pinyins(c: char) -> [Option<&'static str>; 2] {
    let cp = c as u32;
    let Ok(idx) = CHAR_PINYIN.binary_search_by_key(&cp, |&(code, _, _)| code) else {
        return [None, None];
    };
    let (_, p_idx, s_idx) = CHAR_PINYIN[idx];
    let primary = SYLLABLES.get(p_idx as usize).copied();
    let secondary = if s_idx == u16::MAX {
        None
    } else {
        SYLLABLES.get(s_idx as usize).copied()
    };
    [primary, secondary]
}

/// Returns the bundled frequency weight for a multi-character Chinese word (`>= 400`).
pub fn word_weight(word: &str) -> Option<u32> {
    WORD_WEIGHTS
        .binary_search_by_key(&word, |&(w, _)| w)
        .ok()
        .map(|idx| WORD_WEIGHTS[idx].1)
}

pub fn is_high_freq_voice_wrong(word: &str) -> bool {
    word_weight(word).is_some_and(|w| w >= VOICE_EDIT_HIGH_FREQ_WEIGHT)
}

pub fn is_high_freq_habit_displaced(word: &str) -> bool {
    word_weight(word).is_some_and(|w| w >= TYPING_HABIT_HIGH_FREQ_WEIGHT)
}

/// Common Chinese function characters/particles that act as word boundaries
/// when expanding a 1-char CJK diff to a proper-noun island.
pub fn is_cjk_stop_char(c: char) -> bool {
    matches!(
        c,
        '的' | '了'
            | '吗'
            | '呢'
            | '吧'
            | '啊'
            | '呀'
            | '哦'
            | '嗯'
            | '嘛'
            | '在'
            | '是'
            | '和'
            | '与'
            | '把'
            | '被'
            | '给'
            | '请'
            | '着'
            | '过'
            | '这'
            | '那'
            | '我'
            | '你'
            | '他'
            | '她'
            | '它'
            | '们'
            | '也'
            | '都'
            | '就'
            | '还'
            | '又'
            | '很'
            | '不'
            | '没'
            | '有'
            | '让'
            | '从'
            | '对'
            | '为'
            | '但'
            | '而'
            | '或'
            | '且'
    )
}

/// Common short English stop-words that must not be learned as EN -> CJK replacements.
pub fn is_en_stop_word(word: &str) -> bool {
    let lower = word.trim().to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "a" | "an"
            | "the"
            | "is"
            | "are"
            | "was"
            | "were"
            | "be"
            | "to"
            | "of"
            | "in"
            | "on"
            | "at"
            | "for"
            | "with"
            | "by"
            | "as"
            | "it"
            | "its"
            | "i"
            | "me"
            | "my"
            | "we"
            | "us"
            | "you"
            | "he"
            | "she"
            | "they"
            | "this"
            | "that"
            | "and"
            | "or"
            | "but"
            | "if"
            | "not"
            | "no"
            | "so"
            | "do"
            | "did"
            | "ask"
            | "add"
            | "ok"
            | "yes"
    )
}

/// Compact lowercase alphanumeric key (strips whitespace, hyphens, dots, underscores).
pub fn compact_ascii(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// True when `wrong` and `right` differ only in ASCII casing/spacing/punctuation
/// and `right` carries proper-noun or acronym casing (e.g. `github -> GitHub`,
/// `chime in -> ChimeIn`, `open router -> OpenRouter`).
pub fn is_case_or_spacing_proper_noun_fix(wrong: &str, right: &str) -> bool {
    if !is_ascii_term(wrong) || !is_ascii_term(right) || wrong == right {
        return false;
    }
    let cw = compact_ascii(wrong);
    let cr = compact_ascii(right);
    !cw.is_empty() && cw == cr && right.chars().any(|c| c.is_ascii_uppercase())
}

/// True when an English/ASCII term carries proper-noun or technical identifier shape
/// (TitleCase, camelCase, ALL-CAPS acronym, digits, or technical punctuation).
pub fn is_proper_noun_or_tech_en(s: &str) -> bool {
    if !is_ascii_term(s) {
        return false;
    }
    s.chars()
        .any(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || matches!(c, '+' | '#' | '.' | '_'))
}

pub fn levenshtein(a: &[char], b: &[char]) -> usize {
    if a.is_empty() {
        return b.len();
    }
    if b.is_empty() {
        return a.len();
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for (i, &ca) in a.iter().enumerate() {
        cur[0] = i + 1;
        for (j, &cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            cur[j + 1] = (prev[j + 1] + 1).min(cur[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

pub fn normalized_levenshtein(a: &str, b: &str) -> f32 {
    let ca: Vec<char> = a.chars().collect();
    let cb: Vec<char> = b.chars().collect();
    let max_len = ca.len().max(cb.len());
    if max_len == 0 {
        return 1.0;
    }
    let dist = levenshtein(&ca, &cb);
    1.0 - (dist as f32 / max_len as f32)
}

/// Normalizes common Mandarin ASR initial/final confusions (`zh/z`, `ch/c`, `sh/s`,
/// `n/l`, `f/h`, `r/l`, `an/ang`, `en/eng`, `in/ing`).
pub fn fuzzy_pinyin(syllable: &str) -> String {
    let s = syllable.to_ascii_lowercase();
    let mut out = if let Some(rest) = s.strip_prefix("zh") {
        format!("z{rest}")
    } else if let Some(rest) = s.strip_prefix("ch") {
        format!("c{rest}")
    } else if let Some(rest) = s.strip_prefix("sh") {
        format!("s{rest}")
    } else if let Some(rest) = s.strip_prefix('n') {
        format!("l{rest}")
    } else if let Some(rest) = s.strip_prefix('f') {
        format!("h{rest}")
    } else if let Some(rest) = s.strip_prefix('r') {
        format!("l{rest}")
    } else {
        s
    };
    if let Some(stem) = out.strip_suffix("ang") {
        out = format!("{stem}an");
    } else if let Some(stem) = out.strip_suffix("eng") {
        out = format!("{stem}en");
    } else if let Some(stem) = out.strip_suffix("ing") {
        out = format!("{stem}in");
    }
    out
}

fn best_char_pinyin_similarity(a: char, b: char) -> f32 {
    if a == b {
        return 1.0;
    }
    let pa = char_pinyins(a);
    let pb = char_pinyins(b);
    let mut best = 0.0f32;
    for ra in pa.into_iter().flatten() {
        let fa = fuzzy_pinyin(ra);
        for rb in pb.into_iter().flatten() {
            let fb = fuzzy_pinyin(rb);
            best = best.max(normalized_levenshtein(&fa, &fb));
        }
    }
    best
}

/// Fuzzy Pinyin similarity focused strictly on the differing CJK characters
/// after stripping shared prefix/suffix characters.
pub fn cjk_diff_pinyin_similarity(wrong: &str, right: &str) -> f32 {
    let a: Vec<char> = wrong.chars().filter(|&c| is_cjk(c)).collect();
    let b: Vec<char> = right.chars().filter(|&c| is_cjk(c)).collect();
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let mut start = 0;
    while start < a.len() && start < b.len() && a[start] == b[start] {
        start += 1;
    }
    let mut end_a = a.len();
    let mut end_b = b.len();
    while end_a > start && end_b > start && a[end_a - 1] == b[end_b - 1] {
        end_a -= 1;
        end_b -= 1;
    }
    let da = &a[start..end_a];
    let db = &b[start..end_b];
    if da.is_empty() || db.is_empty() {
        return 0.0;
    }
    if da.len() == db.len() {
        let mut sum = 0.0f32;
        let mut min_score = 1.0f32;
        for (&ca, &cb) in da.iter().zip(db.iter()) {
            let score = best_char_pinyin_similarity(ca, cb);
            sum += score;
            min_score = min_score.min(score);
        }
        if da.len() >= 2 && min_score < 0.50 {
            return min_score;
        }
        return sum / da.len() as f32;
    }
    if da.len().abs_diff(db.len()) == 1 {
        let pa: String = da
            .iter()
            .filter_map(|&c| char_pinyins(c)[0])
            .map(fuzzy_pinyin)
            .collect();
        let pb: String = db
            .iter()
            .filter_map(|&c| char_pinyins(c)[0])
            .map(fuzzy_pinyin)
            .collect();
        if pa.is_empty() || pb.is_empty() {
            return 0.0;
        }
        return normalized_levenshtein(&pa, &pb);
    }
    0.0
}

fn split_camel_and_words(s: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let chars: Vec<char> = s.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if !c.is_ascii_alphabetic() {
            if !cur.is_empty() {
                parts.push(std::mem::take(&mut cur));
            }
            continue;
        }
        if !cur.is_empty() && c.is_ascii_uppercase() {
            let prev = chars[i - 1];
            let next_lower = chars.get(i + 1).is_some_and(|n| n.is_ascii_lowercase());
            if prev.is_ascii_lowercase() || (prev.is_ascii_uppercase() && next_lower) {
                parts.push(std::mem::take(&mut cur));
            }
        }
        cur.push(c.to_ascii_lowercase());
    }
    if !cur.is_empty() {
        parts.push(cur);
    }
    parts
}

fn collapse_repeats(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut last = None;
    for c in s.chars() {
        if last != Some(c) {
            out.push(c);
            last = Some(c);
        }
    }
    out
}

fn en_word_phonetic_skeleton(word: &str) -> String {
    let trimmed = if word.len() >= 4 && word.ends_with('e') && !word.ends_with("ee") {
        &word[..word.len() - 1]
    } else {
        word
    };
    let bytes = trimmed.as_bytes();
    let mut out = String::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let rem = &bytes[i..];
        if rem.starts_with(b"ph") {
            out.push('f');
            i += 2;
        } else if rem.starts_with(b"ck") {
            out.push('k');
            i += 2;
        } else if rem.starts_with(b"qu") {
            out.push_str("kw");
            i += 2;
        } else if rem.starts_with(b"ch") {
            out.push('C');
            i += 2;
        } else if rem.starts_with(b"sh") {
            out.push('S');
            i += 2;
        } else if rem.starts_with(b"th") {
            out.push('s');
            i += 2;
        } else if rem.starts_with(b"wh") {
            out.push('w');
            i += 2;
        } else if rem.starts_with(b"gh") {
            i += 2;
        } else if rem.starts_with(b"kn") {
            out.push('n');
            i += 2;
        } else if rem.starts_with(b"wr") {
            out.push('l');
            i += 2;
        } else if rem.starts_with(b"ng") {
            out.push('n');
            i += 2;
        } else if rem.starts_with(b"ai")
            || rem.starts_with(b"ay")
            || rem.starts_with(b"ee")
            || rem.starts_with(b"ea")
        {
            out.push('i');
            i += 2;
        } else {
            let b = bytes[i];
            let next = bytes.get(i + 1).copied();
            match b {
                b'c' if matches!(next, Some(b'e' | b'i' | b'y')) => out.push('s'),
                b'c' => out.push('k'),
                b'x' => out.push_str("ks"),
                b'v' => out.push('w'),
                b'z' => out.push('s'),
                b'r' => out.push('l'),
                b'q' => out.push('k'),
                b'j' => out.push('z'),
                b'y' => out.push('i'),
                _ => out.push(b as char),
            }
            i += 1;
        }
    }
    collapse_repeats(&out)
}

fn en_phonetic_skeleton(s: &str) -> String {
    let joined: String = split_camel_and_words(s)
        .into_iter()
        .map(|part| en_word_phonetic_skeleton(&part))
        .collect();
    collapse_repeats(&joined)
}

fn py_syllable_to_skeleton(syl: &str) -> String {
    let bytes = syl.as_bytes();
    let mut out = String::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let rem = &bytes[i..];
        if rem.starts_with(b"zh") {
            out.push('z');
            i += 2;
        } else if rem.starts_with(b"ch") {
            out.push('C');
            i += 2;
        } else if rem.starts_with(b"sh") {
            out.push('S');
            i += 2;
        } else if rem.starts_with(b"ng") {
            out.push('n');
            i += 2;
        } else {
            match bytes[i] {
                b'q' => out.push('C'),
                b'x' => out.push('S'),
                b'j' => out.push('z'),
                b'c' => out.push('s'),
                b'r' => out.push('l'),
                b'y' => out.push('i'),
                other => out.push(other as char),
            }
            i += 1;
        }
    }
    collapse_repeats(&out)
}

fn consonants_only(s: &str) -> String {
    s.chars()
        .filter(|c| !matches!(c.to_ascii_lowercase(), 'a' | 'e' | 'i' | 'o' | 'u'))
        .collect()
}

/// Normalized orthographic + phonetic similarity for English/ASCII pairs.
pub fn en_similarity(wrong: &str, right: &str) -> f32 {
    let cw = compact_ascii(wrong);
    let cr = compact_ascii(right);
    if cw.is_empty() || cr.is_empty() {
        return 0.0;
    }
    let edit_sim = normalized_levenshtein(&cw, &cr);
    let phon_sim =
        normalized_levenshtein(&en_phonetic_skeleton(wrong), &en_phonetic_skeleton(right));
    edit_sim.max(phon_sim)
}

/// Approximate cross-script phonetic similarity between Chinese Pinyin and an English term.
pub fn cjk_en_similarity(cjk: &str, en: &str) -> f32 {
    let py_skel: String = cjk
        .chars()
        .filter(|&c| is_cjk(c))
        .filter_map(|c| char_pinyins(c)[0])
        .map(py_syllable_to_skeleton)
        .collect();
    let py_skel = collapse_repeats(&py_skel);
    let en_skel = en_phonetic_skeleton(en);
    if py_skel.is_empty() || en_skel.is_empty() {
        return 0.0;
    }
    let full = normalized_levenshtein(&py_skel, &en_skel);
    let py_cons = consonants_only(&py_skel);
    let en_cons = consonants_only(&en_skel);
    let cons = if !py_cons.is_empty() && !en_cons.is_empty() {
        normalized_levenshtein(&py_cons, &en_cons)
    } else {
        0.0
    };
    full.max(cons)
}

/// Phonetic & frequency gate for candidate `(wrong, right)` voice-edit pairs.
/// Assumes structural/shape checks in `edit_learning::keep_pair` have already passed.
pub fn passes_phonetic_and_frequency_gate(wrong: &str, right: &str) -> bool {
    let w_cjk = is_all_cjk(wrong);
    let r_cjk = is_all_cjk(right);
    let w_asc = is_ascii_term(wrong);
    let r_asc = is_ascii_term(right);

    if w_cjk && r_cjk {
        if is_high_freq_voice_wrong(wrong) {
            return false;
        }
        return cjk_diff_pinyin_similarity(wrong, right) >= MIN_CJK_PINYIN_SIMILARITY;
    }
    if w_asc && r_asc {
        return en_similarity(wrong, right) >= MIN_EN_SIMILARITY;
    }
    if w_cjk && r_asc {
        let w_len = wrong.chars().count();
        if !(2..=6).contains(&w_len) || is_high_freq_voice_wrong(wrong) {
            return false;
        }
        let r_letters = right.chars().filter(|c| c.is_ascii_alphanumeric()).count();
        if r_letters < w_len || r_letters > w_len * 5 + 3 {
            return false;
        }
        let sim = cjk_en_similarity(wrong, right);
        return sim >= MIN_CJK_EN_SIMILARITY || (is_proper_noun_or_tech_en(right) && sim >= 0.25);
    }
    if w_asc && r_cjk {
        let r_len = right.chars().count();
        if !(2..=4).contains(&r_len) || is_en_stop_word(wrong) {
            return false;
        }
        return cjk_en_similarity(right, wrong) >= MIN_CJK_EN_SIMILARITY;
    }

    // Mixed-script terms (e.g. "千问3 -> Qwen3" or "c加加 -> C++"): require
    // compact alphanumeric/phonetic overlap and no high-frequency CJK-only wrong.
    let w_cjk_part: String = wrong.chars().filter(|&c| is_cjk(c)).collect();
    let r_cjk_part: String = right.chars().filter(|&c| is_cjk(c)).collect();
    let w_asc_part = compact_ascii(wrong);
    let r_asc_part = compact_ascii(right);
    if !w_cjk_part.is_empty()
        && !r_cjk_part.is_empty()
        && w_cjk_part != r_cjk_part
        && cjk_diff_pinyin_similarity(&w_cjk_part, &r_cjk_part) >= MIN_CJK_PINYIN_SIMILARITY
    {
        return true;
    }
    if !w_asc_part.is_empty()
        && !r_asc_part.is_empty()
        && w_asc_part != r_asc_part
        && en_similarity(&w_asc_part, &r_asc_part) >= MIN_EN_SIMILARITY
    {
        return true;
    }
    if !w_cjk_part.is_empty() && !r_asc_part.is_empty() && r_cjk_part.is_empty() {
        return !is_high_freq_voice_wrong(&w_cjk_part)
            && cjk_en_similarity(&w_cjk_part, &r_asc_part) >= MIN_CJK_EN_SIMILARITY;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_table_covers_pinyin_and_weights() {
        assert_eq!(char_pinyins('科')[0], Some("ke"));
        assert_eq!(char_pinyins('非')[0], Some("fei"));
        assert_eq!(char_pinyins('飞')[0], Some("fei"));
        assert!(is_high_freq_voice_wrong("好了"));
        assert!(is_high_freq_voice_wrong("事情"));
        assert!(is_high_freq_voice_wrong("看到"));
        assert!(is_high_freq_habit_displaced("时间"));
        assert!(is_high_freq_habit_displaced("已经"));
        assert!(!is_high_freq_voice_wrong("科瑟"));
        assert!(!is_high_freq_voice_wrong("非书"));
        assert!(!is_high_freq_voice_wrong("布署"));
    }

    #[test]
    fn distinguishes_asr_misrecognitions_from_semantic_rewrites() {
        for (wrong, right) in [
            ("科瑟", "Cursor"),
            ("莱姆", "Rime"),
            ("查米", "ChimeIn"),
            ("菜明", "ChimeIn"),
            ("吃没", "ChimeIn"),
            ("奥卡", "Orca"),
            ("克劳德", "Claude"),
            ("吉特哈布", "GitHub"),
            ("耐布拉", "Nebula"),
            ("布署", "部署"),
            ("协成", "携程"),
            ("非书", "飞书"),
            ("知书", "知枢"),
            ("李亮亮", "黎亮亮"),
            ("视屏", "视频"),
            ("github", "GitHub"),
            ("kubernets", "Kubernetes"),
            ("Chaimy", "ChimeIn"),
            ("chaiming", "ChimeIn"),
            ("chime in", "ChimeIn"),
            ("open router", "OpenRouter"),
            ("sql light", "SQLite"),
        ] {
            assert!(
                passes_phonetic_and_frequency_gate(wrong, right),
                "expected genuine pair to pass: {wrong} -> {right}"
            );
        }

        for (wrong, right) in [
            ("滑", "删除"),
            ("滑动", "删除"),
            ("取消", "删除"),
            ("好的", "行吧"),
            ("可以", "不行"),
            ("问题", "方案"),
            ("代码", "文档"),
            ("开心", "难过"),
            ("好了", "Add a comment"),
            ("事情", "Ask anything"),
            ("看到", "Add a comment"),
            ("吗", "te"),
            ("i", "Ask"),
        ] {
            assert!(
                !passes_phonetic_and_frequency_gate(wrong, right),
                "expected junk/semantic pair to fail: {wrong} -> {right}"
            );
        }
    }
}
