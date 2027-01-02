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

// Upstream Handy modules synced verbatim; re-exports include Handy-only items.
#[allow(dead_code, unused_imports)]
mod audio_toolkit;
mod capture;
mod connection_ui;
mod consent_store;
mod dictation;
mod dictionary_ui;
#[allow(dead_code, unused_imports)]
mod engine_supervisor;
mod hud;
mod llm;
mod mac;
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
    recovery::{DraftReason, RecoveryStore},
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
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct MicInfo {
    id: String,
    name: String,
    is_default: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CliProbe {
    Version,
    CheckCatalog,
    Cycles,
    Probe,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InitialWindow {
    Hidden,
    Settings { activate: bool },
    Permissions,
}

impl InitialWindow {
    fn is_background(self) -> bool {
        matches!(self, Self::Settings { activate: false })
    }

    fn duplicate_instance_notification(self) -> Option<&'static str> {
        match self {
            Self::Hidden => None,
            Self::Settings { .. } => Some(chimein_macos::wire::SHOW_SETTINGS),
            Self::Permissions => Some(chimein_macos::wire::SHOW_PERMISSIONS),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LaunchMode {
    Worker,
    CliProbe(CliProbe),
    Host { initial_window: InitialWindow },
}

impl LaunchMode {
    fn parse<S: AsRef<str>>(args: &[S]) -> Self {
        let first = args.get(1).map(AsRef::as_ref);
        if first == Some(engine_supervisor::WORKER_FLAG) {
            return Self::Worker;
        }
        if first == Some("--version") {
            return Self::CliProbe(CliProbe::Version);
        }
        let rest = args.get(1..).unwrap_or(&[]);
        let has = |flag: &str| rest.iter().any(|arg| arg.as_ref() == flag);
        if has("--check-catalog") {
            return Self::CliProbe(CliProbe::CheckCatalog);
        }
        if has("--cycles") {
            return Self::CliProbe(CliProbe::Cycles);
        }
        if has("--probe") {
            return Self::CliProbe(CliProbe::Probe);
        }
        let initial_window = if has("--show-permissions") {
            InitialWindow::Permissions
        } else if has("--show-settings") {
            InitialWindow::Settings { activate: true }
        } else if has("--ime-service") {
            InitialWindow::Hidden
        } else if has("--background") {
            InitialWindow::Settings { activate: false }
        } else {
            InitialWindow::Settings { activate: true }
        };
        Self::Host { initial_window }
    }
}

static INITIAL_WINDOW: OnceLock<InitialWindow> = OnceLock::new();

#[derive(Clone, Debug, PartialEq, Eq)]
struct LocalTrialResult {
    id: u64,
    is_sample: bool,
    text: String,
    original: Option<String>,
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
    ExpireFailedDraft(u64),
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
    SetLivePreview(bool),
    SetAutoSpaceCjk(bool),
    SetOmitTrailingPeriod(bool),
    SelectMicrophone(Option<String>),
    RefreshMicrophones,
    RefreshPermissionsQuiet,
    ShowPermissions,
    Shortcut(shortcut_ui::Action),
    CopyFailedDraft(u64),
    CopyFailedOriginal(u64),
    DismissFailedDraft(u64),
    FailedCopyResult(u64, bool),
    CopyLocalResult(u64),
    CopyLocalOriginal(u64),
    DismissLocalResult(u64),
    LocalCopyResult(bool),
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
    SetCleanUpSpeech(bool),
    UseCloudCleanUp,
    UseLocalCleanUp,
    SetProofreadEn(bool),
    SetTranslateOnRequest(bool),
    ConfirmPendingConsent,
    ConfirmPendingLocalCleanUp,
    CancelPendingConsent,
    SetTranslationTarget(String),
    OpenConnectionEditor(Option<ConnectionProfile>),
    ConnectionSaved(ConnectionProfile),
    SetActiveConnection(Option<String>),
    TestConnection(String),
    TestConnectionDone(String, Result<(u128, String), String>),
    DeleteConnection(String),
    RetryKeychainDelete(String),
    RetrySaveRevocation,
    OpenDictionaryEditor,
    Dictionary(dictionary_ui::Action),
    EditLearningUpdated,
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

fn resolve_startup_strings() -> Strings {
    let saved = Preferences::default_path()
        .ok()
        .and_then(|p| Preferences::load(&p).ok())
        .and_then(|p| p.ui_language);
    Strings::new(saved.unwrap_or_else(detect_locale))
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
    let args: Vec<String> = std::env::args().collect();
    match LaunchMode::parse(&args) {
        LaunchMode::Worker => std::process::exit(engine_supervisor::run_worker()),
        LaunchMode::CliProbe(CliProbe::Version) => {
            println!("ChimeIn {}", env!("CARGO_PKG_VERSION"));
        }
        LaunchMode::CliProbe(CliProbe::CheckCatalog) => {
            capture::check_catalog().unwrap();
        }
        LaunchMode::CliProbe(CliProbe::Cycles) => {
            capture::cycles().unwrap();
        }
        LaunchMode::CliProbe(CliProbe::Probe) => {
            capture::probe().unwrap();
        }
        LaunchMode::Host { initial_window } => {
            let _instance_lock = match chimein_macos::wire::InstanceLock::default_path()
                .and_then(|path| Ok(chimein_macos::wire::InstanceLock::try_acquire(&path)?))
            {
                Ok(Some(lock)) => Some(lock),
                Ok(None) => {
                    if let Some(notification) = initial_window.duplicate_instance_notification() {
                        chimein_macos::wire::post_notification(notification);
                    }
                    std::process::exit(0);
                }
                Err(err) => {
                    eprintln!("chimein: single-instance lock warning: {err}");
                    None
                }
            };

            let _ = INITIAL_WINDOW.set(initial_window);
            let startup_strings = resolve_startup_strings();

            use nsh_platform_macos::{run_app, ActivationPolicy, AppOptions, AppSource, Root};
            let _ = run_app(
                AppSource::Rust(
                    Root::of::<App>()
                        .capabilities_json(r#"{"application":true,"windows":{"overlay":true}}"#),
                ),
                AppOptions {
                    title: startup_strings.app_display_name().into(),
                    size: (700, 620),
                    keep_alive_on_close: true,
                    background: initial_window.is_background(),
                    activation_policy: ActivationPolicy::Accessory,
                    ..Default::default()
                },
            );
            chimein_macos::wire::clear_host_ready();
        }
    }
}

#[component]
pub fn App() -> impl IntoElement {
    let initial_window = *INITIAL_WINDOW
        .get()
        .unwrap_or(&InitialWindow::Settings { activate: true });
    let mut attrs = WindowAttributes::default();
    attrs.close_on_press = Some(false);
    attrs.min_size = Some(Some(size(px(480.), px(420.))));
    if initial_window == InitialWindow::Hidden {
        attrs.activate = Some(false);
    }
    let window_title = signal(resolve_startup_strings().app_display_name().to_owned());
    app_window()
        .id("main")
        .title(move || window_title.get())
        .default_size(size(px(700.0), px(620.0)))
        .attributes(attrs)
        .content(move || surface(window_title))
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

fn surface(window_title: Signal<String>) -> impl IntoElement {
    let settings = current_window();
    let window = settings.clone();
    let initial_window = *INITIAL_WINDOW
        .get()
        .unwrap_or(&InitialWindow::Settings { activate: true });
    let show_permissions = initial_window == InitialWindow::Permissions;
    if initial_window == InitialWindow::Hidden {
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

    let initial_conns = conns_path
        .as_ref()
        .and_then(|p| ConnectionsStore::load(p).ok())
        .unwrap_or_default();
    let (mut initial_prefs, initial_migration) = prefs_path
        .as_ref()
        .and_then(|p| {
            let existed = p.is_file();
            let (mut prefs, migration) =
                Preferences::load_and_reconcile(p, initial_conns.active()).ok()?;
            let marker_revoked = consent_store::apply_pending_revocation_marker(&mut prefs, p);
            if existed && (migration.changed || marker_revoked) {
                let _ = prefs.save_atomic(p);
            }
            Some((prefs, migration))
        })
        .unwrap_or_else(|| (Preferences::default(), Default::default()));
    mac::edit_learn::set_learn_enabled(initial_prefs.learn_from_post_dictation_edits);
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
    window_title.set(s.app_display_name().to_owned());
    localize_app_menu(s);

    let initial_perms = Permissions::read();
    let tab = signal(NavTab::Dictation);
    let permissions_expanded = signal(show_permissions || !initial_perms.granted());
    let permissions_area = element_ref();
    let pending_consent = signal(None::<consent_store::PendingConsent>);
    let consent_area = element_ref();
    let revocation_save_failed = signal(false);
    let failed_keychain_delete = signal(None::<String>);
    effect(move || {
        let open = pending_consent.get().is_some();
        mac::set_consent_dialog_open(open);
        if open {
            consent_area.reveal(
                RevealOptions::default()
                    .vertical(ScrollAlignment::End)
                    .animated(false),
            );
        }
    });
    if show_permissions {
        let perm_ref = permissions_area;
        spawn(async move {
            timer(Duration::from_millis(80)).await;
            perm_ref.reveal(
                RevealOptions::default()
                    .vertical(ScrollAlignment::Start)
                    .animated(false),
            );
        });
    }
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
        if target != NavTab::Writing {
            if connection_editor.is_open() {
                connection_editor.close();
            }
            if pending_consent.get_untracked().is_some() {
                pending_consent.set(None);
            }
        }
        if target != NavTab::Models && confirm_uninstall.get_untracked().is_some() {
            confirm_uninstall.set(None);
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
        pending_consent.set(None);
        confirm_uninstall.set(None);
        help.set(false);
        window.hide();
    });
    let mic_id = signal(initial_prefs.microphone_id.clone());
    let devices = signal(Vec::<MicInfo>::new());

    let writing = signal(initial_prefs.writing.clone());
    let model_loading = signal(true);
    let local_result = signal(Option::<LocalTrialResult>::None);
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
    let test_status = signal(if initial_migration.cleared_legacy_and_blocked {
        UiText::new(|s| {
            s.pick(
                "升级后已清除未生效的旧版云端授权组合，请按需逐项重新确认开启。",
                "Cleared legacy blocked cloud settings on upgrade. Confirm each cloud feature again to turn it on.",
            )
            .into()
        })
    } else {
        UiText::default()
    });

    let failed_text = signal(Option::<(u64, String, DraftReason)>::None);
    let failed_original = signal(Option::<(u64, String)>::None);
    effect(move || {
        let has_trial_result =
            local_result.with(|r| r.as_ref().is_some_and(|item| !item.is_sample));
        if active.get() || has_trial_result {
            trial_area.reveal(
                RevealOptions::default()
                    .vertical(ScrollAlignment::Nearest)
                    .animated(false),
            );
        }
    });
    let download_state = signal(None::<models::Transfer>);
    let failures = signal(HashMap::<String, models::Failure>::new());
    let check = signal(PermissionCheck::new(initial_perms));

    let (tx, mut rx) = unbounded_channel();
    UI.set(tx).ok();

    mac::setup(s);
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

    let _task = spawn(async move {
        let mut prefs = initial_prefs;
        let mut conns = initial_conns;
        let mut dict = initial_dict.unwrap_or_default();
        let mut learn = initial_learn;
        let mut authorization = Arc::new(AtomicBool::new(true));
        let mut auth_version: u64 = 1;
        let mut current = None::<LoadedEngine>;
        let mut load_gen: u64 = 1;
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

        let sync_recovery_signals = |rec: &RecoveryStore, is_active: bool| {
            let now = Instant::now();
            let snap = rec.snapshot(now);
            failed_original.set(rec.original(now).map(|(gen, raw)| (gen, raw.to_owned())));
            failed_text.set(snap.latest_failed.map(|e| {
                (
                    e.generation,
                    e.text,
                    e.reason.unwrap_or(DraftReason::NotInserted),
                )
            }));
            chimein_macos::wire::set_host_recording(is_active);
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
                    | Message::UseLocalCleanUp
                    | Message::SetCleanUpSpeech(false)
                    | Message::SetProofreadEn(false)
                    | Message::SetTranslateOnRequest(false)
                    | Message::RevokeAllCloudConsent
                    | Message::Key(Key::Purge)
            ) {
                auth_version = auth_version.saturating_add(1);
                authorization.store(false, Ordering::Release);
                authorization = Arc::new(AtomicBool::new(true));
                if pending_consent.get_untracked().is_some() {
                    pending_consent.set(None);
                }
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
                        continue;
                    }
                    let saved = prefs_path
                        .as_ref()
                        .is_some_and(|path| prefs.save_ui_language(path, next).is_ok());
                    if !saved {
                        language_save_failed.set(true);
                        continue;
                    }
                    let next_strings = Strings::new(next.unwrap_or_else(detect_locale));
                    ui.set((next, next_strings));
                    window_title.set(next_strings.app_display_name().to_owned());
                    localize_app_menu(next_strings);
                    hud.set_locale(next_strings.locale);
                    chimein_macos::on_main(move |_| {
                        mac::practice::set_language(next_strings.is_zh())
                    });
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
                Message::ShowPermissions => {
                    dictionary.refresh_rime_status();
                    select_tab(NavTab::Dictation);
                    permissions_expanded.set(true);
                    let mut next = check.get_untracked();
                    next.permissions = Permissions::read();
                    check.set(next);
                    settings.focus();
                    let perm_ref = permissions_area;
                    spawn(async move {
                        timer(Duration::from_millis(60)).await;
                        perm_ref.reveal(
                            RevealOptions::default()
                                .vertical(ScrollAlignment::Start)
                                .animated(false),
                        );
                    });
                }
                Message::RefreshPermissionsQuiet => {
                    let fresh = Permissions::read();
                    check.update(|state| {
                        state.permissions = fresh;
                    });
                    if !fresh.granted() {
                        permissions_expanded.set(true);
                    }
                    if fresh.ax == Some(true)
                        && !running
                        && !shortcuts.is_editing()
                        && (prefs.hold_shortcut.is_some() || prefs.hands_free_shortcut.is_some())
                        && !mac::shortcuts::has_active_tap()
                    {
                        apply_shortcuts_to_shell(&prefs);
                    }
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
                    if !next.permissions.granted() {
                        permissions_expanded.set(true);
                    }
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
                Message::SetCleanUpSpeech(want) => {
                    if !want {
                        let outcome = consent_store::disable_feature_and_revoke(
                            &mut prefs,
                            prefs_path.as_deref(),
                            ConsentFeature::Organize,
                        );
                        revocation_save_failed.set(!outcome.persisted);
                        if !outcome.persisted {
                            test_failed.set(true);
                            test_status.set(UiText::new(|s| {
                                s.pick(
                                    "已暂停发送，撤销未保存，请重试。",
                                    "Sending paused. Revocation wasn't saved. Try again.",
                                )
                                .into()
                            }));
                        }
                        sync_v11_ui(&prefs, &conns);
                    } else if let Some(conn) = conns.active() {
                        if conn.requires_cloud_consent() {
                            if revocation_save_failed.get_untracked() {
                                test_failed.set(true);
                                test_status.set(UiText::new(|s| {
                                    s.pick(
                                        "请先重试保存之前的撤销，再开启云端功能。",
                                        "Retry saving the previous revocation before turning on a cloud feature.",
                                    )
                                    .into()
                                }));
                            } else if !prefs.writing.smart_organization {
                                pending_consent.set(Some(consent_store::PendingConsent::capture(
                                    ConsentFeature::Organize,
                                    conn,
                                    prefs.writing.translation_target.clone(),
                                    true,
                                    auth_version,
                                )));
                            }
                        } else if consent_store::commit_local_writing_change(
                            &mut prefs,
                            prefs_path.as_deref(),
                            |p| p.writing.smart_organization = true,
                        )
                        .is_ok()
                        {
                            sync_v11_ui(&prefs, &conns);
                        } else {
                            test_failed.set(true);
                            test_status.set(UiText::new(|s| {
                                s.pick(
                                    "无法保存文字处理设置，请重试。",
                                    "Could not save text processing settings. Try again.",
                                )
                                .into()
                            }));
                        }
                    } else if consent_store::commit_local_writing_change(
                        &mut prefs,
                        prefs_path.as_deref(),
                        |p| p.writing.smart_organization = true,
                    )
                    .is_ok()
                    {
                        sync_v11_ui(&prefs, &conns);
                    } else {
                        test_failed.set(true);
                        test_status.set(UiText::new(|s| {
                            s.pick(
                                "无法保存文字处理设置，请重试。",
                                "Could not save text processing settings. Try again.",
                            )
                            .into()
                        }));
                    }
                }
                Message::UseCloudCleanUp => {
                    if let Some(conn) = conns.active() {
                        if conn.requires_cloud_consent() {
                            if revocation_save_failed.get_untracked() {
                                test_failed.set(true);
                                test_status.set(UiText::new(|s| {
                                    s.pick(
                                        "请先重试保存之前的撤销，再开启云端功能。",
                                        "Retry saving the previous revocation before turning on a cloud feature.",
                                    )
                                    .into()
                                }));
                            } else if conn.kind == ProviderKind::Anthropic
                                && !keychain_present_sig.get_untracked().contains(&conn.id)
                            {
                                test_failed.set(true);
                                test_status.set(UiText::new(|s| {
                                    s.pick(
                                        "缺少必需的 API 密钥，请先编辑连接并保存密钥。",
                                        "Missing required API key. Edit the connection and save a key first.",
                                    )
                                    .into()
                                }));
                            } else {
                                pending_consent.set(Some(consent_store::PendingConsent::capture(
                                    ConsentFeature::Organize,
                                    conn,
                                    prefs.writing.translation_target.clone(),
                                    false,
                                    auth_version,
                                )));
                            }
                        }
                    }
                }
                Message::UseLocalCleanUp => {
                    let outcome =
                        consent_store::switch_organize_to_local(&mut prefs, prefs_path.as_deref());
                    revocation_save_failed.set(!outcome.persisted);
                    if outcome.persisted {
                        test_failed.set(false);
                        test_status.set(UiText::new(|s| {
                            s.pick(
                                "整理口语已改用本机规则，云端授权已撤销。",
                                "Clean Up Speech switched to Local Rules. Cloud access revoked.",
                            )
                            .into()
                        }));
                    } else {
                        test_failed.set(true);
                        test_status.set(UiText::new(|s| {
                            s.pick(
                                "已暂停发送，撤销未保存，请重试。",
                                "Sending paused. Revocation wasn't saved. Try again.",
                            )
                            .into()
                        }));
                    }
                    sync_v11_ui(&prefs, &conns);
                }
                Message::SetProofreadEn(want) => {
                    if !want {
                        let outcome = consent_store::disable_feature_and_revoke(
                            &mut prefs,
                            prefs_path.as_deref(),
                            ConsentFeature::ProofreadEn,
                        );
                        revocation_save_failed.set(!outcome.persisted);
                        if !outcome.persisted {
                            test_failed.set(true);
                            test_status.set(UiText::new(|s| {
                                s.pick(
                                    "已暂停发送，撤销未保存，请重试。",
                                    "Sending paused. Revocation wasn't saved. Try again.",
                                )
                                .into()
                            }));
                        }
                        sync_v11_ui(&prefs, &conns);
                    } else if let Some(conn) = conns.active() {
                        if conn.requires_cloud_consent() {
                            if revocation_save_failed.get_untracked() {
                                test_failed.set(true);
                                test_status.set(UiText::new(|s| {
                                    s.pick(
                                        "请先重试保存之前的撤销，再开启云端功能。",
                                        "Retry saving the previous revocation before turning on a cloud feature.",
                                    )
                                    .into()
                                }));
                            } else if conn.kind == ProviderKind::Anthropic
                                && !keychain_present_sig.get_untracked().contains(&conn.id)
                            {
                                test_failed.set(true);
                                test_status.set(UiText::new(|s| {
                                    s.pick(
                                        "缺少必需的 API 密钥，请先编辑连接并保存密钥。",
                                        "Missing required API key. Edit the connection and save a key first.",
                                    )
                                    .into()
                                }));
                            } else {
                                pending_consent.set(Some(consent_store::PendingConsent::capture(
                                    ConsentFeature::ProofreadEn,
                                    conn,
                                    prefs.writing.translation_target.clone(),
                                    true,
                                    auth_version,
                                )));
                            }
                        } else if consent_store::commit_local_writing_change(
                            &mut prefs,
                            prefs_path.as_deref(),
                            |p| p.writing.english_proofread = true,
                        )
                        .is_ok()
                        {
                            sync_v11_ui(&prefs, &conns);
                        }
                    }
                }
                Message::SetTranslateOnRequest(want) => {
                    if !want {
                        let outcome = consent_store::disable_feature_and_revoke(
                            &mut prefs,
                            prefs_path.as_deref(),
                            ConsentFeature::Translate,
                        );
                        revocation_save_failed.set(!outcome.persisted);
                        if !outcome.persisted {
                            test_failed.set(true);
                            test_status.set(UiText::new(|s| {
                                s.pick(
                                    "已暂停发送，撤销未保存，请重试。",
                                    "Sending paused. Revocation wasn't saved. Try again.",
                                )
                                .into()
                            }));
                        }
                        sync_v11_ui(&prefs, &conns);
                    } else if let Some(conn) = conns.active() {
                        if conn.requires_cloud_consent() {
                            if revocation_save_failed.get_untracked() {
                                test_failed.set(true);
                                test_status.set(UiText::new(|s| {
                                    s.pick(
                                        "请先重试保存之前的撤销，再开启云端功能。",
                                        "Retry saving the previous revocation before turning on a cloud feature.",
                                    )
                                    .into()
                                }));
                            } else if conn.kind == ProviderKind::Anthropic
                                && !keychain_present_sig.get_untracked().contains(&conn.id)
                            {
                                test_failed.set(true);
                                test_status.set(UiText::new(|s| {
                                    s.pick(
                                        "缺少必需的 API 密钥，请先编辑连接并保存密钥。",
                                        "Missing required API key. Edit the connection and save a key first.",
                                    )
                                    .into()
                                }));
                            } else {
                                pending_consent.set(Some(consent_store::PendingConsent::capture(
                                    ConsentFeature::Translate,
                                    conn,
                                    prefs.writing.translation_target.clone(),
                                    true,
                                    auth_version,
                                )));
                            }
                        } else if consent_store::commit_local_writing_change(
                            &mut prefs,
                            prefs_path.as_deref(),
                            |p| p.writing.explicit_translation = true,
                        )
                        .is_ok()
                        {
                            sync_v11_ui(&prefs, &conns);
                        }
                    }
                }
                Message::ConfirmPendingLocalCleanUp => {
                    let Some(pending) = pending_consent.get_untracked() else {
                        continue;
                    };
                    pending_consent.set(None);
                    if pending.feature == ConsentFeature::Organize {
                        if consent_store::commit_local_writing_change(
                            &mut prefs,
                            prefs_path.as_deref(),
                            |p| p.writing.smart_organization = true,
                        )
                        .is_ok()
                        {
                            test_failed.set(false);
                            test_status.set(UiText::new(|s| {
                                s.pick(
                                    "已在本机开启整理口语，不发送文字到云端。",
                                    "Clean Up Speech enabled locally. No text is sent to the cloud.",
                                )
                                .into()
                            }));
                            sync_v11_ui(&prefs, &conns);
                        } else {
                            test_failed.set(true);
                            test_status.set(UiText::new(|s| {
                                s.pick(
                                    "无法保存设置，整理口语保持关闭。",
                                    "Could not save settings. Clean Up Speech stays off.",
                                )
                                .into()
                            }));
                        }
                    }
                }
                Message::ConfirmPendingConsent => {
                    let Some(pending) = pending_consent.get_untracked() else {
                        continue;
                    };
                    pending_consent.set(None);
                    if revocation_save_failed.get_untracked() {
                        test_failed.set(true);
                        test_status.set(UiText::new(|s| {
                            s.pick(
                                "已暂停发送，撤销未保存，请先重试保存。",
                                "Sending paused. Save the pending revocation before granting access.",
                            )
                            .into()
                        }));
                        continue;
                    }
                    if pending.kind == ProviderKind::Anthropic
                        && !keychain_present_sig
                            .get_untracked()
                            .contains(&pending.connection_id)
                    {
                        test_failed.set(true);
                        test_status.set(UiText::new(|s| {
                            s.pick(
                                "缺少必需的 API 密钥，请先编辑连接并保存密钥。",
                                "Missing required API key. Edit the connection and save a key first.",
                            )
                            .into()
                        }));
                        continue;
                    }
                    match consent_store::commit_cloud_grant(
                        &mut prefs,
                        prefs_path.as_deref(),
                        conns.active(),
                        &pending,
                        auth_version,
                    ) {
                        Ok(()) => {
                            let feature = pending.feature;
                            test_failed.set(false);
                            test_status.set(UiText::new(move |s| {
                                let name = feature_display_name(s, feature);
                                if s.is_zh() {
                                    format!("已允许发送文字 · {name}")
                                } else {
                                    format!("Allowed to send text · {name}")
                                }
                            }));
                            sync_v11_ui(&prefs, &conns);
                        }
                        Err(_) => {
                            test_failed.set(true);
                            test_status.set(UiText::new(|s| {
                                s.pick(
                                    "无法保存云端授权，功能保持关闭。",
                                    "Could not save cloud access. Feature stays off.",
                                )
                                .into()
                            }));
                            sync_v11_ui(&prefs, &conns);
                        }
                    }
                }
                Message::CancelPendingConsent => {
                    pending_consent.set(None);
                }
                Message::SetTranslationTarget(target) => {
                    if consent_store::commit_local_writing_change(
                        &mut prefs,
                        prefs_path.as_deref(),
                        |p| p.writing.translation_target = target.clone(),
                    )
                    .is_ok()
                    {
                        pending_consent.update(|p| {
                            if let Some(pending) = p.as_mut() {
                                if pending.feature == ConsentFeature::Translate {
                                    pending.target_language = target.clone();
                                }
                            }
                        });
                        sync_v11_ui(&prefs, &conns);
                    } else {
                        test_failed.set(true);
                        test_status.set(UiText::new(|s| {
                            s.pick(
                                "无法保存目标语言设置，请重试。",
                                "Could not save target language. Try again.",
                            )
                            .into()
                        }));
                    }
                }
                Message::OpenConnectionEditor(existing) => {
                    shortcuts.cancel();
                    pending_consent.set(None);
                    if tab.get_untracked() != NavTab::Writing {
                        tab.set(NavTab::Writing);
                    }
                    match existing {
                        Some(profile) => connection_editor.open_edit(profile),
                        None => connection_editor.open_new(),
                    }
                }
                Message::ConnectionSaved(profile) => {
                    test_failed.set(false);
                    match consent_store::save_connection_and_reconcile(
                        &mut conns,
                        &mut prefs,
                        conns_path.as_deref(),
                        prefs_path.as_deref(),
                        profile,
                    ) {
                        Ok(outcome) => {
                            if !outcome.prefs_saved {
                                revocation_save_failed.set(true);
                                test_failed.set(true);
                                test_status.set(UiText::new(|s| {
                                    s.pick(
                                        "已暂停发送，撤销未保存，请重试。",
                                        "Sending paused. Revocation wasn't saved. Try again.",
                                    )
                                    .into()
                                }));
                            } else if !outcome.conns_saved {
                                test_failed.set(true);
                                test_status.set(UiText::new(|s| {
                                    s.pick(
                                        "无法保存连接配置，请检查磁盘权限后重试。",
                                        "Could not save connection configuration. Check permissions and try again.",
                                    )
                                    .into()
                                }));
                            } else {
                                revocation_save_failed.set(false);
                                test_status.set(UiText::new(move |s| {
                                    connection_saved_notice(
                                        s,
                                        outcome.had_consent,
                                        outcome.has_consent,
                                    )
                                    .into()
                                }));
                            }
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
                    let outcome = consent_store::set_active_connection_and_reconcile(
                        &mut conns,
                        &mut prefs,
                        conns_path.as_deref(),
                        prefs_path.as_deref(),
                        next_id,
                    );
                    if !outcome.prefs_saved {
                        revocation_save_failed.set(true);
                        test_failed.set(true);
                        test_status.set(UiText::new(|s| {
                            s.pick(
                                "已暂停发送，撤销未保存，请重试。",
                                "Sending paused. Revocation wasn't saved. Try again.",
                            )
                            .into()
                        }));
                    } else if !outcome.conns_saved {
                        test_failed.set(true);
                        test_status.set(UiText::new(|s| {
                            s.pick(
                                "无法保存所选连接，请重试。",
                                "Could not save selected connection. Try again.",
                            )
                            .into()
                        }));
                    } else if outcome.revoked {
                        revocation_save_failed.set(false);
                        test_failed.set(false);
                        test_status.set(UiText::new(|s| {
                            s.pick(
                                "目标已更改，原有云端授权已撤销。请逐项重新开启。",
                                "Destination changed. Prior cloud access was revoked — turn on each feature again.",
                            )
                            .into()
                        }));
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
                                "正在用固定测试样句检测连通性…",
                                "Testing reachability with a fixed test phrase…",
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
                    Ok((ms, _preview)) => {
                        test_failed.set(false);
                        test_status.set(UiText::new(move |s| {
                            if s.is_zh() {
                                format!("{name} 连接正常 · {ms} ms · 授权未变")
                            } else {
                                format!("{name} connected · {ms} ms · Access unchanged")
                            }
                        }));
                    }
                    Err(e) => {
                        test_failed.set(true);
                        test_status.set(UiText::new(move |s| {
                            format!("{name} · {}: {e}", s.pick("连接失败", "Connection failed"))
                        }));
                    }
                },
                Message::DeleteConnection(conn_id) => {
                    let outcome = consent_store::delete_connection_and_key(
                        &mut conns,
                        &mut prefs,
                        conns_path.as_deref(),
                        prefs_path.as_deref(),
                        &conn_id,
                        keychain::delete,
                    );
                    if outcome.removed {
                        connection_editor.close_if_editing(&conn_id);
                        if !outcome.prefs_saved {
                            revocation_save_failed.set(true);
                        } else {
                            revocation_save_failed.set(false);
                        }
                        match outcome.keychain_result {
                            Ok(()) => {
                                if failed_keychain_delete.get_untracked().as_deref()
                                    == Some(conn_id.as_str())
                                {
                                    failed_keychain_delete.set(None);
                                }
                                if !outcome.prefs_saved {
                                    test_failed.set(true);
                                    test_status.set(UiText::new(|s| {
                                        s.pick(
                                            "连接与密钥已删除，但撤销未写入磁盘，请重试保存。",
                                            "Connection and key removed, but revocation wasn't saved to disk. Try again.",
                                        )
                                        .into()
                                    }));
                                } else if !outcome.conns_saved {
                                    test_failed.set(true);
                                    test_status.set(UiText::new(|s| {
                                        s.pick(
                                            "钥匙串密钥已删除，但连接列表保存失败，请重试。",
                                            "Keychain key removed, but saving the connections list failed. Try again.",
                                        )
                                        .into()
                                    }));
                                } else {
                                    test_failed.set(false);
                                    test_status.set(UiText::new(|s| {
                                        s.pick(
                                            "连接和钥匙串密钥已删除，相关云端授权已撤销。",
                                            "Connection and Keychain key deleted. Cloud access revoked.",
                                        )
                                        .into()
                                    }));
                                }
                            }
                            Err(_) => {
                                failed_keychain_delete.set(Some(conn_id));
                                test_failed.set(true);
                                test_status.set(UiText::new(|s| {
                                    s.pick(
                                        "连接已删除，但钥匙串密钥未能移除，请重试。",
                                        "Connection deleted, but couldn't remove the Keychain key. Try again.",
                                    )
                                    .into()
                                }));
                            }
                        }
                        sync_v11_ui(&prefs, &conns);
                    }
                }
                Message::RetryKeychainDelete(conn_id) => match keychain::delete(&conn_id) {
                    Ok(()) => {
                        failed_keychain_delete.set(None);
                        test_failed.set(false);
                        test_status.set(UiText::new(|s| {
                            s.pick("钥匙串密钥已移除。", "Keychain key removed.").into()
                        }));
                        sync_v11_ui(&prefs, &conns);
                    }
                    Err(_) => {
                        test_failed.set(true);
                        test_status.set(UiText::new(|s| {
                            s.pick(
                                "钥匙串密钥仍未能移除，请检查钥匙串访问权限后重试。",
                                "Still couldn't remove the Keychain key. Check Keychain access and try again.",
                            )
                            .into()
                        }));
                    }
                },
                Message::RetrySaveRevocation => {
                    let outcome =
                        consent_store::retry_save_revocation(&prefs, prefs_path.as_deref());
                    if outcome.persisted {
                        revocation_save_failed.set(false);
                        test_failed.set(false);
                        test_status.set(UiText::new(|s| {
                            s.pick("撤销状态已保存到磁盘。", "Revocation saved to disk.")
                                .into()
                        }));
                    } else {
                        revocation_save_failed.set(true);
                        test_failed.set(true);
                        test_status.set(UiText::new(|s| {
                            s.pick(
                                "已暂停发送，撤销仍未保存，请重试。",
                                "Sending paused. Revocation still wasn't saved. Try again.",
                            )
                            .into()
                        }));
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
                Message::RevokeAllCloudConsent => {
                    let outcome =
                        consent_store::revoke_all_and_persist(&mut prefs, prefs_path.as_deref());
                    revocation_save_failed.set(!outcome.persisted);
                    if outcome.persisted {
                        test_failed.set(false);
                        test_status.set(UiText::new(|s| {
                            s.pick(
                                "云端授权已撤销。本机听写和本机整理仍可用。",
                                "Cloud access revoked. On-device dictation and local cleanup remain available.",
                            )
                            .into()
                        }));
                    } else {
                        test_failed.set(true);
                        test_status.set(UiText::new(|s| {
                            s.pick(
                                "已暂停发送，撤销未保存，请重试。",
                                "Sending paused. Revocation wasn't saved. Try again.",
                            )
                            .into()
                        }));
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
                Message::SetLivePreview(want)
                    if !running
                        && !model_loading.get_untracked()
                        && uninstalling.get_untracked().is_none() =>
                {
                    let loaded_caps = current.as_ref().map(|e| &e.capabilities);
                    let currently_on =
                        loaded_caps.is_some_and(|caps| prefs.live_preview_enabled_for(caps));
                    if want == currently_on {
                        live_preview.set(currently_on);
                        continue;
                    }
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
                                    "请先在「语音模型」页下载 Qwen3-ASR 0.6B 或 Nemotron 3.5",
                                    "Download Qwen3-ASR 0.6B or Nemotron 3.5 in Speech Models first",
                                )
                                .into()
                            }));
                        }
                    }
                }
                Message::SetAutoSpaceCjk(next) => {
                    let saved = prefs_path
                        .as_deref()
                        .is_some_and(|p| prefs.save_auto_space_cjk(p, next).is_ok());
                    if saved {
                        auto_space_cjk.set(prefs.auto_space_cjk);
                    } else {
                        eprintln!("chimein: failed to save auto_space_cjk preference");
                    }
                }
                Message::SetOmitTrailingPeriod(next) => {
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
                                }
                                dictation::PostUninstallAction::EnterNoModelState => {
                                    selected_model.set(String::new());
                                    ready.set(false);
                                    live_preview.set(false);
                                    model_loading.set(false);
                                    status.set(UiText::new(move |s| {
                                        s.uninstall_no_model_left(&model_label, &freed_size)
                                    }));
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
                    local_result.set(None);
                    pending_original = None;
                    sync_recovery_signals(&recovery, false);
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
                        chimein_macos::wire::set_host_recording(false);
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
                Message::ExpireFailedDraft(gen) => {
                    if recovery.expire_generation(gen) {
                        sync_recovery_signals(&recovery, running);
                    }
                }
                Message::CopyFailedDraft(gen) => {
                    if let Some(text) = recovery.text_for_copy(gen, now) {
                        mac::copy_failed_draft(text.to_owned(), gen);
                    }
                }
                Message::CopyFailedOriginal(expected) => {
                    if let Some((gen, raw)) =
                        recovery.original(now).filter(|(gen, _)| *gen == expected)
                    {
                        mac::copy_failed_draft(raw.to_owned(), gen);
                    }
                }
                Message::FailedCopyResult(gen, ok) => {
                    if recovery.matches_generation(gen, now) {
                        if ok {
                            status.set(UiText::label(Strings::copied));
                            hud.phase(Phase::Copied, dark_now);
                        } else {
                            status.set(UiText::label(Strings::copy_failed));
                            hud.phase(Phase::CopyFailed, dark_now);
                        }
                    }
                }
                Message::DismissFailedDraft(gen) => {
                    if recovery.dismiss(gen) {
                        sync_recovery_signals(&recovery, running);
                    }
                }
                Message::CopyLocalResult(expected) => {
                    if let Some(text) = local_result
                        .get_untracked()
                        .filter(|r| r.id == expected)
                        .map(|r| r.text)
                    {
                        mac::copy_local_text(text);
                    }
                }
                Message::CopyLocalOriginal(expected) => {
                    if let Some(raw) = local_result
                        .get_untracked()
                        .filter(|r| r.id == expected)
                        .and_then(|r| r.original)
                    {
                        mac::copy_local_text(raw);
                    }
                }
                Message::DismissLocalResult(expected) => {
                    if local_result
                        .get_untracked()
                        .is_some_and(|r| r.id == expected)
                    {
                        local_result.set(None);
                    }
                }
                Message::LocalCopyResult(ok) => {
                    if ok {
                        status.set(UiText::label(Strings::copied));
                        hud.phase(Phase::Copied, dark_now);
                    } else {
                        status.set(UiText::label(Strings::copy_failed));
                        hud.phase(Phase::CopyFailed, dark_now);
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
                        chimein_macos::wire::set_host_recording(false);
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
                            chimein_macos::wire::set_host_recording(false);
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
                    let raw_original = pending_original.take();

                    let (lbl, ph): (fn(&Strings) -> &'static str, Phase) = match result {
                        Receipt::Denied => (Strings::protected_input, Phase::Protected),
                        Receipt::Cancelled => (Strings::cancelled, Phase::Cancelled),
                        Receipt::Local if !draft_only => {
                            let _ = mac::delivery::take_entered_target();
                            local_result.set(Some(LocalTrialResult {
                                id,
                                is_sample: demo,
                                text,
                                original: raw_original,
                            }));
                            (Strings::local_done, Phase::Done)
                        }
                        Receipt::Entered | Receipt::Copied if !draft_only => {
                            if result != Receipt::Entered {
                                let _ = mac::delivery::take_entered_target();
                            }
                            match result {
                                Receipt::Copied => (Strings::ready_to_paste, Phase::ReadyToPaste),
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
                            if let Some(raw) = raw_original {
                                recovery.attach_original(id, raw);
                            }
                            schedule(
                                chimein_core::recovery::FAILED_DRAFT_TTL,
                                Message::ExpireFailedDraft(gen),
                            );
                            (Strings::not_inserted_copied, Phase::CopiedFallback)
                        }
                        Receipt::UncertainCopied => {
                            let gen = recovery.record_failed(id, text, DraftReason::Uncertain, now);
                            if let Some(raw) = raw_original {
                                recovery.attach_original(id, raw);
                            }
                            schedule(
                                chimein_core::recovery::FAILED_DRAFT_TTL,
                                Message::ExpireFailedDraft(gen),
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
                            if let Some(raw) = raw_original {
                                recovery.attach_original(id, raw);
                            }
                            schedule(
                                chimein_core::recovery::FAILED_DRAFT_TTL,
                                Message::ExpireFailedDraft(gen),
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
                            if let Some(raw) = raw_original {
                                recovery.attach_original(id, raw);
                            }
                            schedule(
                                chimein_core::recovery::FAILED_DRAFT_TTL,
                                Message::ExpireFailedDraft(gen),
                            );
                            (Strings::check_original_field, Phase::CheckTarget)
                        }
                    };
                    status.set(UiText::label(lbl));
                    hud.phase(ph, dark_now);
                    sync_recovery_signals(&recovery, false);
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
                    chimein_macos::wire::set_host_recording(false);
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
                    chimein_macos::wire::set_host_recording(true);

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
                        if let Err(e) = capture
                            .and_then(|job| job.run(source, control, preferred_capture_target))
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
                        chimein_macos::wire::set_host_recording(false);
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
                        chimein_macos::wire::set_host_recording(false);
                    }
                    Event::Cancelled => {
                        session.cancel();
                        held = false;
                        controller = None;
                        delivery::cancel(id);
                        active.set(false);
                        status.set(UiText::label(Strings::cancelled));
                        hud.phase(Phase::Cancelled, dark_now);
                        chimein_macos::wire::set_host_recording(false);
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
        let failed_actions = move |generation: u64| {
            actions()
                .child(action(pal, Secondary, s.copy_btn(), move || {
                    send(Message::CopyFailedDraft(generation))
                }))
                .child(action(pal, Link, s.dismiss_btn(), move || {
                    send(Message::DismissFailedDraft(generation))
                }))
        };
        let local_actions = move |id: u64| {
            actions()
                .child(action(pal, Secondary, s.copy_btn(), move || {
                    send(Message::CopyLocalResult(id))
                }))
                .child(action(pal, Link, s.dismiss_btn(), move || {
                    send(Message::DismissLocalResult(id))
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
        let failed_original_btn = move |generation| {
            action(
                pal,
                Secondary,
                s.pick("复制原文", "Copy Original"),
                move || send(Message::CopyFailedOriginal(generation)),
            )
        };
        let local_original_btn = move |id| {
            action(
                pal,
                Secondary,
                s.pick("复制原文", "Copy Original"),
                move || send(Message::CopyLocalOriginal(id)),
            )
        };
        let active_cloud_name = move || {
            let conns_snap = connections_sig.get();
            let active_conn = conns_snap.active()?;
            if !active_conn.requires_cloud_consent() {
                return None;
            }
            let consent_snap = consent_sig.get();
            (consent_snap.authorized_count(active_conn) > 0).then(|| active_conn.name.clone())
        };
        let trial = view()
            .element_ref(&trial_area)
            .child(row(
                view()
                    .gap_1()
                    .child(label(pal, s.pick("试说一句", "Try Dictation")))
                    .child(
                        note(pal, move || {
                            if active.get() {
                                status.get().render(s).to_owned()
                            } else {
                                let cloud = active_cloud_name();
                                dictation::trial_hint(
                                    s,
                                    check.get().permissions.mic,
                                    cloud.as_deref(),
                                )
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
                let res = local_result.get().filter(|r| !r.is_sample)?;
                let mut rows = view().child(divider(pal)).child(row(
                    view()
                        .gap_1()
                        .child(note(pal, s.pick("试说结果", "Trial Result")))
                        .child(
                            label(pal, res.text)
                                .accessibility_live_region(|| nsh_core::LiveRegion::Polite),
                        ),
                    local_actions(res.id),
                ));
                if let Some(raw) = res.original {
                    rows = rows.child(divider(pal)).child(row(
                        view()
                            .gap_1()
                            .child(note(pal, s.original_transcript_label()))
                            .child(label(pal, raw)),
                        local_original_btn(res.id),
                    ));
                }
                Some(rows)
            }));
        let input_with_trial = input.child(divider(pal)).child(trial);

        let permissions_panel = panel(pal)
            .element_ref(&permissions_area)
            .child(row(
                detail(
                    pal,
                    s.pick("系统权限与跨应用", "Permissions & Other Apps"),
                    move || {
                        if check.get().permissions.granted() {
                            s.pick(
                                "麦克风与辅助功能均已授权 · 音频始终留在这台 Mac",
                                "Microphone and Accessibility granted · Audio stays on this Mac",
                            )
                        } else {
                            s.pick(
                                "请展开并授予缺失权限以正常录音和跨应用输入",
                                "Expand to allow missing permissions for dictation and other apps",
                            )
                        }
                    },
                ),
                actions()
                    .child(
                        value(pal, move || {
                            if check.get().permissions.granted() {
                                s.pick("已授权", "Granted")
                            } else {
                                s.pick("需要授权", "Action Needed")
                            }
                        })
                        .text_color(move || {
                            rgb(if check.get().permissions.granted() {
                                pal.text_secondary
                            } else {
                                pal.status_recovery
                            })
                        }),
                    )
                    .child(action(
                        pal,
                        Link,
                        move || {
                            if permissions_expanded.get() {
                                s.pick("收起", "Hide")
                            } else {
                                s.pick("展开", "Show")
                            }
                        },
                        move || permissions_expanded.set(!permissions_expanded.get_untracked()),
                    )),
            ))
            .child(when(
                move || permissions_expanded.get(),
                move || {
                    view()
                        .child(divider(pal))
                        .child(row(
                            label(pal, s.pick("麦克风", "Microphone")),
                            actions()
                                .child(
                                    value(pal, move || check.get().permissions.mic.label(s))
                                        .text_color(move || {
                                            rgb(
                                                if check.get().permissions.mic == MicAccess::Granted
                                                {
                                                    pal.text_secondary
                                                } else {
                                                    pal.status_recovery
                                                },
                                            )
                                        }),
                                )
                                .child(
                                    action(
                                        pal,
                                        Secondary,
                                        s.pick("打开系统设置", "Open System Settings"),
                                        || mac::settings(mac::Pane::Microphone),
                                    )
                                    .accessibility_label(
                                        s.pick(
                                            "打开系统设置（麦克风）",
                                            "Open System Settings (Microphone)",
                                        ),
                                    ),
                                ),
                        ))
                        .child(divider(pal))
                        .child(row(
                            label(pal, s.pick("辅助功能", "Accessibility")),
                            actions()
                                .child(
                                    value(pal, move || {
                                        permissions::ax_label(check.get().permissions.ax, s)
                                    })
                                    .text_color(move || {
                                        rgb(if check.get().permissions.ax == Some(true) {
                                            pal.text_secondary
                                        } else {
                                            pal.status_recovery
                                        })
                                    }),
                                )
                                .child(
                                    action(
                                        pal,
                                        Secondary,
                                        s.pick("打开系统设置", "Open System Settings"),
                                        || mac::settings(mac::Pane::Accessibility),
                                    )
                                    .accessibility_label(
                                        s.pick(
                                            "打开系统设置（辅助功能）",
                                            "Open System Settings (Accessibility)",
                                        ),
                                    ),
                                ),
                        ))
                        .child(divider(pal))
                        .child(row(
                            detail(
                                pal,
                                s.pick("跨应用输入与茶米输入法", "Other Apps & Input Method"),
                                move || {
                                    dictation::cross_app_hint(
                                        s,
                                        check.get().permissions.ax,
                                        shortcuts.bound(),
                                    )
                                },
                            ),
                            action(
                                pal,
                                Secondary,
                                s.pick("添加茶米输入法…", "Add ChimeIn…"),
                                move || mac::dialogs::register_chimein_ime(s.is_zh()),
                            ),
                        ))
                        .child(divider(pal))
                        .child(row(
                            view().gap_1().child(local(pal, s)).child(when(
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
                                },
                            )),
                            action(pal, Secondary, s.pick("重新检查", "Recheck"), || {
                                send(Message::RecheckPermissions)
                            }),
                        ))
                },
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
                    |want| send(Message::SetLivePreview(want)),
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
                    |want| send(Message::SetAutoSpaceCjk(want)),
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
                    |want| send(Message::SetOmitTrailingPeriod(want)),
                ),
            ));

        let help_panel = panel(pal)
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
            ))
            .child(when(
                move || guiding.get() || help.get(),
                move || {
                    view()
                        .child(divider(pal))
                        .child(row(
                            note(
                                pal,
                                s.pick(
                                    "自带样音仅在本机识别，不开麦、不发云端、不写入其他应用。",
                                    "Bundled sample runs locally. No mic, cloud calls, or external insertion.",
                                ),
                            ),
                            actions()
                                .child(when(move || ready.get() && !active.get(), sample_or_setup))
                                .child(
                                    action(
                                        pal,
                                        Secondary,
                                        s.practice_window(),
                                        mac::practice::open,
                                    )
                                    .disabled(move || active.get() || !ready.get()),
                                ),
                        ))
                        .child(divider(pal))
                        .child(row(
                            note(
                                pal,
                                s.pick(
                                    "快捷键听写时，若焦点停留在非文本区域会自动复制一次；非安全输入框写入失败时也会自动复制以便 ⌘V 粘贴。安全密码框绝不读写或复制，未写入草稿保留 5 分钟。",
                                    "Shortcut dictation copies once when focus stays on a confirmed non-text target, and auto-copies non-secure failed writes so you can press ⌘V. Secure password fields are never read or copied, and failed drafts stay for 5 minutes.",
                                ),
                            ),
                            view(),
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
                                "文字处理失败，已保留本机结果。",
                                "Text processing failed. Kept the local result.",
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
                    let mut card = panel(pal).child(row(
                        view()
                            .gap_1()
                            .child(note(pal, title).text_color(rgb(pal.status_recovery)))
                            .child(label(pal, body)),
                        failed_actions(generation),
                    ));
                    if let Some((_, raw)) =
                        failed_original.get().filter(|(id, _)| *id == generation)
                    {
                        card = card.child(divider(pal)).child(row(
                            view()
                                .gap_1()
                                .child(note(pal, s.original_transcript_label()))
                                .child(label(pal, raw)),
                            failed_original_btn(generation),
                        ));
                    }
                    Some(card)
                }))
                .child(dynamic(move || {
                    let res = local_result.get().filter(|r| r.is_sample)?;
                    let mut card =
                        panel(pal).child(row(label(pal, res.text), local_actions(res.id)));
                    if let Some(raw) = res.original {
                        card = card.child(divider(pal)).child(row(
                            view()
                                .gap_1()
                                .child(note(pal, s.original_transcript_label()))
                                .child(label(pal, raw)),
                            local_original_btn(res.id),
                        ));
                    }
                    Some(group(
                        pal,
                        s.pick("样音识别结果", "Sample Transcript"),
                        card,
                    ))
                }))
                .child(group(
                    pal,
                    s.pick("快捷键与麦克风", "Shortcuts & Microphone"),
                    input_with_trial,
                ))
                .child(group(
                    pal,
                    s.pick("系统权限与跨应用", "Permissions & Other Apps"),
                    permissions_panel,
                ))
                .child(group(
                    pal,
                    s.pick("识别与格式", "Recognition & Format"),
                    recognition,
                ))
                .child(help_panel)
                .child(note(pal, s.audio_stays_local())),
        )
    };

    let make_writing_view = move || {
        use settings::*;
        let (_, s) = ui.get();
        let is_zh = s.is_zh();
        let language = s.pick("翻译为", "Target language");
        let translations = [
            ("English", s.pick("英语", "English")),
            (
                "Simplified Chinese",
                s.pick("简体中文", "Simplified Chinese"),
            ),
            ("Japanese", s.pick("日语", "Japanese")),
        ];
        let target_label_for = move |code: &str| {
            translations
                .iter()
                .find(|(id, _)| *id == code)
                .map(|(_, name)| (*name).to_owned())
                .unwrap_or_else(|| code.to_owned())
        };
        let target = picker(
            pal,
            language,
            move || target_label_for(&writing.get().translation_target),
            move || Some(writing.get().translation_target.into()),
            |id| send(Message::SetTranslationTarget(id.into())),
        )
        .items(
            translations
                .map(|(id, name)| SelectItem::new(id, name))
                .to_vec(),
        );

        let make_service_picker = move || {
            picker(
                pal,
                s.pick("文字服务", "Text Service"),
                move || {
                    connections_sig
                        .get()
                        .active()
                        .map(|c| c.name.clone())
                        .unwrap_or_else(|| s.pick("无", "None").to_owned())
                },
                move || {
                    Some(
                        connections_sig
                            .get()
                            .active_connection_id
                            .unwrap_or_default()
                            .into(),
                    )
                },
                |id| {
                    send(Message::SetActiveConnection(
                        (!id.is_empty()).then(|| id.to_owned()),
                    ))
                },
            )
            .items(move || {
                let mut items = vec![SelectItem::new("", s.pick("无", "None"))];
                for c in connections_sig.get().connections {
                    items.push(SelectItem::new(c.id, format!("{} · {}", c.name, c.model)));
                }
                items
            })
        };

        let authorized_list_text = move || {
            let conns_snap = connections_sig.get();
            let consent_snap = consent_sig.get();
            let Some(active) = conns_snap.active() else {
                return s
                    .pick("未允许发送听写文字", "No transcript sharing allowed")
                    .to_owned();
            };
            if !active.requires_cloud_consent() {
                return s
                    .pick(
                        "本机回环连接不计作云端授权",
                        "Local loopback connection (not cloud access)",
                    )
                    .to_owned();
            }
            let features = consent_snap.authorized_features(active);
            if features.is_empty() {
                s.pick("未允许发送听写文字", "No transcript sharing allowed")
                    .to_owned()
            } else {
                let names: Vec<&str> = features
                    .into_iter()
                    .map(|f| feature_display_name(s, f))
                    .collect();
                let missing_key = active.kind == ProviderKind::Anthropic
                    && !keychain_present_sig.get().contains(&active.id);
                if missing_key {
                    format!(
                        "{} · {}",
                        names.join(s.pick("、", ", ")),
                        s.pick(
                            "已授权 · 暂不可用（缺密钥）",
                            "Allowed · Unavailable (No Key)"
                        )
                    )
                } else {
                    names.join(s.pick("、", ", "))
                }
            }
        };

        let has_active_cloud_consent = move || {
            let conns_snap = connections_sig.get();
            let consent_snap = consent_sig.get();
            conns_snap
                .active()
                .is_some_and(|c| consent_snap.authorized_count(c) > 0)
                || consent_snap.any_cloud_enabled()
        };

        let active_summary_detail = move || {
            let conns_snap = connections_sig.get();
            match conns_snap.active() {
                Some(c) => {
                    let key = if c.kind == ProviderKind::LocalOllama {
                        s.pick("旧版回环连接", "Legacy loopback")
                    } else if keychain_present_sig.get().contains(&c.id) {
                        s.pick("密钥已存入钥匙串", "Key in Keychain")
                    } else {
                        s.pick("未存密钥", "No key")
                    };
                    format!(
                        "{} · {key} · {}",
                        c.kind.display_name(s.is_zh()),
                        c.normalized_base_url()
                    )
                }
                None => dictation::text_engine_summary(s, None).subtitle,
            }
        };

        let active_manage_menu = move || {
            dynamic(move || {
                let active = connections_sig.get().active().cloned()?;
                let id_stop = active.id.clone();
                let edit_profile = active.clone();
                let id_test = active.id.clone();
                let id_delete = active.id.clone();
                let ax_name = format!(
                    "{}: {}",
                    s.pick("管理连接", "Manage connection"),
                    active.name
                );
                Some(
                    nsh_base::menu()
                        .popup_class(popup(pal))
                        .trigger(
                            trigger(pal)
                                .role(AccessibilityRole::Button)
                                .focusable(true)
                                .label(ax_name)
                                .child(value(pal, s.pick("管理…", "Manage…"))),
                        )
                        .child(menu_item(
                            pal,
                            s.pick("取消选用", "Stop Using"),
                            false,
                            move || {
                                let _ = &id_stop;
                                send(Message::SetActiveConnection(None))
                            },
                        ))
                        .child(menu_item(
                            pal,
                            s.pick("编辑…", "Edit…"),
                            false,
                            move || send(Message::OpenConnectionEditor(Some(edit_profile.clone()))),
                        ))
                        .child(menu_item(
                            pal,
                            s.pick("测试连通", "Test"),
                            false,
                            move || send(Message::TestConnection(id_test.clone())),
                        ))
                        .child(menu_item(
                            pal,
                            s.pick("删除", "Delete"),
                            true,
                            move || send(Message::DeleteConnection(id_delete.clone())),
                        )),
                )
            })
        };

        let service_card = panel(pal)
            .child(row(
                detail(
                    pal,
                    move || dictation::text_engine_summary(s, connections_sig.get().active()).title,
                    active_summary_detail,
                ),
                actions()
                    .child(when(
                        move || !connections_sig.with(|c| c.connections.is_empty()),
                        make_service_picker,
                    ))
                    .child(active_manage_menu()),
            ))
            .child(each(
                move || {
                    let store = connections_sig.get();
                    let active_id = store.active_connection_id.as_deref();
                    store
                        .connections
                        .into_iter()
                        .filter(|c| Some(c.id.as_str()) != active_id)
                        .collect::<Vec<_>>()
                },
                |c| c.id.clone(),
                move |conn, _| {
                    view().child(divider(pal)).child(connection_row(
                        pal,
                        s,
                        conn,
                        connections_sig,
                        keychain_present_sig,
                    ))
                },
            ))
            .child(when(
                move || {
                    connections_sig
                        .get()
                        .active()
                        .is_some_and(|c| c.requires_cloud_consent())
                        || has_active_cloud_consent()
                        || revocation_save_failed.get()
                },
                move || {
                    view().child(divider(pal)).child(row(
                        detail(
                            pal,
                            s.pick("已授权发送文字的功能", "Features Allowed to Send Text"),
                            authorized_list_text,
                        ),
                        actions()
                            .child(when(
                                move || revocation_save_failed.get(),
                                move || {
                                    action(
                                        pal,
                                        Secondary,
                                        s.pick("重试保存", "Retry Save"),
                                        || send(Message::RetrySaveRevocation),
                                    )
                                },
                            ))
                            .child(when(has_active_cloud_consent, move || {
                                action(
                                    pal,
                                    DangerAction,
                                    s.pick("撤销全部云端授权", "Revoke All Cloud Access"),
                                    || send(Message::RevokeAllCloudConsent),
                                )
                            })),
                    ))
                },
            ));

        let status_notice = dynamic(move || {
            let msg = test_status.get().render(s).to_owned();
            let retry_key_id = failed_keychain_delete.get();
            if msg.is_empty() && retry_key_id.is_none() {
                return None;
            }
            Some(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        note(pal, msg)
                            .accessibility_live_region(|| nsh_core::LiveRegion::Polite)
                            .text_color(move || {
                                rgb(if test_failed.get() {
                                    pal.status_error
                                } else {
                                    pal.text_secondary
                                })
                            }),
                    )
                    .child(dynamic(move || {
                        let conn_id = failed_keychain_delete.get()?;
                        Some(action(
                            pal,
                            Secondary,
                            s.pick("重试删除密钥", "Retry Key Removal"),
                            move || send(Message::RetryKeychainDelete(conn_id.clone())),
                        ))
                    })),
            )
        });

        let confirmation_card = dynamic(move || {
            let pending = pending_consent.get()?;
            let feature_name = feature_display_name(s, pending.feature);
            let title = if is_zh {
                format!(
                    "允许「{feature_name}」将文字发往 {} 吗？",
                    pending.connection_name
                )
            } else {
                format!(
                    "Allow {feature_name} to send text to {}?",
                    pending.connection_name
                )
            };
            let local_org_active = writing.get().smart_organization;
            let scope_copy = match pending.feature {
                ConsentFeature::Organize => s
                    .pick(
                        "每次听写会将听写全文（可能含词典校正）发往此服务，用于去除口头语、处理改口和列表。",
                        "Every dictation sends the full transcript (which may include dictionary corrections) to remove fillers and format corrections and lists.",
                    )
                    .to_owned(),
                ConsentFeature::ProofreadEn => {
                    let base = s.pick(
                        "每次听写会将整段听写文字（包含中文及词典校正）发往此服务，仅修改英文部分。",
                        "Every dictation sends the entire transcript — including Chinese text and dictionary corrections — to this service. Only English is edited.",
                    );
                    if local_org_active {
                        format!(
                            "{base} {}",
                            s.pick(
                                "本机整理会继续运行，但不阻止英文纠错发送全文。",
                                "Local cleanup still allows Proofread English to send the full transcript.",
                            )
                        )
                    } else {
                        base.to_owned()
                    }
                }
                ConsentFeature::Translate => {
                    let lang = target_label_for(&pending.target_language);
                    if is_zh {
                        format!(
                            "仅在句尾明确说出「翻译一下」或“translate this”时，发送去掉口令后的听写正文（可能含词典校正）并翻译为{lang}。普通听写零云端请求。"
                        )
                    } else {
                        format!(
                            "Only when you end with “translate this” or “翻译一下”, sends the transcript without the trigger phrase (possibly with dictionary corrections) to translate into {lang}. Zero cloud calls during normal dictation."
                        )
                    }
                }
            };
            let guarantee = s.pick(
                "不发送音频或词典文件。仅授权此功能，直到你关闭它、撤销授权或更换目标。",
                "Audio and dictionary files stay on this Mac. Access applies only to this feature until you turn it off, revoke access, or change destinations.",
            );

            let mut buttons = actions().justify_end().pt(px(4.)).child(action(
                pal,
                Secondary,
                s.pick("取消", "Cancel"),
                || send(Message::CancelPendingConsent),
            ));
            if pending.feature == ConsentFeature::Organize && pending.opened_from_off {
                buttons = buttons.child(action(
                    pal,
                    Secondary,
                    s.pick("仅在本机开启", "Turn On Locally"),
                    || send(Message::ConfirmPendingLocalCleanUp),
                ));
            }
            buttons = buttons.child(action(
                pal,
                Primary,
                s.pick("允许并开启", "Allow and Turn On"),
                || send(Message::ConfirmPendingConsent),
            ));

            let meta_row = |k: &'static str, v: String| {
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .min_h(px(22.))
                    .child(note(pal, k))
                    .child(value(pal, v))
            };
            let mut details = view()
                .gap(px(3.))
                .child(meta_row(
                    s.pick("接口协议", "API Format"),
                    pending.kind.display_name(is_zh).to_owned(),
                ))
                .child(meta_row(
                    s.pick("接口地址", "Base URL"),
                    pending.normalized_base_url.clone(),
                ))
                .child(meta_row(s.pick("模型", "Model"), pending.model.clone()));
            if pending.feature == ConsentFeature::Translate {
                details = details.child(meta_row(
                    s.pick("翻译为", "Target Language"),
                    target_label_for(&pending.target_language),
                ));
            }

            Some(
                panel(pal)
                    .element_ref(&consent_area)
                    .border_1()
                    .border_color(rgb(pal.accent_primary))
                    .bg(rgb(pal.surface_container_high))
                    .py(px(12.))
                    .gap(px(8.))
                    .child(
                        text(title)
                            .text_size(px(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(pal.text_primary)),
                    )
                    .child(details)
                    .child(divider(pal))
                    .child(note(pal, scope_copy).text_color(rgb(pal.text_primary)))
                    .child(note(pal, guarantee))
                    .child(buttons),
            )
        });

        // Card 1 — Auto Polish (Clean Up Speech + Proofread English)
        let cleanup_cloud_active = move || {
            writing.get().smart_organization
                && connections_sig.get().active().is_some_and(|c| {
                    c.requires_cloud_consent()
                        && consent_sig.get().is_authorized(ConsentFeature::Organize, c)
                })
        };
        let cleanup_local_with_cloud_available = move || {
            writing.get().smart_organization
                && connections_sig.get().active().is_some_and(|c| {
                    c.requires_cloud_consent()
                        && !consent_sig.get().is_authorized(ConsentFeature::Organize, c)
                })
        };
        let cleanup_status = move || {
            if !writing.get().smart_organization {
                return s.pick("关闭", "Off");
            }
            match connections_sig.get().active() {
                Some(c) if !c.requires_cloud_consent() => s.pick("本机回环", "Local Loopback"),
                Some(c) if consent_sig.get().is_authorized(ConsentFeature::Organize, c) => {
                    s.pick("云端", "Cloud")
                }
                _ => s.pick("本机规则", "Local Rules"),
            }
        };

        let proofread_checked = move || {
            let w = writing.get();
            if !w.english_proofread {
                return false;
            }
            connections_sig.get().active().is_some_and(|c| {
                !c.requires_cloud_consent()
                    || consent_sig
                        .get()
                        .is_authorized(ConsentFeature::ProofreadEn, c)
            })
        };
        let proofread_disabled = move || connections_sig.get().active().is_none();
        let proofread_status = move || match connections_sig.get().active() {
            None => s.pick("需连接", "Connection Required"),
            Some(c) if !c.requires_cloud_consent() => {
                if writing.get().english_proofread {
                    s.pick("本机回环", "Local Loopback")
                } else {
                    s.pick("关闭", "Off")
                }
            }
            Some(_) if proofread_checked() => s.pick("云端", "Cloud"),
            Some(_) => s.pick("关闭", "Off"),
        };

        let auto_polish_panel = panel(pal)
            .child(row(
                detail(
                    pal,
                    s.smart_org_label(),
                    s.pick(
                        "去除口头语，处理改口和列表。",
                        "Remove fillers and format corrections and lists.",
                    ),
                ),
                actions()
                    .child(when(cleanup_local_with_cloud_available, move || {
                        action(pal, Link, s.pick("改用云端…", "Use Cloud…"), || {
                            send(Message::UseCloudCleanUp)
                        })
                    }))
                    .child(when(cleanup_cloud_active, move || {
                        action(pal, Link, s.pick("改用本机", "Use Local Rules"), || {
                            send(Message::UseLocalCleanUp)
                        })
                    }))
                    .child(value(pal, cleanup_status))
                    .child(toggle(
                        pal,
                        s.smart_org_label(),
                        move || writing.get().smart_organization,
                        || false,
                        |want| send(Message::SetCleanUpSpeech(want)),
                    )),
            ))
            .child(divider(pal))
            .child(row(
                detail(
                    pal,
                    s.proofread_en_label(),
                    s.pick(
                        "发送全文（含中文），仅修改英文。",
                        "Sends the full transcript (including Chinese) and edits only English.",
                    ),
                ),
                actions().child(value(pal, proofread_status)).child(toggle(
                    pal,
                    s.proofread_en_label(),
                    proofread_checked,
                    proofread_disabled,
                    |want| send(Message::SetProofreadEn(want)),
                )),
            ));

        // Card 2 — Voice Commands (Translate on Request)
        let translate_checked = move || {
            let w = writing.get();
            if !w.explicit_translation {
                return false;
            }
            connections_sig.get().active().is_some_and(|c| {
                !c.requires_cloud_consent()
                    || consent_sig
                        .get()
                        .is_authorized(ConsentFeature::Translate, c)
            })
        };
        let translate_disabled = move || connections_sig.get().active().is_none();
        let translate_status = move || match connections_sig.get().active() {
            None => s.pick("需连接", "Connection Required"),
            Some(c) if !c.requires_cloud_consent() => {
                if writing.get().explicit_translation {
                    s.pick("本机回环", "Local Loopback")
                } else {
                    s.pick("关闭", "Off")
                }
            }
            Some(_) if translate_checked() => s.pick("云端", "Cloud"),
            Some(_) => s.pick("关闭", "Off"),
        };

        let voice_commands_panel = panel(pal)
            .child(row(
                detail(
                    pal,
                    s.explicit_translate_label(),
                    s.pick(
                        "句尾说「翻译一下」或“translate this”。",
                        "End with “translate this” or 「翻译一下」.",
                    ),
                ),
                actions().child(value(pal, translate_status)).child(toggle(
                    pal,
                    s.explicit_translate_label(),
                    translate_checked,
                    translate_disabled,
                    |want| send(Message::SetTranslateOnRequest(want)),
                )),
            ))
            .child(sub_group(pal).child(sub_row(sub_label(pal, language), target)));

        let privacy_note = s.pick(
            "音频与词典文件始终留在这台 Mac。更换服务、地址或模型会自动撤销全部云端授权。",
            "Audio and dictionary files stay on this Mac. Changing service, URL, or model automatically revokes all cloud access.",
        );

        scroll().flex_1().child(
            page(pal, s.writing_tab(), view())
                .child(group_with_action(
                    pal,
                    s.pick("文字服务与云端授权", "Text Service & Cloud Access"),
                    action(pal, Primary, s.add_connection_btn(), || {
                        send(Message::OpenConnectionEditor(None))
                    }),
                    view()
                        .gap_2()
                        .child(connection_editor.render(s, pal, connections_sig, consent_sig))
                        .child(service_card)
                        .child(status_notice),
                ))
                .child(confirmation_card)
                .child(
                    view()
                        .gap(px(4.))
                        .child(group(
                            pal,
                            s.pick(
                                "自动润色 · 每次听写自动生效",
                                "Auto Polish · Runs automatically on every dictation",
                            ),
                            auto_polish_panel,
                        )),
                )
                .child(
                    view()
                        .gap(px(4.))
                        .child(group(
                            pal,
                            s.pick(
                                "语音指令 · 仅说出触发口令时生效，平时零请求",
                                "Voice Commands · Runs only on trigger phrase; zero cloud calls during normal dictation",
                            ),
                            voice_commands_panel,
                        )),
                )
                .child(note(pal, privacy_note)),
        )
    };

    let make_dictionary_view = move || dictionary.render(ui.get().1, pal);

    let make_models_view = move || {
        use settings::*;
        let (_, s) = ui.get();
        catalog.render(
            s,
            pal,
            value(pal, move || status.get().render(s).to_owned())
                .accessibility_live_region(|| nsh_core::LiveRegion::Polite),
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
                .child(settings::note(pal, concat!("v", env!("CARGO_PKG_VERSION"))).self_end()),
        )
}

fn feature_display_name(s: Strings, feature: ConsentFeature) -> &'static str {
    match feature {
        ConsentFeature::Organize => s.smart_org_label(),
        ConsentFeature::ProofreadEn => s.proofread_en_label(),
        ConsentFeature::Translate => s.explicit_translate_label(),
    }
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
            "连接已保存 · 授权未变",
            "Connection saved · Access unchanged",
        ),
        (true, false) => s.pick(
            "目标已更改，原有云端授权已撤销。请逐项重新开启。",
            "Destination changed. Prior cloud access was revoked — turn on each feature again.",
        ),
        (false, _) => s.pick(
            "连接已保存 · 未授权发送听写文字",
            "Connection saved · No transcript sharing allowed",
        ),
    }
}

#[cfg(test)]
mod settings_tests {
    use super::*;

    #[test]
    fn launch_mode_parses_worker_probes_and_host_intents() {
        assert_eq!(
            LaunchMode::parse(&["chimein", "--transcribe-worker"]),
            LaunchMode::Worker
        );
        assert_eq!(
            LaunchMode::parse(&["chimein", "--version"]),
            LaunchMode::CliProbe(CliProbe::Version)
        );
        assert_eq!(
            LaunchMode::parse(&["chimein", "--check-catalog"]),
            LaunchMode::CliProbe(CliProbe::CheckCatalog)
        );
        assert_eq!(
            LaunchMode::parse(&["chimein", "--cycles", "--model", "qwen3-asr-0.6b"]),
            LaunchMode::CliProbe(CliProbe::Cycles)
        );
        assert_eq!(
            LaunchMode::parse(&["chimein", "--probe", "--batch"]),
            LaunchMode::CliProbe(CliProbe::Probe)
        );
        assert_eq!(
            LaunchMode::parse(&["chimein", "--ime-service"]),
            LaunchMode::Host {
                initial_window: InitialWindow::Hidden
            }
        );
        assert_eq!(
            LaunchMode::parse(&["chimein", "--background"]),
            LaunchMode::Host {
                initial_window: InitialWindow::Settings { activate: false }
            }
        );
        assert_eq!(
            LaunchMode::parse(&["chimein", "--show-settings"]),
            LaunchMode::Host {
                initial_window: InitialWindow::Settings { activate: true }
            }
        );
        assert_eq!(
            LaunchMode::parse(&["chimein", "--show-permissions"]),
            LaunchMode::Host {
                initial_window: InitialWindow::Permissions
            }
        );
        assert_eq!(
            LaunchMode::parse(&["chimein"]),
            LaunchMode::Host {
                initial_window: InitialWindow::Settings { activate: true }
            }
        );
        // Explicit UI flags override background/hidden service flags.
        assert_eq!(
            LaunchMode::parse(&["chimein", "--ime-service", "--show-settings"]),
            LaunchMode::Host {
                initial_window: InitialWindow::Settings { activate: true }
            }
        );
        assert_eq!(
            LaunchMode::parse(&["chimein", "--background", "--show-permissions"]),
            LaunchMode::Host {
                initial_window: InitialWindow::Permissions
            }
        );

        assert!(!InitialWindow::Hidden.is_background());
        assert!(InitialWindow::Settings { activate: false }.is_background());
        assert!(!InitialWindow::Settings { activate: true }.is_background());
        assert!(!InitialWindow::Permissions.is_background());

        assert_eq!(
            InitialWindow::Hidden.duplicate_instance_notification(),
            None
        );
        assert_eq!(
            InitialWindow::Settings { activate: false }.duplicate_instance_notification(),
            Some(chimein_macos::wire::SHOW_SETTINGS)
        );
        assert_eq!(
            InitialWindow::Settings { activate: true }.duplicate_instance_notification(),
            Some(chimein_macos::wire::SHOW_SETTINGS)
        );
        assert_eq!(
            InitialWindow::Permissions.duplicate_instance_notification(),
            Some(chimein_macos::wire::SHOW_PERMISSIONS)
        );
    }

    #[test]
    fn pr97_autocopy_feedback_preserved_without_last_successful_result_slot() {
        let now = Instant::now();
        let mut recovery = RecoveryStore::default();
        // Successful cross-app dictation leaves RecoveryStore completely empty.
        assert!(recovery.snapshot(now).latest_failed.is_none());

        // Non-secure delivery failure auto-copies (PR #97) and retains 5-min backup draft.
        let gen = recovery.record_failed(
            1,
            "自动复制的失败文本".into(),
            DraftReason::NotInserted,
            now,
        );
        assert_eq!(recovery.text_for_copy(gen, now), Some("自动复制的失败文本"));
        assert!(Phase::CopiedFallback
            .notice(Locale::ZhHans)
            .unwrap()
            .contains("⌘V"));
        assert!(Phase::CopiedFallback
            .notice(Locale::En)
            .unwrap()
            .contains("⌘V"));
        assert!(Phase::UncertainCopied
            .notice(Locale::ZhHans)
            .unwrap()
            .contains("已复制"));
        assert!(Phase::ReadyToPaste
            .notice(Locale::ZhHans)
            .unwrap()
            .contains("已复制"));
    }

    #[test]
    fn connection_saved_notice_matches_consent_state_transitions() {
        let en = Strings::new(Locale::En);
        let zh = Strings::new(Locale::ZhHans);
        let preserved_en = connection_saved_notice(en, true, true);
        assert!(preserved_en.contains("unchanged"));
        assert!(!preserved_en.contains("No transcript"));
        assert!(connection_saved_notice(zh, true, true).contains("授权未变"));

        assert!(connection_saved_notice(en, true, false).contains("revoked"));
        assert!(connection_saved_notice(zh, true, false).contains("已撤销"));

        assert!(connection_saved_notice(en, false, false).contains("No transcript"));
        assert!(connection_saved_notice(zh, false, false).contains("未授权"));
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
