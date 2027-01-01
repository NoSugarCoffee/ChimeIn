use crate::{
    llm::{run_v11_pipeline, PipelineOutput},
    permissions::MicAccess,
};
use chimein_core::{
    connections::{ConnectionProfile, ConsentFeature, PrivacyConsent},
    dictionary::PersonalDictionary,
    i18n::Strings,
    recognizer::AsrCapabilities,
    registry::{ModelOrigin, ModelStatus, V1_CATALOG},
    settings::Preferences,
    writing::WritingConfig,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Availability {
    #[default]
    Missing,
    Corrupt,
    Managed,
    Cached,
}

impl Availability {
    pub fn from_status(status: Option<ModelStatus>) -> Self {
        match status {
            Some(ModelStatus::Ready {
                origin: ModelOrigin::Managed,
                ..
            }) => Self::Managed,
            Some(ModelStatus::Ready {
                origin: ModelOrigin::SharedCache,
                ..
            }) => Self::Cached,
            Some(ModelStatus::Corrupted { .. }) => Self::Corrupt,
            _ => Self::Missing,
        }
    }

    pub fn installed(self) -> bool {
        matches!(self, Self::Managed | Self::Cached)
    }

    pub fn label(self, s: Strings) -> &'static str {
        match self {
            Self::Managed => s.pick("已安装 · 本机管理", "Installed · Managed locally"),
            Self::Cached => s.pick("已安装 · 复用本机缓存", "Installed · Shared local cache"),
            Self::Corrupt => s.pick("校验失败 · 请重新下载", "Corrupted · Redownload"),
            Self::Missing => s.pick("未下载", "Not installed"),
        }
    }
}

/// Commit the model and preview together. A failed switch keeps the previous pair.
pub fn apply_model_load(
    prefs: &mut Preferences,
    preview_requested: bool,
    loaded: Option<&AsrCapabilities>,
) {
    if let Some(caps) = loaded {
        prefs.selected_model_id.clone_from(&caps.id);
        prefs.live_preview = preview_requested && caps.native_streaming;
    }
}

pub fn save_model_load(
    prefs: &mut Preferences,
    preview_requested: bool,
    loaded: &AsrCapabilities,
    path: &std::path::Path,
) -> anyhow::Result<()> {
    let mut next = prefs.clone();
    apply_model_load(&mut next, preview_requested, Some(loaded));
    // A read-only volume must not prevent using the already selected model offline.
    if next != *prefs || !path.is_file() {
        next.save_atomic(path)?;
        *prefs = next;
    }
    Ok(())
}

pub fn model_name(id: &str) -> &str {
    V1_CATALOG
        .iter()
        .find(|m| m.id == id)
        .map(|m| m.short_name)
        .unwrap_or(id)
}

pub fn writing_summary(
    s: Strings,
    writing: &WritingConfig,
    conn: Option<&ConnectionProfile>,
    consent: &PrivacyConsent,
) -> String {
    let organize = writing.smart_organization;
    let proofread = writing.english_proofread;
    let translate = writing.explicit_translation;
    if !organize && !proofread && !translate {
        return s
            .pick("关闭 · 仍会应用本机词典", "Off · Dictionary still applies")
            .into();
    }
    let allowed = |feature| conn.is_some_and(|c| consent.is_authorized(feature, c));
    let edits = (!organize || allowed(ConsentFeature::Organize))
        && (!proofread || allowed(ConsentFeature::ProofreadEn));
    let mut local = false;
    let mut connected = Vec::new();
    let mut missing = Vec::new();
    for (enabled, label, can_use, offline) in [
        (organize, s.pick("整理", "Organize"), edits, true),
        (proofread, s.pick("英文纠错", "Proofread"), edits, false),
        (
            translate,
            s.pick("按口令翻译", "Translate on request"),
            allowed(ConsentFeature::Translate),
            false,
        ),
    ] {
        if enabled {
            if can_use {
                connected.push(label);
            } else if offline {
                local = true;
            } else {
                missing.push(label);
            }
        }
    }
    let mut lines = Vec::new();
    if local {
        lines.push(s.pick("本机规则整理", "Organize on this Mac").to_owned());
    }
    if let Some(c) = conn.filter(|_| !connected.is_empty()) {
        let destination = if c.is_local_loopback() {
            s.pick("本机", "Local")
        } else {
            s.pick("云端", "Cloud")
        };
        lines.push(format!(
            "{} · {destination} · {} · {}",
            connected.join(s.pick("、", ", ")),
            c.name,
            c.model
        ));
        lines.push(
            s.pick(
                "仅发送本次校正后的文字，词典留在本机",
                "Only current corrected text is shared. The dictionary stays local.",
            )
            .into(),
        );
    }
    if !missing.is_empty() {
        let action = if conn.is_none() {
            s.pick("请在写作中选择连接", "Select a connection in Writing")
        } else {
            s.pick("请检查隐私授权", "Check consent in Privacy")
        };
        lines.push(format!("{} · {action}", missing.join(s.pick("、", ", "))));
    }
    lines.join("\n")
}

/// Never infer first use from missing shortcuts, permissions or models.
/// Legacy profiles have no progress marker, even when completion reads false.
pub fn guide_pending(prefs: &mut Preferences, paths: [Option<&std::path::Path>; 3]) -> bool {
    if prefs.onboarding_completed {
        return false;
    }
    if paths
        .iter()
        .all(|path| path.is_some_and(|p| matches!(p.try_exists(), Ok(false))))
    {
        prefs.onboarding_in_progress = true;
    }
    prefs.onboarding_in_progress
}

pub fn trial_hint(s: Strings, mic: MicAccess) -> &'static str {
    match mic {
        MicAccess::Granted => s.pick(
            "用麦克风说一句，结果只显示在这里。",
            "Speak into the mic. The result appears only here.",
        ),
        MicAccess::NotAsked => s.pick(
            "点「开始」并允许使用麦克风，再点一次「开始」。",
            "Click Start, allow microphone access, then click Start again.",
        ),
        MicAccess::Denied => s.pick(
            "请在系统设置中允许麦克风。",
            "Allow the microphone in System Settings.",
        ),
        MicAccess::Restricted => s.pick(
            "麦克风受限，请联系管理员。",
            "Microphone restricted. Contact your administrator.",
        ),
        MicAccess::Unknown => s.pick(
            "请在隐私页重新检查麦克风。",
            "Recheck the microphone in Privacy.",
        ),
    }
}

pub fn cross_app_hint(s: Strings, ax: Option<bool>, bound: bool) -> &'static str {
    match (ax, bound) {
        (Some(true), true) => s.pick(
            "在其他应用的光标处使用快捷键。",
            "Use your shortcut at the cursor in another app.",
        ),
        (Some(true), false) => s.pick(
            "设置快捷键后即可在其他应用输入。",
            "Set a shortcut to type in other apps.",
        ),
        (Some(false), true) => s.pick(
            "跨应用输入还需开启辅助功能。",
            "Allow Accessibility for other apps.",
        ),
        (Some(false), false) => s.pick(
            "跨应用输入需设置快捷键并开启辅助功能。",
            "Other apps need a shortcut and Accessibility access.",
        ),
        (None, _) => s.pick(
            "请在隐私页重新检查辅助功能。",
            "Recheck Accessibility in Privacy.",
        ),
    }
}

#[allow(clippy::too_many_arguments)]
pub fn process(
    sample: bool,
    text: &str,
    writing: &WritingConfig,
    auto_space_cjk: bool,
    dictionary: &PersonalDictionary,
    connection: Option<&ConnectionProfile>,
    consent: &PrivacyConsent,
    fetch_key: impl Fn(&str) -> anyhow::Result<Option<String>>,
) -> PipelineOutput {
    if sample {
        return run_v11_pipeline(
            text,
            &WritingConfig::default(),
            auto_space_cjk,
            dictionary,
            None,
            &PrivacyConsent::default(),
            fetch_key,
        );
    }
    run_v11_pipeline(
        text,
        writing,
        auto_space_cjk,
        dictionary,
        connection,
        consent,
        fetch_key,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use chimein_core::{
        connections::ProviderKind,
        i18n::Locale,
        registry::{
            NEMOTRON_MODEL_ID, PARAKEET_EN_MODEL_ID, QWEN_1_7B_MODEL_ID, QWEN_MODEL_ID,
            SENSEVOICE_SMALL_MODEL_ID,
        },
    };

    #[test]
    fn model_names_cover_all_five_catalog_models() {
        assert_eq!(model_name(QWEN_MODEL_ID), "Qwen3-ASR 0.6B");
        assert_eq!(model_name(QWEN_1_7B_MODEL_ID), "Qwen3-ASR 1.7B");
        assert_eq!(model_name(SENSEVOICE_SMALL_MODEL_ID), "SenseVoice Small");
        assert_eq!(model_name(PARAKEET_EN_MODEL_ID), "Parakeet TDT 0.6B v2");
        assert_eq!(model_name(NEMOTRON_MODEL_ID), "Nemotron 3.5 Streaming");
    }

    #[test]
    fn failed_selection_save_preserves_the_current_engine_and_preview() {
        let mut prefs = Preferences::default();
        let stream = AsrCapabilities {
            id: NEMOTRON_MODEL_ID.into(),
            native_streaming: true,
            supports_hotwords: false,
            locality: chimein_core::recognizer::Locality::Local,
        };
        let root = std::env::temp_dir().join(format!("chimein-selection-{}", std::process::id()));
        let path = root.join("preferences.json");
        prefs.save_atomic(&path).unwrap();
        std::fs::create_dir(path.with_extension("json.tmp")).unwrap();
        assert!(save_model_load(&mut prefs, true, &stream, &path).is_err());
        assert_eq!(prefs, Preferences::default());
        assert_eq!(Preferences::load(&path).unwrap(), prefs);
        std::fs::remove_dir(path.with_extension("json.tmp")).unwrap();
        save_model_load(&mut prefs, true, &stream, &path).unwrap();
        assert_eq!(prefs.selected_model_id, NEMOTRON_MODEL_ID);
        assert!(prefs.live_preview);
        assert_eq!(Preferences::load(&path).unwrap(), prefs);
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(root).unwrap();
    }

    #[test]
    fn preview_requires_a_successful_streaming_load_and_explicit_opt_in() {
        let mut prefs = Preferences::default();
        let stream = AsrCapabilities {
            id: NEMOTRON_MODEL_ID.into(),
            native_streaming: true,
            supports_hotwords: false,
            locality: chimein_core::recognizer::Locality::Local,
        };
        apply_model_load(&mut prefs, true, None);
        assert_eq!(prefs.selected_model_id, QWEN_MODEL_ID);
        assert!(!prefs.live_preview);

        apply_model_load(&mut prefs, false, Some(&stream));
        assert_eq!(prefs.selected_model_id, NEMOTRON_MODEL_ID);
        assert!(!prefs.live_preview);
        apply_model_load(&mut prefs, true, Some(&stream));
        assert!(prefs.live_preview);
        apply_model_load(&mut prefs, false, None);
        assert_eq!(prefs.selected_model_id, NEMOTRON_MODEL_ID);
        assert!(prefs.live_preview);

        let batch = AsrCapabilities {
            id: QWEN_MODEL_ID.into(),
            native_streaming: false,
            ..stream
        };
        apply_model_load(&mut prefs, true, Some(&batch));
        assert_eq!(prefs.selected_model_id, QWEN_MODEL_ID);
        assert!(!prefs.live_preview);
    }

    fn destination() -> ConnectionProfile {
        ConnectionProfile {
            id: "test".into(),
            name: "Example".into(),
            model: "editor".into(),
            kind: ProviderKind::OpenAiCompatible,
            base_url: "https://example.invalid/v1".into(),
        }
    }

    #[test]
    fn clean_profile_and_sample_never_contact_a_provider() {
        let mut prefs = Preferences::default();
        let conn = destination();
        let mut dict = PersonalDictionary::default();
        dict.upsert("1".into(), "ChimeIn".into(), vec!["chime in".into()])
            .unwrap();
        let check = |sample, p: &Preferences, input| {
            let output = process(
                sample,
                input,
                &p.writing,
                p.auto_space_cjk,
                &dict,
                Some(&conn),
                &p.privacy_consent,
                |_| panic!("unexpected provider lookup"),
            );
            assert_eq!(output.route_used, crate::llm::RouteUsed::DictionaryOnly);
            assert_eq!(output.original_raw, input);
            assert_eq!(output.final_text, input.replace("chime in", "ChimeIn"));
        };
        check(false, &prefs, "Um, chime in.");
        check(true, &prefs, "Um, chime in.");
        prefs.writing.smart_organization = true;
        prefs.writing.english_proofread = true;
        prefs.writing.explicit_translation = true;
        for feature in [
            ConsentFeature::Translate,
            ConsentFeature::Organize,
            ConsentFeature::ProofreadEn,
        ] {
            prefs
                .privacy_consent
                .set_feature_consent(feature, true, &conn);
        }
        check(true, &prefs, "Um, chime in.");
        check(true, &prefs, "chime in, translate this.");
    }

    #[test]
    fn routing_explains_combined_edits_separate_translation_and_changed_destination() {
        let mut conn = destination();
        let mut consent = PrivacyConsent::default();
        let mut writing = WritingConfig::default();
        let summary = |w: &WritingConfig, c: Option<&ConnectionProfile>, p: &PrivacyConsent| {
            writing_summary(Strings::new(Locale::En), w, c, p)
        };
        assert!(summary(&writing, Some(&conn), &consent).starts_with("Off"));
        writing.smart_organization = true;
        writing.english_proofread = true;
        writing.explicit_translation = true;
        assert!(summary(&writing, None, &consent).contains("Select a connection"));
        consent.set_feature_consent(ConsentFeature::Organize, true, &conn);
        consent.set_feature_consent(ConsentFeature::Translate, true, &conn);
        let mixed = summary(&writing, Some(&conn), &consent);
        assert!(mixed.contains("dictionary stays local"));
        assert!(mixed.contains("Organize on this Mac"));
        assert!(mixed.contains("Proofread · Check consent"));
        assert!(mixed.contains("Translate on request · Cloud · Example"));
        consent.set_feature_consent(ConsentFeature::ProofreadEn, true, &conn);
        assert!(summary(&writing, Some(&conn), &consent).contains("Organize, Proofread"));
        conn.model = "changed".into();
        assert!(!summary(&writing, Some(&conn), &consent).contains("Cloud"));
        conn.base_url = "http://127.0.0.1:11434/v1".into();
        assert!(summary(&writing, Some(&conn), &consent).contains("Local · Example"));
    }

    #[test]
    fn guide_survives_intermediate_saves_but_never_replays_for_legacy_profiles() {
        let dir = std::env::temp_dir().join(format!("chimein-guide-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let file = dir.join("preferences.json");
        let dict = dir.join("dictionary.json");
        let connections = dir.join("connections.json");
        let paths = [
            Some(file.as_path()),
            Some(dict.as_path()),
            Some(connections.as_path()),
        ];
        let mut prefs = Preferences::default();
        assert!(!guide_pending(&mut prefs, [None; 3]));
        std::fs::write(&dict, "{}").unwrap();
        assert!(!guide_pending(&mut prefs, paths));
        std::fs::remove_file(&dict).unwrap();
        assert!(guide_pending(&mut prefs, paths));
        prefs.save_ui_language(&file, Some(Locale::En)).unwrap();
        prefs = Preferences::load(&file).unwrap();
        assert!(guide_pending(&mut prefs, paths));
        let pending = prefs.clone();
        assert!(prefs.finish_onboarding(&dir).is_err());
        assert_eq!(prefs, pending);
        prefs.finish_onboarding(&file).unwrap();
        prefs = Preferences::load(&file).unwrap();
        assert!(prefs.onboarding_completed);
        assert_eq!(prefs.ui_language, Some(Locale::En));
        assert!(!guide_pending(&mut prefs, paths));
        prefs.onboarding_completed = false;
        prefs.save_atomic(&file).unwrap();
        let old = std::fs::read_to_string(&file).unwrap();
        assert!(!old.contains("onboarding_in_progress"));
        assert!(!guide_pending(
            &mut Preferences::load(&file).unwrap(),
            paths
        ));
        assert_eq!(old, std::fs::read_to_string(&file).unwrap());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn permission_guidance_distinguishes_voice_and_cross_app_setup() {
        let en = Strings::new(Locale::En);
        let zh = Strings::new(Locale::ZhHans);
        assert_eq!(
            trial_hint(zh, MicAccess::Granted),
            "用麦克风说一句，结果只显示在这里。"
        );
        assert!(trial_hint(en, MicAccess::NotAsked).contains("Start"));
        assert!(trial_hint(zh, MicAccess::Denied).contains("系统设置"));
        assert!(trial_hint(en, MicAccess::Restricted).contains("administrator"));
        assert!(trial_hint(en, MicAccess::Unknown).contains("Privacy"));
        assert_eq!(
            cross_app_hint(zh, Some(true), false),
            "设置快捷键后即可在其他应用输入。"
        );
        assert!(cross_app_hint(en, Some(false), false).contains("shortcut and Accessibility"));
        assert!(cross_app_hint(en, Some(true), true).contains("cursor"));
    }
}
