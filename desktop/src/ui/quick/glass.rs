// The panel's frosted look ("B, Frosted" in the design): the colours it is
// drawn in and the few small parts every view shares (the key chips, the
// status marks).
//
// The panel is warm frosted glass. On a Mac the window behind it is the
// system's own blur (frameless.rs), and the card lays a warm light tint over
// it, rgba(246,243,238,0.74): enough that the text reads over any wallpaper,
// and warm enough that a grey backdrop does not turn the whole panel into
// mud. Where there is no blur to draw on (Linux, where an X11 desktop has no
// compositor blur to ask for, or a Mac where the blur could not be set up)
// the same colour is drawn solid.
//
// Everything on the glass is drawn in translucent warm black and white rather
// than fixed greys, so a selection or a hairline reads the same over anything.

use gpui::{BoxShadow, IntoElement, Rgba, div, hsla, point, prelude::*, px, rgb, rgba};

/// Titles and typed text.
pub(super) fn ink() -> Rgba {
    rgb(0x1d1c1a)
}

/// A session's second line, the quote of what you asked, the back caret.
pub(super) fn t2() -> Rgba {
    rgb(0x4a4741)
}

/// Projects, times, section names, the footer's words, the magnifier.
pub(super) fn t3() -> Rgba {
    rgb(0x6f6a62)
}

/// Placeholders.
pub(super) fn ph() -> Rgba {
    rgb(0x7e786f)
}

/// Clay: what needs you, the caret, "Read the rest in kunai".
pub(super) fn clay() -> Rgba {
    rgb(0xc96442)
}

/// Blue: what is working.
pub(super) fn blue() -> Rgba {
    rgb(0x2f6fdb)
}

/// Green: a session at rest, in the session view's header.
pub(super) fn green() -> Rgba {
    rgb(0x3d8a52)
}

/// The card: the tint over the Mac's blur, or the same colour solid.
pub(super) fn card(glass: bool) -> Rgba {
    if glass { rgba(0xf6f3eebd) } else { rgb(0xf6f3ee) }
}

/// The 0.5px edge round the card.
pub(super) fn rim() -> Rgba {
    rgba(0x00000024)
}

/// The soft white highlight just inside the edge.
pub(super) fn highlight() -> Rgba {
    rgba(0xffffff99)
}

/// The hairline under the search and the header, and over the footer.
pub(super) fn hairline() -> Rgba {
    rgba(0x3c32281a)
}

/// The chips the keys are written on.
pub(super) fn chip() -> Rgba {
    rgba(0xffffff8c)
}

/// The selected row: a soft white fill.
pub(super) fn sel() -> Rgba {
    rgba(0xffffff9e)
}

/// The selected row's shadow, barely there: enough to seat it on the glass.
pub(super) fn sel_shadow() -> Vec<BoxShadow> {
    vec![BoxShadow { color: hsla(0., 0., 0., 0.06), offset: point(px(0.), px(1.)), blur_radius: px(2.), spread_radius: px(0.), inset: false }]
}

/// A past session's small dot.
pub(super) fn dot() -> Rgba {
    rgba(0x3c322840)
}

/// The reply field and the ask's card.
pub(super) fn field() -> Rgba {
    rgba(0xffffffb3)
}

/// The field's half-pixel edge, drawn as a shadow so it adds no size.
pub(super) fn field_edge() -> Vec<BoxShadow> {
    vec![BoxShadow { color: hsla(30. / 360., 0.2, 0.2, 0.12), offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(0.5), inset: false }]
}

/// The card's one shadow, where the window has room for it (not a Mac,
/// whose shadow is the system's): 0 22px 48px -14px rgba(30,22,14,.35).
pub(super) fn card_shadow() -> Vec<BoxShadow> {
    vec![BoxShadow { color: hsla(30. / 360., 0.36, 0.086, 0.35), offset: point(px(0.), px(22.)), blur_radius: px(48.), spread_radius: px(-14.), inset: false }]
}

/// A key chip: "↵", "⌘↵", "esc". Set in the mono face, which has the arrow
/// and the command sign on every system.
pub(super) fn kbd(label: &str) -> impl IntoElement {
    div()
        .flex_none()
        .h(px(18.))
        .px(px(6.))
        .rounded(px(5.))
        .bg(chip())
        .flex()
        .items_center()
        .justify_center()
        .font_family(crate::theme::MONO)
        .text_size(px(11.))
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(t2())
        .child(label.to_string())
}

/// A key and what it does, as the footers write it: the chip, then the words.
pub(super) fn hint(keys: &str, label: impl Into<gpui::SharedString>) -> gpui::Div {
    div().flex().items_center().gap(px(6.)).child(kbd(keys)).child(label.into())
}

/// The needs-you mark: a clay dot of `size` inside a soft ring 3px wide. The
/// ring is a circle of its own rather than a spread shadow, which GPUI draws
/// with squarish corners at this size.
pub(super) fn ask_dot(size: f32) -> gpui::Div {
    div()
        .flex_none()
        .size(px(size + 6.))
        .rounded_full()
        .bg(rgba(0xc964422e))
        .flex()
        .items_center()
        .justify_center()
        .child(div().size(px(size)).rounded_full().bg(clay()))
}
