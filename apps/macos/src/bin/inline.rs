use chimein_core::{
    dictionary::PersonalDictionary,
    i18n::{Locale, Strings},
    input::{Composition, Edit, TextTarget},
    punctuation::{apply_trailing_punctuation, clip_after_caret, CaretContext, AFTER_CARET_LIMIT},
    settings::Preferences,
    theme::{AppearanceTheme, MacPanelMaterial, Rgba},
    typing::{
        CompositionState, PersonalDictionaryTypingEngine, TypingEngine, UserDictionaryConfig,
    },
};
use chimein_macos::{
    boundary,
    inline_ime::{ImeActions, InlineSession, KeyEventInput, MarkedUpdate},
    inline_panel::{
        compute_panel_layout, compute_panel_layout_for_width, estimate_text_width, hex_to_rgb,
        place_panel_rect, CandidatePanelState, PanelHit, PanelLayout, PanelPalette, Rect,
        CANDIDATE_FONT_SIZE, INDEX_FONT_SIZE, PANEL_CORNER_RADIUS, PILL_CORNER_RADIUS,
        PREEDIT_FONT_SIZE, SCREEN_MARGIN,
    },
    later,
    menu::Action as MenuAction,
    on_main, secure_input,
    wire::{self, Op, Payload},
};
use chimein_rime::{
    import_generation, open_typing_engine, resolve_shared_data_dir, ImportGeneration,
    OpenedTypingEngine, RimeTypingEngine,
};
use objc2::{
    define_class, msg_send,
    rc::{autoreleasepool, Retained, Weak},
    runtime::{AnyObject, Bool},
    sel, AnyThread, ClassType, MainThreadMarker, MainThreadOnly,
};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua,
    NSApplication, NSBackingStoreType, NSBezierPath, NSColor, NSEvent, NSEventMask,
    NSEventModifierFlags, NSEventType, NSFont, NSFontAttributeName, NSFontWeightMedium,
    NSFontWeightRegular, NSForegroundColorAttributeName, NSImage, NSImageResizingMode, NSMenu,
    NSMenuItem, NSPanel, NSRunningApplication, NSScreen, NSStringDrawing, NSView,
    NSVisualEffectBlendingMode, NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView,
    NSWindowCollectionBehavior, NSWindowStyleMask, NSWorkspace,
};
use objc2_foundation::{
    NSArray, NSAttributedString, NSBundle, NSDictionary, NSEdgeInsets, NSLocale, NSNotFound,
    NSPoint, NSRange, NSRect, NSSize, NSString,
};
use objc2_input_method_kit::{IMKInputController, IMKServer};
use std::{
    cell::RefCell,
    ops::Range,
    path::PathBuf,
    time::{Duration, Instant, SystemTime},
};

type UnifiedEngine = PersonalDictionaryTypingEngine<RimeTypingEngine>;

const POPUP_MENU_WINDOW_LEVEL: isize = 101;

struct Client {
    pid: i32,
    owner: Weak<Controller>,
    proxy: Retained<AnyObject>,
}

fn notify_suggestions_updated() {
    wire::post_notification(wire::SUGGESTIONS_UPDATED);
}

fn range(r: NSRange) -> Option<Range<usize>> {
    if r.location == NSNotFound as usize && r.length == 0 {
        return Some(0..0);
    }
    Some(r.location..r.location.checked_add(r.length)?)
}

// IMKInputController.client returns id<IMKTextInput>. The protocol selectors
// below are declared in HIToolbox/IMKTextInput.h and use UTF-16 NSRanges.
impl TextTarget for Client {
    fn focused(&self) -> bool {
        let Some(owner) = self.owner.load() else {
            return false;
        };
        if !is_current(&owner) || secure_input() {
            return false;
        }
        let Some(app) = NSWorkspace::sharedWorkspace().frontmostApplication() else {
            return false;
        };
        let id: Option<Retained<NSString>> = unsafe { msg_send![&*self.proxy, bundleIdentifier] };
        app.processIdentifier() == self.pid && id.is_some() && app.bundleIdentifier() == id
    }
    fn selection(&self) -> Option<Range<usize>> {
        let r: NSRange = unsafe { msg_send![&*self.proxy, selectedRange] };
        if r.location == NSNotFound as usize {
            return None;
        }
        range(r)
    }
    fn marked(&self) -> Option<Range<usize>> {
        range(unsafe { msg_send![&*self.proxy, markedRange] })
    }
    fn read(&self, r: Range<usize>) -> Option<String> {
        let s: Option<Retained<NSString>> = unsafe {
            msg_send![&*self.proxy,stringFromRange:NSRange::new(r.start,r.len()),actualRange:std::ptr::null_mut::<NSRange>()]
        };
        s.map(|v| v.to_string())
    }
    fn replace(&self, text: &str, _: Range<usize>, commit: bool) {
        let s = NSString::from_str(text);
        let prev = NSRange::new(NSNotFound as usize, 0);
        unsafe {
            if commit {
                let _: () = msg_send![&*self.proxy,insertText:&*s,replacementRange:prev];
            } else {
                let _: () = msg_send![&*self.proxy,setMarkedText:&*s,selectionRange:NSRange::new(s.length(),0),replacementRange:prev];
            }
        }
    }
}

struct Lease {
    session: String,
    pid: i32,
    edit: Composition<Client>,
    updated: Instant,
    caret: CaretContext,
}

/// Read a short IMK suffix after the caret. A failed or secure read stays `None`.
fn imk_after_caret(proxy: &AnyObject) -> Option<String> {
    if secure_input() {
        return None;
    }
    let selected: NSRange = unsafe { msg_send![proxy, selectedRange] };
    if selected.location == NSNotFound as usize {
        return None;
    }
    let selected = range(selected)?;
    let start = selected.end;
    let has_string_from_range: bool =
        unsafe { msg_send![proxy, respondsToSelector: sel!(stringFromRange:actualRange:)] };
    if has_string_from_range {
        let text: Option<Retained<NSString>> = unsafe {
            msg_send![proxy, stringFromRange: NSRange::new(start, AFTER_CARET_LIMIT), actualRange: std::ptr::null_mut::<NSRange>()]
        };
        if let Some(text) = text {
            return Some(clip_after_caret(&text.to_string()));
        }
    }
    let has_attributed: bool =
        unsafe { msg_send![proxy, respondsToSelector: sel!(attributedSubstringFromRange:)] };
    if !has_attributed {
        return None;
    }
    let attributed: Option<Retained<NSAttributedString>> = unsafe {
        msg_send![proxy, attributedSubstringFromRange: NSRange::new(start, AFTER_CARET_LIMIT)]
    };
    attributed.map(|value| clip_after_caret(&value.string().to_string()))
}

struct NativePanel {
    window: Retained<CandidatePanel>,
    backdrop: Retained<NSVisualEffectView>,
    view: Retained<CandidatePanelView>,
}

struct DictionaryWatcher {
    path: Option<PathBuf>,
    modified: Option<SystemTime>,
    rime_generation: Option<ImportGeneration>,
    shared_dir: PathBuf,
}

impl DictionaryWatcher {
    fn new(shared_dir: PathBuf) -> Self {
        let path = PersonalDictionary::default_path().ok();
        let modified = path
            .as_deref()
            .and_then(|p| std::fs::metadata(p).ok())
            .and_then(|m| m.modified().ok());
        let rime_generation = UserDictionaryConfig::default_for_shared_dir(shared_dir.clone())
            .ok()
            .and_then(|config| import_generation(&config));
        Self {
            path,
            modified,
            rime_generation,
            shared_dir,
        }
    }

    fn reload_if_changed(&mut self, slot: &mut Option<InlineSession<UnifiedEngine>>) {
        let Some(session) = slot.as_mut() else {
            return;
        };
        if let Some(path) = self.path.as_deref() {
            let current = std::fs::metadata(path).ok().and_then(|m| m.modified().ok());
            if current != self.modified {
                self.modified = current;
                if let Ok(dict) = PersonalDictionary::load(path) {
                    session.engine_mut().update_dictionary(dict);
                }
            }
        }
        let Ok(config) = UserDictionaryConfig::default_for_shared_dir(self.shared_dir.clone())
        else {
            return;
        };
        let generation = import_generation(&config);
        if generation == self.rime_generation {
            return;
        }
        self.rime_generation = generation.clone();
        let dict = session.engine().dictionary().clone();
        let _ = session.on_deactivate();
        // Drop the live librime session before opening a replacement. The runtime
        // waits for the previous session to release when user files change.
        drop(slot.take());
        match open_typing_engine(config.clone()).or_else(|err| {
            eprintln!("chimein-inline: failed to reload Rime dictionary: {err:#}");
            open_typing_engine(config)
        }) {
            Ok(OpenedTypingEngine { engine, fallback }) => {
                if let Some(message) = fallback {
                    eprintln!("chimein-inline: {}", message.en);
                }
                *slot = Some(InlineSession::new(PersonalDictionaryTypingEngine::new(
                    engine, dict,
                )));
            }
            Err(err) => {
                eprintln!("chimein-inline: Rime dictionary reload left no engine: {err:#}");
            }
        }
    }
}

thread_local! {
    static OWNER: RefCell<Option<Weak<Controller>>> = const { RefCell::new(None) };
    static LEASE: RefCell<Option<Lease>> = const { RefCell::new(None) };
    static SESSION: RefCell<Option<InlineSession<UnifiedEngine>>> = const { RefCell::new(None) };
    static DICT_WATCHER: RefCell<Option<DictionaryWatcher>> = const { RefCell::new(None) };
    static PANEL_STATE: RefCell<CandidatePanelState> = const { RefCell::new(CandidatePanelState {
        visible: false,
        dark_mode: false,
        theme: AppearanceTheme::SystemNative,
        layout: None,
    }) };
    static PANEL_UI: RefCell<Option<NativePanel>> = const { RefCell::new(None) };
}

fn owner() -> Option<Retained<Controller>> {
    OWNER.with_borrow(|o| o.as_ref()?.load())
}

fn is_current(c: &Controller) -> bool {
    owner().is_some_and(|v| std::ptr::eq(&*v, c))
}

fn take() -> Option<Lease> {
    LEASE.take()
}

fn cancel_voice_lease() {
    if let Some(mut l) = take() {
        l.edit.finish(None);
    }
    SESSION.with_borrow_mut(|s| {
        if let Some(session) = s.as_mut() {
            session.on_voice_end();
        }
    });
}

fn detect_dark_mode(mtm: MainThreadMarker) -> bool {
    let app = NSApplication::sharedApplication(mtm);
    if let Ok(forced) = std::env::var("CHIMEIN_APPEARANCE") {
        match forced.as_str() {
            "dark" => return true,
            "light" => return false,
            _ => {}
        }
    }
    let appearance = app.effectiveAppearance();
    let names = unsafe { NSArray::from_slice(&[NSAppearanceNameDarkAqua, NSAppearanceNameAqua]) };
    appearance
        .bestMatchFromAppearancesWithNames(&names)
        .is_some_and(|name| *name == *unsafe { NSAppearanceNameDarkAqua })
}

fn color_hex(hex: u32, alpha: f64) -> Retained<NSColor> {
    let (r, g, b) = hex_to_rgb(hex);
    NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, alpha)
}

fn color_rgba(rgba: Rgba) -> Retained<NSColor> {
    let (r, g, b, a) = rgba.channels();
    NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, a)
}

fn ns_material(material: MacPanelMaterial) -> NSVisualEffectMaterial {
    match material {
        MacPanelMaterial::Popover => NSVisualEffectMaterial::Popover,
        MacPanelMaterial::Menu => NSVisualEffectMaterial::Menu,
        MacPanelMaterial::HudWindow => NSVisualEffectMaterial::HUDWindow,
    }
}

fn text_attributes(font: &NSFont, color: &NSColor) -> Retained<NSDictionary<NSString, AnyObject>> {
    unsafe {
        let keys: [&NSString; 2] = [NSFontAttributeName, NSForegroundColorAttributeName];
        let font_obj: &AnyObject = &*(font as *const NSFont as *const AnyObject);
        let color_obj: &AnyObject = &*(color as *const NSColor as *const AnyObject);
        let vals: [&AnyObject; 2] = [font_obj, color_obj];
        NSDictionary::from_slices(&keys, &vals)
    }
}

fn measure_text_appkit(text: &str, font_size: f64) -> f64 {
    boundary(estimate_text_width(text, font_size), || {
        let font = NSFont::systemFontOfSize(font_size);
        let color = NSColor::blackColor();
        let attrs = text_attributes(&font, &color);
        let ns = NSString::from_str(text);
        let size = unsafe { ns.sizeWithAttributes(Some(&attrs)) };
        size.width.max(0.0)
    })
}

fn draw_text(text: &str, x: f64, y: f64, font: &NSFont, color: &NSColor) {
    let attrs = text_attributes(font, color);
    let ns = NSString::from_str(text);
    unsafe {
        ns.drawAtPoint_withAttributes(NSPoint::new(x, y), Some(&attrs));
    }
}

fn rounded_mask_image(radius: f64) -> Retained<NSImage> {
    let edge = (radius * 2.0 + 2.0).ceil();
    let size = NSSize::new(edge, edge);
    let block = block2::RcBlock::new(move |rect: NSRect| {
        let path = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(rect, radius, radius);
        NSColor::blackColor().setFill();
        path.fill();
        Bool::YES
    });
    let img = NSImage::imageWithSize_flipped_drawingHandler(size, false, &block);
    img.setCapInsets(NSEdgeInsets {
        top: radius,
        left: radius,
        bottom: radius,
        right: radius,
    });
    // NSImageResizingModeStretch == 1
    img.setResizingMode(NSImageResizingMode(1));
    img
}

fn draw_panel_layout(layout: &PanelLayout, palette: PanelPalette, dark: bool) {
    // Subtle translucent polish over the native NSVisualEffectView frosted-glass backdrop.
    let fill_rect = NSRect::new(
        NSPoint::new(0.0, 0.0),
        NSSize::new(layout.width.max(1.0), layout.height.max(1.0)),
    );
    let fill_path = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(
        fill_rect,
        PANEL_CORNER_RADIUS,
        PANEL_CORNER_RADIUS,
    );
    color_rgba(palette.surface_tint).setFill();
    fill_path.fill();

    // Crisp 1pt hairline border (plus subtle luminous inner rim in dark mode).
    let border_rect = NSRect::new(
        NSPoint::new(0.5, 0.5),
        NSSize::new(
            (layout.width - 1.0).max(1.0),
            (layout.height - 1.0).max(1.0),
        ),
    );
    let border_path = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(
        border_rect,
        (PANEL_CORNER_RADIUS - 0.5).max(1.0),
        (PANEL_CORNER_RADIUS - 0.5).max(1.0),
    );
    if dark {
        color_rgba(palette.border_inner_highlight).setStroke();
        border_path.setLineWidth(1.0);
        border_path.stroke();
    } else {
        color_rgba(palette.border_outer).setStroke();
        border_path.setLineWidth(1.0);
        border_path.stroke();
    }

    let preedit_font =
        unsafe { NSFont::systemFontOfSize_weight(PREEDIT_FONT_SIZE, NSFontWeightMedium) };
    let index_font = unsafe {
        NSFont::monospacedDigitSystemFontOfSize_weight(INDEX_FONT_SIZE, NSFontWeightRegular)
    };
    let cand_font = NSFont::systemFontOfSize(CANDIDATE_FONT_SIZE);
    let cand_highlight_font =
        unsafe { NSFont::systemFontOfSize_weight(CANDIDATE_FONT_SIZE, NSFontWeightMedium) };

    let text_primary = color_hex(palette.text_primary, 1.0);
    let text_secondary = color_hex(palette.text_secondary, 1.0);
    let highlight_fill = color_rgba(palette.highlight_fill);
    let highlight_text = color_hex(palette.highlight_text, 1.0);
    let highlight_index = color_rgba(palette.highlight_index);
    let status_local = color_hex(palette.status_local, 1.0);
    let status_local_on_highlight = color_hex(palette.status_local_on_highlight, 1.0);

    if !layout.preedit.is_empty() {
        draw_text(
            &layout.preedit,
            layout.preedit_x,
            layout.preedit_y,
            &preedit_font,
            &text_secondary,
        );
    }

    if let Some(page) = &layout.page {
        let prev_color = if page.has_prev {
            color_hex(palette.text_primary, 0.85)
        } else {
            color_hex(palette.text_secondary, 0.35)
        };
        let next_color = if page.has_next {
            color_hex(palette.text_primary, 0.85)
        } else {
            color_hex(palette.text_secondary, 0.35)
        };
        draw_text(
            "‹",
            page.prev_rect.x + 5.0,
            page.prev_rect.y + 1.0,
            &preedit_font,
            &prev_color,
        );
        draw_text(
            &page.label,
            page.label_x,
            page.label_y,
            &index_font,
            &text_secondary,
        );
        draw_text(
            "›",
            page.next_rect.x + 5.0,
            page.next_rect.y + 1.0,
            &preedit_font,
            &next_color,
        );
    }

    if let Some(div_y) = layout.divider_y {
        color_rgba(palette.divider).setStroke();
        NSBezierPath::strokeLineFromPoint_toPoint(
            NSPoint::new(10.0, div_y),
            NSPoint::new((layout.width - 10.0).max(10.0), div_y),
        );
    }

    for cell in &layout.items {
        if cell.highlighted {
            let pill = NSRect::new(
                NSPoint::new(cell.pill_rect.x, cell.pill_rect.y),
                NSSize::new(cell.pill_rect.width, cell.pill_rect.height),
            );
            let pill_path = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(
                pill,
                PILL_CORNER_RADIUS,
                PILL_CORNER_RADIUS,
            );
            highlight_fill.setFill();
            pill_path.fill();
        }

        let num_color = if cell.highlighted {
            &highlight_index
        } else {
            &text_secondary
        };
        let label_color = if cell.highlighted {
            &highlight_text
        } else {
            &text_primary
        };
        let label_font = if cell.highlighted {
            &cand_highlight_font
        } else {
            &cand_font
        };

        draw_text(
            &cell.key_label,
            cell.key_x,
            cell.pill_rect.y + 6.5,
            &index_font,
            num_color,
        );
        draw_text(
            &cell.text,
            cell.text_x,
            cell.pill_rect.y + 4.5,
            label_font,
            label_color,
        );

        if let Some((cx, cy)) = cell.dot_center {
            let dot = NSRect::new(NSPoint::new(cx - 2.0, cy - 2.0), NSSize::new(4.0, 4.0));
            let dot_path = NSBezierPath::bezierPathWithOvalInRect(dot);
            if cell.highlighted {
                status_local_on_highlight.setFill();
            } else {
                status_local.setFill();
            }
            dot_path.fill();
        }
    }
}

define_class!(
    #[unsafe(super(NSPanel))]
    #[thread_kind = MainThreadOnly]
    #[name = "ChimeInCandidatePanel"]
    struct CandidatePanel;

    impl CandidatePanel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key_window(&self) -> Bool {
            Bool::NO
        }

        #[unsafe(method(canBecomeMainWindow))]
        fn can_become_main_window(&self) -> Bool {
            Bool::NO
        }
    }
);

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "ChimeInCandidatePanelView"]
    struct CandidatePanelView;

    impl CandidatePanelView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> Bool {
            Bool::YES
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> Bool {
            Bool::YES
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            boundary((), || {
                PANEL_STATE.with_borrow(|state| {
                    if let Some(layout) = &state.layout {
                        draw_panel_layout(layout, state.palette(), state.dark_mode);
                    }
                });
            });
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: Option<&NSEvent>) {
            boundary((), || {
                let Some(event) = event else { return };
                let pt = self.convertPoint_fromView(event.locationInWindow(), None);
                let hit = PANEL_STATE.with_borrow(|state| {
                    state
                        .layout
                        .as_ref()
                        .and_then(|layout| layout.hit_test(pt.x, pt.y))
                });
                let Some(hit) = hit else { return };
                handle_panel_hit(hit);
            });
        }
    }
);

fn ensure_panel(mtm: MainThreadMarker) {
    PANEL_UI.with_borrow_mut(|slot| {
        if slot.is_some() {
            return;
        }
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(160.0, 64.0));
        let style = NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel;
        let window: Retained<CandidatePanel> = unsafe {
            msg_send![
                CandidatePanel::alloc(mtm),
                initWithContentRect: frame,
                styleMask: style,
                backing: NSBackingStoreType::Buffered,
                defer: false
            ]
        };
        window.setFloatingPanel(true);
        window.setBecomesKeyOnlyIfNeeded(true);
        window.setHidesOnDeactivate(false);
        window.setOpaque(false);
        window.setBackgroundColor(Some(&NSColor::clearColor()));
        window.setHasShadow(true);
        window.setLevel(POPUP_MENU_WINDOW_LEVEL);
        window.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );

        let backdrop = NSVisualEffectView::initWithFrame(NSVisualEffectView::alloc(mtm), frame);
        backdrop.setMaterial(NSVisualEffectMaterial::Popover);
        backdrop.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
        backdrop.setState(NSVisualEffectState::Active);
        backdrop.setMaskImage(Some(&rounded_mask_image(PANEL_CORNER_RADIUS)));
        backdrop.setWantsLayer(true);
        if let Some(layer) = backdrop.layer() {
            layer.setCornerRadius(PANEL_CORNER_RADIUS);
            layer.setMasksToBounds(true);
        }

        let view: Retained<CandidatePanelView> =
            unsafe { msg_send![CandidatePanelView::alloc(mtm), initWithFrame: frame] };
        backdrop.addSubview(&view);
        window.setContentView(Some(&backdrop));
        *slot = Some(NativePanel {
            window,
            backdrop,
            view,
        });
    });
}

fn hide_panel() {
    PANEL_STATE.with_borrow_mut(|state| state.hide());
    PANEL_UI.with_borrow(|slot| {
        if let Some(panel) = slot.as_ref() {
            panel.window.orderOut(None);
        }
    });
}

fn query_caret_rect(client: &AnyObject, caret_utf16: usize) -> Rect {
    boundary(Rect::default(), || {
        // Prefer IMKTextInput `attributesForCharacterIndex:lineHeightRectangle:` per ADR-0005.
        let mut line_rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0));
        let responds_attr: Bool = unsafe {
            msg_send![client, respondsToSelector: sel!(attributesForCharacterIndex:lineHeightRectangle:)]
        };
        if responds_attr.as_bool() {
            let _: Option<Retained<AnyObject>> = unsafe {
                msg_send![
                    client,
                    attributesForCharacterIndex: caret_utf16,
                    lineHeightRectangle: &mut line_rect as *mut NSRect
                ]
            };
            let rect = Rect::new(
                line_rect.origin.x,
                line_rect.origin.y,
                line_rect.size.width,
                line_rect.size.height,
            );
            if !rect.is_zero() {
                return rect;
            }
        }

        // Fallback to NSTextInputClient `firstRectForCharacterRange:actualRange:`.
        let responds_first: Bool = unsafe {
            msg_send![client, respondsToSelector: sel!(firstRectForCharacterRange:actualRange:)]
        };
        if responds_first.as_bool() {
            let mut actual = NSRange::new(0, 0);
            let first: NSRect = unsafe {
                msg_send![
                    client,
                    firstRectForCharacterRange: NSRange::new(caret_utf16, 0),
                    actualRange: &mut actual as *mut NSRange
                ]
            };
            let rect = Rect::new(
                first.origin.x,
                first.origin.y,
                first.size.width,
                first.size.height,
            );
            if !rect.is_zero() {
                return rect;
            }
        }

        Rect::default()
    })
}

fn visible_screen_for_caret(mtm: MainThreadMarker, caret: Rect) -> Rect {
    let screens = NSScreen::screens(mtm);
    let cx = caret.x + caret.width * 0.5;
    let cy = caret.y + caret.height * 0.5;
    if !caret.is_zero() {
        for screen in screens.iter() {
            let frame = screen.frame();
            if cx >= frame.origin.x
                && cx <= frame.origin.x + frame.size.width
                && cy >= frame.origin.y
                && cy <= frame.origin.y + frame.size.height
            {
                let v = screen.visibleFrame();
                return Rect::new(v.origin.x, v.origin.y, v.size.width, v.size.height);
            }
        }
    }
    if let Some(main) = NSScreen::mainScreen(mtm).or_else(|| screens.firstObject()) {
        let v = main.visibleFrame();
        return Rect::new(v.origin.x, v.origin.y, v.size.width, v.size.height);
    }
    Rect::new(0.0, 0.0, 1440.0, 900.0)
}

fn show_panel(mtm: MainThreadMarker, client: &AnyObject, state: &CompositionState) {
    ensure_panel(mtm);
    let dark = detect_dark_mode(mtm);
    let layout_opt = PANEL_STATE.with_borrow_mut(|panel_state| {
        panel_state.set_dark_mode(dark);
        if panel_state.show(state, measure_text_appkit) {
            panel_state.layout.clone()
        } else {
            None
        }
    });
    let Some(layout) = layout_opt else {
        hide_panel();
        return;
    };

    let caret = query_caret_rect(client, state.caret_utf16);
    let screen_visible = visible_screen_for_caret(mtm, caret);
    let available_width = (screen_visible.width - SCREEN_MARGIN * 2.0).max(1.0);
    let layout = if layout.width > available_width {
        let Some(fitted) =
            compute_panel_layout_for_width(state, measure_text_appkit, available_width)
        else {
            hide_panel();
            return;
        };
        PANEL_STATE.with_borrow_mut(|panel_state| {
            panel_state.layout = Some(fitted.clone());
        });
        fitted
    } else {
        layout
    };
    let placed = place_panel_rect(caret, layout.width, layout.height, screen_visible);
    let frame = NSRect::new(
        NSPoint::new(placed.x, placed.y),
        NSSize::new(placed.width, placed.height),
    );
    let view_bounds = NSRect::new(
        NSPoint::new(0.0, 0.0),
        NSSize::new(placed.width, placed.height),
    );

    let palette = PANEL_STATE.with_borrow(|panel_state| panel_state.palette());
    PANEL_UI.with_borrow(|slot| {
        if let Some(panel) = slot.as_ref() {
            let appearance_name = if dark {
                unsafe { NSAppearanceNameDarkAqua }
            } else {
                unsafe { NSAppearanceNameAqua }
            };
            let appearance = NSAppearance::appearanceNamed(appearance_name);
            panel.window.setAppearance(appearance.as_deref());
            panel.backdrop.setAppearance(appearance.as_deref());
            panel.backdrop.setMaterial(ns_material(palette.material));
            panel.window.setFrame_display(frame, true);
            panel.backdrop.setFrame(view_bounds);
            if let Some(layer) = panel.backdrop.layer() {
                layer.setCornerRadius(PANEL_CORNER_RADIUS);
                layer.setMasksToBounds(true);
            }
            panel.view.setFrame(view_bounds);
            panel.view.setNeedsDisplay(true);
            panel.window.invalidateShadow();
            panel.window.orderFrontRegardless();
        }
    });
}

fn client_insert_text(client: &AnyObject, text: &str) {
    let s = NSString::from_str(text);
    let replace = NSRange::new(NSNotFound as usize, 0);
    unsafe {
        let _: () = msg_send![client, insertText: &*s, replacementRange: replace];
    }
}

fn client_set_marked_text(client: &AnyObject, text: &str, caret_utf16: usize) {
    let s = NSString::from_str(text);
    let clamped = caret_utf16.min(s.length());
    let replace = NSRange::new(NSNotFound as usize, 0);
    unsafe {
        let _: () = msg_send![
            client,
            setMarkedText: &*s,
            selectionRange: NSRange::new(clamped, 0),
            replacementRange: replace
        ];
    }
}

fn apply_actions(mtm: MainThreadMarker, client: Option<&AnyObject>, actions: ImeActions) -> bool {
    if actions.cancel_voice {
        cancel_voice_lease();
        hide_panel();
    }

    if let Some(text) = actions.commit_text.as_deref() {
        if let Some(client) = client {
            client_insert_text(client, text);
        }
    }
    if let Some(habit) = actions.habit.as_ref() {
        let secure = secure_input();
        if !chimein_core::typing_habit::ignore_secure_commit(secure) {
            let commit = chimein_core::typing_habit::InlineCommit {
                spelling: habit.spelling.clone(),
                displaced: habit.displaced.clone(),
                secure,
            };
            let mut queued = chimein_core::typing_habit::record_inline_commit(&commit);
            for _ in 0..2 {
                if queued.is_ok() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
                queued = chimein_core::typing_habit::record_inline_commit(&commit);
            }
            if matches!(queued, Ok(true)) {
                notify_suggestions_updated();
            }
        }
    }

    match actions.marked {
        Some(MarkedUpdate::Clear) => {
            // If we did not already replace marked text via `insertText:`, clear it explicitly.
            if actions.commit_text.is_none() {
                if let Some(client) = client {
                    client_set_marked_text(client, "", 0);
                }
            }
            hide_panel();
        }
        Some(MarkedUpdate::Composing(ref state)) => {
            if let Some(client) = client {
                let marked_text = if state.preedit.is_empty() {
                    state.raw_input.as_str()
                } else {
                    state.preedit.as_str()
                };
                client_set_marked_text(client, marked_text, state.caret_utf16);
                show_panel(mtm, client, state);
            }
        }
        None => {}
    }

    actions.consumed
}

fn handle_panel_hit(hit: PanelHit) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let Some(controller) = owner() else { return };
    let client: Option<Retained<AnyObject>> = unsafe { msg_send![&*controller, client] };
    let actions = SESSION.with_borrow_mut(|slot| {
        let Some(session) = slot.as_mut() else {
            return ImeActions::default();
        };
        match hit {
            PanelHit::Candidate(idx) => session.on_select_candidate(idx),
            PanelHit::PrevPage => session.on_page(false),
            PanelHit::NextPage => session.on_page(true),
        }
    });
    let _ = apply_actions(mtm, client.as_deref(), actions);
}

fn event_to_key_input(event: &NSEvent) -> KeyEventInput {
    let flags = event.modifierFlags();
    let chars = event.characters().map(|s| s.to_string());
    KeyEventInput {
        key_code: event.keyCode(),
        chars,
        shift: flags.contains(NSEventModifierFlags::Shift),
        caps_lock: flags.contains(NSEventModifierFlags::CapsLock),
        command: flags.contains(NSEventModifierFlags::Command),
        control: flags.contains(NSEventModifierFlags::Control),
        option: flags.contains(NSEventModifierFlags::Option),
    }
}

fn refresh_dictionary_if_changed() {
    SESSION.with_borrow_mut(|s_slot| {
        DICT_WATCHER.with_borrow_mut(|w_slot| {
            if let Some(watcher) = w_slot.as_mut() {
                watcher.reload_if_changed(s_slot);
            }
        });
    });
}

define_class!(
    #[unsafe(super(IMKInputController))]
    #[thread_kind = MainThreadOnly]
    #[name = "ChimeInInputController"]
    struct Controller;

    impl Controller {
        #[unsafe(method(recognizedEvents:))]
        fn recognized_events(&self, _sender: Option<&AnyObject>) -> usize {
            (NSEventMask::KeyDown | NSEventMask::FlagsChanged).0 as usize
        }

        #[unsafe(method(activateServer:))]
        fn activate(&self, sender: Option<&AnyObject>) {
            boundary((), || {
                unsafe {
                    let _: () = msg_send![super(self), activateServer: sender];
                }
                if !is_current(self) {
                    cancel_voice_lease();
                    hide_panel();
                    SESSION.with_borrow_mut(|slot| {
                        if let Some(session) = slot.as_mut() {
                            let _ = session.on_deactivate();
                        }
                    });
                    OWNER.set(Some(Weak::new(self)));
                }
                refresh_dictionary_if_changed();
            })
        }

        #[unsafe(method(deactivateServer:))]
        fn deactivate(&self, sender: Option<&AnyObject>) {
            boundary((), || {
                if is_current(self) {
                    cancel_voice_lease();
                    let actions = SESSION.with_borrow_mut(|slot| {
                        slot.as_mut()
                            .map(InlineSession::on_deactivate)
                            .unwrap_or_default()
                    });
                    if let Some(mtm) = MainThreadMarker::new() {
                        let _ = apply_actions(mtm, sender, actions);
                    } else {
                        hide_panel();
                    }
                    OWNER.set(None);
                }
                unsafe {
                    let _: () = msg_send![super(self), deactivateServer: sender];
                }
            })
        }

        #[unsafe(method(handleEvent:client:))]
        fn handle(&self, event: Option<&NSEvent>, client: Option<&AnyObject>) -> Bool {
            Bool::new(boundary(false, || {
                if !is_current(self) {
                    return false;
                }
                let Some(mtm) = MainThreadMarker::new() else {
                    return false;
                };
                let Some(event) = event else {
                    return false;
                };
                match event.r#type() {
                    NSEventType::FlagsChanged => {
                        let flags = event.modifierFlags();
                        let shift = flags.contains(NSEventModifierFlags::Shift);
                        let other_mods = flags.intersects(
                            NSEventModifierFlags::Command
                                | NSEventModifierFlags::Control
                                | NSEventModifierFlags::Option
                                | NSEventModifierFlags::Function,
                        );
                        let actions = SESSION.with_borrow_mut(|slot| {
                            slot.as_mut()
                                .map(|s| s.on_flags_changed(shift, other_mods, Instant::now()))
                                .unwrap_or_default()
                        });
                        apply_actions(mtm, client, actions)
                    }
                    NSEventType::KeyDown => {
                        let key_input = event_to_key_input(event);
                        let actions = SESSION.with_borrow_mut(|slot| {
                            if let Some(session) = slot.as_mut() {
                                session.on_key_down(&key_input)
                            } else if LEASE.with_borrow(Option::is_some) {
                                ImeActions {
                                    consumed: key_input.key_code == 53,
                                    cancel_voice: true,
                                    ..ImeActions::default()
                                }
                            } else {
                                ImeActions::default()
                            }
                        });
                        apply_actions(mtm, client, actions)
                    }
                    _ => false,
                }
            }))
        }

        #[unsafe(method_id(menu))]
        fn menu(&self) -> Option<Retained<NSMenu>> {
            MainThreadMarker::new().map(|mtm| ime_menu(mtm, self))
        }

        #[unsafe(method(showPreferences:))]
        fn show_preferences(&self, _sender: Option<&AnyObject>) {
            boundary((), || open_host(HostRequest::Settings));
        }

        #[unsafe(method(checkDictationPermissions:))]
        fn check_permissions(&self, _sender: Option<&AnyObject>) {
            boundary((), || open_host(HostRequest::Permissions));
        }

        #[unsafe(method(toggleDictation:))]
        fn toggle_dictation(&self, _sender: Option<&AnyObject>) {
            boundary((), || open_host(HostRequest::ToggleDictation));
        }

        #[unsafe(method(toggleLanguage:))]
        fn toggle_language(&self, _sender: Option<&AnyObject>) {
            boundary((), || {
                let actions = SESSION.with_borrow_mut(|slot| {
                    slot.as_mut()
                        .map(InlineSession::toggle_mode)
                        .unwrap_or_default()
                });
                if let Some(mtm) = MainThreadMarker::new() {
                    let client: Option<Retained<AnyObject>> = unsafe { msg_send![self, client] };
                    let _ = apply_actions(mtm, client.as_deref(), actions);
                }
            });
        }

        #[unsafe(method(inputText:client:))]
        fn input_text(&self, string: Option<&NSString>, client: Option<&AnyObject>) -> Bool {
            Bool::new(boundary(false, || {
                if !is_current(self) {
                    return false;
                }
                let Some(mtm) = MainThreadMarker::new() else {
                    return false;
                };
                let Some(text) = string.map(|s| s.to_string()) else {
                    return false;
                };
                let actions = SESSION.with_borrow_mut(|slot| {
                    slot.as_mut()
                        .map(|s| s.on_input_text(&text))
                        .unwrap_or_default()
                });
                apply_actions(mtm, client, actions)
            }))
        }

        #[unsafe(method(commitComposition:))]
        fn commit(&self, client: Option<&AnyObject>) {
            boundary((), || {
                if is_current(self) {
                    let _ = take();
                    SESSION.with_borrow_mut(|slot| {
                        if let Some(session) = slot.as_mut() {
                            session.on_voice_end();
                        }
                    });
                    let actions = SESSION.with_borrow_mut(|slot| {
                        slot.as_mut()
                            .map(InlineSession::on_commit_composition)
                            .unwrap_or_default()
                    });
                    if let Some(mtm) = MainThreadMarker::new() {
                        let _ = apply_actions(mtm, client, actions);
                    } else {
                        hide_panel();
                    }
                }
            })
        }
    }
);

fn process(p: Payload) -> Edit {
    let existing = take();
    let Some(c) = owner().filter(|_| !secure_input()) else {
        SESSION.with_borrow_mut(|slot| {
            if let Some(s) = slot.as_mut() {
                s.on_voice_end();
            }
        });
        return Edit::Guarded;
    };
    if p.op == Op::Begin {
        if let Some(mut old) = existing {
            old.edit.finish(None);
            SESSION.with_borrow_mut(|slot| {
                if let Some(s) = slot.as_mut() {
                    s.on_voice_end();
                }
            });
            return Edit::Interrupted;
        }
        let proxy: Option<Retained<AnyObject>> = unsafe { msg_send![&*c, client] };
        let Some(proxy) = proxy else {
            return Edit::Guarded;
        };

        // Single-owner arbitration (ADR-0005): deterministically clear any active
        // Pinyin pre-edit and hide the candidate panel before acquiring the voice lease.
        let cleared_typing = SESSION.with_borrow_mut(|slot| {
            slot.as_mut()
                .map(InlineSession::on_voice_begin)
                .unwrap_or(false)
        });
        if cleared_typing {
            client_set_marked_text(&proxy, "", 0);
        }
        hide_panel();

        let caret = CaretContext {
            after_caret: imk_after_caret(&proxy),
            // Single-line role is decided by the host Accessibility snapshot.
            // This lease only supplies the IMK suffix captured before preview.
            single_line_field: false,
        };
        let client = Client {
            pid: p.target,
            owner: Weak::from_retained(&c),
            proxy,
        };
        let Some(edit) = Composition::new(client) else {
            SESSION.with_borrow_mut(|slot| {
                if let Some(s) = slot.as_mut() {
                    s.on_voice_end();
                }
            });
            return Edit::Guarded;
        };
        LEASE.set(Some(Lease {
            session: p.session,
            pid: p.target,
            updated: Instant::now(),
            edit,
            caret,
        }));
        return Edit::Applied;
    }
    let Some(mut l) = existing else {
        SESSION.with_borrow_mut(|slot| {
            if let Some(s) = slot.as_mut() {
                s.on_voice_end();
            }
        });
        return Edit::Interrupted;
    };
    if l.pid != p.target || l.session != p.session {
        LEASE.set(Some(l));
        return Edit::Interrupted;
    }
    match p.op {
        Op::Update => {
            let r = l.edit.preview(&p.text);
            if r == Edit::Applied && is_current(&c) {
                l.updated = Instant::now();
                LEASE.set(Some(l));
            } else {
                SESSION.with_borrow_mut(|slot| {
                    if let Some(s) = slot.as_mut() {
                        s.on_voice_end();
                    }
                });
            }
            r
        }
        Op::Finish => {
            // The host already applied the preference and single-line rule.
            // Reapply with the IMK suffix so a missed Accessibility read still
            // drops a period before existing text. The transform is idempotent.
            let text = apply_trailing_punctuation(&p.text, &l.caret, false);
            let r = l.edit.finish(Some(&text));
            SESSION.with_borrow_mut(|slot| {
                if let Some(s) = slot.as_mut() {
                    s.on_voice_end();
                }
            });
            r
        }
        Op::Cancel => {
            let r = l.edit.finish(None);
            SESSION.with_borrow_mut(|slot| {
                if let Some(s) = slot.as_mut() {
                    s.on_voice_end();
                }
            });
            r
        }
        Op::Begin => Edit::Interrupted,
    }
}

fn expire(_: MainThreadMarker) {
    if LEASE.with_borrow(|l| {
        l.as_ref()
            .is_some_and(|l| l.updated.elapsed() > Duration::from_secs(70))
    }) {
        cancel_voice_lease();
    }
    refresh_dictionary_if_changed();
    later(Duration::from_secs(1), expire)
}

fn init_typing_session(
    bundle: &NSBundle,
) -> anyhow::Result<(InlineSession<UnifiedEngine>, PathBuf)> {
    let resources = bundle.resourcePath().map(|p| PathBuf::from(p.to_string()));
    let shared_dir = resolve_shared_data_dir(resources.as_deref())?;
    let config = UserDictionaryConfig::default_for_shared_dir(shared_dir.clone())?;
    let opened = open_typing_engine(config)?;
    if let Some(message) = opened.fallback {
        eprintln!("chimein-inline: {}", message.en);
    }
    let dict = PersonalDictionary::default_path()
        .and_then(|p| PersonalDictionary::load(&p))
        .unwrap_or_default();
    let fused = PersonalDictionaryTypingEngine::new(opened.engine, dict);
    Ok((InlineSession::new(fused), shared_dir))
}

fn verify_typing_and_panel(mtm: MainThreadMarker, bundle: &NSBundle) -> anyhow::Result<()> {
    let mut session = init_typing_session(bundle)?.0;
    let mut last_state = None;
    for ch in "nihao".chars() {
        let actions = session.on_key_down(&KeyEventInput {
            chars: Some(ch.to_string()),
            ..Default::default()
        });
        if let Some(MarkedUpdate::Composing(state)) = actions.marked {
            last_state = Some(state);
        }
    }
    let state = last_state.ok_or_else(|| anyhow::anyhow!("librime produced no composition"))?;
    let top = state
        .candidates
        .first()
        .map(|c| c.text.as_str())
        .unwrap_or("");
    if top != "你好" {
        anyhow::bail!("unexpected top candidate for `nihao`: {top:?}");
    }
    let layout = compute_panel_layout(&state, estimate_text_width)
        .ok_or_else(|| anyhow::anyhow!("candidate panel produced empty layout"))?;
    if layout.items.is_empty() {
        anyhow::bail!("candidate panel layout has no items");
    }
    ensure_panel(mtm);
    PANEL_UI.with_borrow(|slot| {
        let panel = slot
            .as_ref()
            .expect("candidate panel initialized during verification");
        assert!(!panel.window.canBecomeKeyWindow());
        assert!(!panel.window.canBecomeMainWindow());
    });
    hide_panel();
    session.engine_mut().reset();
    Ok(())
}

fn system_locale() -> Locale {
    if let Ok(env_lang) = std::env::var("CHIMEIN_LANG") {
        if !env_lang.is_empty() {
            return Locale::from_tag(&env_lang);
        }
    }
    NSLocale::preferredLanguages()
        .firstObject()
        .map(|lang| Locale::from_tag(&lang.to_string()))
        .unwrap_or(Locale::En)
}

fn resolve_ui_language() -> (Option<Locale>, Strings) {
    let saved = Preferences::default_path()
        .ok()
        .and_then(|p| Preferences::load(&p).ok())
        .and_then(|p| p.ui_language);
    let effective = saved.unwrap_or_else(system_locale);
    (saved, Strings::new(effective))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DictationMenuState {
    Starting,
    Ready,
    Recording,
}

#[derive(Debug, PartialEq, Eq)]
struct ImeMenuSpec {
    mode_toggle: &'static str,
    dictation_status: &'static str,
    dictation_toggle: &'static str,
    settings: &'static str,
    permissions: &'static str,
}

fn ime_menu_spec(zh: bool, english: bool, dictation: DictationMenuState) -> ImeMenuSpec {
    let p = |cn: &'static str, en: &'static str| if zh { cn } else { en };
    let mode_toggle = if english {
        p("切换到中文", "Switch to Chinese")
    } else {
        p("切换到英文", "Switch to English")
    };
    let dictation_status = match dictation {
        DictationMenuState::Recording => p("语音听写 · 正在录音", "Dictation · Recording"),
        DictationMenuState::Ready => p("语音听写 · 就绪", "Dictation · Ready"),
        DictationMenuState::Starting => p("语音听写 · 启动中", "Dictation · Starting"),
    };
    let dictation_toggle = if dictation == DictationMenuState::Recording {
        p("停止语音听写", "Stop Dictation")
    } else {
        p("开始语音听写", "Start Dictation")
    };
    ImeMenuSpec {
        mode_toggle,
        dictation_status,
        dictation_toggle,
        settings: p("茶米输入法设置…", "ChimeIn Settings…"),
        permissions: p("检查语音听写权限…", "Check Dictation Permissions…"),
    }
}

fn current_dictation_state() -> DictationMenuState {
    match host_running_pid() {
        Some(pid) if wire::is_host_recording(pid) => DictationMenuState::Recording,
        Some(pid) if wire::is_host_ready(pid) => DictationMenuState::Ready,
        _ => DictationMenuState::Starting,
    }
}

thread_local! {
    static MENU_ACTIONS: RefCell<Vec<Retained<MenuAction>>> = const { RefCell::new(Vec::new()) };
}

fn request_ui_language(choice: Option<Locale>) {
    if host_running_pid().is_some() {
        open_host(HostRequest::SetLanguage(choice));
        return;
    }
    if let Ok(path) = Preferences::default_path() {
        let mut prefs = Preferences::load(&path).unwrap_or_default();
        let _ = prefs.save_ui_language(&path, choice);
    }
    open_host(HostRequest::Background);
}

fn ime_menu(mtm: MainThreadMarker, controller: &Controller) -> Retained<NSMenu> {
    let (choice, strings) = resolve_ui_language();
    let zh = strings.is_zh();
    let menu = NSMenu::new(mtm);
    let english = SESSION.with_borrow(|slot| {
        slot.as_ref()
            .is_some_and(|session| session.mode() == chimein_core::typing::TypingMode::English)
    });
    let spec = ime_menu_spec(zh, english, current_dictation_state());
    let add_controller_item = |title: &str, action: objc2::runtime::Sel| {
        let item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &NSString::from_str(title),
                Some(action),
                &NSString::from_str(""),
            )
        };
        unsafe { item.setTarget(Some(controller)) };
        menu.addItem(&item);
    };
    let add_disabled_label = |title: &str| {
        let item = NSMenuItem::new(mtm);
        item.setTitle(&NSString::from_str(title));
        item.setEnabled(false);
        menu.addItem(&item);
    };

    add_controller_item(spec.mode_toggle, sel!(toggleLanguage:));
    menu.addItem(&NSMenuItem::separatorItem(mtm));
    add_disabled_label(spec.dictation_status);
    add_controller_item(spec.dictation_toggle, sel!(toggleDictation:));
    menu.addItem(&NSMenuItem::separatorItem(mtm));
    add_controller_item(spec.settings, sel!(showPreferences:));
    add_controller_item(spec.permissions, sel!(checkDictationPermissions:));

    let mut actions = Vec::new();
    let language =
        chimein_macos::menu::language_item(mtm, strings, choice, &mut actions, request_ui_language);
    menu.addItem(&language);
    MENU_ACTIONS.set(actions);
    menu
}

#[derive(Clone, Copy)]
enum HostRequest {
    Background,
    Settings,
    Permissions,
    ToggleDictation,
    SetLanguage(Option<Locale>),
}

struct PendingHostRequest {
    request: HostRequest,
    attempts: u8,
}

thread_local! {
    static PENDING_HOST_REQUEST: RefCell<Option<PendingHostRequest>> = const { RefCell::new(None) };
}

fn host_running_pid() -> Option<i32> {
    NSRunningApplication::runningApplicationsWithBundleIdentifier(&NSString::from_str(wire::HOST))
        .iter()
        .find_map(|app| {
            let path = PathBuf::from(app.executableURL()?.path()?.to_string());
            wire::host_path_allowed(&path).then(|| app.processIdentifier())
        })
}

fn post_host_notification(request: HostRequest) {
    let name = match request {
        HostRequest::Permissions => wire::SHOW_PERMISSIONS,
        HostRequest::Settings | HostRequest::Background => wire::SHOW_SETTINGS,
        HostRequest::ToggleDictation => wire::TOGGLE_DICTATION,
        HostRequest::SetLanguage(None) => wire::SET_LANGUAGE_SYSTEM,
        HostRequest::SetLanguage(Some(Locale::ZhHans)) => wire::SET_LANGUAGE_ZH,
        HostRequest::SetLanguage(Some(Locale::En)) => wire::SET_LANGUAGE_EN,
    };
    wire::post_notification(name);
}

fn spawn_host(request: HostRequest) {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let Some(host) = exe.parent().map(|dir| dir.join("chimein")) else {
        return;
    };
    if !host.is_file() {
        return;
    }
    let flag = match request {
        HostRequest::Background | HostRequest::ToggleDictation | HostRequest::SetLanguage(_) => {
            "--ime-service"
        }
        HostRequest::Settings => "--show-settings",
        HostRequest::Permissions => "--show-permissions",
    };
    let mut command = std::process::Command::new(&host);
    command.arg(flag);
    if let Ok(dir) = std::env::var("CHIMEIN_DATA_DIR") {
        command.env("CHIMEIN_DATA_DIR", dir);
    }
    let _ = command.spawn();
    if matches!(
        request,
        HostRequest::ToggleDictation | HostRequest::SetLanguage(_)
    ) {
        let already_scheduled = PENDING_HOST_REQUEST.with_borrow(Option::is_some);
        PENDING_HOST_REQUEST.set(Some(PendingHostRequest {
            request,
            attempts: 0,
        }));
        if !already_scheduled {
            later(Duration::from_millis(150), flush_pending_host_request);
        }
    }
}

fn flush_pending_host_request(_: MainThreadMarker) {
    let Some(mut pending) = PENDING_HOST_REQUEST.take() else {
        return;
    };
    match host_running_pid() {
        Some(pid) if wire::is_host_ready(pid) => {
            post_host_notification(pending.request);
        }
        Some(_) if pending.attempts < 40 => {
            pending.attempts += 1;
            PENDING_HOST_REQUEST.set(Some(pending));
            later(Duration::from_millis(150), flush_pending_host_request);
        }
        Some(_) => {
            // Best-effort final delivery after waiting ~6s for cold startup.
            post_host_notification(pending.request);
        }
        None => {
            spawn_host(pending.request);
        }
    }
}

fn open_host(request: HostRequest) {
    if let Some(pid) = host_running_pid() {
        if matches!(request, HostRequest::Background) {
            return;
        }
        if wire::is_host_ready(pid) {
            PENDING_HOST_REQUEST.set(None);
            post_host_notification(request);
            return;
        }
        // Host is still finishing cold startup before registering distributed observers;
        // queue the latest UI request and deliver it once the ready marker appears.
        let already_scheduled = PENDING_HOST_REQUEST.with_borrow(Option::is_some);
        PENDING_HOST_REQUEST.set(Some(PendingHostRequest {
            request,
            attempts: 0,
        }));
        if !already_scheduled {
            later(Duration::from_millis(150), flush_pending_host_request);
        }
        return;
    }
    PENDING_HOST_REQUEST.set(None);
    spawn_host(request);
}

fn register_input_source() -> anyhow::Result<()> {
    let path = wire::current_bundle_path()?;
    let status = wire::register_input_source(&path, false)?;
    println!("{status}");
    Ok(())
}

fn run_panel_preview(mtm: MainThreadMarker, args: &[String]) -> anyhow::Result<()> {
    let pos = args
        .iter()
        .position(|a| a == "--preview-panel")
        .unwrap_or(0);
    let mode = args.get(pos + 1).map(String::as_str).unwrap_or("light");
    let dark = mode == "dark";
    let theme = args
        .windows(2)
        .find_map(|w| (w[0] == "--theme").then_some(w[1].as_str()))
        .map(|value| match value {
            "chami_warm_paper" => AppearanceTheme::ChamiWarmPaper,
            _ => AppearanceTheme::SystemNative,
        })
        .unwrap_or_default();
    let seconds: u64 = args
        .windows(2)
        .find_map(|w| (w[0] == "--seconds").then_some(w[1].as_str()))
        .and_then(|v| v.parse().ok())
        .unwrap_or(4);

    let state = CompositionState {
        preedit: "ni hao".into(),
        caret_utf16: 6,
        raw_input: "nihao".into(),
        candidates: vec![
            chimein_core::typing::Candidate::engine("你好", None),
            chimein_core::typing::Candidate::personal("ChimeIn", None),
            chimein_core::typing::Candidate::engine("拟好", None),
            chimein_core::typing::Candidate::engine("尼豪", None),
            chimein_core::typing::Candidate::engine("泥嚎", None),
        ],
        highlighted_index: 0,
        page_no: 0,
        has_more: true,
    };

    ensure_panel(mtm);
    let layout = PANEL_STATE
        .with_borrow_mut(|panel_state| {
            panel_state.set_theme(theme);
            panel_state.set_dark_mode(dark);
            panel_state
                .show(&state, measure_text_appkit)
                .then(|| panel_state.layout.clone())
                .flatten()
        })
        .ok_or_else(|| anyhow::anyhow!("preview panel produced empty layout"))?;

    let screen = visible_screen_for_caret(mtm, Rect::default());
    let placed = Rect::new(
        (screen.x + (screen.width - layout.width) * 0.5).round(),
        (screen.y + (screen.height - layout.height) * 0.55).round(),
        layout.width,
        layout.height,
    );
    let frame = NSRect::new(
        NSPoint::new(placed.x, placed.y),
        NSSize::new(placed.width, placed.height),
    );
    let view_bounds = NSRect::new(
        NSPoint::new(0.0, 0.0),
        NSSize::new(placed.width, placed.height),
    );
    let palette = PANEL_STATE.with_borrow(|panel_state| panel_state.palette());

    let mut win_id: isize = 0;
    PANEL_UI.with_borrow(|slot| {
        if let Some(panel) = slot.as_ref() {
            let appearance_name = if dark {
                unsafe { NSAppearanceNameDarkAqua }
            } else {
                unsafe { NSAppearanceNameAqua }
            };
            let appearance = NSAppearance::appearanceNamed(appearance_name);
            panel.window.setAppearance(appearance.as_deref());
            panel.backdrop.setAppearance(appearance.as_deref());
            panel.backdrop.setMaterial(ns_material(palette.material));
            panel.window.setFrame_display(frame, true);
            panel.backdrop.setFrame(view_bounds);
            if let Some(layer) = panel.backdrop.layer() {
                layer.setCornerRadius(PANEL_CORNER_RADIUS);
                layer.setMasksToBounds(true);
            }
            panel.view.setFrame(view_bounds);
            panel.view.setNeedsDisplay(true);
            panel.window.invalidateShadow();
            panel.window.orderFrontRegardless();
            win_id = panel.window.windowNumber();
        }
    });
    println!("PREVIEW_WINDOW_ID={win_id}");
    println!(
        "PREVIEW_RECT={},{},{},{}",
        placed.x, placed.y, placed.width, placed.height
    );
    let app = NSApplication::sharedApplication(mtm);
    later(Duration::from_secs(seconds), |_| {
        hide_panel();
        std::process::exit(0);
    });
    app.run();
    Ok(())
}

fn main() -> anyhow::Result<()> {
    let mtm = MainThreadMarker::new().unwrap();
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--register-input-source") {
        return register_input_source();
    }
    let app = NSApplication::sharedApplication(mtm);
    let _ = Controller::class();
    let _ = CandidatePanel::class();
    let _ = CandidatePanelView::class();
    if args.iter().any(|a| a == "--preview-panel") {
        return run_panel_preview(mtm, &args);
    }
    let bundle = NSBundle::mainBundle();
    let name = bundle
        .objectForInfoDictionaryKey(&NSString::from_str("InputMethodConnectionName"))
        .and_then(|v| v.downcast::<NSString>().ok())
        .ok_or_else(|| anyhow::anyhow!("Missing IMK connection name"))?;
    let bundle_id = bundle
        .bundleIdentifier()
        .unwrap_or_else(|| NSString::from_str(wire::IME));
    let _server = unsafe {
        IMKServer::initWithName_bundleIdentifier(IMKServer::alloc(), Some(&name), Some(&bundle_id))
    }
    .ok_or_else(|| anyhow::anyhow!("IMK server unavailable"))?;
    if std::env::args().any(|a| a == "--verify-server") {
        verify_typing_and_panel(mtm, &bundle)?;
        let (_, strings) = resolve_ui_language();
        let spec = ime_menu_spec(strings.is_zh(), false, DictationMenuState::Ready);
        anyhow::ensure!(
            !spec.settings.is_empty() && !spec.dictation_toggle.is_empty(),
            "input method menu is incomplete"
        );
        println!("ChimeIn IMKServer initialized; ChimeInInputController loaded");
        return Ok(());
    }
    open_host(HostRequest::Background);

    match init_typing_session(&bundle) {
        Ok((session, shared_dir)) => {
            SESSION.set(Some(session));
            DICT_WATCHER.set(Some(DictionaryWatcher::new(shared_dir)));
        }
        Err(err) => {
            eprintln!("chimein-inline: librime initialization failed: {err:#}");
        }
    }

    let listener = wire::listen()?;
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            boundary((), || {
                autoreleasepool(|_| {
                    if wire::authenticate(&stream, wire::HOST_PEER).is_err() {
                        return;
                    }
                    let Ok(p) = wire::receive(&mut stream) else {
                        return;
                    };
                    let start = Instant::now();
                    let (tx, rx) = std::sync::mpsc::channel();
                    on_main(move |_| {
                        let result = if start.elapsed() < Duration::from_millis(400) {
                            boundary(Edit::Uncertain, || process(p))
                        } else {
                            Edit::Interrupted
                        };
                        let _ = tx.send(result);
                    });
                    let _ = wire::reply(
                        &mut stream,
                        rx.recv_timeout(Duration::from_millis(500))
                            .unwrap_or(Edit::Uncertain),
                    );
                })
            });
        }
    });
    expire(mtm);
    app.run();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chimein_core::typing::{CandidateSource, TypingMode};
    use chimein_macos::inline_ime::{
        KEY_DELETE, KEY_DOWN_ARROW, KEY_ESCAPE, KEY_RETURN, KEY_SPACE, KEY_TAB,
    };
    use objc2_foundation::NSUUID;

    fn make_real_session(
        dir: &std::path::Path,
        dict: PersonalDictionary,
    ) -> InlineSession<UnifiedEngine> {
        let shared = resolve_shared_data_dir(None).expect("resolve shared Rime data dir");
        let cfg = UserDictionaryConfig::for_app_data_dir(shared, dir);
        let rime = RimeTypingEngine::new(cfg).expect("init RimeTypingEngine");
        InlineSession::new(PersonalDictionaryTypingEngine::new(rime, dict))
    }

    fn type_chars(session: &mut InlineSession<UnifiedEngine>, text: &str) -> ImeActions {
        let mut last = ImeActions::default();
        for ch in text.chars() {
            last = session.on_key_down(&KeyEventInput {
                chars: Some(ch.to_string()),
                ..Default::default()
            });
        }
        last
    }

    #[test]
    fn register_path_requires_app_bundle_layout() {
        let err = wire::current_bundle_path().unwrap_err().to_string();
        assert!(
            err.contains("ChimeIn.app/Contents/MacOS")
                || err.contains("Contents/MacOS")
                || err.contains("bundle path is incomplete")
                || err.contains("no parent directory"),
            "{err}"
        );
    }

    #[test]
    fn enriched_ime_menu_covers_mode_dictation_settings_and_omits_last_result() {
        let zh_idle = ime_menu_spec(true, false, DictationMenuState::Ready);
        assert_eq!(zh_idle.mode_toggle, "切换到英文");
        assert_eq!(zh_idle.dictation_status, "语音听写 · 就绪");
        assert_eq!(zh_idle.dictation_toggle, "开始语音听写");
        assert_eq!(zh_idle.settings, "茶米输入法设置…");
        assert_eq!(zh_idle.permissions, "检查语音听写权限…");

        let zh_rec = ime_menu_spec(true, true, DictationMenuState::Recording);
        assert_eq!(zh_rec.mode_toggle, "切换到中文");
        assert_eq!(zh_rec.dictation_status, "语音听写 · 正在录音");
        assert_eq!(zh_rec.dictation_toggle, "停止语音听写");

        let en_start = ime_menu_spec(false, false, DictationMenuState::Starting);
        assert_eq!(en_start.mode_toggle, "Switch to English");
        assert_eq!(en_start.dictation_status, "Dictation · Starting");
        assert_eq!(en_start.dictation_toggle, "Start Dictation");
        assert_eq!(en_start.settings, "ChimeIn Settings…");
        assert_eq!(en_start.permissions, "Check Dictation Permissions…");

        for spec in [zh_idle, zh_rec, en_start] {
            for label in [
                spec.mode_toggle,
                spec.dictation_status,
                spec.dictation_toggle,
                spec.settings,
                spec.permissions,
            ] {
                assert!(!label.contains("最近成功"));
                assert!(!label.contains("Recent Result"));
                assert!(!label.contains("Last Successful"));
            }
        }
    }

    #[test]
    fn real_librime_inline_session_typing_paging_personal_dict_shift_and_voice_arbitration() {
        let dir = std::env::temp_dir().join(format!(
            "chimein-inline-test-{}-{}",
            std::process::id(),
            NSUUID::UUID().UUIDString()
        ));
        std::fs::create_dir_all(&dir).unwrap();

        let mut dict = PersonalDictionary::default();
        dict.upsert("chime".into(), "ChimeIn".into(), vec!["chimein".into()])
            .unwrap();
        let mut session = make_real_session(&dir, dict);

        // 1. Pinyin typing + Space commit.
        let actions = type_chars(&mut session, "nihao");
        assert!(actions.consumed);
        let state = match actions.marked {
            Some(MarkedUpdate::Composing(s)) => s,
            other => panic!("expected Composing, got {other:?}"),
        };
        assert_eq!(state.candidates[0].text, "你好");
        let committed = session.on_key_down(&KeyEventInput {
            key_code: KEY_SPACE,
            ..Default::default()
        });
        assert_eq!(committed.commit_text.as_deref(), Some("你好"));
        assert!(!session.is_composing());

        // 2. PersonalDictionary fusion + Space commit.
        let pd = type_chars(&mut session, "chimein");
        let pd_state = match pd.marked {
            Some(MarkedUpdate::Composing(s)) => s,
            other => panic!("expected Composing for chimein, got {other:?}"),
        };
        assert_eq!(pd_state.candidates[0].text, "ChimeIn");
        assert_eq!(
            pd_state.candidates[0].source,
            CandidateSource::PersonalDictionary
        );
        let pd_commit = session.on_key_down(&KeyEventInput {
            key_code: KEY_SPACE,
            ..Default::default()
        });
        assert_eq!(pd_commit.commit_text.as_deref(), Some("ChimeIn"));

        // 3. Paging with '=' / '-' / Tab and ArrowDown selection.
        let p0 = match type_chars(&mut session, "shi").marked {
            Some(MarkedUpdate::Composing(s)) => s,
            other => panic!("expected Composing for shi, got {other:?}"),
        };
        assert_eq!(p0.page_no, 0);
        assert!(p0.has_more);
        let p1 = match session
            .on_key_down(&KeyEventInput {
                key_code: KEY_TAB,
                ..Default::default()
            })
            .marked
        {
            Some(MarkedUpdate::Composing(s)) => s,
            other => panic!("expected page 1 after Tab, got {other:?}"),
        };
        assert_eq!(p1.page_no, 1);
        let back = match session
            .on_key_down(&KeyEventInput {
                chars: Some("-".into()),
                ..Default::default()
            })
            .marked
        {
            Some(MarkedUpdate::Composing(s)) => s,
            other => panic!("expected page 0 after '-', got {other:?}"),
        };
        assert_eq!(back.page_no, 0);
        let moved = match session
            .on_key_down(&KeyEventInput {
                key_code: KEY_DOWN_ARROW,
                ..Default::default()
            })
            .marked
        {
            Some(MarkedUpdate::Composing(s)) => s,
            other => panic!("expected Composing after ArrowDown, got {other:?}"),
        };
        assert_eq!(moved.highlighted_index, 1);
        let esc = session.on_key_down(&KeyEventInput {
            key_code: KEY_ESCAPE,
            ..Default::default()
        });
        assert!(esc.consumed);
        assert_eq!(esc.marked, Some(MarkedUpdate::Clear));
        assert!(!session.is_composing());

        // 4. Backspace + Enter raw commit.
        let _ = type_chars(&mut session, "abc");
        let _ = session.on_key_down(&KeyEventInput {
            key_code: KEY_DELETE,
            ..Default::default()
        });
        let raw = session.on_key_down(&KeyEventInput {
            key_code: KEY_RETURN,
            ..Default::default()
        });
        assert_eq!(raw.commit_text.as_deref(), Some("ab"));

        // 5. Voice Begin arbitration clears active Pinyin pre-edit and restores Chinese typing afterward.
        let _ = type_chars(&mut session, "zhongwen");
        assert!(session.is_composing());
        assert!(session.on_voice_begin());
        assert!(!session.is_composing());
        assert!(session.is_voice_active());
        session.on_voice_end();
        assert!(!session.is_voice_active());
        assert_eq!(session.mode(), TypingMode::Chinese);
        let resumed = type_chars(&mut session, "ceshi");
        assert!(matches!(
            resumed.marked,
            Some(MarkedUpdate::Composing(ref s)) if s.candidates[0].text == "测试"
        ));

        // 6. Lone Shift tap commits raw pre-edit and toggles to English mode.
        let t0 = Instant::now();
        session.on_flags_changed(true, false, t0);
        let toggled = session.on_flags_changed(false, false, t0 + Duration::from_millis(90));
        assert_eq!(toggled.commit_text.as_deref(), Some("ceshi"));
        assert_eq!(toggled.mode_changed, Some(TypingMode::English));
        assert!(
            !session
                .on_key_down(&KeyEventInput {
                    chars: Some("a".into()),
                    ..Default::default()
                })
                .consumed
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
