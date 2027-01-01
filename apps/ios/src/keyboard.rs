use crate::{
    candidate::Inbox,
    group,
    ipc::{self, Bus},
    keys::{Key, Keys},
    rime,
    session::{load_dictionary, TypingSession},
};
use block2::RcBlock;
use chimein_core::typing::{TypingMode, TypingOutcome, UserDictionaryConfig};
use objc2::{
    define_class, msg_send,
    rc::{Allocated, Retained, Weak},
    runtime::AnyObject,
    sel, ClassType, DefinedClass, MainThreadMarker, MainThreadOnly,
};
use objc2_foundation::{NSBundle, NSLocale, NSRange, NSString, NSTimer};
use objc2_ui_kit::*;
use std::{
    cell::RefCell,
    ffi::{c_char, c_int},
};

extern "C" {
    fn NSExtensionMain(argc: c_int, argv: *mut *mut c_char) -> c_int;
}

#[no_mangle]
extern "C" fn keyboard_main(argc: c_int, argv: *mut *mut c_char) -> c_int {
    Controller::class();
    // Register the named principal class before Foundation resolves Info.plist.
    unsafe { NSExtensionMain(argc, argv) }
}

struct State {
    rows: Retained<UIStackView>,
    strip: Retained<UIButton>,
    timer: RefCell<Option<Retained<NSTimer>>>,
    keys: RefCell<Keys>,
    inbox: RefCell<Option<Inbox>>,
    session: RefCell<TypingSession>,
    composing: RefCell<bool>,
    updating_proxy: RefCell<bool>,
    highlighted: RefCell<usize>,
    chinese: RefCell<bool>,
    voice_text: RefCell<Option<String>>,
    voice_id: RefCell<Option<uuid::Uuid>>,
}

define_class!(
    #[unsafe(super(UIInputViewController, UIViewController, UIResponder, objc2_foundation::NSObject))]
    #[name = "ChimeInKeyboardController"]
    #[thread_kind = MainThreadOnly]
    #[ivars = State]
    struct Controller;

    impl Controller {
        #[unsafe(method_id(initWithNibName:bundle:))]
        fn init(
            this: Allocated<Self>,
            name: Option<&NSString>,
            bundle: Option<&NSBundle>,
        ) -> Retained<Self> {
            let mtm = MainThreadMarker::new().unwrap();
            let this = this.set_ivars(State {
                rows: UIStackView::new(mtm),
                strip: UIButton::buttonWithType(UIButtonType::System, mtm),
                timer: RefCell::default(),
                keys: RefCell::default(),
                inbox: RefCell::default(),
                session: RefCell::new(TypingSession::new(Default::default())),
                composing: RefCell::new(false),
                updating_proxy: RefCell::new(false),
                highlighted: RefCell::new(0),
                voice_text: RefCell::new(None),
                voice_id: RefCell::new(None),
                chinese: RefCell::new(
                    NSLocale::preferredLanguages()
                        .firstObject()
                        .is_some_and(|v| v.to_string().starts_with("zh")),
                ),
            });
            unsafe { msg_send![super(this),initWithNibName:name,bundle:bundle] }
        }
        #[unsafe(method(viewDidLoad))]
        fn load(&self) {
            unsafe {
                let _: () = msg_send![super(self), viewDidLoad];
            }
            self.build();
            self.open_shared_ime();
        }
        #[unsafe(method(viewDidAppear:))]
        fn appear(&self, animated: bool) {
            unsafe {
                let _: () = msg_send![super(self),viewDidAppear:animated];
            }
            if !self.ivars().session.borrow().ready() {
                self.open_shared_ime();
            }
            self.refresh();
            let weak = Weak::new(self);
            let block = RcBlock::new(move |_| {
                if let Some(c) = weak.load() {
                    c.refresh();
                }
            });
            let timer = unsafe {
                NSTimer::scheduledTimerWithTimeInterval_repeats_block(1., true, &block)
            };
            if let Some(old) = self.ivars().timer.replace(Some(timer)) {
                old.invalidate();
            }
        }
        #[unsafe(method(viewWillDisappear:))]
        fn disappear(&self, animated: bool) {
            if let Some(timer) = self.ivars().timer.take() {
                timer.invalidate();
            }
            self.clear();
            unsafe {
                let _: () = msg_send![super(self),viewWillDisappear:animated];
            }
        }
        #[unsafe(method(textWillChange:))]
        fn text_will_change(&self, _input: Option<&AnyObject>) {
            self.clear();
        }
        #[unsafe(method(textDidChange:))]
        fn text_changed(&self, _input: Option<&AnyObject>) {
            self.refresh();
        }
        #[unsafe(method(selectionWillChange:))]
        fn selection_will_change(&self, _input: Option<&AnyObject>) {
            self.ivars().keys.borrow_mut().cancel();
        }
        #[unsafe(method(selectionDidChange:))]
        fn selection_changed(&self, _input: Option<&AnyObject>) {
            if !*self.ivars().updating_proxy.borrow() && *self.ivars().composing.borrow() {
                self.clear();
            }
            self.refresh();
        }
        #[unsafe(method(chimeArm))]
        fn arm(&self) {
            let doc = self.document();
            self.ivars().keys.borrow_mut().arm(doc);
        }
        #[unsafe(method(chimeCancel))]
        fn cancel(&self) {
            self.ivars().keys.borrow_mut().cancel();
        }
        #[unsafe(method(chimeInsert))]
        fn insert(&self) {
            self.try_insert();
            self.refresh();
        }
        #[unsafe(method(chimeKey:))]
        fn key(&self, button: &UIButton) {
            let Some(label) = button.currentTitle() else {
                return;
            };
            let label = label.to_string();
            let proxy = self.textDocumentProxy();
            if self.type_with_ime(&label) {
                return;
            }
            let action = self
                .ivars()
                .keys
                .borrow_mut()
                .type_key(&label, proxy.returnKeyType() == UIReturnKeyType::Default);
            match action {
                Key::Insert(value) => proxy.insertText(&NSString::from_str(value)),
                Key::Delete => proxy.deleteBackward(),
                Key::Layout => self.build_rows(),
                Key::Ignore => (),
            }
        }
    }
);

impl Controller {
    fn open_shared_ime(&self) {
        let Ok(root) = group::shared_root() else {
            return;
        };
        if let Ok(bus) = Bus::open(&root) {
            let _ = bus.publish_handshake(&ipc::keyboard_handshake(self.hasFullAccess()));
            if let Ok(Some(snapshot)) = bus.read_dictionary() {
                self.ivars()
                    .session
                    .borrow_mut()
                    .update_dictionary(snapshot.dictionary);
            }
        }
        let shared = group::rime_shared_dir(&root);
        if rime::verify_dictionary(&shared).is_err() {
            return;
        }
        let user = objc2_foundation::NSFileManager::defaultManager()
            .URLForDirectory_inDomain_appropriateForURL_create_error(
                objc2_foundation::NSSearchPathDirectory::ApplicationSupportDirectory,
                objc2_foundation::NSSearchPathDomainMask::UserDomainMask,
                None,
                true,
            )
            .ok()
            .and_then(|url| url.path())
            .map(|path| std::path::PathBuf::from(path.to_string()).join("rime"))
            .unwrap_or_else(|| std::env::temp_dir().join("chimein-keyboard-rime"));
        let config = UserDictionaryConfig::new(shared, user)
            .with_prebuilt_dir(group::rime_prebuilt_dir(&root));
        let dictionary = load_dictionary(&group::dictionary_path(&root));
        let _ = self
            .ivars()
            .session
            .borrow_mut()
            .open_rime(config, dictionary);
    }

    fn type_with_ime(&self, label: &str) -> bool {
        let mut session = self.ivars().session.borrow_mut();
        if !session.ready() {
            return false;
        }
        if label == "⇧" {
            session.on_shift_down();
            let outcome = session.finish_shift_tap();
            let chinese = session.mode() == TypingMode::Chinese;
            drop(session);
            *self.ivars().chinese.borrow_mut() = chinese;
            self.apply_ime_outcome(outcome);
            self.build_rows();
            return true;
        }
        if session.mode() == TypingMode::English {
            return false;
        }
        let outcome = match label {
            "⌫" => session.process_key(chimein_core::typing::KeyInput::Backspace),
            "Space" | "空格" => session.process_key(chimein_core::typing::KeyInput::Space),
            "↵" => session.process_key(chimein_core::typing::KeyInput::Enter),
            other if other.chars().count() == 1 => {
                session.process_char(other.chars().next().unwrap().to_ascii_lowercase())
            }
            _ => return false,
        };
        match outcome {
            TypingOutcome::PassThrough => false,
            other => {
                drop(session);
                self.apply_ime_outcome(other);
                true
            }
        }
    }

    fn apply_ime_outcome(&self, outcome: TypingOutcome) {
        let proxy = self.textDocumentProxy();
        match outcome {
            TypingOutcome::PassThrough => (),
            TypingOutcome::Cancelled => {
                self.with_proxy_update(|| proxy.unmarkText());
                *self.ivars().composing.borrow_mut() = false;
            }
            TypingOutcome::Composing(state) => self.show_composition(&state),
            TypingOutcome::Commit { text, next } => {
                self.with_proxy_update(|| {
                    proxy.unmarkText();
                    proxy.insertText(&NSString::from_str(&text));
                });
                if let Some(state) = next {
                    self.show_composition(&state);
                } else {
                    *self.ivars().composing.borrow_mut() = false;
                }
            }
        }
    }

    fn with_proxy_update(&self, update: impl FnOnce()) {
        *self.ivars().updating_proxy.borrow_mut() = true;
        update();
        *self.ivars().updating_proxy.borrow_mut() = false;
    }

    fn show_composition(&self, state: &chimein_core::typing::CompositionState) {
        let preview = if state.candidates.is_empty() {
            state.preedit.clone()
        } else {
            format!(
                "{}  {}",
                state.preedit,
                state
                    .candidates
                    .iter()
                    .take(5)
                    .map(|c| c.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" ")
            )
        };
        let marked = NSString::from_str(&state.preedit);
        let caret = state.caret_utf16.min(state.preedit.encode_utf16().count());
        self.with_proxy_update(|| {
            self.textDocumentProxy()
                .setMarkedText_selectedRange(&marked, NSRange::new(caret, 0));
        });
        *self.ivars().composing.borrow_mut() = true;
        *self.ivars().highlighted.borrow_mut() = state.highlighted_index;
        let strip = &self.ivars().strip;
        strip.setEnabled(true);
        strip.setTitle_forState(Some(&NSString::from_str(&preview)), UIControlState::Normal);
    }

    fn document(&self) -> Option<String> {
        if !self.isViewLoaded() || self.view()?.window().is_none() {
            return None;
        }
        let p = self.textDocumentProxy();
        if p.isSecureTextEntry()
            || matches!(
                p.keyboardType(),
                UIKeyboardType::PhonePad | UIKeyboardType::NamePhonePad
            )
        {
            return None;
        }
        // UIKit's optional content type can be nil even on a non-null proxy.
        let content: Option<Retained<NSString>> = unsafe { msg_send![&*p, textContentType] };
        if let Some(t) = content {
            let sensitive = unsafe {
                [
                    UITextContentTypePassword,
                    UITextContentTypeNewPassword,
                    UITextContentTypeOneTimeCode,
                    UITextContentTypeCreditCardNumber,
                ]
            };
            if sensitive.iter().any(|v| *v == &*t) {
                return None;
            }
        }
        Some(p.documentIdentifier().UUIDString().to_string())
    }

    fn clear(&self) {
        self.ivars().keys.borrow_mut().show(None);
        *self.ivars().voice_text.borrow_mut() = None;
        *self.ivars().voice_id.borrow_mut() = None;
        if *self.ivars().updating_proxy.borrow() {
            return;
        }
        if *self.ivars().composing.borrow() {
            self.with_proxy_update(|| self.textDocumentProxy().unmarkText());
            *self.ivars().composing.borrow_mut() = false;
        }
        self.ivars().session.borrow_mut().reset();
        let strip = &self.ivars().strip;
        strip.setEnabled(false);
        strip.setTitle_forState(None, UIControlState::Normal);
    }

    fn refresh(&self) {
        if *self.ivars().composing.borrow() {
            return;
        }
        let Some(doc) = self.document() else {
            self.clear();
            return;
        };
        let chinese = *self.ivars().chinese.borrow();
        let result = {
            let mut inbox = self.ivars().inbox.borrow_mut();
            match &*inbox {
                Some(inbox) => inbox.preview(),
                None => Inbox::open().and_then(|opened| inbox.insert(opened).preview()),
            }
        };
        let title = match &result {
            Ok(Some(item)) => format!(
                "{} · {}s  {}",
                if chinese { "插入" } else { "Insert" },
                item.remaining(),
                item.text
            ),
            Ok(None) => if chinese {
                "在 ChimeIn 中点「提供给键盘」"
            } else {
                "Tap Share with keyboard in ChimeIn"
            }
            .into(),
            Err(_) => if chinese {
                "无法读取候选，请返回 ChimeIn 重试"
            } else {
                "Unavailable · Retry in ChimeIn"
            }
            .into(),
        };
        let item = result.ok().flatten();
        if item.is_none() {
            let voice_title = self.voice_strip_title();
            let s = self.ivars();
            if let Some(voice_title) = voice_title {
                s.strip.setEnabled(true);
                s.keys.borrow_mut().show(None);
                s.strip.setTitle_forState(
                    Some(&NSString::from_str(&voice_title)),
                    UIControlState::Normal,
                );
                return;
            }
            s.strip.setEnabled(false);
            s.keys.borrow_mut().show(None);
            s.strip
                .setTitle_forState(Some(&NSString::from_str(&title)), UIControlState::Normal);
            return;
        }
        let s = self.ivars();
        s.strip.setEnabled(true);
        s.keys.borrow_mut().show(item.map(|i| (doc, i)));
        s.strip
            .setTitle_forState(Some(&NSString::from_str(&title)), UIControlState::Normal);
    }

    fn voice_strip_title(&self) -> Option<String> {
        *self.ivars().voice_text.borrow_mut() = None;
        *self.ivars().voice_id.borrow_mut() = None;
        if !self.hasFullAccess() {
            return None;
        }
        let chinese = *self.ivars().chinese.borrow();
        let request = if chinese {
            "点按向 ChimeIn 请求听写"
        } else {
            "Tap to request dictation in ChimeIn"
        };
        let Some(voice) = group::shared_root()
            .ok()
            .and_then(|root| Bus::open(&root).ok())
            .and_then(|bus| bus.read_voice().ok().flatten())
        else {
            return Some(request.into());
        };
        if !ipc::voice_is_fresh(&voice) {
            return Some(request.into());
        }
        match voice.status {
            ipc::VoiceStatus::Ready => {
                let text = voice.text.filter(|text| !text.trim().is_empty())?;
                *self.ivars().voice_id.borrow_mut() = Some(voice.id);
                *self.ivars().voice_text.borrow_mut() = Some(text.clone());
                Some(format!(
                    "{}  {}",
                    if chinese {
                        "插入听写"
                    } else {
                        "Insert dictation"
                    },
                    text
                ))
            }
            ipc::VoiceStatus::Pending => Some(
                if chinese {
                    "已请求听写 · 请在 ChimeIn 中完成并分享"
                } else {
                    "Dictation requested · Finish and share in ChimeIn"
                }
                .into(),
            ),
            _ => Some(request.into()),
        }
    }

    fn try_insert(&self) {
        if let (Some(text), Some(id)) = (
            self.ivars().voice_text.borrow().clone(),
            *self.ivars().voice_id.borrow(),
        ) {
            if self.document().is_some() {
                self.textDocumentProxy()
                    .insertText(&NSString::from_str(&text));
                if let Ok(root) = group::shared_root() {
                    if let Ok(bus) = Bus::open(&root) {
                        let _ = bus.complete_voice(id, ipc::VoiceStatus::Cancelled, None);
                    }
                }
                *self.ivars().voice_text.borrow_mut() = None;
                *self.ivars().voice_id.borrow_mut() = None;
                self.clear();
            }
            return;
        }
        if *self.ivars().composing.borrow() {
            let index = *self.ivars().highlighted.borrow();
            let outcome = self.ivars().session.borrow_mut().select_candidate(index);
            match outcome {
                TypingOutcome::Commit { text, next } => {
                    let proxy = self.textDocumentProxy();
                    proxy.unmarkText();
                    proxy.insertText(&NSString::from_str(&text));
                    if let Some(state) = next {
                        self.show_composition(&state);
                    } else {
                        *self.ivars().composing.borrow_mut() = false;
                    }
                }
                TypingOutcome::Composing(state) => self.show_composition(&state),
                TypingOutcome::Cancelled | TypingOutcome::PassThrough => {
                    self.textDocumentProxy().unmarkText();
                    *self.ivars().composing.borrow_mut() = false;
                }
            }
            return;
        }
        let Some(doc) = self.document() else {
            return;
        };
        let Some(item) = self.ivars().keys.borrow_mut().take(&doc) else {
            if self.hasFullAccess() {
                if let Ok(root) = group::shared_root() {
                    if let Ok(bus) = Bus::open(&root) {
                        let _ = bus.request_voice();
                    }
                }
                self.refresh();
            }
            return;
        };
        self.clear();
        let claimed = self
            .ivars()
            .inbox
            .borrow()
            .as_ref()
            .is_some_and(|inbox| inbox.claim(&item).unwrap_or(false));
        if claimed {
            self.cancel_ready_voice();
        }
        if claimed && self.document().as_ref() == Some(&doc) && item.remaining() > 0 {
            self.textDocumentProxy()
                .insertText(&NSString::from_str(&item.text));
        }
    }

    fn cancel_ready_voice(&self) {
        *self.ivars().voice_text.borrow_mut() = None;
        *self.ivars().voice_id.borrow_mut() = None;
        let Ok(root) = group::shared_root() else {
            return;
        };
        let Ok(bus) = Bus::open(&root) else {
            return;
        };
        if let Ok(Some(current)) = bus.read_voice() {
            if current.status == ipc::VoiceStatus::Ready {
                let _ = bus.complete_voice(current.id, ipc::VoiceStatus::Cancelled, None);
            }
        }
    }

    fn build(&self) {
        let view = self.view().unwrap();
        let s = self.ivars();
        let strip = &s.strip;
        view.setBackgroundColor(Some(&UIColor::secondarySystemBackgroundColor()));
        strip.setBackgroundColor(Some(&UIColor::tertiarySystemBackgroundColor()));
        if let Some(label) = strip.titleLabel() {
            label.setNumberOfLines(2);
            label.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
            unsafe {
                label.setFont(Some(&UIFont::systemFontOfSize(16.)));
            }
        }
        let layout = UIStackView::new(self.mtm());
        for (stack, gap) in [(&layout, 8.), (&s.rows, 6.)] {
            stack.setAxis(UILayoutConstraintAxis::Vertical);
            stack.setSpacing(gap);
        }
        s.rows.setDistribution(UIStackViewDistribution::FillEqually);
        layout.setTranslatesAutoresizingMaskIntoConstraints(false);
        layout.addArrangedSubview(strip);
        layout.addArrangedSubview(&s.rows);
        view.addSubview(&layout);
        let height = view.heightAnchor().constraintEqualToConstant(268.);
        height.setPriority(UILayoutPriorityDefaultHigh);
        for constraint in [
            height,
            strip.heightAnchor().constraintEqualToConstant(54.),
            layout
                .leadingAnchor()
                .constraintEqualToAnchor_constant(&view.leadingAnchor(), 6.),
            layout
                .trailingAnchor()
                .constraintEqualToAnchor_constant(&view.trailingAnchor(), -6.),
            layout
                .topAnchor()
                .constraintEqualToAnchor_constant(&view.topAnchor(), 6.),
            layout
                .bottomAnchor()
                .constraintEqualToAnchor_constant(&view.bottomAnchor(), -6.),
        ] {
            constraint.setActive(true);
        }
        unsafe {
            strip.layer().setCornerRadius(14.);
            strip.addTarget_action_forControlEvents(
                Some(self),
                sel!(chimeArm),
                UIControlEvents::TouchDown,
            );
            strip.addTarget_action_forControlEvents(
                Some(self),
                sel!(chimeInsert),
                UIControlEvents::TouchUpInside,
            );
            strip.addTarget_action_forControlEvents(
                Some(self),
                sel!(chimeCancel),
                UIControlEvents::TouchCancel | UIControlEvents::TouchUpOutside,
            );
        }
        self.build_rows();
    }

    fn build_rows(&self) {
        let s = self.ivars();
        for row in s.rows.arrangedSubviews().to_vec() {
            row.removeFromSuperview();
        }
        let keys = s.keys.borrow();
        let lines = if keys.numbers {
            ["1234567890", "-/:;()$&@", ".,?!'#+"]
        } else {
            ["qwertyuiop", "asdfghjkl", "zxcvbnm"]
        };
        for (index, line) in lines.iter().enumerate() {
            let mut labels: Vec<_> = line
                .chars()
                .map(|c| {
                    if keys.upper {
                        c.to_ascii_uppercase()
                    } else {
                        c
                    }
                    .to_string()
                })
                .collect();
            if index == 2 {
                labels.insert(0, if keys.numbers { "ABC" } else { "⇧" }.into());
                labels.push("⌫".into());
            }
            self.row(labels.iter().map(String::as_str));
        }
        self.row([
            "🌐",
            if keys.numbers { "ABC" } else { "123" },
            if *s.chinese.borrow() {
                "空格"
            } else {
                "Space"
            },
            "，",
            "。",
            "↵",
        ]);
    }

    fn row<'a>(&self, keys: impl IntoIterator<Item = &'a str>) {
        let row = UIStackView::new(self.mtm());
        row.setDistribution(UIStackViewDistribution::FillEqually);
        row.setSpacing(4.);
        for key in keys {
            let b = UIButton::buttonWithType(UIButtonType::System, self.mtm());
            b.setTitle_forState(Some(&NSString::from_str(key)), UIControlState::Normal);
            b.setBackgroundColor(Some(&UIColor::systemBackgroundColor()));
            unsafe {
                b.setTintColor(Some(&UIColor::labelColor()));
                b.layer().setCornerRadius(7.);
                if let Some(label) = b.titleLabel() {
                    label.setFont(Some(&UIFont::systemFontOfSize(
                        if key.chars().count() > 1 { 14. } else { 19. },
                    )));
                }
                if key == "🌐" {
                    b.setAccessibilityLabel(
                        Some(&NSString::from_str(if *self.ivars().chinese.borrow() {
                            "切换键盘"
                        } else {
                            "Next keyboard"
                        })),
                        self.mtm(),
                    );
                    b.addTarget_action_forControlEvents(
                        Some(self),
                        sel!(handleInputModeListFromView:withEvent:),
                        UIControlEvents::AllTouchEvents,
                    );
                } else {
                    b.addTarget_action_forControlEvents(
                        Some(self),
                        sel!(chimeKey:),
                        UIControlEvents::TouchUpInside,
                    );
                }
            }
            row.addArrangedSubview(&b);
        }
        self.ivars().rows.addArrangedSubview(&row);
    }
}
