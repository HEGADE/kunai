// The Calm design's tokens. The greys are darker than the mockup's: text3 at
// 2.7:1 on the canvas and hairlines at 1.2:1 made the whole window read as
// soft on a real Retina screen, though every glyph was sharp. text3 now
// clears 4.5:1, text2 8:1.
// Otherwise the values follow the approved mockup
// (/tmp/kunai-redesign/v4/src/v1-calm.html), so the app and the design can be
// compared side by side.

use gpui::{Rgba, rgb};
use std::sync::atomic::{AtomicBool, Ordering};

pub const SANS: &str = "Inter";
pub const SERIF: &str = "Newsreader";
pub const MONO: &str = "JetBrains Mono";

/// Ligatures off, because the code shown must be the code: JetBrains Mono
/// joins `===`, `!=` and `->` into single glyphs the file does not contain.
pub fn no_ligatures() -> gpui::FontFeatures {
    gpui::FontFeatures(std::sync::Arc::new(vec![("calt".into(), 0), ("liga".into(), 0)]))
}

pub static FONT_FILES: &[&[u8]] = &[
    include_bytes!("../assets/fonts/Inter-400.ttf"),
    include_bytes!("../assets/fonts/Inter-500.ttf"),
    include_bytes!("../assets/fonts/Inter-600.ttf"),
    include_bytes!("../assets/fonts/Newsreader-400.ttf"),
    include_bytes!("../assets/fonts/Newsreader-500.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-400.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-500.ttf"),
];

// Light is Calm; dark is "K3, OLED and hairlines": true black everywhere, the
// surfaces drawn as #222/#2e2e2e hairlines rather than filled boxes, and the
// tinted icon squares left as the only real colour. The clay New session
// square and the red count stay vivid in both.
//
// `calm()` reads the CURRENT theme, so its ~270 call sites never had to learn
// that there are two. The choice lives in one atomic: a render reads it, and a
// switch flips it and asks every window to draw again (ui::appearance).

static DARK: AtomicBool = AtomicBool::new(false);

/// Whether the dark palette is the one being drawn.
pub fn is_dark() -> bool {
    DARK.load(Ordering::Relaxed)
}

/// Swap the palette. Only ui::appearance should call this, since a switch
/// also has to repaint every window.
pub fn set_dark(dark: bool) {
    DARK.store(dark, Ordering::Relaxed);
}

/// A colour that has a light and a dark value, for the few one-off colours
/// that are not worth a token of their own.
pub fn pick(light: u32, dark: u32) -> Rgba {
    rgb(if is_dark() { dark } else { light })
}

/// The same, with alpha (0xRRGGBBAA).
pub fn pick_a(light: u32, dark: u32) -> Rgba {
    gpui::rgba(if is_dark() { dark } else { light })
}

/// The reply's face: Newsreader on the cream page, Inter on black, where the
/// serif's thin strokes shimmered.
pub fn reply_font() -> &'static str {
    if is_dark() { SANS } else { SERIF }
}

#[allow(dead_code)]
#[derive(Clone, Copy)]
pub struct Theme {
    pub dark: bool,
    pub canvas: Rgba,
    pub box_bg: Rgba,
    pub sunk: Rgba,
    pub line: Rgba,
    pub line_strong: Rgba,
    pub text: Rgba,
    pub text2: Rgba,
    pub text3: Rgba,
    pub faint: Rgba,
    pub run: Rgba,
    pub run_soft: Rgba,
    pub ask: Rgba,
    pub ok: Rgba,
    pub del: Rgba,
    pub accent: Rgba,
    /// White glyphs on the clay square, the red count, a primary button.
    pub on_accent: Rgba,
    /// The red count on Needs you.
    pub badge: Rgba,
    /// Your own message's bubble and its edge (the same as the fill in light).
    pub me_bg: Rgba,
    pub me_line: Rgba,
    /// The sidebar's ground and the hairline where the page begins.
    pub side: Rgba,
    pub side_line: Rgba,
    /// A hovered row, the selected row and its edge, the active nav row.
    pub hov: Rgba,
    pub sel: Rgba,
    pub sel_line: Rgba,
    pub nav_on: Rgba,
    /// The tree's curved guides, and the rule over the sidebar's foot.
    pub guide: Rgba,
    pub rule: Rgba,
    /// The composer's edge and its placeholder.
    pub comp_line: Rgba,
    pub placeholder: Rgba,
    /// A quota bar's empty track.
    pub track: Rgba,
    /// Yolo's ink in the composer.
    pub yolo: Rgba,
    /// The permission card's fill and edge.
    pub ask_bg: Rgba,
    pub ask_line: Rgba,
    /// A removed and an added line: fill and ink.
    pub del_bg: Rgba,
    pub del_ink: Rgba,
    pub add_bg: Rgba,
    pub add_ink: Rgba,
    /// A queued prompt's dashed edge.
    pub queued_line: Rgba,
    /// The agent pill's running fill and spinner track.
    pub run_fill: Rgba,
    pub spin_ring: Rgba,
    /// The tinted squares: (fill, glyph).
    pub tint_blue: (Rgba, Rgba),
    pub tint_peach: (Rgba, Rgba),
    pub tint_purple: (Rgba, Rgba),
    pub tint_green: (Rgba, Rgba),
    pub tint_grey: (Rgba, Rgba),
    /// A running square's spinner track, a resting and an ended session's dot.
    pub spin_track: Rgba,
    pub dot_rest: Rgba,
    pub dot_ended: Rgba,
    /// The soft ring round an amber status dot.
    pub ask_ring: Rgba,
    /// How much of a drop shadow to draw: shadows read as smudges on black,
    /// where a hairline does their job.
    pub shadow: f32,
    /// The dialog scrim.
    pub scrim: Rgba,
    /// Code blocks.
    pub code_bg: Rgba,
    pub code_text: Rgba,
    pub code_kw: Rgba,
    pub code_str: Rgba,
    pub code_fn: Rgba,
    pub code_num: Rgba,
    pub code_com: Rgba,
}

pub fn calm() -> Theme {
    if is_dark() { K3 } else { LIGHT }
}

const fn c(hex: u32) -> Rgba {
    Rgba {
        r: ((hex >> 16) & 0xff) as f32 / 255.,
        g: ((hex >> 8) & 0xff) as f32 / 255.,
        b: (hex & 0xff) as f32 / 255.,
        a: 1.,
    }
}

const fn ca(hex: u32) -> Rgba {
    Rgba {
        r: ((hex >> 24) & 0xff) as f32 / 255.,
        g: ((hex >> 16) & 0xff) as f32 / 255.,
        b: ((hex >> 8) & 0xff) as f32 / 255.,
        a: (hex & 0xff) as f32 / 255.,
    }
}

pub const LIGHT: Theme = Theme {
    dark: false,
    canvas: c(0xfaf9f6),
    box_bg: c(0xffffff),
    sunk: c(0xf0eee9),
    line: c(0xe0dcd3),
    line_strong: c(0xcfcac0),
    text: c(0x1f1e1c),
    text2: c(0x4f4c46),
    text3: c(0x77736b),
    faint: c(0xb3ada2),
    run: c(0x2f6fdb),
    run_soft: c(0xdbe6f8),
    ask: c(0xb8620e),
    ok: c(0x3d8a52),
    del: c(0xb3452f),
    accent: c(0xc96442),
    on_accent: c(0xffffff),
    badge: c(0xef6a4c),
    me_bg: c(0xefece5),
    me_line: c(0xefece5),
    side: c(0xf3f0ea),
    side_line: c(0xe6e1d8),
    hov: c(0xf8f6f2),
    sel: c(0xfdfcfa),
    sel_line: c(0xfdfcfa),
    nav_on: c(0xe6e2da),
    guide: c(0xd6d0c5),
    rule: c(0xe2ded6),
    comp_line: c(0xdcd8ce),
    placeholder: c(0x8f8b82),
    track: c(0xece8e1),
    yolo: c(0x99500a),
    ask_bg: c(0xfdf3e6),
    ask_line: c(0xf1d6b0),
    del_bg: c(0xf8ebe6),
    del_ink: c(0x8e3420),
    add_bg: c(0xebf3ea),
    add_ink: c(0x2c6a3c),
    queued_line: c(0xd8d2c5),
    run_fill: c(0xf6e3d8),
    spin_ring: c(0xf1d9cf),
    tint_blue: (c(0xeef3ff), c(0x3b6fe0)),
    tint_peach: (c(0xfff1ea), c(0xc95a33)),
    tint_purple: (c(0xf3edff), c(0x7a52d9)),
    tint_green: (c(0xeaf7f0), c(0x2f8a5c)),
    tint_grey: (c(0xebe7e0), c(0x4f4c46)),
    spin_track: c(0xc7d6fb),
    dot_rest: c(0xc4bfb6),
    dot_ended: c(0xd6d1c8),
    ask_ring: c(0xf6e3cf),
    shadow: 1.,
    scrim: ca(0x1f1e1c2e),
    code_bg: c(0xf4f2ee),
    code_text: c(0x1f1e1c),
    code_kw: c(0x56607a),
    code_str: c(0x8a5a12),
    code_fn: c(0x16707f),
    code_num: c(0x7d3f9e),
    code_com: c(0x77736b),
};

pub const K3: Theme = Theme {
    dark: true,
    canvas: c(0x000000),
    box_bg: c(0x000000),
    sunk: c(0x0e0e0e),
    line: c(0x222222),
    line_strong: c(0x333333),
    text: c(0xf2f2f2),
    text2: c(0xa9a9a9),
    text3: c(0x7c7c7c),
    faint: c(0x4a4a4a),
    run: c(0x4f9dff),
    run_soft: c(0x0a1a33),
    ask: c(0xffab4d),
    ok: c(0x4fdc86),
    del: c(0xff6b62),
    accent: c(0xe5683c),
    on_accent: c(0xffffff),
    badge: c(0xff4f36),
    me_bg: c(0x000000),
    me_line: c(0x2e2e2e),
    side: c(0x000000),
    side_line: c(0x222222),
    hov: c(0x080808),
    sel: c(0x0d0d0d),
    sel_line: c(0x2e2e2e),
    nav_on: c(0x161616),
    guide: c(0x262626),
    rule: c(0x222222),
    comp_line: c(0x2e2e2e),
    placeholder: c(0x7c7c7c),
    track: c(0x1c1c1c),
    yolo: c(0xe0b978),
    ask_bg: c(0x1f1408),
    ask_line: c(0x4a3418),
    del_bg: c(0x2a0c0a),
    del_ink: c(0xff8a80),
    add_bg: c(0x06200f),
    add_ink: c(0x6fe09a),
    queued_line: c(0x333333),
    run_fill: c(0x2e140a),
    spin_ring: c(0x4a2414),
    tint_blue: (c(0x0c1d3d), c(0x69aaff)),
    tint_peach: (c(0x2e140a), c(0xff8f63)),
    tint_purple: (c(0x1d1340), c(0xb195ff)),
    tint_green: (c(0x08261a), c(0x5fe0a0)),
    tint_grey: (c(0x161616), c(0xb5b5b5)),
    spin_track: c(0x1c3a66),
    dot_rest: c(0x5a5a5a),
    dot_ended: c(0x3a3a3a),
    ask_ring: c(0x3a250c),
    shadow: 0.,
    scrim: ca(0x000000a0),
    code_bg: c(0x000000),
    code_text: c(0xececec),
    code_kw: c(0x8f9ac0),
    code_str: c(0xdcab68),
    code_fn: c(0x6fcadc),
    code_num: c(0xc19ad9),
    code_com: c(0x80838d),
};

/// The approved sidebar and New session designs' own palette (the "astra"
/// handoff: kunai-notes/designs/sidebar-astra and new-session-astra). Kept
/// apart from `Theme` so the conversation screens keep their tuned greys
/// while these two surfaces match the mockups value for value. Pairs are
/// (fill, glyph).
#[derive(Clone, Copy)]
pub struct Astra {
    pub page: Rgba,
    pub surface: Rgba,
    /// The destination line's fill, under the sheet.
    pub shelf: Rgba,
    pub line: Rgba,
    pub edge: Rgba,
    pub ink: Rgba,
    pub soft: Rgba,
    pub muted: Rgba,
    pub placeholder: Rgba,
    /// A hovered control or a checked menu row: an overlay, not a fill.
    pub hover: Rgba,
    pub selected: Rgba,
    pub control: Rgba,
    pub clay: Rgba,
    pub mark: Rgba,
    pub blue: Rgba,
    pub online: Rgba,
    pub ring: Rgba,
    pub azure: (Rgba, Rgba),
    pub violet: (Rgba, Rgba),
    pub sand: (Rgba, Rgba),
    pub grey: (Rgba, Rgba),
    pub peach: (Rgba, Rgba),
    pub mint: (Rgba, Rgba),
    pub rose: (Rgba, Rgba),
    /// The sidebar: its ground, its right rule, the tree's guides, the active
    /// nav row, the selected session and its edge.
    pub side: Rgba,
    pub rule: Rgba,
    pub guide: Rgba,
    pub nav: Rgba,
    pub sel: Rgba,
    pub sel_edge: Rgba,
    /// The red count, and a destructive menu item.
    pub badge: Rgba,
    pub danger: Rgba,
    /// A popover's rule between groups.
    pub pop_rule: Rgba,
    /// The window buttons drawn in the rail on Linux screenshots.
    pub lights: [Rgba; 3],
    pub shadow: f32,
}

pub fn astra() -> Astra {
    if is_dark() { ASTRA_K3 } else { ASTRA_LIGHT }
}

pub const ASTRA_LIGHT: Astra = Astra {
    page: c(0xfaf9f6),
    surface: c(0xffffff),
    shelf: c(0xf5f3ee),
    line: c(0xe0dcd3),
    edge: c(0xd8d3c9),
    ink: c(0x1f1e1c),
    soft: c(0x504d47),
    muted: c(0x77736b),
    placeholder: c(0x918d85),
    hover: ca(0x2018020d),
    selected: c(0xebe8e0),
    control: c(0xf1efe9),
    clay: c(0xc96442),
    mark: c(0xd67350),
    blue: c(0x2f6fdb),
    online: c(0x498556),
    ring: c(0xaaa59b),
    azure: (c(0xe7eefb), c(0x456fbc)),
    violet: (c(0xefeaf9), c(0x8161be)),
    sand: (c(0xf7ebdf), c(0xb07540)),
    grey: (c(0xeeebe5), c(0x645f57)),
    peach: (c(0xfceadd), c(0xb45326)),
    mint: (c(0xe5f1e9), c(0x498556)),
    rose: (c(0xfff0e6), c(0xd67350)),
    side: c(0xf3f0ea),
    rule: c(0xdedad1),
    guide: c(0xd8d3c9),
    nav: c(0xe7e3db),
    sel: c(0xffffff),
    sel_edge: c(0xdedad1),
    badge: c(0xc35039),
    danger: c(0xbd4236),
    pop_rule: c(0xe0dcd3),
    lights: [c(0xff5f57), c(0xffbd2e), c(0x28c840)],
    shadow: 1.,
};

pub const ASTRA_K3: Astra = Astra {
    page: c(0x000000),
    surface: c(0x0b0b0b),
    shelf: c(0x111111),
    line: c(0x222222),
    edge: c(0x333333),
    ink: c(0xefefed),
    soft: c(0xc2c1bf),
    muted: c(0x969593),
    placeholder: c(0x838381),
    hover: ca(0xffffff12),
    selected: c(0x252525),
    control: c(0x1c1c1c),
    clay: c(0xc96442),
    mark: c(0xe38866),
    blue: c(0x76a7ff),
    online: c(0x70b585),
    ring: c(0x747474),
    azure: (c(0x122239), c(0x89b2f6)),
    violet: (c(0x251b36), c(0xb097ec)),
    sand: (c(0x302116), c(0xd9a370)),
    grey: (c(0x191919), c(0xb1afac)),
    peach: (c(0x382116), c(0xf3a170)),
    mint: (c(0x142b1f), c(0x70b585)),
    rose: (c(0x2a1a14), c(0xe38866)),
    side: c(0x0b0b0b),
    rule: c(0x262626),
    guide: c(0x343434),
    nav: c(0x212121),
    sel: c(0x1b1b1b),
    sel_edge: c(0x262626),
    badge: c(0xbd4934),
    danger: c(0xff8479),
    pop_rule: c(0x222222),
    lights: [c(0xff5f57), c(0xffbd2e), c(0x28c840)],
    shadow: 0.,
};

/// The popover shadow both designs share: (0, 10, 32, #36250717) and
/// (0, 2, 6, #3625070a) in Calm; none in K3, where a 1px black keyline does
/// the job.
pub fn astra_float() -> Vec<gpui::BoxShadow> {
    use gpui::{BoxShadow, point, px};
    if is_dark() {
        return vec![BoxShadow { color: ca(0x000000ff).into(), offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(1.), inset: false }];
    }
    vec![
        BoxShadow { color: ca(0x36250717).into(), offset: point(px(0.), px(10.)), blur_radius: px(32.), spread_radius: px(0.), inset: false },
        BoxShadow { color: ca(0x3625070a).into(), offset: point(px(0.), px(2.)), blur_radius: px(6.), spread_radius: px(0.), inset: false },
    ]
}

/// The New session composer's resting shadow: 0 8 28 #3625070a, 0 2 5 #36250707.
pub fn astra_composer_shadow() -> Vec<gpui::BoxShadow> {
    use gpui::{BoxShadow, point, px};
    if is_dark() {
        return Vec::new();
    }
    vec![
        BoxShadow { color: ca(0x3625070a).into(), offset: point(px(0.), px(8.)), blur_radius: px(28.), spread_radius: px(0.), inset: false },
        BoxShadow { color: ca(0x36250707).into(), offset: point(px(0.), px(2.)), blur_radius: px(5.), spread_radius: px(0.), inset: false },
    ]
}
