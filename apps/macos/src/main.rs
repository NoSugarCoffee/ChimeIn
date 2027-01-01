//! ChimeIn macOS V1.1 — Native Rust + NSH + Swift/AppKit Application.
//!
//! Includes V1 local-first dictation core plus V1.1 "Voice Orca" capabilities:
//! - Pluggable `TextProcessor` pipeline (Smart Organization, English Proofreading, Explicit Translation)
//! - Personal Dictionary with alias collision protection & word-boundary matching
//! - BYOK (OpenAI-Compatible / Anthropic) & Local Ollama Connections backed by macOS Keychain
//! - Fail-closed per-feature Privacy Consent bound to exact destination fingerprints

#[allow(dead_code, unused_imports)]
mod audio_toolkit;
mod capture;
#[allow(dead_code, unused_imports)]
mod engine_supervisor;
mod hud;
mod llm;
#[allow(dead_code)]
mod memory;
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
use nsh_base::button;
use nsh_core::{
    desktop::WindowAttributes,
    element::desktop::{main_window, window as app_window},
    prelude::*,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    ffi::{c_char, CStr, CString},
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

unsafe extern "C" {
    fn chimein_setup_mac(
        cb: extern "C" fn(i32, u64),
        menu_icon_path: *const c_char,
        is_zh: bool,
    );
    fn chimein_apply_shortcuts(json: *const c_char);
    fn chimein_open_shortcut_recorder(
        is_hands_free: bool,
        is_zh: bool,
        current_pair_json: *const c_char,
        on_save: extern "C" fn(*const c_char),
    );
    fn chimein_update_menu_state(state_json: *const c_char);
    fn chimein_delivery_start(
        id: u64,
        live: bool,
        hotkey_token: u64,
        practice_sample: bool,
        cb: extern "C" fn(u64, i32),
    );
    fn chimein_delivery_event(id: u64, event: i32, text: *const c_char, budget_ms: u64);
    fn chimein_open_practice(is_zh: bool);
    fn chimein_open_cross_app_settings(is_zh: bool);
    fn chimein_open_system_settings(pane: i32);
    fn chimein_mic_permission() -> i32;
    fn chimein_ax_trusted() -> bool;
    fn chimein_list_microphones() -> *mut c_char;
    fn chimein_system_locale() -> *mut c_char;
    fn chimein_is_dark_mode() -> bool;
    fn chimein_copy_text(
        line: *const c_char,
        slot: i32,
        generation: u64,
        callback: extern "C" fn(i32, u64, bool),
    );
    pub(crate) fn chimein_pointer_location(x: *mut f32, y: *mut f32) -> bool;
    fn chimein_free_string(ptr: *mut c_char);
    fn chimein_keychain_get(account: *const c_char) -> *mut c_char;
    fn chimein_keychain_has(account: *const c_char) -> bool;
    fn chimein_keychain_delete(account: *const c_char) -> bool;
    fn chimein_open_connection_editor(
        is_zh: bool,
        existing_json: *const c_char,
        on_save: extern "C" fn(*const c_char),
    );
    fn chimein_open_dictionary_editor(is_zh: bool, on_save: extern "C" fn(*const c_char));
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum NavTab {
    Dictation,
    Writing,
    Dictionary,
    Models,
    Privacy,
}

#[derive(Clone, Debug, Deserialize)]
struct MicInfo {
    id: String,
    name: String,
    is_default: bool,
}

#[derive(Deserialize)]
struct DictEditorPayload {
    preferred: String,
    aliases: Vec<String>,
}

#[derive(Serialize)]
struct ShortcutPairJson<'a> {
    hold: Option<&'a ShortcutBinding>,
    hands_free: Option<&'a ShortcutBinding>,
}

#[derive(Serialize)]
struct MenuStateJson {
    is_zh: bool,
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
            Self::Field => deliver(id, 0, &(fixed + &tail)),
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
    Key(i32),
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
    RecordShortcut { is_hands_free: bool },
    ShortcutSaved { is_hands_free: bool, json: String },
    CopySlot(RecoverySlotKind, u64),
    CopyOriginalRaw,
    DismissSlot(RecoverySlotKind, u64),
    CopyResult(RecoverySlotKind, u64, bool),
    Delivery(u64, i32),
    StartDownload(String),
    CancelDownload,
    DownloadProgress(String, u64, u64),
    DownloadFinished(String, Result<(), String>),
    DeleteManagedModel(String),
    RecheckPermissions,
    PurgeAllDrafts,
    SelectTab(NavTab),
    ShowMainWindow,
    MicsUpdated(Vec<MicInfo>),
    // V1.1 Writing, Dictionary, Connections & Privacy Consent
    ToggleSmartOrg,
    ToggleProofreadEn,
    ToggleExplicitTranslate,
    CycleTranslationTarget,
    OpenConnectionEditor(Option<ConnectionProfile>),
    ConnectionSaved(String),
    SetActiveConnection(Option<String>),
    TestConnection(String),
    TestConnectionDone(String, Result<(u128, String), String>),
    DeleteConnection(String),
    OpenDictionaryEditor,
    DictionaryEntrySaved(String),
    DeleteDictionaryEntry(String),
    ToggleCloudConsent(ConsentFeature),
    RevokeAllCloudConsent,
}

static UI: OnceLock<UnboundedSender<Message>> = OnceLock::new();
static RECORDING_TARGET_HANDS_FREE: AtomicBool = AtomicBool::new(false);

fn send(msg: Message) {
    if let Some(tx) = UI.get() {
        let _ = tx.send(msg);
    }
}

extern "C" fn on_shell_event(code: i32, token: u64) {
    match code {
        1 => send(Message::HoldPress(token)),
        4 => send(Message::HandsFreeToggle(token)),
        12 => send(Message::Toggle),
        13 => send(Message::PracticeSample),
        20 => send(Message::Toggle),
        21 => unsafe { chimein_open_practice(detect_locale() == Locale::ZhHans) },
        22 => send(Message::ShowMainWindow),
        23 => send(Message::CopySlot(RecoverySlotKind::FailedDraft, token)),
        24 => send(Message::DismissSlot(RecoverySlotKind::FailedDraft, token)),
        25 => send(Message::CopySlot(RecoverySlotKind::RecentSuccess, token)),
        26 => send(Message::DismissSlot(RecoverySlotKind::RecentSuccess, token)),
        _ => send(Message::Key(code)),
    }
}

extern "C" fn on_delivery_reply(ticket: u64, result: i32) {
    send(Message::Delivery(ticket, result));
}

extern "C" fn on_copy_result(slot_code: i32, generation: u64, ok: bool) {
    let kind = if slot_code == 0 {
        RecoverySlotKind::FailedDraft
    } else {
        RecoverySlotKind::RecentSuccess
    };
    send(Message::CopyResult(kind, generation, ok));
}

extern "C" fn on_shortcut_saved(json_ptr: *const c_char) {
    let json = cstr_owned(json_ptr);
    let is_hands_free = RECORDING_TARGET_HANDS_FREE.load(Ordering::Relaxed);
    send(Message::ShortcutSaved {
        is_hands_free,
        json,
    });
}

extern "C" fn on_connection_saved(json_ptr: *const c_char) {
    send(Message::ConnectionSaved(cstr_owned(json_ptr)));
}

extern "C" fn on_dictionary_saved(json_ptr: *const c_char) {
    send(Message::DictionaryEntrySaved(cstr_owned(json_ptr)));
}

fn cstr_owned(ptr: *const c_char) -> String {
    if ptr.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(ptr) }
            .to_string_lossy()
            .into_owned()
    }
}

fn keychain_get_string(account: &str) -> Option<String> {
    let cs = CString::new(account).ok()?;
    let ptr = unsafe { chimein_keychain_get(cs.as_ptr()) };
    if ptr.is_null() {
        return None;
    }
    let val = unsafe { CStr::from_ptr(ptr) }
        .to_string_lossy()
        .into_owned();
    unsafe { chimein_free_string(ptr) };
    Some(val)
}

fn keychain_has(account: &str) -> bool {
    CString::new(account)
        .map(|cs| unsafe { chimein_keychain_has(cs.as_ptr()) })
        .unwrap_or(false)
}

fn keychain_delete(account: &str) {
    if let Ok(cs) = CString::new(account) {
        unsafe { chimein_keychain_delete(cs.as_ptr()) };
    }
}

fn detect_locale() -> Locale {
    if let Ok(env_lang) = std::env::var("CHIMEIN_LANG") {
        if !env_lang.is_empty() {
            return Locale::from_tag(&env_lang);
        }
    }
    let ptr = unsafe { chimein_system_locale() };
    if ptr.is_null() {
        return Locale::from_env();
    }
    let tag = unsafe { CStr::from_ptr(ptr) }
        .to_string_lossy()
        .into_owned();
    unsafe { chimein_free_string(ptr) };
    Locale::from_tag(&tag)
}

fn list_microphones() -> Vec<MicInfo> {
    let ptr = unsafe { chimein_list_microphones() };
    if ptr.is_null() {
        return vec![];
    }
    let raw = unsafe { CStr::from_ptr(ptr) }
        .to_string_lossy()
        .into_owned();
    unsafe { chimein_free_string(ptr) };
    serde_json::from_str(&raw).unwrap_or_default()
}

fn apply_shortcuts_to_shell(prefs: &Preferences) {
    let payload = ShortcutPairJson {
        hold: prefs.hold_shortcut.as_ref(),
        hands_free: prefs.hands_free_shortcut.as_ref(),
    };
    if let Ok(json) = serde_json::to_string(&payload) {
        if let Ok(cs) = CString::new(json) {
            unsafe { chimein_apply_shortcuts(cs.as_ptr()) };
        }
    }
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

fn push_menu_state(is_zh: bool, status_line: &str, recording: bool, recovery: &RecoveryStore) {
    let snap = recovery.snapshot(Instant::now());
    let payload = MenuStateJson {
        is_zh,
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
    if let Ok(json) = serde_json::to_string(&payload) {
        if let Ok(cs) = CString::new(json) {
            unsafe { chimein_update_menu_state(cs.as_ptr()) };
        }
    }
}

fn schedule(after: Duration, msg: Message) {
    spawn(async move {
        timer(after).await;
        send(msg);
    });
}

fn deliver(session: u64, event: i32, text: &str) {
    deliver_with_budget(session, event, text, 0);
}

fn deliver_with_budget(session: u64, event: i32, text: &str, budget_ms: u64) {
    let buf = CString::new(text.replace('\0', "")).unwrap_or_default();
    unsafe { chimein_delivery_event(session, event, buf.as_ptr(), budget_ms) }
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
        Some(c) if c.is_local_loopback() => format!("{} (Local) ⇄", c.name),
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
            // Distinct title for the hidden NSH v2 host window so macOS window lookup
            // can never accidentally surface it instead of the real "ChimeIn" window.
            title: "__ChimeInHost__".into(),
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
        .on_close_press(|_| {
            main_window().hide();
        })
        .content(surface)
}

fn compute_keychain_set(conns: &ConnectionsStore) -> HashSet<String> {
    conns
        .connections
        .iter()
        .filter(|c| c.kind != ProviderKind::LocalOllama && keychain_has(&c.id))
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

fn surface() -> impl IntoElement {
    let locale = detect_locale();
    let s = Strings::new(locale);
    let is_zh = s.is_zh();
    let dark = unsafe { chimein_is_dark_mode() };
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

    let tab = signal(NavTab::Dictation);
    let status = signal(s.loading_model().to_owned());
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
            .map(|b| b.label.clone())
            .unwrap_or_else(|| s.set_shortcut().to_owned()),
    );
    let hands_free_label = signal(
        initial_prefs
            .hands_free_shortcut
            .as_ref()
            .map(|b| b.label.clone())
            .unwrap_or_else(|| s.pick("未绑定", "Not set").to_owned()),
    );
    let mic_label = signal(if is_zh {
        "系统默认".to_owned()
    } else {
        "System default".to_owned()
    });

    let (init_llm_title, init_llm_sub) = text_route_summary(&initial_prefs, &initial_conns, is_zh);
    let llm_route_title = signal(init_llm_title);
    let llm_route_sub = signal(init_llm_sub);

    // V1.1 reactive state signals (precomputed — zero blocking IPC/FS calls inside UI closures)
    let smart_org_on = signal(initial_prefs.writing.smart_organization);
    let proofread_en_on = signal(initial_prefs.writing.english_proofread);
    let translate_on = signal(initial_prefs.writing.explicit_translation);
    let translate_target = signal(initial_prefs.writing.translation_target.clone());
    let keychain_present_sig = signal(compute_keychain_set(&initial_conns));
    let model_status_sig = signal(compute_model_statuses(s));
    let connections_sig = signal(initial_conns.clone());
    let dictionary_sig = signal(initial_dict.clone());
    let consent_sig = signal(initial_prefs.privacy_consent.clone());
    let test_status = signal(String::new());
    let dict_notice = signal(String::new());

    let failed_text = signal(Option::<(u64, String, DraftReason)>::None);
    let success_text = signal(Option::<(u64, String)>::None);
    let original_raw_text = signal(Option::<String>::None);
    let download_state = signal(Option::<(String, u64, u64)>::None);
    let ax_ok = signal(unsafe { chimein_ax_trusted() });
    let mic_ok = signal(unsafe { chimein_mic_permission() });

    let (tx, mut rx) = unbounded_channel();
    UI.set(tx).ok();

    let icon_cs = CString::new(capture::menu_icon_path().to_string_lossy().as_ref())
        .unwrap_or_default();
    unsafe { chimein_setup_mac(on_shell_event, icon_cs.as_ptr(), is_zh) };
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
        let hud = Hud::new(locale);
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
            let (t, sub) = text_route_summary(p, c, is_zh);
            llm_route_title.set(t);
            llm_route_sub.set(sub);
        };

        let sync_recovery_signals = |rec: &RecoveryStore, status_str: &str, is_active: bool| {
            let snap = rec.snapshot(Instant::now());
            failed_text.set(
                snap.latest_failed
                    .map(|e| (e.generation, e.text, e.reason.unwrap_or(DraftReason::NotInserted))),
            );
            success_text.set(snap.latest_succeeded.map(|e| (e.generation, e.text)));
            push_menu_state(is_zh, status_str, is_active, rec);
        };

        while let Some(msg) = rx.recv().await {
            let now = Instant::now();
            let running = session.active();
            let id = session.id();
            let dark_now = unsafe { chimein_is_dark_mode() };

            match msg {
                Message::SelectTab(t) => tab.set(t),
                Message::ShowMainWindow => {
                    main_window().show();
                    main_window().focus();
                }
                Message::MicsUpdated(mics) => {
                    mic_label.set(resolve_mic_label(&prefs, &mics, is_zh));
                }
                Message::RecheckPermissions => {
                    ax_ok.set(unsafe { chimein_ax_trusted() });
                    mic_ok.set(unsafe { chimein_mic_permission() });
                }
                Message::PurgeAllDrafts => {
                    recovery.purge_all();
                    original_raw_text.set(None);
                    sync_recovery_signals(&recovery, &status.get_untracked(), running);
                }
                // --- V1.1 Writing Tools, Connections, Dictionary & Consent ---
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
                    prefs.writing.translation_target = match prefs.writing.translation_target.as_str() {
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
                    let json = existing
                        .as_ref()
                        .and_then(|c| serde_json::to_string(c).ok())
                        .unwrap_or_default();
                    if let Ok(cs) = CString::new(json) {
                        unsafe {
                            chimein_open_connection_editor(is_zh, cs.as_ptr(), on_connection_saved)
                        };
                    }
                }
                Message::ConnectionSaved(json) => {
                    if let Ok(profile) = serde_json::from_str::<ConnectionProfile>(&json) {
                        match conns.upsert(profile, &mut prefs.privacy_consent) {
                            Ok(()) => {
                                if let Some(p) = &conns_path {
                                    let _ = conns.save_atomic(p);
                                }
                                if let Some(p) = &prefs_path {
                                    let _ = prefs.save_atomic(p);
                                }
                                test_status.set(
                                    s.pick(
                                        "连接已保存（云端权限默认关闭，请前往「隐私」按需授权）",
                                        "Connection saved (cloud consent remains off until enabled in Privacy)",
                                    )
                                    .into(),
                                );
                                sync_v11_ui(&prefs, &conns, &dict);
                            }
                            Err(e) => {
                                test_status.set(format!("Error: {e}"));
                            }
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
                    if let Some(profile) = conns.connections.iter().find(|c| c.id == conn_id).cloned()
                    {
                        test_status.set(
                            s.pick("正在用固定样句测试连通性…", "Testing reachability with fixed sample…")
                                .into(),
                        );
                        thread::spawn(move || {
                            let key = keychain_get_string(&profile.id);
                            let res = llm::test_connection(&profile, key.as_deref())
                                .map(|r| (r.elapsed_ms, r.preview))
                                .map_err(|e| e.to_string());
                            send(Message::TestConnectionDone(profile.name, res));
                        });
                    }
                }
                Message::TestConnectionDone(name, res) => match res {
                    Ok((ms, preview)) => {
                        test_status.set(if is_zh {
                            format!("{name} 连通正常 ({ms} ms · 返回 \"{preview}\") · 未授予文本上传权限")
                        } else {
                            format!("{name} reachable ({ms} ms · reply \"{preview}\") · No cloud consent granted")
                        });
                    }
                    Err(e) => {
                        test_status.set(format!("{name}: {e}"));
                    }
                },
                Message::DeleteConnection(conn_id) => {
                    if conns.remove(&conn_id, &mut prefs.privacy_consent) {
                        keychain_delete(&conn_id);
                        if let Some(p) = &conns_path {
                            let _ = conns.save_atomic(p);
                        }
                        if let Some(p) = &prefs_path {
                            let _ = prefs.save_atomic(p);
                        }
                        test_status.set(
                            s.pick(
                                "已移除连接与钥匙串 Key，相关云端授权已自动撤销",
                                "Connection & Keychain key removed; dependent cloud consent revoked",
                            )
                            .into(),
                        );
                        sync_v11_ui(&prefs, &conns, &dict);
                    }
                }
                Message::OpenDictionaryEditor => {
                    unsafe { chimein_open_dictionary_editor(is_zh, on_dictionary_saved) };
                }
                Message::DictionaryEntrySaved(json) => {
                    if let Ok(payload) = serde_json::from_str::<DictEditorPayload>(&json) {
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
                                dict_notice.set(String::new());
                                sync_v11_ui(&prefs, &conns, &dict);
                            }
                            Err(e) => {
                                dict_notice.set(format!("{e}"));
                            }
                        }
                    }
                }
                Message::DeleteDictionaryEntry(entry_id) => {
                    if dict.remove(&entry_id) {
                        if let Some(p) = &dict_path {
                            let _ = dict.save_atomic(p);
                        }
                        dict_notice.set(String::new());
                        sync_v11_ui(&prefs, &conns, &dict);
                    }
                }
                Message::ToggleCloudConsent(feature) => {
                    if let Some(active_conn) = conns.active() {
                        if active_conn.requires_cloud_consent() {
                            let currently = prefs.privacy_consent.is_authorized(feature, active_conn);
                            prefs
                                .privacy_consent
                                .set_feature_consent(feature, !currently, active_conn);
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
                // --- V1 Core Model & Session Loop ---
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
                            status.set(s.ready().into());
                            push_menu_state(is_zh, s.ready(), false, &recovery);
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
                                status.set(s.ready().into());
                            } else {
                                ready.set(false);
                                status.set(s.model_missing().into());
                            }
                            push_menu_state(is_zh, &status.get_untracked(), false, &recovery);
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
                                status.set(s.switching_model().into());
                                spawn_model_load(load_gen, next_id);
                            }
                            _ => {
                                tab.set(NavTab::Models);
                                status.set(s.model_missing().into());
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
                                    status.set(s.switching_model().into());
                                    spawn_model_load(load_gen, NEMOTRON_MODEL_ID.into());
                                }
                                if let Some(p) = &prefs_path {
                                    let _ = prefs.save_atomic(p);
                                }
                            } else {
                                tab.set(NavTab::Models);
                                status.set(
                                    s.pick(
                                        "请先在「模型」页确认并下载 Nemotron 3.5 (751 MB)",
                                        "Download Nemotron 3.5 (751 MB) in Models first",
                                    )
                                    .into(),
                                );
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
                                    status.set(s.switching_model().into());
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
                    if let Some(p) = &prefs_path {
                        let _ = prefs.save_atomic(p);
                    }
                }
                Message::RecordShortcut { is_hands_free } if !running => {
                    RECORDING_TARGET_HANDS_FREE.store(is_hands_free, Ordering::Relaxed);
                    let pair = ShortcutPairJson {
                        hold: prefs.hold_shortcut.as_ref(),
                        hands_free: prefs.hands_free_shortcut.as_ref(),
                    };
                    let json = serde_json::to_string(&pair).unwrap_or_else(|_| "{}".into());
                    if let Ok(cs) = CString::new(json) {
                        unsafe {
                            chimein_open_shortcut_recorder(
                                is_hands_free,
                                is_zh,
                                cs.as_ptr(),
                                on_shortcut_saved,
                            )
                        };
                    }
                }
                Message::ShortcutSaved {
                    is_hands_free,
                    json,
                } if !running => {
                    let parsed: Option<ShortcutBinding> = if json.trim().is_empty() {
                        None
                    } else {
                        serde_json::from_str(&json).ok()
                    };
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
                        hold_label.set(
                            prefs
                                .hold_shortcut
                                .as_ref()
                                .map(|b| b.label.clone())
                                .unwrap_or_else(|| s.set_shortcut().to_owned()),
                        );
                        hands_free_label.set(
                            prefs
                                .hands_free_shortcut
                                .as_ref()
                                .map(|b| b.label.clone())
                                .unwrap_or_else(|| s.pick("未绑定", "Not set").to_owned()),
                        );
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
                            status.set(
                                s.pick("模型下载并校验完成", "Model downloaded and verified")
                                    .into(),
                            );
                            if current.is_none() {
                                load_gen += 1;
                                model_loading = true;
                                spawn_model_load(load_gen, model_id);
                            }
                        }
                        Err(e) => {
                            status.set(format!("Download: {e}"));
                        }
                    }
                }
                Message::DeleteManagedModel(model_id) if !running => {
                    if let Ok(reg) = ModelRegistry::default_macos() {
                        let _ = reg.remove_managed(&model_id);
                        model_status_sig.set(compute_model_statuses(s));
                    }
                }
                Message::Key(15) => {
                    if running {
                        session.cancel();
                        route = PreviewRoute::Off;
                        deliver(id, 2, "");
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
                Message::Key(16) => {
                    if running {
                        if session.stop(StopReason::MicDisconnected, now) {
                            if let Some(tx) = controller.take() {
                                let _ = tx.send(Action::Cancel);
                            }
                            session.cancel();
                            deliver(id, 2, "");
                            active.set(false);
                            held = false;
                            hud.phase(Phase::Failed, dark_now);
                        }
                    }
                    let mics = list_microphones();
                    mic_label.set(resolve_mic_label(&prefs, &mics, is_zh));
                    status.set(s.mic_unavailable().into());
                    push_menu_state(is_zh, s.mic_unavailable(), false, &recovery);
                }
                Message::Key(9) if !running => {
                    hud.phase(Phase::Protected, dark_now);
                    status.set(s.protected_input().into());
                }
                Message::Key(10) if !running => {
                    ax_ok.set(false);
                    hud.phase(Phase::NeedsAccess, dark_now);
                    status.set(s.needs_accessibility().into());
                }
                Message::Key(6) => {
                    mic_ok.set(1);
                    status.set(
                        s.pick("已获得麦克风权限，请再次触发听写", "Microphone granted · Ready")
                            .into(),
                    );
                }
                Message::Key(7) => {
                    mic_ok.set(-1);
                    status.set(s.mic_unavailable().into());
                }
                Message::ExpireSlot(kind, gen) => {
                    if recovery.expire_generation(kind, gen) {
                        sync_recovery_signals(&recovery, &status.get_untracked(), running);
                    }
                }
                Message::CopySlot(kind, gen) => {
                    if let Some(text) = recovery.text_for_copy(kind, gen, now) {
                        if let Ok(cs) = CString::new(text.replace('\0', "")) {
                            let code = if kind == RecoverySlotKind::FailedDraft { 0 } else { 1 };
                            unsafe { chimein_copy_text(cs.as_ptr(), code, gen, on_copy_result) };
                        }
                    }
                }
                Message::CopyOriginalRaw => {
                    if let Some(raw) = original_raw_text.get_untracked() {
                        if let Ok(cs) = CString::new(raw.replace('\0', "")) {
                            unsafe { chimein_copy_text(cs.as_ptr(), 1, 0, on_copy_result) };
                            status.set(s.copied().into());
                            hud.phase(Phase::Copied, dark_now);
                        }
                    }
                }
                Message::CopyResult(kind, gen, ok) => {
                    if gen == 0 || recovery.matches_generation(kind, gen, now) {
                        if ok {
                            status.set(s.copied().into());
                            hud.phase(Phase::Copied, dark_now);
                        } else {
                            status.set(s.copy_failed().into());
                            hud.phase(Phase::CopyFailed, dark_now);
                        }
                    }
                }
                Message::DismissSlot(kind, gen) => {
                    if recovery.dismiss(kind, gen) {
                        sync_recovery_signals(&recovery, &status.get_untracked(), running);
                    }
                }
                Message::Timeout(ticket) if ticket == id && running => {
                    deliver(id, 2, "");
                    if session.awaiting_receipt() {
                        send(Message::Delivery(id, 5));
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
                        status.set(s.timeout_no_write().into());
                        hud.phase(Phase::Failed, dark_now);
                        push_menu_state(is_zh, s.timeout_no_write(), false, &recovery);
                    }
                }
                Message::Delivery(ticket, result) if ticket == id && running => {
                    if matches!(result, 1 | 11) {
                        if session.accepts_audio(ticket) {
                            route.resolve(id, &hud, result == 1);
                        }
                        continue;
                    }
                    if !session.awaiting_receipt() {
                        if matches!(result, 6 | 7 | 13) {
                            session.cancel();
                            route = PreviewRoute::Off;
                            deliver(id, 2, "");
                            if let Some(tx) = controller.take() {
                                let _ = tx.send(Action::Cancel);
                            }
                            if let Some(eng) = &current {
                                eng.supervisor.cancel();
                            }
                            held = false;
                            active.set(false);
                            let (lbl, ph) = match result {
                                6 => (s.protected_input(), Phase::Protected),
                                13 => (s.cancelled(), Phase::Cancelled),
                                _ => (s.check_original_field(), Phase::CheckTarget),
                            };
                            status.set(lbl.into());
                            hud.phase(ph, dark_now);
                            push_menu_state(is_zh, lbl, false, &recovery);
                        }
                        continue;
                    }
                    let Some((text, draft_only)) = session.ack(ticket) else {
                        continue;
                    };
                    active.set(false);
                    held = false;
                    route = PreviewRoute::Off;

                    let (lbl, ph) = if draft_only {
                        let gen =
                            recovery.record_failed(id, text, DraftReason::DurationLimit, now);
                        schedule(
                            chimein_core::recovery::FAILED_DRAFT_TTL,
                            Message::ExpireSlot(RecoverySlotKind::FailedDraft, gen),
                        );
                        (s.duration_cap_draft(), Phase::DurationCapped)
                    } else {
                        match result {
                            2 => {
                                let gen = recovery.record_succeeded(id, text, now);
                                schedule(
                                    chimein_core::recovery::SUCCEEDED_RESULT_TTL,
                                    Message::ExpireSlot(RecoverySlotKind::RecentSuccess, gen),
                                );
                                (s.inserted(), Phase::Done)
                            }
                            12 => {
                                let gen = recovery.record_succeeded(id, text, now);
                                schedule(
                                    chimein_core::recovery::SUCCEEDED_RESULT_TTL,
                                    Message::ExpireSlot(RecoverySlotKind::RecentSuccess, gen),
                                );
                                (s.local_done(), Phase::Done)
                            }
                            4 => {
                                let gen =
                                    recovery.record_failed(id, text, DraftReason::NotInserted, now);
                                schedule(
                                    chimein_core::recovery::FAILED_DRAFT_TTL,
                                    Message::ExpireSlot(RecoverySlotKind::FailedDraft, gen),
                                );
                                (s.not_inserted_draft(), Phase::DraftOnly)
                            }
                            6 => (s.protected_input(), Phase::Protected),
                            13 => (s.cancelled(), Phase::Cancelled),
                            _ => {
                                let gen =
                                    recovery.record_failed(id, text, DraftReason::Uncertain, now);
                                schedule(
                                    chimein_core::recovery::FAILED_DRAFT_TTL,
                                    Message::ExpireSlot(RecoverySlotKind::FailedDraft, gen),
                                );
                                (s.check_original_field(), Phase::CheckTarget)
                            }
                        }
                    };
                    status.set(lbl.into());
                    hud.phase(ph, dark_now);
                    sync_recovery_signals(&recovery, lbl, false);
                }
                Message::Key(3) if session.awaiting_receipt() => {
                    deliver(id, 2, "");
                    status.set(s.verifying_write().into());
                }
                Message::Key(3) if running => {
                    let transcribing = !session.recording();
                    session.cancel();
                    route = PreviewRoute::Off;
                    deliver(id, 2, "");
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
                    status.set(s.cancelled().into());
                    hud.phase(Phase::Cancelled, dark_now);
                    push_menu_state(is_zh, s.cancelled(), false, &recovery);
                }
                Message::Toggle | Message::Key(2) | Message::HandsFreeToggle(_) if running => {
                    if matches!(msg, Message::Key(2)) && !held {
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
                            s.loading_model().into()
                        } else {
                            s.model_missing().into()
                        });
                        continue;
                    };
                    let practice_sample = matches!(msg, Message::PracticeSample);
                    demo = practice_sample || matches!(msg, Message::Demo);
                    if !demo {
                        match unsafe { chimein_mic_permission() } {
                            0 => {
                                mic_ok.set(0);
                                status.set(
                                    s.pick("等待麦克风授权…", "Waiting for microphone permission…")
                                        .into(),
                                );
                                continue;
                            }
                            -1 => {
                                mic_ok.set(-1);
                                status.set(s.mic_unavailable().into());
                                hud.phase(Phase::Failed, dark_now);
                                continue;
                            }
                            _ => {
                                mic_ok.set(1);
                            }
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
                    status.set(s.preparing().into());
                    push_menu_state(is_zh, s.listening(), true, &recovery);

                    unsafe {
                        chimein_delivery_start(
                            new_id,
                            overlay_mode == Overlay::Live,
                            token,
                            practice_sample,
                            on_delivery_reply,
                        )
                    };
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
                    let remaining = session.remaining(now).as_millis() as u64;
                    let Some((submitted, session_draft_only)) = session.submit(output.final_text)
                    else {
                        continue;
                    };
                    controller = None;
                    if draft_only || session_draft_only {
                        deliver(id, 2, "");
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
                            status.set(s.duration_cap_draft().into());
                            hud.phase(Phase::DurationCapped, dark_now);
                            sync_recovery_signals(&recovery, s.duration_cap_draft(), false);
                        }
                    } else {
                        status.set(s.verifying_write().into());
                        deliver_with_budget(id, 1, submitted, remaining);
                    }
                }
                Message::Audio(ticket, ev) if session.accepts_audio(ticket) => match ev {
                    Event::Ready => {
                        hud.ready();
                        let lbl = if demo {
                            s.sample_playback()
                        } else {
                            s.listening()
                        };
                        status.set(lbl.into());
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
                        status.set(s.warning_10s().into());
                        hud.phase(Phase::DurationWarning, dark_now);
                    }
                    Event::DurationCapped => {
                        let _ = session.stop(StopReason::DurationCap, now);
                        held = false;
                        finishing.set(true);
                        status.set(s.duration_cap_draft().into());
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
                        status.set(s.transcribing().into());
                        finishing.set(true);
                        hud.phase(Phase::Finishing, dark_now);
                    }
                    Event::Done {
                        text: raw_text,
                        draft_only,
                    } => {
                        // Offload V1.1 TextProcessor pipeline (Dictionary + Writing + BYOK/Local LLM)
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
                                keychain_get_string,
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
                        deliver(id, 2, "");
                        active.set(false);
                        status.set(s.no_speech().into());
                        hud.phase(Phase::SilentExit, dark_now);
                        push_menu_state(is_zh, s.ready(), false, &recovery);
                    }
                    Event::Failed(reason) => {
                        session.cancel();
                        held = false;
                        controller = None;
                        deliver(id, 2, "");
                        eprintln!("chimein: capture failed: {reason}");
                        active.set(false);
                        status.set(s.mic_unavailable().into());
                        hud.phase(Phase::Failed, dark_now);
                        push_menu_state(is_zh, s.mic_unavailable(), false, &recovery);
                    }
                    Event::Cancelled => {
                        session.cancel();
                        held = false;
                        controller = None;
                        deliver(id, 2, "");
                        active.set(false);
                        status.set(s.cancelled().into());
                        hud.phase(Phase::Cancelled, dark_now);
                        push_menu_state(is_zh, s.cancelled(), false, &recovery);
                    }
                },
                _ => {}
            }
        }
    });

    // --- Material 3 Expressive 5-Tab Shell (DESIGN.md §6.2) ---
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

    let header = view()
        .flex_row()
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
                        .bg(rgb(pal.status_local_bg))
                        .child(
                            text("v1.1")
                                .text_size(px(10.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(pal.status_local)),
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
        );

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
        view()
            .flex_1()
            .gap_3()
            // Twin Model Routing Cards (ASR + live Text LLM route)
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
                                                "Qwen3-ASR 0.6B (Batch) ⇄"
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
            // Primary Dictation, Non-Blocking Recovery & Original Transcript Card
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
                                text(move || status.get())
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
                                            .on_press(move || unsafe { chimein_open_practice(is_zh) })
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
                                            .on_press(move || unsafe {
                                                chimein_open_cross_app_settings(is_zh)
                                            })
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
                                // Failed draft slot (only rendered when populated)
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
                                // Recent Success Slot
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
                                // Reversible original raw transcript (M115) when edited by V1.1 tools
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
                                            send(Message::Key(3));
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
            // Everyday 3-row Settings Group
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
                                                        hold_label.get()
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
                                                        hands_free_label.get()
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
        scroll().flex_1().child(
            view()
                .gap_3()
                // Writing Tools Switches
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
                                                    text(move || translate_target.get())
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
                // Connections (BYOK / Local Ollama)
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
                            move || !test_status.get().is_empty(),
                            move || {
                                text(move || test_status.get())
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
                    move || !dict_notice.get().is_empty(),
                    move || {
                        text(move || dict_notice.get())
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

    let model_card = move |model_id: &'static str, title: &'static str, desc: &'static str, size_mb: u64, license: &'static str| {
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
                                        .text_color(move || {
                                            if selected_model.get() == model_id {
                                                rgb(pal.accent_on_tonal)
                                            } else {
                                                rgb(pal.accent_on_primary)
                                            }
                                        }),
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
                        let allowed = store
                            .active()
                            .is_some_and(|c| c.requires_cloud_consent() && consent_sig.get().is_authorized(feature, c));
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
                                Some(c) if !c.requires_cloud_consent() => s.pick("本地回环", "Local"),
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
                            let allowed = store
                                .active()
                                .is_some_and(|c| c.requires_cloud_consent() && consent_sig.get().is_authorized(feature, c));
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
                // Per-Feature Cloud Text Consent (M118)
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
                // OS Permissions & Retention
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
                                    text(move || {
                                        let st = match mic_ok.get() {
                                            1 => s.pick("已授权", "Granted"),
                                            0 => s.pick("未询问", "Not asked"),
                                            _ => s.pick("未授权", "Denied"),
                                        };
                                        format!("{}: {st}", s.pick("麦克风权限", "Microphone Access"))
                                    })
                                    .text_size(px(13.0))
                                    .text_color(rgb(pal.text_primary)),
                                )
                                .child(
                                    button()
                                        .on_press(|| unsafe { chimein_open_system_settings(1) })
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
                                        let st = if ax_ok.get() {
                                            s.pick("已开启", "Granted")
                                        } else {
                                            s.pick("未开启", "Not granted")
                                        };
                                        format!("{}: {st}", s.pick("辅助功能权限", "Accessibility Access"))
                                    })
                                    .text_size(px(13.0))
                                    .text_color(rgb(pal.text_primary)),
                                )
                                .child(
                                    view()
                                        .flex_row()
                                        .gap_2()
                                        .child(
                                            button()
                                                .on_press(|| send(Message::RecheckPermissions))
                                                .px_3()
                                                .py_1()
                                                .rounded_full()
                                                .bg(rgb(pal.surface_card_elevated))
                                                .child(
                                                    text(s.pick("重新检查", "Recheck"))
                                                        .text_size(px(12.0))
                                                        .text_color(rgb(pal.text_primary)),
                                                ),
                                        )
                                        .child(
                                            button()
                                                .on_press(|| unsafe {
                                                    chimein_open_system_settings(0)
                                                })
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

    let footer = view()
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
        );

    view()
        .flex_1()
        .bg(rgb(pal.surface_canvas))
        .p_5()
        .gap_3()
        .child(header)
        .child(when(move || tab.get() == NavTab::Dictation, make_dictation_view))
        .child(when(move || tab.get() == NavTab::Writing, make_writing_view))
        .child(when(move || tab.get() == NavTab::Dictionary, make_dictionary_view))
        .child(when(move || tab.get() == NavTab::Models, make_models_view))
        .child(when(move || tab.get() == NavTab::Privacy, make_privacy_view))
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
