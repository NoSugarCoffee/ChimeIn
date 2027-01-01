use chimein_core::{
    dictionary::PersonalDictionary,
    rime_dict::{collect_import_files, PinyinDictionaryStatus},
    typing::{
        CandidateSource, KeyInput, PersonalDictionaryTypingEngine, TypingEngine, TypingOutcome,
        UserDictionaryConfig,
    },
};
use chimein_rime::{
    current_status, import_user_dictionary, open_typing_engine, resolve_shared_data_dir,
    restore_bundled_dictionary, RimeTypingEngine,
};
use std::fs;
use tempfile::TempDir;

fn type_ascii(engine: &mut impl TypingEngine, text: &str) -> TypingOutcome {
    let mut last = TypingOutcome::PassThrough;
    for ch in text.chars() {
        last = engine.process_key(KeyInput::from_char(ch));
    }
    last
}

fn custom_dict() -> &'static str {
    "---\nname: user_custom\nversion: \"0.1\"\nsort: by_weight\n...\n你好\tni hao\t1000\n拟好\tni hao\t900\n赛博铁头\tsai bo tie tou\t50000\n"
}

fn bundled_bytes(shared: &std::path::Path) -> Vec<u8> {
    fs::read(shared.join("pinyin_simp.dict.yaml")).unwrap()
}

#[test]
fn import_custom_dict_deploys_without_overwriting_bundled_apache_dict() {
    let tmp = TempDir::new().unwrap();
    let shared = resolve_shared_data_dir(None).unwrap();
    let before = bundled_bytes(&shared);
    let config = UserDictionaryConfig::for_app_data_dir(shared.clone(), tmp.path());

    let source = tmp.path().join("user_custom.dict.yaml");
    fs::write(&source, custom_dict()).unwrap();
    let status = import_user_dictionary(&config, &source).expect("import custom dict");
    assert_eq!(
        status,
        PinyinDictionaryStatus::Custom {
            display_name: "user_custom".into()
        }
    );
    assert!(config.import_dir().join("user_custom.dict.yaml").is_file());
    assert_eq!(bundled_bytes(&shared), before);

    let opened = open_typing_engine(config).unwrap();
    assert!(opened.fallback.is_none());
    let mut engine = opened.engine;
    let state = match type_ascii(&mut engine, "saibotietou") {
        TypingOutcome::Composing(s) => s,
        other => panic!("expected custom term composition, got {other:?}"),
    };
    assert_eq!(state.candidates[0].text, "赛博铁头");
}

#[test]
fn corrupt_import_is_rejected_and_bundled_dictionary_still_decodes() {
    let tmp = TempDir::new().unwrap();
    let shared = resolve_shared_data_dir(None).unwrap();
    let config = UserDictionaryConfig::for_app_data_dir(shared, tmp.path());
    let source = tmp.path().join("broken.dict.yaml");
    fs::write(&source, ":::: not a rime dictionary ::::\n").unwrap();

    let err = import_user_dictionary(&config, &source).unwrap_err();
    let text = err.to_string();
    assert!(
        text.contains("无法")
            || text.contains("could not")
            || text.contains("failed")
            || text.contains("Dictionary"),
        "unexpected error: {text}"
    );
    assert_eq!(current_status(&config), PinyinDictionaryStatus::Bundled);
    assert!(!config.has_imported_dictionary());

    let mut engine = RimeTypingEngine::new(config).unwrap();
    let state = match type_ascii(&mut engine, "nihao") {
        TypingOutcome::Composing(s) => s,
        other => panic!("bundled dictionary should still decode, got {other:?}"),
    };
    assert_eq!(state.candidates[0].text, "你好");
}

#[test]
fn path_traversal_and_symlink_escape_are_rejected() {
    let tmp = TempDir::new().unwrap();
    let shared = resolve_shared_data_dir(None).unwrap();
    let config = UserDictionaryConfig::for_app_data_dir(shared, tmp.path());

    let outside = tmp.path().join("outside.dict.yaml");
    fs::write(&outside, custom_dict()).unwrap();
    let sneaky = tmp.path().join("pack").join("..").join("outside.dict.yaml");
    fs::create_dir_all(tmp.path().join("pack")).unwrap();
    assert!(collect_import_files(&sneaky).is_err());
    assert!(import_user_dictionary(&config, &sneaky).is_err());

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let dir = tmp.path().join("linked");
        fs::create_dir(&dir).unwrap();
        symlink(&outside, dir.join("escape.dict.yaml")).unwrap();
        assert!(collect_import_files(&dir).is_err());
        assert!(import_user_dictionary(&config, &dir).is_err());
    }

    assert_eq!(current_status(&config), PinyinDictionaryStatus::Bundled);
}

#[test]
fn restore_default_clears_import_and_returns_to_bundled_dictionary() {
    let tmp = TempDir::new().unwrap();
    let shared = resolve_shared_data_dir(None).unwrap();
    let before = bundled_bytes(&shared);
    let config = UserDictionaryConfig::for_app_data_dir(shared.clone(), tmp.path());
    let source = tmp.path().join("user_custom.dict.yaml");
    fs::write(&source, custom_dict()).unwrap();
    import_user_dictionary(&config, &source).unwrap();

    let status = restore_bundled_dictionary(&config).unwrap();
    assert_eq!(status, PinyinDictionaryStatus::Bundled);
    assert!(!config.import_dir().exists());
    assert_eq!(bundled_bytes(&shared), before);

    let opened = open_typing_engine(config).unwrap();
    assert!(opened.fallback.is_none());
    let mut engine = opened.engine;
    let state = match type_ascii(&mut engine, "nihao") {
        TypingOutcome::Composing(s) => s,
        other => panic!("expected bundled decode after restore, got {other:?}"),
    };
    assert_eq!(state.candidates[0].text, "你好");
}

#[test]
fn imported_dictionary_coexists_with_personal_dictionary_fusion() {
    let tmp = TempDir::new().unwrap();
    let shared = resolve_shared_data_dir(None).unwrap();
    let config = UserDictionaryConfig::for_app_data_dir(shared, tmp.path());
    let source = tmp.path().join("user_custom.dict.yaml");
    fs::write(&source, custom_dict()).unwrap();
    import_user_dictionary(&config, &source).unwrap();

    let opened = open_typing_engine(config).unwrap();
    assert!(opened.fallback.is_none());
    let mut dict = PersonalDictionary::default();
    dict.upsert(
        "chimein".into(),
        "ChimeIn".into(),
        vec!["chimein".into(), "你好".into()],
    )
    .unwrap();
    let mut fused = PersonalDictionaryTypingEngine::new(opened.engine, dict);

    let custom = match type_ascii(&mut fused, "saibotietou") {
        TypingOutcome::Composing(s) => s,
        other => panic!("expected imported custom term, got {other:?}"),
    };
    assert_eq!(custom.candidates[0].text, "赛博铁头");
    fused.reset();

    let fused_page = match type_ascii(&mut fused, "nihao") {
        TypingOutcome::Composing(s) => s,
        other => panic!("expected fused nihao page, got {other:?}"),
    };
    assert_eq!(fused_page.candidates[0].text, "ChimeIn");
    assert_eq!(
        fused_page.candidates[0].source,
        CandidateSource::PersonalDictionary
    );
    assert_eq!(fused_page.candidates[1].text, "你好");
}

#[test]
fn damaged_active_import_falls_back_to_bundled_dictionary() {
    let tmp = TempDir::new().unwrap();
    let shared = resolve_shared_data_dir(None).unwrap();
    let config = UserDictionaryConfig::for_app_data_dir(shared, tmp.path());
    let source = tmp.path().join("user_custom.dict.yaml");
    fs::write(&source, custom_dict()).unwrap();
    import_user_dictionary(&config, &source).unwrap();

    fs::write(
        config.import_dir().join("user_custom.dict.yaml"),
        ":::: damaged after import ::::\n",
    )
    .unwrap();
    fs::write(
        config.user_data_dir.join("user_custom.dict.yaml"),
        ":::: damaged after import ::::\n",
    )
    .unwrap();

    let opened = open_typing_engine(config.clone()).unwrap();
    assert!(
        opened.fallback.is_some(),
        "damaged import must fall back with a readable reason"
    );
    assert_eq!(current_status(&config), PinyinDictionaryStatus::Bundled);
    let mut engine = opened.engine;
    let state = match type_ascii(&mut engine, "nihao") {
        TypingOutcome::Composing(s) => s,
        other => panic!("fallback should keep IME usable, got {other:?}"),
    };
    assert_eq!(state.candidates[0].text, "你好");
}

fn user_schema() -> String {
    fs::read_to_string(
        resolve_shared_data_dir(None)
            .unwrap()
            .join("chimein_pinyin.schema.yaml"),
    )
    .unwrap()
    .replace("schema_id: chimein_pinyin", "schema_id: user_pinyin")
}

#[test]
fn import_schema_file_deploys_and_types() {
    let tmp = TempDir::new().unwrap();
    let shared = resolve_shared_data_dir(None).unwrap();
    let config = UserDictionaryConfig::for_app_data_dir(shared, tmp.path());
    let source = tmp.path().join("user_pinyin.schema.yaml");
    fs::write(&source, user_schema()).unwrap();

    let status = import_user_dictionary(&config, &source).expect("import schema");
    assert!(matches!(status, PinyinDictionaryStatus::Custom { .. }));
    let opened = open_typing_engine(config).unwrap();
    assert!(opened.fallback.is_none());
    let mut engine = opened.engine;
    let state = match type_ascii(&mut engine, "nihao") {
        TypingOutcome::Composing(s) => s,
        other => panic!("schema import should decode nihao, got {other:?}"),
    };
    assert_eq!(state.candidates[0].text, "你好");
}

#[test]
fn import_directory_deploys_and_types_custom_term() {
    let tmp = TempDir::new().unwrap();
    let shared = resolve_shared_data_dir(None).unwrap();
    let config = UserDictionaryConfig::for_app_data_dir(shared, tmp.path());
    let dir = tmp.path().join("pack");
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("user_custom.dict.yaml"), custom_dict()).unwrap();

    let status = import_user_dictionary(&config, &dir).expect("import directory");
    assert_eq!(
        status,
        PinyinDictionaryStatus::Custom {
            display_name: "user_custom".into()
        }
    );
    let opened = open_typing_engine(config).unwrap();
    assert!(opened.fallback.is_none());
    let mut engine = opened.engine;
    let state = match type_ascii(&mut engine, "saibotietou") {
        TypingOutcome::Composing(s) => s,
        other => panic!("directory import should type custom term, got {other:?}"),
    };
    assert_eq!(state.candidates[0].text, "赛博铁头");
}

fn replacement_dict() -> &'static str {
    "---\nname: user_replacement\nversion: \"0.1\"\nsort: by_weight\n...\n你好\tni hao\t1000\n替换词\tti huan ci\t50000\n"
}

#[test]
fn corrupt_replacement_keeps_the_active_custom_dictionary() {
    let tmp = TempDir::new().unwrap();
    let shared = resolve_shared_data_dir(None).unwrap();
    let config = UserDictionaryConfig::for_app_data_dir(shared, tmp.path());
    let source = tmp.path().join("user_custom.dict.yaml");
    fs::write(&source, custom_dict()).unwrap();
    import_user_dictionary(&config, &source).unwrap();

    let broken = tmp.path().join("broken.dict.yaml");
    fs::write(&broken, ":::: not a rime dictionary ::::\n").unwrap();
    assert!(import_user_dictionary(&config, &broken).is_err());
    assert_eq!(
        current_status(&config),
        PinyinDictionaryStatus::Custom {
            display_name: "user_custom".into()
        }
    );
}

#[cfg(unix)]
#[test]
fn failed_replacement_keeps_the_active_custom_dictionary() {
    let tmp = TempDir::new().unwrap();
    let shared = resolve_shared_data_dir(None).unwrap();
    let config = UserDictionaryConfig::for_app_data_dir(shared, tmp.path());
    let source = tmp.path().join("user_custom.dict.yaml");
    fs::write(&source, custom_dict()).unwrap();
    import_user_dictionary(&config, &source).unwrap();

    let prior_manifest = fs::read(config.import_dir().join("import.json")).unwrap();
    let prior_overlay = fs::read(config.import_dir().join("user_custom.dict.yaml")).unwrap();
    let prior_deployed = fs::read(config.user_data_dir.join("user_custom.dict.yaml")).unwrap();

    // Probe copies into a temporary directory, so a symlink at the live overlay
    // destination fails only after activation starts and must roll the previous
    // import back. A directory would also fail activation, but rollback cannot
    // remove a non-file overlay path.
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let outside = tmp.path().join("outside-target");
        fs::write(&outside, "keep\n").unwrap();
        symlink(
            &outside,
            config.user_data_dir.join("user_replacement.dict.yaml"),
        )
        .unwrap();
    }
    let replacement = tmp.path().join("user_replacement.dict.yaml");
    fs::write(&replacement, replacement_dict()).unwrap();
    assert!(import_user_dictionary(&config, &replacement).is_err());

    assert_eq!(
        current_status(&config),
        PinyinDictionaryStatus::Custom {
            display_name: "user_custom".into()
        }
    );
    assert_eq!(
        fs::read(config.import_dir().join("import.json")).unwrap(),
        prior_manifest
    );
    assert_eq!(
        fs::read(config.import_dir().join("user_custom.dict.yaml")).unwrap(),
        prior_overlay
    );
    assert_eq!(
        fs::read(config.user_data_dir.join("user_custom.dict.yaml")).unwrap(),
        prior_deployed
    );
    assert!(!config
        .import_dir()
        .join("user_replacement.dict.yaml")
        .exists());

    let opened = open_typing_engine(config).unwrap();
    assert!(opened.fallback.is_none());
    let mut engine = opened.engine;
    let state = match type_ascii(&mut engine, "saibotietou") {
        TypingOutcome::Composing(s) => s,
        other => panic!("previous custom dictionary should stay active, got {other:?}"),
    };
    assert_eq!(state.candidates[0].text, "赛博铁头");
}

#[cfg(unix)]
#[test]
fn failed_activation_restores_a_preserved_user_file() {
    use std::os::unix::fs::symlink;

    let tmp = TempDir::new().unwrap();
    let shared = resolve_shared_data_dir(None).unwrap();
    let config = UserDictionaryConfig::for_app_data_dir(shared, tmp.path());
    fs::create_dir_all(&config.user_data_dir).unwrap();
    let original = "---\nname: kept\n...\n保留\tbao liu\n";
    fs::write(config.user_data_dir.join("a.dict.yaml"), original).unwrap();
    let outside = tmp.path().join("outside-z");
    fs::write(&outside, "keep\n").unwrap();
    symlink(&outside, config.user_data_dir.join("z.dict.yaml")).unwrap();

    let pack = tmp.path().join("pack");
    fs::create_dir(&pack).unwrap();
    fs::write(
        pack.join("a.dict.yaml"),
        "---\nname: a\nversion: \"0.1\"\nsort: by_weight\n...\n你好\tni hao\t1000\n",
    )
    .unwrap();
    fs::write(
        pack.join("z.dict.yaml"),
        "---\nname: z\nversion: \"0.1\"\nsort: by_weight\n...\n词\tci\t1\n",
    )
    .unwrap();

    assert!(import_user_dictionary(&config, &pack).is_err());
    assert_eq!(
        fs::read_to_string(config.user_data_dir.join("a.dict.yaml")).unwrap(),
        original
    );
    assert!(!config
        .user_data_dir
        .join(".import-preserved")
        .join("a.dict.yaml")
        .exists());
    assert_eq!(current_status(&config), PinyinDictionaryStatus::Bundled);
}

#[test]
fn restore_returns_a_preexisting_user_rime_file() {
    let tmp = TempDir::new().unwrap();
    let shared = resolve_shared_data_dir(None).unwrap();
    let config = UserDictionaryConfig::for_app_data_dir(shared, tmp.path());
    fs::create_dir_all(&config.user_data_dir).unwrap();
    let preexisting = config.user_data_dir.join("user_custom.dict.yaml");
    fs::write(&preexisting, "---\nname: kept\n...\n保留\tbao liu\n").unwrap();

    let source = tmp.path().join("user_custom.dict.yaml");
    fs::write(&source, custom_dict()).unwrap();
    import_user_dictionary(&config, &source).unwrap();
    restore_bundled_dictionary(&config).unwrap();

    assert_eq!(
        fs::read_to_string(&preexisting).unwrap(),
        "---\nname: kept\n...\n保留\tbao liu\n"
    );
}

#[test]
fn corrupt_manifest_falls_back_and_clears_overlay_files() {
    let tmp = TempDir::new().unwrap();
    let shared = resolve_shared_data_dir(None).unwrap();
    let config = UserDictionaryConfig::for_app_data_dir(shared, tmp.path());
    let source = tmp.path().join("user_custom.dict.yaml");
    fs::write(&source, custom_dict()).unwrap();
    import_user_dictionary(&config, &source).unwrap();
    fs::write(config.import_dir().join("import.json"), "{not json").unwrap();

    let opened = open_typing_engine(config.clone()).unwrap();
    assert!(opened.fallback.is_some());
    assert_eq!(current_status(&config), PinyinDictionaryStatus::Bundled);
    assert!(!config.user_data_dir.join("user_custom.dict.yaml").exists());
    let mut engine = opened.engine;
    let state = match type_ascii(&mut engine, "nihao") {
        TypingOutcome::Composing(s) => s,
        other => panic!("corrupt manifest should fall back, got {other:?}"),
    };
    assert_eq!(state.candidates[0].text, "你好");
}

#[cfg(unix)]
#[test]
fn symlinked_managed_overlay_falls_back_to_bundled_dictionary() {
    use std::os::unix::fs::symlink;

    let tmp = TempDir::new().unwrap();
    let shared = resolve_shared_data_dir(None).unwrap();
    let config = UserDictionaryConfig::for_app_data_dir(shared, tmp.path());
    let source = tmp.path().join("user_custom.dict.yaml");
    fs::write(&source, custom_dict()).unwrap();
    import_user_dictionary(&config, &source).unwrap();

    let outside = tmp.path().join("outside-overlay");
    fs::write(&outside, "keep-outside\n").unwrap();
    let deployed = config.user_data_dir.join("user_custom.dict.yaml");
    fs::remove_file(&deployed).unwrap();
    symlink(&outside, &deployed).unwrap();

    let opened = open_typing_engine(config.clone()).unwrap();
    assert!(opened.fallback.is_some());
    assert_eq!(current_status(&config), PinyinDictionaryStatus::Bundled);
    assert_eq!(fs::read_to_string(&outside).unwrap(), "keep-outside\n");
    assert!(fs::symlink_metadata(&deployed).is_err());
    let mut engine = opened.engine;
    let state = match type_ascii(&mut engine, "nihao") {
        TypingOutcome::Composing(s) => s,
        other => panic!("symlink overlay fallback should keep IME usable, got {other:?}"),
    };
    assert_eq!(state.candidates[0].text, "你好");
}

#[cfg(unix)]
#[test]
fn rollback_does_not_follow_a_symlinked_overlay_parent() {
    use std::os::unix::fs::symlink;

    let tmp = TempDir::new().unwrap();
    let shared = resolve_shared_data_dir(None).unwrap();
    let config = UserDictionaryConfig::for_app_data_dir(shared, tmp.path());
    let source = tmp.path().join("user_custom.dict.yaml");
    fs::write(&source, custom_dict()).unwrap();
    import_user_dictionary(&config, &source).unwrap();

    let nested_dict =
        "---\nname: nested_payload\nversion: \"0.1\"\nsort: by_weight\n...\n你好\tni hao\t1000\n";
    let outside = tmp.path().join("outside-nested");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("payload.dict.yaml"), nested_dict).unwrap();
    fs::create_dir_all(&config.user_data_dir).unwrap();
    symlink(&outside, config.user_data_dir.join("nested")).unwrap();

    let pack = tmp.path().join("pack");
    fs::create_dir(&pack).unwrap();
    fs::create_dir(pack.join("nested")).unwrap();
    fs::write(pack.join("nested").join("payload.dict.yaml"), nested_dict).unwrap();

    assert!(import_user_dictionary(&config, &pack).is_err());
    assert_eq!(
        fs::read_to_string(outside.join("payload.dict.yaml")).unwrap(),
        nested_dict
    );
    assert_eq!(
        current_status(&config),
        PinyinDictionaryStatus::Custom {
            display_name: "user_custom".into()
        }
    );
}

#[test]
fn valid_replacement_repairs_a_corrupt_prior_manifest() {
    let tmp = TempDir::new().unwrap();
    let shared = resolve_shared_data_dir(None).unwrap();
    let config = UserDictionaryConfig::for_app_data_dir(shared, tmp.path());
    let source = tmp.path().join("user_custom.dict.yaml");
    fs::write(&source, custom_dict()).unwrap();
    import_user_dictionary(&config, &source).unwrap();
    fs::write(config.import_dir().join("import.json"), "{not json").unwrap();

    let replacement = tmp.path().join("user_replacement.dict.yaml");
    fs::write(
        &replacement,
        "---\nname: user_replacement\nversion: \"0.1\"\nsort: by_weight\n...\n你好\tni hao\t1000\n替换词\tti huan ci\t50000\n",
    )
    .unwrap();
    let status = import_user_dictionary(&config, &replacement).expect("repair corrupt import");
    assert_eq!(
        status,
        PinyinDictionaryStatus::Custom {
            display_name: "user_replacement".into()
        }
    );
    assert!(!config.user_data_dir.join("user_custom.dict.yaml").exists());
    let staging_left = fs::read_dir(&config.user_data_dir)
        .unwrap()
        .flatten()
        .any(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.starts_with(".import-staging-"))
        });
    assert!(!staging_left, "staging directory must be removed");

    let opened = open_typing_engine(config).unwrap();
    assert!(opened.fallback.is_none());
    let mut engine = opened.engine;
    let state = match type_ascii(&mut engine, "tihuanci") {
        TypingOutcome::Composing(s) => s,
        other => panic!("repaired replacement should type, got {other:?}"),
    };
    assert_eq!(state.candidates[0].text, "替换词");
}

#[test]
fn missing_overlay_reports_bundled_status() {
    let tmp = TempDir::new().unwrap();
    let shared = resolve_shared_data_dir(None).unwrap();
    let config = UserDictionaryConfig::for_app_data_dir(shared, tmp.path());
    let source = tmp.path().join("user_custom.dict.yaml");
    fs::write(&source, custom_dict()).unwrap();
    import_user_dictionary(&config, &source).unwrap();
    fs::remove_file(config.import_dir().join("user_custom.dict.yaml")).unwrap();
    assert_eq!(current_status(&config), PinyinDictionaryStatus::Bundled);
}
