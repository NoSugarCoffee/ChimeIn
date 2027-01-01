use super::{speech, Action, Phase};
use nsh_base::{button, input};
use nsh_core::prelude::*;
use nsh_platform_ios::{run_app, AppOptions, AppSource, Root};
use std::{
    sync::{mpsc, Mutex, OnceLock},
    thread,
};
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};

extern "C" {
    fn begin_capture();
    fn offer_candidate(bytes: *const u8, count: usize) -> i32;
    fn candidate_seconds() -> i32;
    fn read_sample(index: i32);
    fn stop_capture();
    fn copy_local(bytes: *const u8, count: usize);
}

enum Event {
    State(Phase),
    Audio(Vec<f32>),
    Transcript(String),
    Tap,
}

enum Work {
    Load,
    Decode(Vec<f32>),
}

static EVENTS: OnceLock<UnboundedSender<Event>> = OnceLock::new();

fn send(event: Event) {
    if let Some(tx) = EVENTS.get() {
        let _ = tx.send(event);
    }
}

#[no_mangle]
extern "C" fn capture_state(state: i32) {
    send(Event::State(match state {
        1 => Phase::Listening,
        2 => Phase::Denied,
        3 => Phase::LostFocus,
        4 => Phase::Background,
        5 => Phase::Interrupted,
        6 => Phase::RouteChanged,
        7 => Phase::SessionReset,
        8 => Phase::TimedOut,
        _ => Phase::InputFailed,
    }));
}

#[no_mangle]
unsafe extern "C" fn captured(data: *const f32, count: usize) {
    // AVFoundation owns this mono buffer only until the callback returns.
    let pcm = if count == 0 || count > 480000 || data.is_null() {
        Vec::new()
    } else {
        unsafe { std::slice::from_raw_parts(data, count) }.to_vec()
    };
    send(Event::Audio(pcm));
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

#[no_mangle]
unsafe extern "C" fn recognize_for_keyboard(
    samples: *const f32,
    count: usize,
    result: *mut u8,
    capacity: usize,
) -> usize {
    if samples.is_null() || result.is_null() || count > 480000 {
        return 0;
    }
    // Swift lends both buffers exclusively for this synchronous call.
    let pcm = unsafe { std::slice::from_raw_parts(samples, count) };
    let Ok(text) = with_model(|s| speech::recognize(s, pcm)) else {
        return 0;
    };
    if text.len() > capacity {
        return 0;
    }
    unsafe { std::ptr::copy_nonoverlapping(text.as_ptr(), result, text.len()) };
    text.len()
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
                    unsafe { read_sample(index) };
                    continue;
                }
                send(Event::State(if ready {
                    Phase::Ready
                } else {
                    Phase::Missing
                }));
            }
            Work::Decode(pcm) => {
                let result = with_model(|s| speech::recognize(s, &pcm));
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
                    unsafe { read_sample(index) };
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
    run_app(
        AppSource::Rust(Root::of::<Dictation>()),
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

fn status(phase: Phase) -> &'static str {
    match phase {
        Phase::Loading => tr(
            "正在校验并加载本机模型…",
            "Checking and loading the local model…",
        ),
        Phase::Missing => tr(
            "本机模型缺失、损坏或无法加载。请重试，仍失败时重新安装含模型的应用。",
            "Local model unavailable. Retry or reinstall the app with its model.",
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
            "麦克风未获授权。请在「设置 → App → ChimeIn」中允许使用麦克风后重试。",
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

fn label(phase: Phase, has_text: bool) -> &'static str {
    match phase {
        Phase::Loading => tr("准备中", "Loading"),
        Phase::Processing => tr("转写中", "Transcribing"),
        Phase::Starting => tr("启动中", "Starting"),
        Phase::Listening => tr("停止录音", "Stop"),
        Phase::Ready if has_text => tr("录下一句", "Next sentence"),
        Phase::Ready => tr("开始录音", "Start"),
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
    let shared = signal(unsafe { candidate_seconds() });
    let revoke = move || {
        if shared.get_untracked() != 0 {
            shared.set(unsafe { offer_candidate(std::ptr::null(), 0) });
        }
    };
    spawn(async move {
        loop {
            timer(std::time::Duration::from_secs(1)).await;
            if shared.get_untracked() >= 0 {
                shared.set(unsafe { candidate_seconds() });
            }
        }
    });
    let (tx, mut rx) = unbounded_channel();
    let _ = EVENTS.set(tx);
    let (jobs, work) = mpsc::channel();
    thread::spawn(move || worker(work));
    let _ = jobs.send(Work::Load);
    spawn(async move {
        while let Some(event) = rx.recv().await {
            match event {
                Event::Tap => match phase.get_untracked().action() {
                    Action::Wait => (),
                    Action::Load => {
                        phase.set(Phase::Loading);
                        let _ = jobs.send(Work::Load);
                    }
                    Action::Start => {
                        revoke();
                        dismiss_keyboard();
                        phase.set(Phase::Starting);
                        unsafe { begin_capture() };
                    }
                    Action::Stop => {
                        phase.set(Phase::Processing);
                        unsafe { stop_capture() };
                    }
                },
                Event::State(next) => phase.set(next),
                Event::Audio(pcm) => {
                    phase.set(Phase::Processing);
                    let _ = jobs.send(Work::Decode(pcm));
                }
                Event::Transcript(text) => {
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
        .gap_4()
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_3()
                .child(image(mark).w(px(40.)).h(px(40.)))
                .child(
                    text("ChimeIn")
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
        .child(when(
            || keyboard_height().0 == 0.,
            || {
                view()
                    .gap_2()
                    .pt_3()
                    .child(
                        text(|| tr("语音听写", "Dictation"))
                            .text_size(px(32.))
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
                .flex_1()
                .rounded(px(26.))
                .p_4()
                .gap_2()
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
                                .h(px(44.))
                                .rounded_full()
                                .justify_center()
                                .disabled(move || disabled() || is_empty())
                                .disabled_style(|s| s.opacity(0.5))
                                .on_press(move || {
                                    dismiss_keyboard();
                                    let text = draft.get_untracked();
                                    unsafe { copy_local(text.as_ptr(), text.len()) };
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
                        .flex_1()
                        .text_size(px(19.))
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
                            revoke();
                            draft.set(value.to_owned());
                            copied.set(false);
                        }),
                )
                .child(
                    text(move || {
                        if shared.get() > 0 {
                            tr(
                                "切回输入框，选择 ChimeIn 键盘，点候选插入。",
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
                        shared.set(unsafe { offer_candidate(text.as_ptr(), text.len()) });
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
        .child(text(move || status(phase.get())).text_color(move || {
            if matches!(
                phase.get(),
                Phase::Ready | Phase::Loading | Phase::Processing | Phase::Starting
            ) {
                muted()
            } else if listening() {
                tone(0x08695e, 0x2dd4bf)
            } else {
                tone(0xb91c1c, 0xf87171)
            }
        }))
        .child(
            button()
                .h(px(64.))
                .rounded_full()
                .justify_center()
                .items_center()
                .disabled(move || phase.get().action() == Action::Wait)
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
                        .text_size(px(20.))
                        .text_color(|| tone(0xffffff, 0x0b254a)),
                ),
        )
}
