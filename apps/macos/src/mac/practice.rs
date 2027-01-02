use super::*;
use chimein_core::input::{Composition, Edit, TextTarget};
pub use chimein_macos::text::Field;

thread_local! {
    static PAD: RefCell<Option<Pad>> = const { RefCell::new(None) };
    static ZH: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub fn set_language(zh: bool) {
    ZH.set(zh);
    PAD.with_borrow(|pad| {
        if let Some(pad) = pad {
            pad.localize();
        }
    });
}

struct Pad {
    field: Field,
    status: Retained<NSTextField>,
    title: Retained<NSTextField>,
    buttons: Vec<Retained<NSButton>>,
    message: std::cell::Cell<Option<(&'static str, &'static str)>>,
    _actions: Vec<Retained<Action>>,
    _observers: Vec<Observer>,
    _monitor: Option<shortcuts::Monitor>,
}
impl Pad {
    fn new(m: MainThreadMarker) -> Self {
        let w = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(m),
                rect(0., 0., 640., 300.),
                NSWindowStyleMask::Titled
                    | NSWindowStyleMask::Closable
                    | NSWindowStyleMask::Resizable,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        unsafe { w.setReleasedWhenClosed(false) }
        w.setMinSize(NSSize::new(580., 300.));
        let root = w.contentView().unwrap();
        let title = NSTextField::labelWithString(&ns(""), m);
        title.setFrame(rect(23., 245., 220., 32.));
        title.setFont(Some(&NSFont::boldSystemFontOfSize(18.)));
        title.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinYMargin);
        root.addSubview(&title);
        let actions = vec![
            Action::new(m, |_| {
                PAD.with_borrow(|p| {
                    if let Some(p) = p {
                        p.field.window.makeFirstResponder(Some(&p.field.view));
                    }
                });
                if delivery::idle() {
                    send(Message::PracticeSample)
                }
            }),
            Action::new(m, |_| {
                if !delivery::idle() {
                    send(Message::Toggle)
                }
            }),
            Action::new(m, |_| delivery::interrupt_practice()),
        ];
        let mut buttons = Vec::new();
        for (a, (x, width)) in actions
            .iter()
            .zip([(256., 120.), (380., 120.), (504., 110.)])
        {
            let b = a.button("", rect(x, 244., width, 30.));
            b.setAutoresizingMask(
                NSAutoresizingMaskOptions::ViewMinXMargin
                    | NSAutoresizingMaskOptions::ViewMinYMargin,
            );
            root.addSubview(&b);
            buttons.push(b);
        }
        let scroll =
            NSScrollView::initWithFrame(NSScrollView::alloc(m), rect(21., 52., 598., 178.));
        scroll.setHasVerticalScroller(true);
        scroll.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        let view = NSTextView::initWithFrame(NSTextView::alloc(m), rect(0., 0., 580., 177.));
        view.setTextContainerInset(NSSize::new(14., 15.));
        view.setRichText(false);
        let paragraph = NSMutableParagraphStyle::new();
        paragraph.setParagraphSpacing(6.);
        view.setDefaultParagraphStyle(Some(&paragraph));
        if let Some(container) = unsafe { view.textContainer() } {
            container.setWidthTracksTextView(true)
        }
        let font = NSFont::systemFontOfSize(18.);
        let underline = NSNumber::numberWithInteger(1);
        let secondary = NSColor::secondaryLabelColor();
        let attributes = NSDictionary::<NSString, AnyObject>::from_slices(
            &unsafe {
                [
                    NSFontAttributeName,
                    NSUnderlineStyleAttributeName,
                    NSForegroundColorAttributeName,
                    NSParagraphStyleAttributeName,
                ]
            },
            &[&*font, &*underline, &*secondary, &*paragraph],
        );
        unsafe { view.setMarkedTextAttributes(Some(&attributes)) }
        view.setVerticallyResizable(true);
        view.setHorizontallyResizable(false);
        view.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
        view.setAutomaticTextReplacementEnabled(false);
        view.setAutomaticSpellingCorrectionEnabled(false);
        view.setContinuousSpellCheckingEnabled(false);
        view.setAllowsUndo(true);
        view.setString(&ns("大家早上好，\n\n辛苦大家了。"));
        view.setFont(Some(&font));
        view.setTextColor(Some(&NSColor::textColor()));
        view.setSelectedRange(NSRange::new("大家早上好，\n".encode_utf16().count(), 0));
        scroll.setDocumentView(Some(&view));
        root.addSubview(&scroll);
        let status = NSTextField::labelWithString(&ns(""), m);
        status.setFrame(rect(23., 14., 594., 24.));
        status.setFont(Some(&NSFont::systemFontOfSize(13.)));
        status.setTextColor(Some(&NSColor::secondaryLabelColor()));
        status.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
        root.addSubview(&status);
        w.center();
        let observers = unsafe {
            [
                NSWindowWillCloseNotification,
                NSWindowDidResignKeyNotification,
                NSWindowWillMiniaturizeNotification,
            ]
        }
        .into_iter()
        .map(|name| {
            Observer::for_object(
                NSNotificationCenter::defaultCenter(),
                name,
                Some(&w),
                |_| delivery::interrupt_practice(),
            )
        })
        .collect();
        let window = w.clone();
        let input = view.clone();
        let monitor = shortcuts::Monitor::local(
            NSEventMask::KeyDown | NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown,
            move |m, e| {
                if e.window(m).as_ref() == Some(&window) && !delivery::idle() {
                    if e.r#type() == NSEventType::KeyDown {
                        delivery::interrupt_practice();
                        return e.keyCode() == 53;
                    }
                    let point = input.convertPoint_fromView(e.locationInWindow(), None);
                    if input.mouse_inRect(point, input.visibleRect()) {
                        delivery::interrupt_practice()
                    }
                }
                false
            },
        );
        Self {
            field: Field { view, window: w },
            status,
            title,
            buttons,
            message: Default::default(),
            _actions: actions,
            _observers: observers,
            _monitor: monitor,
        }
    }
    fn present(&self, m: MainThreadMarker, visible: bool) {
        if visible {
            self.field.window.makeKeyAndOrderFront(None);
            NSApplication::sharedApplication(m).activate()
        } else {
            self.field.window.orderFrontRegardless()
        }
        self.field.window.makeFirstResponder(Some(&self.field.view));
        self.message.set(None);
        self.localize();
    }

    fn show_message(&self, message: (&'static str, &'static str)) {
        self.message.set(Some(message));
        self.status
            .setStringValue(&ns(pick(ZH.get(), message.0, message.1)));
    }

    fn localize(&self) {
        let zh = ZH.get();
        let p = |cn, en| pick(zh, cn, en);
        self.field
            .window
            .setTitle(&ns(p("ChimeIn · 听写练习", "ChimeIn · Practice")));
        self.title
            .setStringValue(&ns(p("本地听写练习", "Local Practice")));
        for (button, title) in self.buttons.iter().zip([
            p("样音试听", "Try Sample"),
            p("结束并定稿", "Finish"),
            p("取消", "Cancel"),
        ]) {
            button.setTitle(&ns(title));
        }
        if let Some((cn, en)) = self.message.get() {
            self.status.setStringValue(&ns(p(cn, en)));
            return;
        }
        let shortcut = shortcuts::label(zh);
        self.status.setStringValue(&ns(&if zh {
            format!("将光标放进文本框，点击「样音试听」或使用 {shortcut} 开始练习。")
        } else {
            format!("Place the caret in the field, click Try Sample, or use {shortcut}.")
        }))
    }
}
pub fn open() {
    on_main(move |m| {
        if delivery::idle() {
            PAD.with_borrow_mut(|p| p.get_or_insert_with(|| Pad::new(m)).present(m, true))
        }
    })
}
pub fn caret_context() -> chimein_core::punctuation::CaretContext {
    use chimein_core::{
        input::TextTarget,
        punctuation::{clip_after_caret, CaretContext},
    };
    PAD.with_borrow(|pad| {
        let Some(pad) = pad.as_ref() else {
            return CaretContext::clipboard();
        };
        let Some(selected) = pad.field.selection() else {
            return CaretContext::clipboard();
        };
        let length = pad.field.view.string().length();
        let after = if selected.end >= length {
            Some(String::new())
        } else {
            let end = (selected.end + chimein_core::punctuation::AFTER_CARET_LIMIT).min(length);
            pad.field
                .read(selected.end..end)
                .map(|text| clip_after_caret(&text))
        };
        CaretContext {
            after_caret: after,
            single_line_field: false,
        }
    })
}

/// True when a shortcut should insert into the practice pad instead of copying.
pub fn pad_focused() -> bool {
    PAD.with_borrow(|pad| {
        pad.as_ref().is_some_and(|pad| {
            pad.field.window.isVisible() && pad.field.focused() && pad.field.window.isKeyWindow()
        })
    })
}
pub fn begin(m: MainThreadMarker, sample: bool, live: bool) -> Option<Composition<Field>> {
    PAD.with_borrow_mut(|p| {
        if sample && p.is_none() {
            p.insert(Pad::new(m)).present(m, false)
        }
        let pad = p.as_ref()?;
        if !pad.field.window.isVisible()
            || !pad.field.focused()
            || !sample && !pad.field.window.isKeyWindow()
        {
            return None;
        }
        let edit = Composition::new(pad.field.clone());
        let line = if edit.is_none() {
            (
                "请先取消选区或确认其他输入法的候选。",
                "Clear selection or active IME composition first.",
            )
        } else if live {
            (
                "正在听 · 下划线为实时预览，Esc 取消",
                "Listening · Underlined live preview, Esc to cancel",
            )
        } else {
            (
                "正在听 · 停止后一次写入，Esc 取消",
                "Listening · Single commit on release, Esc to cancel",
            )
        };
        pad.show_message(line);
        edit
    })
}
pub fn end(result: Edit, cancel: bool) {
    PAD.with_borrow(|pad| {
        if let Some(p) = pad {
            let line = match (cancel, result == Edit::Applied) {
                (true, true) => ("已取消 · 已保留原文", "Cancelled · Original text preserved"),
                (false, true) => ("已确认 · 可以继续打字", "Inserted · Keep typing"),
                (true, false) => ("请检查输入位置", "Check original field"),
                (false, false) => ("输入位置已变，请核对草稿", "Target changed · Check draft"),
            };
            p.show_message(line)
        }
    })
}
