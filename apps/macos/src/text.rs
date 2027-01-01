use chimein_core::input::TextTarget;
use objc2::{rc::Retained, MainThreadMarker};
use objc2_app_kit::{
    NSPasteboard, NSPasteboardTypeString, NSTextInputClient, NSTextView, NSWindow,
};
use objc2_foundation::{NSRange, NSString};
use std::ops::Range;

#[derive(Clone)]
pub struct Field {
    pub view: Retained<NSTextView>,
    pub window: Retained<NSWindow>,
}

impl TextTarget for Field {
    fn focused(&self) -> bool {
        self.window
            .firstResponder()
            .is_some_and(|r| Retained::as_ptr(&r) == Retained::as_ptr(&self.view).cast())
    }
    fn selection(&self) -> Option<Range<usize>> {
        let r = NSTextInputClient::selectedRange(&*self.view);
        Some(r.location..r.location.checked_add(r.length)?)
    }
    fn marked(&self) -> Option<Range<usize>> {
        let r = self.view.markedRange();
        Some(r.location..r.location.checked_add(r.length)?)
    }
    fn read(&self, r: Range<usize>) -> Option<String> {
        let s = self.view.string();
        (r.end <= s.length()).then(|| {
            s.substringWithRange(NSRange::new(r.start, r.len()))
                .to_string()
        })
    }
    fn replace(&self, text: &str, r: Range<usize>, commit: bool) {
        let s = NSString::from_str(text);
        let prev = NSRange::new(r.start, r.len());
        if commit {
            unsafe { self.view.insertText_replacementRange(&s, prev) }
        } else {
            unsafe {
                self.view.setMarkedText_selectedRange_replacementRange(
                    &s,
                    NSRange::new(s.length(), 0),
                    prev,
                )
            }
            if text.is_empty() {
                if self.view.hasMarkedText() {
                    self.view.unmarkText()
                }
                self.view.setSelectedRange(NSRange::new(r.start, 0))
            }
        }
    }
}

pub fn write_clipboard(_: MainThreadMarker, board: &NSPasteboard, text: &str) -> bool {
    if text.is_empty() {
        return false;
    }
    board.clearContents();
    board.setString_forType(&NSString::from_str(text), unsafe { NSPasteboardTypeString })
}
