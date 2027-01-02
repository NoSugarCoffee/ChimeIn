// Opt-in diagnostics use the same uptime clock as NSEvent timestamps.
// Only fixed event names, durations, session IDs and sample counts belong here.
fn timing_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("CHIMEIN_TRACE_TIMING").is_some())
}

macro_rules! timing {
    ($($arg:tt)*) => {
        if crate::timing_enabled() {
            let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
            if unsafe { libc::clock_gettime(libc::CLOCK_UPTIME_RAW, &mut ts) } == 0 {
                eprintln!("chimein: uptime_us={} {}", ts.tv_sec * 1_000_000 + ts.tv_nsec / 1000, format_args!($($arg)*));
            }
        }
    };
}

#[allow(dead_code, unused_imports)]
mod audio_toolkit;
mod capture;
mod connection_ui;
mod dictation;
mod dictionary_ui;
#[allow(dead_code, unused_imports)]
mod engine_supervisor;
mod hud;
mod llm;
mod mac;
#[allow(dead_code)]
mod memory;
mod microphone;
mod models;
mod permissions;
mod qwen_stream;
mod settings;
mod shortcut_ui;
mod theme;

use capture::{Action, Event, Input, LoadedEngine};
use chimein_core::{
    connections::{ConnectionProfile, ConnectionsStore, ConsentFeature, ProviderKind},
    dictionary::PersonalDictionary,
    edit_learning::EditLearningStore,
    i18n::{Locale, Strings},
    recovery::{DraftReason, RecoverySlotKind, RecoveryStore},
    registry::{
        format_disk_bytes, ModelRegistry, ModelStatus, UninstallResult, NEMOTRON_MODEL_ID,
        QWEN_MODEL_ID, V1_CATALOG,
    },
    session::{SessionEngine, StopReason, LLM_WRITE_PERMIT_LIMIT, WRITE_PERMIT_LIMIT},
    settings::Preferences,
};
use dictation::Availability;
use hud::{Hud, Overlay, Phase};
use llm::{PipelineOutput, RouteUsed};
use mac::{
    delivery::{self, Receipt, Rejection},
    keychain, list_microphones,
    shortcuts::apply as apply_shortcuts_to_shell,
    Key,
};
use nsh_base::SelectItem;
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
    time::{Duration, Instant},
};
use theme::Palette;
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum NavTab {
    Dictation,
    Writing,
    Dictionary,
    Models,
    Privacy,
}

impl NavTab {
    fn icon(self) -> &'static str {
        match self {
            Self::Dictation => {
                "M9 5a3 3 0 0 1 6 0v7a3 3 0 0 1-6 0z M5 11v1a7 7 0 0 0 14 0v-1M12 19v3M9 22h6"
            }
            Self::Writing => "M4 16 16 4a2.8 2.8 0 0 1 4 4L8 20l-5 1z M14 6l4 4M4 16l4 4",
            Self::Dictionary => "M12 6Q8 3 2 5v14q6-2 10 1 4-3 10-1V5q-6-2-10 1v14",
            Self::Models => "M2 7l10-5 10 5-10 5zM2 12l10 5 10-5M2 17l10 5 10-5",
            Self::Privacy => "M12 2l8 3v6q0 7-8 11Q4 18 4 11V5zM8.7 11.5l2.2 2.2 4.7-5",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct MicInfo {
    id: String,
    name: String,
    is_default: bool,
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

impl Rejection {
    fn label(self) -> fn(&Strings) -> &'static str {
        match self {
            Self::CopyFailed => Strings::copy_draft_failed,
            Self::UnverifiedTarget => |s| {
                s.pick(
                    "未写入 · 无法核实原输入框",
                    "Not inserted · Field not verified",
                )
            },
            Self::Activity => |s| {
                s.pick(
                    "未写入 · 检测到按键或点击",
                    "Not inserted · Key or click detected",
                )
            },
            Self::InputSource => |s| {
                s.pick(
                    "未写入 · 输入源已切换",
                    "Not inserted · Input source changed",
                )
            },
            Self::Expired => |s| s.pick("未写入 · 等待超时", "Not inserted · Timed out"),
            Self::Unavailable => |s| {
                s.pick(
                    "未写入 · 无法安全写入",
                    "Not inserted · No safe write available",
                )
            },
            Self::DurationLimit => Strings::duration_cap_draft,
        }
    }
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

    fn timeout_receipt(&self, revoked: bool) -> Receipt {
        // Revoking an unused final permit says nothing about an inline preview.
        Rejection::Expired.receipt(!revoked || matches!(self, Self::Field | Self::Pending(_)))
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
    Loaded(u64, String, bool, Result<LoadedEngine, String>),
    Audio(u64, Event),
    TextProcessed {
        ticket: u64,
        output: PipelineOutput,
        draft_only: bool,
    },
    Demo,
    PracticeSample,
    FinishGuide,
    Toggle,
    SwitchModel(String),
    ToggleLivePreview,
    ToggleAutoSpaceCjk,
    ToggleOmitTrailingPeriod,
    SelectMicrophone(Option<String>),
    RefreshMicrophones,
    Shortcut(shortcut_ui::Action),
    CopySlot(RecoverySlotKind, u64),
    CopyOriginalRaw(u64),
    DismissSlot(RecoverySlotKind, u64),
    CopyResult(RecoverySlotKind, u64, bool),
    Delivery(u64, Receipt),
    StartDownload(String),
    CancelDownload,
    DownloadProgress(String, u64),
    DownloadFinished(String, Result<(), String>),
    RequestUninstallModel(String),
    CancelUninstallModel,
    ConfirmUninstallModel(String),
    UninstallFinished {
        model_id: String,
        was_active: bool,
        result: Result<UninstallResult, String>,
    },
    RecheckPermissions,
    ExpirePermissionCheck(u64),
    SelectTab(NavTab),
    SetLanguage(Option<Locale>),
    ShowMainWindow,
    MicsUpdated {
        generation: u64,
        mics: Vec<MicInfo>,
    },
    ToggleSmartOrg,
    ToggleProofreadEn,
    ToggleExplicitTranslate,
    SetTranslationTarget(String),
    OpenConnectionEditor(Option<ConnectionProfile>),
    ConnectionSaved(ConnectionProfile),
    SetActiveConnection(Option<String>),
    TestConnection(String),
    TestConnectionDone(String, Result<(u128, String), String>),
    DeleteConnection(String),
    OpenDictionaryEditor,
    Dictionary(dictionary_ui::Action),
    EditLearningUpdated,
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

fn spawn_model_load(load_gen: u64, model_id: String, preview_requested: bool) {
    thread::spawn(move || {
        let res = capture::load_model(&model_id).map_err(|e| e.to_string());
        send(Message::Loaded(load_gen, model_id, preview_requested, res));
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
                .args([
                    "-q",
                    "-fsSL",
                    "--proto",
                    "=https",
                    "--proto-redir",
                    "=https",
                    "--connect-timeout",
                    "15",
                    "--speed-limit",
                    "1",
                    "--speed-time",
                    "15",
                    &url,
                ])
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
                    send(Message::DownloadProgress(id_cb.clone(), done));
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

    use nsh_platform_macos::{run_app, ActivationPolicy, AppOptions, AppSource, Root};
    let show_settings = std::env::args().any(|s| s == "--show-settings");
    let show_permissions = std::env::args().any(|s| s == "--show-permissions");
    let ime_service =
        std::env::args().any(|s| s == "--ime-service") && !show_settings && !show_permissions;
    let background =
        std::env::args().any(|s| s == "--background") && !show_settings && !show_permissions;
    let activation_policy = if ime_service || show_settings || show_permissions {
        ActivationPolicy::Accessory
    } else {
        ActivationPolicy::Regular
    };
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
            activation_policy,
            ..Default::default()
        },
    );
}

#[component]
pub fn App() -> impl IntoElement {
    let mut attrs = WindowAttributes::default();
    attrs.close_on_press = Some(false);
    attrs.min_size = Some(Some(size(px(480.), px(420.))));
    let show_settings = std::env::args().any(|s| s == "--show-settings");
    let show_permissions = std::env::args().any(|s| s == "--show-permissions");
    if std::env::args().any(|s| s == "--ime-service") && !show_settings && !show_permissions {
        attrs.activate = Some(false);
    }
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

fn compute_model_inventory() -> (HashMap<String, Availability>, HashMap<String, u64>) {
    let registry = ModelRegistry::default_macos().ok();
    let mut statuses = HashMap::with_capacity(V1_CATALOG.len());
    let mut disk_bytes = HashMap::with_capacity(V1_CATALOG.len());
    for desc in V1_CATALOG {
        let id = desc.id;
        let status = registry.as_ref().and_then(|r| r.status(id, false).ok());
        let bytes = registry
            .as_ref()
            .and_then(|r| r.managed_disk_bytes(id).ok())
            .unwrap_or(0);
        statuses.insert(id.to_owned(), Availability::from_status(status));
        disk_bytes.insert(id.to_owned(), bytes);
    }
    (statuses, disk_bytes)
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

fn resolved_dark() -> bool {
    match std::env::var("CHIMEIN_APPEARANCE").ok().as_deref() {
        Some("dark") => true,
        Some("light") => false,
        _ => dark(),
    }
}

fn surface() -> impl IntoElement {
    let settings = current_window();
    let window = settings.clone();
    let show_settings = std::env::args().any(|s| s == "--show-settings");
    let show_permissions = std::env::args().any(|s| s == "--show-permissions");
    if std::env::args().any(|s| s == "--ime-service") && !show_settings && !show_permissions {
        settings.hide();
    }

    let is_dark = resolved_dark();
    let pal = Palette::for_dark_mode(is_dark);
    let mark = if is_dark {
        include_bytes!("../../../assets/brand/chimein-icon-dark-512.png").as_slice()
    } else {
        include_bytes!("../../../assets/brand/chimein-icon-512.png").as_slice()
    };
    use base64::Engine;
    let mark = format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(mark)
    );

    let prefs_path = Preferences::default_path().ok();
    let conns_path = ConnectionsStore::default_path().ok();
    let dict_path = PersonalDictionary::default_path().ok();
    let learn_path = EditLearningStore::default_path().ok();

    let mut initial_prefs = prefs_path
        .as_ref()
        .and_then(|p| Preferences::load(p).ok())
        .unwrap_or_default();
    mac::edit_learn::set_learn_enabled(initial_prefs.learn_from_post_dictation_edits);
    let initial_conns = conns_path
        .as_ref()
        .and_then(|p| ConnectionsStore::load(p).ok())
        .unwrap_or_default();
    let initial_dict = dict_path
        .as_ref()
        .and_then(|p| PersonalDictionary::load(p).ok());

    let guiding = signal(dictation::guide_pending(
        &mut initial_prefs,
        [
            prefs_path.as_deref(),
            dict_path.as_deref(),
            conns_path.as_deref(),
        ],
    ));
    let help = signal(false);
    let guide_save_failed = signal(false);
    let s = Strings::new(initial_prefs.ui_language.unwrap_or_else(detect_locale));
    let ui = signal((initial_prefs.ui_language, s));
    localize_app_menu(s);

    let tab = signal(if std::env::args().any(|arg| arg == "--show-permissions") {
        NavTab::Privacy
    } else {
        NavTab::Dictation
    });
    let language_save_failed = signal(false);
    let status = signal(UiText::label(Strings::loading_model));
    let ready = signal(false);
    let active = signal(false);
    let finishing = signal(false);
    let energy = signal([0.0_f32; 24]);

    let selected_model = signal(initial_prefs.selected_model_id.clone());
    let live_preview = signal(initial_prefs.live_preview);
    let auto_space_cjk = signal(initial_prefs.auto_space_cjk);
    let omit_trailing_period = signal(initial_prefs.omit_trailing_period);
    let shortcuts = shortcut_ui::Panel::new(&initial_prefs);
    let connection_editor = connection_ui::Panel::new();
    let confirm_uninstall = signal(None::<String>);
    let uninstalling = signal(None::<String>);
    let select_tab = move |target: NavTab| {
        shortcuts.cancel();
        if target != NavTab::Models {
            if connection_editor.is_open() {
                connection_editor.close();
            }
            if confirm_uninstall.get_untracked().is_some() {
                confirm_uninstall.set(None);
            }
        }
        if help.get_untracked() {
            help.set(false);
        }
        if tab.get_untracked() != target {
            tab.set(target);
        }
    };
    settings.on_close_press(move |_| {
        shortcuts.cancel();
        connection_editor.close();
        confirm_uninstall.set(None);
        help.set(false);
        window.hide();
    });
    let mic_id = signal(initial_prefs.microphone_id.clone());
    let devices = signal(Vec::<MicInfo>::new());

    let writing = signal(initial_prefs.writing.clone());
    let model_loading = signal(true);
    let sample_result = signal(false);
    // Recovery generations are unique across both slots. An external draft can
    // own the original transcript while an earlier microphone trial is still visible.
    let trial_generation = signal(None::<u64>);
    let trial_area = element_ref();
    let fallback = signal(false);
    let keychain_present_sig = signal(compute_keychain_set(&initial_conns));
    let (initial_model_statuses, initial_model_disk_bytes) = compute_model_inventory();
    let model_status_sig = signal(initial_model_statuses);
    let model_disk_bytes_sig = signal(initial_model_disk_bytes);
    let connections_sig = signal(initial_conns.clone());
    let initial_learn = learn_path
        .as_ref()
        .and_then(|p| EditLearningStore::load(p).ok())
        .unwrap_or_default();
    let dictionary = dictionary_ui::Panel::new(
        initial_dict.clone(),
        initial_learn.clone(),
        initial_prefs.learn_from_post_dictation_edits,
    );
    let consent_sig = signal(initial_prefs.privacy_consent.clone());
    let test_failed = signal(false);
    let test_status = signal(UiText::default());

    let failed_text = signal(Option::<(u64, String, DraftReason)>::None);
    let success_text = signal(Option::<(u64, String)>::None);
    let original_raw_text = signal(Option::<(u64, String)>::None);
    effect(move || {
        let trial = trial_generation.get();
        let has_result = trial.is_some()
            && success_text.with(|s| s.as_ref().is_some_and(|(id, _)| Some(*id) == trial));
        let _ = original_raw_text.with(|o| o.as_ref().is_some_and(|(id, _)| Some(*id) == trial));
        if active.get() || has_result {
            trial_area.reveal(
                RevealOptions::default()
                    .vertical(ScrollAlignment::Nearest)
                    .animated(false),
            );
        }
    });
    let download_state = signal(None::<models::Transfer>);
    let failures = signal(HashMap::<String, models::Failure>::new());
    let check = signal(PermissionCheck::new(Permissions::read()));

    let (tx, mut rx) = unbounded_channel();
    UI.set(tx).ok();

    mac::setup(capture::menu_icon_path(), s, initial_prefs.ui_language);
    apply_shortcuts_to_shell(&initial_prefs);

    thread::spawn(|| {
        send(Message::MicsUpdated {
            generation: 1,
            mics: list_microphones(),
        });
    });

    let startup_model = if initial_prefs.selected_model_id.is_empty() {
        ModelRegistry::default_macos()
            .ok()
            .and_then(|reg| reg.select_fallback_installed_model("", false))
            .map(str::to_owned)
    } else {
        Some(initial_prefs.selected_model_id.clone())
    };
    if let Some(startup_model) = startup_model {
        let startup_preview = dictation::preview_request_for_model(&initial_prefs, &startup_model);
        spawn_model_load(1, startup_model, startup_preview);
    } else {
        model_loading.set(false);
        status.set(UiText::label(Strings::model_missing));
    }

    let showcase_mode = std::env::args().any(|a| a == "--showcase");

    let _task = spawn(async move {
        let mut prefs = initial_prefs;
        let mut conns = initial_conns;
        let mut dict = initial_dict.unwrap_or_default();
        let mut learn = initial_learn;
        let mut authorization = Arc::new(AtomicBool::new(true));
        let mut current = None::<LoadedEngine>;
        let mut load_gen: u64 = 1;
        let mut showcase_pending = showcase_mode;
        let mut session = SessionEngine::default();
        let mut recovery = RecoveryStore::default();
        let mut pending_original = None;
        let hud = Hud::new(s.locale);

        let mut route = PreviewRoute::Off;
        let mut controller = None::<mpsc::Sender<Action>>;
        let mut held = false;
        let mut demo = false;
        let mut dl_cancel: Option<Arc<AtomicBool>> = None;
        let mut last_meter_ui = Instant::now() - Duration::from_secs(1);
        let mut mic_session = false;
        let mut recording_device = None::<String>;
        let mut mic_list_gen = 1u64;

        let sync_v11_ui = |p: &Preferences, c: &ConnectionsStore| {
            consent_sig.set(p.privacy_consent.clone());
            keychain_present_sig.set(compute_keychain_set(c));
            connections_sig.set(c.clone());
            writing.set(p.writing.clone());
        };

        let update_menu = |line: &str, recording, recovery: &RecoveryStore| {
            let (choice, s) = ui.get_untracked();
            push_menu_state(s, choice, line, recording, recovery);
        };

        let sync_recovery_signals = |rec: &RecoveryStore, status_str: &str, is_active: bool| {
            let now = Instant::now();
            let snap = rec.snapshot(now);
            original_raw_text.set(rec.original(now).map(|(_, gen, raw)| (gen, raw.to_owned())));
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
            if matches!(
                &msg,
                Message::ConnectionSaved(_)
                    | Message::SetActiveConnection(_)
                    | Message::DeleteConnection(_)
                    | Message::ToggleCloudConsent(_)
                    | Message::RevokeAllCloudConsent
            ) {
                authorization.store(false, Ordering::Release);
                authorization = Arc::new(AtomicBool::new(true));
            }
            if matches!(
                msg,
                Message::SelectTab(_)
                    | Message::FinishGuide
                    | Message::SetLanguage(_)
                    | Message::Demo
                    | Message::PracticeSample
                    | Message::Toggle
                    | Message::Key(Key::Purge | Key::Cancel)
            ) {
                shortcuts.cancel();
            }
            if matches!(
                msg,
                Message::Demo
                    | Message::PracticeSample
                    | Message::Toggle
                    | Message::HoldPress(_)
                    | Message::HandsFreeToggle(_)
                    | Message::StartDownload(_)
                    | Message::SwitchModel(_)
                    | Message::Key(Key::Purge | Key::Cancel)
            ) && confirm_uninstall.get_untracked().is_some()
            {
                confirm_uninstall.set(None);
            }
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
                    update_menu(
                        status.get_untracked().render(next_strings),
                        running,
                        &recovery,
                    );
                }
                Message::SelectTab(t) => {
                    if t == NavTab::Dictionary {
                        dictionary.refresh_rime_status();
                        if let Some(path) = learn_path.as_deref() {
                            if let Ok(next) = EditLearningStore::load(path) {
                                learn = next;
                                dictionary.reload_suggestions(&learn);
                            }
                        }
                        if let Some(path) = dict_path.as_deref() {
                            if let Ok(next) = PersonalDictionary::load(path) {
                                dict = next;
                                dictionary.reload_dictionary(&dict);
                            }
                        }
                    }
                    select_tab(t);
                }
                Message::FinishGuide => {
                    if guiding.get_untracked() {
                        let saved = prefs_path
                            .as_deref()
                            .is_some_and(|p| prefs.finish_onboarding(p).is_ok());
                        guide_save_failed.set(!saved);
                        if saved {
                            guiding.set(false);
                        }
                    }
                }
                Message::ShowMainWindow => {
                    dictionary.refresh_rime_status();
                    settings.focus();
                }
                Message::MicsUpdated { generation, mics } => {
                    if microphone::mic_snapshot_is_current(generation, mic_list_gen) {
                        devices.set(mics);
                    }
                }
                Message::RecheckPermissions => {
                    let mut next = check.get_untracked();
                    let generation = next.recheck(Permissions::read);
                    check.set(next);
                    if next.permissions.ax == Some(true)
                        && !running
                        && !shortcuts.is_editing()
                        && (prefs.hold_shortcut.is_some() || prefs.hands_free_shortcut.is_some())
                        && !mac::shortcuts::has_active_tap()
                    {
                        apply_shortcuts_to_shell(&prefs);
                    }
                    schedule(
                        Duration::from_secs(6),
                        Message::ExpirePermissionCheck(generation),
                    );
                }
                Message::ExpirePermissionCheck(generation) => {
                    check.update(|state| state.expire(generation));
                }
                Message::ToggleSmartOrg => {
                    prefs.writing.smart_organization = !prefs.writing.smart_organization;
                    if let Some(p) = &prefs_path {
                        let _ = prefs.save_atomic(p);
                    }
                    sync_v11_ui(&prefs, &conns);
                }
                Message::ToggleProofreadEn => {
                    prefs.writing.english_proofread = !prefs.writing.english_proofread;
                    if let Some(p) = &prefs_path {
                        let _ = prefs.save_atomic(p);
                    }
                    sync_v11_ui(&prefs, &conns);
                }
                Message::ToggleExplicitTranslate => {
                    prefs.writing.explicit_translation = !prefs.writing.explicit_translation;
                    if let Some(p) = &prefs_path {
                        let _ = prefs.save_atomic(p);
                    }
                    sync_v11_ui(&prefs, &conns);
                }
                Message::SetTranslationTarget(target) => {
                    prefs.writing.translation_target = target;
                    if let Some(p) = &prefs_path {
                        let _ = prefs.save_atomic(p);
                    }
                    sync_v11_ui(&prefs, &conns);
                }
                Message::OpenConnectionEditor(existing) => {
                    shortcuts.cancel();
                    if tab.get_untracked() != NavTab::Models {
                        tab.set(NavTab::Models);
                    }
                    match existing {
                        Some(profile) => connection_editor.open_edit(profile),
                        None => connection_editor.open_new(),
                    }
                }
                Message::ConnectionSaved(profile) => {
                    test_failed.set(false);
                    let had_consent = prefs.privacy_consent.any_cloud_enabled();
                    match conns.upsert(profile, &mut prefs.privacy_consent) {
                        Ok(()) => {
                            let has_consent = prefs.privacy_consent.any_cloud_enabled();
                            if let Some(p) = &conns_path {
                                let _ = conns.save_atomic(p);
                            }
                            if let Some(p) = &prefs_path {
                                let _ = prefs.save_atomic(p);
                            }
                            test_status.set(UiText::new(move |s| {
                                connection_saved_notice(s, had_consent, has_consent).into()
                            }));
                            sync_v11_ui(&prefs, &conns);
                        }
                        Err(e) => {
                            test_failed.set(true);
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
                    sync_v11_ui(&prefs, &conns);
                }
                Message::TestConnection(conn_id) => {
                    if let Some(profile) =
                        conns.connections.iter().find(|c| c.id == conn_id).cloned()
                    {
                        test_failed.set(false);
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
                        test_failed.set(false);
                        test_status.set(UiText::new(|s| if s.is_zh() {
                            format!("{name} 连通正常 ({ms} ms · 返回 \"{preview}\") · 未授予文本上传权限")
                        } else {
                            format!("{name} reachable ({ms} ms · reply \"{preview}\") · No cloud consent granted")
                        }));
                    }
                    Err(e) => {
                        test_failed.set(true);
                        test_status.set(UiText::new(|s| {
                            format!("{name} · {}: {e}", s.pick("连接失败", "Failed"))
                        }));
                    }
                },
                Message::DeleteConnection(conn_id) => {
                    if conns.remove(&conn_id, &mut prefs.privacy_consent) {
                        connection_editor.close_if_editing(&conn_id);
                        test_failed.set(false);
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
                        sync_v11_ui(&prefs, &conns);
                    }
                }
                Message::OpenDictionaryEditor => mac::dialogs::dictionary(is_zh),
                Message::Dictionary(action) => {
                    if !dictionary.handle_learning(
                        &action,
                        dictionary_ui::LearningCtx {
                            dict: &mut dict,
                            dict_path: dict_path.as_deref(),
                            learn: &mut learn,
                            learn_path: learn_path.as_deref(),
                            prefs: &mut prefs,
                            prefs_path: prefs_path.as_deref(),
                        },
                    ) {
                        dictionary.handle(action, &mut dict, dict_path.as_deref());
                    }
                }
                Message::EditLearningUpdated => {
                    if let Some(path) = learn_path.as_deref() {
                        if let Ok(next) = EditLearningStore::load(path) {
                            learn = next;
                            dictionary.reload_suggestions(&learn);
                        }
                    }
                    if let Some(path) = dict_path.as_deref() {
                        if let Ok(next) = PersonalDictionary::load(path) {
                            dict = next;
                            dictionary.reload_dictionary(&dict);
                        }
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
                            sync_v11_ui(&prefs, &conns);
                        }
                    }
                }
                Message::RevokeAllCloudConsent => {
                    prefs.privacy_consent.revoke_all();
                    if let Some(p) = &prefs_path {
                        let _ = prefs.save_atomic(p);
                    }
                    sync_v11_ui(&prefs, &conns);
                }

                Message::Loaded(gen, model_id, preview_requested, res) => {
                    if gen != load_gen {
                        continue;
                    }
                    model_loading.set(false);
                    let (next_statuses, next_disk_bytes) = compute_model_inventory();
                    model_status_sig.set(next_statuses);
                    model_disk_bytes_sig.set(next_disk_bytes);
                    let res = res
                        .map_err(|err| {
                            eprintln!("chimein: load error: {err}");
                            models::Failure::Load
                        })
                        .and_then(|loaded| {
                            let path = prefs_path.as_deref().ok_or(models::Failure::Save)?;
                            dictation::save_model_load(
                                &mut prefs,
                                preview_requested,
                                &loaded.capabilities,
                                path,
                            )
                            .map_err(|_| models::Failure::Save)?;
                            Ok(loaded)
                        });
                    match res {
                        Ok(loaded) => {
                            failures.update(|errors| {
                                errors.remove(&model_id);
                            });
                            let active_preview =
                                prefs.live_preview_enabled_for(&loaded.capabilities);
                            current = Some(loaded);
                            selected_model.set(prefs.selected_model_id.clone());
                            live_preview.set(active_preview);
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
                        Err(failure) => {
                            if model_status_sig
                                .get_untracked()
                                .get(&model_id)
                                .is_some_and(|m| m.installed())
                            {
                                failures.update(|errors| {
                                    errors.insert(model_id, failure);
                                });
                            }
                            ready.set(current.is_some());
                            let installed = model_status_sig
                                .get_untracked()
                                .values()
                                .any(|m| m.installed());
                            status.set(UiText::new(|s| {
                                if current.is_some() {
                                    s.pick(
                                        "切换失败，继续使用原模型",
                                        "Switch failed · Previous model still in use",
                                    )
                                } else if installed {
                                    s.pick(
                                        "未能载入所选模型，请重试或切换",
                                        "Could not load selection · Retry or switch models",
                                    )
                                } else {
                                    s.pick(
                                        "请先下载一个语音模型",
                                        "Download one speech model to begin",
                                    )
                                }
                                .into()
                            }));
                            update_menu(status.get_untracked().render(s), false, &recovery);
                        }
                    }
                }
                Message::SwitchModel(next_id)
                    if !running
                        && !model_loading.get_untracked()
                        && uninstalling.get_untracked().is_none() =>
                {
                    if let Ok(reg) = ModelRegistry::default_macos() {
                        match reg.status(&next_id, false) {
                            Ok(ModelStatus::Ready { .. }) => {
                                load_gen += 1;
                                model_loading.set(true);
                                ready.set(false);
                                status.set(UiText::label(Strings::switching_model));
                                let preview_req =
                                    dictation::preview_request_for_model(&prefs, &next_id);
                                spawn_model_load(load_gen, next_id, preview_req);
                            }
                            _ => {
                                help.set(false);
                                tab.set(NavTab::Models);
                                status.set(UiText::new(|s| {
                                    s.pick(
                                        "请先下载要切换的语音模型",
                                        "Download the other speech model before switching",
                                    )
                                    .into()
                                }));
                            }
                        }
                    }
                }
                Message::ToggleLivePreview
                    if !running
                        && !model_loading.get_untracked()
                        && uninstalling.get_untracked().is_none() =>
                {
                    let (qwen_ready, nemotron_ready) = ModelRegistry::default_macos()
                        .map(|reg| {
                            (
                                matches!(
                                    reg.status(QWEN_MODEL_ID, false),
                                    Ok(ModelStatus::Ready { .. })
                                ),
                                matches!(
                                    reg.status(NEMOTRON_MODEL_ID, false),
                                    Ok(ModelStatus::Ready { .. })
                                ),
                            )
                        })
                        .unwrap_or((false, false));
                    let loaded_caps = current.as_ref().map(|e| &e.capabilities);
                    match dictation::plan_live_preview_toggle(
                        &prefs,
                        loaded_caps,
                        qwen_ready,
                        nemotron_ready,
                    ) {
                        dictation::LivePreviewPlan::SaveInPlace {
                            live_preview: next_live,
                            qwen_live_preview: next_qwen,
                        } => {
                            let saved = prefs_path.as_deref().is_some_and(|p| {
                                prefs.save_live_preview(p, next_live, next_qwen).is_ok()
                            });
                            if saved {
                                live_preview.set(
                                    loaded_caps
                                        .is_some_and(|caps| prefs.live_preview_enabled_for(caps)),
                                );
                            } else {
                                eprintln!("chimein: failed to save live_preview preference");
                            }
                        }
                        dictation::LivePreviewPlan::SwitchAndEnable(target_id) => {
                            load_gen += 1;
                            model_loading.set(true);
                            ready.set(false);
                            status.set(UiText::label(Strings::switching_model));
                            spawn_model_load(load_gen, target_id.into(), true);
                        }
                        dictation::LivePreviewPlan::NeedsDownload => {
                            help.set(false);
                            tab.set(NavTab::Models);
                            status.set(UiText::new(|s| {
                                s.pick(
                                    "请先在「模型」页下载 Qwen3-ASR 0.6B 或 Nemotron 3.5",
                                    "Download Qwen3-ASR 0.6B or Nemotron 3.5 in Models first",
                                )
                                .into()
                            }));
                        }
                    }
                }
                Message::ToggleAutoSpaceCjk => {
                    let next = !prefs.auto_space_cjk;
                    let saved = prefs_path
                        .as_deref()
                        .is_some_and(|p| prefs.save_auto_space_cjk(p, next).is_ok());
                    if saved {
                        auto_space_cjk.set(prefs.auto_space_cjk);
                    } else {
                        eprintln!("chimein: failed to save auto_space_cjk preference");
                    }
                }
                Message::ToggleOmitTrailingPeriod => {
                    let next = !prefs.omit_trailing_period;
                    let saved = prefs_path
                        .as_deref()
                        .is_some_and(|p| prefs.save_omit_trailing_period(p, next).is_ok());
                    if saved {
                        omit_trailing_period.set(prefs.omit_trailing_period);
                    } else {
                        eprintln!("chimein: failed to save omit_trailing_period preference");
                    }
                }
                Message::RefreshMicrophones => {
                    // Window open and focus reuse this message. Inline may have
                    // fallen back while Settings stayed open, so reload status.
                    dictionary.refresh_rime_status();
                    mic_list_gen = mic_list_gen.saturating_add(1);
                    let generation = mic_list_gen;
                    thread::spawn(move || {
                        send(Message::MicsUpdated {
                            generation,
                            mics: list_microphones(),
                        });
                    });
                }
                Message::SelectMicrophone(next) if !running => {
                    prefs.microphone_id = next.clone();
                    mic_id.set(next);
                    if let Some(p) = &prefs_path {
                        let _ = prefs.save_atomic(p);
                    }
                }
                Message::Shortcut(action)
                    if !running && tab.get_untracked() == NavTab::Dictation =>
                {
                    shortcuts.handle(action, &mut prefs, prefs_path.as_deref());
                }
                Message::StartDownload(model_id)
                    if dl_cancel.is_none() && uninstalling.get_untracked().is_none() =>
                {
                    let Some(desc) = V1_CATALOG.iter().find(|d| d.id == model_id) else {
                        continue;
                    };
                    let cancel = Arc::new(AtomicBool::new(false));
                    dl_cancel = Some(cancel.clone());
                    failures.update(|errors| {
                        errors.remove(&model_id);
                    });
                    download_state.set(Some(models::Transfer::new(desc)));
                    spawn_model_download(model_id, cancel);
                }
                Message::CancelDownload => {
                    // Keep the slot until the writer has closed and cleaned its .part file.
                    if let Some(flag) = &dl_cancel {
                        flag.store(true, Ordering::Relaxed);
                        download_state.update(|state| {
                            if let Some(t) = state {
                                t.cancelling = true;
                            }
                        });
                    }
                }
                Message::DownloadProgress(model_id, done) => {
                    download_state.update(|state| {
                        if let Some(t) = state.as_mut().filter(|t| t.id == model_id) {
                            t.done = done;
                        }
                    });
                }
                Message::DownloadFinished(model_id, res) => {
                    let cancelled = dl_cancel.take().is_some_and(|f| f.load(Ordering::Relaxed));
                    download_state.set(None);
                    let (next_statuses, next_disk_bytes) = compute_model_inventory();
                    model_status_sig.set(next_statuses);
                    model_disk_bytes_sig.set(next_disk_bytes);
                    match res {
                        Ok(())
                            if !cancelled
                                && current.is_none()
                                && !model_loading.get_untracked() =>
                        {
                            load_gen += 1;
                            model_loading.set(true);
                            status.set(UiText::label(Strings::loading_model));
                            let preview_req =
                                dictation::preview_request_for_model(&prefs, &model_id);
                            spawn_model_load(load_gen, model_id, preview_req);
                        }
                        Ok(()) if !cancelled && !running && !model_loading.get_untracked() => {
                            status.set(UiText::label(Strings::ready));
                        }
                        Err(_) if !cancelled => {
                            failures.update(|errors| {
                                errors.insert(model_id, models::Failure::Download);
                            });
                        }
                        _ => {}
                    }
                }
                Message::RequestUninstallModel(model_id) => {
                    let downloading = download_state.get_untracked().map(|t| t.id);
                    let current_uninstalling = uninstalling.get_untracked();
                    match dictation::check_uninstall_guard(
                        running,
                        model_loading.get_untracked(),
                        downloading,
                        current_uninstalling.as_deref(),
                        &model_id,
                    ) {
                        Ok(()) => confirm_uninstall.set(Some(model_id)),
                        Err(reason) => {
                            confirm_uninstall.set(None);
                            status.set(UiText::new(move |s| reason.label(s).to_owned()));
                        }
                    }
                }
                Message::CancelUninstallModel => {
                    confirm_uninstall.set(None);
                }
                Message::ConfirmUninstallModel(model_id) => {
                    let downloading = download_state.get_untracked().map(|t| t.id);
                    let current_uninstalling = uninstalling.get_untracked();
                    if let Err(reason) = dictation::check_uninstall_guard(
                        running,
                        model_loading.get_untracked(),
                        downloading,
                        current_uninstalling.as_deref(),
                        &model_id,
                    ) {
                        confirm_uninstall.set(None);
                        status.set(UiText::new(move |s| reason.label(s).to_owned()));
                        continue;
                    }
                    confirm_uninstall.set(None);
                    uninstalling.set(Some(model_id.clone()));

                    let active_engine = current
                        .as_ref()
                        .is_some_and(|e| e.capabilities.id == model_id);
                    let was_active =
                        active_engine || (current.is_none() && prefs.selected_model_id == model_id);
                    let unloading_engine = if active_engine { current.take() } else { None };
                    if was_active {
                        load_gen += 1;
                        model_loading.set(true);
                        ready.set(false);
                        live_preview.set(false);
                        status.set(UiText::label(Strings::uninstalling_model));
                        update_menu(s.uninstalling_model(), false, &recovery);
                    }

                    thread::spawn(move || {
                        if let Some(engine) = unloading_engine {
                            engine.supervisor.unload().wait();
                            drop(engine);
                        }
                        let result = ModelRegistry::default_macos()
                            .and_then(|reg| reg.uninstall_managed(&model_id))
                            .map_err(|e| e.to_string());
                        send(Message::UninstallFinished {
                            model_id,
                            was_active,
                            result,
                        });
                    });
                }
                Message::UninstallFinished {
                    model_id,
                    was_active,
                    result,
                } => {
                    uninstalling.set(None);
                    let (next_statuses, next_disk_bytes) = compute_model_inventory();
                    model_status_sig.set(next_statuses);
                    model_disk_bytes_sig.set(next_disk_bytes);

                    let model_label = dictation::model_name(&model_id).to_owned();
                    match result {
                        Err(err) => {
                            eprintln!("chimein: uninstall error for {model_id}: {err}");
                            failures.update(|errors| {
                                errors.insert(model_id.clone(), models::Failure::Uninstall);
                            });
                            if was_active {
                                let still_ready = ModelRegistry::default_macos().is_ok_and(|reg| {
                                    matches!(
                                        reg.status(&model_id, false),
                                        Ok(ModelStatus::Ready { .. })
                                    )
                                });
                                if still_ready {
                                    load_gen += 1;
                                    model_loading.set(true);
                                    let preview_req =
                                        dictation::preview_request_for_model(&prefs, &model_id);
                                    spawn_model_load(load_gen, model_id, preview_req);
                                } else {
                                    model_loading.set(false);
                                }
                            }
                            status.set(UiText::new(move |s| s.uninstall_failed(&model_label)));
                            update_menu(status.get_untracked().render(s), false, &recovery);
                        }
                        Ok(outcome) => {
                            failures.update(|errors| {
                                errors.remove(&model_id);
                            });
                            let freed_size = if outcome.freed_bytes > 0 {
                                format_disk_bytes(outcome.freed_bytes)
                            } else {
                                V1_CATALOG
                                    .iter()
                                    .find(|m| m.id == model_id)
                                    .map(|m| m.formatted_size())
                                    .unwrap_or_else(|| format_disk_bytes(0))
                            };

                            let (still_ready_in_shared, fallback_id) =
                                ModelRegistry::default_macos()
                                    .map(|reg| {
                                        let shared_ready = matches!(
                                            reg.status(&model_id, false),
                                            Ok(ModelStatus::Ready { .. })
                                        );
                                        let fallback = reg
                                            .select_fallback_installed_model(&model_id, false)
                                            .map(str::to_owned);
                                        (shared_ready, fallback)
                                    })
                                    .unwrap_or((false, None));

                            let action = dictation::plan_post_uninstall(
                                &model_id,
                                was_active,
                                still_ready_in_shared,
                                fallback_id,
                            );
                            if let Some(path) = prefs_path.as_deref() {
                                if let Err(err) =
                                    dictation::apply_post_uninstall_prefs(&mut prefs, &action, path)
                                {
                                    eprintln!(
                                        "chimein: failed to save post-uninstall preferences: {err}"
                                    );
                                }
                            }

                            match action {
                                dictation::PostUninstallAction::KeepCurrent => {
                                    status.set(UiText::new(move |s| {
                                        s.uninstall_succeeded(&model_label, &freed_size)
                                    }));
                                    update_menu(status.get_untracked().render(s), false, &recovery);
                                }
                                dictation::PostUninstallAction::ReloadSharedCache(reload_id) => {
                                    load_gen += 1;
                                    model_loading.set(true);
                                    ready.set(false);
                                    let preview_req =
                                        dictation::preview_request_for_model(&prefs, &reload_id);
                                    spawn_model_load(load_gen, reload_id, preview_req);
                                    status.set(UiText::new(move |s| {
                                        s.uninstall_succeeded(&model_label, &freed_size)
                                    }));
                                    update_menu(s.loading_model(), false, &recovery);
                                }
                                dictation::PostUninstallAction::SwitchToFallback(fallback_id) => {
                                    selected_model.set(fallback_id.clone());
                                    load_gen += 1;
                                    model_loading.set(true);
                                    ready.set(false);
                                    let preview_req =
                                        dictation::preview_request_for_model(&prefs, &fallback_id);
                                    spawn_model_load(load_gen, fallback_id.clone(), preview_req);
                                    let fallback_label =
                                        dictation::model_name(&fallback_id).to_owned();
                                    status.set(UiText::new(move |s| {
                                        s.uninstall_switching(
                                            &model_label,
                                            &freed_size,
                                            &fallback_label,
                                        )
                                    }));
                                    update_menu(s.switching_model(), false, &recovery);
                                }
                                dictation::PostUninstallAction::EnterNoModelState => {
                                    selected_model.set(String::new());
                                    ready.set(false);
                                    live_preview.set(false);
                                    model_loading.set(false);
                                    status.set(UiText::new(move |s| {
                                        s.uninstall_no_model_left(&model_label, &freed_size)
                                    }));
                                    update_menu(s.model_missing(), false, &recovery);
                                }
                            }
                        }
                    }
                }
                Message::Key(Key::Purge) => {
                    mac::edit_learn::finish_on_main();
                    if running {
                        let transcribing = !session.recording();
                        session.purge();
                        route = PreviewRoute::Off;
                        delivery::cancel(id);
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
                    }
                    recovery.purge_all();
                    pending_original = None;
                    sync_recovery_signals(&recovery, s.ready(), false);
                }
                Message::Key(Key::MicLost | Key::MicsChanged) => {
                    mic_list_gen = mic_list_gen.saturating_add(1);
                    let mics = list_microphones();
                    let listed = mic_devices(&mics);
                    let route = microphone::reconcile(prefs.microphone_id.as_deref(), &listed);
                    let lost = mic_session
                        && session.recording()
                        && microphone::recording_device_missing(
                            recording_device.as_deref(),
                            &listed,
                        );
                    let note = if mics.is_empty() {
                        s.mic_unavailable().to_owned()
                    } else {
                        route.label(is_zh).to_owned()
                    };
                    devices.set(mics);
                    if lost && session.stop(StopReason::MicDisconnected, now) {
                        if let Some(tx) = controller.take() {
                            let _ = tx.send(Action::Cancel);
                        }
                        session.cancel();
                        delivery::cancel(id);
                        active.set(false);
                        held = false;
                        mic_session = false;
                        recording_device = None;
                        hud.phase(Phase::Failed, dark_now);
                        status.set(UiText::new(move |_| note.clone()));
                        update_menu(status.get_untracked().render(s), false, &recovery);
                    }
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
                Message::CopyOriginalRaw(expected) => {
                    if let Some((kind, gen, raw)) = recovery
                        .original(now)
                        .filter(|(_, gen, _)| *gen == expected)
                    {
                        mac::copy(raw.to_owned(), kind, gen);
                    }
                }
                Message::CopyResult(kind, gen, ok) => {
                    if recovery.matches_generation(kind, gen, now) {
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
                    if let Some(pending_text) = session.awaiting_text().map(str::to_owned) {
                        let revoked = delivery::cancel(id);
                        let uncertain =
                            matches!(route.timeout_receipt(revoked), Receipt::Uncertain);
                        delivery::fallback_copy_on_timeout(id, pending_text, uncertain);
                    } else {
                        let _ = delivery::cancel(id);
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
                        status.set(UiText::label(Strings::timeout_no_final));
                        hud.phase(Phase::TimedOut, dark_now);
                        update_menu(s.timeout_no_final(), false, &recovery);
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
                            let transcribing = !session.recording();
                            session.cancel();
                            route = PreviewRoute::Off;
                            delivery::cancel(id);
                            if let Some(tx) = controller.take() {
                                let _ = tx.send(Action::Cancel);
                            }
                            if transcribing {
                                if let Some(eng) = &current {
                                    eng.supervisor.cancel();
                                }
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
                    timing!("receipt session={ticket} result={result:?}");
                    let Some((text, draft_only)) = session.ack(ticket) else {
                        continue;
                    };
                    active.set(false);
                    held = false;
                    route = PreviewRoute::Off;

                    let (lbl, ph): (fn(&Strings) -> &'static str, Phase) = match result {
                        Receipt::Denied => (Strings::protected_input, Phase::Protected),
                        Receipt::Cancelled => (Strings::cancelled, Phase::Cancelled),
                        Receipt::Entered | Receipt::Local | Receipt::Copied if !draft_only => {
                            if result != Receipt::Entered {
                                let _ = mac::delivery::take_entered_target();
                            }
                            sample_result.set(demo);
                            let gen = recovery.record_succeeded(id, text, now);
                            trial_generation
                                .set((result == Receipt::Local && !demo).then_some(gen));
                            schedule(
                                chimein_core::recovery::SUCCEEDED_RESULT_TTL,
                                Message::ExpireSlot(RecoverySlotKind::RecentSuccess, gen),
                            );
                            match result {
                                Receipt::Copied => (Strings::ready_to_paste, Phase::ReadyToPaste),
                                Receipt::Local => (Strings::local_done, Phase::Done),
                                _ => (Strings::inserted, Phase::Done),
                            }
                        }
                        Receipt::CopiedFallback(cause) => {
                            let reason = if draft_only || cause == Rejection::DurationLimit {
                                DraftReason::DurationLimit
                            } else {
                                DraftReason::NotInserted
                            };
                            let gen = recovery.record_failed(id, text, reason, now);
                            schedule(
                                chimein_core::recovery::FAILED_DRAFT_TTL,
                                Message::ExpireSlot(RecoverySlotKind::FailedDraft, gen),
                            );
                            (Strings::not_inserted_copied, Phase::CopiedFallback)
                        }
                        Receipt::UncertainCopied => {
                            let gen = recovery.record_failed(id, text, DraftReason::Uncertain, now);
                            schedule(
                                chimein_core::recovery::FAILED_DRAFT_TTL,
                                Message::ExpireSlot(RecoverySlotKind::FailedDraft, gen),
                            );
                            (Strings::unconfirmed_copied, Phase::UncertainCopied)
                        }
                        Receipt::Draft(cause) => {
                            let reason = if draft_only || cause == Rejection::DurationLimit {
                                DraftReason::DurationLimit
                            } else {
                                DraftReason::NotInserted
                            };
                            let gen = recovery.record_failed(id, text, reason, now);
                            schedule(
                                chimein_core::recovery::FAILED_DRAFT_TTL,
                                Message::ExpireSlot(RecoverySlotKind::FailedDraft, gen),
                            );
                            if cause == Rejection::CopyFailed {
                                (Strings::copy_draft_failed, Phase::CopyDraftFailed)
                            } else if reason == DraftReason::DurationLimit {
                                (Strings::duration_cap_draft, Phase::DurationCapped)
                            } else {
                                (cause.label(), Phase::DraftOnly)
                            }
                        }
                        _ => {
                            let gen = recovery.record_failed(id, text, DraftReason::Uncertain, now);
                            schedule(
                                chimein_core::recovery::FAILED_DRAFT_TTL,
                                Message::ExpireSlot(RecoverySlotKind::FailedDraft, gen),
                            );
                            (Strings::check_original_field, Phase::CheckTarget)
                        }
                    };
                    if let Some(raw) = pending_original.take() {
                        recovery.attach_original(id, raw);
                    }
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
                    timing!("stop session={id}");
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
                    let loading = model_loading.get_untracked();
                    let Some(loaded) = current.as_ref().filter(|_| !loading) else {
                        let (label, phase): (fn(&Strings) -> &'static str, Phase) = if loading {
                            (Strings::loading_model, Phase::Loading)
                        } else {
                            (Strings::model_missing, Phase::Missing)
                        };
                        status.set(UiText::label(label));
                        hud.phase(phase, dark_now);
                        update_menu(label(&s), false, &recovery);
                        continue;
                    };
                    let practice_sample = matches!(msg, Message::PracticeSample);
                    demo = practice_sample || matches!(msg, Message::Demo);
                    if !demo {
                        let access = mac::mic_permission_cached(true);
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
                    let permit_limit = if dictation::may_invoke_llm(
                        demo,
                        &prefs.writing,
                        conns.active(),
                        &prefs.privacy_consent,
                    ) {
                        LLM_WRITE_PERMIT_LIMIT
                    } else {
                        WRITE_PERMIT_LIMIT
                    };
                    let Some(new_id) = session.begin_with_limit(permit_limit) else {
                        continue;
                    };
                    held = matches!(msg, Message::HoldPress(_));
                    let token = match msg {
                        Message::HoldPress(t) | Message::HandsFreeToggle(t) => t,
                        _ => 0,
                    };
                    let external_or_practice = token != 0 || practice_sample;
                    let overlay_mode = if prefs.live_preview_enabled_for(&loaded.capabilities) {
                        Overlay::Live
                    } else {
                        Overlay::Wave
                    };

                    let (tx_ctrl, control) = mpsc::channel();
                    controller = Some(tx_ctrl);
                    energy.set([0.0; 24]);
                    finishing.set(false);
                    fallback.set(false);
                    active.set(true);
                    status.set(UiText::label(Strings::preparing));
                    update_menu(s.preparing(), true, &recovery);

                    mac::edit_learn::finish_async();
                    delivery::start(
                        new_id,
                        overlay_mode == Overlay::Live,
                        token,
                        practice_sample,
                    );
                    timing!("accepted session={new_id}");
                    let streaming = overlay_mode == Overlay::Live;
                    let source = if demo { Input::Demo } else { Input::Microphone };
                    let preferred_capture_target = if demo {
                        mic_session = false;
                        recording_device = None;
                        None
                    } else {
                        // Reuse the event-driven cached microphone list (kept fresh by
                        // CoreAudio + AVCaptureDevice listeners) so hotkey start never
                        // blocks on synchronous AVCaptureDeviceDiscoverySession or
                        // handy_recorder::list_input_devices().
                        let cached_mics = devices.get_untracked();
                        let listed = mic_devices(&cached_mics);
                        recording_device =
                            microphone::active_device_id(prefs.microphone_id.as_deref(), &listed);
                        mic_session = true;
                        microphone::reconcile(prefs.microphone_id.as_deref(), &listed).capture_id
                    };
                    let notify = Arc::new(move |ev| send(Message::Audio(new_id, ev)));
                    let capture = capture::Capture::prepare(loaded, streaming, notify);
                    thread::spawn(move || {
                        let capture_device =
                            capture_recorder_id_for_target(preferred_capture_target.as_deref());
                        if let Err(e) =
                            capture.and_then(|job| job.run(source, control, capture_device))
                        {
                            send(Message::Audio(new_id, Event::Failed(e.to_string())));
                        }
                    });
                    route = PreviewRoute::start(overlay_mode, external_or_practice);
                    hud.begin(route.layout(), dark_now);
                }
                Message::TextProcessed {
                    ticket,
                    output,
                    draft_only,
                } if ticket == id && running && !session.awaiting_receipt() => {
                    fallback.set(matches!(output.route_used, RouteUsed::FallbackRaw(_)));
                    let deadline = now + session.remaining(now);
                    let finished =
                        delivery::finish_text(id, &output.final_text, prefs.omit_trailing_period);
                    if matches!(route, PreviewRoute::Caption) {
                        hud.preview(&finished, "");
                    }
                    let Some((submitted, session_draft_only)) = session.submit(finished) else {
                        continue;
                    };
                    pending_original = output.changed.then_some(output.original_raw);
                    controller = None;
                    if draft_only || session_draft_only {
                        delivery::finish_duration_cap(
                            id,
                            submitted.to_owned(),
                            prefs.omit_trailing_period,
                        );
                    } else {
                        status.set(UiText::label(Strings::verifying_write));
                        timing!("write_request session={id}");
                        delivery::finish(
                            id,
                            submitted.to_owned(),
                            deadline,
                            prefs.omit_trailing_period,
                        );
                    }
                }
                Message::Audio(ticket, ev) if session.accepts_audio(ticket) => match ev {
                    Event::Opened(opened) if mic_session => {
                        let listed = mic_devices(&devices.get_untracked());
                        recording_device = microphone::listed_id_for_opened(&opened, &listed)
                            .or_else(|| microphone::active_device_id(None, &listed))
                            .or(recording_device);
                    }
                    Event::Opened(_) => {}
                    Event::Ready if session.recording() => {
                        hud.ready();
                        let lbl: fn(&Strings) -> &'static str = if demo {
                            Strings::sample_playback
                        } else {
                            Strings::listening
                        };
                        status.set(UiText::label(lbl));
                        update_menu(lbl(&s), true, &recovery);
                        timing!("ready_ui session={ticket}");
                    }
                    Event::Ready => {}
                    Event::Meter(v) if session.recording() => {
                        hud.meter(v);
                        if tab.get_untracked() == NavTab::Dictation
                            && last_meter_ui.elapsed() >= Duration::from_millis(60)
                        {
                            last_meter_ui = Instant::now();
                            let mut bars = energy.get_untracked();
                            let level = microphone::smooth_level(bars[23], v);
                            bars.rotate_left(1);
                            bars[23] = level;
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
                        status.set(UiText::label(Strings::transcribing));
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
                        let auto_space = prefs.auto_space_cjk;
                        let dict_snap = dict.clone();
                        let conn_snap = conns.active().cloned();
                        let consent_snap = prefs.privacy_consent.clone();
                        let valid = authorization.clone();
                        thread::spawn(move || {
                            timing!("writing_begin session={ticket}");
                            let out = dictation::process(
                                demo,
                                &raw_text,
                                &writing_cfg,
                                auto_space,
                                &dict_snap,
                                conn_snap.as_ref(),
                                &consent_snap,
                                |id| {
                                    let key = keychain::get(id);
                                    anyhow::ensure!(
                                        valid.load(Ordering::Acquire),
                                        "Authorization changed"
                                    );
                                    Ok(key)
                                },
                            );
                            timing!("writing_end session={ticket}");
                            send(Message::TextProcessed {
                                ticket,
                                output: out,
                                draft_only,
                            });
                        });
                    }
                    Event::SilentExit | Event::NotReady => {
                        session.cancel();
                        held = false;
                        controller = None;
                        delivery::cancel(id);
                        active.set(false);
                        let (label, phase): (fn(&Strings) -> &'static str, Phase) =
                            if matches!(ev, Event::NotReady) {
                                (Strings::mic_not_ready, Phase::NotReady)
                            } else {
                                (Strings::no_speech, Phase::SilentExit)
                            };
                        status.set(UiText::label(label));
                        hud.phase(phase, dark_now);
                        update_menu(label(&s), false, &recovery);
                    }
                    Event::Failed(reason) => {
                        session.cancel();
                        held = false;
                        controller = None;
                        delivery::cancel(id);
                        mic_session = false;
                        recording_device = None;
                        if !demo {
                            // Fail-closed: invalidate cached mic permission on capture failure
                            // so a revoked TCC grant is re-checked on the next trigger.
                            mac::invalidate_mic_permission();
                            mic_list_gen = mic_list_gen.saturating_add(1);
                            let generation = mic_list_gen;
                            thread::spawn(move || {
                                send(Message::MicsUpdated {
                                    generation,
                                    mics: list_microphones(),
                                });
                            });
                        }
                        eprintln!("chimein: capture failed: {reason}");
                        active.set(false);
                        status.set(if demo {
                            UiText::new(|s| {
                                s.pick(
                                    "样音识别失败，请重试或切换模型",
                                    "Sample failed · Retry or switch models",
                                )
                                .into()
                            })
                        } else {
                            UiText::label(Strings::mic_unavailable)
                        });
                        hud.phase(Phase::Failed, dark_now);
                        update_menu(status.get_untracked().render(s), false, &recovery);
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

    let rail = dynamic(move || {
        settings::rail(pal, ui.get().1, tab, mark.clone(), |target| {
            send(Message::SelectTab(target));
        })
    });
    let catalog = models::Panel {
        availability: model_status_sig,
        disk_bytes: model_disk_bytes_sig,
        selected: selected_model,
        ready,
        loading: model_loading,
        active,
        transfer: download_state,
        failures,
        confirm_uninstall,
        uninstalling,
    };
    let make_dictation_view = move || {
        use settings::*;
        let (_, s) = ui.get();
        let record = action(
            pal,
            Secondary,
            move || {
                if active.get() && finishing.get() {
                    s.transcribing()
                } else if active.get() {
                    s.pick("完成", "Finish")
                } else {
                    s.pick("开始", "Start")
                }
            },
            || send(Message::Toggle),
        )
        .disabled(move || !ready.get() || (active.get() && finishing.get()));
        let sample_or_setup = move || {
            action(
                pal,
                Secondary,
                move || {
                    if model_loading.get() {
                        s.loading_model()
                    } else if ready.get() {
                        s.pick("播放样音", "Play Sample")
                    } else if download_state.get().is_some() {
                        s.pick("查看下载", "View Download")
                    } else if model_status_sig.with(|models| models.values().any(|m| m.installed()))
                    {
                        s.pick("选择语音模型", "Choose Speech Model")
                    } else {
                        s.pick("下载语音模型", "Download Speech Model")
                    }
                },
                move || {
                    if ready.get_untracked() {
                        send(Message::Demo)
                    } else {
                        select_tab(NavTab::Models)
                    }
                },
            )
            .disabled(move || model_loading.get())
        };
        let recovery = move |kind: RecoverySlotKind, generation: u64| {
            actions()
                .child(action(pal, Secondary, s.copy_btn(), move || {
                    send(Message::CopySlot(kind, generation))
                }))
                .child(action(pal, Link, s.dismiss_btn(), move || {
                    send(Message::DismissSlot(kind, generation))
                }))
        };
        let input = panel(pal)
            .child(shortcuts.render(s, pal, active))
            .child(divider(pal))
            .child(row(
                label(pal, s.microphone_row()),
                picker(
                    pal,
                    s.microphone_row(),
                    move || {
                        devices.with(|mics| {
                            microphone::reconcile(mic_id.get().as_deref(), &mic_devices(mics))
                                .label(s.is_zh())
                                .to_owned()
                        })
                    },
                    move || Some(mic_id.get().unwrap_or_default().into()),
                    |v| {
                        send(Message::SelectMicrophone(
                            (!v.is_empty()).then(|| v.to_owned()),
                        ))
                    },
                )
                .items(move || devices.with(|d| microphone_options(s, d)))
                .on_open(|| send(Message::RefreshMicrophones))
                .disabled(move || active.get()),
            ));
        let recognition = panel(pal)
            .child(catalog.picker(s, pal, status))
            .child(divider(pal))
            .child(row(
                detail(pal, s.live_preview_row(), move || {
                    dictation::live_preview_hint(s, &selected_model.get())
                }),
                toggle(
                    pal,
                    s.live_preview_row(),
                    move || live_preview.get(),
                    move || active.get() || model_loading.get(),
                    || send(Message::ToggleLivePreview),
                ),
            ))
            .child(divider(pal))
            .child(row(
                detail(pal, s.auto_space_cjk_row(), s.auto_space_cjk_hint()),
                toggle(
                    pal,
                    s.auto_space_cjk_row(),
                    move || auto_space_cjk.get(),
                    || false,
                    || send(Message::ToggleAutoSpaceCjk),
                ),
            ))
            .child(divider(pal))
            .child(row(
                detail(
                    pal,
                    s.omit_trailing_period_row(),
                    s.omit_trailing_period_hint(),
                ),
                toggle(
                    pal,
                    s.omit_trailing_period_row(),
                    move || omit_trailing_period.get(),
                    || false,
                    || send(Message::ToggleOmitTrailingPeriod),
                ),
            ));
        let original = move |generation| {
            action(
                pal,
                Secondary,
                s.pick("复制原文", "Copy Original"),
                move || send(Message::CopyOriginalRaw(generation)),
            )
        };
        let trial = view()
            .element_ref(&trial_area)
            .child(row(
                view()
                    .gap_1()
                    .child(label(pal, s.pick("试一下", "Try dictation")))
                    .child(
                        note(pal, move || {
                            if active.get() {
                                status.get().render(s).to_owned()
                            } else {
                                dictation::trial_hint(s, check.get().permissions.mic).to_owned()
                            }
                        })
                        .accessibility_live_region(|| nsh_core::LiveRegion::Polite),
                    ),
                record,
            ))
            .child(when(
                move || active.get(),
                move || {
                    view().child(divider(pal)).child(row(
                        when(move || !finishing.get(), move || meter(pal, energy, active)),
                        action(pal, Secondary, s.cancel_esc(), || {
                            send(Message::Key(crate::Key::Cancel))
                        }),
                    ))
                },
            ))
            .child(dynamic(move || {
                let generation = trial_generation.get()?;
                let (_, body) = success_text.get().filter(|(id, _)| *id == generation)?;
                let mut rows = view().child(divider(pal)).child(row(
                    view()
                        .gap_1()
                        .child(note(pal, s.latest_success_title()))
                        .child(
                            label(pal, body)
                                .accessibility_live_region(|| nsh_core::LiveRegion::Polite),
                        ),
                    recovery(RecoverySlotKind::RecentSuccess, generation),
                ));
                if let Some((_, raw)) = original_raw_text.get().filter(|(id, _)| *id == generation)
                {
                    rows = rows.child(divider(pal)).child(row(
                        view()
                            .gap_1()
                            .child(note(pal, s.original_transcript_label()))
                            .child(label(pal, raw)),
                        original(generation),
                    ));
                }
                Some(rows)
            }));
        let assistance = panel(pal)
            .child(trial)
            .child(divider(pal))
            .child(row(
                detail(
                    pal,
                    s.pick("跨应用输入", "Cross-app input"),
                    move || {
                        dictation::cross_app_hint(s, check.get().permissions.ax, shortcuts.bound())
                    },
                ),
                action(pal, Secondary, s.cross_app_setup(), move || {
                    mac::dialogs::cross_app(s.is_zh())
                }),
            ))
            .child(when(
                move || guiding.get() || help.get(),
                move || {
                    view().child(divider(pal)).child(row(
                        note(
                            pal,
                            s.pick(
                                "自带录音仅在本机识别，不开麦、不整理、不写入其他应用。",
                                "Bundled audio runs locally. No mic, Smart Organization or external insertion.",
                            ),
                        ),
                        actions()
                            .child(when(move || ready.get() && !active.get(), sample_or_setup))
                            .child(
                                action(pal, Secondary, s.practice_window(), mac::practice::open)
                                    .disabled(move || active.get() || !ready.get()),
                            ),
                    ))
                },
            ))
            .child(when(
                move || guide_save_failed.get(),
                move || {
                    note(
                        pal,
                        s.pick(
                            "无法保存引导状态，请重试。",
                            "Could not save setup progress. Try again.",
                        ),
                    )
                    .text_color(rgb(pal.status_error))
                },
            ))
            .child(divider(pal))
            .child(row(
                label(pal, s.pick("听写帮助", "Dictation Help")),
                action(
                    pal,
                    Link,
                    move || {
                        if guiding.get() {
                            s.pick("完成引导", "Finish Setup")
                        } else if help.get() {
                            s.pick("收起帮助", "Hide Help")
                        } else {
                            s.pick("显示帮助", "Show Help")
                        }
                    },
                    move || {
                        if guiding.get_untracked() {
                            send(Message::FinishGuide)
                        } else {
                            help.set(!help.get_untracked())
                        }
                    },
                ),
            ));
        scroll().flex_1().child(
            page(pal, s.dictation_tab(), view())
                .child(when(
                    move || !ready.get(),
                    move || {
                        row(
                            value(pal, move || status.get().render(s).to_owned())
                                .accessibility_live_region(|| nsh_core::LiveRegion::Polite)
                                .text_color(move || {
                                    rgb(if !ready.get() && !model_loading.get() {
                                        pal.status_recovery
                                    } else {
                                        pal.text_secondary
                                    })
                                }),
                            sample_or_setup(),
                        )
                    },
                ))
                .child(when(
                    move || fallback.get(),
                    move || {
                        note(
                            pal,
                            s.pick(
                                "文字整理服务失败，已回退到本机处理。",
                                "Text organization service failed. Used local processing.",
                            ),
                        )
                        .text_color(rgb(pal.status_recovery))
                    },
                ))
                .child(dynamic(move || {
                    let (generation, body, reason) = failed_text.get()?;
                    let title = match reason {
                        DraftReason::Uncertain => s.uncertain_draft_title(),
                        DraftReason::DurationLimit => s.duration_cap_draft(),
                        _ => s.latest_failed_title(),
                    };
                    Some(
                        panel(pal).child(row(
                            view()
                                .gap_1()
                                .child(note(pal, title).text_color(rgb(pal.status_recovery)))
                                .child(label(pal, body)),
                            recovery(RecoverySlotKind::FailedDraft, generation),
                        )),
                    )
                }))
                .child(dynamic(move || {
                    let (generation, body) = success_text
                        .get()
                        .filter(|(id, _)| Some(*id) != trial_generation.get())?;
                    let title = if sample_result.get() {
                        s.pick("样音识别结果（保留 60 秒）", "Sample transcript (60 s)")
                    } else {
                        s.latest_success_title()
                    };
                    Some(group(
                        pal,
                        title,
                        panel(pal).child(row(
                            label(pal, body),
                            recovery(RecoverySlotKind::RecentSuccess, generation),
                        )),
                    ))
                }))
                .child(dynamic(move || {
                    let (generation, body) = original_raw_text
                        .get()
                        .filter(|(id, _)| Some(*id) != trial_generation.get())?;
                    Some(group(
                        pal,
                        s.original_transcript_label(),
                        panel(pal).child(row(label(pal, body), original(generation))),
                    ))
                }))
                .child(group(
                    pal,
                    s.pick("快捷键与麦克风", "Shortcuts & Microphone"),
                    input,
                ))
                .child(group(
                    pal,
                    s.pick("语音识别", "Speech Recognition"),
                    recognition,
                ))
                .child(group(
                    pal,
                    s.pick("测试与跨应用", "Test & Cross-App"),
                    assistance,
                )),
        )
    };

    let make_writing_view = move || {
        use settings::*;
        let (_, s) = ui.get();
        let language = s.pick("目标语言", "Target language");
        let translations = [
            ("English", s.pick("英语", "English")),
            (
                "Simplified Chinese",
                s.pick("简体中文", "Simplified Chinese"),
            ),
            ("Japanese", s.pick("日语", "Japanese")),
        ];
        let target = picker(
            pal,
            language,
            move || {
                let target = writing.get().translation_target;
                translations
                    .iter()
                    .find(|(id, _)| *id == target)
                    .map(|(_, name)| name.to_string())
                    .unwrap_or(target)
            },
            move || Some(writing.get().translation_target.into()),
            |id| send(Message::SetTranslationTarget(id.into())),
        )
        .items(
            translations
                .map(|(id, name)| SelectItem::new(id, name))
                .to_vec(),
        );

        let engine_panel = panel(pal).child(row(
            detail(
                pal,
                move || dictation::text_engine_summary(s, connections_sig.get().active()).title,
                move || dictation::text_engine_summary(s, connections_sig.get().active()).subtitle,
            ),
            action(
                pal,
                Secondary,
                move || {
                    dictation::text_engine_summary(s, connections_sig.get().active()).action_label
                },
                move || select_tab(NavTab::Models),
            ),
        ));

        let allow_cloud_label = s.pick("允许发送文字到云端", "Allow sending text to cloud");
        let inline_runtime = move |feature: ConsentFeature,
                                   consent_ax: &'static str,
                                   configure_ax: &'static str,
                                   needs_model: bool,
                                   feature_on: fn(
            &chimein_core::writing::WritingConfig,
        ) -> bool| {
            dynamic(move || {
                let conns_snap = connections_sig.get();
                match conns_snap.active() {
                    Some(c) if c.requires_cloud_consent() => {
                        let c_hint = c.clone();
                        let c_color = c.clone();
                        let checked = move || {
                            connections_sig.get().active().is_some_and(|active| {
                                active.requires_cloud_consent()
                                    && consent_sig.get().is_authorized(feature, active)
                            })
                        };
                        sub_row(
                            view()
                                .gap(px(2.))
                                .child(sub_label(pal, allow_cloud_label))
                                .child(
                                    note(pal, move || {
                                        dictation::cloud_feature_hint(
                                            s,
                                            feature,
                                            feature_on(&writing.get()),
                                            &c_hint,
                                            &consent_sig.get(),
                                        )
                                        .0
                                    })
                                    .text_color(move || {
                                        let (_, warn) = dictation::cloud_feature_hint(
                                            s,
                                            feature,
                                            feature_on(&writing.get()),
                                            &c_color,
                                            &consent_sig.get(),
                                        );
                                        rgb(if warn {
                                            pal.status_recovery
                                        } else {
                                            pal.text_secondary
                                        })
                                    }),
                                ),
                            toggle(
                                pal,
                                consent_ax,
                                checked,
                                || false,
                                move || send(Message::ToggleCloudConsent(feature)),
                            ),
                        )
                    }
                    Some(_) => view().py(px(2.)).child(note(
                        pal,
                        s.pick("本机回环 · 不联网", "Local loopback · Offline"),
                    )),
                    None if needs_model => sub_row(
                        note(
                            pal,
                            s.pick("需配置云端文字模型", "Requires a cloud text model"),
                        )
                        .text_color(move || {
                            rgb(if feature_on(&writing.get()) {
                                pal.status_recovery
                            } else {
                                pal.text_secondary
                            })
                        }),
                        action(pal, Link, s.pick("去配置", "Configure"), move || {
                            select_tab(NavTab::Models)
                        })
                        .accessibility_label(configure_ax),
                    ),
                    None => view()
                        .py(px(2.))
                        .child(note(pal, s.pick("仅本机规则整理", "Local rules only"))),
                }
            })
        };

        let organize_block = view()
            .child(row(
                detail(
                    pal,
                    s.smart_org_label(),
                    s.pick(
                        "去口癖、处理改口和列表。",
                        "Clean up fillers, corrections and lists.",
                    ),
                ),
                toggle(
                    pal,
                    s.smart_org_label(),
                    move || writing.get().smart_organization,
                    || false,
                    || send(Message::ToggleSmartOrg),
                ),
            ))
            .child(sub_group(pal).child(inline_runtime(
                ConsentFeature::Organize,
                s.pick("云端授权：智能整理", "Cloud consent: Smart Organization"),
                "",
                false,
                |w| w.smart_organization,
            )));

        let proofread_block = view()
            .child(row(
                detail(
                    pal,
                    s.proofread_en_label(),
                    s.pick(
                        "轻度修正英文语法，保留中文原文。",
                        "Make light English grammar corrections while keeping Chinese verbatim.",
                    ),
                ),
                toggle(
                    pal,
                    s.proofread_en_label(),
                    move || writing.get().english_proofread,
                    || false,
                    || send(Message::ToggleProofreadEn),
                ),
            ))
            .child(sub_group(pal).child(inline_runtime(
                ConsentFeature::ProofreadEn,
                s.pick(
                    "云端授权：英文语法纠错",
                    "Cloud consent: English Proofreading",
                ),
                s.pick(
                    "为英文语法纠错配置文字模型",
                    "Configure text model for English Proofreading",
                ),
                true,
                |w| w.english_proofread,
            )));

        let translate_block = view()
            .child(row(
                detail(
                    pal,
                    s.explicit_translate_label(),
                    s.pick(
                        "句尾说「翻译一下」或“translate this”。",
                        "End with “translate this” or 「翻译一下」.",
                    ),
                ),
                toggle(
                    pal,
                    s.explicit_translate_label(),
                    move || writing.get().explicit_translation,
                    || false,
                    || send(Message::ToggleExplicitTranslate),
                ),
            ))
            .child(
                sub_group(pal)
                    .child(sub_row(sub_label(pal, language), target))
                    .child(inline_runtime(
                        ConsentFeature::Translate,
                        s.pick(
                            "云端授权：按口令翻译",
                            "Cloud consent: Translate on request",
                        ),
                        s.pick(
                            "为按口令翻译配置文字模型",
                            "Configure text model for Translate on request",
                        ),
                        true,
                        |w| w.explicit_translation,
                    )),
            );

        let features_panel = panel(pal)
            .child(organize_block)
            .child(divider(pal))
            .child(proofread_block)
            .child(divider(pal))
            .child(translate_block);

        let privacy_note = s.pick(
            "音频永远留在 Mac 本机。云端授权按功能默认关闭，切换服务商、地址或模型时自动重置。",
            "Audio always stays on this Mac. Cloud consent defaults off per feature and resets automatically if you change provider, endpoint, or model.",
        );

        scroll().flex_1().child(
            page(pal, s.writing_tab(), view())
                .child(group(pal, s.pick("处理引擎", "Text Engine"), engine_panel))
                .child(group(
                    pal,
                    s.pick("整理与翻译", "Formatting & Translation"),
                    features_panel,
                ))
                .child(note(pal, privacy_note)),
        )
    };

    let make_dictionary_view = move || dictionary.render(ui.get().1, pal);

    let make_models_view = move || {
        use settings::*;
        let (_, s) = ui.get();
        let empty = s.pick(
            "支持 OpenRouter、OpenAI、DeepSeek、Gemini 及自定义 OpenAI 兼容接口（或 Anthropic）。API Key 仅存钥匙串，保存或测试连接不会自动开启云端授权。",
            "Connect OpenRouter, OpenAI, DeepSeek, Gemini, or any custom OpenAI-compatible (or Anthropic) endpoint. API keys stay in Keychain; saving or testing never enables cloud consent.",
        );
        let connections = panel(pal)
            .child(when(
                move || connections_sig.with(|c| c.connections.is_empty()),
                move || {
                    row(
                        detail(
                            pal,
                            s.pick("尚未添加云端文字模型", "No cloud text models yet"),
                            empty,
                        ),
                        view(),
                    )
                },
            ))
            .child(each(
                move || connections_sig.get().connections,
                |c| c.id.clone(),
                move |conn, index| {
                    view()
                        .child(when(move || index.get() > 0, move || divider(pal)))
                        .child(connection_row(
                            pal,
                            s,
                            conn,
                            connections_sig,
                            keychain_present_sig,
                        ))
                },
            ));
        let text_models = view()
            .gap_2()
            .child(group_with_action(
                pal,
                s.pick("文本模型 · 云端 BYOK", "Text Models · Cloud BYOK"),
                action(pal, Primary, s.add_connection_btn(), || {
                    send(Message::OpenConnectionEditor(None))
                }),
                view()
                    .gap_2()
                    .child(connection_editor.render(s, pal))
                    .child(connections),
            ))
            .child(when(
                move || !test_status.get().render(s).is_empty(),
                move || {
                    note(pal, move || test_status.get().render(s).to_owned())
                        .accessibility_live_region(|| nsh_core::LiveRegion::Polite)
                        .text_color(move || {
                            rgb(if test_failed.get() {
                                pal.status_error
                            } else {
                                pal.text_secondary
                            })
                        })
                },
            ))
            .child(note(
                pal,
                s.pick(
                    "API Key 仅保存在本机钥匙串中，保存或测试连接不会自动开启云端授权；云端连接需在「智能整理」按功能开启授权后才会发送文字。",
                    "API keys stay in macOS Keychain. Saving or testing never enables cloud consent; authorize cloud features individually in Smart Organization.",
                ),
            ));

        catalog.render(
            s,
            pal,
            value(pal, move || status.get().render(s).to_owned())
                .accessibility_live_region(|| nsh_core::LiveRegion::Polite),
            text_models,
        )
    };

    let make_privacy_view = move || {
        use settings::*;
        let (_, s) = ui.get();
        let access = panel(pal)
            .child(row(
                label(pal, s.pick("麦克风权限", "Microphone Access")),
                actions()
                    .child(
                        value(pal, move || check.get().permissions.mic.label(s)).text_color(
                            move || {
                                rgb(if check.get().permissions.mic == MicAccess::Granted {
                                    pal.text_secondary
                                } else {
                                    pal.status_recovery
                                })
                            },
                        ),
                    )
                    .child(action(
                        pal,
                        Secondary,
                        s.pick("打开系统设置", "Open Settings"),
                        || mac::settings(mac::Pane::Microphone),
                    )),
            ))
            .child(divider(pal))
            .child(row(
                label(pal, s.pick("辅助功能权限", "Accessibility Access")),
                actions()
                    .child(
                        value(pal, move || match check.get().permissions.ax {
                            Some(true) => s.pick("已开启", "Granted"),
                            Some(false) => s.pick("未开启", "Not granted"),
                            None => s.pick("未知", "Unknown"),
                        })
                        .text_color(move || {
                            rgb(if check.get().permissions.ax == Some(true) {
                                pal.text_secondary
                            } else {
                                pal.status_recovery
                            })
                        }),
                    )
                    .child(action(
                        pal,
                        Secondary,
                        s.pick("打开辅助功能", "Open Accessibility"),
                        || mac::settings(mac::Pane::Accessibility),
                    )),
            ))
            .child(when(
                move || !check.get().notice(s).is_empty(),
                move || {
                    note(pal, move || check.get().notice(s))
                        .accessibility_live_region(|| nsh_core::LiveRegion::Polite)
                        .text_color(move || {
                            rgb(if check.get().permissions.granted() {
                                pal.text_secondary
                            } else {
                                pal.status_recovery
                            })
                        })
                        .pb_2()
                },
            ));
        let recheck = action(
            pal,
            Secondary,
            s.pick("重新检查权限", "Recheck Permissions"),
            || send(Message::RecheckPermissions),
        );

        let policy = s.pick(
            "语音采集与识别始终在本机完成，音频永不上传；个人词典留在本机；云端文字处理默认全部关闭，仅按功能并绑定当前目标地址与模型后才发送本次听写文字。",
            "Audio capture and speech recognition stay on this Mac. Your personal dictionary stays local. Cloud text processing is off by default and strictly bound per feature to the active provider, endpoint, and model.",
        );
        let processing = panel(pal).child(row(
            detail(pal, s.audio_stays_local(), policy),
            local(pal, s),
        ));

        let overview_title = move || match connections_sig.get().active() {
            Some(c) if c.requires_cloud_consent() => format!("{} · {}", c.name, c.model),
            Some(c) => format!(
                "{} · {} · {}",
                c.name,
                c.model,
                s.pick("本机回环", "Local loopback")
            ),
            None => s
                .pick("未启用云端连接", "No cloud connection active")
                .to_owned(),
        };
        let overview_detail = move || {
            let conns_snap = connections_sig.get();
            let consent_snap = consent_sig.get();
            match conns_snap.active() {
                Some(c) if c.requires_cloud_consent() => {
                    let mut granted = Vec::new();
                    if consent_snap.is_authorized(ConsentFeature::Organize, c) {
                        granted.push(s.smart_org_label());
                    }
                    if consent_snap.is_authorized(ConsentFeature::ProofreadEn, c) {
                        granted.push(s.proofread_en_label());
                    }
                    if consent_snap.is_authorized(ConsentFeature::Translate, c) {
                        granted.push(s.explicit_translate_label());
                    }
                    let summary = if granted.is_empty() {
                        s.pick(
                            "已授权功能：无（全部关闭）",
                            "Authorized features: None (all off)",
                        )
                        .to_owned()
                    } else {
                        format!(
                            "{}{}",
                            s.pick("已授权功能：", "Authorized features: "),
                            granted.join(s.pick("、", ", "))
                        )
                    };
                    format!("{summary}\n{}", c.base_url)
                }
                Some(c) => format!(
                    "{}\n{}",
                    s.pick(
                        "本地回环连接不会发送数据到外部网络。",
                        "Local loopback stays on this Mac and never sends data to external servers.",
                    ),
                    c.base_url
                ),
                None => s
                    .pick(
                        "当前没有文字离开这台 Mac。可在「模型」中添加连接并在「智能整理」中按功能授权。",
                        "No text leaves this Mac. Add a connection in Models and authorize features in Smart Organization.",
                    )
                    .to_owned(),
            }
        };
        let cloud_overview = panel(pal)
            .child(row(
                detail(pal, overview_title, overview_detail),
                action(
                    pal,
                    Secondary,
                    s.pick("前往智能整理", "Open Smart Organization"),
                    move || select_tab(NavTab::Writing),
                ),
            ))
            .child(divider(pal))
            .child(row(
                detail(
                    pal,
                    s.pick("一键撤销云端授权", "One-click cloud revocation"),
                    s.pick(
                        "立即关闭所有功能的云端文字授权并清除目标绑定，不影响本机识别与本地词典。",
                        "Immediately turns off all cloud text authorizations and clears destination binding without affecting local dictation or your dictionary.",
                    ),
                ),
                action(
                    pal,
                    Danger,
                    s.pick("撤销全部云端授权", "Revoke All Cloud Authorizations"),
                    || send(Message::RevokeAllCloudConsent),
                ),
            ));

        scroll().flex_1().child(
            page(pal, s.privacy_tab(), view())
                .child(group_with_action(
                    pal,
                    s.pick("系统权限", "System permissions"),
                    recheck,
                    access,
                ))
                .child(group(
                    pal,
                    s.pick("本地优先边界", "Local-first boundary"),
                    processing,
                ))
                .child(group(
                    pal,
                    s.pick("云端文字授权总览", "Cloud text authorization overview"),
                    cloud_overview,
                )),
        )
    };

    let tab_page = |target: NavTab, content: AnyElement| {
        view()
            .flex_1()
            .min_h(px(0.))
            .style_when(move || tab.get() != target, |s| s.hidden())
            .child(content)
    };

    view()
        .flex_1()
        .bg(rgb(pal.surface_canvas))
        .flex_row()
        .child(rail)
        .child(
            view()
                .flex_1()
                .pt_4()
                .pl_3()
                .pr_5()
                .pb_2()
                .gap_1()
                .child(when(
                    move || language_save_failed.get(),
                    move || {
                        settings::note(pal, move || ui.get().1.language_save_error())
                            .accessibility_live_region(|| nsh_core::LiveRegion::Polite)
                            .text_color(rgb(pal.status_recovery))
                    },
                ))
                .child(tab_page(NavTab::Dictation, dynamic(make_dictation_view)))
                .child(tab_page(NavTab::Writing, dynamic(make_writing_view)))
                .child(tab_page(NavTab::Dictionary, dynamic(make_dictionary_view)))
                .child(tab_page(NavTab::Models, dynamic(make_models_view)))
                .child(tab_page(NavTab::Privacy, dynamic(make_privacy_view)))
                .child(settings::note(pal, concat!("v", env!("CARGO_PKG_VERSION"))).self_end()),
        )
}

fn mic_devices(mics: &[MicInfo]) -> Vec<microphone::MicDevice> {
    mics.iter()
        .map(|mic| microphone::MicDevice {
            id: mic.id.clone(),
            name: mic.name.clone(),
            is_default: mic.is_default,
        })
        .collect()
}

fn resolve_capture_recorder_id_for_target(
    target: Option<&str>,
    list_ids: impl FnOnce() -> Vec<String>,
) -> Option<String> {
    let target = target?;
    let ids = list_ids();
    microphone::recorder_id(Some(target), &ids)
}

fn capture_recorder_id_for_target(target: Option<&str>) -> Option<String> {
    resolve_capture_recorder_id_for_target(target, || {
        handy_recorder::list_input_devices()
            .map(|list| list.into_iter().map(|device| device.id).collect::<Vec<_>>())
            .unwrap_or_default()
    })
}

fn microphone_options(s: Strings, devices: &[MicInfo]) -> Vec<SelectItem> {
    std::iter::once(SelectItem::new("", s.system_default_mic()))
        .chain(
            devices
                .iter()
                .map(|m| SelectItem::new(m.id.clone(), m.name.clone())),
        )
        .collect()
}

fn connection_row(
    pal: Palette,
    s: Strings,
    conn: ReadSignal<ConnectionProfile>,
    connections_sig: Signal<ConnectionsStore>,
    keychain_present_sig: Signal<HashSet<String>>,
) -> impl IntoElement {
    use settings::*;
    let selected = move || {
        connections_sig.get().active_connection_id.as_deref() == Some(conn.get().id.as_str())
    };
    let profile = detail(
        pal,
        move || {
            let c = conn.get();
            format!("{} · {}", c.name, c.model)
        },
        move || {
            let c = conn.get();
            let key = if c.kind == ProviderKind::LocalOllama {
                s.pick("旧版回环连接", "Legacy loopback")
            } else if keychain_present_sig.get().contains(&c.id) {
                s.pick("密钥已存入钥匙串", "Key in Keychain")
            } else {
                s.pick("未存密钥", "No key")
            };
            format!("{} · {key}\n{}", c.kind.display_name(s.is_zh()), c.base_url)
        },
    );
    let menu = nsh_base::menu()
        .popup_class(popup(pal))
        .trigger(
            trigger(pal)
                .role(AccessibilityRole::Button)
                .focusable(true)
                .label(move || {
                    format!(
                        "{}: {}",
                        s.pick("管理连接", "Manage connection"),
                        conn.get().name
                    )
                })
                .child(value(pal, s.pick("管理…", "Manage…"))),
        )
        .child(menu_item(
            pal,
            move || {
                if selected() {
                    s.pick("取消选用", "Stop Using")
                } else {
                    s.pick("设为当前", "Use")
                }
            },
            false,
            move || {
                let id = conn.get_untracked().id;
                let active = connections_sig.get_untracked().active_connection_id;
                send(Message::SetActiveConnection(
                    (active.as_ref() != Some(&id)).then_some(id),
                ))
            },
        ))
        .child(menu_item(
            pal,
            s.pick("编辑…", "Edit…"),
            false,
            move || send(Message::OpenConnectionEditor(Some(conn.get_untracked()))),
        ))
        .child(menu_item(
            pal,
            s.pick("测试连通", "Test"),
            false,
            move || send(Message::TestConnection(conn.get_untracked().id)),
        ))
        .child(menu_item(
            pal,
            s.pick("删除", "Delete"),
            true,
            move || send(Message::DeleteConnection(conn.get_untracked().id)),
        ));

    row(
        profile,
        actions()
            .child(when(selected, move || current(pal, s)))
            .child(menu),
    )
}

fn connection_saved_notice(s: Strings, had_consent: bool, has_consent: bool) -> &'static str {
    match (had_consent, has_consent) {
        (true, true) => s.pick(
            "连接已保存（云端授权状态未改变，请前往「智能整理」按功能管理）",
            "Connection saved (cloud consent unchanged; manage features in Smart Organization)",
        ),
        (true, false) => s.pick(
            "连接已保存（目标已变更，原有云端授权已重置，请前往「智能整理」重新开启）",
            "Connection saved (destination changed; prior cloud consent revoked — re-enable in Smart Organization)",
        ),
        (false, _) => s.pick(
            "连接已保存（云端授权默认关闭，请前往「智能整理」按功能开启）",
            "Connection saved (cloud consent remains off until enabled in Smart Organization)",
        ),
    }
}

#[cfg(test)]
mod settings_tests {
    use super::*;

    #[test]
    fn connection_saved_notice_matches_consent_state_transitions() {
        let en = Strings::new(Locale::En);
        let zh = Strings::new(Locale::ZhHans);
        let preserved_en = connection_saved_notice(en, true, true);
        assert!(preserved_en.contains("unchanged"));
        assert!(!preserved_en.contains("remains off"));
        assert!(connection_saved_notice(zh, true, true).contains("状态未改变"));

        assert!(connection_saved_notice(en, true, false).contains("revoked"));
        assert!(connection_saved_notice(zh, true, false).contains("已重置"));

        assert!(connection_saved_notice(en, false, false).contains("remains off"));
        assert!(connection_saved_notice(zh, false, false).contains("默认关闭"));
    }

    #[test]
    fn microphone_choices_keep_system_default_distinct_from_the_current_device() {
        let s = Strings::new(Locale::En);
        let device = MicInfo {
            id: "internal".into(),
            name: "Built-in".into(),
            is_default: true,
        };
        let options = microphone_options(s, &[device]);
        assert_eq!(options.len(), 2);
        assert_eq!(options[0].value.as_str(), "");
        assert_eq!(options[0].title.as_str(), s.system_default_mic());
        assert_eq!(options[1].value.as_str(), "internal");
    }

    #[test]
    fn capture_recorder_id_short_circuits_without_enumerating_for_system_default() {
        let devices = [microphone::MicDevice {
            id: "BuiltInMicrophoneDevice".into(),
            name: "Built-in".into(),
            is_default: true,
        }];
        let route_default = microphone::reconcile(None, &devices);
        // System default (`None`) must never enumerate CoreAudio devices.
        assert_eq!(
            resolve_capture_recorder_id_for_target(route_default.capture_id.as_deref(), || {
                panic!("system default must not enumerate handy_recorder devices");
            }),
            None
        );
        let route_missing = microphone::reconcile(Some("unplugged-usb"), &devices);
        // Missing preferred device falls back to system default without enumerating.
        assert_eq!(
            resolve_capture_recorder_id_for_target(route_missing.capture_id.as_deref(), || {
                panic!("fallback to system default must not enumerate devices");
            }),
            None
        );
        let route_present = microphone::reconcile(Some("BuiltInMicrophoneDevice"), &devices);
        // Present preferred device maps to the handy-recorder id.
        assert_eq!(
            resolve_capture_recorder_id_for_target(route_present.capture_id.as_deref(), || {
                vec!["coreaudio:BuiltInMicrophoneDevice".into()]
            })
            .as_deref(),
            Some("coreaudio:BuiltInMicrophoneDevice")
        );
    }
}
