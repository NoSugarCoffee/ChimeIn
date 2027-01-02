use super::*;
use crate::{Locale, MenuState, Strings};
use objc2::AnyThread;

struct Status {
    item: Retained<NSStatusItem>,
    actions: Vec<Retained<Action>>,
}
thread_local! {static STATUS:RefCell<Option<Status>>=const{RefCell::new(None)};}
pub fn install(m: MainThreadMarker, path: PathBuf, strings: Strings, choice: Option<Locale>) {
    let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSSquareStatusItemLength);
    if let Some(b) = item.button(m) {
        if let Some(image) =
            NSImage::initWithContentsOfFile(NSImage::alloc(), &ns(&path.to_string_lossy()))
        {
            image.setSize(NSSize::new(18., 18.));
            image.setTemplate(true);
            b.setImage(Some(&image));
        } else {
            b.setTitle(&ns("C"))
        }
        b.setToolTip(Some(&ns("ChimeIn")));
    }
    STATUS.set(Some(Status {
        item,
        actions: vec![],
    }));
    update(MenuState {
        choice,
        strings,
        status_line: strings.loading_model().into(),
        ..Default::default()
    })
}
fn label(menu: &NSMenu, title: &str, m: MainThreadMarker) {
    let item = NSMenuItem::new(m);
    item.setTitle(&ns(title));
    item.setEnabled(false);
    menu.addItem(&item)
}
pub fn update(s: MenuState) {
    on_main(move |m| {
        let menu = NSMenu::new(m);
        let mut actions = Vec::new();
        let zh = s.strings.is_zh();
        let language =
            chimein_macos::menu::language_item(m, s.strings, s.choice, &mut actions, |choice| {
                send(Message::SetLanguage(choice))
            });
        let mut add = |title: &str, key: &str, f: Rc<dyn Fn(MainThreadMarker)>| {
            let target = Action::new(m, move |m| f(m));
            let item = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(m),
                    &ns(title),
                    Some(sel!(invoke:)),
                    &ns(key),
                )
            };
            unsafe { item.setTarget(Some(&target)) }
            menu.addItem(&item);
            actions.push(target);
        };
        label(&menu, &format!("ChimeIn · {}", s.status_line), m);
        let separator = || menu.addItem(&NSMenuItem::separatorItem(m));
        separator();
        add(
            if s.recording {
                pick(zh, "停止录音", "Stop Dictation")
            } else {
                pick(zh, "开始录音", "Start Dictation")
            },
            "",
            Rc::new(|_| send(Message::Toggle)),
        );
        for (kind, slot, preview, title, copy, dismiss) in [
            (
                RecoverySlotKind::FailedDraft,
                s.failed_gen,
                s.failed_preview,
                if s.failed_uncertain == Some(true) {
                    pick(
                        zh,
                        "粘贴前请核对原输入框（5 分钟）：",
                        "Check field before pasting (5 min): ",
                    )
                } else {
                    pick(zh, "未写入草稿（5 分钟）：", "Failed Draft (5 min): ")
                },
                pick(zh, "复制草稿", "Copy Failed Draft"),
                pick(zh, "清除草稿", "Dismiss Failed Draft"),
            ),
            (
                RecoverySlotKind::RecentSuccess,
                s.success_gen,
                s.success_preview,
                pick(zh, "最近成功：", "Recent Result: "),
                pick(zh, "复制最近结果", "Copy Recent Result"),
                pick(zh, "清除最近结果", "Dismiss Recent Result"),
            ),
        ] {
            if let (Some(id), Some(text)) = (slot, preview) {
                separator();
                label(&menu, &format!("{title}{text}"), m);
                add(
                    copy,
                    "",
                    Rc::new(move |_| send(Message::CopySlot(kind, id))),
                );
                add(
                    dismiss,
                    "",
                    Rc::new(move |_| send(Message::DismissSlot(kind, id))),
                );
            }
        }
        separator();
        add(
            pick(zh, "打开 ChimeIn 设置…", "Open ChimeIn Settings…"),
            ",",
            Rc::new(|m| {
                // Cooperative `activate()` is ignored on macOS 14+ after a status item click,
                // leaving keyboard focus in the previous app while Settings comes front.
                #[allow(deprecated)]
                NSApplication::sharedApplication(m).activateIgnoringOtherApps(true);
                send(Message::ShowMainWindow)
            }),
        );
        menu.addItem(&language);
        add(
            pick(zh, "退出 ChimeIn", "Quit ChimeIn"),
            "q",
            Rc::new(|m| {
                emit(Key::Purge);
                chimein_macos::wire::clear_host_ready();
                NSApplication::sharedApplication(m).terminate(None)
            }),
        );
        STATUS.with_borrow_mut(|v| {
            if let Some(status) = v {
                status.item.setMenu(Some(&menu));
                status.actions = actions;
            }
        })
    })
}
