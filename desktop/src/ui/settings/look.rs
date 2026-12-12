// Settings' own look, in one place. Settings is deliberately NEUTRAL rather
// than Calm: greys, white groups, Inter, and blue only for what is active (a
// link, a switch that is on, the field with the keyboard). Everything it
// draws reads its colours and its geometry from here, so a change to the
// look is a change to this file. Light and K3 dark come from the approved
// S7 mockup's own tokens.
//
// The geometry is what the owner checks, so it is written as the few numbers
// every edge is derived from: the content column (one left edge and one
// right edge for the breadcrumb, the page head and the groups), the row
// inset inside a group (where the row icon, the section labels and "+ Add"
// sit), the icon column (so every label starts on one x, which is also where
// a row's hairline starts), and the fixed right-hand column every control
// lives in (`COL_W`, ending on the row inset): a value or a status starts on
// its left edge, a drop-down or a segmented choice fills it, and the one
// action a row offers ends on its right edge.

use gpui::{Rgba, rgb, rgba};

/// The tree on the left, and its padding.
pub const TREE_W: f32 = 272.;
pub const TREE_PAD: f32 = 12.;
/// The content column: its width, and how far below the top it starts.
pub const CONTENT_W: f32 = 680.;
pub const CONTENT_TOP: f32 = 44.;
/// The content pane's side padding when the window is narrower than the column.
pub const PAD: f32 = 28.;
/// A row's inset inside its group; section labels use the same inset.
pub const INSET: f32 = 16.;
/// The fixed right-hand column a row's controls live in.
pub const COL_W: f32 = 240.;
/// How far a drop-down's text sits inside its box.
pub const COL_TEXT: f32 = 12.;
/// The least a row's label keeps when its right-hand side is long.
pub const LABEL_MIN: f32 = 84.;
/// The gap between a label and the column.
pub const LABEL_GAP: f32 = 12.;
/// The gap between the things inside the column.
pub const ACTION_GAP: f32 = 10.;
pub const ROW_H: f32 = 52.;
/// Space above every section but the first.
pub const GAP: f32 = 28.;
pub const RADIUS: f32 = 12.;
/// A row's icon, and the icon column it sits in (icon plus its margin), so
/// every label (and every hairline between rows) starts INSET + ICON_W in.
pub const ICON: f32 = 16.;
pub const ICON_W: f32 = 34.;
/// Controls inside a row: drop-downs, inputs and inline buttons.
pub const CONTROL_H: f32 = 32.;
pub const INPUT_H: f32 = 32.;
pub const DOT: f32 = 7.;

pub const TEXT: f32 = 13.5;
pub const SMALL: f32 = 13.;
pub const LABEL: f32 = 12.5;
pub const NOTE: f32 = 12.;

pub struct Look {
    pub bg: Rgba,
    pub group: Rgba,
    /// A row a flow is happening in: the group with a breath of blue.
    pub flow_bg: Rgba,
    pub group_border: Rgba,
    pub hairline: Rgba,
    pub text: Rgba,
    pub text2: Rgba,
    pub text3: Rgba,
    /// A row's outline icon.
    pub icon: Rgba,
    pub placeholder: Rgba,
    pub accent: Rgba,
    /// The focus ring of an input, the accent at ~15%.
    pub ring: Rgba,
    pub danger: Rgba,
    /// A segmented choice's track.
    pub tab_bg: Rgba,
    pub tag_bg: Rgba,
    /// A control's own fill (a drop-down, an input, the chosen segment).
    pub control: Rgba,
    pub control_border: Rgba,
    pub switch_off: Rgba,
    pub button_off: Rgba,
    pub hover: Rgba,
    pub ok: Rgba,
    pub warn: Rgba,
    /// Warn as small TEXT: look `warn` is 2.6:1 on white, so light uses the
    /// theme's `ask` (4.6:1); dark keeps the warn itself.
    pub warn_ink: Rgba,
    pub off: Rgba,
    /// The battery instrument (power.rs): an empty cell, and a full one a
    /// step off pure ink (a slab of 43 ink cells outshouted the number).
    pub cell_empty: Rgba,
    pub cell_full: Rgba,
    /// The tree: its ground, the hairline at its edge, its guides, a hovered
    /// row, the selected row and the hairline round it.
    pub nav: Rgba,
    pub nav_line: Rgba,
    pub guide: Rgba,
    pub nav_hover: Rgba,
    pub sel: Rgba,
    pub sel_ring: Rgba,
    /// What a category's square is tinted with: (fill, glyph).
    pub tint_blue: (Rgba, Rgba),
    pub tint_peach: (Rgba, Rgba),
    pub tint_purple: (Rgba, Rgba),
    pub tint_green: (Rgba, Rgba),
    pub tint_grey: (Rgba, Rgba),
    /// The hairline round a square (dark only, where a fill alone sinks).
    pub square_line: Rgba,
}

pub fn look() -> Look {
    if crate::theme::is_dark() {
        return dark();
    }
    Look {
        bg: rgb(0xf7f7f7),
        group: rgb(0xffffff),
        flow_bg: rgb(0xf9fbff),
        group_border: rgba(0x00000017),
        hairline: rgba(0x00000011),
        text: rgb(0x1d1d1f),
        text2: rgb(0x6e6e73),
        text3: rgb(0x98989d),
        icon: rgb(0x6e6e73),
        placeholder: rgb(0xa1a1a6),
        accent: rgb(0x2f6fdb),
        ring: rgba(0x2f6fdb26),
        danger: rgb(0xd93f2b),
        tab_bg: rgb(0xececee),
        tag_bg: rgb(0xefeff1),
        control: rgb(0xffffff),
        control_border: rgba(0x00000026),
        switch_off: rgb(0xdcdcdf),
        button_off: rgb(0xe4e4e7),
        hover: rgb(0xf2f2f4),
        ok: rgb(0x34a26b),
        warn: rgb(0xe0892c),
        warn_ink: rgb(0xb8620e),
        off: rgb(0xcfcfd3),
        cell_empty: rgb(0xececee),
        cell_full: rgb(0x2c2c2e),
        nav: rgb(0xf1f1f2),
        nav_line: rgb(0xe3e3e5),
        guide: rgb(0xd4d4d8),
        nav_hover: rgb(0xe9e9eb),
        sel: rgb(0xffffff),
        sel_ring: rgba(0x00000014),
        tint_blue: (rgb(0xeef3ff), rgb(0x2f6fdb)),
        tint_peach: (rgb(0xfff1ea), rgb(0xe0673f)),
        tint_purple: (rgb(0xf3edff), rgb(0x7c5ad6)),
        tint_green: (rgb(0xeaf7f0), rgb(0x3d8a63)),
        tint_grey: (rgb(0xe9e8e4), rgb(0x4f4c46)),
        square_line: rgba(0x00000000),
    }
}

/// Settings on black (K3): the groups are hairlines rather than white cards,
/// as every other surface is in the dark theme.
fn dark() -> Look {
    Look {
        bg: rgb(0x000000),
        group: rgb(0x000000),
        flow_bg: rgb(0x050a12),
        group_border: rgb(0x222222),
        hairline: rgb(0x1c1c1c),
        text: rgb(0xf2f2f2),
        text2: rgb(0xa9a9a9),
        text3: rgb(0x7c7c7c),
        icon: rgb(0xa9a9a9),
        placeholder: rgb(0x6a6a6a),
        accent: rgb(0x4f9dff),
        ring: rgba(0x4f9dff33),
        danger: rgb(0xff6b62),
        tab_bg: rgb(0x0e0e0e),
        tag_bg: rgb(0x1a1a1a),
        control: rgb(0x0e0e0e),
        control_border: rgb(0x333333),
        switch_off: rgb(0x333333),
        button_off: rgb(0x262626),
        hover: rgb(0x0b0b0b),
        ok: rgb(0x4fdc86),
        warn: rgb(0xffab4d),
        warn_ink: rgb(0xffab4d),
        off: rgb(0x4a4a4a),
        cell_empty: rgb(0x1a1a1a),
        cell_full: rgb(0xb5b5b5),
        nav: rgb(0x000000),
        nav_line: rgb(0x222222),
        guide: rgb(0x262626),
        nav_hover: rgb(0x080808),
        sel: rgb(0x0d0d0d),
        sel_ring: rgb(0x2e2e2e),
        tint_blue: (rgb(0x0a1a33), rgb(0x4f9dff)),
        tint_peach: (rgb(0x2b150c), rgb(0xff8a5c)),
        tint_purple: (rgb(0x1c1433), rgb(0xa98bff)),
        tint_green: (rgb(0x0b2417), rgb(0x4fdc86)),
        tint_grey: (rgb(0x161616), rgb(0xa9a9a9)),
        square_line: rgb(0x262626),
    }
}
