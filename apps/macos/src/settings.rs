//! Shared layout and controls for the five settings destinations.
use crate::{NavTab, Palette, Strings};
use nsh_base::{button, select, switch, ButtonElement, SelectElement, SelectEntry, SelectValue};
use nsh_core::prelude::*;

const TITLE: Points = px(20.);
const BODY: Points = px(14.);
const CONTROL: Points = px(13.);
const NOTE: Points = px(12.);
const RADIUS: Points = px(7.);
const HEIGHT: Points = px(28.);
const DISABLED_SWITCH_OPACITY: f32 = 0.66;

pub fn label(p: Palette, value: impl IntoReactive<SharedString>) -> Text {
    text(value).text_size(BODY).text_color(rgb(p.text_primary))
}

pub fn row_title(p: Palette, title: &'static str) -> Text {
    label(p, title).font_weight(FontWeight::SEMIBOLD)
}

pub fn note(p: Palette, value: impl IntoReactive<SharedString>) -> Text {
    text(value)
        .text_size(NOTE)
        .text_color(rgb(p.text_secondary))
}

pub fn value(p: Palette, value: impl IntoReactive<SharedString>) -> Text {
    text(value)
        .text_size(CONTROL)
        .text_color(rgb(p.text_secondary))
}

pub fn page(p: Palette, title: &'static str, action: impl IntoElement) -> View {
    view().gap_4().pb_3().child(
        view()
            .flex_row()
            .items_center()
            .justify_between()
            .min_h(px(32.))
            .child(
                text(title)
                    .role(AccessibilityRole::Header)
                    .text_size(TITLE)
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(p.text_primary)),
            )
            .child(action),
    )
}

pub fn group(p: Palette, title: impl IntoReactive<SharedString>, rows: impl IntoElement) -> View {
    group_with_action(p, title, view(), rows)
}

pub fn group_with_action(
    p: Palette,
    title: impl IntoReactive<SharedString>,
    action: impl IntoElement,
    rows: impl IntoElement,
) -> View {
    view()
        .gap(px(6.))
        .child(
            actions()
                .justify_between()
                .child(note(p, title).font_weight(FontWeight::SEMIBOLD))
                .child(action),
        )
        .child(rows)
}

pub fn panel(p: Palette) -> View {
    view().bg(rgb(p.surface_card)).rounded(px(12.)).px(px(14.))
}

pub fn divider(p: Palette) -> View {
    view().h(px(1.)).bg(rgb(p.border_subtle))
}

pub fn row(left: impl IntoElement, right: impl IntoElement) -> View {
    view()
        .flex_row()
        .items_center()
        .gap_3()
        .min_h(px(44.))
        .py_2()
        .child(view().flex_1().gap_1().child(left))
        .child(right)
}

pub fn detail(
    p: Palette,
    name: impl IntoReactive<SharedString>,
    hint: impl IntoReactive<SharedString>,
) -> View {
    view().gap_1().child(label(p, name)).child(note(p, hint))
}

pub fn actions() -> View {
    view().flex_row().items_center().gap_2()
}

fn icon(color: u32, path: &'static str) -> CanvasView {
    canvas(move || {
        Painter::new()
            .line_width(1.65)
            .line_cap(nsh_core::canvas::LineCap::Round)
            .stroke_color(rgb(color))
            .stroke_svg(path)
    })
    .w(px(16.))
    .h(px(16.))
}

pub fn current(p: Palette, s: Strings) -> View {
    actions()
        .gap_1()
        .child(icon(p.text_secondary, "M2 8l4 4 8-8"))
        .child(value(p, s.pick("当前使用", "Active")))
}

pub fn sub_group(p: Palette) -> View {
    view()
        .ml(px(2.))
        .pl(px(12.))
        .mb(px(8.))
        .border_l(px(2.))
        .border_l_color(rgb(p.border_card))
        .gap(px(4.))
}

pub fn sub_row(left: impl IntoElement, right: impl IntoElement) -> View {
    view()
        .flex_row()
        .items_center()
        .gap_3()
        .min_h(px(32.))
        .py(px(2.))
        .child(view().flex_1().gap(px(2.)).child(left))
        .child(right)
}

pub fn sub_label(p: Palette, value: impl IntoReactive<SharedString>) -> Text {
    text(value)
        .text_size(CONTROL)
        .text_color(rgb(p.text_primary))
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Primary,
    Secondary,
    Link,
    Danger,
    DangerAction,
    Key,
}
pub use Kind::*;

pub fn action(
    p: Palette,
    kind: Kind,
    caption: impl IntoReactive<SharedString>,
    press: impl Fn() + 'static,
) -> ButtonElement {
    let (fill, border, ink) = match kind {
        Primary => (p.accent_primary, p.accent_primary, p.accent_on_primary),
        Secondary | Key => (p.surface_card_elevated, p.border_card, p.text_primary),
        Link => (p.surface_card, p.surface_card, p.accent_primary),
        Danger => (p.surface_card, p.surface_card, p.status_error),
        DangerAction => (p.surface_card, p.status_error, p.status_error),
    };
    let plain = matches!(kind, Link | Danger);
    button()
        .on_press(press)
        .h(HEIGHT)
        .px(px(if plain { 4. } else { 11. }))
        .justify_center()
        .items_center()
        .rounded(RADIUS)
        .border_1()
        .border_color(rgb(border))
        .bg(rgb(fill))
        .hover(|st| st.opacity(0.82))
        .active(|st| st.opacity(0.65))
        .disabled_style(|st| st.opacity(0.5))
        .focus_visible(|st| {
            st.border_color(rgb(if kind == Primary {
                p.text_primary
            } else if kind == DangerAction {
                p.status_error
            } else {
                p.accent_primary
            }))
        })
        .child(
            text(caption)
                .text_size(CONTROL)
                .text_color(rgb(ink))
                .when(matches!(kind, Primary | DangerAction), |t| {
                    t.font_weight(FontWeight::SEMIBOLD)
                })
                .when(kind == Key, |t| t.font_family("Menlo")),
        )
}

pub fn toggle(
    p: Palette,
    title: &'static str,
    checked: impl Fn() -> bool + 'static,
    disabled: impl Fn() -> bool + 'static,
    press: impl Fn() + 'static,
) -> impl IntoElement {
    let track = format!(
        "w-9 h-5 p-px rounded-full border bg-[#{:06x}] border-[#{:06x}] \
         disabled:bg-[#{:06x}] checked:bg-[#{:06x}] checked:border-[#{:06x}] \
         checked:disabled:bg-[#{:06x}] checked:disabled:border-[#{:06x}]",
        p.border_card,
        p.text_secondary,
        p.surface_card,
        p.accent_primary,
        p.accent_primary,
        p.accent_primary,
        p.accent_primary
    );
    let thumb = format!(
        "size-4 rounded-full border bg-[#{:06x}] border-[#{:06x}] \
         checked:border-[#{:06x}] checked:translate-x-4",
        p.surface_card, p.text_secondary, p.surface_card
    );
    switch()
        .checked(checked)
        .disabled(disabled)
        .accessibility_label(title)
        .on_change(move |_: &bool| press())
        .p(px(2.))
        .rounded_full()
        .border_1()
        .border_color(rgb(p.surface_card))
        .focus_visible(|st| st.border_color(rgb(p.accent_primary)))
        .hover(|st| st.border_color(rgb(p.text_secondary)))
        .active(|st| st.opacity(0.92))
        .disabled_style(|st| st.opacity(DISABLED_SWITCH_OPACITY))
        .track_class(SharedString::from(track))
        .thumb_class(SharedString::from(thumb))
}

pub fn popup(p: Palette) -> SharedString {
    format!(
        "p-1 rounded-lg border bg-[#{:06x}] border-[#{:06x}]",
        p.surface_card, p.border_card
    )
    .into()
}

pub fn trigger(p: Palette) -> View {
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_2()
        .px_2()
        .min_h(HEIGHT)
        .max_w(px(246.))
        .rounded(RADIUS)
        .bg(rgb(p.surface_card_elevated))
        .border_1()
        .border_color(rgb(p.border_card))
        .hover(|st| st.border_color(rgb(p.text_secondary)))
        .active(|st| st.opacity(0.7))
        .focus_visible(|st| st.border_color(rgb(p.accent_primary)))
        .disabled_style(|st| st.opacity(0.5))
}

pub fn picker(
    p: Palette,
    title: &'static str,
    caption: impl IntoReactive<SharedString>,
    selected: impl Fn() -> Option<SharedString> + 'static,
    choose: impl Fn(&str) + 'static,
) -> SelectElement {
    select()
        .accessibility_label(title)
        .value(move || SelectValue::Controlled(selected()))
        .trigger(
            trigger(p)
                .child(value(p, caption).flex_shrink(1.))
                .child(icon(p.text_secondary, "M4 6l4-4 4 4M4 10l4 4 4-4")),
        )
        .popup_class(popup(p))
        .item_class(SharedString::from(format!(
            "px-3 py-1.5 rounded-md focus:bg-[#{:06x}] selected:font-semibold",
            p.accent_tonal
        )))
        .render_item(move |e: &SelectEntry| {
            value(p, e.title.clone()).text_color(rgb(p.text_primary))
        })
        .on_change(move |v: &Option<SharedString>| {
            if let Some(id) = v {
                choose(id)
            }
        })
}

fn rail_bg(pal: Palette, selected: bool, hovered: bool) -> u32 {
    if selected {
        pal.accent_tonal
    } else if hovered {
        pal.surface_card_elevated
    } else {
        pal.surface_rail
    }
}

pub fn rail(
    pal: Palette,
    s: Strings,
    tab: Signal<NavTab>,
    mark: String,
    select: impl Fn(NavTab) + Copy + 'static,
) -> impl IntoElement {
    let compact = horizontal_size_class() == nsh_core::platform::SizeClass::Compact;
    let destination = move |target: NavTab, label: &'static str| {
        let selected = move || tab.get() == target;
        let ink = move || {
            rgb(if selected() {
                pal.accent_on_tonal
            } else {
                pal.text_secondary
            })
        };
        button()
            .on_press(move || select(target))
            .accessibility_label(label)
            .hover(move |st| st.bg(move || rgb(rail_bg(pal, selected(), true))))
            .selected(selected)
            .items_center()
            .px_1()
            .py_2()
            .gap_1()
            .rounded(px(12.))
            .border_1()
            .border_color(rgb(pal.surface_rail))
            .focus_visible(|st| st.border_color(rgb(pal.accent_primary)))
            .bg(move || rgb(rail_bg(pal, selected(), false)))
            .child(
                canvas(move || {
                    Painter::new()
                        .line_width(1.8)
                        .line_cap(nsh_core::canvas::LineCap::Round)
                        .stroke_color(ink())
                        .stroke_svg(target.icon())
                })
                .w(px(24.0))
                .h(px(24.0)),
            )
            .child(
                text(label)
                    .text_center()
                    .text_size(NOTE)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(ink),
            )
    };
    scroll()
        .w(px(if compact { 92.0 } else { 108.0 }))
        .bg(rgb(pal.surface_rail))
        .child(
            view()
                .gap_2()
                .px_1()
                .py_3()
                .child(
                    view()
                        .items_center()
                        .gap_1()
                        .py_2()
                        .child(image(mark.clone()).w(px(36.0)).h(px(36.0)))
                        .child(
                            text("ChimeIn")
                                .text_size(BODY)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(pal.text_primary)),
                        ),
                )
                .child(destination(NavTab::Dictation, s.dictation_tab()))
                .child(destination(NavTab::Writing, s.writing_tab()))
                .child(destination(NavTab::Dictionary, s.dictionary_tab()))
                .child(destination(NavTab::Models, s.models_tab()))
                .child(destination(NavTab::Privacy, s.privacy_tab())),
        )
}

pub fn meter(pal: Palette, energy: Signal<[f32; 24]>, active: Signal<bool>) -> View {
    let mut meter = view()
        .h(px(34.0))
        .items_center()
        .flex_row()
        .justify_between()
        .px_2();
    for i in 0..24 {
        meter = meter.child(
            view()
                .w(px(3.5))
                .rounded_full()
                .h(move || px(4.0 + energy.with(|a| a[i].clamp(0.0, 1.0)) * 26.0))
                .bg(move || {
                    if active.get() {
                        if i == 11 || i == 12 {
                            rgb(pal.status_local)
                        } else {
                            rgb(pal.accent_primary)
                        }
                    } else {
                        rgb(pal.border_card)
                    }
                }),
        );
    }
    meter
}

pub fn menu_item(
    p: Palette,
    caption: impl IntoReactive<SharedString>,
    destructive: bool,
    choose: impl Fn() + 'static,
) -> impl IntoElement {
    nsh_base::menu_item()
        .destructive(destructive)
        .on_select(choose)
        .rounded(RADIUS)
        .px_3()
        .py(px(6.))
        .min_w(px(128.))
        .hover(|st| st.bg(rgb(p.surface_card_elevated)))
        .focus(|st| st.bg(rgb(p.accent_tonal)))
        .child(value(p, caption).text_color(rgb(if destructive {
            p.status_error
        } else {
            p.text_primary
        })))
}

pub fn local(p: Palette, s: Strings) -> View {
    actions()
        .gap_1()
        .child(icon(p.status_local, "M2 3h12v9H2zM6 14h4"))
        .child(value(p, s.pick("在本机处理", "On this Mac")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rail_hover_preserves_selected_tonal_background() {
        for p in [Palette::light(), Palette::dark()] {
            assert_eq!(rail_bg(p, false, false), p.surface_rail);
            assert_eq!(rail_bg(p, false, true), p.surface_card_elevated);
            assert_eq!(rail_bg(p, true, false), p.accent_tonal);
            assert_eq!(rail_bg(p, true, true), p.accent_tonal);
        }
    }

    #[test]
    fn switch_boundaries_keep_non_text_contrast_in_both_appearances() {
        for p in [Palette::light(), Palette::dark()] {
            let panel = rgb(p.surface_card).to_hsla();
            let disabled = |color| panel.blend(rgb(color).opacity(DISABLED_SWITCH_OPACITY).into());
            let off_track = rgb(p.border_card).to_hsla();
            let off_edge = rgb(p.text_secondary).to_hsla();
            let on_track = rgb(p.accent_primary).to_hsla();
            // Enabled off: track outline against panel, thumb rim against track and thumb fill.
            assert!(panel.contrast_ratio(off_edge) >= 3.0);
            assert!(off_track.contrast_ratio(off_edge) >= 3.0);
            // Enabled on: track against panel and thumb fill (`surface_card`).
            assert!(panel.contrast_ratio(on_track) >= 3.0);
            // Disabled off: hollow `surface_card` track and thumb rim against `panel` and track.
            let disabled_edge = disabled(p.text_secondary);
            assert!(panel.contrast_ratio(disabled_edge) >= 3.0);
            // Disabled on: dimmed `accent_primary` track against `panel` and thumb fill.
            assert!(panel.contrast_ratio(disabled(p.accent_primary)) >= 3.0);
        }
        // Dark off track must stay calmer/darker than the active accent track.
        let dark = Palette::dark();
        assert!(
            rgb(dark.border_card).to_hsla().l < rgb(dark.accent_primary).to_hsla().l,
            "dark off switch track must stay darker than active accent track"
        );
    }
}
