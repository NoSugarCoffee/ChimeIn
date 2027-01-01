#[allow(dead_code, unused_imports)]
mod audio_toolkit;
mod capture;
#[allow(dead_code, unused_imports)]
mod engine_supervisor;
mod hud;
mod llm;
mod mac;
#[allow(dead_code)]
mod memory;
mod permissions;
mod theme;

use capture::{Action, Event, Input, LoadedEngine};
use chimein_core::{
    connections::{ConnectionProfile, ConnectionsStore, ConsentFeature, ProviderKind},
    dictionary::PersonalDictionary,
    i18n::{Locale, Strings},
    recovery::{DraftReason, RecoverySlotKind, RecoveryStore},
    registry::{ModelOrigin, ModelRegistry, ModelStatus, NEMOTRON_MODEL_ID, QWEN_MODEL_ID},
    session::{SessionEngine, StopReason},
    settings::{Preferences, ShortcutBinding},
};
use hud::{Hud, Overlay, Phase};
use llm::{PipelineOutput, RouteUsed};
use mac::{
    delivery::{self, Receipt},
    keychain, list_microphones,
    shortcuts::apply as apply_shortcuts_to_shell,
    Key,
};
use nsh_base::button;
use nsh_core::{
    desktop::WindowAttributes,
    element::desktop::{current_window, window as app_window},
    prelude::*,
};
use permissions::{MicAccess, PermissionCheck, Permissions};
use std::{
    collections::{HashMap, HashSet},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, OnceLock,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use theme::Palette;
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum NavTab {
    Dictation,
    Writing,
    Dictionary,
    Models,
    Privacy,
}

#[derive(Clone, Debug)]
struct MicInfo {
    id: String,
    name: String,
    is_default: bool,
}

struct DictEditorPayload {
    preferred: String,
    aliases: Vec<String>,
}

#[derive(Default)]
struct MenuState {
    strings: Strings,
    choice: Option<Locale>,
    status_line: String,
    recording: bool,
    failed_gen: Option<u64>,
    failed_preview: Option<String>,
    failed_uncertain: Option<bool>,
    success_gen: Option<u64>,
    success_preview: Option<String>,
}

enum PreviewRoute {
    Off,
    Pending(Option<(String, String)>),
    Field,
    Caption,
}

impl PreviewRoute {
    fn start(mode: Overlay, may_have_field: bool) -> Self {
        match mode {
            Overlay::Wave => Self::Off,
            Overlay::Live if may_have_field => Self::Pending(None),
            Overlay::Live => Self::Caption,
        }
    }

    fn layout(&self) -> Option<Overlay> {
        match self {
            Self::Off | Self::Field => Some(Overlay::Wave),
            Self::Caption => Some(Overlay::Live),
            Self::Pending(_) => None,
        }
    }

    fn preview(&mut self, id: u64, hud: &Hud, fixed: String, tail: String) {
        match self {
            Self::Off => {}
            Self::Pending(latest) => *latest = Some((fixed, tail)),
            Self::Field => delivery::preview(id, fixed + &tail),
            Self::Caption => hud.preview(&fixed, &tail),
        }
    }

    fn resolve(&mut self, id: u64, hud: &Hud, field: bool) {
        if let Self::Pending(latest) = self {
            let queued = latest.take();
            *self = if field { Self::Field } else { Self::Caption };
            hud.resolve(self.layout());
            if let Some((fixed, tail)) = queued {
                self.preview(id, hud, fixed, tail);
            }
        }
    }
}

enum Message {
    Key(Key),
    HoldPress(u64),
    HandsFreeToggle(u64),
    Timeout(u64),
    ExpireSlot(RecoverySlotKind, u64),
    Loaded(u64, Result<LoadedEngine, String>),
    Audio(u64, Event),
    TextProcessed {
        ticket: u64,
        output: PipelineOutput,
        draft_only: bool,
    },
    Demo,
    PracticeSample,
    Toggle,
    SwitchModel(String),
    ToggleLivePreview,
    CycleMicrophone,
    RecordShortcut {
        is_hands_free: bool,
    },
    ShortcutSaved {
        is_hands_free: bool,
        binding: Option<ShortcutBinding>,
    },
    CopySlot(RecoverySlotKind, u64),
    CopyOriginalRaw,
    DismissSlot(RecoverySlotKind, u64),
    CopyResult(RecoverySlotKind, u64, bool),
    Delivery(u64, Receipt),
    StartDownload(String),
    CancelDownload,
    DownloadProgress(String, u64, u64),
    DownloadFinished(String, Result<(), String>),
    DeleteManagedModel(String),
    RecheckPermissions,
    ExpirePermissionCheck(u64),
    PurgeAllDrafts,
    SelectTab(NavTab),
    SetLanguage(Option<Locale>),
    ShowMainWindow,
    MicsUpdated(Vec<MicInfo>),
    ToggleSmartOrg,
    ToggleProofreadEn,
    ToggleExplicitTranslate,
    CycleTranslationTarget,
    OpenConnectionEditor(Option<ConnectionProfile>),
    ConnectionSaved(ConnectionProfile),
    SetActiveConnection(Option<String>),
    TestConnection(String),
    TestConnectionDone(String, Result<(u128, String), String>),
    DeleteConnection(String),
    OpenDictionaryEditor,
    DictionaryEntrySaved(DictEditorPayload),
    DeleteDictionaryEntry(String),
    ToggleCloudConsent(ConsentFeature),
    RevokeAllCloudConsent,
}

static UI: OnceLock<UnboundedSender<Message>> = OnceLock::new();

fn send(msg: Message) {
    if let Some(tx) = UI.get() {
        let _ = tx.send(msg);
    }
}

fn detect_locale() -> Locale {
    if let Ok(env_lang) = std::env::var("CHIMEIN_LANG") {
        if !env_lang.is_empty() {
            return Locale::from_tag(&env_lang);
        }
    }
    Locale::from_tag(&mac::language())
}

fn truncate_preview(s: &str, max_chars: usize) -> String {
    let clean = s.replace(['\n', '\r'], " ");
    let mut out = String::new();
    for (i, ch) in clean.chars().enumerate() {
        if i >= max_chars {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

fn push_menu_state(
    strings: Strings,
    choice: Option<Locale>,
    status_line: &str,
    recording: bool,
    recovery: &RecoveryStore,
) {
    let snap = recovery.snapshot(Instant::now());
    let payload = MenuState {
        strings,
        choice,
        status_line: status_line.to_owned(),
        recording,
        failed_gen: snap.latest_failed.as_ref().map(|e| e.generation),
        failed_preview: snap
            .latest_failed
            .as_ref()
            .map(|e| truncate_preview(&e.text, 22)),
        failed_uncertain: snap
            .latest_failed
            .as_ref()
            .map(|e| e.reason == Some(DraftReason::Uncertain)),
        success_gen: snap.latest_succeeded.as_ref().map(|e| e.generation),
        success_preview: snap
            .latest_succeeded
            .as_ref()
            .map(|e| truncate_preview(&e.text, 22)),
    };
    mac::menu::update(payload);
}

fn schedule(after: Duration, msg: Message) {
    spawn(async move {
        timer(after).await;
        send(msg);
    });
}

fn spawn_model_load(load_gen: u64, model_id: String) {
    thread::spawn(move || {
        let res = capture::load_model(&model_id).map_err(|e| e.to_string());
        send(Message::Loaded(load_gen, res));
    });
}

fn spawn_model_download(model_id: String, cancel_flag: Arc<AtomicBool>) {
    thread::spawn(move || {
        let res = (|| -> anyhow::Result<()> {
            let reg = ModelRegistry::default_macos()?;
            let desc = reg
                .descriptor(&model_id)
                .ok_or_else(|| anyhow::anyhow!("Unknown model"))?;
            let url = desc.download_url();
            let mut child = Command::new("/usr/bin/curl")
                .args(["-fSL", "--retry", "2", &url])
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()?;
            let stdout = child
                .stdout
                .take()
                .ok_or_else(|| anyhow::anyhow!("Failed to read curl stream"))?;
            let mut last_report = Instant::now();
            let id_cb = model_id.clone();
            let staged = reg.stage_from_reader(&model_id, stdout, &cancel_flag, |done, total| {
                if last_report.elapsed() >= Duration::from_millis(120) || done == total {
                    last_report = Instant::now();
                    send(Message::DownloadProgress(id_cb.clone(), done, total));
                }
            });
            let _ = child.kill();
            let _ = child.wait();
            staged.map(|_| ())
        })();
        send(Message::DownloadFinished(
            model_id,
            res.map_err(|e| e.to_string()),
        ));
    });
}

fn text_route_summary(
    prefs: &Preferences,
    conns: &ConnectionsStore,
    is_zh: bool,
) -> (String, String) {
    let mut modes = Vec::new();
    if prefs.writing.smart_organization {
        modes.push(if is_zh { "智能整理" } else { "Organize" });
    }
    if prefs.writing.english_proofread {
        modes.push(if is_zh { "英文纠错" } else { "Proofread" });
    }
    if prefs.writing.explicit_translation {
        modes.push(if is_zh { "翻译" } else { "Translate" });
    }
    let active_modes = if modes.is_empty() {
        if is_zh {
            "原文直出 · 点击配置写作工具"
        } else {
            "Raw Passthrough · Configure Writing"
        }
        .to_owned()
    } else {
        modes.join(" · ")
    };

    let engine_title = match conns.active() {
        Some(c) if c.is_local_loopback() => {
            format!("{} ({}) ⇄", c.name, if is_zh { "本地" } else { "Local" })
        }
        Some(c) if prefs.privacy_consent.any_cloud_enabled() => format!("{} (BYOK) ⇄", c.name),
        Some(c) => {
            if is_zh {
                format!("{}（待隐私授权）", c.name)
            } else {
                format!("{} (Consent Off)", c.name)
            }
        }
        None if prefs.writing.smart_organization => {
            if is_zh {
                "本地规则整理 ⇄".into()
            } else {
                "Local Rules ⇄".into()
            }
        }
        None => {
            if is_zh {
                "原文直出 / BYOK ⇄".into()
            } else {
                "Raw / BYOK ⇄".into()
            }
        }
    };
    (engine_title, active_modes)
}

fn main() {
    if engine_supervisor::is_worker_invocation() {
        std::process::exit(engine_supervisor::run_worker());
    }
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!("ChimeIn {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    if std::env::args().any(|s| s == "--check-catalog") {
        capture::check_catalog().unwrap();
        return;
    }
    if std::env::args().any(|s| s == "--cycles") {
        capture::cycles().unwrap();
        return;
    }
    if std::env::args().any(|s| s == "--probe") {
        capture::probe().unwrap();
        return;
    }

    use nsh_platform_macos::{run_app, AppOptions, AppSource, Root};
    let background = std::env::args().any(|s| s == "--background");
    let _ = run_app(
        AppSource::Rust(
            Root::of::<App>()
                .capabilities_json(r#"{"application":true,"windows":{"overlay":true}}"#),
        ),
        AppOptions {
            title: "ChimeIn".into(),
            size: (700, 620),
            keep_alive_on_close: true,
            background,
            ..Default::default()
        },
    );
}

#[component]
pub fn App() -> impl IntoElement {
    let mut attrs = WindowAttributes::default();
    attrs.close_on_press = Some(false);
    app_window()
        .id("main")
        .title("ChimeIn")
        .default_size(size(px(700.0), px(620.0)))
        .attributes(attrs)
        .content(surface)
}

fn compute_keychain_set(conns: &ConnectionsStore) -> HashSet<String> {
    conns
        .connections
        .iter()
        .filter(|c| c.kind != ProviderKind::LocalOllama && keychain::get(&c.id).is_some())
        .map(|c| c.id.clone())
        .collect()
}

fn compute_model_statuses(s: Strings) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let reg = ModelRegistry::default_macos().ok();
    for id in [QWEN_MODEL_ID, NEMOTRON_MODEL_ID] {
        let label = match reg.as_ref().and_then(|r| r.status(id, false).ok()) {
            Some(ModelStatus::Ready {
                origin: ModelOrigin::Managed,
                ..
            }) => s.pick("已就绪 · ChimeIn 本地管理", "Ready · Managed locally"),
            Some(ModelStatus::Ready {
                origin: ModelOrigin::SharedCache,
                ..
            }) => s.pick("已就绪 · 复用本机缓存", "Ready · Shared local cache"),
            Some(ModelStatus::Corrupted { .. }) => {
                s.pick("校验失败 · 请重新下载", "Corrupted · Redownload")
            }
            _ => s.pick("未下载", "Not installed"),
        };
        out.insert(id.to_owned(), label.to_owned());
    }
    out
}

#[derive(Clone, Default, PartialEq)]
struct UiText {
    zh: String,
    en: String,
}

impl UiText {
    fn new(render: impl Fn(Strings) -> String) -> Self {
        Self {
            zh: render(Strings::new(Locale::ZhHans)),
            en: render(Strings::new(Locale::En)),
        }
    }

    fn label(render: fn(&Strings) -> &'static str) -> Self {
        Self::new(|s| render(&s).into())
    }

    fn render(&self, s: Strings) -> &str {
        s.pick(&self.zh, &self.en)
    }
}

fn localize_app_menu(s: Strings) {
    set_locale(nsh_core::platform::Locale::parse(s.pick("zh-Hans", "en")));
}

fn surface() -> impl IntoElement {
    let settings = current_window();
    let window = settings.clone();
    settings.on_close_press(move |_| window.hide());

    let dark = mac::dark();
    let pal = Palette::for_dark_mode(dark);

    let prefs_path = Preferences::default_path().ok();
    let conns_path = ConnectionsStore::default_path().ok();
    let dict_path = PersonalDictionary::default_path().ok();

    let initial_prefs = prefs_path
        .as_ref()
        .and_then(|p| Preferences::load(p).ok())
        .unwrap_or_default();
    let initial_conns = conns_path
        .as_ref()
        .and_then(|p| ConnectionsStore::load(p).ok())
        .unwrap_or_default();
    let initial_dict = dict_path
        .as_ref()
        .and_then(|p| PersonalDictionary::load(p).ok())
        .unwrap_or_default();

    let s = Strings::new(initial_prefs.ui_language.unwrap_or_else(detect_locale));
    let ui = signal((initial_prefs.ui_language, s));
    localize_app_menu(s);

    let tab = signal(NavTab::Dictation);
    let language_save_failed = signal(false);
    let status = signal(UiText::label(Strings::loading_model));
    let ready = signal(false);
    let active = signal(false);
    let finishing = signal(false);
    let energy = signal([0.0_f32; 24]);

    let selected_model = signal(initial_prefs.selected_model_id.clone());
    let live_preview = signal(initial_prefs.live_preview);
    let hold_label = signal(
        initial_prefs
            .hold_shortcut
            .as_ref()
            .map(|b| b.label.clone()),
    );
    let hands_free_label = signal(
        initial_prefs
            .hands_free_shortcut
            .as_ref()
            .map(|b| b.label.clone()),
    );
    let mic_label = signal(s.system_default_mic().to_owned());

    let (init_llm_title, init_llm_sub) =
        text_route_summary(&initial_prefs, &initial_conns, s.is_zh());
    let llm_route_title = signal(init_llm_title);
    let llm_route_sub = signal(init_llm_sub);

    let smart_org_on = signal(initial_prefs.writing.smart_organization);
    let proofread_en_on = signal(initial_prefs.writing.english_proofread);
    let translate_on = signal(initial_prefs.writing.explicit_translation);
    let translate_target = signal(initial_prefs.writing.translation_target.clone());
    let keychain_present_sig = signal(compute_keychain_set(&initial_conns));
    let model_status_sig = signal(compute_model_statuses(s));
    let connections_sig = signal(initial_conns.clone());
    let dictionary_sig = signal(initial_dict.clone());
    let consent_sig = signal(initial_prefs.privacy_consent.clone());
    let test_status = signal(UiText::default());
    let dict_notice = signal(UiText::default());

    let failed_text = signal(Option::<(u64, String, DraftReason)>::None);
    let success_text = signal(Option::<(u64, String)>::None);
    let original_raw_text = signal(Option::<String>::None);
    let download_state = signal(Option::<(String, u64, u64)>::None);
    let check = signal(PermissionCheck::new(Permissions::read()));

    let (tx, mut rx) = unbounded_channel();
    UI.set(tx).ok();

    mac::setup(capture::menu_icon_path(), s, initial_prefs.ui_language);
    apply_shortcuts_to_shell(&initial_prefs);

    thread::spawn(|| {
        send(Message::MicsUpdated(list_microphones()));
    });

    let startup_model = initial_prefs.selected_model_id.clone();
    spawn_model_load(1, startup_model);

    let showcase_mode = std::env::args().any(|a| a == "--showcase");

    let _task = spawn(async move {
        let mut prefs = initial_prefs;
        let mut conns = initial_conns;
        let mut dict = initial_dict;
        let mut current = None::<LoadedEngine>;
        let mut load_gen: u64 = 1;
        let mut model_loading = true;
        let mut showcase_pending = showcase_mode;
        let mut session = SessionEngine::default();
        let mut recovery = RecoveryStore::default();
        let hud = Hud::new(s.locale);
        let mut devices = Vec::new();
        let mut route = PreviewRoute::Off;
        let mut controller = None::<mpsc::Sender<Action>>;
        let mut held = false;
        let mut demo = false;
        let mut dl_cancel: Option<Arc<AtomicBool>> = None;
        let mut last_meter_ui = Instant::now() - Duration::from_secs(1);

        let sync_v11_ui = |p: &Preferences, c: &ConnectionsStore, d: &PersonalDictionary| {
            smart_org_on.set(p.writing.smart_organization);
            proofread_en_on.set(p.writing.english_proofread);
            translate_on.set(p.writing.explicit_translation);
            translate_target.set(p.writing.translation_target.clone());
            consent_sig.set(p.privacy_consent.clone());
            keychain_present_sig.set(compute_keychain_set(c));
            connections_sig.set(c.clone());
            dictionary_sig.set(d.clone());
            let (t, sub) = text_route_summary(p, c, ui.get_untracked().1.is_zh());
            llm_route_title.set(t);
            llm_route_sub.set(sub);
        };

        let update_menu = |line: &str, recording, recovery: &RecoveryStore| {
            let (choice, s) = ui.get_untracked();
            push_menu_state(s, choice, line, recording, recovery);
        };

        let sync_recovery_signals = |rec: &RecoveryStore, status_str: &str, is_active: bool| {
            let snap = rec.snapshot(Instant::now());
            failed_text.set(snap.latest_failed.map(|e| {
                (
                    e.generation,
                    e.text,
                    e.reason.unwrap_or(DraftReason::NotInserted),
                )
            }));
            success_text.set(snap.latest_succeeded.map(|e| (e.generation, e.text)));
            update_menu(status_str, is_active, rec);
        };

        while let Some(msg) = rx.recv().await {
            let now = Instant::now();
            let running = session.active();
            let id = session.id();
            let dark_now = mac::dark();

            let (_, s) = ui.get_untracked();
            let is_zh = s.is_zh();
            match msg {
                Message::SetLanguage(next) => {
                    language_save_failed.set(false);
                    if prefs.ui_language == next {
                        update_menu(status.get_untracked().render(s), running, &recovery);
                        continue;
                    }
                    let saved = prefs_path
                        .as_ref()
                        .is_some_and(|path| prefs.save_ui_language(path, next).is_ok());
                    if !saved {
                        update_menu(s.language_save_error(), running, &recovery);
                        language_save_failed.set(true);
                        continue;
                    }
                    let next_strings = Strings::new(next.unwrap_or_else(detect_locale));
                    ui.set((next, next_strings));
                    localize_app_menu(next_strings);
                    hud.set_locale(next_strings.locale);
                    chimein_macos::on_main(move |_| {
                        mac::practice::set_language(next_strings.is_zh())
                    });
                    mic_label.set(resolve_mic_label(&prefs, &devices, next_strings.is_zh()));
                    let (title, sub) = text_route_summary(&prefs, &conns, next_strings.is_zh());
                    llm_route_title.set(title);
                    llm_route_sub.set(sub);
                    model_status_sig.set(compute_model_statuses(next_strings));
                    update_menu(
                        status.get_untracked().render(next_strings),
                        running,
                        &recovery,
                    );
                }
                Message::SelectTab(t) => tab.set(t),
                Message::ShowMainWindow => {
                    settings.focus();
                }
                Message::MicsUpdated(mics) => {
                    mic_label.set(resolve_mic_label(&prefs, &mics, is_zh));
                    devices = mics;
                }
                Message::RecheckPermissions => {
                    let mut next = check.get_untracked();
                    let generation = next.recheck(Permissions::read);
                    check.set(next);
                    schedule(
                        Duration::from_secs(6),
                        Message::ExpirePermissionCheck(generation),
                    );
                }
                Message::ExpirePermissionCheck(generation) => {
                    check.update(|state| state.expire(generation));
                }
                Message::PurgeAllDrafts => {
                    recovery.purge_all();
                    original_raw_text.set(None);
                    sync_recovery_signals(&recovery, status.get_untracked().render(s), running);
                }

                Message::ToggleSmartOrg => {
                    prefs.writing.smart_organization = !prefs.writing.smart_organization;
                    if let Some(p) = &prefs_path {
                        let _ = prefs.save_atomic(p);
                    }
                    sync_v11_ui(&prefs, &conns, &dict);
                }
                Message::ToggleProofreadEn => {
                    prefs.writing.english_proofread = !prefs.writing.english_proofread;
                    if let Some(p) = &prefs_path {
                        let _ = prefs.save_atomic(p);
                    }
                    sync_v11_ui(&prefs, &conns, &dict);
                }
                Message::ToggleExplicitTranslate => {
                    prefs.writing.explicit_translation = !prefs.writing.explicit_translation;
                    if let Some(p) = &prefs_path {
                        let _ = prefs.save_atomic(p);
                    }
                    sync_v11_ui(&prefs, &conns, &dict);
                }
                Message::CycleTranslationTarget => {
                    prefs.writing.translation_target =
                        match prefs.writing.translation_target.as_str() {
                            "English" => "Simplified Chinese".into(),
                            "Simplified Chinese" => "Japanese".into(),
                            _ => "English".into(),
                        };
                    if let Some(p) = &prefs_path {
                        let _ = prefs.save_atomic(p);
                    }
                    sync_v11_ui(&prefs, &conns, &dict);
                }
                Message::OpenConnectionEditor(existing) => {
                    mac::dialogs::connection(is_zh, existing)
                }
                Message::ConnectionSaved(profile) => {
                    match conns.upsert(profile, &mut prefs.privacy_consent) {
                        Ok(()) => {
                            if let Some(p) = &conns_path {
                                let _ = conns.save_atomic(p);
                            }
                            if let Some(p) = &prefs_path {
                                let _ = prefs.save_atomic(p);
                            }
                            test_status.set(UiText::new(|s| s.pick(
                                        "连接已保存（云端权限默认关闭，请前往「隐私」按需授权）",
                                        "Connection saved (cloud consent remains off until enabled in Privacy)",
                                    )
                                    .into()));
                            sync_v11_ui(&prefs, &conns, &dict);
                        }
                        Err(e) => {
                            test_status
                                .set(UiText::new(|s| format!("{}: {e}", s.pick("错误", "Error"))));
                        }
                    }
                }
                Message::SetActiveConnection(next_id) => {
                    conns.set_active(next_id, &mut prefs.privacy_consent);
                    if let Some(p) = &conns_path {
                        let _ = conns.save_atomic(p);
                    }
                    if let Some(p) = &prefs_path {
                        let _ = prefs.save_atomic(p);
                    }
                    sync_v11_ui(&prefs, &conns, &dict);
                }
                Message::TestConnection(conn_id) => {
                    if let Some(profile) =
                        conns.connections.iter().find(|c| c.id == conn_id).cloned()
                    {
                        test_status.set(UiText::new(|s| {
                            s.pick(
                                "正在用固定样句测试连通性…",
                                "Testing reachability with fixed sample…",
                            )
                            .into()
                        }));
                        thread::spawn(move || {
                            let key = keychain::get(&profile.id);
                            let res = llm::test_connection(&profile, key.as_deref())
                                .map(|r| (r.elapsed_ms, r.preview))
                                .map_err(|e| e.to_string());
                            send(Message::TestConnectionDone(profile.name, res));
                        });
                    }
                }
                Message::TestConnectionDone(name, res) => match res {
                    Ok((ms, preview)) => {
                        test_status.set(UiText::new(|s| if s.is_zh() {
                            format!("{name} 连通正常 ({ms} ms · 返回 \"{preview}\") · 未授予文本上传权限")
                        } else {
                            format!("{name} reachable ({ms} ms · reply \"{preview}\") · No cloud consent granted")
                        }));
                    }
                    Err(e) => {
                        test_status.set(UiText::new(|s| {
                            format!("{name} · {}: {e}", s.pick("连接失败", "Failed"))
                        }));
                    }
                },
                Message::DeleteConnection(conn_id) => {
                    if conns.remove(&conn_id, &mut prefs.privacy_consent) {
                        keychain::delete(&conn_id);
                        if let Some(p) = &conns_path {
                            let _ = conns.save_atomic(p);
                        }
                        if let Some(p) = &prefs_path {
                            let _ = prefs.save_atomic(p);
                        }
                        test_status.set(UiText::new(|s| s.pick(
                                "已移除连接与钥匙串 Key，相关云端授权已自动撤销",
                                "Connection & Keychain key removed; dependent cloud consent revoked",
                            )
                            .into()));
                        sync_v11_ui(&prefs, &conns, &dict);
                    }
                }
                Message::OpenDictionaryEditor => mac::dialogs::dictionary(is_zh),
                Message::DictionaryEntrySaved(payload) => {
                    let ts = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map(|d| d.as_nanos())
                        .unwrap_or(0);
                    let entry_id = format!("term-{ts}");
                    match dict.upsert(entry_id, payload.preferred, payload.aliases) {
                        Ok(()) => {
                            if let Some(p) = &dict_path {
                                let _ = dict.save_atomic(p);
                            }
                            dict_notice.set(UiText::default());
                            sync_v11_ui(&prefs, &conns, &dict);
                        }
                        Err(e) => {
                            dict_notice.set(UiText::new(|s| {
                                format!("{}: {e}", s.pick("无法添加词条", "Could not add term"))
                            }));
                        }
                    }
                }
                Message::DeleteDictionaryEntry(entry_id) => {
                    if dict.remove(&entry_id) {
                        if let Some(p) = &dict_path {
                            let _ = dict.save_atomic(p);
                        }
                        dict_notice.set(UiText::default());
                        sync_v11_ui(&prefs, &conns, &dict);
                    }
                }
                Message::ToggleCloudConsent(feature) => {
                    if let Some(active_conn) = conns.active() {
                        if active_conn.requires_cloud_consent() {
                            let currently =
                                prefs.privacy_consent.is_authorized(feature, active_conn);
                            prefs.privacy_consent.set_feature_consent(
                                feature,
                                !currently,
                                active_conn,
                            );
                            if let Some(p) = &prefs_path {
                                let _ = prefs.save_atomic(p);
                            }
                            sync_v11_ui(&prefs, &conns, &dict);
                        }
                    }
                }
                Message::RevokeAllCloudConsent => {
                    prefs.privacy_consent.revoke_all();
                    if let Some(p) = &prefs_path {
                        let _ = prefs.save_atomic(p);
                    }
                    sync_v11_ui(&prefs, &conns, &dict);
                }

                Message::Loaded(gen, res) => {
                    if gen != load_gen {
                        continue;
                    }
                    model_loading = false;
                    match res {
                        Ok(loaded) => {
                            let id_loaded = loaded.model_id.clone();
                            let can_stream = loaded.capabilities.native_streaming;
                            current = Some(loaded);
                            selected_model.set(id_loaded.clone());
                            prefs.selected_model_id = id_loaded;
                            if !can_stream {
                                prefs.live_preview = false;
                                live_preview.set(false);
                            }
                            if let Some(p) = &prefs_path {
                                let _ = prefs.save_atomic(p);
                            }
                            ready.set(true);
                            status.set(UiText::label(Strings::ready));
                            update_menu(s.ready(), false, &recovery);
                            if showcase_pending {
                                showcase_pending = false;
                                spawn(async move {
                                    eprintln!("chimein-showcase: starting tab & HUD walkthrough");
                                    timer(Duration::from_millis(900)).await;
                                    for t in [
                                        NavTab::Writing,
                                        NavTab::Dictionary,
                                        NavTab::Models,
                                        NavTab::Privacy,
                                        NavTab::Dictation,
                                    ] {
                                        eprintln!("chimein-showcase: tab={t:?}");
                                        send(Message::SelectTab(t));
                                        timer(Duration::from_millis(700)).await;
                                    }
                                    eprintln!("chimein-showcase: demo-1 (current mode)");
                                    send(Message::Demo);
                                    timer(Duration::from_secs(7)).await;
                                    eprintln!("chimein-showcase: toggle-live-preview");
                                    send(Message::ToggleLivePreview);
                                    timer(Duration::from_secs(3)).await;
                                    eprintln!("chimein-showcase: demo-2 (alternate mode)");
                                    send(Message::Demo);
                                    timer(Duration::from_secs(7)).await;
                                    eprintln!("chimein-showcase: done");
                                });
                            }
                        }
                        Err(err) => {
                            eprintln!("chimein: load error: {err}");
                            if current.is_some() {
                                ready.set(true);
                                status.set(UiText::label(Strings::ready));
                            } else {
                                ready.set(false);
                                status.set(UiText::label(Strings::model_missing));
                            }
                            update_menu(status.get_untracked().render(s), false, &recovery);
                        }
                    }
                    model_status_sig.set(compute_model_statuses(s));
                }
                Message::SwitchModel(next_id) if !running => {
                    if let Ok(reg) = ModelRegistry::default_macos() {
                        match reg.status(&next_id, false) {
                            Ok(ModelStatus::Ready { .. }) => {
                                load_gen += 1;
                                model_loading = true;
                                ready.set(false);
                                status.set(UiText::label(Strings::switching_model));
                                spawn_model_load(load_gen, next_id);
                            }
                            _ => {
                                tab.set(NavTab::Models);
                                status.set(UiText::label(Strings::model_missing));
                            }
                        }
                    }
                }
                Message::ToggleLivePreview if !running => {
                    let want = !prefs.live_preview;
                    if want {
                        if let Ok(reg) = ModelRegistry::default_macos() {
                            if matches!(
                                reg.status(NEMOTRON_MODEL_ID, false),
                                Ok(ModelStatus::Ready { .. })
                            ) {
                                prefs.live_preview = true;
                                live_preview.set(true);
                                if prefs.selected_model_id != NEMOTRON_MODEL_ID {
                                    load_gen += 1;
                                    model_loading = true;
                                    ready.set(false);
                                    status.set(UiText::label(Strings::switching_model));
                                    spawn_model_load(load_gen, NEMOTRON_MODEL_ID.into());
                                }
                                if let Some(p) = &prefs_path {
                                    let _ = prefs.save_atomic(p);
                                }
                            } else {
                                tab.set(NavTab::Models);
                                status.set(UiText::new(|s| {
                                    s.pick(
                                        "请先在「模型」页确认并下载 Nemotron 3.5 (751 MB)",
                                        "Download Nemotron 3.5 (751 MB) in Models first",
                                    )
                                    .into()
                                }));
                            }
                        }
                    } else {
                        prefs.live_preview = false;
                        live_preview.set(false);
                        if prefs.selected_model_id != QWEN_MODEL_ID {
                            if let Ok(reg) = ModelRegistry::default_macos() {
                                if matches!(
                                    reg.status(QWEN_MODEL_ID, false),
                                    Ok(ModelStatus::Ready { .. })
                                ) {
                                    load_gen += 1;
                                    model_loading = true;
                                    ready.set(false);
                                    status.set(UiText::label(Strings::switching_model));
                                    spawn_model_load(load_gen, QWEN_MODEL_ID.into());
                                }
                            }
                        }
                        if let Some(p) = &prefs_path {
                            let _ = prefs.save_atomic(p);
                        }
                    }
                }
                Message::CycleMicrophone if !running => {
                    let mics = list_microphones();
                    let next = match &prefs.microphone_id {
                        None => mics.first().map(|m| m.id.clone()),
                        Some(cur) => {
                            let idx = mics.iter().position(|m| &m.id == cur);
                            match idx {
                                Some(i) if i + 1 < mics.len() => Some(mics[i + 1].id.clone()),
                                _ => None,
                            }
                        }
                    };
                    prefs.microphone_id = next;
                    mic_label.set(resolve_mic_label(&prefs, &mics, is_zh));
                    devices = mics;
                    if let Some(p) = &prefs_path {
                        let _ = prefs.save_atomic(p);
                    }
                }
                Message::RecordShortcut { is_hands_free } if !running => {
                    mac::shortcuts::record(is_hands_free, is_zh);
                }
                Message::ShortcutSaved {
                    is_hands_free,
                    binding: parsed,
                } if !running => {
                    let update_res = if is_hands_free {
                        prefs.set_hands_free_shortcut(parsed)
                    } else {
                        prefs.set_hold_shortcut(parsed)
                    };
                    if update_res.is_ok() {
                        if let Some(p) = &prefs_path {
                            let _ = prefs.save_atomic(p);
                        }
                        apply_shortcuts_to_shell(&prefs);
                        hold_label.set(prefs.hold_shortcut.as_ref().map(|b| b.label.clone()));
                        hands_free_label
                            .set(prefs.hands_free_shortcut.as_ref().map(|b| b.label.clone()));
                    }
                }
                Message::StartDownload(model_id) => {
                    if dl_cancel.is_none() {
                        let cancel = Arc::new(AtomicBool::new(false));
                        dl_cancel = Some(cancel.clone());
                        download_state.set(Some((model_id.clone(), 0, 1)));
                        spawn_model_download(model_id, cancel);
                    }
                }
                Message::CancelDownload => {
                    if let Some(flag) = dl_cancel.take() {
                        flag.store(true, Ordering::Relaxed);
                    }
                    download_state.set(None);
                }
                Message::DownloadProgress(model_id, done, total) => {
                    download_state.set(Some((model_id, done, total.max(1))));
                }
                Message::DownloadFinished(model_id, res) => {
                    dl_cancel = None;
                    download_state.set(None);
                    model_status_sig.set(compute_model_statuses(s));
                    match res {
                        Ok(()) => {
                            status.set(UiText::new(|s| {
                                s.pick("模型下载并校验完成", "Model downloaded and verified")
                                    .into()
                            }));
                            if current.is_none() {
                                load_gen += 1;
                                model_loading = true;
                                spawn_model_load(load_gen, model_id);
                            }
                        }
                        Err(e) => {
                            status.set(UiText::new(|s| {
                                format!("{}: {e}", s.pick("下载失败", "Download failed"))
                            }));
                        }
                    }
                }
                Message::DeleteManagedModel(model_id) if !running => {
                    if let Ok(reg) = ModelRegistry::default_macos() {
                        let _ = reg.remove_managed(&model_id);
                        model_status_sig.set(compute_model_statuses(s));
                    }
                }
                Message::Key(Key::Purge) => {
                    if running {
                        session.cancel();
                        route = PreviewRoute::Off;
                        delivery::cancel(id);
                        if let Some(tx) = controller.take() {
                            let _ = tx.send(Action::Cancel);
                        }
                        if let Some(eng) = &current {
                            eng.supervisor.cancel();
                        }
                        active.set(false);
                        held = false;
                    }
                    recovery.purge_all();
                    original_raw_text.set(None);
                    sync_recovery_signals(&recovery, s.ready(), false);
                }
                Message::Key(Key::MicLost) => {
                    if running && session.stop(StopReason::MicDisconnected, now) {
                        if let Some(tx) = controller.take() {
                            let _ = tx.send(Action::Cancel);
                        }
                        session.cancel();
                        delivery::cancel(id);
                        active.set(false);
                        held = false;
                        hud.phase(Phase::Failed, dark_now);
                    }
                    let mics = list_microphones();
                    mic_label.set(resolve_mic_label(&prefs, &mics, is_zh));
                    devices = mics;
                    status.set(UiText::label(Strings::mic_unavailable));
                    update_menu(s.mic_unavailable(), false, &recovery);
                }
                Message::Key(Key::Protected) if !running => {
                    hud.phase(Phase::Protected, dark_now);
                    status.set(UiText::label(Strings::protected_input));
                }
                Message::Key(Key::NeedsAccess) if !running => {
                    check.update(|state| state.set_ax(false));
                    hud.phase(Phase::NeedsAccess, dark_now);
                    status.set(UiText::label(Strings::needs_accessibility));
                }
                Message::Key(Key::MicGranted) => {
                    check.update(|state| state.set_mic(MicAccess::Granted));
                    status.set(UiText::new(|s| {
                        s.pick(
                            "已获得麦克风权限，请再次触发听写",
                            "Microphone granted · Ready",
                        )
                        .into()
                    }));
                }
                Message::Key(Key::MicDenied) => {
                    check.update(|state| state.set_mic(MicAccess::Denied));
                    status.set(UiText::label(Strings::mic_unavailable));
                }
                Message::ExpireSlot(kind, gen) => {
                    if recovery.expire_generation(kind, gen) {
                        sync_recovery_signals(&recovery, status.get_untracked().render(s), running);
                    }
                }
                Message::CopySlot(kind, gen) => {
                    if let Some(text) = recovery.text_for_copy(kind, gen, now) {
                        mac::copy(text.to_owned(), kind, gen);
                    }
                }
                Message::CopyOriginalRaw => {
                    if let Some(raw) = original_raw_text.get_untracked() {
                        mac::copy(raw, RecoverySlotKind::RecentSuccess, 0);
                    }
                }
                Message::CopyResult(kind, gen, ok) => {
                    if gen == 0 || recovery.matches_generation(kind, gen, now) {
                        if ok {
                            status.set(UiText::label(Strings::copied));
                            hud.phase(Phase::Copied, dark_now);
                        } else {
                            status.set(UiText::label(Strings::copy_failed));
                            hud.phase(Phase::CopyFailed, dark_now);
                        }
                    }
                }
                Message::DismissSlot(kind, gen) => {
                    if recovery.dismiss(kind, gen) {
                        sync_recovery_signals(&recovery, status.get_untracked().render(s), running);
                    }
                }
                Message::Timeout(ticket) if ticket == id && running => {
                    delivery::cancel(id);
                    if session.awaiting_receipt() {
                        send(Message::Delivery(id, Receipt::Uncertain));
                    } else {
                        session.cancel();
                        route = PreviewRoute::Off;
                        held = false;
                        if let Some(tx) = controller.take() {
                            let _ = tx.send(Action::Cancel);
                        }
                        if let Some(eng) = &current {
                            eng.supervisor.cancel();
                        }
                        active.set(false);
                        status.set(UiText::label(Strings::timeout_no_write));
                        hud.phase(Phase::Failed, dark_now);
                        update_menu(s.timeout_no_write(), false, &recovery);
                    }
                }
                Message::Delivery(ticket, result) if ticket == id && running => {
                    if matches!(result, Receipt::Field | Receipt::Caption) {
                        if session.accepts_audio(ticket) {
                            route.resolve(id, &hud, result == Receipt::Field);
                        }
                        continue;
                    }
                    if !session.awaiting_receipt() {
                        if matches!(
                            result,
                            Receipt::Denied | Receipt::Interrupted | Receipt::Cancelled
                        ) {
                            session.cancel();
                            route = PreviewRoute::Off;
                            delivery::cancel(id);
                            if let Some(tx) = controller.take() {
                                let _ = tx.send(Action::Cancel);
                            }
                            if let Some(eng) = &current {
                                eng.supervisor.cancel();
                            }
                            held = false;
                            active.set(false);
                            let (lbl, ph): (fn(&Strings) -> &'static str, Phase) = match result {
                                Receipt::Denied => (Strings::protected_input, Phase::Protected),
                                Receipt::Cancelled => (Strings::cancelled, Phase::Cancelled),
                                _ => (Strings::check_original_field, Phase::CheckTarget),
                            };
                            status.set(UiText::label(lbl));
                            hud.phase(ph, dark_now);
                            update_menu(lbl(&s), false, &recovery);
                        }
                        continue;
                    }
                    let Some((text, draft_only)) = session.ack(ticket) else {
                        continue;
                    };
                    active.set(false);
                    held = false;
                    route = PreviewRoute::Off;

                    let (lbl, ph): (fn(&Strings) -> &'static str, Phase) = if draft_only {
                        let gen = recovery.record_failed(id, text, DraftReason::DurationLimit, now);
                        schedule(
                            chimein_core::recovery::FAILED_DRAFT_TTL,
                            Message::ExpireSlot(RecoverySlotKind::FailedDraft, gen),
                        );
                        (Strings::duration_cap_draft, Phase::DurationCapped)
                    } else {
                        match result {
                            Receipt::Entered => {
                                let gen = recovery.record_succeeded(id, text, now);
                                schedule(
                                    chimein_core::recovery::SUCCEEDED_RESULT_TTL,
                                    Message::ExpireSlot(RecoverySlotKind::RecentSuccess, gen),
                                );
                                (Strings::inserted, Phase::Done)
                            }
                            Receipt::Local => {
                                let gen = recovery.record_succeeded(id, text, now);
                                schedule(
                                    chimein_core::recovery::SUCCEEDED_RESULT_TTL,
                                    Message::ExpireSlot(RecoverySlotKind::RecentSuccess, gen),
                                );
                                (Strings::local_done, Phase::Done)
                            }
                            Receipt::Draft => {
                                let gen =
                                    recovery.record_failed(id, text, DraftReason::NotInserted, now);
                                schedule(
                                    chimein_core::recovery::FAILED_DRAFT_TTL,
                                    Message::ExpireSlot(RecoverySlotKind::FailedDraft, gen),
                                );
                                (Strings::not_inserted_draft, Phase::DraftOnly)
                            }
                            Receipt::Denied => (Strings::protected_input, Phase::Protected),
                            Receipt::Cancelled => (Strings::cancelled, Phase::Cancelled),
                            _ => {
                                let gen =
                                    recovery.record_failed(id, text, DraftReason::Uncertain, now);
                                schedule(
                                    chimein_core::recovery::FAILED_DRAFT_TTL,
                                    Message::ExpireSlot(RecoverySlotKind::FailedDraft, gen),
                                );
                                (Strings::check_original_field, Phase::CheckTarget)
                            }
                        }
                    };
                    status.set(UiText::label(lbl));
                    hud.phase(ph, dark_now);
                    sync_recovery_signals(&recovery, lbl(&s), false);
                }
                Message::Key(Key::Cancel) if session.awaiting_receipt() => {
                    delivery::cancel(id);
                    status.set(UiText::label(Strings::verifying_write));
                }
                Message::Key(Key::Cancel) if running => {
                    let transcribing = !session.recording();
                    session.cancel();
                    route = PreviewRoute::Off;
                    delivery::cancel(id);
                    energy.set([0.0; 24]);
                    if let Some(tx) = controller.take() {
                        let _ = tx.send(Action::Cancel);
                    }
                    if transcribing {
                        if let Some(eng) = &current {
                            eng.supervisor.cancel();
                        }
                    }
                    active.set(false);
                    held = false;
                    status.set(UiText::label(Strings::cancelled));
                    hud.phase(Phase::Cancelled, dark_now);
                    update_menu(s.cancelled(), false, &recovery);
                }
                Message::Toggle | Message::Key(Key::Released) | Message::HandsFreeToggle(_)
                    if running =>
                {
                    if matches!(msg, Message::Key(Key::Released)) && !held {
                        continue;
                    }
                    if !session.stop(StopReason::UserRelease, now) {
                        continue;
                    }
                    if let Some(tx) = &controller {
                        let _ = tx.send(Action::Stop);
                    }
                    held = false;
                    finishing.set(true);
                    schedule(session.remaining(now), Message::Timeout(id));
                }
                Message::Demo
                | Message::PracticeSample
                | Message::Toggle
                | Message::HoldPress(_)
                | Message::HandsFreeToggle(_)
                    if !running =>
                {
                    debug_assert!(recovery.can_start_next_session());
                    let Some(loaded) = current.as_ref() else {
                        status.set(if model_loading {
                            UiText::label(Strings::loading_model)
                        } else {
                            UiText::label(Strings::model_missing)
                        });
                        continue;
                    };
                    let practice_sample = matches!(msg, Message::PracticeSample);
                    demo = practice_sample || matches!(msg, Message::Demo);
                    if !demo {
                        let access = mac::mic_permission(true);
                        check.update(|state| state.set_mic(access));
                        match access {
                            MicAccess::NotAsked => {
                                status.set(UiText::new(|s| {
                                    s.pick("等待麦克风授权…", "Waiting for microphone permission…")
                                        .into()
                                }));
                                continue;
                            }
                            MicAccess::Denied | MicAccess::Restricted | MicAccess::Unknown => {
                                status.set(UiText::label(Strings::mic_unavailable));
                                hud.phase(Phase::Failed, dark_now);
                                continue;
                            }
                            MicAccess::Granted => {}
                        }
                    }
                    let Some(new_id) = session.begin() else {
                        continue;
                    };
                    held = matches!(msg, Message::HoldPress(_));
                    let token = match msg {
                        Message::HoldPress(t) | Message::HandsFreeToggle(t) => t,
                        _ => 0,
                    };
                    let external_or_practice = token != 0 || practice_sample;
                    let can_stream = loaded.capabilities.native_streaming;
                    let overlay_mode = if prefs.live_preview && can_stream {
                        Overlay::Live
                    } else {
                        Overlay::Wave
                    };

                    let (tx_ctrl, control) = mpsc::channel();
                    controller = Some(tx_ctrl);
                    energy.set([0.0; 24]);
                    finishing.set(false);
                    active.set(true);
                    status.set(UiText::label(Strings::preparing));
                    update_menu(s.listening(), true, &recovery);

                    delivery::start(
                        new_id,
                        overlay_mode == Overlay::Live,
                        token,
                        practice_sample,
                    );
                    route = PreviewRoute::start(overlay_mode, external_or_practice);
                    hud.begin(route.layout(), dark_now);

                    let sup = loaded.supervisor.clone();
                    let streaming = overlay_mode == Overlay::Live;
                    let source = if demo { Input::Demo } else { Input::Microphone };
                    thread::spawn(move || {
                        let notify = Arc::new(move |ev| send(Message::Audio(new_id, ev)));
                        if let Err(e) = capture::run(&sup, streaming, source, control, notify) {
                            send(Message::Audio(new_id, Event::Failed(e.to_string())));
                        }
                    });
                }
                Message::TextProcessed {
                    ticket,
                    output,
                    draft_only,
                } if ticket == id && running && !session.awaiting_receipt() => {
                    if output.changed {
                        original_raw_text.set(Some(output.original_raw.clone()));
                    } else {
                        original_raw_text.set(None);
                    }
                    if let RouteUsed::FallbackRaw(ref reason) = output.route_used {
                        eprintln!("chimein: text processor fallback to raw/local: {reason}");
                    }
                    if matches!(route, PreviewRoute::Caption) {
                        hud.preview(&output.final_text, "");
                    }
                    let deadline = now + session.remaining(now);
                    let Some((submitted, session_draft_only)) = session.submit(output.final_text)
                    else {
                        continue;
                    };
                    controller = None;
                    if draft_only || session_draft_only {
                        delivery::cancel(id);
                        if let Some((final_text, _)) = session.ack(id) {
                            active.set(false);
                            route = PreviewRoute::Off;
                            let gen = recovery.record_failed(
                                id,
                                final_text,
                                DraftReason::DurationLimit,
                                now,
                            );
                            schedule(
                                chimein_core::recovery::FAILED_DRAFT_TTL,
                                Message::ExpireSlot(RecoverySlotKind::FailedDraft, gen),
                            );
                            status.set(UiText::label(Strings::duration_cap_draft));
                            hud.phase(Phase::DurationCapped, dark_now);
                            sync_recovery_signals(&recovery, s.duration_cap_draft(), false);
                        }
                    } else {
                        status.set(UiText::label(Strings::verifying_write));
                        delivery::finish(id, submitted.to_owned(), deadline);
                    }
                }
                Message::Audio(ticket, ev) if session.accepts_audio(ticket) => match ev {
                    Event::Ready => {
                        hud.ready();
                        let lbl: fn(&Strings) -> &'static str = if demo {
                            Strings::sample_playback
                        } else {
                            Strings::listening
                        };
                        status.set(UiText::label(lbl));
                    }
                    Event::Meter(v) if session.recording() => {
                        hud.meter(v);
                        if tab.get_untracked() == NavTab::Dictation
                            && last_meter_ui.elapsed() >= Duration::from_millis(60)
                        {
                            last_meter_ui = Instant::now();
                            let mut bars = energy.get_untracked();
                            bars.rotate_left(1);
                            bars[23] = v;
                            energy.set(bars);
                        }
                    }
                    Event::Meter(_) => {}
                    Event::Preview(fixed, tail) => {
                        if session.recording() {
                            route.preview(id, &hud, fixed, tail);
                        }
                    }
                    Event::DurationWarning => {
                        status.set(UiText::label(Strings::warning_10s));
                        hud.phase(Phase::DurationWarning, dark_now);
                    }
                    Event::DurationCapped => {
                        let _ = session.stop(StopReason::DurationCap, now);
                        held = false;
                        finishing.set(true);
                        status.set(UiText::label(Strings::duration_cap_draft));
                    }
                    Event::Finishing => {
                        let auto_stop = session.recording();
                        if !session.finishing(now) {
                            continue;
                        }
                        held = false;
                        if auto_stop {
                            schedule(session.remaining(now), Message::Timeout(id));
                        }
                        status.set(UiText::label(Strings::transcribing));
                        finishing.set(true);
                        hud.phase(Phase::Finishing, dark_now);
                    }
                    Event::Done {
                        text: raw_text,
                        draft_only,
                    } => {
                        let writing_cfg = prefs.writing.clone();
                        let dict_snap = dict.clone();
                        let conn_snap = conns.active().cloned();
                        let consent_snap = prefs.privacy_consent.clone();
                        thread::spawn(move || {
                            let out = llm::run_v11_pipeline(
                                &raw_text,
                                &writing_cfg,
                                &dict_snap,
                                conn_snap.as_ref(),
                                &consent_snap,
                                keychain::get,
                            );
                            send(Message::TextProcessed {
                                ticket,
                                output: out,
                                draft_only,
                            });
                        });
                    }
                    Event::SilentExit => {
                        session.cancel();
                        held = false;
                        controller = None;
                        delivery::cancel(id);
                        active.set(false);
                        status.set(UiText::label(Strings::no_speech));
                        hud.phase(Phase::SilentExit, dark_now);
                        update_menu(s.ready(), false, &recovery);
                    }
                    Event::Failed(reason) => {
                        session.cancel();
                        held = false;
                        controller = None;
                        delivery::cancel(id);
                        eprintln!("chimein: capture failed: {reason}");
                        active.set(false);
                        status.set(UiText::label(Strings::mic_unavailable));
                        hud.phase(Phase::Failed, dark_now);
                        update_menu(s.mic_unavailable(), false, &recovery);
                    }
                    Event::Cancelled => {
                        session.cancel();
                        held = false;
                        controller = None;
                        delivery::cancel(id);
                        active.set(false);
                        status.set(UiText::label(Strings::cancelled));
                        hud.phase(Phase::Cancelled, dark_now);
                        update_menu(s.cancelled(), false, &recovery);
                    }
                },
                _ => {}
            }
        }
    });

    let nav_pill = move |target: NavTab, label: &'static str| {
        button()
            .on_press(move || send(Message::SelectTab(target)))
            .px_3()
            .py_1()
            .rounded_full()
            .bg(move || {
                if tab.get() == target {
                    rgb(pal.accent_tonal)
                } else {
                    rgb(pal.surface_rail)
                }
            })
            .child(
                text(label)
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(move || {
                        if tab.get() == target {
                            rgb(pal.accent_on_tonal)
                        } else {
                            rgb(pal.text_secondary)
                        }
                    }),
            )
    };

    let header = dynamic(move || {
        let (_, s) = ui.get();
        view()
            .flex_row()
            .flex_wrap()
            .gap_2()
            .items_center()
            .justify_between()
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        text("ChimeIn")
                            .text_size(px(20.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(pal.text_primary)),
                    )
                    .child(
                        view()
                            .px_2()
                            .py_1()
                            .rounded_full()
                            .bg(rgb(pal.accent_tonal))
                            .child(
                                text(s.product_milestone())
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(pal.accent_on_tonal)),
                            ),
                    ),
            )
            .child(
                view()
                    .flex_row()
                    .gap_1()
                    .p_1()
                    .rounded_full()
                    .bg(rgb(pal.surface_rail))
                    .border_1()
                    .border_color(rgb(pal.border_subtle))
                    .child(nav_pill(NavTab::Dictation, s.dictation_tab()))
                    .child(nav_pill(NavTab::Writing, s.writing_tab()))
                    .child(nav_pill(NavTab::Dictionary, s.dictionary_tab()))
                    .child(nav_pill(NavTab::Models, s.models_tab()))
                    .child(nav_pill(NavTab::Privacy, s.privacy_tab())),
            )
    });

    let make_meter = move || {
        let mut meter = view()
            .h(px(34.0))
            .items_center()
            .flex_row()
            .justify_between()
            .px_2();
        for i in 0..24 {
            meter = meter.child(
                view()
                    .w(px(3.5))
                    .rounded_full()
                    .h(move || px(4.0 + energy.with(|a| a[i].clamp(0.0, 1.0)) * 26.0))
                    .bg(move || {
                        if active.get() {
                            if i == 11 || i == 12 {
                                rgb(pal.status_local)
                            } else {
                                rgb(pal.accent_primary)
                            }
                        } else {
                            rgb(pal.border_card)
                        }
                    }),
            );
        }
        meter
    };

    let make_dictation_view = move || {
        let (_, s) = ui.get();
        let is_zh = s.is_zh();
        view()
            .flex_1()
            .gap_3()
            .child(
                view()
                    .flex_row()
                    .gap_3()
                    .child(
                        button()
                            .flex_1()
                            .on_press(move || {
                                let next = if selected_model.get_untracked() == QWEN_MODEL_ID {
                                    NEMOTRON_MODEL_ID
                                } else {
                                    QWEN_MODEL_ID
                                };
                                send(Message::SwitchModel(next.into()));
                            })
                            .disabled(move || active.get())
                            .rounded_2xl()
                            .p_3()
                            .bg(rgb(pal.surface_container_high))
                            .border_1()
                            .border_color(rgb(pal.border_card))
                            .child(
                                view()
                                    .gap_1()
                                    .child(
                                        text(s.speech_model_label())
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(pal.accent_on_tonal)),
                                    )
                                    .child(
                                        text(move || {
                                            if selected_model.get() == NEMOTRON_MODEL_ID {
                                                "Nemotron 3.5 Streaming ⇄"
                                            } else {
                                                s.pick("Qwen3-ASR 0.6B（整句）⇄", "Qwen3-ASR 0.6B (Batch) ⇄")
                                            }
                                        })
                                        .text_size(px(13.5))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(rgb(pal.text_primary)),
                                    ),
                            ),
                    )
                    .child(
                        button()
                            .flex_1()
                            .on_press(|| send(Message::SelectTab(NavTab::Writing)))
                            .rounded_2xl()
                            .p_3()
                            .bg(rgb(pal.surface_card_elevated))
                            .border_1()
                            .border_color(rgb(pal.border_card))
                            .child(
                                view()
                                    .gap_1()
                                    .child(
                                        text(s.text_model_active_label())
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(pal.accent_primary)),
                                    )
                                    .child(
                                        text(move || llm_route_title.get())
                                            .text_size(px(13.5))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(rgb(pal.text_primary)),
                                    )
                                    .child(
                                        text(move || llm_route_sub.get())
                                            .text_size(px(11.0))
                                            .text_color(rgb(pal.text_secondary)),
                                    ),
                            ),
                    ),
            )
            .child(
                view()
                    .flex_1()
                    .rounded_2xl()
                    .p_4()
                    .bg(rgb(pal.surface_card))
                    .border_1()
                    .border_color(rgb(pal.border_card))
                    .gap_3()
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                text(move || status.get().render(s).to_owned())
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(pal.accent_primary)),
                            )
                            .child(
                                view()
                                    .flex_row()
                                    .gap_2()
                                    .child(
                                        button()
                                            .on_press(mac::practice::open)
                                            .disabled(move || active.get() || !ready.get())
                                            .px_3()
                                            .py_1()
                                            .rounded_full()
                                            .bg(rgb(pal.surface_card_elevated))
                                            .border_1()
                                            .border_color(rgb(pal.border_subtle))
                                            .child(
                                                text(s.practice_window())
                                                    .text_size(px(12.0))
                                                    .text_color(rgb(pal.text_primary)),
                                            ),
                                    )
                                    .child(
                                        button()
                                            .on_press(move || mac::dialogs::cross_app(is_zh))
                                            .px_3()
                                            .py_1()
                                            .rounded_full()
                                            .bg(rgb(pal.surface_card_elevated))
                                            .border_1()
                                            .border_color(rgb(pal.border_subtle))
                                            .child(
                                                text(s.cross_app_setup())
                                                    .text_size(px(12.0))
                                                    .text_color(rgb(pal.text_primary)),
                                            ),
                                    ),
                            ),
                    )
                    .child(
                        scroll().flex_1().child(
                            view()
                                .gap_2()
                                .child(when(move || failed_text.get().is_some(), move || {
                                    view()
                                        .rounded_xl()
                                        .p_3()
                                        .bg(rgb(pal.status_recovery_bg))
                                        .border_1()
                                        .border_color(rgb(pal.border_subtle))
                                        .gap_1()
                                        .child(
                                            view()
                                                .flex_row()
                                                .items_center()
                                                .justify_between()
                                                .child(
                                                    text(move || match failed_text.get() {
                                                        Some((_, _, DraftReason::Uncertain)) => {
                                                            s.check_original_field()
                                                        }
                                                        Some((_, _, DraftReason::DurationLimit)) => {
                                                            s.duration_cap_draft()
                                                        }
                                                        Some(_) => s.latest_failed_title(),
                                                        None => "",
                                                    })
                                                    .text_size(px(11.5))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(rgb(pal.status_recovery)),
                                                )
                                                .child(
                                                    view()
                                                        .flex_row()
                                                        .gap_2()
                                                        .child(
                                                            button()
                                                                .on_press(move || {
                                                                    if let Some((g, _, _)) =
                                                                        failed_text.get_untracked()
                                                                    {
                                                                        send(Message::CopySlot(
                                                                            RecoverySlotKind::FailedDraft,
                                                                            g,
                                                                        ));
                                                                    }
                                                                })
                                                                .child(
                                                                    text(s.copy_btn())
                                                                        .text_size(px(12.0))
                                                                        .text_color(rgb(
                                                                            pal.status_recovery,
                                                                        )),
                                                                ),
                                                        )
                                                        .child(
                                                            button()
                                                                .on_press(move || {
                                                                    if let Some((g, _, _)) =
                                                                        failed_text.get_untracked()
                                                                    {
                                                                        send(Message::DismissSlot(
                                                                            RecoverySlotKind::FailedDraft,
                                                                            g,
                                                                        ));
                                                                    }
                                                                })
                                                                .child(
                                                                    text(s.dismiss_btn())
                                                                        .text_size(px(12.0))
                                                                        .text_color(rgb(
                                                                            pal.text_secondary,
                                                                        )),
                                                                ),
                                                        ),
                                                ),
                                        )
                                        .child(
                                            text(move || {
                                                failed_text
                                                    .get()
                                                    .map(|(_, t, _)| t)
                                                    .unwrap_or_default()
                                            })
                                            .text_size(px(14.5))
                                            .text_color(rgb(pal.text_primary)),
                                        )
                                }))
                                .child(
                                    view()
                                        .gap_1()
                                        .child(
                                            view()
                                                .flex_row()
                                                .items_center()
                                                .justify_between()
                                                .child(
                                                    text(move || {
                                                        if success_text.get().is_some() {
                                                            s.latest_success_title()
                                                        } else {
                                                            ""
                                                        }
                                                    })
                                                    .text_size(px(11.5))
                                                    .text_color(rgb(pal.text_secondary)),
                                                )
                                                .child(
                                                    view()
                                                        .flex_row()
                                                        .gap_2()
                                                        .child(
                                                            button()
                                                                .on_press(move || {
                                                                    if let Some((g, _)) =
                                                                        success_text.get_untracked()
                                                                    {
                                                                        send(Message::CopySlot(
                                                                            RecoverySlotKind::RecentSuccess,
                                                                            g,
                                                                        ));
                                                                    }
                                                                })
                                                                .disabled(move || {
                                                                    success_text.get().is_none()
                                                                })
                                                                .child(
                                                                    text(s.copy_btn())
                                                                        .text_size(px(12.0))
                                                                        .text_color(rgb(
                                                                            pal.accent_primary,
                                                                        )),
                                                                ),
                                                        )
                                                        .child(
                                                            button()
                                                                .on_press(move || {
                                                                    if let Some((g, _)) =
                                                                        success_text.get_untracked()
                                                                    {
                                                                        send(Message::DismissSlot(
                                                                            RecoverySlotKind::RecentSuccess,
                                                                            g,
                                                                        ));
                                                                    }
                                                                })
                                                                .disabled(move || {
                                                                    success_text.get().is_none()
                                                                })
                                                                .child(
                                                                    text(s.dismiss_btn())
                                                                        .text_size(px(12.0))
                                                                        .text_color(rgb(
                                                                            pal.text_secondary,
                                                                        )),
                                                                ),
                                                        ),
                                                ),
                                        )
                                        .child(
                                            text(move || {
                                                success_text
                                                    .get()
                                                    .map(|(_, t)| t)
                                                    .unwrap_or_else(|| {
                                                        s.empty_placeholder().to_owned()
                                                    })
                                            })
                                            .text_size(px(15.5))
                                            .text_color(move || {
                                                if success_text.get().is_some() {
                                                    rgb(pal.text_primary)
                                                } else {
                                                    rgb(pal.text_secondary)
                                                }
                                            }),
                                        ),
                                )
                                .child(when(
                                    move || original_raw_text.get().is_some(),
                                    move || {
                                        view()
                                            .rounded_xl()
                                            .p_2()
                                            .bg(rgb(pal.surface_card_elevated))
                                            .border_1()
                                            .border_color(rgb(pal.border_subtle))
                                            .gap_1()
                                            .child(
                                                view()
                                                    .flex_row()
                                                    .items_center()
                                                    .justify_between()
                                                    .child(
                                                        text(s.original_transcript_label())
                                                            .text_size(px(11.0))
                                                            .text_color(rgb(pal.text_secondary)),
                                                    )
                                                    .child(
                                                        button()
                                                            .on_press(|| {
                                                                send(Message::CopyOriginalRaw)
                                                            })
                                                            .child(
                                                                text(s.pick("复制原文", "Copy Original"))
                                                                    .text_size(px(11.5))
                                                                    .text_color(rgb(
                                                                        pal.accent_primary,
                                                                    )),
                                                            ),
                                                    ),
                                            )
                                            .child(
                                                text(move || {
                                                    original_raw_text.get().unwrap_or_default()
                                                })
                                                .text_size(px(12.5))
                                                .text_color(rgb(pal.text_secondary)),
                                            )
                                    },
                                )),
                        ),
                    )
                    .child(make_meter())
                    .child(
                        view()
                            .flex_row()
                            .gap_3()
                            .child(
                                button()
                                    .flex_1()
                                    .items_center()
                                    .py_2()
                                    .rounded_full()
                                    .bg(rgb(pal.accent_primary))
                                    .disabled(move || {
                                        !ready.get() || (active.get() && finishing.get())
                                    })
                                    .disabled_style(|st| st.opacity(0.45))
                                    .on_press(|| send(Message::Toggle))
                                    .child(
                                        text(move || {
                                            if active.get() && finishing.get() {
                                                s.transcribing()
                                            } else if active.get() {
                                                s.stop_and_finish()
                                            } else {
                                                s.start_recording()
                                            }
                                        })
                                        .text_size(px(13.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(pal.accent_on_primary)),
                                    ),
                            )
                            .child(
                                button()
                                    .flex_1()
                                    .items_center()
                                    .py_2()
                                    .rounded_full()
                                    .bg(rgb(pal.surface_card_elevated))
                                    .border_1()
                                    .border_color(rgb(pal.border_card))
                                    .disabled(move || !ready.get())
                                    .on_press(move || {
                                        if active.get_untracked() {
                                            send(Message::Key(Key::Cancel));
                                        } else {
                                            send(Message::Demo);
                                        }
                                    })
                                    .child(
                                        text(move || {
                                            if active.get() {
                                                s.cancel_esc()
                                            } else {
                                                s.try_sample()
                                            }
                                        })
                                        .text_size(px(13.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(pal.text_primary)),
                                    ),
                            ),
                    ),
            )
            .child(
                view()
                    .rounded_2xl()
                    .p_3()
                    .bg(rgb(pal.surface_card))
                    .border_1()
                    .border_color(rgb(pal.border_card))
                    .gap_2()
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                text(s.shortcuts_row())
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(pal.text_primary)),
                            )
                            .child(
                                view()
                                    .flex_row()
                                    .gap_2()
                                    .child(
                                        button()
                                            .on_press(|| {
                                                send(Message::RecordShortcut {
                                                    is_hands_free: false,
                                                })
                                            })
                                            .disabled(move || active.get())
                                            .px_3()
                                            .py_1()
                                            .rounded_lg()
                                            .bg(rgb(pal.accent_tonal))
                                            .child(
                                                text(move || {
                                                    format!(
                                                        "{}: {}",
                                                        s.pick("长按", "Hold"),
                                                        hold_label.get().unwrap_or_else(|| s.set_shortcut().into())
                                                    )
                                                })
                                                .text_size(px(12.0))
                                                .text_color(rgb(pal.accent_on_tonal)),
                                            ),
                                    )
                                    .child(
                                        button()
                                            .on_press(|| {
                                                send(Message::RecordShortcut {
                                                    is_hands_free: true,
                                                })
                                            })
                                            .disabled(move || active.get())
                                            .px_3()
                                            .py_1()
                                            .rounded_lg()
                                            .bg(rgb(pal.surface_card_elevated))
                                            .border_1()
                                            .border_color(rgb(pal.border_subtle))
                                            .child(
                                                text(move || {
                                                    format!(
                                                        "{}: {}",
                                                        s.pick("免提", "Toggle"),
                                                        hands_free_label.get().unwrap_or_else(|| s.pick("未绑定", "Not set").into())
                                                    )
                                                })
                                                .text_size(px(12.0))
                                                .text_color(rgb(pal.text_primary)),
                                            ),
                                    ),
                            ),
                    )
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                text(s.microphone_row())
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(pal.text_primary)),
                            )
                            .child(
                                button()
                                    .on_press(|| send(Message::CycleMicrophone))
                                    .disabled(move || active.get())
                                    .px_3()
                                    .py_1()
                                    .rounded_lg()
                                    .bg(rgb(pal.surface_card_elevated))
                                    .border_1()
                                    .border_color(rgb(pal.border_subtle))
                                    .child(
                                        text(move || mic_label.get())
                                            .text_size(px(12.0))
                                            .text_color(rgb(pal.text_primary)),
                                    ),
                            ),
                    )
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                view()
                                    .flex_1()
                                    .gap_1()
                                    .child(
                                        text(s.live_preview_row())
                                            .text_size(px(13.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(pal.text_primary)),
                                    )
                                    .child(
                                        text(s.live_preview_hint())
                                            .text_size(px(11.0))
                                            .text_color(rgb(pal.text_secondary)),
                                    ),
                            )
                            .child(
                                button()
                                    .on_press(|| send(Message::ToggleLivePreview))
                                    .disabled(move || active.get())
                                    .px_3()
                                    .py_1()
                                    .rounded_full()
                                    .bg(move || {
                                        if live_preview.get() {
                                            rgb(pal.accent_primary)
                                        } else {
                                            rgb(pal.surface_card_elevated)
                                        }
                                    })
                                    .border_1()
                                    .border_color(rgb(pal.border_card))
                                    .child(
                                        text(move || {
                                            if live_preview.get() {
                                                s.pick("已开启", "On")
                                            } else {
                                                s.pick("关闭", "Off")
                                            }
                                        })
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(move || {
                                            if live_preview.get() {
                                                rgb(pal.accent_on_primary)
                                            } else {
                                                rgb(pal.text_secondary)
                                            }
                                        }),
                                    ),
                            ),
                    ),
            )
    };

    let make_toggle_pill = move |is_on: ReadSignal<bool>, on_click: fn()| {
        let (_, s) = ui.get();
        button()
            .on_press(on_click)
            .px_3()
            .py_1()
            .rounded_full()
            .bg(move || {
                if is_on.get() {
                    rgb(pal.accent_primary)
                } else {
                    rgb(pal.surface_card_elevated)
                }
            })
            .border_1()
            .border_color(rgb(pal.border_card))
            .child(
                text(move || {
                    if is_on.get() {
                        s.pick("已开启", "On")
                    } else {
                        s.pick("关闭", "Off")
                    }
                })
                .text_size(px(12.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || {
                    if is_on.get() {
                        rgb(pal.accent_on_primary)
                    } else {
                        rgb(pal.text_secondary)
                    }
                }),
            )
    };

    let make_writing_view = move || {
        let (_, s) = ui.get();
        let is_zh = s.is_zh();
        scroll().flex_1().child(
            view()
                .gap_3()
                .child(
                    view()
                        .rounded_2xl()
                        .p_4()
                        .bg(rgb(pal.surface_card))
                        .border_1()
                        .border_color(rgb(pal.border_card))
                        .gap_3()
                        .child(
                            text(s.pick("写作与后处理开关（纯文本编辑，永不作为 AI Agent 执行操作）", "Writing Tools (Text-only editing — never executes agent actions)"))
                                .text_size(px(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(pal.text_secondary)),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(
                                    text(s.smart_org_label())
                                        .text_size(px(13.0))
                                        .text_color(rgb(pal.text_primary)),
                                )
                                .child(make_toggle_pill(smart_org_on.read_only(), || {
                                    send(Message::ToggleSmartOrg)
                                })),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(
                                    text(s.proofread_en_label())
                                        .text_size(px(13.0))
                                        .text_color(rgb(pal.text_primary)),
                                )
                                .child(make_toggle_pill(proofread_en_on.read_only(), || {
                                    send(Message::ToggleProofreadEn)
                                })),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(
                                    text(s.explicit_translate_label())
                                        .text_size(px(13.0))
                                        .text_color(rgb(pal.text_primary)),
                                )
                                .child(
                                    view()
                                        .flex_row()
                                        .gap_2()
                                        .child(
                                            button()
                                                .on_press(|| send(Message::CycleTranslationTarget))
                                                .px_3()
                                                .py_1()
                                                .rounded_full()
                                                .bg(rgb(pal.surface_card_elevated))
                                                .border_1()
                                                .border_color(rgb(pal.border_subtle))
                                                .child(
                                                    text(move || match translate_target.get().as_str() {
                                                        "English" => s.pick("英语", "English").to_owned(),
                                                        "Simplified Chinese" => s.pick("简体中文", "Simplified Chinese").to_owned(),
                                                        "Japanese" => s.pick("日语", "Japanese").to_owned(),
                                                        other => other.to_owned(),
                                                    })
                                                        .text_size(px(12.0))
                                                        .text_color(rgb(pal.text_primary)),
                                                ),
                                        )
                                        .child(make_toggle_pill(translate_on.read_only(), || {
                                            send(Message::ToggleExplicitTranslate)
                                        })),
                                ),
                        ),
                )
                .child(
                    view()
                        .rounded_2xl()
                        .p_4()
                        .bg(rgb(pal.surface_card))
                        .border_1()
                        .border_color(rgb(pal.border_card))
                        .gap_3()
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(
                                    text(s.connections_heading())
                                        .text_size(px(14.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(rgb(pal.text_primary)),
                                )
                                .child(
                                    button()
                                        .on_press(|| send(Message::OpenConnectionEditor(None)))
                                        .px_3()
                                        .py_1()
                                        .rounded_full()
                                        .bg(rgb(pal.accent_primary))
                                        .child(
                                            text(s.add_connection_btn())
                                                .text_size(px(12.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(rgb(pal.accent_on_primary)),
                                        ),
                                ),
                        )
                        .child(when(
                            move || !test_status.get().render(s).is_empty(),
                            move || {
                                text(move || test_status.get().render(s).to_owned())
                                    .text_size(px(12.0))
                                    .text_color(rgb(pal.status_local))
                            },
                        ))
                        .child(each(
                            move || connections_sig.get().connections,
                            |c| c.id.clone(),
                            move |conn_sig, _| {
                                view()
                                    .rounded_xl()
                                    .p_3()
                                    .bg(rgb(pal.surface_card_elevated))
                                    .border_1()
                                    .border_color(rgb(pal.border_subtle))
                                    .gap_2()
                                    .child(
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                text(move || {
                                                    let c = conn_sig.get();
                                                    format!("{} · {}", c.name, c.model)
                                                })
                                                .text_size(px(13.5))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(rgb(pal.text_primary)),
                                            )
                                            .child(
                                                text(move || {
                                                    let c = conn_sig.get();
                                                    let key_badge = if c.kind == ProviderKind::LocalOllama {
                                                        s.pick("本地回环", "Loopback")
                                                    } else if keychain_present_sig.get().contains(&c.id) {
                                                        s.pick("Key 已存钥匙串", "Key in Keychain")
                                                    } else {
                                                        s.pick("未存 Key", "No Key")
                                                    };
                                                    format!("{} · {key_badge}", c.kind.display_name(is_zh))
                                                })
                                                .text_size(px(11.0))
                                                .text_color(rgb(pal.status_local)),
                                            ),
                                    )
                                    .child(
                                        text(move || conn_sig.get().base_url)
                                            .text_size(px(11.5))
                                            .text_color(rgb(pal.text_secondary)),
                                    )
                                    .child(
                                        view()
                                            .flex_row()
                                            .gap_2()
                                            .child(
                                                button()
                                                    .on_press(move || {
                                                        let id = conn_sig.get_untracked().id;
                                                        let cur = connections_sig
                                                            .get_untracked()
                                                            .active_connection_id;
                                                        if cur.as_deref() == Some(id.as_str()) {
                                                            send(Message::SetActiveConnection(None));
                                                        } else {
                                                            send(Message::SetActiveConnection(Some(id)));
                                                        }
                                                    })
                                                    .px_3()
                                                    .py_1()
                                                    .rounded_full()
                                                    .bg(move || {
                                                        let id = conn_sig.get().id;
                                                        if connections_sig.get().active_connection_id.as_deref()
                                                            == Some(id.as_str())
                                                        {
                                                            rgb(pal.accent_tonal)
                                                        } else {
                                                            rgb(pal.surface_card)
                                                        }
                                                    })
                                                    .child(
                                                        text(move || {
                                                            let id = conn_sig.get().id;
                                                            if connections_sig
                                                                .get()
                                                                .active_connection_id
                                                                .as_deref()
                                                                == Some(id.as_str())
                                                            {
                                                                s.pick("当前选用", "Selected")
                                                            } else {
                                                                s.pick("设为当前", "Use")
                                                            }
                                                        })
                                                        .text_size(px(11.5))
                                                        .text_color(rgb(pal.accent_on_tonal)),
                                                    ),
                                            )
                                            .child(
                                                button()
                                                    .on_press(move || {
                                                        send(Message::TestConnection(
                                                            conn_sig.get_untracked().id,
                                                        ))
                                                    })
                                                    .px_3()
                                                    .py_1()
                                                    .rounded_full()
                                                    .bg(rgb(pal.surface_card))
                                                    .child(
                                                        text(s.pick("测试连通", "Test"))
                                                            .text_size(px(11.5))
                                                            .text_color(rgb(pal.text_primary)),
                                                    ),
                                            )
                                            .child(
                                                button()
                                                    .on_press(move || {
                                                        send(Message::OpenConnectionEditor(Some(
                                                            conn_sig.get_untracked(),
                                                        )))
                                                    })
                                                    .px_3()
                                                    .py_1()
                                                    .rounded_full()
                                                    .bg(rgb(pal.surface_card))
                                                    .child(
                                                        text(s.pick("编辑", "Edit"))
                                                            .text_size(px(11.5))
                                                            .text_color(rgb(pal.text_primary)),
                                                    ),
                                            )
                                            .child(
                                                button()
                                                    .on_press(move || {
                                                        send(Message::DeleteConnection(
                                                            conn_sig.get_untracked().id,
                                                        ))
                                                    })
                                                    .px_3()
                                                    .py_1()
                                                    .rounded_full()
                                                    .bg(rgb(pal.surface_card))
                                                    .child(
                                                        text(s.pick("删除", "Delete"))
                                                            .text_size(px(11.5))
                                                            .text_color(rgb(pal.status_error)),
                                                    ),
                                            ),
                                    )
                            },
                        ))
                        .child(when(
                            move || connections_sig.get().connections.is_empty(),
                            move || {
                                text(s.pick(
                                    "尚未添加模型连接。无连接时，智能整理仍可通过本地规则离线运行。",
                                    "No connections yet. Smart Organization still works offline via local rules.",
                                ))
                                .text_size(px(12.0))
                                .text_color(rgb(pal.text_secondary))
                            },
                        )),
                ),
        )
    };

    let make_dictionary_view = move || {
        let (_, s) = ui.get();
        scroll().flex_1().child(
            view()
                .rounded_2xl()
                .p_4()
                .bg(rgb(pal.surface_card))
                .border_1()
                .border_color(rgb(pal.border_card))
                .gap_3()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            text(s.pick("个人词典（按词边界安全替换）", "Personal Dictionary (Word-Boundary Safe)"))
                                .text_size(px(14.5))
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgb(pal.text_primary)),
                        )
                        .child(
                            button()
                                .on_press(|| send(Message::OpenDictionaryEditor))
                                .px_3()
                                .py_1()
                                .rounded_full()
                                .bg(rgb(pal.accent_primary))
                                .child(
                                    text(s.add_term_btn())
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(pal.accent_on_primary)),
                                ),
                        ),
                )
                .child(when(
                    move || !dict_notice.get().render(s).is_empty(),
                    move || {
                        text(move || dict_notice.get().render(s).to_owned())
                            .text_size(px(12.0))
                            .text_color(rgb(pal.status_error))
                    },
                ))
                .child(each(
                    move || dictionary_sig.get().entries,
                    |e| e.id.clone(),
                    move |entry_sig, _| {
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .rounded_xl()
                            .p_3()
                            .bg(rgb(pal.surface_card_elevated))
                            .border_1()
                            .border_color(rgb(pal.border_subtle))
                            .child(
                                view()
                                    .gap_1()
                                    .child(
                                        text(move || entry_sig.get().preferred)
                                            .text_size(px(14.0))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(rgb(pal.text_primary)),
                                    )
                                    .child(
                                        text(move || {
                                            let a = entry_sig.get().aliases;
                                            if a.is_empty() {
                                                s.pick("仅标准化大小写与提示拼写", "Casing normalization & spelling hint").into()
                                            } else {
                                                format!("{} {}", s.pick("别名：", "Aliases: "), a.join(", "))
                                            }
                                        })
                                        .text_size(px(11.5))
                                        .text_color(rgb(pal.text_secondary)),
                                    ),
                            )
                            .child(
                                button()
                                    .on_press(move || {
                                        send(Message::DeleteDictionaryEntry(
                                            entry_sig.get_untracked().id,
                                        ))
                                    })
                                    .px_3()
                                    .py_1()
                                    .rounded_full()
                                    .bg(rgb(pal.surface_card))
                                    .child(
                                        text(s.pick("移除", "Remove"))
                                            .text_size(px(12.0))
                                            .text_color(rgb(pal.status_error)),
                                    ),
                            )
                    },
                ))
                .child(when(
                    move || dictionary_sig.get().entries.is_empty(),
                    move || {
                        text(s.pick(
                            "还没有词条。添加人名、产品名或技术缩写（如 ChimeIn、NebulaGraph、API）可显著减少混说改字。",
                            "No entries yet. Add names, product terms, or acronyms (e.g., ChimeIn, NebulaGraph, API).",
                        ))
                        .text_size(px(12.5))
                        .text_color(rgb(pal.text_secondary))
                    },
                )),
        )
    };

    let model_card = move |model_id: &'static str,
                           title: &'static str,
                           desc: &'static str,
                           size_mb: u64,
                           license: &'static str| {
        let (_, s) = ui.get();
        view()
            .rounded_2xl()
            .p_4()
            .bg(rgb(pal.surface_card))
            .border_1()
            .border_color(rgb(pal.border_card))
            .gap_2()
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        text(title)
                            .text_size(px(15.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(pal.text_primary)),
                    )
                    .child(
                        text(format!("{size_mb} MB · {license}"))
                            .text_size(px(11.5))
                            .text_color(rgb(pal.text_secondary)),
                    ),
            )
            .child(
                text(desc)
                    .text_size(px(12.5))
                    .text_color(rgb(pal.text_secondary)),
            )
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        text(move || {
                            if let Some((dl_id, done, total)) = download_state.get() {
                                if dl_id == model_id {
                                    let pct = ((done as f64 / total as f64) * 100.0).min(100.0);
                                    return format!(
                                        "{} {:.0}% ({} / {} MB)",
                                        s.pick("下载中", "Downloading"),
                                        pct,
                                        done / 1_000_000,
                                        total / 1_000_000
                                    );
                                }
                            }
                            model_status_sig
                                .get()
                                .get(model_id)
                                .cloned()
                                .unwrap_or_else(|| s.pick("未下载", "Not installed").into())
                        })
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(pal.status_local)),
                    )
                    .child(
                        view()
                            .flex_row()
                            .gap_2()
                            .child(
                                button()
                                    .on_press(move || send(Message::SwitchModel(model_id.into())))
                                    .disabled(move || active.get())
                                    .px_3()
                                    .py_1()
                                    .rounded_full()
                                    .bg(move || {
                                        if selected_model.get() == model_id {
                                            rgb(pal.accent_tonal)
                                        } else {
                                            rgb(pal.accent_primary)
                                        }
                                    })
                                    .child(
                                        text(move || {
                                            if selected_model.get() == model_id {
                                                s.pick("当前使用", "Active")
                                            } else {
                                                s.pick("切换使用", "Use Model")
                                            }
                                        })
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(
                                            move || {
                                                if selected_model.get() == model_id {
                                                    rgb(pal.accent_on_tonal)
                                                } else {
                                                    rgb(pal.accent_on_primary)
                                                }
                                            },
                                        ),
                                    ),
                            )
                            .child(
                                button()
                                    .on_press(move || {
                                        if download_state.get_untracked().is_some() {
                                            send(Message::CancelDownload);
                                        } else {
                                            send(Message::StartDownload(model_id.into()));
                                        }
                                    })
                                    .px_3()
                                    .py_1()
                                    .rounded_full()
                                    .bg(rgb(pal.surface_card_elevated))
                                    .border_1()
                                    .border_color(rgb(pal.border_card))
                                    .child(
                                        text(move || {
                                            if download_state
                                                .get()
                                                .is_some_and(|(id, _, _)| id == model_id)
                                            {
                                                s.pick("取消下载", "Cancel")
                                            } else {
                                                s.pick("下载 / 校验", "Download")
                                            }
                                        })
                                        .text_size(px(12.0))
                                        .text_color(rgb(pal.text_primary)),
                                    ),
                            )
                            .child(
                                button()
                                    .on_press(move || {
                                        send(Message::DeleteManagedModel(model_id.into()))
                                    })
                                    .px_2()
                                    .py_1()
                                    .rounded_full()
                                    .bg(rgb(pal.surface_card_elevated))
                                    .child(
                                        text(s.pick("删除本地副本", "Remove"))
                                            .text_size(px(11.5))
                                            .text_color(rgb(pal.text_secondary)),
                                    ),
                            ),
                    ),
            )
    };

    let make_models_view = move || {
        let (_, s) = ui.get();
        let is_zh = s.is_zh();
        view()
            .flex_1()
            .gap_3()
            .child(model_card(
                QWEN_MODEL_ID,
                if is_zh { "千问 Qwen3-ASR 0.6B（整句高准）" } else { "Qwen3-ASR 0.6B (Batch)" },
                if is_zh {
                    "默认本地模型，中英文混说与专业术语保留最佳。"
                } else {
                    "Default accuracy-first local model for Chinese + English mixed speech."
                },
                850,
                "Apache-2.0",
            ))
            .child(model_card(
                NEMOTRON_MODEL_ID,
                if is_zh { "Nemotron 3.5 流式 0.6B（实时预览）" } else { "Nemotron 3.5 Streaming 0.6B" },
                if is_zh {
                    "可选本地流式模型，支持边说边出字（略降混说准确率）。"
                } else {
                    "Optional local streaming model for Live Preview (trades mixed-language accuracy for early words)."
                },
                751,
                "NVIDIA Open Model",
            ))
    };

    let make_consent_row = move |feature: ConsentFeature, label: &'static str| {
        let (_, s) = ui.get();
        view()
            .flex_row()
            .items_center()
            .justify_between()
            .child(
                text(label)
                    .text_size(px(12.5))
                    .text_color(rgb(pal.text_primary)),
            )
            .child(
                button()
                    .on_press(move || send(Message::ToggleCloudConsent(feature)))
                    .px_3()
                    .py_1()
                    .rounded_full()
                    .bg(move || {
                        let store = connections_sig.get();
                        let allowed = store.active().is_some_and(|c| {
                            c.requires_cloud_consent()
                                && consent_sig.get().is_authorized(feature, c)
                        });
                        if allowed {
                            rgb(pal.accent_primary)
                        } else {
                            rgb(pal.surface_card_elevated)
                        }
                    })
                    .border_1()
                    .border_color(rgb(pal.border_card))
                    .child(
                        text(move || {
                            let store = connections_sig.get();
                            match store.active() {
                                Some(c) if !c.requires_cloud_consent() => {
                                    s.pick("本地回环", "Local")
                                }
                                Some(c) if consent_sig.get().is_authorized(feature, c) => {
                                    s.pick("已授权发送文本", "Authorized")
                                }
                                Some(_) => s.pick("未授权（本地）", "Off (Local)"),
                                None => s.pick("无云端连接", "No Cloud"),
                            }
                        })
                        .text_size(px(11.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || {
                            let store = connections_sig.get();
                            let allowed = store.active().is_some_and(|c| {
                                c.requires_cloud_consent()
                                    && consent_sig.get().is_authorized(feature, c)
                            });
                            if allowed {
                                rgb(pal.accent_on_primary)
                            } else {
                                rgb(pal.text_secondary)
                            }
                        }),
                    ),
            )
    };

    let make_privacy_view = move || {
        let (_, s) = ui.get();
        scroll().flex_1().child(
            view()
                .gap_3()
                .child(
                    view()
                        .rounded_2xl()
                        .p_4()
                        .bg(rgb(pal.status_local_bg))
                        .border_1()
                        .border_color(rgb(pal.border_card))
                        .gap_1()
                        .child(
                            text(s.audio_stays_local())
                                .text_size(px(14.5))
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgb(pal.status_local)),
                        )
                        .child(
                            text(s.pick(
                                "语音采集与识别始终在本机完成。即使在「写作」页配置了 BYOK 连接，也必须在此按功能单独开启授权后，对应任务的纯文本才会直连你指定的服务商。",
                                "Audio capture and ASR always stay on this Mac. Even with a BYOK key saved in Keychain, text leaves the device ONLY for features explicitly authorized below.",
                            ))
                            .text_size(px(12.0))
                            .text_color(rgb(pal.text_primary)),
                        ),
                )
                .child(
                    view()
                        .rounded_2xl()
                        .p_4()
                        .bg(rgb(pal.surface_card))
                        .border_1()
                        .border_color(rgb(pal.border_card))
                        .gap_3()
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(
                                    text(s.pick("按功能云端文本授权（默认全关）", "Per-Feature Cloud Text Consent (Default Off)"))
                                        .text_size(px(13.5))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(rgb(pal.text_primary)),
                                )
                                .child(
                                    button()
                                        .on_press(|| send(Message::RevokeAllCloudConsent))
                                        .px_3()
                                        .py_1()
                                        .rounded_full()
                                        .bg(rgb(pal.surface_card_elevated))
                                        .child(
                                            text(s.pick("一键撤销全部授权", "Revoke All"))
                                                .text_size(px(11.5))
                                                .text_color(rgb(pal.status_error)),
                                        ),
                                ),
                        )
                        .child(
                            text(move || match connections_sig.get().active() {
                                Some(c) => format!(
                                    "{}: {} · {} ({})",
                                    s.pick("当前目标服务", "Active Destination"),
                                    c.name,
                                    c.model,
                                    c.base_url
                                ),
                                None => s
                                    .pick(
                                        "当前未选用云端连接（可在「写作」页添加 BYOK 或本地 Ollama）",
                                        "No active connection (add BYOK or local Ollama in Writing)",
                                    )
                                    .into(),
                            })
                            .text_size(px(11.5))
                            .text_color(rgb(pal.text_secondary)),
                        )
                        .child(make_consent_row(
                            ConsentFeature::Organize,
                            s.pick("智能整理（发送当前句文本）", "Smart Organization (current utterance text)"),
                        ))
                        .child(make_consent_row(
                            ConsentFeature::ProofreadEn,
                            s.pick("英文语法纠错（发送当前句文本）", "English Proofreading (current utterance text)"),
                        ))
                        .child(make_consent_row(
                            ConsentFeature::Translate,
                            s.pick("显式语音翻译（发送「翻译一下」前原文）", "Explicit Translation (source phrase only)"),
                        )),
                )
                .child(
                    view()
                        .rounded_2xl()
                        .p_4()
                        .bg(rgb(pal.surface_card))
                        .border_1()
                        .border_color(rgb(pal.border_card))
                        .gap_3()
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_3()
                                .child(
                                    text(s.pick("系统权限", "System Permissions"))
                                        .text_size(px(13.5))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(rgb(pal.text_primary)),
                                )
                                .child(
                                    text(move || check.get().notice(s))
                                        .flex_1()
                                        .accessibility_live_region(|| nsh_core::LiveRegion::Polite)
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(move || rgb(if check.get().permissions.granted() {
                                            pal.accent_primary
                                        } else {
                                            pal.status_recovery
                                        })),
                                )
                                .child(
                                    button()
                                        .on_press(|| send(Message::RecheckPermissions))
                                        .px_3()
                                        .py_1()
                                        .rounded_full()
                                        .border_1()
                                        .border_color(rgb(pal.border_card))
                                        .bg(rgb(pal.surface_card_elevated))
                                        .active(|style| style.bg(rgb(pal.accent_tonal)))
                                        .focus_visible(|style| style.border_color(rgb(pal.accent_primary)))
                                        .child(
                                            text(s.pick("重新检查", "Recheck"))
                                                .text_size(px(12.0))
                                                .text_color(rgb(pal.text_primary)),
                                        ),
                                ),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(
                                    text(move || {
                                        let st = check.get().permissions.mic.label(s);
                                        format!("{}: {st}", s.pick("麦克风权限", "Microphone Access"))
                                    })
                                    .text_size(px(13.0))
                                    .text_color(rgb(pal.text_primary)),
                                )
                                .child(
                                    button()
                                        .on_press(|| mac::settings(mac::Pane::Microphone))
                                        .px_3()
                                        .py_1()
                                        .rounded_full()
                                        .bg(rgb(pal.surface_card_elevated))
                                        .child(
                                            text(s.pick("打开系统设置", "Open Settings"))
                                                .text_size(px(12.0))
                                                .text_color(rgb(pal.accent_primary)),
                                        ),
                                ),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(
                                    text(move || {
                                        let st = match check.get().permissions.ax {
                                            Some(true) => s.pick("已开启", "Granted"),
                                            Some(false) => s.pick("未开启", "Not granted"),
                                            None => s.pick("未知", "Unknown"),
                                        };
                                        format!("{}: {st}", s.pick("辅助功能权限", "Accessibility Access"))
                                    })
                                    .text_size(px(13.0))
                                    .text_color(rgb(pal.text_primary)),
                                )
                                .child(
                                    button()
                                        .on_press(|| mac::settings(mac::Pane::Accessibility))
                                        .px_3()
                                        .py_1()
                                        .rounded_full()
                                        .bg(rgb(pal.accent_tonal))
                                        .child(
                                            text(s.pick("打开辅助功能", "Open Accessibility"))
                                                .text_size(px(12.0))
                                                .text_color(rgb(pal.accent_on_tonal)),
                                        ),
                                ),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(
                                    text(s.pick(
                                        "内存临时槽位：失败草稿 5 分钟 / 最近成功 60 秒 · 锁屏与退出即清空",
                                        "In-memory retention: Failed draft 5 min / Recent result 60 s · Purged on Lock & Quit",
                                    ))
                                    .flex_1()
                                    .text_size(px(11.5))
                                    .text_color(rgb(pal.text_secondary)),
                                )
                                .child(
                                    button()
                                        .on_press(|| send(Message::PurgeAllDrafts))
                                        .px_3()
                                        .py_1()
                                        .rounded_full()
                                        .bg(rgb(pal.surface_card_elevated))
                                        .child(
                                            text(s.pick("立即清空草稿", "Clear Drafts"))
                                                .text_size(px(11.5))
                                                .text_color(rgb(pal.status_error)),
                                        ),
                                ),
                        ),
                ),
        )
    };

    let footer = dynamic(move || {
        let (_, s) = ui.get();
        view()
            .flex_row()
            .items_center()
            .justify_between()
            .child(
                text(s.audio_stays_local())
                    .text_size(px(11.5))
                    .text_color(rgb(pal.status_local)),
            )
            .child(
                button()
                    .on_press(|| send(Message::SelectTab(NavTab::Privacy)))
                    .child(
                        text(s.pick("查看隐私与云端授权 →", "Privacy & Cloud Consent →"))
                            .text_size(px(11.5))
                            .text_color(rgb(pal.accent_primary)),
                    ),
            )
    });

    view()
        .flex_1()
        .bg(rgb(pal.surface_canvas))
        .p_5()
        .gap_3()
        .child(header)
        .child(when(
            move || language_save_failed.get(),
            move || {
                text(move || ui.get().1.language_save_error())
                    .accessibility_live_region(|| nsh_core::LiveRegion::Polite)
                    .text_size(px(12.0))
                    .text_color(rgb(pal.status_recovery))
            },
        ))
        .child(when(
            move || tab.get() == NavTab::Dictation,
            move || dynamic(make_dictation_view),
        ))
        .child(when(
            move || tab.get() == NavTab::Writing,
            move || dynamic(make_writing_view),
        ))
        .child(when(
            move || tab.get() == NavTab::Dictionary,
            move || dynamic(make_dictionary_view),
        ))
        .child(when(
            move || tab.get() == NavTab::Models,
            move || dynamic(make_models_view),
        ))
        .child(when(
            move || tab.get() == NavTab::Privacy,
            move || dynamic(make_privacy_view),
        ))
        .child(footer)
}

fn resolve_mic_label(prefs: &Preferences, mics: &[MicInfo], is_zh: bool) -> String {
    if let Some(id) = &prefs.microphone_id {
        if let Some(found) = mics.iter().find(|m| &m.id == id) {
            return found.name.clone();
        }
        return if is_zh {
            "设备已断开 · 回退系统默认".into()
        } else {
            "Disconnected · System default".into()
        };
    }
    let default_name = mics
        .iter()
        .find(|m| m.is_default)
        .or_else(|| mics.first())
        .map(|m| m.name.as_str())
        .unwrap_or("Built-in");
    if is_zh {
        format!("系统默认 · {default_name}")
    } else {
        format!("System default · {default_name}")
    }
}
