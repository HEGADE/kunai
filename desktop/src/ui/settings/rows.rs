// The pieces every Settings page is built from, in its neutral look
// (look.rs). A page is a stack of SECTIONS: a small label (and "+ Add" at its
// right), then a white rounded GROUP of 52px ROWS. A row is a 16px outline
// icon, a label that never wraps, and the fixed right-hand column (`col`)
// every control lives in: a value or a status starts on the column's left
// edge, a drop-down or a segmented choice fills it, and the one action a row
// offers (a link, a switch, the overflow) ends on its right edge, which is
// the row inset. So every label starts on one x, every value on another,
// and every action ends on a third, on every page. A row with more to offer
// than one action puts the rest behind `more` (a menu).
//
// A FLOW (adding an account, setting a PIN, a new schedule) happens inside
// its group as extra rows at the same scale, never in a dialog: `flow_row`
// is the row an input or a wait sits in, a breath of blue behind it.

use super::look::{self, look};
pub use super::rowactions::{danger_link, idle_link, keycap, link, more, secondary, segmented, segmented_icons};
use crate::assets::icon;
use crate::theme;
use crate::ui::motion;
use gpui::{
    AnimationExt, AnyElement, AnyView, App, BoxShadow, ClickEvent, Context, Div, ElementId, FontWeight, IntoElement,
    Render, Rgba, SharedString, SpringAnimation, Stateful, Window, deferred, div, hsla, point, prelude::*, px, svg,
};

pub fn ico(name: &str, size: f32, color: Rgba) -> gpui::Svg {
    svg().path(icon(name)).size(px(size)).flex_none().text_color(color)
}

/// A section: its label (and an optional action at the label's right), then
/// its body. Sections after the first are GAP apart.
pub fn section(label: impl Into<SharedString>, action: Option<AnyElement>, body: impl IntoElement) -> Div {
    let l = look();
    div()
        .mt(px(look::GAP))
        .flex()
        .flex_col()
        .child(
            div()
                .h(px(22.))
                .mb(px(8.))
                .px(px(look::INSET))
                .flex()
                .items_center()
                .text_size(px(look::LABEL))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(l.text2)
                .child(label.into())
                .children(action.map(|a| div().ml_auto().child(a))),
        )
        .child(body)
}

/// The "+ Add" at a section label's right.
pub fn add_action(id: impl Into<ElementId>, text: &str, on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> AnyElement {
    let l = look();
    div()
        .id(id.into())
        .flex()
        .items_center()
        .gap(px(5.))
        .whitespace_nowrap()
        .text_size(px(look::LABEL))
        .font_weight(FontWeight::MEDIUM)
        .text_color(l.accent)
        .cursor_pointer()
        .hover(|s| s.opacity(0.75))
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(on_click)
        .child(ico("line-plus", 13., l.accent))
        .child(text.to_string())
        .into_any_element()
}

/// A row's 16px outline icon, by its name in assets/icons ("line-user").
pub fn line_icon(name: &str) -> gpui::Svg {
    ico(name, look::ICON, look().icon)
}

/// A white rounded group of rows.
pub fn group() -> Div {
    let l = look();
    div()
        .flex()
        .flex_col()
        .bg(l.group)
        .rounded(px(look::RADIUS))
        .border(px(if crate::theme::is_dark() { 1. } else { 0.5 }))
        .border_color(l.group_border)
}

/// The hairline above a row, from where its label starts to the group's edge.
fn rule() -> Div {
    div().absolute().top_0().right_0().left(px(look::INSET + look::ICON_W)).h(px(1.)).bg(look().hairline)
}

/// One 52px row; rows after the first have a hairline above.
pub fn row(first: bool) -> Div {
    let l = look();
    div()
        .relative()
        .h(px(look::ROW_H))
        .flex_none()
        .px(px(look::INSET))
        .flex()
        .items_center()
        .text_size(px(look::TEXT))
        .text_color(l.text)
        .whitespace_nowrap()
        .when(!first, |d| d.child(rule()))
}

/// A row with its outline icon: what almost every row is.
pub fn irow(first: bool, icon: &str) -> Div {
    row(first).child(icon_cell(line_icon(icon)))
}

/// A row whose label is on top and whose (long) value runs under it, for an
/// address that cannot fit the column.
pub fn row2(first: bool, icon: &str, label: impl Into<SharedString>, value: impl Into<SharedString>, action: Option<AnyElement>) -> Div {
    let l = look();
    div()
        .pl(px(look::INSET + look::ICON_W))
        .pr(px(look::INSET))
        .child(div().absolute().left(px(look::INSET)).top(px(12.)).child(line_icon(icon)))
        .py(px(10.))
        .flex()
        .flex_col()
        .gap(px(4.))
        .text_size(px(look::TEXT))
        .text_color(l.text)
        .relative()
        .when(!first, |d| d.child(rule()))
        .child(label.into())
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(mono(value).flex_1().min_w_0())
                .children(action),
        )
}

/// The icon column at a row's left.
pub fn icon_cell(el: impl IntoElement) -> Div {
    div().w(px(look::ICON_W)).h(px(20.)).flex_none().flex().items_center().child(el)
}

/// The icon of a FLOW row, in the icon column (a flow row's content already
/// starts where labels do, icon or not).
pub fn flow_icon(el: impl IntoElement) -> Div {
    div().absolute().left(px(look::INSET)).top_0().bottom_0().flex().items_center().child(el)
}

/// The empty icon column, for a row in a flow that has no icon of its own,
/// so its label still starts where every other label does.
pub fn no_icon() -> Div {
    div().w(px(look::ICON_W)).flex_none()
}

/// A row's label: its natural width and whatever room the cluster leaves,
/// never wrapping, never below LABEL_MIN.
pub fn label(text: impl Into<SharedString>) -> Div {
    div()
        .flex_auto()
        .min_w(px(look::LABEL_MIN))
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .child(text.into())
}

/// A row's right-hand column: COL_W wide, ending on the row inset. A value
/// starts on its left edge; an action (each of rowactions.rs carries its own
/// `ml_auto`) ends on its right edge.
pub fn col() -> Div {
    div()
        .ml_auto()
        .w(px(look::COL_W))
        .flex_none()
        .ml(px(look::LABEL_GAP))
        .flex()
        .items_center()
        .gap(px(look::ACTION_GAP))
        .text_size(px(look::SMALL))
        .overflow_hidden()
}

/// The cluster of a row whose only control is a switch.
pub fn switch_col(s: impl IntoElement) -> Div {
    col().flex_none().child(s)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Dot {
    On,
    Off,
    Warn,
    Bad,
}

pub fn dot(kind: Dot) -> Div {
    let l = look();
    let c = match kind {
        Dot::On => l.ok,
        Dot::Off => l.off,
        Dot::Warn => l.warn,
        Dot::Bad => l.danger,
    };
    div().flex_none().size(px(look::DOT)).rounded_full().bg(c)
}

/// A status in the cluster: a dot, 6px, a short word, as one value.
pub fn status(kind: Dot, word: impl Into<SharedString>) -> Div {
    div().min_w_0().flex().items_center().gap(px(6.)).child(dot(kind)).child(value(word))
}

/// A value that is busy: a spinner and what it is doing.
pub fn busy(id: impl Into<ElementId>, word: impl Into<SharedString>) -> Div {
    div().min_w_0().flex().items_center().gap(px(6.)).child(spinner(id)).child(value(word))
}

/// Secondary text: a value in the cluster.
pub fn value(text: impl Into<SharedString>) -> Div {
    let l = look();
    div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_color(l.text2).child(text.into())
}

/// Tertiary text: a value that says nothing is there ("Not added").
pub fn quiet(text: impl Into<SharedString>) -> Div {
    value(text).text_color(look().text3)
}

/// A value set in mono (a version, a key, an address). Cut in the MIDDLE when
/// it does not fit, since its start and its end both carry meaning: a version
/// keeps its number and its build, a key its last four.
pub fn mono(text: impl Into<SharedString>) -> Div {
    value(text).font_family(theme::MONO).text_size(px(12.)).text_ellipsis_middle()
}

/// The switch: blue when on. The knob glides on a spring.
pub fn switch(id: impl Into<ElementId>, on: bool, enabled: bool, on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> AnyElement {
    let l = look();
    let id: ElementId = id.into();
    let knob = div()
        .absolute()
        .top(px(2.))
        .size(px(18.))
        .rounded_full()
        .bg(if crate::theme::is_dark() { l.text } else { l.group })
        .shadow(vec![BoxShadow { color: hsla(0., 0., 0., 0.2), offset: point(px(0.), px(1.)), blur_radius: px(2.), spread_radius: px(0.), inset: false }])
        .with_spring(ElementId::Name(format!("{id}-knob").into()), SpringAnimation::new(motion::spring::TOGGLE).to(if on { 16. } else { 2. }), |d, x| d.left(px(x)));
    let mut s = div()
        .id(id)
        .relative()
        .flex_none()
        .ml_auto()
        .w(px(36.))
        .h(px(22.))
        .rounded(px(11.))
        .bg(if on { l.accent } else { l.switch_off })
        .child(knob);
    if enabled {
        s = s.cursor_pointer().on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation()).on_click(on_click);
    } else {
        s = s.opacity(0.5);
    }
    s.into_any_element()
}

/// A drop-down: it fills the column, so every drop-down is the same size,
/// starts where a value does and ends on the row inset.
pub fn dropdown(id: impl Into<ElementId>, value: impl Into<SharedString>, open: bool, enabled: bool, on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Stateful<Div> {
    let l = look();
    let mut d = div()
        .id(id.into())
        .relative()
        .w_full()
        .min_w_0()
        .h(px(look::CONTROL_H))
        .pl(px(look::COL_TEXT))
        .pr(px(10.))
        .rounded(px(8.))
        .bg(l.control)
        .border(px(if crate::theme::is_dark() { 1. } else { 0.5 }))
        .border_color(if open { l.accent } else { l.control_border })
        .when(!crate::theme::is_dark(), |d| {
            d.shadow(vec![BoxShadow { color: hsla(0., 0., 0., 0.04), offset: point(px(0.), px(1.)), blur_radius: px(1.5), spread_radius: px(0.), inset: false }])
        })
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(px(look::SMALL))
        .text_color(l.text)
        .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(value.into()))
        .child(ico("line-chev", 14., l.text3));
    if enabled {
        d = d.cursor_pointer().on_click(on_click);
    } else {
        d = d.opacity(0.5);
    }
    d
}

/// One entry of a menu.
pub struct Item {
    pub value: String,
    pub label: String,
    pub dot: Option<Dot>,
    pub danger: bool,
    /// A hairline above this entry.
    pub sep: bool,
}

impl Item {
    pub fn new(value: impl Into<String>, label: impl Into<String>) -> Item {
        Item { value: value.into(), label: label.into(), dot: None, danger: false, sep: false }
    }
    pub fn danger(mut self) -> Item {
        self.danger = true;
        self
    }
    pub fn sep(mut self) -> Item {
        self.sep = true;
        self
    }
}

/// The open list under a drop-down, a row or the machine card. It hangs from
/// its owner's box (which must be `relative`), `top` below its top edge, and
/// right-aligned when `right` is set.
pub fn menu(
    id: &str,
    entries: Vec<Item>,
    current: &str,
    top: f32,
    right: bool,
    pick: impl Fn(String, &mut Window, &mut App) + Clone + 'static,
    close: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let l = look();
    let mut list = div()
        .id(SharedString::from(format!("{id}-list")))
        .min_w(px(look::COL_W))
        .max_w(px(320.))
        .max_h(px(300.))
        .overflow_y_scroll()
        .p(px(5.))
        .rounded(px(10.))
        .bg(l.group)
        .border(px(0.5))
        .border_color(l.control_border)
        .shadow(vec![BoxShadow { color: hsla(0., 0., 0., 0.13), offset: point(px(0.), px(12.)), blur_radius: px(30.), spread_radius: px(0.), inset: false }])
        .flex()
        .flex_col()
        .text_size(px(look::SMALL))
        .text_color(l.text)
        .font_family(theme::SANS)
        .on_mouse_down_out(move |_, w, cx| close(w, cx));
    if entries.is_empty() {
        list = list.child(div().px(px(9.)).h(px(30.)).flex().items_center().text_color(l.text3).child("Nothing to pick"));
    }
    for (i, it) in entries.into_iter().enumerate() {
        let on = it.value == current;
        let pick = pick.clone();
        if it.sep {
            list = list.child(div().h(px(1.)).mx(px(6.)).my(px(4.)).bg(l.hairline));
        }
        list = list.child(
            div()
                .id(SharedString::from(format!("{id}-item-{i}")))
                .h(px(30.))
                .px(px(9.))
                .rounded(px(6.))
                .flex()
                .items_center()
                .gap(px(8.))
                .cursor_pointer()
                .hover(|s| s.bg(look().hover))
                .when(it.danger, |d| d.text_color(l.danger))
                .children(it.dot.map(dot))
                .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(it.label))
                .when(on, |d| d.child(ico("check", 13., l.accent)))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, w, cx| pick(it.value.clone(), w, cx)),
        );
    }
    let place = div().absolute().top(px(top));
    deferred(if right { place.right_0() } else { place.left_0() }.child(list)).priority(2)
}

/// The footnote under a group: text, and at most one short action at its
/// right. Anything more belongs in the section's header, beside "+ Add".
pub fn note(text: impl Into<SharedString>, action: Option<AnyElement>) -> Div {
    let l = look();
    div()
        .pt(px(8.))
        .px(px(look::INSET))
        .flex()
        .items_start()
        .gap(px(12.))
        .text_size(px(look::NOTE))
        .line_height(px(17.))
        .text_color(l.text3)
        .child(div().flex_1().min_w_0().child(text.into()))
        .children(action)
}

/// A footnote that is a problem.
pub fn bad_note(text: impl Into<SharedString>) -> Div {
    note(text, None).text_color(look().danger)
}

/// A footnote that needs attention.
pub fn warn_note(text: impl Into<SharedString>) -> Div {
    note(text, None).text_color(look().warn)
}

/// The light row a flow happens in: an input, a wait, a choice.
pub fn flow_row() -> Div {
    let l = look();
    div()
        .relative()
        .min_h(px(look::ROW_H))
        .pl(px(look::INSET + look::ICON_W))
        .pr(px(look::INSET))
        .py(px(10.))
        .flex()
        .items_center()
        .gap(px(8.))
        .bg(l.flow_bg)
        .child(rule())
        .text_size(px(look::SMALL))
        .text_color(l.text)
        .whitespace_nowrap()
}

/// A row inside a flow: a label, and its control in the column.
pub fn field_row(label: &str, control: impl IntoElement) -> Div {
    let l = look();
    row(false).bg(l.flow_bg).child(no_icon()).child(self::label(label.to_string()).text_color(l.text2)).child(col().child(control))
}

/// The box a one-line input sits in: 28px, its focus shown as a soft ring.
pub fn input_box(input: impl IntoElement, focused: bool, mono_text: bool) -> Div {
    let l = look();
    div()
        .h(px(look::INPUT_H))
        .px(px(12.))
        .rounded(px(8.))
        .bg(l.control)
        .border_1()
        .border_color(if focused { l.accent } else { rgba_border() })
        .when(focused, |d| d.shadow(vec![BoxShadow { color: l.ring.into(), offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(3.), inset: false }]))
        .flex()
        .items_center()
        .overflow_hidden()
        .text_size(px(if mono_text { 12. } else { look::SMALL }))
        .min_w_0()
        .text_color(l.text)
        .child(input)
}

fn rgba_border() -> Rgba {
    crate::theme::pick_a(0x00000033, 0xffffff33)
}

/// The small blue button a flow ends on.
pub fn button(id: impl Into<ElementId>, text: impl Into<SharedString>, enabled: bool, on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Stateful<Div> {
    let l = look();
    let mut b = div()
        .id(id.into())
        .flex_none()
        .h(px(look::INPUT_H))
        .px(px(14.))
        .rounded(px(8.))
        .flex()
        .items_center()
        .whitespace_nowrap()
        .text_size(px(look::SMALL))
        .font_weight(FontWeight::MEDIUM);
    if enabled {
        b = b
            .bg(l.accent)
            .text_color(l.group)
            .cursor_pointer()
            .hover(|s| s.opacity(0.88))
            .active(|s| s.opacity(crate::ui::motion::press::DIM))
            .on_click(on_click);
    } else {
        b = b.bg(l.button_off).text_color(l.placeholder);
    }
    b.child(text.into())
}

/// The grey "Cancel" that ends a flow row on its right edge.
pub fn cancel(id: impl Into<ElementId>, on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Stateful<Div> {
    let l = look();
    div()
        .id(id.into())
        .flex_none()
        .text_size(px(look::SMALL))
        .text_color(l.text2)
        .cursor_pointer()
        .hover(|s| s.text_color(look().text))
        .on_click(on_click)
        .child("Cancel")
}

/// The row under something being signed in: a spinner, what it waits for
/// (pressing it opens the page again), a copy of the link to send to
/// whoever owns the account, a box for a pasted code, and Cancel.
pub fn wait_row(
    id: &str,
    what: &str,
    url: Option<String>,
    copied: bool,
    code: impl IntoElement,
    on_copy: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_cancel: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let l = look();
    let reopen = url.clone();
    flow_row()
        .child(flow_icon(spinner(SharedString::from(format!("{id}-spin")))))
        .child(
            div()
                .id(SharedString::from(format!("{id}-reopen")))
                .flex_none()
                .text_color(l.text2)
                .when_some(reopen, |d, url| {
                    d.cursor_pointer().hover(|s| s.text_color(look().text)).tooltip(tip("Open the page again")).on_click(move |_, _, cx| cx.open_url(&url))
                })
                .child(what.to_string()),
        )
        .when(url.is_some(), |d| {
            d.child(
                div()
                    .id(SharedString::from(format!("{id}-copy")))
                    .flex_none()
                    .size(px(20.))
                    .rounded(px(5.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(look().hover))
                    .tooltip(tip(if copied { "Copied" } else { "Copy the link, to send it" }))
                    .child(if copied {
                        crate::ui::motion::pop("answer", gpui::svg().path(crate::assets::icon("check")).size(px(13.)).text_color(l.text2))
                            .into_any_element()
                    } else {
                        ico("copy", 13., l.text2).into_any_element()
                    })
                    .on_click(on_copy),
            )
        })
        .child(div().flex_1().min_w_0().child(code))
        .child(cancel(SharedString::from(format!("{id}-cancel")), on_cancel))
}

/// A quiet spinner for a flow that is waiting on something outside the app.
pub fn spinner(id: impl Into<ElementId>) -> impl IntoElement {
    let l = look();
    crate::ui::conversation::spinner::Spinner::new(id, gpui::rgba(0x2f6fdb33), l.accent)
}

/// A tooltip: one short word, for an icon that has no label of its own.
pub struct Tip(pub SharedString);

impl Render for Tip {
    fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let l = look();
        let tip = div()
            .px(px(8.))
            .py(px(4.))
            .rounded(px(6.))
            .bg(l.text)
            .text_color(l.group)
            .font_family(theme::SANS)
            .text_size(px(12.))
            .child(self.0.clone());
        crate::ui::motion::appear("tip-in", tip, 0., crate::ui::motion::QUICK)
    }
}

pub fn tip(text: &str) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = SharedString::from(text.to_string());
    move |_, cx| cx.new(|_| Tip(text.clone())).into()
}
