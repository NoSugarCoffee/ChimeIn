use chimein_core::input::TextTarget;
use objc2::{rc::Retained, runtime::ProtocolObject, MainThreadMarker};
use objc2_app_kit::{
    NSPasteboard, NSPasteboardContentsOptions, NSPasteboardItem, NSPasteboardTypeString,
    NSPasteboardWriting, NSTextInputClient, NSTextView, NSWindow,
};
use objc2_foundation::{NSArray, NSRange, NSString};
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyOutcome {
    Copied,
    Unconfirmed,
    Revoked,
}

/// Stage a single local-only item before taking ownership. Never read or
/// restore previous content: another application may own the board by then.
pub fn copy_final(
    _: MainThreadMarker,
    board: &NSPasteboard,
    generation: isize,
    text: &str,
    claim: impl FnOnce() -> bool,
) -> CopyOutcome {
    if text.trim().is_empty() || text.contains('\0') {
        return CopyOutcome::Unconfirmed;
    }
    let item = NSPasteboardItem::new();
    let ty = unsafe { NSPasteboardTypeString };
    let value = NSString::from_str(text);
    if !item.setString_forType(&value, ty) {
        return CopyOutcome::Unconfirmed;
    }
    let writer: &ProtocolObject<dyn NSPasteboardWriting> = ProtocolObject::from_ref(&*item);
    let items = NSArray::from_slice(&[writer]);
    if board.changeCount() != generation {
        return CopyOutcome::Unconfirmed;
    }
    if !claim() {
        return CopyOutcome::Revoked;
    }
    let owned =
        board.prepareForNewContentsWithOptions(NSPasteboardContentsOptions::CurrentHostOnly);
    if board.changeCount() == owned
        && board.writeObjects(&items)
        && board.changeCount() == owned
        && board.stringForType(ty).as_deref() == Some(&*value)
        && board.changeCount() == owned
    {
        CopyOutcome::Copied
    } else {
        CopyOutcome::Unconfirmed
    }
}

/// Write a local-only fallback copy to the pasteboard and verify readback.
/// Used when direct insertion could not complete for a non-secure session.
/// Never reads or restores prior clipboard content and never copies empty or
/// NUL-containing text.
pub fn copy_fallback(_: MainThreadMarker, board: &NSPasteboard, text: &str) -> bool {
    if text.trim().is_empty() || text.contains('\0') {
        return false;
    }
    let item = NSPasteboardItem::new();
    let ty = unsafe { NSPasteboardTypeString };
    let value = NSString::from_str(text);
    if !item.setString_forType(&value, ty) {
        return false;
    }
    let writer: &ProtocolObject<dyn NSPasteboardWriting> = ProtocolObject::from_ref(&*item);
    let items = NSArray::from_slice(&[writer]);
    let owned =
        board.prepareForNewContentsWithOptions(NSPasteboardContentsOptions::CurrentHostOnly);
    board.changeCount() == owned
        && board.writeObjects(&items)
        && board.changeCount() == owned
        && board.stringForType(ty).as_deref() == Some(&*value)
        && board.changeCount() == owned
}
