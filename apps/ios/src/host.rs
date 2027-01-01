use crate::candidate::{check_claims, Inbox};
use objc2::{
    define_class, msg_send,
    rc::{Allocated, Retained},
    ClassType, DefinedClass, MainThreadMarker, MainThreadOnly,
};
use objc2_foundation::{ns_string, NSObject, NSObjectProtocol, NSString};
use objc2_ui_kit::*;
use std::cell::OnceCell;

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = OnceCell<Retained<UIWindow>>]
    struct Host;
    impl Host {
        #[unsafe(method_id(init))]
        fn init(this: Allocated<Self>) -> Retained<Self> {
            let this = this.set_ivars(OnceCell::new());
            unsafe { msg_send![super(this), init] }
        }
    }
    unsafe impl NSObjectProtocol for Host {}
    unsafe impl UIApplicationDelegate for Host {
        #[unsafe(method(application:shouldAllowExtensionPointIdentifier:))]
        fn allow(
            &self,
            _application: &UIApplication,
            point: &UIApplicationExtensionPointIdentifier,
        ) -> bool {
            point != unsafe { UIApplicationKeyboardExtensionPointIdentifier }
                || !std::env::args().any(|a| a == "--reject-keyboards")
        }
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn launch(&self, _application: &UIApplication) {
            let mtm = self.mtm();
            let window = UIWindow::new(mtm);
            let controller = UIViewController::new(mtm);
            let view = controller.view().unwrap();
            view.setBackgroundColor(Some(&UIColor::systemBackgroundColor()));
            let stack = UIStackView::new(mtm);
            stack.setAxis(UILayoutConstraintAxis::Vertical);
            stack.setDistribution(UIStackViewDistribution::FillEqually);
            stack.setSpacing(20.);
            let mut frame = window.bounds();
            frame.origin.x = 20.;
            frame.origin.y = 100.;
            frame.size.width -= 40.;
            frame.size.height = 280.;
            stack.setFrame(frame);
            for name in ["First", "Second", "Secure"] {
                let field = UITextField::new(mtm);
                field.setBorderStyle(UITextBorderStyle::RoundedRect);
                field.setPlaceholder(Some(&NSString::from_str(name)));
                field.setAccessibilityIdentifier(Some(&NSString::from_str(name)));
                field.setSecureTextEntry(name == "Secure");
                field.setAutocorrectionType(UITextAutocorrectionType::No);
                stack.addArrangedSubview(&field);
            }
            let editor = UITextView::new(mtm);
            editor.setAccessibilityIdentifier(Some(ns_string!("Multiline")));
            editor.setBackgroundColor(Some(&UIColor::secondarySystemBackgroundColor()));
            editor.setFont(Some(&UIFont::systemFontOfSize(17.)));
            stack.addArrangedSubview(&editor);
            view.addSubview(&stack);
            window.setRootViewController(Some(&controller));
            window.makeKeyAndVisible();
            self.ivars().set(window).unwrap();
        }
    }
);

#[no_mangle]
extern "C" fn fixture_main() -> i32 {
    if std::env::args().any(|a| a == "--check-candidates") {
        let group = objc2_foundation::NSBundle::mainBundle()
            .objectForInfoDictionaryKey(ns_string!("CandidateGroup"))
            .unwrap()
            .downcast::<NSString>()
            .unwrap();
        assert_eq!(group.to_string(), "group.com.chimein.fixture");
        let inbox = Inbox::open().unwrap();
        check_claims(&inbox);
        println!("PASS replacement, 1 of 12 concurrent claims, revocation and return rejection");
        return 0;
    }
    UIApplication::main(
        None,
        Some(&NSString::from_class(Host::class())),
        MainThreadMarker::new().unwrap(),
    )
}
