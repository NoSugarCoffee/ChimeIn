use chimein_core::input::{Composition, Edit, TextTarget};
use chimein_macos::text::{copy_fallback, copy_final, write_clipboard, CopyOutcome, Field};
use objc2::{msg_send, rc::autoreleasepool, AnyThread, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::*;
use objc2_foundation::*;

fn main() {
    autoreleasepool(|_| {
        let m = MainThreadMarker::new().unwrap();
        let app = NSApplication::sharedApplication(m);
        app.setActivationPolicy(NSApplicationActivationPolicy::Prohibited);
        brand_icons();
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
        held_trigger(&field);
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
        let board = NSPasteboard::pasteboardWithUniqueName();
        let count = board.changeCount();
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
        assert_eq!(board.changeCount(), count);
        assert!(write_clipboard(m, &board, "ChimeIn temp sample"));
        assert_eq!(
            board
                .stringForType(unsafe { NSPasteboardTypeString })
                .unwrap()
                .to_string(),
            "ChimeIn temp sample"
        );
        assert!(!write_clipboard(m, &board, ""));
        let read = || {
            board
                .stringForType(unsafe { NSPasteboardTypeString })
                .unwrap()
                .to_string()
        };
        let before = board.changeCount();
        for invalid in ["", "   ", "api\0draft"] {
            assert_eq!(
                copy_final(m, &board, before, invalid, || panic!("invalid input")),
                CopyOutcome::Unconfirmed
            );
            assert_eq!(board.changeCount(), before);
            assert_eq!(read(), "ChimeIn temp sample");
        }
        assert_eq!(
            copy_final(m, &board, before, "revoked", || false),
            CopyOutcome::Revoked
        );
        assert_eq!(board.changeCount(), before);
        assert_eq!(read(), "ChimeIn temp sample");
        for text in ["请确认 API 🌙", "下一句 · Lisa"] {
            let generation = board.changeCount();
            assert_eq!(
                copy_final(m, &board, generation, text, || true),
                CopyOutcome::Copied
            );
            assert_eq!(read(), text);
            let written = board.changeCount();
            assert_eq!(written, generation + 1);
            assert_eq!(
                copy_final(m, &board, generation, "stale final", || panic!("stale")),
                CopyOutcome::Unconfirmed
            );
            assert_eq!(board.changeCount(), written);
            assert_eq!(read(), text);
        }
        assert!(!copy_fallback(m, &board, ""));
        assert!(!copy_fallback(m, &board, "   "));
        assert!(!copy_fallback(m, &board, "bad\0text"));
        assert!(copy_fallback(m, &board, "自动复制的降级文本"));
        assert_eq!(read(), "自动复制的降级文本");
        println!(
            "Private pasteboard: two verified finals, fallback copy, and invalid writes verified"
        );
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

fn brand_icons() {
    use std::{fs, process::Command};

    let dir = std::env::temp_dir().join(format!("chimein-icons-{}", NSUUID::UUID().UUIDString()));
    assert!(Command::new("./generate-icons.sh")
        .arg(&dir)
        .status()
        .unwrap()
        .success());
    let bytes = fs::read(dir.join("menu-template@2x.png")).unwrap();
    let icon = NSImage::initWithContentsOfFile(
        NSImage::alloc(),
        &NSString::from_str(&dir.join("ChimeIn.icns").to_string_lossy()),
    )
    .unwrap();
    assert!(icon.isValid());
    fs::remove_dir_all(dir).unwrap();

    let image = NSBitmapImageRep::imageRepWithData(&NSData::with_bytes(&bytes)).unwrap();
    assert_eq!((image.pixelsWide(), image.pixelsHigh()), (36, 36));
    for y in 0..36 {
        for x in 0..36 {
            let pixel = image.colorAtX_y(x, y).unwrap();
            if x == 0 || y == 0 || x == 35 || y == 35 {
                assert_eq!(pixel.alphaComponent(), 0.);
            }
            if pixel.alphaComponent() > 0. {
                assert_eq!(
                    pixel.redComponent() + pixel.greenComponent() + pixel.blueComponent(),
                    0.
                );
            }
        }
    }
    let opaque = |x, y| image.colorAtX_y(x, y).unwrap().alphaComponent() > 0.5;
    for x in [4, 16, 24, 31] {
        assert!(opaque(x, 18));
    }
    for x in [10, 20, 27] {
        assert!(!opaque(x, 18));
    }
    let bar_height = |x| (10..26).filter(|&y| opaque(x, y)).count();
    let [left, middle, right] = [16, 24, 31].map(bar_height);
    assert!(
        left < right && right < middle,
        "bar heights: {left}, {middle}, {right}"
    );
    println!(
        "PASS: 18 pt @2x menu template has a transparent border, open C and three separate bars"
    );
}

fn held_trigger(field: &Field) {
    use chimein_macos::hold::{guard_key_down, HeldKey};
    use std::sync::OnceLock;
    let key = |code, flags, repeat, time| {
        let empty = NSString::new();
        NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
            NSEventType::KeyDown, NSPoint::new(0., 0.), NSEventModifierFlags(flags),
            time, 0, None, &empty, &empty, repeat, code,
        ).unwrap()
    };
    let flags = 14 << 17;
    let event = key(38, flags, false, 1.0);
    let hold = HeldKey::new(
        event.keyCode(),
        event.modifierFlags().0,
        event.timestamp(),
        1,
    );
    let repeat = key(38, flags, true, 2.0);
    let active = Some(hold);
    let later = Some(HeldKey::new(38, flags, 1.0, 2));
    for (captured, current, pressed, other) in [
        (None, active, true, repeat.clone()),
        (active, None, true, repeat.clone()),
        (active, later, true, repeat.clone()),
        (active, active, false, repeat.clone()),
        (active, active, true, key(38, flags, false, 2.0)),
        (active, active, true, key(37, flags, true, 2.0)),
        (active, active, true, key(38, 0, true, 2.0)),
        (active, active, true, key(38, flags, true, 0.5)),
    ] {
        let rejected = OnceLock::new();
        guard_key_down(&rejected, captured, current, &other, |_| pressed);
        guard_key_down(&rejected, active, active, &repeat, |_| true);
        assert!(rejected.get().is_some());
    }
    assert!(!field.window.isVisible());
    field.view.setString(&NSString::from_str("AABB"));
    field.view.setSelectedRange(NSRange::new(2, 0));
    assert!(field.window.makeFirstResponder(Some(&field.view)));
    let mut edit = Composition::new(field.clone()).unwrap();
    let rejected = OnceLock::new();
    for _ in 0..50 {
        guard_key_down(&rejected, active, active, &repeat, |code| code == 38);
    }
    assert!(rejected.get().is_none());
    assert_eq!(edit.finish(Some("确认 API")), Edit::Applied);
    assert_eq!(edit.finish(Some("duplicate")), Edit::Interrupted);
    assert_eq!(field.view.string().to_string(), "AA确认 APIBB");
    assert_eq!(field.selection(), Some(8..8));
    println!("PASS: held shortcut event ownership and single offscreen commit");
}
