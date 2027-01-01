use chimein_core::input::{Composition, Edit, TextTarget};
use chimein_macos::text::{write_clipboard, Field};
use objc2::{msg_send, rc::autoreleasepool, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::*;
use objc2_foundation::*;

fn main() {
    autoreleasepool(|_| {
        let m = MainThreadMarker::new().unwrap();
        let app = NSApplication::sharedApplication(m);
        app.setActivationPolicy(NSApplicationActivationPolicy::Prohibited);
        language_menu(m);
        let r = NSRect::new(NSPoint::new(0., 0.), NSSize::new(580., 177.));
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(m),
                r,
                NSWindowStyleMask::Titled,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        unsafe { window.setReleasedWhenClosed(false) }
        let view = NSTextView::initWithFrame(NSTextView::alloc(m), r);
        window.setContentView(Some(&view));
        let field = Field { window, view };
        let original = "🌙 今天开会\n\n保留这里的文字。";
        let middle = "🌙 今天开会\n".encode_utf16().count();
        let reset = |pos| {
            field.view.setString(&NSString::from_str(original));
            field.view.setSelectedRange(NSRange::new(pos, 0));
            assert!(field.window.makeFirstResponder(Some(&field.view)));
            assert!(!field.window.isVisible());
            Composition::new(field.clone()).unwrap()
        };
        let drafts = [
            "还",
            "还没",
            "还没有确认",
            "还没确认 👩🏽‍💻",
            "还没确认 Lisa 的 API。",
            "Don't replace me.",
            "还没确认 API。",
            "还没确认 API。请等等。",
        ];
        let general = NSPasteboard::generalPasteboard();
        let count = general.changeCount();
        for pos in [0, middle, original.encode_utf16().count()] {
            for n in 1..=drafts.len() {
                let mut edit = reset(pos);
                for draft in &drafts[..n] {
                    assert_eq!(edit.preview(draft), Edit::Applied);
                    assert!(field.view.hasMarkedText());
                    assert_eq!(field.marked().unwrap().len(), draft.encode_utf16().count());
                }
                assert_eq!(edit.finish(None), Edit::Applied);
                assert_eq!(edit.preview("late"), Edit::Interrupted);
                assert_eq!(edit.finish(Some("late")), Edit::Interrupted);
                assert_eq!(field.view.string().to_string(), original);
                assert_eq!(field.selection(), Some(pos..pos));
                assert!(!field.view.hasMarkedText());
            }
        }
        let mut edit = reset(middle);
        for draft in drafts {
            assert_eq!(edit.preview(draft), Edit::Applied)
        }
        assert_eq!(edit.finish(Some("请明天确认 API。")), Edit::Applied);
        assert_eq!(
            field.view.string().to_string(),
            "🌙 今天开会\n请明天确认 API。\n保留这里的文字。"
        );
        assert!(!field.view.hasMarkedText());
        assert_eq!(edit.finish(Some("repeat")), Edit::Interrupted);
        assert_eq!(general.changeCount(), count);
        let board = NSPasteboard::pasteboardWithUniqueName();
        assert!(write_clipboard(m, &board, "ChimeIn temp sample"));
        assert_eq!(
            board
                .stringForType(unsafe { NSPasteboardTypeString })
                .unwrap()
                .to_string(),
            "ChimeIn temp sample"
        );
        assert!(!write_clipboard(m, &board, ""));
        unsafe {
            let _: () = msg_send![&*board, releaseGlobally];
        }
        println!("PASS: offscreen NSTextView, 24 composition cancellations, single commit, private pasteboard");
    })
}

fn language_menu(m: MainThreadMarker) {
    use chimein_core::{
        i18n::{Locale, Strings},
        settings::Preferences,
    };
    use chimein_macos::menu::language_item;
    use std::{cell::Cell, fs};

    let dir = std::env::temp_dir().join(format!("chimein-menu-{}", NSUUID::UUID().UUIDString()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("preferences.json");
    let mut prefs = Preferences::default();
    let mut actions = Vec::new();
    let event = std::rc::Rc::new(Cell::new(None));
    let choices = [None, Some(Locale::ZhHans), Some(Locale::En)];
    for index in [1, 2, 1, 1, 0, 2, 0] {
        let strings = Strings::new(prefs.ui_language.unwrap_or(Locale::En));
        let root = NSMenu::new(m);
        let received = event.clone();
        let parent = language_item(m, strings, prefs.ui_language, &mut actions, move |choice| {
            received.set(Some(choice))
        });
        root.addItem(&parent);
        root.update();
        let item = root
            .itemWithTitle(&NSString::from_str("语言 / Language"))
            .unwrap();
        assert!(item.isEnabled());
        let menu = item.submenu().unwrap();
        menu.update();
        assert_eq!(menu.numberOfItems(), 3);
        for (i, expected) in [
            strings.pick("跟随系统", "Follow System"),
            "简体中文",
            "English",
        ]
        .iter()
        .enumerate()
        {
            let item = menu.itemAtIndex(i as _).unwrap();
            assert!(item.isEnabled());
            assert_eq!(item.title().to_string(), *expected);
            assert_eq!(item.state(), (prefs.ui_language == choices[i]) as isize);
        }
        assert!(menu.size().width > 0.);
        menu.performActionForItemAtIndex(index as _);
        let selected = event
            .take()
            .expect("the target delivered a language choice");
        assert_eq!(selected, choices[index]);
        prefs.save_ui_language(&path, selected).unwrap();
        prefs = Preferences::load(&path).unwrap();
        assert_eq!(prefs.ui_language, selected);
        actions.clear();
    }
    fs::remove_dir_all(dir).unwrap();
    println!("PASS: NSMenu target, titles, checkmarks and preferences across seven selections");
}
