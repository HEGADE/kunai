// The pieces the approved sidebar and New session designs share (the
// "astra" handoff in kunai-notes/designs): the popover every picker and menu
// is drawn in, its headings, rows and rules, the tinted tiles, and the small
// status marks (a reach dot, a working ring). Sizes are the NOTES' numbers.

use crate::api::reach::Reach;
use crate::assets::icon;
use crate::theme::{self, Astra};
use gpui::{AnyElement, Div, FontWeight, Rgba, SharedString, Stateful, div, prelude::*, px, svg};

/// A popover: radius 15 (13 for the sidebar's menus), a 1px edge, 6 inside,
/// the float shadow (a black keyline in K3).
pub(super) fn pop(w: f32, radius: f32) -> Div {
    let a = theme::astra();
    div()
        .occlude()
        .w(px(w))
        .p(px(6.))
        .rounded(px(radius))
        .bg(a.surface)
        .border_1()
        .border_color(a.edge)
        .shadow(theme::astra_float())
        .flex()
        .flex_col()
        .text_color(a.ink)
}

/// A popover's heading: 12/20 semibold, muted, 5 by 9.
pub(super) fn pop_heading(label: impl Into<SharedString>) -> Div {
    let a = theme::astra();
    div()
        .px(px(9.))
        .py(px(5.))
        .text_size(px(12.))
        .line_height(px(20.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(a.muted)
        .overflow_hidden()
        .text_ellipsis()
        .whitespace_nowrap()
        .child(label.into())
}

/// The rule between a popover's groups: 1px, 5 above and below, 4 in.
pub(super) fn pop_sep() -> Div {
    div().my(px(5.)).mx(px(4.)).h(px(1.)).flex_none().bg(theme::astra().pop_rule)
}

/// A quiet line of words in a popover.
pub(super) fn pop_note(text: impl Into<SharedString>) -> Div {
    let a = theme::astra();
    div().px(px(10.)).py(px(6.)).text_size(px(12.5)).line_height(px(17.)).text_color(a.muted).child(text.into())
}

/// A popover row: 7 by 10, 10 between, radius 7, 13.5 medium. `lead` sits
/// before the words, `detail` is the quieter second line, `right` anything
/// on the far side before the check. The checked row rests on the hover
/// overlay; a disabled one is muted and does not take the pointer.
#[allow(clippy::too_many_arguments)]
pub(super) fn pop_row(
    id: impl Into<SharedString>,
    lead: Option<AnyElement>,
    label: impl Into<SharedString>,
    detail: Option<AnyElement>,
    right: Option<AnyElement>,
    checked: bool,
    disabled: bool,
    min_h: f32,
) -> Stateful<Div> {
    let a = theme::astra();
    let two = detail.is_some();
    div()
        .id(id.into())
        .flex()
        .flex_none()
        .items_center()
        .gap(px(10.))
        .min_h(px(min_h))
        .px(px(10.))
        .py(px(7.))
        .rounded(px(7.))
        .text_size(px(13.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(if disabled { a.muted } else { a.ink })
        .when(checked, move |d| d.bg(a.hover))
        .when(!disabled, move |d| d.cursor_pointer().hover(move |s| s.bg(a.hover)))
        .children(lead)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .line_height(px(if two { 19. } else { 20. }))
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(label.into()),
                )
                .children(detail),
        )
        .children(right)
        .child(div().w(px(16.)).flex_none().when(checked, move |d| d.child(glyph("a-check-2", 16., a.ink))))
}

/// The secondary line of a row: 12/17 regular, muted, or in mono for a path.
pub(super) fn pop_detail(text: impl Into<SharedString>, mono: bool) -> AnyElement {
    let a = theme::astra();
    div()
        .text_size(px(if mono { 11.5 } else { 12. }))
        .line_height(px(17.))
        .font_weight(FontWeight::NORMAL)
        .text_color(a.muted)
        .when(mono, |d| d.font_family(theme::MONO))
        .overflow_hidden()
        .text_ellipsis()
        .whitespace_nowrap()
        .child(text.into())
        .into_any_element()
}

pub(super) fn glyph(name: &str, size: f32, color: Rgba) -> gpui::Svg {
    svg().path(icon(name)).size(px(size)).flex_none().text_color(color)
}

/// A tinted tile: `side` square, `radius`, its glyph at `g`.
pub(super) fn tile(name: &str, tint: (Rgba, Rgba), side: f32, radius: f32, g: f32) -> Div {
    div().flex_none().size(px(side)).rounded(px(radius)).bg(tint.0).flex().items_center().justify_center().child(glyph(name, g, tint.1))
}

/// The tints a list of folders cycles through, in the design's order.
pub(super) fn folder_tint(a: &Astra, i: usize) -> (Rgba, Rgba) {
    [a.azure, a.violet, a.sand][i % 3]
}

/// A reach mark: a green disc (online), a grey one (checking), a hollow
/// ring (offline). `halo` rings it in the ground it sits on, when it sits on
/// an icon.
pub(super) fn reach_dot(reach: Reach, side: f32, halo: Option<Rgba>) -> Div {
    let a = theme::astra();
    let dot = match reach {
        Reach::Online => div().size(px(side)).rounded_full().bg(a.online),
        Reach::Unknown => div().size(px(side)).rounded_full().bg(a.ring),
        Reach::Offline => div().size(px(side)).rounded_full().border(px(1.4)).border_color(a.ring).when_some(halo, |d, h| d.bg(h)),
    };
    match halo {
        Some(h) => div().flex_none().size(px(side + 3.)).rounded_full().bg(h).flex().items_center().justify_center().child(dot),
        None => dot.flex_none(),
    }
}

/// What a machine's reach is called in a list.
pub(super) fn reach_word(reach: Reach) -> &'static str {
    match reach {
        Reach::Online => "Online",
        Reach::Unknown => "Checking",
        Reach::Offline => "Offline",
    }
}

/// The working ring of a list (12, stroke 1.7, a quarter faint).
pub(super) fn ns_ring(color: Rgba) -> gpui::Svg {
    glyph("a-ring-ns", 12., color)
}
