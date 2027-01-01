use crate::{
    candidate::Inbox,
    group,
    ipc::{self, Bus},
    keys::{Key, Keys},
    rime,
    session::{load_dictionary, TypingSession},
};
use chimein_core::typing::{TypingMode, TypingOutcome, UserDictionaryConfig};
use block2::RcBlock;
use objc2::{
    define_class, msg_send,
    rc::{Allocated, Retained, Weak},
    runtime::AnyObject,
    sel, ClassType, DefinedClass, MainThreadMarker, MainThreadOnly,
};
use objc2_foundation::{NSBundle, NSLocale, NSString, NSTimer};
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
    chinese: bool,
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
                chinese: NSLocale::preferredLanguages()
                    .firstObject()
                    .is_some_and(|v| v.to_string().starts_with("zh")),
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
            let _ = bus.publish_handshake(&ipc::keyboard_handshake(true));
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
        let proxy = self.textDocumentProxy();
        if label == "⇧" {
            session.on_shift_down();
            if session.on_shift_up() {
                self.ivars().chinese = session.mode() == TypingMode::Chinese;
                return true;
            }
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
            TypingOutcome::Cancelled => true,
            TypingOutcome::Composing(state) => {
                let preview = if state.candidates.is_empty() {
                    state.preedit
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
                self.ivars()
                    .strip
                    .setTitle_forState(Some(&NSString::from_str(&preview)), UIControlState::Normal);
                true
            }
            TypingOutcome::Commit { text, next } => {
                proxy.insertText(&NSString::from_str(&text));
                if let Some(state) = next {
                    self.ivars().strip.setTitle_forState(
                        Some(&NSString::from_str(&state.preedit)),
                        UIControlState::Normal,
                    );
                }
                true
            }
        }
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
        let strip = &self.ivars().strip;
        strip.setEnabled(false);
        strip.setTitle_forState(None, UIControlState::Normal);
    }

    fn refresh(&self) {
        let Some(doc) = self.document() else {
            self.clear();
            return;
        };
        let s = self.ivars();
        let result = {
            let mut inbox = s.inbox.borrow_mut();
            match &*inbox {
                Some(inbox) => inbox.preview(),
                None => Inbox::open().and_then(|opened| inbox.insert(opened).preview()),
            }
        };
        let title = match &result {
            Ok(Some(item)) => format!(
                "{} · {}s  {}",
                if s.chinese { "插入" } else { "Insert" },
                item.remaining(),
                item.text
            ),
            Ok(None) => if s.chinese {
                "在 ChimeIn 中点「提供给键盘」"
            } else {
                "Tap Share with keyboard in ChimeIn"
            }
            .into(),
            Err(_) => if s.chinese {
                "无法读取候选，请返回 ChimeIn 重试"
            } else {
                "Unavailable · Retry in ChimeIn"
            }
            .into(),
        };
        let item = result.ok().flatten();
        s.strip.setEnabled(item.is_some());
        s.keys.borrow_mut().show(item.map(|i| (doc, i)));
        s.strip
            .setTitle_forState(Some(&NSString::from_str(&title)), UIControlState::Normal);
    }

    fn try_insert(&self) {
        let Some(doc) = self.document() else {
            return;
        };
        let Some(item) = self.ivars().keys.borrow_mut().take(&doc) else {
            return;
        };
        self.clear();
        let claimed = self
            .ivars()
            .inbox
            .borrow()
            .as_ref()
            .is_some_and(|inbox| inbox.claim(&item).unwrap_or(false));
        if claimed && self.document().as_ref() == Some(&doc) && item.remaining() > 0 {
            self.textDocumentProxy()
                .insertText(&NSString::from_str(&item.text));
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
            if s.chinese { "空格" } else { "Space" },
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
                        Some(&NSString::from_str(if self.ivars().chinese {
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
