use chimein_core::dictionary::{
    PersonalDictionary as Dict, RowStatus::*, DEVELOPER_TSV, MAX_ALIASES, MAX_CHARS, MAX_ENTRIES,
    MAX_FILE_BYTES,
};
use std::fs;

#[test]
fn legacy_restart_priority_and_atomic_failure() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dictionary.json");
    let legacy = r#"{"entries":[{"id":"old","preferred":"MyTool","aliases":["claudecode"]}]}"#;
    fs::write(&path, legacy).unwrap();
    let mut dict = Dict::load(&path).unwrap();
    assert!(!dict.developer_enabled);
    let mut next = dict.clone();
    next.developer_enabled = true;
    dict.commit(&path, next).unwrap();
    assert_eq!(dict.apply("claudecode rust"), "MyTool Rust");
    assert_eq!(Dict::load(&path).unwrap(), dict);
    let old = dict.clone();
    let preview = dict.preview(b"new term").unwrap();
    fs::write(&path, legacy).unwrap();
    assert!(dict.commit(&path, preview.merged).is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), legacy);
    fs::write(&path, "bad json").unwrap();
    assert!(dict.commit(&path, Dict::default()).is_err());
    assert_eq!(dict, old);
    assert_eq!(fs::read_to_string(path).unwrap(), "bad json");
}

#[test]
fn pack_and_import_use_same_original_spelling_rules() {
    let mut d = Dict::default();
    let p = d.preview(DEVELOPER_TSV.as_bytes()).unwrap();
    assert_eq!(p.count(New), 40);
    assert_eq!(
        p.merged
            .entries
            .iter()
            .map(|e| e.aliases.len())
            .sum::<usize>(),
        19
    );
    let raw="请用克劳德代码和claudecode看git hub与vsCode的rust api，别改Google Cloud Code、cloud code、capital、my_api。";
    let expected="请用Claude Code和Claude Code看GitHub与VS Code的Rust API，别改Google Cloud Code、cloud code、capital、my_api。";
    assert_eq!(d.apply(raw), raw);
    d.developer_enabled = true;
    assert_eq!(d.apply(raw), expected);
    assert_eq!(p.merged.apply(raw), expected);
    for e in &p.merged.entries {
        for form in e.aliases.iter().chain([&e.preferred]) {
            assert_eq!(d.apply(&form.to_lowercase()), e.preferred);
        }
    }
    d.upsert("mine".into(), "Custom".into(), vec!["Code".into()])
        .unwrap();
    assert_eq!(d.apply("ClaudeCode"), "Claude Code");
    d.developer_enabled = false;
    assert_eq!(d.apply("code rust"), "Custom rust");
}

#[test]
fn staged_import_is_repeatable_and_never_overwrites() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dictionary.json");
    let mut d = Dict::default();
    let input="\u{feff}preferred\taliases\r\nOne\tone1，one2\r\n\nTwo\nOne\nONE1\nOther\tone2\n\tbad\nX\tx1\tx2\nBad\ta,A\nClaude Code\tCloud Code";
    let p = d.preview(input.as_bytes()).unwrap();
    assert_eq!(
        [New, Duplicate, Conflict, Invalid].map(|s| p.count(s)),
        [2, 1, 2, 4]
    );
    drop(p);
    assert!(d.entries.is_empty() && !path.exists());
    d.commit(&path, d.preview(input.as_bytes()).unwrap().merged)
        .unwrap();
    let saved = Dict::load(&path).unwrap();
    assert_eq!(saved.apply("ONE1 one2 two"), "One One Two");
    assert_eq!(saved.preview(input.as_bytes()).unwrap().count(New), 0);
    assert!(d.preview(&[0xff]).is_err());
    assert!(d.preview(&vec![b'a'; MAX_FILE_BYTES + 1]).is_err());
    assert!(d.preview(b"\n").is_err());
    assert_eq!(
        d.preview("文".repeat(MAX_CHARS + 1).as_bytes())
            .unwrap()
            .count(Invalid),
        1
    );
    assert!(d
        .upsert(
            "limit".into(),
            "More".into(),
            (0..=MAX_ALIASES).map(|n| n.to_string()).collect()
        )
        .is_err());
    let too_many = (0..MAX_ENTRIES)
        .map(|n| format!("item{n}\n"))
        .collect::<String>();
    assert!(d.preview(too_many.as_bytes()).is_err());
    assert_eq!(saved, d);
}

#[test]
fn only_exact_loopback_hosts_bypass_remote_consent() {
    use chimein_core::connections::{
        ConnectionProfile, ConsentFeature, PrivacyConsent, ProviderKind,
    };
    for base_url in [
        "http://localhost.example/v1",
        "http://127.0.0.10/v1",
        "http://localhost@other.invalid/",
        "http://[::1].invalid",
    ] {
        let conn = ConnectionProfile {
            id: "id".into(),
            name: "name".into(),
            kind: ProviderKind::OpenAiCompatible,
            base_url: base_url.into(),
            model: "model".into(),
        };
        assert!(!PrivacyConsent::default().is_authorized(ConsentFeature::Translate, &conn));
    }
}
