// The small pieces the sheet is drawn with, in the approved design's own
// tones (/tmp/onb/am4.html, variant B). The rest is the Calm palette.

use crate::theme;
use gpui::{
    App, BoxShadow, ClickEvent, Div, FontWeight, HighlightStyle, Hsla, StyledText, Rgba, SharedString, Stateful, Window, div, point, prelude::*, px,
    rgb, rgba,
};

/// The sheet's own background, a shade warmer than the canvas.
pub const SHEET: u32 = 0xfbfaf7;
/// Ink: the primary button and a linked curve.
pub const INK: u32 = 0x1f1e1c;
/// Body text that is not the title: ledes, labels, quiet buttons.
pub const SOFT: u32 = 0x6f6a62;
/// A row that is done.
pub const DONE_TEXT: u32 = 0x4f4c46;
/// A row still to come, a hint, a placeholder.
pub const FAINT: u32 = 0xa29b8f;
/// The quieter line under a row.
pub const QUIET: u32 = 0x8a857c;
/// An empty step's ring.
pub const RING: u32 = 0xddd6ca;
/// A field's resting edge.
pub const EDGE: u32 = 0xe4ded3;
/// A group's edge, and the rule between its rows.
pub const GROUP_EDGE: u32 = 0xebe5db;
pub const GROUP_RULE: u32 = 0xf1ece4;
/// The segmented control's well, and a file chip.
pub const WELL: u32 = 0xf3efe8;
pub const CHIP: u32 = 0xf4efe7;
/// The note when no key worked.
pub const NOTE_BG: u32 = 0xfbf1ea;
pub const NOTE_TEXT: u32 = 0x6b4a3a;
/// Claude's own mark.
pub const CLAUDE: u32 = 0xd97757;

/// The width of a checklist row's icon slot, and the gap after it: every
/// icon sits on the heading's left edge and every title on one line after.
pub const ICON_SLOT: f32 = 20.;
pub const ICON_GAP: f32 = 12.;

fn shadow(color: Hsla, spread: f32) -> BoxShadow {
    BoxShadow { color, offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(spread), inset: false }
}

/// A hairline drawn as a shadow, so it takes no room (the design's
/// `box-shadow: 0 0 0 1px`).
pub fn hairline(color: u32) -> Vec<BoxShadow> {
    vec![shadow(rgb(color).into(), 1.)]
}

/// A field's focus ring: 1.5px of clay and a soft halo around it.
pub fn focus_ring() -> Vec<BoxShadow> {
    let t = theme::calm();
    vec![shadow(t.accent.into(), 1.5), shadow(rgba(0xc964421a).into(), 5.)]
}

/// The serif heading and its one line of lede.
pub fn heading(title: impl Into<SharedString>, lede: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .flex_col()
        .child(div().font_family(theme::SERIF).font_weight(FontWeight::MEDIUM).text_size(px(27.)).line_height(px(32.)).text_color(rgb(INK)).child(title.into()))
        .child(div().mt(px(8.)).text_size(px(14.)).line_height(px(21.)).text_color(rgb(SOFT)).child(lede.into()))
}

/// A field's caption.
pub fn label(s: impl Into<SharedString>) -> Div {
    div().mb(px(8.)).text_size(px(12.5)).font_weight(FontWeight::MEDIUM).text_color(rgb(SOFT)).child(s.into())
}

pub fn hint(s: impl Into<SharedString>) -> Div {
    div().text_size(px(12.5)).line_height(px(18.)).text_color(rgb(FAINT)).child(s.into())
}

/// The ink button the sheet ends on.
pub fn cta(id: &str, text: impl Into<SharedString>, enabled: bool, on: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Stateful<Div> {
    let b = div()
        .id(SharedString::from(id.to_string()))
        .flex_none()
        .h(px(44.))
        .px(px(22.))
        .rounded(px(12.))
        .flex()
        .items_center()
        .justify_center()
        .whitespace_nowrap()
        .text_size(px(14.))
        .font_weight(FontWeight::MEDIUM)
        .bg(rgb(INK))
        .text_color(rgb(SHEET))
        .child(text.into());
    if enabled { b.cursor_pointer().hover(|s| s.opacity(0.86)).on_click(on) } else { b.opacity(0.4) }
}

/// A quiet text button beside the ink one.
pub fn ghost(id: &str, text: impl Into<SharedString>, on: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Stateful<Div> {
    div()
        .id(SharedString::from(id.to_string()))
        .flex_none()
        .h(px(44.))
        .flex()
        .items_center()
        .whitespace_nowrap()
        .text_size(px(14.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(SOFT))
        .cursor_pointer()
        .hover(|s| s.text_color(rgb(INK)))
        .on_click(on)
        .child(text.into())
}

/// A clay text link ("Choose", "Open again", "Paste it").
pub fn link(id: &str, text: impl Into<SharedString>, size: f32, on: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Stateful<Div> {
    let t = theme::calm();
    div()
        .id(SharedString::from(id.to_string()))
        .flex_none()
        .whitespace_nowrap()
        .text_size(px(size))
        .font_weight(FontWeight::MEDIUM)
        .text_color(t.accent)
        .cursor_pointer()
        .hover(|s| s.opacity(0.75))
        .on_click(on)
        .child(text.into())
}

/// A row's small ink button ("Install", "Sign in").
pub fn pill(id: &str, text: impl Into<SharedString>, on: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Stateful<Div> {
    div()
        .id(SharedString::from(id.to_string()))
        .flex_none()
        .h(px(30.))
        .px(px(14.))
        .rounded(px(8.))
        .flex()
        .items_center()
        .whitespace_nowrap()
        .bg(rgb(INK))
        .text_color(rgb(SHEET))
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .hover(|s| s.opacity(0.86))
        .on_click(on)
        .child(text.into())
}

/// A row's quiet text action ("Skip").
pub fn soft(id: &str, text: impl Into<SharedString>, on: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Stateful<Div> {
    div()
        .id(SharedString::from(id.to_string()))
        .flex_none()
        .whitespace_nowrap()
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(QUIET))
        .cursor_pointer()
        .hover(|s| s.text_color(rgb(INK)))
        .on_click(on)
        .child(text.into())
}

/// The warm note above a form ("None of your keys opened studio.").
pub fn note(strong: impl Into<SharedString>, rest: Option<String>) -> Div {
    div()
        .px(px(14.))
        .py(px(12.))
        .rounded(px(12.))
        .bg(rgb(NOTE_BG))
        .text_size(px(13.))
        .line_height(px(19.5))
        .text_color(rgb(NOTE_TEXT))
        .child(div().font_weight(FontWeight::MEDIUM).text_color(rgb(INK)).child(strong.into()))
        .when_some(rest, |d, r| d.child(div().child(r)))
}

/// The same note as one run of text, its first sentence in ink and medium
/// and the rest flowing on after it, as the design sets it.
pub fn note_inline(strong: String, rest: Option<String>) -> Div {
    let text = format!("{strong}{}", rest.unwrap_or_default());
    let bold = HighlightStyle { font_weight: Some(FontWeight::MEDIUM), color: Some(rgb(INK).into()), ..Default::default() };
    div()
        .px(px(14.))
        .py(px(12.))
        .rounded(px(12.))
        .bg(rgb(NOTE_BG))
        .text_size(px(13.))
        .line_height(px(19.5))
        .text_color(rgb(NOTE_TEXT))
        .child(StyledText::new(text).with_highlights([(0..strong.len(), bold)]))
}

/// A white group of labelled rows (Sign-in options).
pub fn group() -> Div {
    div().flex().flex_col().rounded(px(14.)).bg(rgb(0xffffff)).shadow(hairline(GROUP_EDGE)).px(px(16.)).py(px(4.))
}

/// One labelled row in a group; `first` drops the rule above it.
pub fn group_row(name: &str, first: bool) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .min_h(px(50.))
        .when(!first, |d| d.border_t_1().border_color(rgb(GROUP_RULE)))
        .child(div().w(px(84.)).flex_none().text_size(px(13.)).text_color(rgb(SOFT)).child(name.to_string()))
}

/// A mono value in a sunken box: a fingerprint or a command.
pub fn value_box(text: String) -> Div {
    let t = theme::calm();
    div()
        .px(px(12.))
        .py(px(9.))
        .rounded(px(10.))
        .bg(rgb(WELL))
        .font_family(theme::MONO)
        .text_size(px(12.5))
        .line_height(px(18.))
        .text_color(t.text)
        .child(text)
}

pub fn color(c: u32) -> Rgba {
    rgb(c)
}
