use crate::{
    llm::{run_v11_pipeline, PipelineOutput},
    permissions::MicAccess,
};
use chimein_core::{
    connections::{ConnectionProfile, ConsentFeature, PrivacyConsent},
    dictionary::PersonalDictionary,
    i18n::Strings,
    recognizer::AsrCapabilities,
    registry::{ModelOrigin, ModelStatus, NEMOTRON_MODEL_ID, QWEN_MODEL_ID, V1_CATALOG},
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
        if caps.native_streaming {
            prefs.live_preview = preview_requested;
        } else if caps.incremental_live_preview {
            // Keep `live_preview` as the Nemotron preference so a default-on
            // Qwen profile does not turn native streaming on by itself.
            prefs.qwen_live_preview = preview_requested;
        } else {
            prefs.live_preview = false;
        }
    }
}

/// Which preview state to request when loading `model_id` (startup or model switch).
/// Switching from Nemotron (with Live Preview on) to Qwen3-ASR 0.6B respects
/// `qwen_live_preview` instead of copying the Nemotron preview flag.
pub fn preview_request_for_model(prefs: &Preferences, model_id: &str) -> bool {
    if model_id == QWEN_MODEL_ID {
        prefs.qwen_live_preview
    } else {
        prefs.live_preview
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LivePreviewPlan {
    /// Update `live_preview` / `qwen_live_preview` in place on the currently loaded model.
    SaveInPlace {
        live_preview: bool,
        qwen_live_preview: bool,
    },
    /// Switch to an installed live-preview-capable model and enable preview on load.
    SwitchAndEnable(&'static str),
    /// No installed model supports Live Preview; navigate to Models to download one.
    NeedsDownload,
}

/// Decides how toggling Live Preview in Voice Input should apply given the active
/// engine capabilities and installed local models.
pub fn plan_live_preview_toggle(
    prefs: &Preferences,
    loaded: Option<&AsrCapabilities>,
    qwen_installed: bool,
    nemotron_installed: bool,
) -> LivePreviewPlan {
    let currently_on = loaded.is_some_and(|caps| prefs.live_preview_enabled_for(caps));
    let want = !currently_on;

    if let Some(caps) = loaded {
        if caps.native_streaming {
            return LivePreviewPlan::SaveInPlace {
                live_preview: want,
                qwen_live_preview: prefs.qwen_live_preview,
            };
        }
        if caps.incremental_live_preview {
            return LivePreviewPlan::SaveInPlace {
                live_preview: prefs.live_preview,
                qwen_live_preview: want,
            };
        }
    }

    if !want {
        return LivePreviewPlan::SaveInPlace {
            live_preview: false,
            qwen_live_preview: prefs.qwen_live_preview,
        };
    }

    if qwen_installed {
        LivePreviewPlan::SwitchAndEnable(QWEN_MODEL_ID)
    } else if nemotron_installed {
        LivePreviewPlan::SwitchAndEnable(NEMOTRON_MODEL_ID)
    } else {
        LivePreviewPlan::NeedsDownload
    }
}

pub fn live_preview_hint(s: Strings, selected_model_id: &str) -> &'static str {
    match selected_model_id {
        QWEN_MODEL_ID => s.live_preview_qwen_hint(),
        NEMOTRON_MODEL_ID => s.live_preview_hint(),
        _ => s.live_preview_switch_hint(),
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UninstallBlockReason {
    RecordingOrTranscribing,
    ModelLoading,
    DownloadingTarget,
    AlreadyUninstalling,
}

impl UninstallBlockReason {
    pub fn label(self, s: Strings) -> &'static str {
        match self {
            Self::RecordingOrTranscribing => s.uninstall_blocked_recording(),
            Self::ModelLoading | Self::AlreadyUninstalling => s.uninstall_blocked_loading(),
            Self::DownloadingTarget => s.uninstall_blocked_downloading(),
        }
    }
}

/// Guards model uninstall against active dictation, model loading/switching,
/// concurrent uninstall, or an active download for the same model.
pub fn check_uninstall_guard(
    recording_or_transcribing: bool,
    model_loading: bool,
    downloading_model_id: Option<&str>,
    uninstalling_model_id: Option<&str>,
    target_model_id: &str,
) -> Result<(), UninstallBlockReason> {
    if recording_or_transcribing {
        return Err(UninstallBlockReason::RecordingOrTranscribing);
    }
    if uninstalling_model_id.is_some() {
        return Err(UninstallBlockReason::AlreadyUninstalling);
    }
    if model_loading {
        return Err(UninstallBlockReason::ModelLoading);
    }
    if downloading_model_id == Some(target_model_id) {
        return Err(UninstallBlockReason::DownloadingTarget);
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PostUninstallAction {
    /// Inactive model removed; keep current loaded engine and preferences intact.
    KeepCurrent,
    /// Active model still has a verified shared cache copy; reload it from shared cache.
    ReloadSharedCache(String),
    /// Active model removed; switch preferences to fallback installed model and load it.
    SwitchToFallback(String),
    /// Active model was the last installed model; clear selection and enter not-installed state.
    EnterNoModelState,
}

/// Plans runtime and preference transition after managed files for `uninstalled_id` are removed.
pub fn plan_post_uninstall(
    uninstalled_id: &str,
    was_active: bool,
    still_ready_in_shared_cache: bool,
    fallback_installed_id: Option<String>,
) -> PostUninstallAction {
    if !was_active {
        return PostUninstallAction::KeepCurrent;
    }
    if still_ready_in_shared_cache {
        return PostUninstallAction::ReloadSharedCache(uninstalled_id.to_owned());
    }
    match fallback_installed_id {
        Some(next) => PostUninstallAction::SwitchToFallback(next),
        None => PostUninstallAction::EnterNoModelState,
    }
}

/// Persists preference changes required by [`PostUninstallAction`] atomically without
/// corrupting `preferences.json` or mutating in-memory preferences on write failure.
pub fn apply_post_uninstall_prefs(
    prefs: &mut Preferences,
    action: &PostUninstallAction,
    path: &std::path::Path,
) -> anyhow::Result<()> {
    let mut next = prefs.clone();
    match action {
        PostUninstallAction::KeepCurrent | PostUninstallAction::ReloadSharedCache(_) => {
            return Ok(());
        }
        PostUninstallAction::SwitchToFallback(fallback_id) => {
            next.selected_model_id.clone_from(fallback_id);
        }
        PostUninstallAction::EnterNoModelState => {
            next.selected_model_id.clear();
        }
    }
    next.save_atomic(path)?;
    *prefs = next;
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EngineSummary {
    pub title: String,
    pub subtitle: String,
    pub action_label: &'static str,
}

pub fn text_engine_summary(s: Strings, conn: Option<&ConnectionProfile>) -> EngineSummary {
    match conn {
        Some(c) if c.requires_cloud_consent() => EngineSummary {
            title: format!("{} · {}", c.name, c.model),
            subtitle: format!("{} · {}", s.pick("云端 BYOK", "Cloud BYOK"), c.base_url),
            action_label: s.pick("切换模型 →", "Switch Model →"),
        },
        Some(c) => EngineSummary {
            title: format!("{} · {}", c.name, c.model),
            subtitle: s
                .pick("本机回环 · 不联网", "Local loopback · Offline")
                .to_owned(),
            action_label: s.pick("切换模型 →", "Switch Model →"),
        },
        None => EngineSummary {
            title: s.pick("仅本机规则", "Local rules only").to_owned(),
            subtitle: s
                .pick(
                    "未配置云端文字模型，智能整理使用 ChimeIn 本机规则",
                    "No cloud text model configured; Smart Organization uses ChimeIn local rules",
                )
                .to_owned(),
            action_label: s.pick("添加文字模型 →", "Add Text Model →"),
        },
    }
}

pub fn cloud_feature_hint(
    s: Strings,
    feature: ConsentFeature,
    feature_enabled: bool,
    conn: &ConnectionProfile,
    consent: &PrivacyConsent,
) -> (String, bool) {
    let authorized = consent.is_authorized(feature, conn);
    if !feature_enabled {
        let msg = if authorized {
            s.pick("功能已关闭，暂不发送文字", "Feature off · Not sending text")
        } else {
            s.pick("默认关闭，开启后生效", "Off by default")
        };
        return (msg.to_owned(), false);
    }
    if authorized {
        let msg = if s.is_zh() {
            format!("将发送本次文字至 {}", conn.name)
        } else {
            format!("Will send current text to {}", conn.name)
        };
        return (msg, false);
    }
    match feature {
        ConsentFeature::Organize => (
            s.pick("当前仅用本机规则", "Using local rules only")
                .to_owned(),
            false,
        ),
        ConsentFeature::ProofreadEn | ConsentFeature::Translate => (
            s.pick(
                "尚未授权云端发送，开启后生效",
                "Cloud sending not authorized yet — turn on to activate",
            )
            .to_owned(),
            true,
        ),
    }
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
            "请在「权限与隐私」重新检查麦克风。",
            "Recheck the microphone in Permissions & Privacy.",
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
            "请在「权限与隐私」重新检查辅助功能。",
            "Recheck Accessibility in Permissions & Privacy.",
        ),
    }
}

/// Returns `true` when this dictation session may invoke an authorized LLM
/// text-processing request (8 s HTTP timeout), so the session write permit
/// should use `LLM_WRITE_PERMIT_LIMIT` instead of the 5 s local-only limit.
pub fn may_invoke_llm(
    sample: bool,
    writing: &WritingConfig,
    connection: Option<&ConnectionProfile>,
    consent: &PrivacyConsent,
) -> bool {
    if sample {
        return false;
    }
    let Some(conn) = connection else {
        return false;
    };
    let authorized = |feature: ConsentFeature| {
        !conn.requires_cloud_consent() || consent.is_authorized(feature, conn)
    };
    (writing.explicit_translation && authorized(ConsentFeature::Translate))
        || (writing.smart_organization && authorized(ConsentFeature::Organize))
        || (writing.english_proofread && authorized(ConsentFeature::ProofreadEn))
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
            incremental_live_preview: false,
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
        assert!(prefs.qwen_live_preview);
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
            incremental_live_preview: false,
            supports_hotwords: false,
            locality: chimein_core::recognizer::Locality::Local,
        };
        apply_model_load(&mut prefs, true, None);
        assert_eq!(prefs.selected_model_id, QWEN_MODEL_ID);
        assert!(!prefs.live_preview);
        assert!(prefs.qwen_live_preview);

        apply_model_load(&mut prefs, false, Some(&stream));
        assert_eq!(prefs.selected_model_id, NEMOTRON_MODEL_ID);
        assert!(!prefs.live_preview);
        apply_model_load(&mut prefs, true, Some(&stream));
        assert!(prefs.live_preview);
        apply_model_load(&mut prefs, false, None);
        assert_eq!(prefs.selected_model_id, NEMOTRON_MODEL_ID);
        assert!(prefs.live_preview);

        // Switching from Nemotron back to Qwen respects a saved qwen_live_preview off choice.
        prefs.qwen_live_preview = false;
        assert!(!preview_request_for_model(&prefs, QWEN_MODEL_ID));
        let qwen = AsrCapabilities {
            id: QWEN_MODEL_ID.into(),
            native_streaming: false,
            incremental_live_preview: true,
            ..stream.clone()
        };
        apply_model_load(&mut prefs, false, Some(&qwen));
        assert_eq!(prefs.selected_model_id, QWEN_MODEL_ID);
        assert!(prefs.live_preview);
        assert!(!prefs.qwen_live_preview);

        // Qwen preview changes only qwen_live_preview and leaves the Nemotron flag alone.
        apply_model_load(&mut prefs, true, Some(&qwen));
        assert!(prefs.live_preview);
        assert!(prefs.qwen_live_preview);

        // Switching to a batch-only model turns off active preview while preserving qwen_live_preview.
        let batch = AsrCapabilities {
            id: SENSEVOICE_SMALL_MODEL_ID.into(),
            native_streaming: false,
            incremental_live_preview: false,
            ..stream
        };
        apply_model_load(&mut prefs, true, Some(&batch));
        assert_eq!(prefs.selected_model_id, SENSEVOICE_SMALL_MODEL_ID);
        assert!(!prefs.live_preview);
        assert!(prefs.qwen_live_preview);
        assert!(preview_request_for_model(&prefs, QWEN_MODEL_ID));
    }

    #[test]
    fn live_preview_toggle_supports_qwen_in_place_without_forcing_nemotron() {
        let qwen = AsrCapabilities {
            id: QWEN_MODEL_ID.into(),
            native_streaming: false,
            incremental_live_preview: true,
            supports_hotwords: false,
            locality: chimein_core::recognizer::Locality::Local,
        };
        let nemotron = AsrCapabilities {
            id: NEMOTRON_MODEL_ID.into(),
            native_streaming: true,
            incremental_live_preview: false,
            supports_hotwords: false,
            locality: chimein_core::recognizer::Locality::Local,
        };
        let batch = AsrCapabilities {
            id: SENSEVOICE_SMALL_MODEL_ID.into(),
            native_streaming: false,
            incremental_live_preview: false,
            supports_hotwords: false,
            locality: chimein_core::recognizer::Locality::Local,
        };

        // On Qwen3-ASR 0.6B: clean profiles start on, and the switch turns preview off in place.
        let mut prefs = Preferences::default();
        assert!(prefs.qwen_live_preview);
        assert_eq!(
            plan_live_preview_toggle(&prefs, Some(&qwen), true, false),
            LivePreviewPlan::SaveInPlace {
                live_preview: false,
                qwen_live_preview: false,
            }
        );
        prefs.live_preview = false;
        prefs.qwen_live_preview = false;
        assert_eq!(
            plan_live_preview_toggle(&prefs, Some(&qwen), true, true),
            LivePreviewPlan::SaveInPlace {
                live_preview: false,
                qwen_live_preview: true,
            }
        );

        // On Nemotron: toggles in-place without forcing a switch back to Qwen.
        let mut nem_prefs = Preferences {
            selected_model_id: NEMOTRON_MODEL_ID.into(),
            live_preview: true,
            qwen_live_preview: false,
            ..Default::default()
        };
        assert_eq!(
            plan_live_preview_toggle(&nem_prefs, Some(&nemotron), true, true),
            LivePreviewPlan::SaveInPlace {
                live_preview: false,
                qwen_live_preview: false,
            }
        );
        nem_prefs.live_preview = false;
        assert_eq!(
            plan_live_preview_toggle(&nem_prefs, Some(&nemotron), true, true),
            LivePreviewPlan::SaveInPlace {
                live_preview: true,
                qwen_live_preview: false,
            }
        );

        // On batch-only models: prefers installed Qwen 0.6B, then Nemotron, else Models tab.
        let batch_prefs = Preferences {
            selected_model_id: SENSEVOICE_SMALL_MODEL_ID.into(),
            ..Default::default()
        };
        assert_eq!(
            plan_live_preview_toggle(&batch_prefs, Some(&batch), true, true),
            LivePreviewPlan::SwitchAndEnable(QWEN_MODEL_ID)
        );
        assert_eq!(
            plan_live_preview_toggle(&batch_prefs, Some(&batch), false, true),
            LivePreviewPlan::SwitchAndEnable(NEMOTRON_MODEL_ID)
        );
        assert_eq!(
            plan_live_preview_toggle(&batch_prefs, Some(&batch), false, false),
            LivePreviewPlan::NeedsDownload
        );

        let zh = Strings::new(Locale::ZhHans);
        let en = Strings::new(Locale::En);
        assert!(live_preview_hint(zh, QWEN_MODEL_ID).contains("新配置默认开启"));
        assert!(
            live_preview_hint(en, QWEN_MODEL_ID).contains("Enabled by default for new profiles")
        );
        assert!(live_preview_hint(en, NEMOTRON_MODEL_ID).contains("Nemotron"));
        assert!(live_preview_hint(zh, SENSEVOICE_SMALL_MODEL_ID).contains("切换"));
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
    fn text_engine_and_inline_consent_hints_reflect_destination_and_grants() {
        let en = Strings::new(Locale::En);
        let zh = Strings::new(Locale::ZhHans);
        let mut conn = destination();
        let mut consent = PrivacyConsent::default();

        let none_en = text_engine_summary(en, None);
        assert_eq!(none_en.title, "Local rules only");
        assert_eq!(none_en.action_label, "Add Text Model →");

        let cloud_zh = text_engine_summary(zh, Some(&conn));
        assert_eq!(cloud_zh.title, "Example · editor");
        assert!(cloud_zh.subtitle.contains("云端 BYOK"));
        assert!(cloud_zh.subtitle.contains("https://example.invalid/v1"));
        assert_eq!(cloud_zh.action_label, "切换模型 →");

        let (org_off, warn_org) =
            cloud_feature_hint(zh, ConsentFeature::Organize, true, &conn, &consent);
        assert_eq!(org_off, "当前仅用本机规则");
        assert!(!warn_org);

        let (proof_warn, warn_proof) =
            cloud_feature_hint(zh, ConsentFeature::ProofreadEn, true, &conn, &consent);
        assert!(proof_warn.contains("尚未授权云端发送"));
        assert!(warn_proof);

        let (proof_idle, warn_idle) =
            cloud_feature_hint(en, ConsentFeature::ProofreadEn, false, &conn, &consent);
        assert_eq!(proof_idle, "Off by default");
        assert!(!warn_idle);

        consent.set_feature_consent(ConsentFeature::Organize, true, &conn);
        let (org_on, warn_on) =
            cloud_feature_hint(zh, ConsentFeature::Organize, true, &conn, &consent);
        assert_eq!(org_on, "将发送本次文字至 Example");
        assert!(!warn_on);

        let (org_disabled_zh, warn_dis_zh) =
            cloud_feature_hint(zh, ConsentFeature::Organize, false, &conn, &consent);
        assert_eq!(org_disabled_zh, "功能已关闭，暂不发送文字");
        assert!(!warn_dis_zh);
        let (org_disabled_en, warn_dis_en) =
            cloud_feature_hint(en, ConsentFeature::Organize, false, &conn, &consent);
        assert_eq!(org_disabled_en, "Feature off · Not sending text");
        assert!(!org_disabled_en.contains("Will send"));
        assert!(!warn_dis_en);

        conn.model = "changed".into();
        let (revoked, _) = cloud_feature_hint(en, ConsentFeature::Organize, true, &conn, &consent);
        assert_eq!(revoked, "Using local rules only");

        conn.kind = ProviderKind::LocalOllama;
        conn.base_url = "http://127.0.0.1:11434/v1".into();
        let local_zh = text_engine_summary(zh, Some(&conn));
        assert_eq!(local_zh.subtitle, "本机回环 · 不联网");
        assert_eq!(local_zh.action_label, "切换模型 →");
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
        assert!(trial_hint(en, MicAccess::Unknown).contains("Permissions & Privacy"));
        assert_eq!(
            cross_app_hint(zh, Some(true), false),
            "设置快捷键后即可在其他应用输入。"
        );
        assert!(cross_app_hint(en, Some(false), false).contains("shortcut and Accessibility"));
        assert!(cross_app_hint(en, Some(true), true).contains("cursor"));
    }

    #[test]
    fn may_invoke_llm_matches_active_authorized_writing_features() {
        let conn = destination();
        let mut writing = WritingConfig::default();
        let mut consent = PrivacyConsent::default();
        assert!(!may_invoke_llm(false, &writing, Some(&conn), &consent));
        writing.smart_organization = true;
        // Unauthorized cloud connection falls back to local rules -> 5 s local permit.
        assert!(!may_invoke_llm(false, &writing, Some(&conn), &consent));
        consent.set_feature_consent(ConsentFeature::Organize, true, &conn);
        assert!(may_invoke_llm(false, &writing, Some(&conn), &consent));
        // Samples never invoke an LLM.
        assert!(!may_invoke_llm(true, &writing, Some(&conn), &consent));
        // No connection -> local rules only.
        assert!(!may_invoke_llm(false, &writing, None, &consent));
    }

    #[test]
    fn uninstall_guard_blocks_recording_loading_downloading_and_concurrent_uninstall() {
        assert_eq!(
            check_uninstall_guard(true, false, None, None, QWEN_MODEL_ID),
            Err(UninstallBlockReason::RecordingOrTranscribing)
        );
        assert_eq!(
            check_uninstall_guard(false, true, None, None, QWEN_MODEL_ID),
            Err(UninstallBlockReason::ModelLoading)
        );
        assert_eq!(
            check_uninstall_guard(false, false, Some(QWEN_MODEL_ID), None, QWEN_MODEL_ID),
            Err(UninstallBlockReason::DownloadingTarget)
        );
        assert_eq!(
            check_uninstall_guard(
                false,
                false,
                Some(SENSEVOICE_SMALL_MODEL_ID),
                None,
                QWEN_MODEL_ID
            ),
            Ok(())
        );
        assert_eq!(
            check_uninstall_guard(false, false, None, Some(NEMOTRON_MODEL_ID), QWEN_MODEL_ID),
            Err(UninstallBlockReason::AlreadyUninstalling)
        );
        assert_eq!(
            check_uninstall_guard(false, false, None, None, QWEN_MODEL_ID),
            Ok(())
        );
    }

    #[test]
    fn post_uninstall_plans_and_persists_fallback_or_no_model_state_cleanly() {
        let dir = std::env::temp_dir().join(format!("chimein-uninstall-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("preferences.json");

        let mut prefs = Preferences {
            selected_model_id: QWEN_MODEL_ID.into(),
            ..Preferences::default()
        };
        prefs.save_atomic(&path).unwrap();

        // 1. Inactive model removal keeps active selection untouched
        let keep = plan_post_uninstall(
            SENSEVOICE_SMALL_MODEL_ID,
            false,
            false,
            Some(QWEN_MODEL_ID.into()),
        );
        assert_eq!(keep, PostUninstallAction::KeepCurrent);
        apply_post_uninstall_prefs(&mut prefs, &keep, &path).unwrap();
        assert_eq!(prefs.selected_model_id, QWEN_MODEL_ID);
        assert_eq!(
            Preferences::load(&path).unwrap().selected_model_id,
            QWEN_MODEL_ID
        );

        // 2. Active model with shared cache remaining reloads shared copy
        let reload = plan_post_uninstall(
            QWEN_MODEL_ID,
            true,
            true,
            Some(SENSEVOICE_SMALL_MODEL_ID.into()),
        );
        assert_eq!(
            reload,
            PostUninstallAction::ReloadSharedCache(QWEN_MODEL_ID.into())
        );

        // 3. Active model with fallback installed switches selection atomically
        let switch = plan_post_uninstall(
            QWEN_MODEL_ID,
            true,
            false,
            Some(SENSEVOICE_SMALL_MODEL_ID.into()),
        );
        assert_eq!(
            switch,
            PostUninstallAction::SwitchToFallback(SENSEVOICE_SMALL_MODEL_ID.into())
        );
        apply_post_uninstall_prefs(&mut prefs, &switch, &path).unwrap();
        assert_eq!(prefs.selected_model_id, SENSEVOICE_SMALL_MODEL_ID);
        assert_eq!(
            Preferences::load(&path).unwrap().selected_model_id,
            SENSEVOICE_SMALL_MODEL_ID
        );

        // 4. Uninstalling the last installed model transitions cleanly to unselected state
        let none_left = plan_post_uninstall(SENSEVOICE_SMALL_MODEL_ID, true, false, None);
        assert_eq!(none_left, PostUninstallAction::EnterNoModelState);
        apply_post_uninstall_prefs(&mut prefs, &none_left, &path).unwrap();
        assert!(prefs.selected_model_id.is_empty());
        let reloaded = Preferences::load(&path).unwrap();
        assert!(reloaded.selected_model_id.is_empty());
        assert_eq!(reloaded.schema_version, prefs.schema_version);

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
