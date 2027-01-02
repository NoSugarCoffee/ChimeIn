use super::target::{Capabilities, Host, Packet};
use chimein_macos::{boundary, secure_input, wire::INLINE};
use objc2::{rc::Retained, MainThreadMarker};
use objc2_app_kit::{NSRunningApplication, NSWorkspace};
use objc2_application_services::{
    AXError, AXIsProcessTrusted, AXObserver, AXUIElement, AXValue, AXValueType,
};
use objc2_core_foundation::{
    kCFRunLoopCommonModes, CFArray, CFBoolean, CFNumber, CFRange, CFRetained, CFRunLoop, CFString,
    CFType, CFURL,
};
use objc2_core_graphics::CGPreflightPostEventAccess;
use std::{
    cell::Cell,
    ffi::c_void,
    ops::Range,
    ptr::{null, NonNull},
    rc::Rc,
};

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn TISCopyCurrentKeyboardInputSource() -> *mut CFType;
    fn TISGetInputSourceProperty(source: &CFType, key: &CFString) -> *const CFType;
    static kTISNotifySelectedKeyboardInputSourceChanged: &'static CFString;
    static kTISPropertyInputSourceID: &'static CFString;
    fn TISRegisterInputSource(url: &CFURL) -> i32;
}
/// Run-loop mode that contains only AXObserver sources. Nested default-mode
/// pumping would re-enter cancellation, preview, and completion while
/// `Delivery::open` is still initializing.
const AX_OBSERVER_DRAIN_MODE: &str = "com.chimein.macos.ax-observer-drain";

fn ax_observer_drain_mode() -> CFRetained<CFString> {
    CFString::from_str(AX_OBSERVER_DRAIN_MODE)
}

pub fn input_notification() -> String {
    unsafe { kTISNotifySelectedKeyboardInputSourceChanged }.to_string()
}
pub fn register(url: &CFURL) -> i32 {
    unsafe { TISRegisterInputSource(url) }
}
fn source() -> Option<String> {
    // TIS owns the borrowed property for the lifetime of the copied source.
    unsafe {
        let s = CFRetained::from_raw(NonNull::new(TISCopyCurrentKeyboardInputSource())?);
        let v = TISGetInputSourceProperty(&s, kTISPropertyInputSourceID).as_ref()?;
        Some(v.downcast_ref::<CFString>()?.to_string())
    }
}
pub fn trusted() -> bool {
    unsafe { AXIsProcessTrusted() }
}
pub fn front() -> Option<Retained<NSRunningApplication>> {
    NSWorkspace::sharedWorkspace().frontmostApplication()
}
fn application(pid: i32) -> CFRetained<AXUIElement> {
    unsafe {
        let app = AXUIElement::new_application(pid);
        app.set_messaging_timeout(0.35);
        app
    }
}
type Result<T> = std::result::Result<T, ()>;
fn copied(code: AXError, raw: *const CFType) -> Result<Option<CFRetained<CFType>>> {
    match code {
        AXError::Success => NonNull::new(raw.cast_mut())
            .map(|p| Some(unsafe { CFRetained::from_raw(p) }))
            .ok_or(()),
        AXError::NoValue | AXError::AttributeUnsupported => Ok(None),
        _ => Err(()),
    }
}
fn attr(e: &AXUIElement, key: &str) -> Result<Option<CFRetained<CFType>>> {
    let mut raw = null();
    let code = unsafe { e.copy_attribute_value(&CFString::from_str(key), NonNull::from(&mut raw)) };
    copied(code, raw)
}
fn string(e: &AXUIElement, key: &str) -> Result<Option<String>> {
    attr(e, key)?
        .map(|v| {
            v.downcast_ref::<CFString>()
                .map(ToString::to_string)
                .ok_or(())
        })
        .transpose()
}
fn flag(e: &AXUIElement, key: &str) -> Result<Option<bool>> {
    attr(e, key)?
        .map(|v| {
            v.downcast_ref::<CFBoolean>()
                .map(CFBoolean::as_bool)
                .ok_or(())
        })
        .transpose()
}
fn element(e: &AXUIElement, key: &str) -> Option<CFRetained<AXUIElement>> {
    attr(e, key).ok()??.downcast().ok()
}
fn writable(e: &AXUIElement, key: &str) -> Result<bool> {
    let mut value = 0;
    match unsafe { e.is_attribute_settable(&CFString::from_str(key), NonNull::from(&mut value)) } {
        AXError::Success => Ok(value != 0),
        AXError::NoValue | AXError::AttributeUnsupported => Ok(false),
        _ => Err(()),
    }
}
fn range(value: &CFType) -> Result<Range<usize>> {
    let ax = value.downcast_ref::<AXValue>().ok_or(())?;
    let mut r = CFRange::new(0, 0);
    if !unsafe { ax.value(AXValueType::CFRange, NonNull::from(&mut r).cast()) }
        || r.location < 0
        || r.length < 0
    {
        return Err(());
    }
    Ok(r.location as usize..r.location.checked_add(r.length).ok_or(())? as usize)
}
fn selection(field: &AXUIElement) -> Result<Option<Range<usize>>> {
    let mut caret = attr(field, "AXSelectedTextRange")?
        .as_deref()
        .map(range)
        .transpose()?;
    if let Some(v) = attr(field, "AXSelectedTextRanges")? {
        let list = v.downcast_ref::<CFArray>().ok_or(())?;
        if list.len() > 1 {
            return Err(());
        }
        if list.len() == 1 {
            // AXSelectedTextRanges is a CFArray of AXValues, borrowed from the array.
            let item = unsafe { list.value_at_index(0).cast::<CFType>().as_ref() }.ok_or(())?;
            let only = range(item)?;
            if caret.as_ref().is_some_and(|c| *c != only) {
                return Err(());
            }
            caret = Some(only);
        }
    }
    Ok(caret)
}

fn protected(field: &AXUIElement) -> Result<bool> {
    Ok(
        string(field, "AXSubrole")?.as_deref() == Some("AXSecureTextField")
            || flag(field, "AXProtectedContent")? == Some(true),
    )
}
pub fn blocked() -> bool {
    secure_input()
        || (trusted()
            && front()
                .and_then(|p| element(&application(p.processIdentifier()), "AXFocusedUIElement"))
                .is_some_and(|e| {
                    protected(&e) == Ok(true)
                        || string(&e, "AXRole").ok().flatten().as_deref()
                            == Some("AXSecureTextField")
                }))
}

fn web(field: &AXUIElement) -> bool {
    if attr(field, "AXDOMIdentifier").ok().flatten().is_some() {
        return true;
    }
    let mut p = element(field, "AXParent");
    for _ in 0..32 {
        let Some(node) = p else { break };
        match string(&node, "AXRole").ok().flatten().as_deref() {
            Some("AXWebArea") => return true,
            Some("AXWindow") => break,
            _ => p = element(&node, "AXParent"),
        }
    }
    false
}

#[derive(PartialEq, Eq)]
struct Identity {
    source: String,
    role: String,
    document: Option<String>,
    identifier: Option<String>,
}
impl Identity {
    fn read(w: &AXUIElement, f: &AXUIElement) -> Option<Self> {
        if protected(f) != Ok(false) || flag(f, "AXEnabled").ok()? == Some(false) {
            return None;
        }
        let role = string(f, "AXRole").ok()??;
        if role == "AXSecureTextField" {
            return None;
        }
        Some(Self {
            source: source()?,
            role,
            document: string(w, "AXDocument").ok()?,
            identifier: string(f, "AXIdentifier").ok()?,
        })
    }
}
// Only NoValue is evidence of absent focus. Unsupported attributes, bad
// types and failed IPC are indistinguishable from an inaccessible editor.
fn focus_element(app: &AXUIElement, key: &str) -> Result<Option<CFRetained<AXUIElement>>> {
    let mut raw = null();
    let code =
        unsafe { app.copy_attribute_value(&CFString::from_str(key), NonNull::from(&mut raw)) };
    focus_value(code, raw)
}
fn focus_value(code: AXError, raw: *const CFType) -> Result<Option<CFRetained<AXUIElement>>> {
    match code {
        AXError::NoValue => Ok(None),
        AXError::Success => copied(code, raw)?
            .map(|v| v.downcast().map_err(|_| ()))
            .transpose(),
        _ => Err(()),
    }
}

#[derive(PartialEq, Eq)]
pub struct Focus {
    process: Retained<NSRunningApplication>,
    app: CFRetained<AXUIElement>,
    window: Option<CFRetained<AXUIElement>>,
    field: Option<CFRetained<AXUIElement>>,
}

impl Focus {
    pub fn capture(process: Retained<NSRunningApplication>) -> Option<Self> {
        if !trusted() || secure_input() || process.isTerminated() {
            return None;
        }
        let app = application(process.processIdentifier());
        let window = focus_element(&app, "AXFocusedWindow").ok()?;
        let field = focus_element(&app, "AXFocusedUIElement").ok()?;
        Some(Self {
            process,
            app,
            window,
            field,
        })
    }

    pub fn editor(self, mtm: MainThreadMarker) -> Option<Editor> {
        let window = self.window?;
        let field = self.field?;
        let id = Identity::read(&window, &field)?;
        let web = web(&field);
        Some(Editor {
            process: self.process,
            app: self.app,
            window,
            field,
            id,
            web,
            _main: mtm,
        })
    }

    pub fn non_text(&self) -> Option<Surface> {
        let facts = self.facts().ok()?;
        if classify_focus(&facts) != FocusKind::Clipboard {
            return None;
        }
        if let Some(field) = &self.field {
            if flag(field, "AXFocused").ok()? == Some(false) {
                return None;
            }
        }
        let document = match &self.window {
            Some(w) if protected(w) == Ok(false) => string(w, "AXDocument").ok()?,
            Some(_) => return None,
            None => None,
        };
        Some(Surface {
            source: source()?,
            role: facts.role,
            document,
        })
    }

    fn facts(&self) -> Result<FocusFacts> {
        let Some(field) = &self.field else {
            return Ok(FocusFacts {
                role: None,
                subrole: None,
                editable: None,
                selected_writable: false,
                value_writable: false,
                protected: false,
            });
        };
        Ok(FocusFacts {
            role: Some(string(field, "AXRole")?.ok_or(())?),
            subrole: string(field, "AXSubrole")?,
            editable: flag(field, "AXEditable")?,
            selected_writable: writable(field, "AXSelectedText")?,
            value_writable: writable(field, "AXValue")?,
            protected: protected(field)?,
        })
    }

    pub fn matches(&self, surface: &Surface) -> bool {
        let Some(current) = front().and_then(Self::capture) else {
            return false;
        };
        current.process.processIdentifier() == self.process.processIdentifier()
            && same_optional_element(current.window.as_deref(), self.window.as_deref())
            && same_optional_element(current.field.as_deref(), self.field.as_deref())
            && current.non_text().as_ref() == Some(surface)
            && front().as_ref() == Some(&self.process)
            && trusted()
            && !secure_input()
    }
}

fn same_optional_element(left: Option<&AXUIElement>, right: Option<&AXUIElement>) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(left), Some(right)) => same_element(left, right),
        _ => false,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FocusFacts {
    pub role: Option<String>,
    pub subrole: Option<String>,
    pub editable: Option<bool>,
    pub selected_writable: bool,
    pub value_writable: bool,
    pub protected: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FocusKind {
    Clipboard,
    Editor,
    Protected,
}

fn text_role(role: &str) -> bool {
    matches!(
        role,
        "AXTextField" | "AXTextArea" | "AXComboBox" | "AXSearchField"
    )
}

/// Single-line classification uses generic roles only. Text areas and web
/// documents stay multiline even when a host also exposes a text field role
/// on a nested control.
pub(crate) fn single_line_field(role: &str, subrole: Option<&str>, web: bool) -> bool {
    if web
        || matches!(role, "AXTextArea" | "AXWebArea" | "AXSecureTextField")
        || subrole == Some("AXSecureTextField")
    {
        return false;
    }
    matches!(role, "AXSearchField" | "AXComboBox" | "AXTextField")
        || subrole == Some("AXSearchField")
}

/// Clipboard is allowed only when Accessibility shows there is no editor.
/// Standard text roles stay editors even when a host reports them as not
/// writable, so a failed insertion cannot become a clipboard write. Read-only
/// character counts and Chromium's settable flags on groups and buttons are
/// not editor evidence.
pub(crate) fn classify_focus(facts: &FocusFacts) -> FocusKind {
    if facts.protected
        || facts.role.as_deref() == Some("AXSecureTextField")
        || facts.subrole.as_deref() == Some("AXSecureTextField")
    {
        return FocusKind::Protected;
    }
    let Some(role) = facts.role.as_deref() else {
        return FocusKind::Clipboard;
    };
    if facts.editable == Some(true) || text_role(role) {
        return FocusKind::Editor;
    }
    if role == "AXWebArea" && (facts.selected_writable || facts.value_writable) {
        return FocusKind::Editor;
    }
    FocusKind::Clipboard
}

#[derive(PartialEq, Eq)]
pub struct Surface {
    source: String,
    role: Option<String>,
    document: Option<String>,
}

pub struct Editor {
    process: Retained<NSRunningApplication>,
    app: CFRetained<AXUIElement>,
    window: CFRetained<AXUIElement>,
    field: CFRetained<AXUIElement>,
    id: Identity,
    web: bool,
    _main: MainThreadMarker,
}
impl Editor {
    pub fn pid(&self) -> i32 {
        self.process.processIdentifier()
    }
    pub fn learning_field(&self) -> (i32, CFRetained<AXUIElement>) {
        (self.pid(), self.field.clone())
    }

    /// Caret suffix and single-line role. Secure fields never reach this editor.
    pub fn caret_context(&self) -> chimein_core::punctuation::CaretContext {
        use chimein_core::punctuation::{clip_after_caret, CaretContext};
        if chimein_macos::secure_input() || protected(&self.field) != Ok(false) {
            return CaretContext::clipboard();
        }
        let subrole = string(&self.field, "AXSubrole").ok().flatten();
        CaretContext {
            after_caret: self.after_caret().map(|text| clip_after_caret(&text)),
            single_line_field: single_line_field(&self.id.role, subrole.as_deref(), self.web),
        }
    }

    fn after_caret(&self) -> Option<String> {
        let selected = selection(&self.field).ok()??;
        let start = selected.end;
        if let Some(Some(count)) = self.count() {
            if start >= count {
                return Some(String::new());
            }
            let len = (count - start).min(chimein_core::punctuation::AFTER_CARET_LIMIT);
            return self.read_suffix(start, len);
        }
        self.read_suffix(start, chimein_core::punctuation::AFTER_CARET_LIMIT)
    }

    fn read_suffix(&self, start: usize, len: usize) -> Option<String> {
        if len == 0 {
            return Some(String::new());
        }
        let mut raw = null();
        let mut range = CFRange::new(start.try_into().ok()?, len.try_into().ok()?);
        let param =
            unsafe { AXValue::new(AXValueType::CFRange, NonNull::from(&mut range).cast())? };
        let code = unsafe {
            self.field.copy_parameterized_attribute_value(
                &CFString::from_str("AXStringForRange"),
                &param,
                NonNull::from(&mut raw),
            )
        };
        let text = copied(code, raw)
            .ok()??
            .downcast_ref::<CFString>()?
            .to_string();
        let units = text.encode_utf16().count();
        (units > 0 && units <= len).then_some(text)
    }
    fn count(&self) -> Option<Option<usize>> {
        match attr(&self.field, "AXNumberOfCharacters").ok()? {
            None => Some(None),
            Some(n) => Some(Some(
                n.downcast_ref::<CFNumber>()?.as_i64()?.try_into().ok()?,
            )),
        }
    }
}

impl Host for Editor {
    fn valid(&self) -> bool {
        trusted()
            && !self.process.isTerminated()
            && front().as_ref() == Some(&self.process)
            && element(&self.field, "AXWindow").as_ref() == Some(&self.window)
            && Identity::read(&self.window, &self.field).as_ref() == Some(&self.id)
            && element(&self.app, "AXFocusedWindow").as_ref() == Some(&self.window)
            && element(&self.app, "AXFocusedUIElement").as_ref() == Some(&self.field)
            && protected(&self.field) == Ok(false)
            && !secure_input()
    }
    fn capabilities(&self) -> Option<Capabilities> {
        let f = &self.field;
        let selection = selection(f).ok()?;
        let selected_empty = if selection.is_none() {
            string(f, "AXSelectedText").ok()?.map(|s| s.is_empty())
        } else {
            None
        };
        let mut marked = false;
        for key in ["AXMarkedTextRange", "AXTextInputMarkedRange"] {
            if let Some(v) = attr(f, key).ok()? {
                marked |= !range(&v).ok()?.is_empty()
            }
        }
        let writable_text = writable(f, "AXSelectedText").ok()?;
        Some(Capabilities {
            standard: matches!(
                self.id.role.as_str(),
                "AXTextArea" | "AXTextField" | "AXComboBox"
            ),
            web: self.web,
            inline: self
                .id
                .source
                .strip_suffix(".voice")
                .unwrap_or(&self.id.source)
                == INLINE,
            writable: writable_text,
            value_writable: !writable_text && writable(f, "AXValue").ok()?,
            editable: flag(f, "AXEditable").ok()?,
            focused: flag(f, "AXFocused").ok()?,
            marked,
            selection,
            selected_empty,
            count: self.count()?,
        })
    }
    fn read(&self, r: Range<usize>) -> Option<Vec<u16>> {
        if r.is_empty() {
            return Some(Vec::new());
        }
        let mut raw = null();
        let mut range = CFRange::new(r.start.try_into().ok()?, r.len().try_into().ok()?);
        let param =
            unsafe { AXValue::new(AXValueType::CFRange, NonNull::from(&mut range).cast())? };
        let code = unsafe {
            self.field.copy_parameterized_attribute_value(
                &CFString::from_str("AXStringForRange"),
                &param,
                NonNull::from(&mut raw),
            )
        };
        if let Ok(Some(s)) = copied(code, raw) {
            let units: Vec<_> = s
                .downcast_ref::<CFString>()?
                .to_string()
                .encode_utf16()
                .collect();
            if units.len() == r.len() {
                return Some(units);
            }
        }
        let n = self.count()??;
        if n > 128 || r.end > n {
            return None;
        }
        let units: Vec<_> = string(&self.field, "AXValue")
            .ok()??
            .encode_utf16()
            .collect();
        (units.len() == n).then(|| units[r].to_vec())
    }
    fn can_post(&self) -> bool {
        CGPreflightPostEventAccess()
    }
    fn post(&self, packet: &Packet) {
        packet.post(self.pid())
    }
    fn insert(&self, text: &str) -> bool {
        unsafe {
            self.field.set_attribute_value(
                &CFString::from_str("AXSelectedText"),
                &CFString::from_str(text),
            ) == AXError::Success
        }
    }
}

#[derive(Default)]
pub struct Changes {
    pub invalid: std::sync::Arc<std::sync::OnceLock<&'static str>>,
    pub composing: Cell<bool>,
}
pub struct Watch {
    observer: CFRetained<AXObserver>,
    changes: Rc<Changes>,
    registrations: Vec<(CFRetained<AXUIElement>, CFRetained<CFString>)>,
    run_loop: CFRetained<CFRunLoop>,
    _main: MainThreadMarker,
}

unsafe extern "C-unwind" fn changed(
    _: NonNull<AXObserver>,
    _: NonNull<AXUIElement>,
    name: NonNull<CFString>,
    context: *mut c_void,
) {
    // The source runs only on the main loop. Watch removes it and unregisters
    // the callbacks before releasing the last strong reference to Changes.
    let state = unsafe { &*context.cast::<Changes>() };
    if !state.composing.get()
        || !boundary(false, || {
            matches!(
                unsafe { name.as_ref() }.to_string().as_str(),
                "AXSelectedTextChanged" | "AXValueChanged"
            )
        })
    {
        let _ = state.invalid.set("ax-change");
    }
}
impl Watch {
    pub fn new(
        m: MainThreadMarker,
        focus: &Focus,
        editor: bool,
        changes: Rc<Changes>,
    ) -> Option<Self> {
        let mut observer = std::ptr::null_mut();
        if unsafe {
            AXObserver::create(
                focus.process.processIdentifier(),
                Some(changed),
                NonNull::from(&mut observer),
            )
        } != AXError::Success
        {
            return None;
        }
        let observer = unsafe { CFRetained::from_raw(NonNull::new(observer)?) };
        let mut watch = Self {
            observer,
            changes,
            registrations: vec![],
            run_loop: CFRunLoop::main()?,
            _main: m,
        };
        let mut notifications = vec![
            (&focus.app, "AXFocusedUIElementChanged"),
            (&focus.app, "AXFocusedWindowChanged"),
        ];
        if editor {
            let field = focus.field.as_ref()?;
            notifications.extend([(field, "AXSelectedTextChanged"), (field, "AXValueChanged")]);
        }
        for (e, k) in notifications {
            let key = CFString::from_str(k);
            let context = Rc::as_ptr(&watch.changes).cast_mut().cast();
            if unsafe { watch.observer.add_notification(e, &key, context) } != AXError::Success {
                return None;
            }
            watch.registrations.push((e.clone(), key));
        }
        let drain_mode = ax_observer_drain_mode();
        unsafe {
            watch.run_loop.add_source(
                Some(&watch.observer.run_loop_source()),
                kCFRunLoopCommonModes,
            );
            watch
                .run_loop
                .add_source(Some(&watch.observer.run_loop_source()), Some(&drain_mode));
        }
        Some(watch)
    }

    /// Drain AXObserver callbacks queued while the main thread was blocked in IPC.
    pub fn drain_pending(&self) {
        let mode = ax_observer_drain_mode();
        let _ = CFRunLoop::run_in_mode(Some(&mode), 0.05, false);
    }
}
pub fn readable_value(field: &AXUIElement) -> Option<String> {
    if chimein_macos::secure_input() || protected(field) != Ok(false) {
        return None;
    }
    let role = string(field, "AXRole").ok()??;
    if role == "AXSecureTextField" {
        return None;
    }
    let value = string(field, "AXValue").ok()??;
    (value.chars().count() <= 100_000).then_some(value)
}

pub fn same_element(left: &AXUIElement, right: &AXUIElement) -> bool {
    std::ptr::eq(left, right) || left == right
}

pub fn focused_field_matches(pid: i32, field: &AXUIElement) -> bool {
    let Some(process) = front() else {
        return false;
    };
    if process.processIdentifier() != pid || chimein_macos::secure_input() {
        return false;
    }
    Focus::capture(process)
        .and_then(|focus| focus.field)
        .is_some_and(|current| same_element(&current, field))
}

impl Drop for Watch {
    fn drop(&mut self) {
        let drain_mode = ax_observer_drain_mode();
        unsafe {
            self.run_loop.remove_source(
                Some(&self.observer.run_loop_source()),
                kCFRunLoopCommonModes,
            );
            self.run_loop
                .remove_source(Some(&self.observer.run_loop_source()), Some(&drain_mode));
            for (e, k) in &self.registrations {
                self.observer.remove_notification(e, k);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_explicit_absence_counts_as_no_focus() {
        assert!(matches!(focus_value(AXError::NoValue, null()), Ok(None)));
        for code in [
            AXError::Success,
            AXError::AttributeUnsupported,
            AXError::CannotComplete,
            AXError::InvalidUIElement,
            AXError::APIDisabled,
        ] {
            assert!(focus_value(code, null()).is_err());
        }
    }

    fn facts(
        role: Option<&str>,
        subrole: Option<&str>,
        editable: Option<bool>,
        selected_writable: bool,
        value_writable: bool,
        protected: bool,
    ) -> FocusFacts {
        FocusFacts {
            role: role.map(str::to_owned),
            subrole: subrole.map(str::to_owned),
            editable,
            selected_writable,
            value_writable,
            protected,
        }
    }

    #[test]
    fn desktop_web_area_and_readonly_text_are_clipboard_destinations() {
        // Live Finder desktop focuses AXGroup under AXScrollArea, and Chrome
        // plus Feishu focus a read-only AXWebArea that still exposes a
        // character count and collapsed selection.
        for role in [
            "AXGroup",
            "AXWebArea",
            "AXStaticText",
            "AXHeading",
            "AXButton",
            "AXLink",
            "AXCell",
            "AXRow",
            "AXWindow",
            "AXScrollArea",
        ] {
            assert_eq!(
                classify_focus(&facts(Some(role), None, None, false, false, false)),
                FocusKind::Clipboard,
                "{role} with no writable editor must copy"
            );
        }
        assert_eq!(
            classify_focus(&facts(None, None, None, false, false, false)),
            FocusKind::Clipboard
        );
        assert_eq!(
            classify_focus(&facts(Some("AXButton"), None, None, true, true, false)),
            FocusKind::Clipboard,
            "Chromium reports settable text on toolbar buttons"
        );
        assert_eq!(
            classify_focus(&facts(Some("AXGroup"), None, None, true, true, false)),
            FocusKind::Clipboard,
            "Chromium and Electron report settable text on layout groups"
        );
    }

    #[test]
    fn writable_editors_and_secure_fields_are_never_clipboard_destinations() {
        for role in ["AXTextField", "AXTextArea", "AXComboBox"] {
            assert_eq!(
                classify_focus(&facts(Some(role), None, None, true, true, false)),
                FocusKind::Editor,
                "{role} writable editor"
            );
        }
        assert_eq!(
            classify_focus(&facts(Some("AXTextArea"), None, None, false, true, false)),
            FocusKind::Editor,
            "terminal views can expose a writable value without selected-text writes"
        );
        assert_eq!(
            classify_focus(&facts(Some("AXTextArea"), None, None, false, false, false)),
            FocusKind::Editor,
            "a text role stays an editor even when the host reports it as not writable"
        );
        assert_eq!(
            classify_focus(&facts(
                Some("AXSearchField"),
                None,
                None,
                false,
                false,
                false
            )),
            FocusKind::Editor
        );
        assert_eq!(
            classify_focus(&facts(Some("AXGroup"), None, Some(true), true, true, false)),
            FocusKind::Editor,
            "contenteditable hosts that advertise AXEditable stay editors"
        );
        assert_eq!(
            classify_focus(&facts(Some("AXWebArea"), None, None, true, false, false)),
            FocusKind::Editor
        );
        assert_eq!(
            classify_focus(&facts(
                Some("AXTextField"),
                Some("AXSecureTextField"),
                None,
                true,
                true,
                false
            )),
            FocusKind::Protected
        );
        assert_eq!(
            classify_focus(&facts(Some("AXTextArea"), None, None, true, true, true)),
            FocusKind::Protected
        );
    }

    #[test]
    fn single_line_roles_exclude_text_areas_and_web_documents() {
        assert!(single_line_field("AXSearchField", None, false));
        assert!(single_line_field("AXComboBox", None, false));
        assert!(single_line_field("AXTextField", None, false));
        assert!(single_line_field(
            "AXTextField",
            Some("AXSearchField"),
            false
        ));
        assert!(!single_line_field("AXTextArea", None, false));
        assert!(!single_line_field("AXWebArea", None, false));
        assert!(!single_line_field(
            "AXTextField",
            Some("AXSecureTextField"),
            false
        ));
        assert!(!single_line_field(
            "AXTextArea",
            Some("AXSearchField"),
            false
        ));
        // Nested controls inside an AXWebArea stay multiline so web composers do not drop periods.
        assert!(!single_line_field("AXTextField", None, true));
        assert!(!single_line_field("AXSearchField", None, true));
        assert!(!single_line_field("AXComboBox", None, true));
        assert!(!single_line_field(
            "AXTextField",
            Some("AXSearchField"),
            true
        ));
    }
}
