use super::*;
use crate::dictionary_ui;
use chimein_macos::wire;
use objc2_core_foundation::CFURL;

pub(super) fn alert(
    m: MainThreadMarker,
    title: &str,
    body: &str,
    buttons: &[&str],
) -> Retained<NSAlert> {
    let a = NSAlert::new(m);
    a.setMessageText(&ns(title));
    a.setInformativeText(&ns(body));
    for b in buttons {
        a.addButtonWithTitle(&ns(b));
    }
    a
}

struct Form {
    view: Retained<NSView>,
    m: MainThreadMarker,
    offset: f64,
    width: f64,
}
impl Form {
    fn new(m: MainThreadMarker, w: f64, h: f64, offset: f64, width: f64) -> Self {
        Self {
            view: NSView::initWithFrame(NSView::alloc(m), rect(0., 0., w, h)),
            m,
            offset,
            width,
        }
    }
    fn row(&self, title: &str, y: f64) -> NSRect {
        let l = NSTextField::labelWithString(&ns(title), self.m);
        l.setFrame(rect(0., y + 2., self.offset - 4., 22.));
        l.setFont(Some(&NSFont::systemFontOfSize(12.)));
        self.view.addSubview(&l);
        rect(self.offset, y, self.width, 24.)
    }
    fn field(&self, title: &str, y: f64, value: &str) -> Retained<NSTextField> {
        let field = NSTextField::initWithFrame(NSTextField::alloc(self.m), self.row(title, y));
        field.setEditable(true);
        field.setSelectable(true);
        field.setUsesSingleLineMode(true);
        field.setStringValue(&ns(value));
        self.view.addSubview(&field);
        field
    }
}
fn value(f: &NSTextField) -> String {
    f.stringValue().to_string().trim().to_owned()
}

pub fn dictionary(zh: bool) {
    on_main(move |m| {
        let p = |cn, en| pick(zh, cn, en);
        let a=alert(m,p("添加个人词典词条","Add Personal Dictionary Entry"),p("输入期望拼写（如 ChimeIn、NebulaGraph）及常见误识别别名（逗号分隔）。别名按词边界替换，不会误改更长的无关单词。","Enter preferred spelling (e.g., ChimeIn, NebulaGraph) and optional comma-separated aliases. Aliases match on word boundaries only."),&[p("添加","Add"),p("取消","Cancel")]);
        let form = Form::new(m, 340., 74., 88., 248.);
        let term = form.field(p("首选拼写", "Preferred"), 42., "");
        term.setPlaceholderString(Some(&ns("ChimeIn")));
        let aliases = form.field(p("别名（可选）", "Aliases"), 8., "");
        aliases.setPlaceholderString(Some(&ns(p("菜明, chime in", "chime in, chime-in"))));
        unsafe { term.setNextKeyView(Some(&aliases)) };
        a.setAccessoryView(Some(&form.view));
        a.layout();
        a.window().setInitialFirstResponder(Some(&term));
        #[allow(deprecated)]
        NSApplication::sharedApplication(m).activateIgnoringOtherApps(true);
        if a.runModal() != NSAlertFirstButtonReturn {
            return;
        }
        let preferred = value(&term);
        if preferred.is_empty() {
            return;
        }
        let aliases = value(&aliases)
            .split([',', '，'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect();
        send(Message::Dictionary(dictionary_ui::Action::Add {
            preferred,
            aliases,
        }))
    })
}

fn register_input_method() -> anyhow::Result<i32> {
    let bundle = NSBundle::mainBundle().bundlePath().to_string();
    let path = if PathBuf::from(&bundle)
        .join("Contents/MacOS/ChimeInIME")
        .is_file()
    {
        PathBuf::from(bundle)
    } else if wire::system_installed()
        .join("Contents/MacOS/ChimeInIME")
        .is_file()
    {
        wire::system_installed()
    } else {
        wire::installed()
    };
    anyhow::ensure!(
        path.join("Contents/MacOS/ChimeInIME").is_file(),
        "ChimeIn.app is not installed in Library/Input Methods"
    );
    let lsregister =
        "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister";
    if std::path::Path::new(lsregister).is_file() {
        let _ = std::process::Command::new(lsregister)
            .arg("-f")
            .arg(&path)
            .status();
    }
    let url = CFURL::from_directory_path(&path)
        .ok_or_else(|| anyhow::anyhow!("Invalid input method path"))?;
    let status = ax::register(&url);
    anyhow::ensure!(
        status == 0,
        "TISRegisterInputSource failed with status {status}"
    );
    let _ = std::process::Command::new("/usr/bin/killall")
        .arg("imklaunchagent")
        .status();
    Ok(status)
}
pub fn register_chimein_ime(zh: bool) {
    on_main(move |m| {
        let p = |cn, en| pick(zh, cn, en);
        match register_input_method() {
            Ok(status) => {
                let message = if zh {
                    format!("已登记茶米输入法，请在「系统设置 → 键盘 → 输入法」中添加「茶米输入法」（状态码：{status}）。")
                } else {
                    format!("ChimeIn is registered. Add ChimeIn in System Settings → Keyboard → Input Sources (status: {status}).")
                };
                let info = alert(
                    m,
                    p("已登记茶米输入法", "ChimeIn Input Source Registered"),
                    &message,
                    &[
                        p("打开键盘设置", "Open Keyboard Settings"),
                        p("稍后", "Later"),
                    ],
                );
                if info.runModal() == NSAlertFirstButtonReturn {
                    settings(Pane::Keyboard)
                }
            }
            Err(e) => {
                alert(
                    m,
                    p("安装未完成", "Installation Incomplete"),
                    &e.to_string(),
                    &[p("好", "OK")],
                )
                .runModal();
            }
        }
    })
}

pub fn choose_dictionary(zh: bool) {
    on_main(move |m| {
        let panel = NSOpenPanel::openPanel(m);
        panel.setMessage(Some(&ns(pick(
            zh,
            "选择 UTF-8 文本或 TSV 文件。下一步可预览。",
            "Choose a UTF-8 text or TSV file to preview.",
        ))));
        panel.setCanChooseDirectories(false);
        panel.setAllowsMultipleSelection(false);
        if panel.runModal() == NSModalResponseOK {
            if let Some(path) = panel.URL().and_then(|url| url.path()) {
                send(Message::Dictionary(dictionary_ui::Action::Preview(
                    path.to_string().into(),
                )));
            }
        }
    });
}

pub fn choose_rime_dictionary(zh: bool) {
    on_main(move |m| {
        let panel = NSOpenPanel::openPanel(m);
        panel.setMessage(Some(&ns(pick(
            zh,
            "选择本地 .dict.yaml、.schema.yaml 文件或 Rime 词库目录。导入前会先校验。",
            "Choose a local .dict.yaml or .schema.yaml file, or a Rime dictionary directory. The import is validated first.",
        ))));
        panel.setCanChooseFiles(true);
        panel.setCanChooseDirectories(true);
        panel.setAllowsMultipleSelection(false);
        if panel.runModal() == NSModalResponseOK {
            if let Some(path) = panel.URL().and_then(|url| url.path()) {
                send(Message::Dictionary(dictionary_ui::Action::ImportRime(
                    path.to_string().into(),
                )));
            }
        }
    });
}
