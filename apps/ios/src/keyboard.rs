use crate::{
    candidate::Inbox,
    group,
    ipc::{self, Bus, Role},
    keys::{Key, Keys},
    layout::{self, LayoutAction, LayoutState},
    marked::{MarkedCleanup, MarkedSession},
    notify,
    palette::KeyboardPalette,
    rime,
    session::{load_dictionary, TypingSession},
    space::{SpaceEffect, SpaceGesture},
    voice::{VoiceEffect, VoiceLoop, VoicePhase},
    voice_punct,
    warm::{self, VoiceCommand, VoiceSessionTicket},
};
use block2::RcBlock;
use chimein_core::typing::{
    CandidateSource, CompositionState, KeyInput, TypingMode, TypingOutcome, UserDictionaryConfig,
};
use dispatch2::DispatchQueue;
use objc2::{
    define_class, msg_send,
    rc::{Allocated, Retained, Weak},
    runtime::{AnyClass, AnyObject, Bool},
    sel, ClassType, DefinedClass, MainThreadMarker, MainThreadOnly,
};
use objc2_foundation::{
    NSBundle, NSDictionary, NSLocale, NSRange, NSString, NSTimer, NSURL, NSUUID,
};
use objc2_ui_kit::{UITraitEnvironment, *};
use std::{
    cell::RefCell,
    ffi::{c_char, c_int},
};

extern "C" {
    fn NSExtensionMain(argc: c_int, argv: *mut *mut c_char) -> c_int;
}

thread_local! {
    static KEYBOARD: RefCell<Option<Weak<Controller>>> = const { RefCell::new(None) };
}

fn on_warm_state() {
    DispatchQueue::main().exec_async(|| {
        let controller = KEYBOARD.with_borrow(|slot| slot.as_ref().and_then(Weak::load));
        if let Some(controller) = controller {
            controller.refresh();
        }
    });
}

fn open_failed_banner(chinese: bool) -> &'static str {
    if chinese {
        "无法打开茶米输入法，请从主屏幕打开后再试"
    } else {
        "Could not open ChimeIn. Open it from the Home Screen and try again."
    }
}

fn show_open_failure() {
    let controller = KEYBOARD.with_borrow(|slot| slot.as_ref().and_then(Weak::load));
    let Some(controller) = controller else {
        return;
    };
    let chinese = controller.ivars().layout.borrow().chinese;
    *controller.ivars().space_banner.borrow_mut() = Some(open_failed_banner(chinese).into());
    controller.refresh();
}

fn voice_session_nsurl(request_id: uuid::Uuid) -> Option<Retained<NSURL>> {
    NSURL::URLWithString(&NSString::from_str(&warm::voice_session_url(request_id)))
}

fn retained_responder(controller: &Controller) -> Option<Retained<AnyObject>> {
    unsafe { Retained::retain(controller as *const Controller as *mut AnyObject) }
}

#[no_mangle]
extern "C" fn keyboard_main(argc: c_int, argv: *mut *mut c_char) -> c_int {
    Controller::class();
    // Register the named principal class before Foundation resolves Info.plist.
    unsafe { NSExtensionMain(argc, argv) }
}

struct State {
    rows: Retained<UIStackView>,
    strip: Retained<UIStackView>,
    status: Retained<UIButton>,
    candidates: Retained<UIScrollView>,
    candidate_row: Retained<UIStackView>,
    page: Retained<UIButton>,
    page_prev: Retained<UIButton>,
    timer: RefCell<Option<Retained<NSTimer>>>,
    delete_timer: RefCell<Option<Retained<NSTimer>>>,
    keys: RefCell<Keys>,
    inbox: RefCell<Option<Inbox>>,
    session: RefCell<TypingSession>,
    marked: RefCell<MarkedSession>,
    layout: RefCell<LayoutState>,
    voice_loop: RefCell<VoiceLoop>,
    composition: RefCell<Option<CompositionState>>,
    space: RefCell<SpaceGesture>,
    space_timer: RefCell<Option<Retained<NSTimer>>>,
    space_banner: RefCell<Option<String>>,
    space_key: RefCell<Option<Retained<UIButton>>>,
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
            let chinese = NSLocale::preferredLanguages()
                .firstObject()
                .is_some_and(|v| v.to_string().starts_with("zh"));
            let this = this.set_ivars(State {
                rows: UIStackView::new(mtm),
                strip: UIStackView::new(mtm),
                status: UIButton::buttonWithType(UIButtonType::System, mtm),
                candidates: UIScrollView::new(mtm),
                candidate_row: UIStackView::new(mtm),
                page: UIButton::buttonWithType(UIButtonType::System, mtm),
                page_prev: UIButton::buttonWithType(UIButtonType::System, mtm),
                timer: RefCell::default(),
                delete_timer: RefCell::default(),
                keys: RefCell::default(),
                inbox: RefCell::default(),
                session: RefCell::new(TypingSession::new(Default::default())),
                marked: RefCell::default(),
                layout: RefCell::new(LayoutState {
                    chinese,
                    ..LayoutState::default()
                }),
                voice_loop: RefCell::default(),
                composition: RefCell::default(),
                space: RefCell::default(),
                space_timer: RefCell::default(),
                space_banner: RefCell::default(),
                space_key: RefCell::default(),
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
            KEYBOARD.with_borrow_mut(|slot| *slot = Some(Weak::new(self)));
            notify::observe_state(on_warm_state);
        }
        #[unsafe(method(viewDidAppear:))]
        fn appear(&self, animated: bool) {
            unsafe {
                let _: () = msg_send![super(self),viewDidAppear:animated];
            }
            if !self.ivars().session.borrow().ready() {
                self.open_shared_ime();
            }
            self.apply_palette();
            self.build_rows();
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
            self.stop_delete_repeat();
            self.stop_space_timer();
            self.cancel_space_session();
            self.clear();
            self.ivars().session.borrow_mut().close_rime();
            unsafe {
                let _: () = msg_send![super(self),viewWillDisappear:animated];
            }
        }
        #[unsafe(method(traitCollectionDidChange:))]
        fn traits_changed(&self, previous: Option<&UITraitCollection>) {
            unsafe {
                let _: () = msg_send![super(self), traitCollectionDidChange: previous];
            }
            self.apply_palette();
            self.build_rows();
            self.refresh();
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
            let cleanup = self.ivars().marked.borrow_mut().on_selection_changed();
            match cleanup {
                MarkedCleanup::Unmark => {
                    self.with_proxy_update(|| self.textDocumentProxy().unmarkText());
                    self.ivars().session.borrow_mut().reset();
                    *self.ivars().composition.borrow_mut() = None;
                }
                MarkedCleanup::None => {}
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
        #[unsafe(method(chimePage))]
        fn page(&self) {
            if self.ivars().marked.borrow().composing() {
                let outcome = self.ivars().session.borrow_mut().page(true);
                self.apply_ime_outcome(outcome);
            }
        }
        #[unsafe(method(chimePageUp))]
        fn page_up(&self) {
            if self.ivars().marked.borrow().composing() {
                let outcome = self.ivars().session.borrow_mut().page(false);
                self.apply_ime_outcome(outcome);
            }
        }
        #[unsafe(method(chimePick:))]
        fn pick(&self, button: &UIButton) {
            let index = button.tag() as usize;
            if !self.ivars().marked.borrow().composing() {
                return;
            }
            let outcome = self.ivars().session.borrow_mut().select_candidate(index);
            self.apply_ime_outcome(outcome);
        }
        #[unsafe(method(chimeDeleteDown))]
        fn delete_down(&self) {
            self.delete_once();
            self.start_delete_repeat();
        }
        #[unsafe(method(chimeDeleteUp))]
        fn delete_up(&self) {
            self.stop_delete_repeat();
        }
        #[unsafe(method(chimeKey:))]
        fn key(&self, button: &UIButton) {
            let Some(label) = button.currentTitle() else {
                return;
            };
            self.handle_label(&label.to_string());
        }
        #[unsafe(method(chimeSpaceDown:withEvent:))]
        fn space_down(&self, _button: &UIButton, event: &UIEvent) {
            self.on_space_down(event);
        }
        #[unsafe(method(chimeSpaceDrag:withEvent:))]
        fn space_drag(&self, _button: &UIButton, event: &UIEvent) {
            self.on_space_drag(event);
        }
        #[unsafe(method(chimeSpaceUp))]
        fn space_up(&self) {
            self.on_space_up();
        }
        #[unsafe(method(chimeSpaceCancel))]
        fn space_cancel(&self) {
            self.cancel_space_session();
            self.refresh();
        }
    }
);

impl Controller {
    fn palette(&self) -> KeyboardPalette {
        let dark = self.view().is_some_and(|view| unsafe {
            view.traitCollection().userInterfaceStyle() == UIUserInterfaceStyle::Dark
        });
        KeyboardPalette::for_dark(dark)
    }

    fn color(hex: u32) -> Retained<UIColor> {
        let channel = |shift: u32| ((hex >> shift) & 0xff) as f64 / 255.0;
        UIColor::colorWithRed_green_blue_alpha(channel(16), channel(8), channel(0), 1.0)
    }

    fn apply_palette(&self) {
        let palette = self.palette();
        if let Some(view) = self.view() {
            view.setBackgroundColor(Some(&Self::color(palette.canvas)));
        }
        let s = self.ivars();
        s.status
            .setBackgroundColor(Some(&Self::color(palette.candidate)));
        s.candidates
            .setBackgroundColor(Some(&Self::color(palette.candidate)));
        s.page
            .setBackgroundColor(Some(&Self::color(palette.function_key)));
        s.page_prev
            .setBackgroundColor(Some(&Self::color(palette.function_key)));
        s.status
            .setTitleColor_forState(Some(&Self::color(palette.text)), UIControlState::Normal);
        s.page
            .setTitleColor_forState(Some(&Self::color(palette.accent)), UIControlState::Normal);
        s.page_prev
            .setTitleColor_forState(Some(&Self::color(palette.accent)), UIControlState::Normal);
    }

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
        let mut session = self.ivars().session.borrow_mut();
        let _ = session.open_rime(config, dictionary);
        session.set_mode(if self.ivars().layout.borrow().chinese {
            TypingMode::Chinese
        } else {
            TypingMode::English
        });
    }

    fn host_model_ready(&self) -> bool {
        group::shared_root()
            .ok()
            .and_then(|root| Bus::open(&root).ok())
            .and_then(|bus| bus.read_handshake(Role::Host).ok().flatten())
            .is_some_and(|handshake| handshake.model_ready)
    }

    fn handle_label(&self, label: &str) {
        let layout_action = self.ivars().layout.borrow_mut().apply_control(label);
        match layout_action {
            LayoutAction::Relayout => {
                self.build_rows();
                return;
            }
            LayoutAction::ToggleMode => {
                let want_chinese = self.ivars().layout.borrow().chinese;
                if self.ivars().marked.borrow().composing() {
                    let raw = self.ivars().session.borrow_mut().commit_raw();
                    if let Some(text) = raw {
                        self.apply_ime_outcome(TypingOutcome::Commit { text, next: None });
                    } else {
                        self.clear_composition();
                    }
                }
                self.ivars().session.borrow_mut().set_mode(if want_chinese {
                    TypingMode::Chinese
                } else {
                    TypingMode::English
                });
                self.build_rows();
                self.refresh();
                return;
            }
            LayoutAction::None => {}
        }
        if self.type_with_ime(label) {
            return;
        }
        let proxy = self.textDocumentProxy();
        let action = self
            .ivars()
            .keys
            .borrow_mut()
            .type_key(label, proxy.returnKeyType() == UIReturnKeyType::Default);
        match action {
            Key::Insert(value) => {
                proxy.insertText(&NSString::from_str(value));
                if self
                    .ivars()
                    .layout
                    .borrow_mut()
                    .consume_shift_after_letter()
                {
                    self.build_rows();
                }
            }
            Key::Delete => proxy.deleteBackward(),
            Key::Layout => self.build_rows(),
            Key::Ignore => (),
        }
    }

    fn type_with_ime(&self, label: &str) -> bool {
        let mut session = self.ivars().session.borrow_mut();
        if !session.ready() {
            return false;
        }
        if session.mode() == TypingMode::English {
            return false;
        }
        if self.ivars().marked.borrow().composing() && layout::interrupts_composition(label) {
            let highlighted = self
                .ivars()
                .composition
                .borrow()
                .as_ref()
                .map(|state| state.highlighted_index)
                .unwrap_or(0);
            let outcome = session.select_candidate(highlighted);
            match outcome {
                TypingOutcome::Commit {
                    text,
                    next: Some(_),
                } => {
                    // A partial commit leaves the rest of the Pinyin marked. Finish
                    // that continuation before the punctuation is inserted.
                    let raw = session.commit_raw();
                    drop(session);
                    self.apply_ime_outcome(TypingOutcome::Commit { text, next: None });
                    if let Some(raw) = raw {
                        self.apply_ime_outcome(TypingOutcome::Commit {
                            text: raw,
                            next: None,
                        });
                    }
                }
                TypingOutcome::Commit { .. } => {
                    drop(session);
                    self.apply_ime_outcome(outcome);
                }
                _ => {
                    let raw = session.commit_raw();
                    drop(session);
                    if let Some(text) = raw {
                        self.apply_ime_outcome(TypingOutcome::Commit { text, next: None });
                    }
                }
            }
            if self.ivars().marked.borrow().composing() {
                self.clear_composition();
            }
            return false;
        }
        if label == "↵" && self.ivars().marked.borrow().composing() {
            let raw = session.commit_raw();
            drop(session);
            if let Some(text) = raw {
                self.apply_ime_outcome(TypingOutcome::Commit { text, next: None });
            } else {
                self.clear_composition();
            }
            return true;
        }
        let outcome = match label {
            "⌫" => session.process_key(KeyInput::Backspace),
            "Space" | "空格" => session.process_key(KeyInput::Space),
            "↵" => session.process_key(KeyInput::Enter),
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
            TypingOutcome::Cancelled => self.clear_composition(),
            TypingOutcome::Composing(state) => self.show_composition(&state),
            TypingOutcome::Commit { text, next } => {
                self.with_proxy_update(|| {
                    proxy.unmarkText();
                    proxy.insertText(&NSString::from_str(&text));
                });
                if let Some(state) = next {
                    self.show_composition(&state);
                } else {
                    self.ivars().marked.borrow_mut().set_composing(false);
                    *self.ivars().composition.borrow_mut() = None;
                }
            }
        }
    }

    fn with_proxy_update(&self, update: impl FnOnce()) {
        self.ivars().marked.borrow_mut().begin_proxy_update();
        update();
        self.ivars().marked.borrow_mut().end_proxy_update();
    }

    fn show_composition(&self, state: &CompositionState) {
        let marked = NSString::from_str(&state.preedit);
        let caret = state.caret_utf16.min(state.preedit.encode_utf16().count());
        self.with_proxy_update(|| {
            self.textDocumentProxy()
                .setMarkedText_selectedRange(&marked, NSRange::new(caret, 0));
        });
        self.ivars().marked.borrow_mut().set_composing(true);
        *self.ivars().composition.borrow_mut() = Some(state.clone());
        self.render_candidates(state);
    }

    fn render_candidates(&self, state: &CompositionState) {
        let s = self.ivars();
        for child in s.candidate_row.arrangedSubviews().to_vec() {
            child.removeFromSuperview();
        }
        let palette = self.palette();
        s.status.setHidden(true);
        s.candidates.setHidden(false);
        s.page_prev.setHidden(state.page_no == 0);
        s.page_prev.setEnabled(state.page_no > 0);
        s.page.setHidden(!state.has_more);
        s.page.setEnabled(state.has_more);
        for (index, candidate) in state.candidates.iter().enumerate() {
            let personal = candidate.source == CandidateSource::PersonalDictionary;
            let title = layout::candidate_label(index, &candidate.text, personal);
            let button = UIButton::buttonWithType(UIButtonType::System, self.mtm());
            button.setTitle_forState(Some(&NSString::from_str(&title)), UIControlState::Normal);
            let highlighted = index == state.highlighted_index;
            button.setBackgroundColor(Some(&Self::color(if highlighted {
                palette.candidate_highlight
            } else {
                palette.candidate
            })));
            unsafe {
                button.setTitleColor_forState(
                    Some(&Self::color(if highlighted {
                        palette.candidate_highlight_text
                    } else {
                        palette.text
                    })),
                    UIControlState::Normal,
                );
                button.setTag(index as isize);
                button.layer().setCornerRadius(7.);
                if let Some(label) = button.titleLabel() {
                    label.setFont(Some(&UIFont::systemFontOfSize(16.)));
                }
                button.addTarget_action_forControlEvents(
                    Some(self),
                    sel!(chimePick:),
                    UIControlEvents::TouchUpInside,
                );
            }
            s.candidate_row.addArrangedSubview(&button);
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
        // The generated binding is non-null, but UIKit returns nil until this
        // extension is connected to its host. traitCollectionDidChange runs in
        // that window, and a nil retain aborts the keyboard process.
        let identifier: Option<Retained<NSUUID>> = unsafe { msg_send![&*p, documentIdentifier] };
        let identifier = identifier?;
        Some(identifier.UUIDString().to_string())
    }

    fn clear_composition(&self) {
        if self.ivars().marked.borrow().updating_proxy() {
            return;
        }
        if self.ivars().marked.borrow().composing() {
            self.with_proxy_update(|| self.textDocumentProxy().unmarkText());
        }
        self.ivars().marked.borrow_mut().set_composing(false);
        *self.ivars().composition.borrow_mut() = None;
        self.ivars().session.borrow_mut().reset();
    }

    fn clear(&self) {
        self.ivars().keys.borrow_mut().show(None);
        self.ivars().voice_loop.borrow_mut().on_field_changed();
        let cleanup = self.ivars().marked.borrow_mut().on_focus_lost();
        match cleanup {
            MarkedCleanup::Unmark => {
                self.with_proxy_update(|| self.textDocumentProxy().unmarkText());
                self.ivars().session.borrow_mut().reset();
            }
            MarkedCleanup::None => {
                if !self.ivars().marked.borrow().updating_proxy() {
                    self.ivars().session.borrow_mut().reset();
                }
            }
        }
        *self.ivars().composition.borrow_mut() = None;
        self.show_status("", false);
    }

    fn warm_state(&self) -> Option<warm::WarmSessionState> {
        group::shared_root()
            .ok()
            .and_then(|root| Bus::open(&root).ok())
            .and_then(|bus| bus.read_warm_state().ok().flatten())
    }

    fn warm_ready(&self) -> bool {
        self.warm_state()
            .is_some_and(|state| warm::warm_session_ready(&state, warm::now_ms()))
    }

    fn warm_startable(&self) -> bool {
        self.warm_state()
            .is_some_and(|state| warm::warm_session_startable(&state, warm::now_ms()))
    }

    fn touch_y(event: &UIEvent, view: Option<Retained<UIView>>) -> i32 {
        event
            .allTouches()
            .and_then(|touches| touches.anyObject())
            .map(|touch| touch.locationInView(view.as_deref()).y as i32)
            .unwrap_or(0)
    }

    fn haptic(&self) {
        let generator = UIImpactFeedbackGenerator::new(self.mtm());
        generator.prepare();
        generator.impactOccurred();
    }

    fn stop_space_timer(&self) {
        if let Some(timer) = self.ivars().space_timer.take() {
            timer.invalidate();
        }
    }

    fn on_space_down(&self, event: &UIEvent) {
        self.stop_space_timer();
        let composing = self.ivars().marked.borrow().composing();
        let y = Self::touch_y(event, self.view());
        let _ = self
            .ivars()
            .space
            .borrow_mut()
            .on_down(warm::now_ms(), composing, y);
        if composing {
            return;
        }
        let weak = Weak::new(self);
        let block = RcBlock::new(move |_| {
            if let Some(controller) = weak.load() {
                controller.on_space_hold();
            }
        });
        let timer =
            unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(0.05, true, &block) };
        *self.ivars().space_timer.borrow_mut() = Some(timer);
    }

    fn on_space_hold(&self) {
        let effect = self.ivars().space.borrow_mut().on_hold(
            warm::now_ms(),
            self.hasFullAccess(),
            self.host_model_ready(),
            self.warm_ready(),
            self.warm_startable(),
        );
        if matches!(effect, SpaceEffect::None) {
            return;
        }
        self.stop_space_timer();
        if SpaceGesture::should_haptic_after(&effect) {
            self.haptic();
        }
        self.apply_space_effect(effect);
        self.paint_space_key();
        self.refresh();
    }

    fn on_space_drag(&self, event: &UIEvent) {
        let y = Self::touch_y(event, self.view());
        let _ = self.ivars().space.borrow_mut().on_swipe(y);
        if matches!(
            self.ivars().space.borrow().phase(),
            crate::space::SpacePhase::Listening { .. }
        ) {
            let chinese = self.ivars().layout.borrow().chinese;
            let armed = self.ivars().space.borrow().cancel_armed();
            *self.ivars().space_banner.borrow_mut() = Some(if armed {
                if chinese {
                    "松手取消".into()
                } else {
                    "Release to cancel".into()
                }
            } else if chinese {
                "松手结束 · 上滑取消".into()
            } else {
                "Release to finish · Slide up to cancel".into()
            });
            self.paint_space_key();
            self.refresh();
        }
    }

    fn on_space_up(&self) {
        self.stop_space_timer();
        if matches!(
            self.ivars().space.borrow().phase(),
            crate::space::SpacePhase::Down { .. }
        ) {
            self.on_space_hold();
        }
        let effect = self.ivars().space.borrow_mut().on_up(warm::now_ms());
        match effect {
            SpaceEffect::ShortPress => self.handle_label(if self.ivars().layout.borrow().chinese {
                "空格"
            } else {
                "Space"
            }),
            other => self.apply_space_effect(other),
        }
        self.paint_space_key();
        self.refresh();
    }

    fn cancel_space_session(&self) {
        self.stop_space_timer();
        let effect = self.ivars().space.borrow_mut().cancel();
        self.apply_space_effect(effect);
        self.paint_space_key();
    }

    fn paint_space_key(&self) {
        let Some(button) = self.ivars().space_key.borrow().clone() else {
            return;
        };
        let chinese = self.ivars().layout.borrow().chinese;
        let listening = matches!(
            self.ivars().space.borrow().phase(),
            crate::space::SpacePhase::Listening { .. }
        );
        let cancel_armed = self.ivars().space.borrow().cancel_armed();
        let palette = self.palette();
        let copy = crate::space::space_key_copy(chinese, listening, cancel_armed);
        button.setTitle_forState(
            Some(&NSString::from_str(copy.title)),
            UIControlState::Normal,
        );
        let fill = if listening {
            palette.voice
        } else {
            palette.function_key
        };
        let ink = if listening {
            palette.voice_text
        } else {
            palette.text
        };
        button.setBackgroundColor(Some(&Self::color(fill)));
        button.setTitleColor_forState(Some(&Self::color(ink)), UIControlState::Normal);
        unsafe {
            button.setTintColor(Some(&Self::color(ink)));
        }
        if listening {
            button.setImage_forState(None, UIControlState::Normal);
        } else if let Some(image) = UIImage::systemImageNamed(&NSString::from_str("mic.fill")) {
            button.setImage_forState(Some(&image), UIControlState::Normal);
        }
        button.setAccessibilityLabel(
            Some(&NSString::from_str(copy.accessibility_label)),
            self.mtm(),
        );
    }

    fn apply_space_effect(&self, effect: SpaceEffect) {
        let chinese = self.ivars().layout.borrow().chinese;
        match effect {
            SpaceEffect::None | SpaceEffect::ShortPress => {}
            SpaceEffect::NeedAccess => {
                if let Some(id) = self.ivars().voice_loop.borrow_mut().mark_needs_access() {
                    self.cancel_voice_request(id);
                }
                if !self.ivars().voice_loop.borrow().has_ready_result() {
                    *self.ivars().space_banner.borrow_mut() = Some(if chinese {
                        "请在系统设置中开启完全访问：设置 → 通用 → 键盘 → 键盘 → 茶米输入法".into()
                    } else {
                        "Turn on Full Access in Settings → General → Keyboard → Keyboards → ChimeIn"
                            .into()
                    });
                }
            }
            SpaceEffect::NeedModel => {
                if let Some(id) = self.ivars().voice_loop.borrow_mut().mark_needs_model() {
                    self.cancel_voice_request(id);
                }
                if !self.ivars().voice_loop.borrow().has_ready_result() {
                    let opened = self.open_host_for_model();
                    *self.ivars().space_banner.borrow_mut() = Some(if opened {
                        if chinese {
                            "请打开茶米输入法下载本机模型 · 离线打字仍可用".into()
                        } else {
                            "Open ChimeIn to download a local model · Typing still works".into()
                        }
                    } else {
                        open_failed_banner(chinese).into()
                    });
                }
            }
            SpaceEffect::Busy => {
                *self.ivars().space_banner.borrow_mut() = Some(if chinese {
                    "上一句还在识别，请稍后再按住空格".into()
                } else {
                    "Still transcribing. Hold Space again in a moment.".into()
                });
            }
            SpaceEffect::Start { request_id } => {
                if self.ivars().voice_loop.borrow().has_ready_result() {
                    *self.ivars().space.borrow_mut() = SpaceGesture::default();
                    return;
                }
                if let VoicePhase::Requested { id, .. } = self.ivars().voice_loop.borrow().phase() {
                    if *id != request_id {
                        self.cancel_voice_request(*id);
                    }
                }
                let published = group::shared_root().ok().and_then(|root| {
                    let bus = Bus::open(&root).ok()?;
                    bus.request_voice_with_id(request_id).ok()?;
                    if bus
                        .publish_command(VoiceCommand::Start { request_id })
                        .is_err()
                    {
                        let _ = bus.complete_voice(request_id, ipc::VoiceStatus::Cancelled, None);
                        return None;
                    }
                    Some(())
                });
                if published.is_none() {
                    *self.ivars().space.borrow_mut() = SpaceGesture::default();
                    *self.ivars().voice_loop.borrow_mut() = VoiceLoop::default();
                    *self.ivars().space_banner.borrow_mut() = Some(if chinese {
                        "无法开始听写，请重试".into()
                    } else {
                        "Could not start dictation. Try again.".into()
                    });
                    return;
                }
                notify::post_command();
                let _ = self
                    .ivars()
                    .voice_loop
                    .borrow_mut()
                    .begin_bound_request(request_id, self.document());
                *self.ivars().space_banner.borrow_mut() = Some(if chinese {
                    "松手结束 · 上滑取消".into()
                } else {
                    "Release to finish · Slide up to cancel".into()
                });
            }
            SpaceEffect::Stop { request_id } => {
                if let Ok(root) = group::shared_root() {
                    if let Ok(bus) = Bus::open(&root) {
                        let _ = bus.publish_command(VoiceCommand::Stop { request_id });
                    }
                }
                notify::post_command();
                *self.ivars().space_banner.borrow_mut() = Some(if chinese {
                    "本机识别中…".into()
                } else {
                    "Transcribing on this iPhone…".into()
                });
            }
            SpaceEffect::Cancel { request_id } => {
                if let Ok(root) = group::shared_root() {
                    if let Ok(bus) = Bus::open(&root) {
                        let _ = bus.publish_command(VoiceCommand::Cancel { request_id });
                        let _ = bus.complete_voice(request_id, ipc::VoiceStatus::Cancelled, None);
                    }
                }
                notify::post_command();
                *self.ivars().voice_loop.borrow_mut() = VoiceLoop::default();
                *self.ivars().space_banner.borrow_mut() = None;
            }
            SpaceEffect::OpenHost { request_id } => {
                if let Ok(root) = group::shared_root() {
                    if let Ok(bus) = Bus::open(&root) {
                        let ticket = VoiceSessionTicket {
                            version: ipc::PROTOCOL_VERSION,
                            request_id,
                            source: warm::VOICE_SESSION_SOURCE.into(),
                            created_at_ms: warm::now_ms(),
                        };
                        let _ = bus.publish_launch_ticket(&ticket);
                    }
                }
                let opened = self.open_voice_session(request_id);
                *self.ivars().space_banner.borrow_mut() = Some(if opened {
                    if chinese {
                        "正在打开茶米输入法以开启免跳转语音，完成后请切回原 App".into()
                    } else {
                        "Opening ChimeIn to start jump-free dictation. Return here afterwards."
                            .into()
                    }
                } else {
                    open_failed_banner(chinese).into()
                });
            }
        }
    }

    fn cancel_voice_request(&self, id: uuid::Uuid) {
        if let Ok(root) = group::shared_root() {
            if let Ok(bus) = Bus::open(&root) {
                let _ = bus.complete_voice(id, ipc::VoiceStatus::Cancelled, None);
            }
        }
    }

    fn open_voice_session(&self, request_id: uuid::Uuid) -> bool {
        let Some(url) = voice_session_nsurl(request_id) else {
            return false;
        };
        self.open_host_url(&url)
    }

    fn open_host_for_model(&self) -> bool {
        // A fresh id opens the host without a launch ticket, so standby stays
        // off until a local model is installed.
        let Some(url) = voice_session_nsurl(uuid::Uuid::new_v4()) else {
            return false;
        };
        self.open_host_url(&url)
    }

    fn open_host_url(&self, url: &NSURL) -> bool {
        // Keyboard extensions cannot call UIApplication.sharedApplication or
        // NSExtensionContext openURL. Walk the responder chain and match the
        // receiver class: UIApplication and UIScene share the selector
        // `openURL:options:completionHandler:` with incompatible `options` types
        // (`NSDictionary` vs `nullable UISceneOpenExternalURLOptions`).
        let selector = sel!(openURL:options:completionHandler:);
        let app_class = AnyClass::get(c"UIApplication");
        let scene_class = AnyClass::get(c"UIScene");
        let mut scene_fallback: Option<Retained<AnyObject>> = None;
        let mut current = match retained_responder(self) {
            Some(current) => current,
            None => return false,
        };
        loop {
            let responds: bool = unsafe { msg_send![&*current, respondsToSelector: selector] };
            if responds {
                let is_app: bool = app_class
                    .map(|cls| unsafe { msg_send![&*current, isKindOfClass: cls] })
                    .unwrap_or(false);
                if is_app {
                    let options = NSDictionary::<AnyObject, AnyObject>::new();
                    let completion = RcBlock::new(|success: Bool| {
                        if success.as_bool() {
                            return;
                        }
                        DispatchQueue::main().exec_async(show_open_failure);
                    });
                    unsafe {
                        let _: () = msg_send![
                            &*current,
                            openURL: url,
                            options: &*options,
                            completionHandler: &*completion
                        ];
                    }
                    return true;
                }
                if scene_fallback.is_none() {
                    let is_scene: bool = scene_class
                        .map(|cls| unsafe { msg_send![&*current, isKindOfClass: cls] })
                        .unwrap_or(false);
                    if is_scene {
                        scene_fallback = Some(current.clone());
                    }
                }
            }
            let next: Option<Retained<AnyObject>> = unsafe { msg_send![&*current, nextResponder] };
            let Some(next) = next else {
                break;
            };
            current = next;
        }
        if let Some(scene) = scene_fallback {
            let options: Option<Retained<AnyObject>> =
                AnyClass::get(c"UISceneOpenExternalURLOptions")
                    .and_then(|cls| unsafe { msg_send![cls, new] });
            let completion = RcBlock::new(|success: Bool| {
                if success.as_bool() {
                    return;
                }
                DispatchQueue::main().exec_async(show_open_failure);
            });
            unsafe {
                let _: () = msg_send![
                    &*scene,
                    openURL: url,
                    options: options.as_deref(),
                    completionHandler: &*completion
                ];
            }
            return true;
        }
        false
    }

    fn refresh(&self) {
        // Host deploy now finishes after launch; retry until published artifacts exist.
        if !self.ivars().session.borrow().ready() {
            self.open_shared_ime();
        }
        if self.ivars().marked.borrow().composing() {
            if let Some(state) = self.ivars().composition.borrow().clone() {
                self.render_candidates(&state);
            }
            return;
        }
        let Some(doc) = self.document() else {
            self.clear();
            return;
        };
        self.poll_voice();
        if self.warm_ready()
            && matches!(
                self.ivars().space.borrow().phase(),
                crate::space::SpacePhase::Idle
            )
            && matches!(self.ivars().voice_loop.borrow().phase(), VoicePhase::Idle)
        {
            *self.ivars().space_banner.borrow_mut() = None;
        }
        if let Some(banner) = self.ivars().space_banner.borrow().clone() {
            if matches!(
                self.ivars().voice_loop.borrow().phase(),
                VoicePhase::Ready { .. }
            ) {
                *self.ivars().space_banner.borrow_mut() = None;
            } else {
                let cancelable = matches!(
                    self.ivars().space.borrow().phase(),
                    crate::space::SpacePhase::Listening { .. }
                ) || matches!(
                    self.ivars().voice_loop.borrow().phase(),
                    VoicePhase::Requested { .. }
                );
                self.show_status(&banner, cancelable);
                return;
            }
        }
        if matches!(
            self.ivars().voice_loop.borrow().phase(),
            VoicePhase::Ready { .. }
                | VoicePhase::Requested { .. }
                | VoicePhase::NeedsModel
                | VoicePhase::NeedsAccess
        ) {
            self.render_voice_status();
            return;
        }
        let chinese = self.ivars().layout.borrow().chinese;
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
                "长按空格说话"
            } else {
                "Hold Space to speak"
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
        let s = self.ivars();
        s.keys
            .borrow_mut()
            .show(item.as_ref().map(|i| (doc, i.clone())));
        self.show_status(&title, item.is_some());
    }

    fn poll_voice(&self) {
        if !self.hasFullAccess() {
            return;
        }
        let Ok(root) = group::shared_root() else {
            return;
        };
        let Ok(bus) = Bus::open(&root) else {
            return;
        };
        let current = bus.expire_stale_voice().ok().flatten();
        let Some(voice) = current else {
            if matches!(
                self.ivars().voice_loop.borrow().phase(),
                VoicePhase::Requested { .. } | VoicePhase::Ready { .. }
            ) {
                let _ = self.ivars().voice_loop.borrow_mut().expire();
            }
            return;
        };
        match voice.status {
            ipc::VoiceStatus::Ready => {
                let fresh = ipc::voice_is_fresh(&voice);
                if let Some(text) = voice
                    .text
                    .as_ref()
                    .filter(|text| !text.trim().is_empty())
                    .cloned()
                {
                    let effect = self.ivars().voice_loop.borrow_mut().on_host_result(
                        voice.id,
                        text,
                        self.document().as_deref(),
                        fresh,
                    );
                    self.apply_voice_effect(effect);
                }
            }
            ipc::VoiceStatus::MissingModel => {
                *self.ivars().voice_loop.borrow_mut() = VoiceLoop::default();
                let _ =
                    self.ivars()
                        .voice_loop
                        .borrow_mut()
                        .on_voice_tap(true, false, self.document());
            }
            ipc::VoiceStatus::Cancelled | ipc::VoiceStatus::Failed => {
                *self.ivars().voice_loop.borrow_mut() = VoiceLoop::default();
                *self.ivars().space_banner.borrow_mut() = None;
            }
            ipc::VoiceStatus::Pending => {}
        }
    }

    fn render_voice_status(&self) {
        let chinese = self.ivars().layout.borrow().chinese;
        let title = match self.ivars().voice_loop.borrow().phase() {
            VoicePhase::NeedsAccess => {
                if chinese {
                    "请在系统设置中开启完全访问：设置 → 通用 → 键盘 → 键盘 → 茶米输入法"
                } else {
                    "Turn on Full Access in Settings → General → Keyboard → Keyboards → ChimeIn"
                }
            }
            VoicePhase::NeedsModel => {
                if chinese {
                    "请打开茶米输入法下载本机模型 · 离线打字仍可用"
                } else {
                    "Open ChimeIn to download a local model · Typing still works"
                }
            }
            VoicePhase::Requested { .. } => {
                if chinese {
                    "听写中 · 点这里取消"
                } else {
                    "Dictating · Tap here to cancel"
                }
            }
            VoicePhase::Ready { text, .. } => {
                return self.show_status(
                    &format!(
                        "{}  {}",
                        if chinese {
                            "插入听写"
                        } else {
                            "Insert dictation"
                        },
                        text
                    ),
                    true,
                );
            }
            _ => {
                if chinese {
                    "长按空格说话"
                } else {
                    "Hold Space to speak"
                }
            }
        };
        let cancelable = matches!(
            self.ivars().voice_loop.borrow().phase(),
            VoicePhase::Requested { .. }
        );
        self.show_status(title, cancelable);
    }

    fn show_status(&self, title: &str, enabled: bool) {
        let s = self.ivars();
        s.candidates.setHidden(true);
        s.page.setHidden(true);
        s.page_prev.setHidden(true);
        s.status.setHidden(false);
        s.status.setEnabled(enabled);
        s.status
            .setTitle_forState(Some(&NSString::from_str(title)), UIControlState::Normal);
    }

    fn cancel_active_dictation(&self) -> bool {
        if matches!(
            self.ivars().space.borrow().phase(),
            crate::space::SpacePhase::Listening { .. }
        ) {
            self.cancel_space_session();
            return true;
        }
        let VoicePhase::Requested { id, .. } = self.ivars().voice_loop.borrow().phase().clone()
        else {
            return false;
        };
        let effect = self.ivars().voice_loop.borrow_mut().on_voice_tap(
            self.hasFullAccess(),
            self.host_model_ready(),
            self.document(),
        );
        match effect {
            VoiceEffect::Cancel { id: cancel_id } => {
                self.apply_voice_effect(VoiceEffect::Cancel { id: cancel_id });
            }
            _ => self.cancel_voice_request(id),
        }
        *self.ivars().voice_loop.borrow_mut() = VoiceLoop::default();
        *self.ivars().space_banner.borrow_mut() = None;
        true
    }

    fn apply_voice_effect(&self, effect: VoiceEffect) {
        match effect {
            VoiceEffect::None | VoiceEffect::PublishRequest => {}
            VoiceEffect::Cancel { id } => {
                if let Ok(root) = group::shared_root() {
                    if let Ok(bus) = Bus::open(&root) {
                        let _ = bus.complete_voice(id, ipc::VoiceStatus::Cancelled, None);
                    }
                }
            }
            VoiceEffect::Insert { id, text } => {
                *self.ivars().space_banner.borrow_mut() = None;
                if self.document().is_some() {
                    let text = self.finished_voice_text(&text);
                    self.textDocumentProxy()
                        .insertText(&NSString::from_str(&text));
                    self.ivars().voice_loop.borrow_mut().mark_inserted(id);
                    if let Ok(root) = group::shared_root() {
                        if let Ok(bus) = Bus::open(&root) {
                            let _ = bus.complete_voice(id, ipc::VoiceStatus::Cancelled, None);
                        }
                    }
                }
            }
        }
    }

    fn try_insert(&self) {
        if self.cancel_active_dictation() {
            return;
        }
        if matches!(
            self.ivars().voice_loop.borrow().phase(),
            VoicePhase::Ready { .. }
        ) {
            let effect = self.ivars().voice_loop.borrow_mut().on_insert_tap();
            self.apply_voice_effect(effect);
            return;
        }
        if self.ivars().marked.borrow().composing() {
            let index = self
                .ivars()
                .composition
                .borrow()
                .as_ref()
                .map(|state| state.highlighted_index)
                .unwrap_or(0);
            let outcome = self.ivars().session.borrow_mut().select_candidate(index);
            self.apply_ime_outcome(outcome);
            return;
        }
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
        if claimed {
            self.cancel_ready_voice();
        }
        if claimed && self.document().as_ref() == Some(&doc) && item.remaining() > 0 {
            let text = self.finished_voice_text(&item.text);
            self.textDocumentProxy()
                .insertText(&NSString::from_str(&text));
        }
    }

    fn finished_voice_text(&self, text: &str) -> String {
        // document() already refused secure, password, and phone fields, so this
        // read never runs for those proxies.
        if self.document().is_none() {
            return voice_punct::finish_voice_text(text, false, None, None, 0);
        }
        let proxy = self.textDocumentProxy();
        let before = proxy
            .documentContextBeforeInput()
            .map(|value| value.to_string());
        let after = proxy
            .documentContextAfterInput()
            .map(|value| value.to_string());
        voice_punct::finish_voice_text(
            text,
            true,
            before.as_deref(),
            after.as_deref(),
            proxy.keyboardType().0,
        )
    }

    fn cancel_ready_voice(&self) {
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

    fn delete_once(&self) {
        self.handle_label("⌫");
    }

    fn start_delete_repeat(&self) {
        self.stop_delete_repeat();
        let weak = Weak::new(self);
        let block = RcBlock::new(move |_| {
            if let Some(controller) = weak.load() {
                controller.delete_once();
            }
        });
        let timer =
            unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(0.08, true, &block) };
        *self.ivars().delete_timer.borrow_mut() = Some(timer);
    }

    fn stop_delete_repeat(&self) {
        if let Some(timer) = self.ivars().delete_timer.take() {
            timer.invalidate();
        }
    }

    fn build(&self) {
        let view = self.view().unwrap();
        let s = self.ivars();
        s.strip.setAxis(UILayoutConstraintAxis::Horizontal);
        s.strip.setSpacing(6.);
        s.strip.setAlignment(UIStackViewAlignment::Fill);
        s.candidate_row.setAxis(UILayoutConstraintAxis::Horizontal);
        s.candidate_row.setSpacing(6.);
        s.candidates.setShowsHorizontalScrollIndicator(false);
        s.candidates.setAlwaysBounceHorizontal(true);
        s.candidate_row
            .setTranslatesAutoresizingMaskIntoConstraints(false);
        s.candidates.addSubview(&s.candidate_row);
        s.page
            .setTitle_forState(Some(&NSString::from_str("›")), UIControlState::Normal);
        s.page_prev
            .setTitle_forState(Some(&NSString::from_str("‹")), UIControlState::Normal);
        self.refresh_page_accessibility();
        s.page.setHidden(true);
        s.page_prev.setHidden(true);
        s.status
            .setContentHorizontalAlignment(UIControlContentHorizontalAlignment::Left);
        if let Some(label) = s.status.titleLabel() {
            label.setNumberOfLines(2);
            label.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
            unsafe {
                label.setFont(Some(&UIFont::systemFontOfSize(15.)));
            }
        }
        let layout = UIStackView::new(self.mtm());
        for (stack, gap) in [(&layout, 8.), (&s.rows, 6.)] {
            stack.setAxis(UILayoutConstraintAxis::Vertical);
            stack.setSpacing(gap);
        }
        s.rows.setDistribution(UIStackViewDistribution::FillEqually);
        layout.setTranslatesAutoresizingMaskIntoConstraints(false);
        s.strip.addArrangedSubview(&s.status);
        s.strip.addArrangedSubview(&s.candidates);
        s.strip.addArrangedSubview(&s.page_prev);
        s.strip.addArrangedSubview(&s.page);
        layout.addArrangedSubview(&s.strip);
        layout.addArrangedSubview(&s.rows);
        view.addSubview(&layout);
        let height = view.heightAnchor().constraintEqualToConstant(292.);
        height.setPriority(UILayoutPriorityDefaultHigh);
        for constraint in [
            height,
            s.strip.heightAnchor().constraintEqualToConstant(48.),
            s.page_prev.widthAnchor().constraintEqualToConstant(36.),
            s.page.widthAnchor().constraintEqualToConstant(36.),
            s.candidate_row
                .leadingAnchor()
                .constraintEqualToAnchor(&s.candidates.contentLayoutGuide().leadingAnchor()),
            s.candidate_row
                .trailingAnchor()
                .constraintEqualToAnchor(&s.candidates.contentLayoutGuide().trailingAnchor()),
            s.candidate_row
                .topAnchor()
                .constraintEqualToAnchor(&s.candidates.contentLayoutGuide().topAnchor()),
            s.candidate_row
                .bottomAnchor()
                .constraintEqualToAnchor(&s.candidates.contentLayoutGuide().bottomAnchor()),
            s.candidate_row
                .heightAnchor()
                .constraintEqualToAnchor(&s.candidates.frameLayoutGuide().heightAnchor()),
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
            for button in [&s.status, &s.page_prev, &s.page] {
                button.layer().setCornerRadius(10.);
            }
            s.status.addTarget_action_forControlEvents(
                Some(self),
                sel!(chimeArm),
                UIControlEvents::TouchDown,
            );
            s.status.addTarget_action_forControlEvents(
                Some(self),
                sel!(chimeInsert),
                UIControlEvents::TouchUpInside,
            );
            s.status.addTarget_action_forControlEvents(
                Some(self),
                sel!(chimeCancel),
                UIControlEvents::TouchCancel | UIControlEvents::TouchUpOutside,
            );
            s.page.addTarget_action_forControlEvents(
                Some(self),
                sel!(chimePage),
                UIControlEvents::TouchUpInside,
            );
            s.page_prev.addTarget_action_forControlEvents(
                Some(self),
                sel!(chimePageUp),
                UIControlEvents::TouchUpInside,
            );
        }
        self.apply_palette();
        self.build_rows();
    }

    fn refresh_page_accessibility(&self) {
        let chinese = self.ivars().layout.borrow().chinese;
        let s = self.ivars();
        s.page_prev.setAccessibilityLabel(
            Some(&NSString::from_str(if chinese {
                "上一页候选"
            } else {
                "Previous candidates"
            })),
            self.mtm(),
        );
        s.page.setAccessibilityLabel(
            Some(&NSString::from_str(if chinese {
                "下一页候选"
            } else {
                "Next candidates"
            })),
            self.mtm(),
        );
    }

    fn build_rows(&self) {
        self.refresh_page_accessibility();
        let s = self.ivars();
        for row in s.rows.arrangedSubviews().to_vec() {
            row.removeFromSuperview();
        }
        let state = *s.layout.borrow();
        for labels in layout::character_rows(state) {
            self.row(labels.iter().map(String::as_str), false);
        }
        let globe = self.needsInputModeSwitchKey();
        let bottom = layout::bottom_row(state, globe);
        self.row(bottom.iter().map(String::as_str), true);
        self.apply_palette();
    }

    fn row<'a>(&self, keys: impl IntoIterator<Item = &'a str>, bottom: bool) {
        let palette = self.palette();
        let row = UIStackView::new(self.mtm());
        row.setDistribution(if bottom {
            UIStackViewDistribution::Fill
        } else {
            UIStackViewDistribution::FillEqually
        });
        row.setSpacing(4.);
        for key in keys {
            let b = UIButton::buttonWithType(UIButtonType::System, self.mtm());
            b.setTitle_forState(Some(&NSString::from_str(key)), UIControlState::Normal);
            if bottom {
                let space = key == "空格" || key == "Space";
                b.setContentHuggingPriority_forAxis(
                    if space {
                        UILayoutPriorityDefaultLow
                    } else {
                        UILayoutPriorityDefaultHigh
                    },
                    UILayoutConstraintAxis::Horizontal,
                );
                let minimum = b
                    .widthAnchor()
                    .constraintGreaterThanOrEqualToConstant(if space { 132. } else { 32. });
                minimum.setActive(true);
            }
            let function = matches!(
                key,
                "⇧" | "⌫" | "123" | "ABC" | "#+=" | "中/英" | "🌐" | "↵" | "空格" | "Space"
            );
            b.setBackgroundColor(Some(&Self::color(if function {
                palette.function_key
            } else {
                palette.key
            })));
            unsafe {
                b.setTitleColor_forState(Some(&Self::color(palette.text)), UIControlState::Normal);
                b.layer().setCornerRadius(7.);
                if let Some(label) = b.titleLabel() {
                    let space = key == "空格" || key == "Space";
                    label.setFont(Some(&UIFont::systemFontOfSize(if space {
                        12.
                    } else if key.chars().count() > 1 {
                        14.
                    } else {
                        19.
                    })));
                    if space {
                        label.setAdjustsFontSizeToFitWidth(true);
                        label.setMinimumScaleFactor(0.75);
                        label.setLineBreakMode(NSLineBreakMode::ByClipping);
                    }
                }
                if key == "🌐" {
                    b.setAccessibilityLabel(
                        Some(&NSString::from_str(
                            if self.ivars().layout.borrow().chinese {
                                "切换键盘"
                            } else {
                                "Next keyboard"
                            },
                        )),
                        self.mtm(),
                    );
                    b.addTarget_action_forControlEvents(
                        Some(self),
                        sel!(handleInputModeListFromView:withEvent:),
                        UIControlEvents::AllTouchEvents,
                    );
                } else if key == "⌫" {
                    b.addTarget_action_forControlEvents(
                        Some(self),
                        sel!(chimeDeleteDown),
                        UIControlEvents::TouchDown,
                    );
                    b.addTarget_action_forControlEvents(
                        Some(self),
                        sel!(chimeDeleteUp),
                        UIControlEvents::TouchUpInside
                            | UIControlEvents::TouchUpOutside
                            | UIControlEvents::TouchCancel,
                    );
                } else if key == "空格" || key == "Space" {
                    b.addTarget_action_forControlEvents(
                        Some(self),
                        sel!(chimeSpaceDown:withEvent:),
                        UIControlEvents::TouchDown,
                    );
                    b.addTarget_action_forControlEvents(
                        Some(self),
                        sel!(chimeSpaceDrag:withEvent:),
                        UIControlEvents::TouchDragInside | UIControlEvents::TouchDragOutside,
                    );
                    b.addTarget_action_forControlEvents(
                        Some(self),
                        sel!(chimeSpaceUp),
                        UIControlEvents::TouchUpInside | UIControlEvents::TouchUpOutside,
                    );
                    b.addTarget_action_forControlEvents(
                        Some(self),
                        sel!(chimeSpaceCancel),
                        UIControlEvents::TouchCancel,
                    );
                    *self.ivars().space_key.borrow_mut() = Some(b.clone());
                    self.paint_space_key();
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
