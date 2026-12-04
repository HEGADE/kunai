// The Calm design's tokens, the same values as the approved mockup
// (/tmp/kunai-redesign/v4/src/v1-calm.html), so the app and the design can be
// compared side by side.

use gpui::{Rgba, rgb};

pub const SANS: &str = "Inter";
pub const SERIF: &str = "Newsreader";
pub const MONO: &str = "JetBrains Mono";

pub static FONT_FILES: &[&[u8]] = &[
    include_bytes!("../assets/fonts/Inter-400.ttf"),
    include_bytes!("../assets/fonts/Inter-500.ttf"),
    include_bytes!("../assets/fonts/Inter-600.ttf"),
    include_bytes!("../assets/fonts/Newsreader-400.ttf"),
    include_bytes!("../assets/fonts/Newsreader-500.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-400.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-500.ttf"),
];

#[allow(dead_code)]
pub struct Theme {
    pub canvas: Rgba,
    pub box_bg: Rgba,
    pub sunk: Rgba,
    pub line: Rgba,
    pub line_strong: Rgba,
    pub text: Rgba,
    pub text2: Rgba,
    pub text3: Rgba,
    pub run: Rgba,
    pub run_soft: Rgba,
    pub ask: Rgba,
    pub ok: Rgba,
    pub del: Rgba,
    pub accent: Rgba,
    pub me_bg: Rgba,
}

pub fn calm() -> Theme {
    Theme {
        canvas: rgb(0xfaf9f6),
        box_bg: rgb(0xffffff),
        sunk: rgb(0xf0eee9),
        line: rgb(0xe6e3dc),
        line_strong: rgb(0xd9d5cc),
        text: rgb(0x1f1e1c),
        text2: rgb(0x63605a),
        text3: rgb(0x9d998f),
        run: rgb(0x2f6fdb),
        run_soft: rgb(0xdbe6f8),
        ask: rgb(0xb8620e),
        ok: rgb(0x3d8a52),
        del: rgb(0xb3452f),
        accent: rgb(0xc96442),
        me_bg: rgb(0xefece5),
    }
}
