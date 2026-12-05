// The Settings panel's own look, in one place. The panel is deliberately
// NEUTRAL rather than Calm: greys, white groups and one blue, no cream, no
// serif, no clay. Everything the panel draws reads its colours and its
// geometry from here, so a change to the look is a change to this file.
//
// The geometry is what the owner checks, so it is written as the few numbers
// every edge is derived from: the panel's padding (one left edge and one right
// edge for the title, tabs, machine card and groups), the row inset inside a
// group (where row text, section labels and "+ Add" sit), and the fixed right
// column (where every value, status, drop-down, link and switch lines up).

use gpui::{Rgba, rgb, rgba};

/// The panel's padding: the outer left and right edge of everything in it.
pub const PAD: f32 = 20.;
/// A row's inset inside its group; section labels use the same inset.
pub const INSET: f32 = 12.;
/// The fixed right-hand column of a row, ending at the row inset.
pub const COL_W: f32 = 170.;
/// Where text starts inside the column (a drop-down's box starts this far
/// left of it, so its text lands on the same x as a status dot).
pub const COL_TEXT: f32 = 10.;
pub const ROW_H: f32 = 40.;
pub const HEADER_H: f32 = 56.;
pub const TAB: f32 = 36.;
/// Space between groups.
pub const GAP: f32 = 20.;
pub const RADIUS: f32 = 9.;
/// The icon column at a row's left.
pub const ICON_W: f32 = 24.;
/// Controls inside a row: drop-downs and inline buttons.
pub const CONTROL_H: f32 = 26.;
pub const INPUT_H: f32 = 28.;
pub const DOT: f32 = 7.;

pub const TEXT: f32 = 13.;
pub const SMALL: f32 = 12.5;
pub const LABEL: f32 = 11.5;

pub struct Look {
    pub bg: Rgba,
    pub group: Rgba,
    /// A row a flow is happening in, a shade off the group's white.
    pub flow_bg: Rgba,
    pub group_border: Rgba,
    pub hairline: Rgba,
    pub text: Rgba,
    pub text2: Rgba,
    pub text3: Rgba,
    pub placeholder: Rgba,
    pub accent: Rgba,
    /// The focus ring of an input, the accent at ~15%.
    pub ring: Rgba,
    pub danger: Rgba,
    pub tab_bg: Rgba,
    pub tag_bg: Rgba,
    pub control_border: Rgba,
    pub switch_off: Rgba,
    pub button_off: Rgba,
    pub hover: Rgba,
    pub ok: Rgba,
    pub warn: Rgba,
    pub off: Rgba,
}

pub fn look() -> Look {
    Look {
        bg: rgb(0xf7f7f7),
        group: rgb(0xffffff),
        flow_bg: rgb(0xfcfcfc),
        group_border: rgba(0x0000001a),
        hairline: rgb(0xe6e6e6),
        text: rgb(0x1d1d1f),
        text2: rgb(0x6e6e73),
        text3: rgb(0x98989d),
        placeholder: rgb(0xa1a1a6),
        // The app's own `run` blue.
        accent: rgb(0x2f6fdb),
        ring: rgba(0x2f6fdb26),
        danger: rgb(0xd93f2b),
        tab_bg: rgb(0xececee),
        tag_bg: rgb(0xefeff1),
        control_border: rgba(0x00000022),
        switch_off: rgb(0xd6d6da),
        button_off: rgb(0xe4e4e7),
        hover: rgb(0xf2f2f4),
        ok: rgb(0x3d8a52),
        warn: rgb(0xd9822b),
        off: rgb(0xcfcac0),
    }
}
