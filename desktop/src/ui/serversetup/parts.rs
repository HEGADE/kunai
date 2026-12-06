// What the server sheet is built from, in the approved design ("U · Three
// questions", .claude/quick-spec/U1.html): a white card with a soft deep
// shadow, the app's icon beside a serif question, rows that each answer one
// question in plain words, a hairline, and a footer. Every size and colour
// here is that design's; clay is spent on the one primary button and the
// rows' small icons, and nowhere else.

use crate::theme;
use crate::ui::conversation::spinner::Spinner;
use crate::ui::settings::widgets::ico;
use gpui::{
    AnyElement, App, BoxShadow, ClickEvent, ClipboardItem, Div, ElementId, FontWeight, Image, ImageFormat, IntoElement, Rgba, SharedString, Stateful,
    Window, div, hsla, img, point, prelude::*, px, rgb,
};
use std::sync::{Arc, OnceLock};

/// The card's width and its padding, across and down.
pub const CARD_W: f32 = 580.;
const PAD_X: f32 = 28.;
const PAD_Y: f32 = 26.;
/// The space between the card's parts.
pub const GAP: f32 = 18.;

/// The design's own tints, which the theme does not carry.
const EDGE: u32 = 0xe6e1d8;
const HAIRLINE: u32 = 0xefebe4;
const PEACH: u32 = 0xfbf1eb;
const SAND: u32 = 0xf6f2ec;
const OK_BG: u32 = 0xe8f3ec;
const PLAIN_EDGE: u32 = 0xd6d1c7;
const LATER: u32 = 0xa29d93;

/// The card itself.
pub fn card() -> Div {
    let t = theme::calm();
    div()
        .w(px(CARD_W))
        .flex()
        .flex_col()
        .gap(px(GAP))
        .px(px(PAD_X))
        .py(px(PAD_Y))
        .rounded(px(20.))
        .bg(t.box_bg)
        .border_1()
        .border_color(rgb(EDGE))
        // 0 18px 50px -18px #3a2a1a59: deep, and soft at the edges.
        .shadow(vec![BoxShadow {
            color: hsla(30. / 360., 0.38, 0.16, 0.35),
            offset: point(px(0.), px(18.)),
            blur_radius: px(50.),
            spread_radius: px(-18.),
            inset: false,
        }])
        .text_color(t.text)
        .font_family(theme::SANS)
}

fn icon_image() -> Arc<Image> {
    static ICON: OnceLock<Arc<Image>> = OnceLock::new();
    ICON.get_or_init(|| Arc::new(Image::from_bytes(ImageFormat::Png, include_bytes!("../../../assets/AppIcon.iconset/icon_128x128@2x.png").to_vec())))
        .clone()
}

/// The app's icon, as the Finder shows it, on a faint tile.
pub fn app_icon(size: f32) -> Div {
    div()
        .flex_none()
        .size(px(size))
        .rounded(px(size * 0.22))
        .bg(rgb(0xffffff))
        .shadow(vec![BoxShadow {
            color: hsla(0., 0., 0., 0.12),
            offset: point(px(0.), px(2.)),
            blur_radius: px(6.),
            spread_radius: px(0.),
            inset: false,
        }])
        .child(img(icon_image()).size(px(size)))
}

/// The icon and the question, with a line under it when there is one.
pub fn header(title: impl Into<SharedString>, sub: Option<SharedString>) -> Div {
    let t = theme::calm();
    let size = if sub.is_some() { 22. } else { 23. };
    let title = div().font_family(theme::SERIF).font_weight(FontWeight::MEDIUM).text_size(px(size)).line_height(px(size + 6.)).child(title.into());
    div().flex().items_center().gap(px(14.)).child(app_icon(44.)).child(match sub {
        None => title,
        Some(s) => div().flex().flex_col().child(title).child(div().mt(px(2.)).text_size(px(13.)).line_height(px(18.)).text_color(t.text3).child(s)),
    })
}

/// One question and its answer, led by a clay icon in a peach square.
pub fn qa(icon: &str, q: &str, a: impl Into<SharedString>) -> Div {
    let t = theme::calm();
    div()
        .flex()
        .gap(px(14.))
        .child(div().flex_none().size(px(30.)).rounded(px(9.)).bg(rgb(PEACH)).flex().items_center().justify_center().child(ico(icon, 15., t.accent)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                // The question sits a pixel higher than a 17px line would put
                // it, as the browser draws it in the design; the row keeps
                // its height.
                .child(div().text_size(px(14.)).line_height(px(15.)).font_weight(FontWeight::SEMIBOLD).child(q.to_string()))
                .child(div().mt(px(4.)).mb(px(1.)).text_size(px(13.5)).line_height(px(20.)).text_color(t.text2).child(a.into())),
        )
}

pub fn hairline() -> Div {
    div().h(px(1.)).flex_none().bg(rgb(HAIRLINE))
}

/// The footer's quiet line.
pub fn note(s: impl Into<SharedString>) -> Div {
    div().min_w_0().text_size(px(12.5)).line_height(px(17.)).text_color(theme::calm().text3).child(s.into())
}

/// The footer: a note on the left (or nothing), the buttons on the right.
pub fn footer(left: Option<AnyElement>, buttons: Vec<AnyElement>) -> Div {
    div().flex().items_center().gap(px(10.)).child(div().flex_1().min_w_0().children(left)).children(buttons)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Clay: the one thing the card is for.
    Solid,
    /// White with an edge: the other way of doing it.
    Plain,
    /// Text only: not now.
    Ghost,
}

/// The design's button: 34 tall, 16 across, 13.5 medium.
pub fn btn(id: impl Into<ElementId>, text: impl Into<SharedString>, kind: Kind, on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> AnyElement {
    let t = theme::calm();
    let (bg, fg, edge): (Option<Rgba>, Rgba, Option<Rgba>) = match kind {
        Kind::Solid => (Some(t.accent), rgb(0xffffff), None),
        Kind::Plain => (Some(t.box_bg), t.text, Some(rgb(PLAIN_EDGE))),
        Kind::Ghost => (None, t.text2, None),
    };
    div()
        .id(id.into())
        .flex_none()
        .h(px(34.))
        .px(px(16.))
        .rounded(px(10.))
        .flex()
        .items_center()
        .justify_center()
        .whitespace_nowrap()
        .text_size(px(13.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .when_some(bg, |d, c| d.bg(c))
        .when_some(edge, |d, c| d.border_1().border_color(c))
        .cursor_pointer()
        .hover(move |s| match kind {
            Kind::Solid => s.opacity(0.86),
            Kind::Plain => s.bg(theme::calm().canvas),
            Kind::Ghost => s.bg(theme::calm().sunk),
        })
        .on_click(on_click)
        .child(text.into())
        .into_any_element()
}

/// A sand box holding something the person should weigh before choosing:
/// sessions at work, or a wait under way. `spin` puts a spinner before the
/// bold line.
pub fn notice(id: &str, spin: bool, bold: impl Into<SharedString>, body: impl Into<SharedString>) -> Div {
    let t = theme::calm();
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .px(px(16.))
        .py(px(14.))
        .rounded(px(12.))
        .bg(rgb(SAND))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .when(spin, |d| d.child(Spinner::new(SharedString::from(format!("{id}-spin")), rgb(0xc9d7f7), t.run)))
                .child(div().text_size(px(13.5)).line_height(px(18.)).font_weight(FontWeight::MEDIUM).child(bold.into())),
        )
        .child(div().text_size(px(13.)).line_height(px(19.)).text_color(t.text2).child(body.into()))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Done,
    Now,
    Later,
    /// Looked at, and the answer was not yes: said, not alarmed.
    Unsure,
}

/// One line of what is happening, ticking off.
pub fn step(id: &str, mark: Mark, label: impl Into<SharedString>) -> Div {
    let t = theme::calm();
    let m: AnyElement = match mark {
        // A step finishing: its tick pops in where the spinner was.
        Mark::Done => div()
            .size(px(18.))
            .rounded_full()
            .bg(rgb(OK_BG))
            .flex()
            .items_center()
            .justify_center()
            .child(crate::ui::motion::pop(
                SharedString::from(format!("{id}-done")),
                gpui::svg().path(crate::assets::icon("check")).size(px(11.)).text_color(t.ok),
            ))
            .into_any_element(),
        Mark::Now => div().size(px(18.)).flex().items_center().justify_center().child(Spinner::new(SharedString::from(format!("{id}-now")), rgb(0xe6d3c9), t.accent)).into_any_element(),
        Mark::Later => div().size(px(18.)).rounded_full().border(px(1.5)).border_color(t.line).into_any_element(),
        Mark::Unsure => div()
            .size(px(18.))
            .rounded_full()
            .bg(t.sunk)
            .flex()
            .items_center()
            .justify_center()
            .child(div().w(px(8.)).h(px(1.5)).rounded_full().bg(t.text3))
            .into_any_element(),
    };
    let color = match mark {
        Mark::Done | Mark::Unsure => t.text2,
        Mark::Now => t.text,
        Mark::Later => rgb(LATER),
    };
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .text_size(px(14.))
        .line_height(px(18.))
        .text_color(color)
        .when(mark == Mark::Now, |d| d.font_weight(FontWeight::MEDIUM))
        .child(div().flex_none().child(m))
        .child(label.into())
}

/// A small "Details" disclosure for the footer's left.
pub fn details_toggle(open: bool, on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Stateful<Div> {
    let t = theme::calm();
    div()
        .id("ss-details")
        .flex()
        .flex_none()
        .items_center()
        .gap(px(5.))
        .h(px(28.))
        .px(px(6.))
        .ml(px(-6.))
        .rounded(px(7.))
        .cursor_pointer()
        .hover(|s| s.bg(theme::calm().sunk))
        .text_size(px(12.5))
        .text_color(t.text3)
        .child(ico(if open { "caret-down" } else { "caret-right" }, 12., t.text3))
        .child("Details")
        .on_click(on_click)
}

/// The precise words behind Details: a sunken box, in mono.
pub fn details_box(lines: Vec<String>, command: Option<String>) -> Div {
    let t = theme::calm();
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .px(px(12.))
        .py(px(10.))
        .rounded(px(10.))
        .bg(t.sunk)
        .font_family(theme::MONO)
        .text_size(px(11.5))
        .line_height(px(17.))
        .text_color(t.text2)
        .children(lines.into_iter().map(|l| div().child(l)))
        .when_some(command, |d, c| d.child(command_row("restore", c)))
}

/// A command with a copy button.
pub fn command_row(id: &str, text: String) -> Div {
    let t = theme::calm();
    let copy = text.clone();
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(div().flex_1().min_w_0().font_family(theme::MONO).text_size(px(12.)).line_height(px(17.)).text_color(t.text).child(text))
        .child(
            div()
                .id(SharedString::from(format!("copy-{id}")))
                .flex_none()
                .size(px(26.))
                .rounded(px(7.))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|s| s.bg(theme::calm().line))
                .child(ico("copy", 15., t.text2))
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                    crate::ui::shell::toast::info(cx, "Copied", None);
                }),
        )
}

/// A command on its own, in a sunken box.
pub fn command(id: &str, text: String) -> Div {
    command_row(id, text).px(px(12.)).py(px(8.)).rounded(px(10.)).bg(theme::calm().sunk)
}
