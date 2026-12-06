// Tinted squares: the sidebar's icons sit in small rounded squares, each in a
// quiet tint of its own, and a session's row carries one too, saying at a
// glance whether it is working, waiting for you, or resting. The owner chose
// this over ~25 other sidebar styles; keep it restrained (pale fills, one
// strong colour per square, nothing else decorated).

use super::sidebar::ico;
use crate::model::SessionState;
use crate::theme;
use crate::ui::conversation::spinner::Spinner;
use gpui::{AnyElement, Div, IntoElement, Rgba, div, prelude::*, px, rgb};

#[derive(Clone, Copy)]
pub(crate) enum Tint {
    /// The main action: solid clay, white glyph.
    Clay,
    Blue,
    Peach,
    Purple,
    Green,
    Grey,
}

impl Tint {
    /// (fill, glyph colour)
    pub(super) fn colors(self) -> (Rgba, Rgba) {
        match self {
            Tint::Clay => (theme::calm().accent, rgb(0xffffff)),
            Tint::Blue => (rgb(0xeef3ff), rgb(0x3b6fe0)),
            Tint::Peach => (rgb(0xfff1ea), rgb(0xc95a33)),
            Tint::Purple => (rgb(0xf3edff), rgb(0x7a52d9)),
            Tint::Green => (rgb(0xeaf7f0), rgb(0x2f8a5c)),
            Tint::Grey => (rgb(0xebe7e0), theme::calm().text2),
        }
    }
}

/// The nav's 26px square with its icon.
pub(crate) fn square(icon: &str, tint: Tint) -> AnyElement {
    square_at(icon, tint, 26., 8., 15.).into_any_element()
}

/// A square of any size (the quick panel leads its rows with 28px ones),
/// left as a div so its caller can add to it.
pub(crate) fn square_at(icon: &str, tint: Tint, size: f32, radius: f32, glyph_size: f32) -> Div {
    let (fill, glyph) = tint.colors();
    div()
        .flex_none()
        .size(px(size))
        .rounded(px(radius))
        .bg(fill)
        .flex()
        .items_center()
        .justify_center()
        .child(ico(icon, glyph_size, glyph))
}

/// The square that leads a session's row: a blue spinner while it works, a
/// peach bell while it waits for you, a grey dot when it rests. A past
/// session (ended) gets the same dot a shade fainter, so the live ones lead.
pub(crate) fn status(id: &str, state: SessionState) -> AnyElement {
    status_at(id, state, 22., 7., 12., 11.).into_any_element()
}

/// The status square at any size, with its bell and spinner sized to suit.
pub(crate) fn status_at(id: &str, state: SessionState, size: f32, radius: f32, bell: f32, spin: f32) -> Div {
    let base = div().flex_none().size(px(size)).rounded(px(radius)).flex().items_center().justify_center();
    match state {
        SessionState::Running => {
            let (fill, glyph) = Tint::Blue.colors();
            base.bg(fill).child(Spinner::new(gpui::SharedString::from(format!("rs-{id}")), rgb(0xc7d6fb), glyph).sized(spin))
        }
        SessionState::AwaitingPermission => {
            let (fill, glyph) = Tint::Peach.colors();
            base.bg(fill).child(ico("bell", bell, glyph))
        }
        other => {
            let (fill, _) = Tint::Grey.colors();
            let dot = if other == SessionState::Ended { rgb(0xd6d1c8) } else { rgb(0xc4bfb6) };
            base.bg(fill).child(div().size(px(6.)).rounded_full().bg(dot))
        }
    }
}

/// The account's square in the footer: its brand mark on a pale clay fill.
pub(super) fn mark_square(mark: impl IntoElement) -> AnyElement {
    let (fill, _) = Tint::Peach.colors();
    div().flex_none().size(px(26.)).rounded(px(8.)).bg(fill).flex().items_center().justify_center().child(mark).into_any_element()
}
