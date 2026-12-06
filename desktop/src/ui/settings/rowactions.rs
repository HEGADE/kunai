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
        .px(px(if long { 5. } else { 6. }))
        .py(px(2.))
        .rounded(px(5.))
        .border(px(0.5))
        .border_color(if recording { l.accent } else { l.control_border })
        .bg(if recording { l.group } else { l.tab_bg })
        .font_family(if long { theme::SANS } else { theme::MONO })
        .text_size(px(11.5))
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
        .size(px(24.))
        .rounded(px(6.))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .when(open, |d| d.bg(l.hover))
        .hover(|s| s.bg(look().hover))
        .tooltip(tip("More"))
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(on_click)
        .child(ico("dots-three", 16., l.text2))
}

/// A white bordered button for an action too long to be a link: it stays
/// short ("Move back"), and what it does is said in the note under the group.
pub fn secondary(id: impl Into<ElementId>, text: impl Into<SharedString>, on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Stateful<Div> {
    let l = look();
    div()
        .id(id.into())
        .flex_none()
        .h(px(look::CONTROL_H))
        .px(px(10.))
        .rounded(px(6.))
        .bg(l.group)
        .border(px(0.5))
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
    div().id(id.into()).flex_none().whitespace_nowrap().font_weight(FontWeight::MEDIUM).text_color(l.text3).child(text.into())
}
