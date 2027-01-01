use super::*;
use crate::{dictionary_ui, ConnectionProfile, ProviderKind};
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
pub(super) fn popup(m: MainThreadMarker, r: NSRect, items: &[&str]) -> Retained<NSPopUpButton> {
    let popup = NSPopUpButton::initWithFrame_pullsDown(NSPopUpButton::alloc(m), r, false);
    for item in items {
        popup.addItemWithTitle(&ns(item))
    }
    popup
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
        field.setStringValue(&ns(value));
        self.view.addSubview(&field);
        field
    }
}
fn value(f: &NSTextField) -> String {
    f.stringValue().to_string().trim().to_owned()
}

pub fn connection(zh: bool, existing: Option<ConnectionProfile>) {
    on_main(move |m| {
        let p = |cn, en| pick(zh, cn, en);
        let edit = existing.is_some();
        let title = if edit {
            p("编辑模型连接", "Edit Model Connection")
        } else {
            p(
                "添加模型连接 (BYOK / 本地 LLM)",
                "Add Connection (BYOK / Local LLM)",
            )
        };
        let a=alert(m,title,p("API Key 仅保存在本机 macOS 钥匙串中。保存或测试连接不会自动开启云端授权，需前往「智能整理」按功能单独开启。","API keys are stored exclusively in macOS Keychain. Saving or testing a connection never enables cloud transmission—authorize features separately in Smart Organization."),&[p("保存","Save"),p("取消","Cancel")]);
        let profile = existing.unwrap_or_else(|| ConnectionProfile {
            id: NSUUID::UUID().UUIDString().to_string().to_lowercase(),
            name: "OpenAI / Custom".into(),
            kind: ProviderKind::OpenAiCompatible,
            base_url: "https://api.openai.com/v1".into(),
            model: "gpt-4o-mini".into(),
        });
        let form = Form::new(m, 356., 176., 96., 256.);
        let name = form.field(p("名称", "Name"), 144., &profile.name);
        let providers = [
            ProviderKind::OpenAiCompatible,
            ProviderKind::Anthropic,
            ProviderKind::LocalOllama,
        ];
        let kind = popup(
            m,
            form.row(p("服务商协议", "Provider"), 110.),
            &providers.map(|k| k.display_name(zh)),
        );
        kind.selectItemAtIndex(
            providers
                .iter()
                .position(|k| *k == profile.kind)
                .unwrap_or(0) as _,
        );
        form.view.addSubview(&kind);
        let url = form.field("Base URL", 76., &profile.base_url);
        let model = form.field(p("模型名", "Model"), 42., &profile.model);
        let key =
            NSSecureTextField::initWithFrame(NSSecureTextField::alloc(m), form.row("API Key", 8.));
        key.setPlaceholderString(Some(&ns(if edit {
            p(
                "留空保持钥匙串中已有 Key",
                "Leave blank to keep Keychain key",
            )
        } else {
            p("本地 Ollama 可留空", "Optional for local Ollama")
        })));
        form.view.addSubview(&key);
        a.setAccessoryView(Some(&form.view));
        if a.runModal() != NSAlertFirstButtonReturn {
            return;
        }
        let Some(&kind) = providers.get(kind.indexOfSelectedItem() as usize) else {
            return;
        };
        let profile = ConnectionProfile {
            id: profile.id,
            name: value(&name),
            kind,
            base_url: value(&url),
            model: value(&model),
        };
        let secret = value(&key);
        if !secret.is_empty() && profile.validate().is_ok() && !keychain::set(&profile.id, &secret)
        {
            alert(
                m,
                p("保存失败", "Save Failed"),
                p("无法写入钥匙串", "Cannot save to Keychain"),
                &["OK"],
            )
            .runModal();
            return;
        }
        send(Message::ConnectionSaved(profile))
    })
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
        a.setAccessoryView(Some(&form.view));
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

fn install_inline() -> anyhow::Result<i32> {
    let path = wire::installed();
    let source = NSBundle::mainBundle()
        .resourcePath()
        .ok_or_else(|| anyhow::anyhow!("Missing resources"))?;
    let source = PathBuf::from(source.to_string()).join("ChimeIn Inline.app");
    anyhow::ensure!(
        source.is_dir(),
        "ChimeIn Inline.app not found inside app bundle"
    );
    let parent = path.parent().unwrap();
    std::fs::create_dir_all(parent)?;
    let staging = parent.join(format!(".ChimeIn-{}", NSUUID::UUID().UUIDString()));
    let fm = NSFileManager::defaultManager();
    fm.copyItemAtPath_toPath_error(
        &ns(&source.to_string_lossy()),
        &ns(&staging.to_string_lossy()),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))?;
    let backup = staging.with_extension("backup");
    if path.exists() {
        std::fs::rename(&path, &backup)?
    }
    if let Err(e) = std::fs::rename(staging, &path) {
        if backup.exists() {
            std::fs::rename(backup, &path)?
        }
        return Err(e.into());
    }
    if backup.exists() {
        std::fs::remove_dir_all(backup)?
    }
    let url = CFURL::from_directory_path(path)
        .ok_or_else(|| anyhow::anyhow!("Invalid input method path"))?;
    Ok(ax::register(&url))
}
pub fn cross_app(zh: bool) {
    on_main(move |m| {
        let p = |cn, en| pick(zh, cn, en);
        let trusted = ax::trusted();
        let body = if zh {
            format!("先在「语音输入」设置快捷键，并允许麦克风和辅助功能。将光标放入聊天或文档输入框后使用快捷键。\n\n在桌面等没有输入框的地方，听写结果会复制到剪贴板。若焦点切换，剪贴板不变，可在 5 分钟内从菜单栏复制草稿。\n\n如需在支持的应用里体验框内实时预览，可安装并选用可选输入源「ChimeIn Inline」。\n\n当前辅助功能权限：{}",if trusted{"已开启"}else{"未开启"})
        } else {
            format!("Set a shortcut in Voice Input and allow Microphone and Accessibility access. Use the shortcut at the cursor in a chat or document.\n\nWith no text field, dictation copies to the clipboard. If focus moves, the clipboard stays intact and you can copy the draft from the menu bar for 5 minutes.\n\nFor optional inline caret previews in compatible apps, install and select the optional input source \"ChimeIn Inline\".\n\nCurrent Accessibility status: {}",if trusted{"Granted"}else{"Not Granted"})
        };
        let a = alert(
            m,
            p("跨应用听写设置", "Cross-App Dictation Setup"),
            &body,
            &[
                p("完成", "Done"),
                p("打开辅助功能", "Open Accessibility"),
                p("安装 ChimeIn Inline", "Install ChimeIn Inline"),
                p("取消", "Cancel"),
            ],
        );
        let response = a.runModal();
        if response == NSAlertSecondButtonReturn {
            settings(Pane::Accessibility)
        }
        if response != NSAlertThirdButtonReturn {
            return;
        }
        match install_inline() {
            Ok(status) => {
                let message = if zh {
                    format!("请在「系统设置 → 键盘 → 输入法 → 编辑 → ＋」中添加 ChimeIn Inline（状态码：{status}）。")
                } else {
                    format!("Add ChimeIn Inline in System Settings → Keyboard → Input Sources → Edit → + (status: {status}).")
                };
                let info = alert(
                    m,
                    p("ChimeIn Inline 已安装", "ChimeIn Inline Installed"),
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
                    &["OK"],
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
