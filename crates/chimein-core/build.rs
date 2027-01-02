use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    fs::{self, File},
    io::{BufRead, BufReader, BufWriter, Write},
    path::PathBuf,
};

const MIN_MULTI_CHAR_WORD_WEIGHT: u32 = 400;

fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF)
}

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let dict_path = manifest_dir.join("../chimein-rime/data/pinyin_simp.dict.yaml");
    println!("cargo:rerun-if-changed={}", dict_path.display());

    let file = File::open(&dict_path).unwrap_or_else(|err| {
        panic!("failed to open {}: {err}", dict_path.display());
    });
    let reader = BufReader::new(file);

    // Per-char: syllable -> max weight
    let mut char_readings: BTreeMap<u32, BTreeMap<String, u32>> = BTreeMap::new();
    // Multi-char CJK words above MIN_MULTI_CHAR_WORD_WEIGHT: word -> max weight
    let mut word_weights: BTreeMap<String, u32> = BTreeMap::new();

    let mut in_body = false;
    for line in reader.lines() {
        let line = line.expect("read pinyin_simp.dict.yaml line");
        let trimmed = line.trim();
        if !in_body {
            if trimmed == "..." {
                in_body = true;
            }
            continue;
        }
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = line.split('\t');
        let Some(word) = parts.next() else {
            continue;
        };
        let Some(pinyin) = parts.next() else {
            continue;
        };
        let weight: u32 = parts
            .next()
            .and_then(|raw| raw.trim().parse().ok())
            .unwrap_or(0);

        let mut chars = word.chars();
        let Some(first) = chars.next() else {
            continue;
        };
        if chars.next().is_none() {
            if is_cjk(first) {
                let syl = pinyin.trim();
                if !syl.is_empty() && syl.bytes().all(|b| b.is_ascii_lowercase()) {
                    let entry = char_readings
                        .entry(first as u32)
                        .or_default()
                        .entry(syl.to_owned())
                        .or_insert(0);
                    if weight > *entry {
                        *entry = weight;
                    }
                }
            }
        } else if weight >= MIN_MULTI_CHAR_WORD_WEIGHT && word.chars().all(is_cjk) {
            let entry = word_weights.entry(word.to_owned()).or_insert(0);
            if weight > *entry {
                *entry = weight;
            }
        }
    }

    let mut syllables_set: BTreeSet<String> = BTreeSet::new();
    let mut resolved_chars: Vec<(u32, String, Option<String>)> =
        Vec::with_capacity(char_readings.len());
    for (cp, map) in char_readings {
        let mut pairs: Vec<(String, u32)> = map.into_iter().collect();
        // Highest weight first; deterministic tie-break by syllable name.
        pairs.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let primary = pairs[0].0.clone();
        let secondary = pairs.get(1).map(|(s, _)| s.clone());
        syllables_set.insert(primary.clone());
        if let Some(sec) = &secondary {
            syllables_set.insert(sec.clone());
        }
        resolved_chars.push((cp, primary, secondary));
    }

    let syllables: Vec<String> = syllables_set.into_iter().collect();
    let syl_index: BTreeMap<&str, u16> = syllables
        .iter()
        .enumerate()
        .map(|(i, s)| {
            (
                s.as_str(),
                u16::try_from(i).expect("syllable index fits u16"),
            )
        })
        .collect();

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    fs::create_dir_all(&out_dir).expect("create OUT_DIR");
    let out_path = out_dir.join("pinyin_table.rs");
    let mut out = BufWriter::new(File::create(&out_path).expect("create pinyin_table.rs"));

    writeln!(out, "pub(crate) const SYLLABLES: &[&str] = &[").unwrap();
    for syl in &syllables {
        writeln!(out, "    {syl:?},").unwrap();
    }
    writeln!(out, "];\n").unwrap();

    writeln!(out, "pub(crate) const CHAR_PINYIN: &[(u32, u16, u16)] = &[").unwrap();
    for (cp, primary, secondary) in &resolved_chars {
        let p_idx = syl_index[primary.as_str()];
        let s_idx = secondary
            .as_deref()
            .map(|s| syl_index[s])
            .unwrap_or(u16::MAX);
        writeln!(out, "    (0x{cp:04X}, {p_idx}, {s_idx}),").unwrap();
    }
    writeln!(out, "];\n").unwrap();

    writeln!(out, "pub(crate) const WORD_WEIGHTS: &[(&str, u32)] = &[").unwrap();
    for (word, weight) in &word_weights {
        writeln!(out, "    ({word:?}, {weight}),").unwrap();
    }
    writeln!(out, "];").unwrap();
    out.flush().unwrap();
}
