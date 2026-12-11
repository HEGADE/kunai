// The Settings panel's own look, in one place. The panel is deliberately
// NEUTRAL rather than Calm: greys, white groups and one blue, no cream, no
// serif, no clay. Everything the panel draws reads its colours and its
// geometry from here, so a change to the look is a change to this file.
//
// The geometry is what the owner checks, so it is written as the few numbers
// every edge is derived from: the panel's padding (one left edge and one right
// edge for the title, tabs, machine card and groups), the row inset inside a
// group (where row text, section labels and "+ Add" sit), and the one rule for
// a row's right-hand side: everything it shows (a value, a status, one action,
// a drop-down, a switch) is one cluster that ENDS on the row inset, so every
// row in the panel finishes on the same edge and the label keeps the rest.

use gpui::{Rgba, rgb, rgba};

/// The panel's padding: the outer left and right edge of everything in it.
pub const PAD: f32 = 20.;
/// A row's inset inside its group; section labels use the same inset.
pub const INSET: f32 = 14.;
/// The width of a drop-down or an inline field, so every one in the panel is
/// the same size and ends on the row inset.
pub const COL_W: f32 = 170.;
/// How far a drop-down's text sits inside its box (the box starts this far
/// left of the cluster, so the text lands where a status would).
pub const COL_TEXT: f32 = 10.;
/// The least a row's label keeps when its right-hand side is long, so a long
/// value ellipsizes rather than eating the name of the row.
pub const LABEL_MIN: f32 = 84.;
/// The gap between a label and its right-hand cluster.
pub const LABEL_GAP: f32 = 16.;
/// The gap between a value and the action beside it.
pub const ACTION_GAP: f32 = 14.;
pub const ROW_H: f32 = 44.;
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
    if crate::theme::is_dark() {
        return dark();
    }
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

/// Settings on black: the groups are hairlines rather than white cards, as
/// every other surface is in the dark theme.
fn dark() -> Look {
    Look {
        bg: rgb(0x000000),
        group: rgb(0x0a0a0a),
        flow_bg: rgb(0x111111),
        group_border: rgba(0xffffff1f),
        hairline: rgb(0x1e1e1e),
        text: rgb(0xf2f2f2),
        text2: rgb(0xa9a9a9),
        text3: rgb(0x7c7c7c),
        placeholder: rgb(0x6a6a6a),
        accent: rgb(0x4f9dff),
        ring: rgba(0x4f9dff33),
        danger: rgb(0xff6b62),
        tab_bg: rgb(0x161616),
        tag_bg: rgb(0x1a1a1a),
        control_border: rgba(0xffffff26),
        switch_off: rgb(0x333333),
        button_off: rgb(0x262626),
        hover: rgb(0x141414),
        ok: rgb(0x4fdc86),
        warn: rgb(0xffab4d),
        off: rgb(0x4a4a4a),
    }
}
