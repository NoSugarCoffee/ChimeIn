use crate::boundary;
use chimein_core::i18n::{Locale, Strings};
use objc2::{
    define_class, msg_send, rc::Retained, runtime::AnyObject, sel, DefinedClass, MainThreadMarker,
    MainThreadOnly,
};
use objc2_app_kit::{NSButton, NSMenu, NSMenuItem};
use objc2_foundation::{NSObject, NSRect, NSString};
use std::rc::Rc;

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind=MainThreadOnly]
    #[name="ChimeInAction"]
    #[ivars=Rc<dyn Fn(MainThreadMarker)>]
    pub struct Action;
    impl Action{
        #[unsafe(method(invoke:))]
        fn invoke(&self,_:Option<&AnyObject>){
            boundary((),||{let f=self.ivars().clone(); f(self.mtm())})
        }
    }
);
impl Action {
    pub fn new(mtm: MainThreadMarker, f: impl Fn(MainThreadMarker) + 'static) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Rc::new(f));
        unsafe { msg_send![super(this), init] }
    }
    pub fn button(&self, title: &str, r: NSRect) -> Retained<NSButton> {
        let b = unsafe {
            NSButton::buttonWithTitle_target_action(
                &NSString::from_str(title),
                Some(self),
                Some(sel!(invoke:)),
                self.mtm(),
            )
        };
        b.setFrame(r);
        b
    }
}

pub fn language_item(
    m: MainThreadMarker,
    strings: Strings,
    current: Option<Locale>,
    actions: &mut Vec<Retained<Action>>,
    select: impl Fn(Option<Locale>) + Clone + 'static,
) -> Retained<NSMenuItem> {
    let title = NSString::from_str("语言 / Language");
    let parent = NSMenuItem::new(m);
    parent.setTitle(&title);
    let menu = NSMenu::initWithTitle(NSMenu::alloc(m), &title);
    for (choice, name) in [
        (None, strings.pick("跟随系统", "Follow System")),
        (Some(Locale::ZhHans), "简体中文"),
        (Some(Locale::En), "English"),
    ] {
        let select = select.clone();
        let action = Action::new(m, move |_| select(choice));
        let item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(m),
                &NSString::from_str(name),
                Some(sel!(invoke:)),
                &NSString::from_str(""),
            )
        };
        unsafe { item.setTarget(Some(&action)) }
        item.setState((choice == current) as _);
        menu.addItem(&item);
        actions.push(action);
    }
    parent.setSubmenu(Some(&menu));
    parent
}
