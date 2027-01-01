use chimein_core::{
    dictionary::PersonalDictionary,
    typing::{
        CandidateSource, KeyInput, PersonalDictionaryTypingEngine, TypingEngine, TypingMode,
        TypingOutcome, UserDictionaryConfig,
    },
};
use chimein_rime::{librime_version, resolve_shared_data_dir, RimeTypingEngine};
use std::fs;
use tempfile::TempDir;

fn type_ascii(engine: &mut impl TypingEngine, text: &str) -> TypingOutcome {
    let mut last = TypingOutcome::PassThrough;
    for ch in text.chars() {
        last = engine.process_key(KeyInput::from_char(ch));
    }
    last
}

fn current_rss_mib() -> f64 {
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut usage) };
    assert_eq!(rc, 0, "getrusage failed");
    #[cfg(target_os = "macos")]
    let bytes = usage.ru_maxrss as f64; // macOS reports bytes
    #[cfg(not(target_os = "macos"))]
    let bytes = (usage.ru_maxrss as f64) * 1024.0; // Linux reports KiB
    bytes / (1024.0 * 1024.0)
}

#[test]
fn librime_decodes_real_pinyin_pages_selects_and_toggles_english() {
    let tmp = TempDir::new().unwrap();
    let shared_dir = resolve_shared_data_dir(None).expect("resolve shared Rime data dir");
    let config = UserDictionaryConfig::for_app_data_dir(shared_dir, tmp.path());
    let mut engine = RimeTypingEngine::new(config).expect("init RimeTypingEngine");
    let version = librime_version().expect("librime version");
    assert!(
        version.starts_with("1."),
        "unexpected librime version: {version}"
    );
    assert_eq!(engine.active_schema_id().as_deref(), Some("chimein_pinyin"));

    // 1. Real Pinyin inputs -> expected top simplified Chinese candidates.
    for (pinyin, expected) in [
        ("nihao", "你好"),
        ("zhongwen", "中文"),
        ("ceshi", "测试"),
        ("jintian", "今天"),
    ] {
        let outcome = type_ascii(&mut engine, pinyin);
        let state = match outcome {
            TypingOutcome::Composing(s) => s,
            other => panic!("expected Composing for `{pinyin}`, got {other:?}"),
        };
        assert_eq!(state.raw_input, pinyin);
        assert!(!state.preedit.is_empty());
        assert!(!state.candidates.is_empty());
        assert_eq!(
            state.candidates[0].text, expected,
            "unexpected top candidate for `{pinyin}`: {:?}",
            state.candidates
        );
        assert_eq!(state.candidates[0].source, CandidateSource::Engine);
        eprintln!(
            "[rime] {pinyin} -> preedit={:?} top={:?}",
            state.preedit,
            state
                .candidates
                .iter()
                .take(5)
                .map(|c| c.text.as_str())
                .collect::<Vec<_>>()
        );

        // Space commits top candidate.
        assert_eq!(
            engine.process_key(KeyInput::Space),
            TypingOutcome::Commit {
                text: expected.to_owned(),
                next: None,
            }
        );
    }

    // 2. Pagination (PageDown / PageUp) and candidate selection on page 2.
    let page0 = match type_ascii(&mut engine, "shi") {
        TypingOutcome::Composing(s) => s,
        other => panic!("expected Composing for `shi`, got {other:?}"),
    };
    assert_eq!(page0.page_no, 0);
    assert!(page0.has_more, "expected multiple pages for `shi`");

    let page1 = match engine.process_key(KeyInput::PageDown) {
        TypingOutcome::Composing(s) => s,
        other => panic!("expected page 1 Composing, got {other:?}"),
    };
    assert_eq!(page1.page_no, 1);
    assert!(!page1.candidates.is_empty());
    assert_ne!(page1.candidates[0].text, page0.candidates[0].text);
    let chosen_on_page1 = page1.candidates[1].text.clone();

    // Navigate back to page 0 then forward to page 1 again to verify PageUp.
    let back0 = match engine.process_key(KeyInput::PageUp) {
        TypingOutcome::Composing(s) => s,
        other => panic!("expected page 0 Composing after PageUp, got {other:?}"),
    };
    assert_eq!(back0.page_no, 0);
    assert_eq!(back0.candidates[0].text, page0.candidates[0].text);

    assert!(matches!(
        engine.process_key(KeyInput::PageDown),
        TypingOutcome::Composing(s) if s.page_no == 1
    ));
    assert_eq!(
        engine.select_candidate(1),
        TypingOutcome::Commit {
            text: chosen_on_page1,
            next: None,
        }
    );

    // 3. Escape cancels active composition cleanly.
    assert!(matches!(
        type_ascii(&mut engine, "nihao"),
        TypingOutcome::Composing(_)
    ));
    assert_eq!(
        engine.process_key(KeyInput::Escape),
        TypingOutcome::Cancelled
    );
    assert_eq!(engine.commit_raw(), None);

    // 4. Enter commits raw Pinyin ASCII text.
    assert!(matches!(
        type_ascii(&mut engine, "chimein"),
        TypingOutcome::Composing(_)
    ));
    assert_eq!(
        engine.process_key(KeyInput::Enter),
        TypingOutcome::Commit {
            text: "chimein".to_owned(),
            next: None,
        }
    );

    // 5. Shift mid-composition commits raw ASCII and switches to English mode.
    assert_eq!(engine.mode(), TypingMode::Chinese);
    assert!(matches!(
        type_ascii(&mut engine, "rust"),
        TypingOutcome::Composing(_)
    ));
    assert_eq!(
        engine.process_key(KeyInput::Shift),
        TypingOutcome::Commit {
            text: "rust".to_owned(),
            next: None,
        }
    );
    assert_eq!(engine.mode(), TypingMode::English);
    assert_eq!(
        engine.process_key(KeyInput::Char('n')),
        TypingOutcome::PassThrough
    );
    assert_eq!(
        engine.process_key(KeyInput::Space),
        TypingOutcome::PassThrough
    );
    assert_eq!(
        engine.process_key(KeyInput::Shift),
        TypingOutcome::PassThrough
    );
    assert_eq!(engine.mode(), TypingMode::Chinese);

    // 6. Backspace trims composition and cancels cleanly on last character.
    assert!(matches!(
        type_ascii(&mut engine, "ni"),
        TypingOutcome::Composing(s) if s.raw_input == "ni"
    ));
    assert!(matches!(
        engine.process_key(KeyInput::Backspace),
        TypingOutcome::Composing(s) if s.raw_input == "n"
    ));
    assert_eq!(
        engine.process_key(KeyInput::Backspace),
        TypingOutcome::Cancelled
    );

    // 7. Full multi-word sentence Pinyin decoding.
    for (pinyin, expected_prefix) in [("nihaoshijie", "你好"), ("zhongwenshurufa", "中文")] {
        let state = match type_ascii(&mut engine, pinyin) {
            TypingOutcome::Composing(s) => s,
            other => panic!("expected Composing for `{pinyin}`, got {other:?}"),
        };
        assert!(
            state.candidates[0].text.starts_with(expected_prefix),
            "expected `{pinyin}` top candidate to start with `{expected_prefix}`, got {:?}",
            state.candidates
        );
        eprintln!(
            "[rime] sentence {pinyin} -> preedit={:?} top={:?}",
            state.preedit,
            state
                .candidates
                .iter()
                .take(3)
                .map(|c| c.text.as_str())
                .collect::<Vec<_>>()
        );
        engine.reset();
    }

    // 8. Measure peak RSS memory footprint (well within macOS/iOS budgets).
    let rss_mib = current_rss_mib();
    eprintln!("[rime] peak RSS after real Pinyin session: {rss_mib:.2} MiB");
    assert!(
        rss_mib < 150.0,
        "unexpectedly high RSS for librime + pinyin_simp: {rss_mib:.2} MiB"
    );
}

#[test]
fn librime_personal_dictionary_fusion_and_local_user_override() {
    let tmp = TempDir::new().unwrap();
    let shared_dir = resolve_shared_data_dir(None).expect("resolve shared Rime data dir");
    let config = UserDictionaryConfig::for_app_data_dir(shared_dir.clone(), tmp.path());
    fs::create_dir_all(&config.user_data_dir).unwrap();

    // Add a strictly local user Rime dictionary override under user_data_dir.
    fs::write(
        config.user_data_dir.join("user_custom.dict.yaml"),
        "---\nname: user_custom\nversion: \"0.1\"\nsort: by_weight\n...\n赛博铁头\tsai bo tie tou\t50000\n",
    )
    .unwrap();
    fs::write(
        config.user_data_dir.join("chimein_pinyin.custom.yaml"),
        "patch:\n  \"translator/dictionary\": user_custom\n",
    )
    .unwrap();
    assert!(config.has_user_overrides());

    // First verify user Rime dictionary override works strictly from local disk.
    {
        let mut engine = RimeTypingEngine::new(config.clone()).expect("init with user override");
        let state = match type_ascii(&mut engine, "saibotietou") {
            TypingOutcome::Composing(s) => s,
            other => panic!("expected Composing for custom user term, got {other:?}"),
        };
        assert_eq!(state.candidates[0].text, "赛博铁头");
        assert_eq!(
            engine.process_key(KeyInput::Space),
            TypingOutcome::Commit {
                text: "赛博铁头".to_owned(),
                next: None,
            }
        );
    }

    // Update local user dictionary on the SAME user_data_dir and verify redeployment picks it up.
    fs::write(
        config.user_data_dir.join("user_custom.dict.yaml"),
        "---\nname: user_custom\nversion: \"0.1\"\nsort: by_weight\n...\n赛博铁头\tsai bo tie tou\t50000\n星际飞船\txing ji fei chuan\t60000\n",
    )
    .unwrap();
    {
        let mut engine =
            RimeTypingEngine::new(config.clone()).expect("redeploy updated user override");
        let state = match type_ascii(&mut engine, "xingjifeichuan") {
            TypingOutcome::Composing(s) => s,
            other => panic!("expected Composing for updated user term, got {other:?}"),
        };
        assert_eq!(state.candidates[0].text, "星际飞船");
    }

    // Now test PersonalDictionary fusion on top of default Apache-2.0 pinyin_simp.
    let tmp2 = TempDir::new().unwrap();
    let default_cfg = UserDictionaryConfig::for_app_data_dir(shared_dir, tmp2.path());
    let rime = RimeTypingEngine::new(default_cfg).expect("init default RimeTypingEngine");

    let mut dict = PersonalDictionary::default();
    dict.upsert(
        "chimein".into(),
        "ChimeIn".into(),
        vec!["chimein".into(), "你好".into()],
    )
    .unwrap();
    dict.upsert("nebula".into(), "NebulaGraph".into(), vec!["nebula".into()])
        .unwrap();

    let mut fused = PersonalDictionaryTypingEngine::new(rime, dict);

    // Alias hit via real librime candidate ("nihao" -> engine returns "你好" -> PersonalDictionary boosts "ChimeIn").
    let state = match type_ascii(&mut fused, "nihao") {
        TypingOutcome::Composing(s) => s,
        other => panic!("expected Composing for `nihao`, got {other:?}"),
    };
    assert_eq!(state.candidates[0].text, "ChimeIn");
    assert_eq!(
        state.candidates[0].source,
        CandidateSource::PersonalDictionary
    );
    assert_eq!(state.candidates[1].text, "你好");
    assert_eq!(state.candidates[1].source, CandidateSource::Engine);

    // Digit(2) selects real engine candidate "你好" despite personal candidate at index 0.
    assert_eq!(
        fused.process_key(KeyInput::Digit(2)),
        TypingOutcome::Commit {
            text: "你好".to_owned(),
            next: None,
        }
    );

    // Direct ASCII match ("nebula") boosts "NebulaGraph" at index 0; Space commits it.
    let neb = match type_ascii(&mut fused, "nebula") {
        TypingOutcome::Composing(s) => s,
        other => panic!("expected Composing for `nebula`, got {other:?}"),
    };
    assert_eq!(neb.candidates[0].text, "NebulaGraph");
    assert_eq!(
        neb.candidates[0].source,
        CandidateSource::PersonalDictionary
    );
    assert_eq!(
        fused.process_key(KeyInput::Space),
        TypingOutcome::Commit {
            text: "NebulaGraph".to_owned(),
            next: None,
        }
    );
}
