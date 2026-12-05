// The pieces every Settings section is made of, in the Calm look. A section is
// part of one long page, so its rows are LIGHT: a name on the left, the
// control on the right, a hairline between rows and no box around them. The
// only thing set apart is a step in progress (`flow`), marked by a rule down
// its left side like an aside in a document.
//
// Also here: buttons in four weights, the switch, a status dot, a checkbox, a
// segmented control and a small menu for picking one of a few values. `card`
// is the boxed list the Add a machine sheet uses, which floats over the app.

use crate::assets::icon;
use crate::theme;
use gpui::{
    AnyElement, App, ClickEvent, Div, ElementId, FontWeight, IntoElement, Rgba, SharedString, Stateful,
    Window, deferred, div, prelude::*, px, rgb, svg,
};

pub fn ico(name: &str, size: f32, color: Rgba) -> impl IntoElement {
    svg().path(icon(name)).size(px(size)).flex_none().text_color(color)
}

/// A bordered box of rows, for a sheet floating over the app.
pub fn card() -> Div {
    let t = theme::calm();
    div().flex().flex_col().rounded(px(12.)).border_1().border_color(t.line).bg(t.box_bg).overflow_hidden()
}

/// A section's rows: flush with its heading, no box.
pub fn list() -> Div {
    div().flex().flex_col()
}

/// One row of a list. Rows after the first get a hairline above (`first`
/// false), which is all it takes to read as a list.
pub fn row(first: bool) -> Div {
    let t = theme::calm();
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .py(px(12.))
        .min_h(px(52.))
        .when(!first, |d| d.border_t_1().border_color(t.line))
}

/// A step in progress (signing an account in, a new schedule): set off by a
/// rule down its left side rather than a box, so the page stays one surface.
pub fn flow() -> Div {
    let t = theme::calm();
    div().mt(px(16.)).mb(px(4.)).pl(px(20.)).py(px(2.)).border_l_2().border_color(t.line_strong).flex().flex_col()
}

/// A flow's title, and the step it is on.
pub fn flow_head(title: impl Into<SharedString>, step: Option<&str>) -> Div {
    let t = theme::calm();
    div()
        .flex()
        .items_center()
        .justify_between()
        .mb(px(10.))
        .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).text_color(t.text).child(title.into()))
        .children(step.map(|s| div().text_size(px(12.)).text_color(t.text3).child(s.to_string())))
}

/// A section with nothing in it yet: one quiet line, and the way to start.
pub fn empty(text: impl Into<SharedString>, action: Option<AnyElement>) -> Div {
    let t = theme::calm();
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(14.))
        .child(div().text_size(px(13.5)).text_color(t.text3).child(text.into()))
        .children(action)
}

/// The quiet "+ Add ..." under a list that already has something in it.
pub fn add_button(id: impl Into<ElementId>, text: impl Into<SharedString>, on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Stateful<Div> {
    let t = theme::calm();
    div()
        .id(id.into())
        .mt(px(6.))
        .h(px(30.))
        .px(px(8.))
        .ml(px(-8.))
        .rounded(px(8.))
        .flex()
        .flex_none()
        .items_center()
        .gap(px(7.))
        .cursor_pointer()
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(t.text2)
        .hover(|s| s.bg(theme::calm().sunk))
        .child(ico("plus", 14., t.text3))
        .child(text.into())
        .on_click(on_click)
}

/// An action strip under a list or flow: buttons in a row.
pub fn actions() -> Div {
    div().mt(px(14.)).flex().flex_wrap().items_center().gap(px(8.))
}

/// The left side of a row: a name and, under it, what it means.
pub fn label(name: impl Into<SharedString>, sub: Option<SharedString>) -> Div {
    let t = theme::calm();
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(div().text_size(px(14.)).font_weight(FontWeight::MEDIUM).text_color(t.text).child(name.into()))
        .children(sub.map(sub_text))
}

/// The quiet line under a name.
pub fn sub_text(s: impl Into<SharedString>) -> Div {
    let t = theme::calm();
    div().text_size(px(12.5)).line_height(px(18.)).text_color(t.text3).child(s.into())
}

/// A line that warns: the same size, in the colour that means "needs you".
pub fn warn_text(s: impl Into<SharedString>) -> Div {
    let t = theme::calm();
    div().text_size(px(12.5)).line_height(px(18.)).text_color(t.ask).child(s.into())
}

pub fn bad_text(s: impl Into<SharedString>) -> Div {
    let t = theme::calm();
    div().text_size(px(12.5)).line_height(px(18.)).text_color(t.del).child(s.into())
}

pub fn mono_text(s: impl Into<SharedString>) -> Div {
    let t = theme::calm();
    div().font_family(theme::MONO).text_size(px(12.)).line_height(px(18.)).text_color(t.text2).child(s.into())
}

/// A note under a list: what to know, said once.
pub fn note(s: impl Into<SharedString>) -> Div {
    let t = theme::calm();
    div().mt(px(12.)).text_size(px(12.5)).line_height(px(19.)).text_color(t.text3).max_w(px(600.)).child(s.into())
}

/// A small heading between two groups inside one section.
pub fn subhead(s: impl Into<SharedString>) -> Div {
    let t = theme::calm();
    div().mt(px(26.)).mb(px(2.)).text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(t.text).child(s.into())
}

/// A paragraph of explanation under a section's blurb.
pub fn lead(s: impl Into<SharedString>) -> Div {
    let t = theme::calm();
    div().mb(px(8.)).text_size(px(13.5)).line_height(px(20.)).text_color(t.text2).max_w(px(600.)).child(s.into())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Dot {
    Off,
    On,
    Warn,
    Bad,
    Checking,
}

pub fn dot(kind: Dot) -> impl IntoElement {
    let t = theme::calm();
    let c = match kind {
        Dot::Off | Dot::Checking => t.line_strong,
        Dot::On => t.ok,
        Dot::Warn => t.ask,
        Dot::Bad => t.del,
    };
    div().flex_none().size(px(8.)).rounded_full().bg(c).when(kind == Dot::Checking, |d| d.opacity(0.5))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Weight {
    /// The one action a row or form exists for.
    Solid,
    /// An ordinary action.
    Plain,
    /// A quiet one beside others.
    Ghost,
    /// Removing something.
    Danger,
}

/// A button. `enabled` false greys it and drops the click.
pub fn button(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    weight: Weight,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let t = theme::calm();
    let (bg, fg, border): (Option<Rgba>, Rgba, Option<Rgba>) = match weight {
        // Clay, as the main action is everywhere else in the app.
        Weight::Solid => (Some(t.accent), rgb(0xffffff), None),
        Weight::Plain => (Some(t.box_bg), t.text, Some(t.line_strong)),
        Weight::Ghost => (None, t.text2, None),
        Weight::Danger => (None, t.del, None),
    };
    let mut b = div()
        .id(id.into())
        .flex_none()
        .h(px(30.))
        .px(px(12.))
        .rounded(px(8.))
        .flex()
        .items_center()
        .justify_center()
        .whitespace_nowrap()
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .when_some(bg, |d, c| d.bg(c))
        .when_some(border, |d, c| d.border_1().border_color(c))
        .child(text.into());
    if enabled {
        b = b
            .cursor_pointer()
            .hover(move |s| match weight {
                Weight::Solid => s.opacity(0.86),
                Weight::Plain => s.bg(theme::calm().canvas),
                Weight::Ghost | Weight::Danger => s.bg(theme::calm().sunk),
            })
            .on_click(on_click);
    } else if weight == Weight::Solid {
        // A main action that cannot be pressed yet is a quiet key, not the
        // accent faded: a washed-out clay reads as a blur.
        b = b.bg(t.sunk).text_color(t.text3);
    } else {
        b = b.opacity(0.45);
    }
    b
}

/// The switch: dark when on, a sunken track when off.
pub fn switch(id: impl Into<ElementId>, on: bool, enabled: bool, on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Stateful<Div> {
    let mut s = switch_face(on).id(id.into());
    if enabled {
        s = s.cursor_pointer().on_click(on_click);
    } else {
        s = s.opacity(0.5);
    }
    s
}

/// The switch drawn without a click of its own, for a row that is itself
/// the control.
pub fn switch_face(on: bool) -> Div {
    let t = theme::calm();
    div()
        .flex_none()
        .w(px(38.))
        .h(px(22.))
        .rounded_full()
        .p(px(2.))
        .flex()
        .items_center()
        .bg(if on { t.text } else { t.line_strong })
        .when(on, |d| d.justify_end())
        .child(div().size(px(18.)).rounded_full().bg(t.box_bg).shadow_sm())
}

/// A checkbox with its label beside it.
pub fn checkbox(id: impl Into<ElementId>, on: bool, enabled: bool, body: AnyElement, on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Stateful<Div> {
    let t = theme::calm();
    let mut b = div()
        .id(id.into())
        .flex()
        .items_start()
        .gap(px(10.))
        .child(
            div()
                .mt(px(2.))
                .flex_none()
                .size(px(16.))
                .rounded(px(4.))
                .border_1()
                .border_color(if on { t.text } else { t.line_strong })
                .bg(if on { t.text } else { t.box_bg })
                .flex()
                .items_center()
                .justify_center()
                .when(on, |d| d.child(ico("check", 11., t.box_bg))),
        )
        .child(body);
    if enabled {
        b = b.cursor_pointer().on_click(on_click);
    } else {
        b = b.opacity(0.5);
    }
    b
}

/// A segmented control: one of a few, all visible.
pub fn segmented(
    id: &str,
    options: &[(&str, &str)],
    current: &str,
    pick: impl Fn(String, &mut Window, &mut App) + Clone + 'static,
) -> Div {
    let t = theme::calm();
    let mut bar = div().flex().p(px(3.)).gap(px(2.)).rounded(px(10.)).bg(t.sunk).w_full();
    for (value, text) in options {
        let on = *value == current;
        let value = value.to_string();
        let pick = pick.clone();
        bar = bar.child(
            div()
                .id(SharedString::from(format!("{id}-{value}")))
                .flex_1()
                .h(px(28.))
                .rounded(px(8.))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if on { t.text } else { t.text2 })
                .when(on, |d| d.bg(t.box_bg).shadow_sm())
                .cursor_pointer()
                .child(text.to_string())
                .on_click(move |_, w, cx| pick(value.clone(), w, cx)),
        );
    }
    bar
}

/// A field's caption above it.
pub fn field_label(s: impl Into<SharedString>) -> Div {
    let t = theme::calm();
    div().mb(px(6.)).text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(t.text2).child(s.into())
}

/// A closed menu: shows the current value, opens on click. The open list is
/// drawn by `menu_list` beside it, so the owner decides which one is open.
pub fn picker(id: impl Into<ElementId>, value: impl Into<SharedString>, open: bool, on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Stateful<Div> {
    let t = theme::calm();
    div()
        .id(id.into())
        .relative()
        .w_full()
        .h(px(34.))
        .pl(px(11.))
        .pr(px(9.))
        .rounded(px(9.))
        .border_1()
        .border_color(if open { t.text3 } else { t.line_strong })
        .bg(t.box_bg)
        .flex()
        .items_center()
        .gap(px(8.))
        .cursor_pointer()
        .text_size(px(13.5))
        .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(value.into()))
        .child(ico("caret-down", 14., t.text3))
        .on_click(on_click)
}

/// The open list under a picker: (value, label) rows, the current one marked.
/// It hangs from the picker's own box (the picker is `relative`) rather than
/// from an anchored overlay, which placed it over the field it belongs to.
pub fn menu_list(
    id: &str,
    items: Vec<(String, String)>,
    current: &str,
    pick: impl Fn(String, &mut Window, &mut App) + Clone + 'static,
    close: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let t = theme::calm();
    let mut list = div()
        .id(SharedString::from(format!("{id}-list")))
        .min_w(px(220.))
        .max_h(px(280.))
        .overflow_y_scroll()
        .p(px(4.))
        .rounded(px(12.))
        .bg(t.box_bg)
        .border_1()
        .border_color(t.line)
        .shadow_lg()
        .flex()
        .flex_col()
        .on_mouse_down_out(move |_, w, cx| close(w, cx));
    if items.is_empty() {
        list = list.child(div().px(px(10.)).py(px(8.)).text_size(px(13.)).text_color(t.text3).child("Nothing to pick"));
    }
    for (i, (value, text)) in items.into_iter().enumerate() {
        let on = value == current;
        let pick = pick.clone();
        list = list.child(
            div()
                .id(SharedString::from(format!("{id}-item-{i}")))
                .px(px(10.))
                .py(px(6.))
                .rounded(px(8.))
                .cursor_pointer()
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(13.5))
                .when(on, |d| d.bg(t.sunk))
                .hover(|s| s.bg(theme::calm().sunk))
                .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(text))
                .when(on, |d| d.child(ico("check", 13., t.text2)))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, w, cx| pick(value.clone(), w, cx)),
        );
    }
    deferred(div().absolute().top(px(38.)).left_0().child(list)).priority(2)
}
