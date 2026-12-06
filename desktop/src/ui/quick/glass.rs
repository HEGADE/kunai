// The panel's frosted look: the colours it is drawn in and the few small
// parts every view shares (the brighter pane, the key caps).
//
// The panel is warm glass. On a Mac the window behind it is the system's own
// blur (frameless.rs), so the card is drawn at 72% and what is behind shows
// through softened. Where there is no blur to draw on (Linux, where an X11
// desktop has no compositor blur to ask for, or a Mac where the blur could
// not be set up) the same card is drawn at 94%: a hint of what is behind,
// never a sharp desktop seen through a sheet of tinted plastic.
//
// Everything on the glass is drawn in translucent black and white rather than
// fixed greys, so a pane or a hairline reads the same over any desktop.

use gpui::{BoxShadow, IntoElement, Rgba, div, hsla, point, prelude::*, px, rgb, rgba};

/// Titles and typed text.
pub(super) fn ink() -> Rgba {
    rgb(0x1d1c1a)
}

/// A row's project and state, the header's back caret.
pub(super) fn quiet() -> Rgba {
    rgb(0x7d776d)
}

/// Section names, placeholders, the magnifier.
pub(super) fn faint() -> Rgba {
    rgb(0x8a8478)
}

/// The footer's words and the live line.
pub(super) fn soft() -> Rgba {
    rgb(0x5e594f)
}

/// A running session's clock.
pub(super) fn run() -> Rgba {
    rgb(0x3b6fe0)
}

/// A session waiting for you.
pub(super) fn ask() -> Rgba {
    rgb(0xc95a33)
}

/// The card itself: see the top of this file for the two strengths.
pub(super) fn card(glass: bool) -> Rgba {
    if glass { rgba(0xfbf9f6b8) } else { rgba(0xfbf9f6f0) }
}

/// The card's rim: a dark half-pixel at the edge with a white pixel inside
/// it, the edge a pane of glass has where it catches the light.
pub(super) fn rim() -> Rgba {
    rgba(0x00000026)
}

pub(super) fn highlight() -> Rgba {
    rgba(0xffffff80)
}

/// The hairline under the header and over the footer.
pub(super) fn hairline() -> Rgba {
    rgba(0x00000012)
}

/// The footer's band, a shade lighter than the card.
pub(super) fn band() -> Rgba {
    rgba(0xffffff40)
}

/// A brighter pane on the glass: the selected row, your message, the reply
/// field. White, not a grey fill, so it lifts rather than sinks.
pub(super) fn pane() -> Rgba {
    rgba(0xffffffb3)
}

/// The pane's shadow, barely there: enough to seat it on the glass.
pub(super) fn pane_shadow() -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: hsla(0., 0., 0., 0.06),
        offset: point(px(0.), px(1.)),
        blur_radius: px(2.),
        spread_radius: px(0.),
        inset: false,
    }]
}

/// The half-pixel line a row's square is drawn inside.
pub(super) fn square_rim() -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: hsla(0., 0., 0., 0.10),
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(0.5),
        inset: true,
    }]
}

/// A key cap: "↵", "⌘↵". The glyphs are set in the mono face, which has the
/// arrow and the command sign on every system.
pub(super) fn kbd(label: &str) -> impl IntoElement {
    div()
        .flex_none()
        .min_w(px(20.))
        .h(px(20.))
        .px(px(5.))
        .rounded(px(5.))
        .bg(rgba(0x0000000d))
        .flex()
        .items_center()
        .justify_center()
        .font_family(crate::theme::MONO)
        .text_size(px(11.))
        .text_color(soft())
        .child(label.to_string())
}
