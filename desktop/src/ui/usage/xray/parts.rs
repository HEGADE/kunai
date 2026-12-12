// X-ray's own small pieces, one copy each: the tinted tile, the tab rule,
// the segmented switch, the table and its share bar, the quiet note.

use super::ink::{Ink, seg_shadow};
use super::words::Tone;
use crate::assets::icon;
use crate::theme;
use gpui::{AnyElement, App, Div, FontWeight, IntoElement, Rgba, SharedString, Stateful, Svg, Window, div, prelude::*, px, svg};

pub fn glyph(name: &str, size: f32, color: Rgba) -> Svg {
    svg().path(icon(name)).size(px(size)).flex_none().text_color(color)
}

pub fn tint(tone: Tone, k: &Ink) -> (Rgba, Rgba) {
    match tone {
        Tone::Azure => k.a.azure,
        Tone::Violet => k.a.violet,
        Tone::Sand => k.a.sand,
        Tone::Mint => k.mint,
        Tone::Neutral => k.neutral,
    }
}

/// A tinted square with its glyph centred.
pub fn tile(name: &str, (fill, ink): (Rgba, Rgba), side: f32, radius: f32, g: f32) -> Div {
    div().flex_none().size(px(side)).rounded(px(radius)).bg(fill).flex().items_center().justify_center().child(glyph(name, g, ink))
}

/// The "·" between metadata.
pub fn sep(k: &Ink) -> Div {
    div().flex_none().text_color(k.a.ring).child("\u{b7}")
}

/// A figure in the mono face.
pub fn mono(text: impl Into<SharedString>, size: f32, weight: FontWeight, color: Rgba) -> Div {
    div().font_family(theme::MONO).text_size(px(size)).font_weight(weight).text_color(color).child(text.into())
}

/// The tab rule: 46 high, a 2px underline under the active one, counts in
/// a small badge, and anything on the right (a reading time).
pub fn tabs(
    id: &str,
    items: &[(&str, Option<usize>)],
    active: usize,
    right: Option<AnyElement>,
    on_pick: impl Fn(usize, &mut Window, &mut App) + Clone + 'static,
    k: &Ink,
) -> Div {
    let mut row = div().h(px(46.)).flex_none().flex().items_center().gap(px(28.)).border_b_1().border_color(k.a.line);
    for (i, (label, n)) in items.iter().enumerate() {
        let on = i == active;
        let pick = on_pick.clone();
        let hover_ink = k.a.ink;
        row = row.child(
            div()
                .id(SharedString::from(format!("{id}-{i}")))
                .relative()
                .h_full()
                .flex()
                .items_center()
                .gap(px(7.))
                .text_size(px(14.))
                .font_weight(if on { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                .text_color(if on { k.a.ink } else { k.a.muted })
                .cursor_pointer()
                .hover(move |s| s.text_color(hover_ink))
                .child(label.to_string())
                .children(n.map(|n| {
                    div()
                        .h(px(18.))
                        .min_w(px(20.))
                        .px(px(5.))
                        .rounded(px(6.))
                        .bg(k.neutral.0)
                        .flex()
                        .items_center()
                        .justify_center()
                        .font_family(theme::MONO)
                        .font_weight(FontWeight::NORMAL)
                        .text_size(px(12.))
                        .text_color(k.a.soft)
                        .child(n.to_string())
                }))
                .when(on, |d| d.child(div().absolute().left_0().right_0().bottom(px(-1.)).h(px(2.)).rounded(px(2.)).bg(k.cut)))
                .on_click(move |_, w, cx| pick(i, w, cx)),
        );
    }
    row.children(right.map(|r| div().ml_auto().child(r)))
}

/// A segmented switch: a control ground with the chosen segment lifted.
pub fn segment(
    id: &str,
    items: &[(&str, Option<&str>)],
    active: usize,
    small: bool,
    on_pick: impl Fn(usize, &mut Window, &mut App) + Clone + 'static,
    k: &Ink,
) -> Div {
    let mut seg = div().flex().items_center().gap(px(1.)).p(px(3.)).rounded(px(10.)).bg(k.a.control);
    for (i, (label, icon)) in items.iter().enumerate() {
        let on = i == active;
        let pick = on_pick.clone();
        let hover = k.a.hover;
        seg = seg.child(
            div()
                .id(SharedString::from(format!("{id}-{i}")))
                .h(px(if small { 25. } else { 28. }))
                .px(px(13.))
                .rounded(px(7.))
                .flex()
                .items_center()
                .gap(px(7.))
                .text_size(px(if small { 12.5 } else { 13. }))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if on { k.a.ink } else { k.a.soft })
                .cursor_pointer()
                .when(on, |d| d.bg(k.seg_on).shadow(seg_shadow(k.dark)))
                .when(!on, move |d| d.hover(move |s| s.bg(hover)))
                .children(icon.map(|n| glyph(n, 16., if on { k.a.ink } else { k.a.soft })))
                .child(label.to_string())
                .on_click(move |_, w, cx| pick(i, w, cx)),
        );
    }
    seg
}

/// A table column's width: the name takes what is left, a number 104, a
/// share its bar and figure, a chevron 30.
#[derive(Clone, Copy, PartialEq)]
pub enum W {
    Flex,
    Num,
    Share,
    Chev,
}

fn cell(w: W, first: bool, last: bool) -> Div {
    let d = div().py(px(6.)).pl(px(if first { 2. } else { 10. })).pr(px(if last { 4. } else { 10. })).flex().items_center();
    match w {
        W::Flex => d.flex_1().min_w_0(),
        W::Num => d.w(px(104.)).flex_none().justify_end(),
        W::Share => d.w(px(169.)).flex_none().justify_end(),
        W::Chev => d.w(px(30.)).flex_none().justify_end(),
    }
}

/// The header row.
pub fn head(cols: &[(&str, W)], k: &Ink) -> Div {
    let n = cols.len();
    let mut r = div().flex().min_h(px(39.)).border_b_1().border_color(k.a.line).text_size(px(12.5)).font_weight(FontWeight::MEDIUM).text_color(k.a.muted);
    for (i, (label, w)) in cols.iter().enumerate() {
        r = r.child(cell(*w, i == 0, i + 1 == n).child(label.to_string()));
    }
    r
}

/// A body row; `tall` is the session list's 58. The caller adds an id and
/// a click when the row opens something.
pub fn row(id: SharedString, cells: Vec<(AnyElement, W)>, tall: bool, marked: bool, k: &Ink) -> Stateful<Div> {
    let n = cells.len();
    let mut r = div()
        .id(id)
        .flex()
        .min_h(px(if tall { 58. } else { 39. }))
        .border_b_1()
        .border_color(k.a.line)
        .font_family(theme::MONO)
        .text_size(px(13.))
        .text_color(k.a.ink)
        .when(marked, |d| d.bg(k.focus));
    for (i, (el, w)) in cells.into_iter().enumerate() {
        r = r.child(cell(w, i == 0, i + 1 == n).child(el));
    }
    r
}

/// A name cell's text: Inter, wrapping, never cut.
pub fn name(text: impl Into<SharedString>, k: &Ink) -> AnyElement {
    div().min_w_0().font_family(theme::SANS).text_size(px(13.)).line_height(px(20.)).text_color(k.a.ink).child(text.into()).into_any_element()
}

pub fn num(text: impl Into<SharedString>) -> AnyElement {
    div().whitespace_nowrap().child(text.into()).into_any_element()
}

/// Work on a model with no published rate: named, never "$0".
pub fn unpriced(k: &Ink) -> AnyElement {
    div().font_family(theme::SANS).text_size(px(12.5)).text_color(k.a.soft).child("Unpriced").into_any_element()
}

/// The 82x5 share track and its figure.
pub fn share(f: f64, text: String, k: &Ink) -> AnyElement {
    div()
        .flex()
        .items_center()
        .child(
            div()
                .w(px(82.))
                .h(px(5.))
                .mr(px(10.))
                .rounded(px(2.))
                .bg(k.neutral.0)
                .overflow_hidden()
                .child(div().h_full().w(px(82. * f.clamp(0., 1.) as f32)).bg(k.meas)),
        )
        .child(div().min_w(px(57.)).flex().justify_end().child(text))
        .into_any_element()
}

/// The line above a table saying what it ranks, with anything on the right.
pub fn extra(text: impl Into<SharedString>, right: Option<AnyElement>, k: &Ink) -> Div {
    div()
        .mt(px(17.))
        .mb(px(10.))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.))
        .text_size(px(13.))
        .text_color(k.a.soft)
        .child(div().min_w_0().child(text.into()))
        .children(right)
}

/// The quiet note under a page: an info glyph and a sentence.
pub fn note(text: impl Into<SharedString>, k: &Ink) -> Div {
    div()
        .mt(px(20.))
        .flex()
        .items_center()
        .gap(px(8.))
        .text_size(px(12.5))
        .text_color(k.a.muted)
        .child(glyph("x-info", 15., k.a.muted))
        .child(div().min_w_0().child(text.into()))
}

/// A sheet: the surface with its edge, its radius and (in light) its shadow.
pub fn sheet(k: &Ink) -> Div {
    div().bg(k.a.surface).border_1().border_color(k.a.edge).rounded(px(18.)).shadow(theme::astra_composer_shadow()).overflow_hidden()
}
