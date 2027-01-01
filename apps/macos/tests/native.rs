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
