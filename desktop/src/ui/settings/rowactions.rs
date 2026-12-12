// What a row's cluster offers to press, beside its value (rows.rs has the
// layout rule): the blue text link that is a row's one inline action, its red
// and greyed forms, the overflow button that holds the actions past that one,
// the white button for an action too long to be a link, and a keycap for a
// shortcut being shown or recorded.

use super::look::{self, look};
use super::rows::{ico, tip};
use crate::theme;
use gpui::{App, BoxShadow, ClickEvent, Div, ElementId, FontWeight, SharedString, Stateful, Window, div, hsla, point, prelude::*, px};

/// A key or a shortcut as a keycap, accent-ringed while it is being recorded.
/// Mono, as keys are, unless it is spelled out long ("Ctrl+Shift+Space",
/// where a Mac has symbols), when the UI face keeps it short enough to sit
/// beside its action.
pub fn keycap(shown: impl Into<SharedString>, recording: bool) -> Div {
    let l = look();
    let shown: SharedString = shown.into();
    let long = shown.chars().count() > 10;
    div()
        .flex_none()
        .px(px(if long { 6. } else { 8. }))
        .py(px(3.))
        .rounded(px(6.))
        .border(px(0.5))
        .border_color(if recording { l.accent } else { l.control_border })
        .bg(if recording { l.control } else { l.tag_bg })
        .font_family(if long { theme::SANS } else { theme::MONO })
        .text_size(px(12.))
        .text_color(if recording { l.accent } else { l.text })
        .child(shown)
}

/// The row's overflow: a small icon button that opens its menu, for the
/// actions past the one a row shows inline. Its owner must be `relative` and
/// carry the menu (`SettingsView::row_menu`).
pub fn more(id: impl Into<ElementId>, open: bool, on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Stateful<Div> {
    let l = look();
    div()
        .id(id.into())
        .flex_none()
        .ml_auto()
        .mr(px(-6.))
        .size(px(28.))
        .rounded(px(7.))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .when(open, |d| d.bg(l.hover))
        .hover(|s| s.bg(look().hover))
        .tooltip(tip("More"))
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(on_click)
        .child(ico("line-dots", 16., l.text3))
}

/// A white bordered button for an action too long to be a link: it stays
/// short ("Move back"), and what it does is said in the note under the group.
pub fn secondary(id: impl Into<ElementId>, text: impl Into<SharedString>, on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Stateful<Div> {
    let l = look();
    div()
        .id(id.into())
        .flex_none()
        .ml_auto()
        .h(px(look::CONTROL_H))
        .px(px(12.))
        .rounded(px(8.))
        .bg(l.control)
        .border(px(if crate::theme::is_dark() { 1. } else { 0.5 }))
        .border_color(l.control_border)
        .shadow(vec![BoxShadow { color: hsla(0., 0., 0., 0.06), offset: point(px(0.), px(1.)), blur_radius: px(1.), spread_radius: px(0.), inset: false }])
        .flex()
        .items_center()
        .whitespace_nowrap()
        .text_size(px(look::SMALL))
        .font_weight(FontWeight::MEDIUM)
        .text_color(l.text)
        .cursor_pointer()
        .hover(|s| s.bg(look().hover))
        .active(|s| s.opacity(crate::ui::motion::press::DIM))
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(on_click)
        .child(text.into())
}

/// A blue text link: a row's one inline action, last in its cluster.
pub fn link(id: impl Into<ElementId>, text: impl Into<SharedString>, on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Stateful<Div> {
    let l = look();
    div()
        .id(id.into())
        .flex_none()
        .ml_auto()
        .whitespace_nowrap()
        .font_weight(FontWeight::MEDIUM)
        .text_color(l.accent)
        .cursor_pointer()
        .hover(|s| s.opacity(0.75))
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(on_click)
        .child(text.into())
}

/// A link that removes something: red.
pub fn danger_link(id: impl Into<ElementId>, text: impl Into<SharedString>, on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Stateful<Div> {
    link(id, text, on_click).text_color(look().danger)
}

/// A link that is not available right now: grey, no click.
pub fn idle_link(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Stateful<Div> {
    let l = look();
    div().id(id.into()).flex_none().ml_auto().whitespace_nowrap().font_weight(FontWeight::MEDIUM).text_color(l.text3).child(text.into())
}

/// A segmented choice: in a row's column it fills it.
pub fn segmented(id: &str, options: &[(&str, &str)], current: &str, pick: impl Fn(String, &mut Window, &mut App) + Clone + 'static) -> Div {
    let options: Vec<(&str, &str, &str)> = options.iter().map(|(v, t)| (*v, *t, "")).collect();
    segmented_icons(id, &options, current, pick)
}

/// A segmented choice whose segments carry an icon before their word
/// (`""` for none).
pub fn segmented_icons(id: &str, options: &[(&str, &str, &str)], current: &str, pick: impl Fn(String, &mut Window, &mut App) + Clone + 'static) -> Div {
    let l = look();
    let mut bar = div().w_full().h(px(look::CONTROL_H)).flex().p(px(2.)).gap(px(2.)).rounded(px(8.)).bg(l.tab_bg);
    for (value, text, icon) in options {
        let on = *value == current;
        let value = value.to_string();
        let pick = pick.clone();
        bar = bar.child(
            div()
                .id(SharedString::from(format!("{id}-{value}")))
                .flex_1()
                .h_full()
                .px(px(8.))
                .rounded(px(6.))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(6.))
                .whitespace_nowrap()
                .text_size(px(look::LABEL))
                .text_color(if on { l.text } else { l.text2 })
                .when(on, |d| {
                    d.bg(l.control).font_weight(FontWeight::MEDIUM).shadow(vec![
                        BoxShadow { color: hsla(0., 0., 0., 0.08), offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(0.5), inset: false },
                        BoxShadow { color: hsla(0., 0., 0., 0.08), offset: point(px(0.), px(1.)), blur_radius: px(2.), spread_radius: px(0.), inset: false },
                    ])
                })
                .cursor_pointer()
                .when(!icon.is_empty(), |d| d.child(ico(icon, 13., if on { l.text } else { l.text2 })))
                .child(text.to_string())
                .on_click(move |_, w, cx| pick(value.clone(), w, cx)),
        );
    }
    bar
}
