use super::{speech, Action, Phase};
use nsh_base::{button, input};
use nsh_core::prelude::*;
use nsh_platform_ios::{
    on_application_event, run_app, AppOptions, AppSource, ApplicationEvent, Root,
};
use std::{
    sync::{mpsc, Mutex, OnceLock},
    thread,
};

static DEPLOY_ERROR: Mutex<Option<String>> = Mutex::new(None);
static MODEL_ERROR: Mutex<Option<String>> = Mutex::new(None);

fn set_deploy_error(error: Option<String>) {
    *DEPLOY_ERROR.lock().unwrap_or_else(|e| e.into_inner()) = error;
}

fn deploy_error() -> Option<String> {
    DEPLOY_ERROR
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

fn set_model_error(error: Option<String>) {
    *MODEL_ERROR.lock().unwrap_or_else(|e| e.into_inner()) = error;
}

fn model_error() -> Option<String> {
    MODEL_ERROR
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

static DEPLOY_EPOCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn prepare_host() {
    // Launch and Retry can overlap; serialize so two compiles cannot share one user dir.
    static DEPLOY_LOCK: Mutex<()> = Mutex::new(());
    let _guard = DEPLOY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let result = crate::models::live_root().and_then(|root| {
        let bundle = crate::deploy::bundle_rime_dir()?;
        let user = crate::group::private_rime_user_dir()?;
        crate::deploy::prepare_group(&root, &bundle, &user)
    });
    set_deploy_error(result.err().map(|err| err.to_string()));
    DEPLOY_EPOCH.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

fn start_host_deploy() {
    thread::spawn(prepare_host);
}

use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};

use crate::recording;
use objc2::runtime::AnyObject;
use objc2_foundation::{ns_string, NSArray, NSDictionary, NSNumber, NSString, NSURL};
use objc2_ui_kit::{
    UIApplication, UIApplicationOpenSettingsURLString, UIPasteboard, UIPasteboardOptionLocalOnly,
};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

pub(super) fn fixture() -> bool {
    cfg!(target_env = "sim") && std::env::args().any(|s| s == "--fixture-input")
}

fn copy_local(text: &str) {
    let board = if fixture() {
        UIPasteboard::pasteboardWithUniqueName()
    } else {
        UIPasteboard::generalPasteboard()
    };
    let value = NSString::from_str(text);
    let item = NSDictionary::<NSString, AnyObject>::from_slices(
        &[ns_string!("public.utf8-plain-text")],
        &[&value],
    );
    // UIKit accepts property-list strings and a boolean local-only option.
    unsafe {
        let options = NSDictionary::<NSString, AnyObject>::from_slices(
            &[UIPasteboardOptionLocalOnly],
            &[&NSNumber::new_bool(true)],
        );
        board.setItems_options(&NSArray::from_slice(&[&*item]), &options);
        if fixture() {
            println!(
                "Fixture pasteboard matches editor: {}",
                board.string().as_deref() == Some(&*value)
            );
        }
    }
}

pub(super) enum Event {
    State(Phase),
    Audio(Vec<f32>),
    Transcript(String),
    OfferChanged,
    DownloadProgress { received: u64, total: u64 },
    Tap,
}

enum Work {
    Load,
    Download(String),
    Decode(Vec<f32>),
}

static DOWNLOAD_CANCEL: Mutex<Option<Arc<AtomicBool>>> = Mutex::new(None);
static DOWNLOAD_PROGRESS: Mutex<(u64, u64)> = Mutex::new((0, 0));
static SELECTED_MODEL: Mutex<String> = Mutex::new(String::new());

fn selected_model() -> String {
    if let Ok(root) = crate::models::live_root() {
        let stored = crate::models::selected_model_id(&root);
        *SELECTED_MODEL.lock().unwrap_or_else(|e| e.into_inner()) = stored.clone();
        return stored;
    }
    let current = SELECTED_MODEL
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    if current.is_empty() {
        crate::models::DEFAULT_MODEL_ID.to_owned()
    } else {
        current
    }
}

fn set_selected_model(id: &str) -> bool {
    match crate::models::live_root()
        .and_then(|root| crate::models::set_selected_model_id(&root, id))
    {
        Ok(()) => {
            *SELECTED_MODEL.lock().unwrap_or_else(|e| e.into_inner()) = id.to_owned();
            set_model_error(None);
            true
        }
        Err(err) => {
            set_model_error(Some(format!(
                "{} {err}",
                tr(
                    "无法保存所选语音模型。",
                    "Could not save the selected speech model.",
                )
            )));
            false
        }
    }
}

fn download_progress() -> (u64, u64) {
    *DOWNLOAD_PROGRESS.lock().unwrap_or_else(|e| e.into_inner())
}

fn cancel_download() {
    if let Some(flag) = DOWNLOAD_CANCEL
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
    {
        flag.store(true, Ordering::Relaxed);
    }
}

fn publish_ready_voice_edit(text: &str) {
    let Ok(root) = crate::group::shared_root() else {
        return;
    };
    let Ok(bus) = crate::ipc::Bus::open(&root) else {
        return;
    };
    let _ = bus.update_ready_voice_text(text);
}

fn publish_pending_voice(text: &str) {
    let Some(id) = recording::bound_keyboard_voice_request() else {
        return;
    };
    let Ok(root) = crate::group::shared_root() else {
        return;
    };
    let Ok(bus) = crate::ipc::Bus::open(&root) else {
        return;
    };
    let _ = bus.complete_pending_voice_for(id, text);
}

fn mark_missing_model_if_requested() {
    if !keyboard_voice_pending() {
        return;
    }
    let Ok(root) = crate::models::live_root() else {
        return;
    };
    if crate::models::model_ready(&root) {
        return;
    }
    let Ok(bus) = crate::ipc::Bus::open(&root) else {
        return;
    };
    if let Ok(Some(current)) = bus.read_voice() {
        let _ = bus.complete_voice(current.id, crate::ipc::VoiceStatus::MissingModel, None);
    }
}

fn open_keyboard_settings() {
    let Some(mtm) = objc2::MainThreadMarker::new() else {
        return;
    };
    let app = UIApplication::sharedApplication(mtm);
    if let Some(url) = NSURL::URLWithString(unsafe { UIApplicationOpenSettingsURLString }) {
        #[allow(deprecated)]
        {
            let _ = app.openURL(&url);
        }
    }
}

static EVENTS: OnceLock<UnboundedSender<Event>> = OnceLock::new();

pub(super) fn send(event: Event) {
    if let Some(tx) = EVENTS.get() {
        let _ = tx.send(event);
    }
}

pub(super) fn read_sample(index: usize) {
    send(Event::Audio(
        crate::audio::sample(index).unwrap_or_default(),
    ));
}

// A control can cold-launch the app without mounting the foreground scene.
fn with_model<T>(
    f: impl FnOnce(&mut transcribe_cpp::Session) -> Result<T, Phase>,
) -> Result<T, Phase> {
    static MODEL: Mutex<Option<transcribe_cpp::Session>> = Mutex::new(None);
    let mut session = MODEL.lock().map_err(|_| Phase::Failed)?;
    if session.is_none() {
        *session = speech::load().ok();
    }
    f(session.as_mut().ok_or(Phase::Missing)?)
}

pub(super) fn decode(pcm: &[f32]) -> Result<String, Phase> {
    with_model(|s| speech::recognize(s, pcm))
}

fn worker(rx: mpsc::Receiver<Work>) {
    let verify = std::env::args().any(|arg| arg == "--verify-samples");
    let mut index = 0;
    for job in rx {
        match job {
            Work::Load => {
                let ready = with_model(|_| Ok(())).is_ok();
                if verify {
                    if !ready {
                        eprintln!("sample model unavailable");
                        std::process::exit(1);
                    }
                    read_sample(index);
                    continue;
                }
                send(Event::State(if ready {
                    Phase::Ready
                } else {
                    Phase::Missing
                }));
            }
            Work::Download(model_id) => {
                send(Event::State(Phase::Downloading));
                let cancel = Arc::new(AtomicBool::new(false));
                *DOWNLOAD_CANCEL.lock().unwrap_or_else(|e| e.into_inner()) = Some(cancel.clone());
                *DOWNLOAD_PROGRESS.lock().unwrap_or_else(|e| e.into_inner()) = (0, 0);
                let downloaded = crate::models::live_root().and_then(|root| {
                    crate::download::download_model(&root, &model_id, &cancel, |received, total| {
                        *DOWNLOAD_PROGRESS.lock().unwrap_or_else(|e| e.into_inner()) =
                            (received, total);
                        send(Event::DownloadProgress { received, total });
                    })
                });
                *DOWNLOAD_CANCEL.lock().unwrap_or_else(|e| e.into_inner()) = None;
                if downloaded.is_err() {
                    let ready = crate::models::live_root()
                        .ok()
                        .is_some_and(|root| crate::models::model_ready(&root));
                    send(Event::State(if ready {
                        Phase::Ready
                    } else {
                        Phase::Missing
                    }));
                    continue;
                }
                let ready = with_model(|_| Ok(())).is_ok();
                if ready {
                    if let Ok(root) = crate::models::live_root() {
                        let _ = crate::deploy::refresh_handshake(&root);
                    }
                }
                send(Event::State(if ready {
                    Phase::Ready
                } else {
                    Phase::Missing
                }));
            }
            Work::Decode(pcm) => {
                let result = decode(&pcm);
                if verify {
                    match result {
                        Ok(text) => eprintln!("sample {index}: {text}"),
                        Err(reason) => {
                            eprintln!("sample error: {reason:?}");
                            std::process::exit(1);
                        }
                    }
                    index += 1;
                    if index == 2 {
                        std::process::exit(0);
                    }
                    read_sample(index);
                    continue;
                }
                send(match result {
                    Ok(text) => Event::Transcript(text),
                    Err(err) => Event::State(err),
                });
            }
        }
    }
}

#[no_mangle]
extern "C" fn launch_chimein() {
    start_host_deploy();
    crate::warm_host::start_runtime();
    on_application_event(|event| {
        if let ApplicationEvent::Launched {
            options: Some(options),
            ..
        } = event
        {
            crate::warm_host::note_launch_options(options.as_ptr());
        }
    });
    run_app(
        AppSource::Rust(Root::of::<Dictation>().url_schemes(["chimein"])),
        AppOptions::default(),
    );
}

fn tr(zh: &'static str, en: &'static str) -> &'static str {
    if locale().language() == "zh" {
        zh
    } else {
        en
    }
}

fn keyboard_voice_pending() -> bool {
    crate::group::shared_root()
        .ok()
        .and_then(|root| crate::ipc::Bus::open(&root).ok())
        .and_then(|bus| bus.read_voice().ok().flatten())
        .is_some_and(|message| {
            message.kind == crate::ipc::VoiceKind::Request
                && message.status == crate::ipc::VoiceStatus::Pending
                && crate::ipc::voice_is_fresh(&message)
        })
}

fn status(phase: Phase) -> &'static str {
    match phase {
        Phase::Loading => tr(
            "正在校验并加载本机模型…",
            "Checking and loading the local model…",
        ),
        Phase::Downloading => tr(
            "正在按目录下载并校验本机语音模型…",
            "Downloading and verifying the local speech model…",
        ),
        Phase::Missing => tr(
            "尚未安装本机语音模型。可在下方选择轻量或高精度模型下载。离线打字仍可立即使用。",
            "No local speech model yet. Download a light or high-accuracy model below. Offline typing stays available.",
        ),
        Phase::Ready => tr(
            "点按开始，允许麦克风后说话。说完点停止。",
            "Tap Start, allow microphone access and speak. Tap Stop when done.",
        ),
        Phase::Starting => tr("正在准备麦克风…", "Waiting for the microphone…"),
        Phase::Listening => tr(
            "正在听 · 30 秒后自动停止",
            "Listening · Stops after 30 seconds",
        ),
        Phase::Processing => tr("正在本机转写…", "Transcribing on this iPhone…"),
        Phase::Denied => tr(
            "麦克风未获授权。请在「设置 → App → 茶米输入法」中允许使用麦克风后重试。",
            "Allow microphone access in Settings → Apps → ChimeIn, then retry.",
        ),
        Phase::LostFocus => tr(
            "录音已停止并丢弃。请在系统弹窗关闭后重试。",
            "Recording discarded. Dismiss any system alerts and retry.",
        ),
        Phase::Background => tr(
            "应用进入后台，录音已丢弃。请重试。",
            "Recording discarded in the background. Retry here.",
        ),
        Phase::Interrupted => tr(
            "系统中断了麦克风。请在通话或其他录音结束后重试。",
            "Audio interrupted. Retry after any call or other recording ends.",
        ),
        Phase::RouteChanged => tr(
            "麦克风输入已改变。请检查耳机连接后重试。",
            "Microphone input changed. Check your headset and retry.",
        ),
        Phase::SessionReset => tr(
            "系统重置了音频服务。请重试。",
            "Audio services restarted. Please retry.",
        ),
        Phase::TimedOut => tr(
            "未等到麦克风输入。请检查麦克风或耳机后重试。",
            "No microphone input. Check your microphone or headset and retry.",
        ),
        Phase::InputFailed => tr(
            "无法启动麦克风。请检查音频输入后重试。",
            "Cannot start recording. Check the microphone and retry.",
        ),
        Phase::Failed => tr(
            "本机识别失败。请分成短句重试。",
            "Recognition failed. Retry with a shorter sentence.",
        ),
        Phase::Quiet => tr(
            "没有听清，请靠近麦克风重试。",
            "No clear speech. Move closer and retry.",
        ),
    }
}

fn model_status_text(index: usize) -> String {
    let items = crate::models::catalog();
    let Some(item) = items.get(index) else {
        return String::new();
    };
    let name = if locale().language() == "zh" {
        item.name_zh
    } else {
        item.name_en
    };
    let status = crate::models::live_root()
        .ok()
        .map(|root| crate::models::catalog_status(&root, false))
        .and_then(|rows| rows.into_iter().nth(index));
    let state = match status {
        Some(row) if row.corrupted => tr("SHA-256 校验失败", "SHA-256 check failed"),
        Some(row) if row.verified => tr("已下载 · SHA-256 已校验", "Downloaded · SHA-256 verified"),
        Some(row) if row.installed => tr(
            "已下载 · 加载时校验 SHA-256",
            "Downloaded · SHA-256 checked at load",
        ),
        Some(_) | None => tr("可下载", "Available"),
    };
    format!("{name} · {} · {state}", item.size)
}

fn model_row(index: usize, jobs: mpsc::Sender<Work>, phase: Signal<Phase>) -> impl IntoElement {
    let items = crate::models::catalog();
    let id = items
        .get(index)
        .map(|item| item.id.to_owned())
        .unwrap_or_else(|| crate::models::DEFAULT_MODEL_ID.to_owned());
    view()
        .gap_1()
        .child(
            text(move || model_status_text(index))
                .text_color(muted)
                .text_size(px(13.)),
        )
        .child(
            button()
                .h(px(36.))
                .rounded_full()
                .justify_center()
                .bg(|| tone(0xd3e3fd, 0x12386b))
                .disabled(move || phase.get().busy())
                .disabled_style(|s| s.opacity(0.5))
                .on_press(move || {
                    if !set_selected_model(&id) {
                        return;
                    }
                    phase.set(Phase::Downloading);
                    let _ = jobs.send(Work::Download(id.clone()));
                })
                .child(
                    text(|| tr("下载并校验", "Download and verify"))
                        .text_color(blue)
                        .font_weight(FontWeight::SEMIBOLD),
                ),
        )
}

fn download_progress_text() -> String {
    let (received, total) = download_progress();
    if total == 0 {
        return String::new();
    }
    format!("{} {received}/{total}", tr("下载进度", "Download progress"))
}

fn label(phase: Phase, has_text: bool) -> &'static str {
    if deploy_error().is_some() && !phase.busy() {
        return tr("重试部署", "Retry setup");
    }
    match phase {
        Phase::Loading => tr("准备中", "Loading"),
        Phase::Downloading => tr("下载中", "Downloading"),
        Phase::Processing => tr("转写中", "Transcribing"),
        Phase::Starting => tr("启动中", "Starting"),
        Phase::Listening => tr("停止录音", "Stop"),
        Phase::Ready if has_text => tr("录下一句", "Next sentence"),
        Phase::Ready => tr("开始录音", "Start"),
        Phase::Missing => tr("下载模型", "Download model"),
        _ => tr("重试", "Retry"),
    }
}

fn tone(light: u32, night: u32) -> Hsla {
    rgb(if dark() { night } else { light }).into()
}
fn ink() -> Hsla {
    tone(0x182436, 0xf1f5fb)
}
fn muted() -> Hsla {
    tone(0x4b5b73, 0x9fb0c9)
}
fn blue() -> Hsla {
    tone(0x0b57d0, 0x8ab4f8)
}

#[component]
fn Dictation() -> impl IntoElement {
    let phase = signal(Phase::Loading);
    let draft = signal(String::new());
    let copied = signal(false);
    let shared = signal(recording::remaining());
    let voice_request = signal(keyboard_voice_pending());
    let warm = signal(crate::warm_host::user_enabled() || crate::warm_host::active());
    let deploy_epoch = signal(DEPLOY_EPOCH.load(std::sync::atomic::Ordering::Relaxed));
    // A control may have published since the last countdown refresh.
    let revoke = move || shared.set(recording::offer(None));
    spawn(async move {
        loop {
            timer(std::time::Duration::from_secs(1)).await;
            let remaining = recording::remaining();
            // Keep a revoked countdown hidden (`shared < 0`) even if the offer file still reports a value.
            if shared.get_untracked() >= 0 && remaining != shared.get_untracked() {
                shared.set(remaining);
            }
            let pending = keyboard_voice_pending();
            if pending != voice_request.get_untracked() {
                voice_request.set(pending);
            }
            let next_warm = crate::warm_host::user_enabled() || crate::warm_host::active();
            if next_warm != warm.get_untracked() {
                warm.set(next_warm);
            }
            let epoch = DEPLOY_EPOCH.load(std::sync::atomic::Ordering::Relaxed);
            if epoch != deploy_epoch.get_untracked() {
                deploy_epoch.set(epoch);
            }
            if pending {
                mark_missing_model_if_requested();
            }
        }
    });
    spawn(async move {
        loop {
            let url = next_url_scheme_open().await;
            crate::warm_host::note_open_url(&url);
            warm.set(crate::warm_host::user_enabled() || crate::warm_host::active());
        }
    });
    let (tx, mut rx) = unbounded_channel();
    let _ = EVENTS.set(tx);
    let (jobs, work) = mpsc::channel();
    let download_jobs = jobs.clone();
    thread::spawn(move || worker(work));
    let _ = jobs.send(Work::Load);
    spawn(async move {
        while let Some(event) = rx.recv().await {
            match event {
                Event::Tap => {
                    if crate::dictation::setup_retry_blocks_action(
                        phase.get_untracked(),
                        deploy_error().is_some(),
                    ) {
                        start_host_deploy();
                        phase.set(Phase::Loading);
                        let _ = jobs.send(Work::Load);
                        continue;
                    }
                    match phase.get_untracked().action() {
                        Action::Wait => (),
                        Action::Load => {
                            let model = selected_model();
                            if !set_selected_model(&model) {
                                continue;
                            }
                            phase.set(Phase::Downloading);
                            let _ = jobs.send(Work::Download(model));
                        }
                        Action::Start => {
                            recording::capture_keyboard_voice_request();
                            revoke();
                            dismiss_keyboard();
                            phase.set(Phase::Starting);
                            recording::begin();
                        }
                        Action::Stop => {
                            phase.set(Phase::Processing);
                            recording::stop();
                        }
                    }
                }
                Event::State(next) => phase.set(next),
                Event::OfferChanged => shared.set(recording::remaining()),
                Event::DownloadProgress { received, total } => {
                    let _ = (received, total);
                    phase.set(Phase::Downloading);
                }
                Event::Audio(pcm) => {
                    phase.set(Phase::Processing);
                    let _ = jobs.send(Work::Decode(pcm));
                }
                Event::Transcript(text) => {
                    publish_pending_voice(&text);
                    draft.set(text);
                    copied.set(false);
                    phase.set(Phase::Ready);
                }
            }
        }
    });

    let mark = std::env::current_exe().unwrap().with_file_name("Icon.png");
    let mark = format!("file://{}", mark.display());
    let disabled = move || phase.get().busy();
    let is_empty = move || draft.with(|s| s.trim().is_empty());
    let listening = move || phase.get() == Phase::Listening;
    view()
        .flex_1()
        .bg(|| tone(0xeef3fa, 0x0b0f18))
        .pt_safe_area_plus(px(16.0))
        .pb(|| px(safe_area().bottom.0.max(keyboard_height().0) + 12.0))
        .px_5()
        .gap_3()
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_3()
                .child(image(mark).w(px(40.)).h(px(40.)))
                .child(
                    text(|| tr("茶米输入法", "ChimeIn"))
                        .text_size(px(24.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(ink),
                )
                .child(view().flex_1())
                .child(
                    view()
                        .bg(|| tone(0xe8f5ef, 0x113532))
                        .rounded_full()
                        .px_3()
                        .py_2()
                        .child(
                            text(|| tr("仅本机", "On device"))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(|| tone(0x08695e, 0x2dd4bf)),
                        ),
                ),
        )
        .child(
            scroll().flex_1().child(
                view()
                    .gap_4()
                    .pb(px(12.0))
                    .child(when(
                        || keyboard_height().0 == 0.,
                        || {
                            view()
                                .gap_1()
                                .pt_1()
                                .child(
                                    text(|| tr("语音听写", "Dictation"))
                                        .text_size(px(30.))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(ink),
                                )
                                .child(
                                    text(|| {
                                        tr(
                                            "中文和中英混说 · 无需切换系统拼音",
                                            "Mandarin with English · Keep your keyboard",
                                        )
                                    })
                                    .text_color(muted),
                                )
                        },
                    ))
                    .child(
                        view()
                            .rounded(px(22.))
                            .p_4()
                            .gap_3()
                            .bg(|| tone(0xffffff, 0x151d2b))
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        text(|| tr("听写结果", "Transcript"))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(ink),
                                    )
                                    .child(
                                        button()
                                            .px_4()
                                            .h(px(40.))
                                            .rounded_full()
                                            .justify_center()
                                            .disabled(move || disabled() || is_empty())
                                            .disabled_style(|s| s.opacity(0.5))
                                            .on_press(move || {
                                                dismiss_keyboard();
                                                let text = draft.get_untracked();
                                                copy_local(&text);
                                                copied.set(true);
                                            })
                                            .bg(|| tone(0xd3e3fd, 0x12386b))
                                            .child(
                                                text(move || {
                                                    if copied.get() {
                                                        tr("已复制", "Copied")
                                                    } else {
                                                        tr("复制", "Copy")
                                                    }
                                                })
                                                .text_color(|| tone(0x0842a0, 0xc2e0ff))
                                                .font_weight(FontWeight::SEMIBOLD),
                                            ),
                                    ),
                            )
                            .child(
                                input()
                                    .multiline(true)
                                    .h(px(96.))
                                    .text_size(px(18.))
                                    .text_color(ink)
                                    .placeholder(|| {
                                        tr(
                                            "说完后，在这里修改文字…",
                                            "Edit your words here after dictation…",
                                        )
                                    })
                                    .placeholder_color(muted)
                                    .value(move || draft.get())
                                    .disabled(disabled)
                                    .on_change(move |value: &str| {
                                        if shared.get_untracked() != 0 {
                                            revoke();
                                        }
                                        draft.set(value.to_owned());
                                        copied.set(false);
                                        publish_ready_voice_edit(value);
                                    }),
                            )
                .child(
                    text(move || {
                        if shared.get() > 0 {
                            tr(
                                "切回输入框，选择茶米输入法键盘，点候选插入。",
                                "Switch to ChimeIn at the cursor and tap the candidate.",
                            )
                        } else if shared.get() < 0 {
                            tr(
                                "请用单行短句，检查共享权限后重试。",
                                "Check access and retry with one short line.",
                            )
                        } else if copied.get() {
                            tr(
                                "回到其他应用，长按输入框粘贴。",
                                "Return to your app, touch and hold, then paste.",
                            )
                        } else if is_empty() {
                            tr(
                                "确认文字后点复制，再到其他应用粘贴。",
                                "Review, copy, then paste in another app.",
                            )
                        } else {
                            tr(
                                "下一句识别成功后将替换本句。",
                                "The next successful take replaces this one.",
                            )
                        }
                    })
                    .text_color(muted)
                    .text_size(px(14.)),
                ),
        )
        .child(
            button()
                .h(px(46.))
                .rounded_full()
                .items_center()
                .justify_center()
                .bg(|| tone(0xd3e3fd, 0x12386b))
                .disabled(move || disabled() || (shared.get() == 0 && is_empty()))
                .disabled_style(|s| s.opacity(0.5))
                .on_press(move || {
                    dismiss_keyboard();
                    if shared.get_untracked() != 0 {
                        revoke();
                    } else {
                        let text = draft.get_untracked();
                        shared.set(recording::offer(Some(&text)));
                    }
                })
                .child(
                    text(move || match shared.get() {
                        -1 => tr("共享异常 · 点按撤销", "Sharing error · Tap to revoke").to_owned(),
                        0 => tr(
                            "提供给键盘 · 90 秒内一次",
                            "Share with keyboard · Once for 90s",
                        )
                        .to_owned(),
                        n => format!("{} · {n}s", tr("撤销键盘候选", "Revoke keyboard access")),
                    })
                    .text_color(blue)
                    .font_weight(FontWeight::SEMIBOLD),
                ),
        )
        .child(
            view()
                .rounded(px(18.))
                .p_4()
                .gap_2()
                .bg(|| tone(0xffffff, 0x151d2b))
                .child(
                    text(|| tr("免跳转语音待命", "Jump-free dictation standby"))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(ink),
                )
                .child(
                    text(|| {
                        tr(
                            "开启后，键盘可长按空格直接说话，无需再次打开本 App。待命期间系统状态栏会显示麦克风标记，但 ChimeIn 不会缓冲、落盘或识别任何音频。只有键盘发出开始指令后才采集这一句，松开、取消或 30 秒上限后停止。默认闲置 5 分钟后自动关闭并释放麦克风。冷启动不会静默开启待命。",
                            "When this is on, the keyboard can hold Space to dictate without opening ChimeIn again. The status bar shows the microphone indicator during standby, but ChimeIn does not buffer, store, or recognize any audio. Capture starts only after the keyboard sends Start, and stops on release, cancel, or the 30-second limit. Standby closes after 5 idle minutes by default and releases the microphone. A cold launch never starts standby silently.",
                        )
                    })
                    .text_color(muted)
                    .text_size(px(13.)),
                )
                .child(
                    button()
                        .h(px(44.))
                        .rounded_full()
                        .justify_center()
                        .items_center()
                        .bg(|| tone(0xd3e3fd, 0x12386b))
                        .on_press(move || {
                            crate::warm_host::set_user_enabled(!crate::warm_host::user_enabled());
                            warm.set(crate::warm_host::user_enabled() || crate::warm_host::active());
                        })
                        .child(
                            text(move || {
                                if warm.get() {
                                    tr("停止免跳转语音待命", "Stop jump-free dictation standby")
                                } else {
                                    tr("开启免跳转语音待命", "Start jump-free dictation standby")
                                }
                            })
                            .text_color(blue)
                            .font_weight(FontWeight::SEMIBOLD),
                        ),
                ),
        )
        .child(
            view()
                .rounded(px(18.))
                .p_4()
                .gap_2()
                .bg(|| tone(0xffffff, 0x151d2b))
                .child(
                    text(|| tr("开启茶米输入法键盘", "Enable the ChimeIn keyboard"))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(ink),
                )
                .child(
                    text(|| {
                        tr(
                            "请手动打开「设置 → 通用 → 键盘 → 键盘 → 添加新键盘 → 茶米输入法」，然后允许「完全访问」。下面的按钮只打开茶米输入法自己的系统设置页，不是键盘完全访问页面。完全访问只用于与本 App 的本机 App Group 通信。音频永不离开这台 iPhone，键盘扩展不发起任何网络请求。",
                            "Open Settings → General → Keyboard → Keyboards → Add New Keyboard → ChimeIn, then allow Full Access. The button below opens ChimeIn's own Settings page, not the Keyboard Full Access screen. Full Access is only for local App Group IPC with this app. Audio never leaves this iPhone, and the keyboard extension makes no network requests.",
                        )
                    })
                    .text_color(muted)
                    .text_size(px(13.)),
                )
                .child(
                    button()
                        .h(px(44.))
                        .rounded_full()
                        .justify_center()
                        .items_center()
                        .bg(|| tone(0xd3e3fd, 0x12386b))
                        .on_press(open_keyboard_settings)
                        .child(
                            text(|| tr("打开茶米输入法设置", "Open ChimeIn Settings"))
                                .text_color(blue)
                                .font_weight(FontWeight::SEMIBOLD),
                        ),
                ),
        )
        .child(
            view()
                .rounded(px(18.))
                .p_4()
                .gap_2()
                .bg(|| tone(0xffffff, 0x151d2b))
                .child(
                    text(|| tr("本机语音模型", "On-device speech models"))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(ink),
                )
                .child(model_row(0, download_jobs.clone(), phase))
                .child(model_row(1, download_jobs.clone(), phase))
                .child(model_row(2, download_jobs.clone(), phase))
                .child(model_row(3, download_jobs.clone(), phase))
                .child(model_row(4, download_jobs.clone(), phase))
                .child(when(
                    move || phase.get() == Phase::Downloading,
                    || {
                        button()
                            .h(px(40.))
                            .rounded_full()
                            .justify_center()
                            .bg(|| tone(0xfefce8, 0x3a2e12))
                            .on_press(cancel_download)
                            .child(
                                text(|| tr("取消下载", "Cancel download"))
                                    .text_color(|| tone(0xb45309, 0xfbbf24))
                                    .font_weight(FontWeight::SEMIBOLD),
                            )
                    },
                )),
        )
        .child(
            text(|| {
                tr(
                    "键盘完全访问仅用于与本机 App Group 通信。音频永不离开这台 iPhone，键盘扩展不发起网络请求。",
                    "Full Access is only for local App Group IPC with this app. Audio never leaves this iPhone, and the keyboard makes no network requests.",
                )
            })
            .text_color(muted)
            .text_size(px(13.)),
        )
        .child(when(
            move || voice_request.get(),
            || {
                text(|| {
                    tr(
                        "键盘已请求听写。请录音，然后点「提供给键盘」分享结果。",
                        "The keyboard requested dictation. Record, then tap Share with keyboard.",
                    )
                })
                .text_color(muted)
                .text_size(px(13.))
            },
        ))
        .child(
            text(|| {
                crate::models::catalog()
                    .into_iter()
                    .map(|item| format!("{} · {}", item.name_en, item.size))
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .text_color(muted)
            .text_size(px(13.)),
        )
        .child(
            text(move || {
                if phase.get() == Phase::Downloading {
                    download_progress_text()
                } else {
                    String::new()
                }
            })
            .text_color(muted)
            .text_size(px(13.)),
        ),
            ),
        )
        .child(
            view()
                .gap_2()
                .child(
                    text(move || {
                        let _ = deploy_epoch.get();
                        if let Some(error) = model_error() {
                            return error;
                        }
                        if let Some(error) = deploy_error() {
                            format!(
                                "{} {error}",
                                tr(
                                    "打字词典部署失败，点按重试。",
                                    "Typing dictionary deployment failed. Tap to retry.",
                                )
                            )
                        } else {
                            status(phase.get()).to_owned()
                        }
                    })
                    .text_size(px(13.))
                    .text_color(move || {
                        if matches!(
                            phase.get(),
                            Phase::Ready
                                | Phase::Loading
                                | Phase::Processing
                                | Phase::Starting
                                | Phase::Downloading
                        ) {
                            muted()
                        } else if listening() {
                            tone(0x08695e, 0x2dd4bf)
                        } else {
                            tone(0xb91c1c, 0xf87171)
                        }
                    }),
                )
                .child(
                    button()
                        .h(px(58.))
                        .rounded_full()
                        .justify_center()
                        .items_center()
                        .disabled(move || {
                            phase.get().action() == Action::Wait && deploy_error().is_none()
                        })
                        .disabled_style(|s| s.opacity(0.65))
                        .active(|s| s.opacity(0.8))
                        .on_press(|| send(Event::Tap))
                        .bg(move || {
                            if listening() {
                                tone(0xb91c1c, 0xf87171)
                            } else {
                                blue()
                            }
                        })
                        .child(
                            text(move || label(phase.get(), !is_empty()))
                                .font_weight(FontWeight::BOLD)
                                .text_size(px(19.))
                                .text_color(|| tone(0xffffff, 0x0b254a)),
                        ),
                ),
        )
}
