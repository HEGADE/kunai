// X-ray's colours: the astra palette plus the few the X-ray design adds (the
// selected finding, the pin's ink, the chart's neutrals and its two hues).
// Values are the approved design's, light and K3, and nothing here is used
// outside X-ray.

use crate::theme::{self, Astra};
use gpui::{Rgba, rgb, rgba};

#[derive(Clone, Copy)]
pub struct Ink {
    pub a: Astra,
    /// A rule finer than `line`: the trace's caption rule and the rebuild track.
    pub fine: Rgba,
    /// The selected finding's ground, a carried-result row's mark.
    pub focus: Rgba,
    /// Text and glyphs on that ground, and a pin's label.
    pub tag: Rgba,
    /// The active tab's underline.
    pub cut: Rgba,
    /// The neutral and mint tiles (the mint is the design's, a step
    /// greener than the sidebar's).
    pub neutral: (Rgba, Rgba),
    pub mint: (Rgba, Rgba),
    /// Chart neutrals: light, middle, strong.
    pub light: Rgba,
    pub meas: Rgba,
    pub bold: Rgba,
    /// The trace's two hues, the same in both modes: context and rebuilds.
    pub plot: Rgba,
    pub miss: Rgba,
    /// The selected segment's ground in a segmented control.
    pub seg_on: Rgba,
    pub dark: bool,
}

pub fn ink() -> Ink {
    let dark = theme::is_dark();
    let a = theme::astra();
    let pick = |l: u32, d: u32| rgb(if dark { d } else { l });
    Ink {
        a,
        fine: pick(0xebe8e1, 0x1f1f1f),
        focus: pick(0xe7eefb, 0x101f34),
        tag: pick(0x295fa8, 0x94bdfd),
        cut: pick(0xc96442, 0xe38866),
        neutral: (pick(0xeeebe5, 0x191919), pick(0x645f57, 0xb1afac)),
        mint: (pick(0xe4f2ea, 0x0e261c), pick(0x39805c, 0x66c99a)),
        light: pick(0xd2cec5, 0x444444),
        meas: pick(0x85817a, 0x979593),
        bold: pick(0x514f4b, 0xd3d2d0),
        plot: rgb(0x3987e5),
        miss: rgb(0xd95926),
        seg_on: if dark { rgb(0x040404) } else { a.surface },
        dark,
    }
}

/// A colour at `alpha` of its own opacity.
pub fn alpha(c: Rgba, a: f32) -> Rgba {
    Rgba { a: c.a * a, ..c }
}

/// The selected segment's lift: a soft drop and a hairline ring, or in K3 the
/// ring alone.
pub fn seg_shadow(dark: bool) -> Vec<gpui::BoxShadow> {
    use gpui::{BoxShadow, point, px};
    let ring = |c: u32| BoxShadow { color: rgba(c).into(), offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(1.), inset: false };
    if dark {
        return vec![ring(0x303030ff)];
    }
    vec![
        BoxShadow { color: rgba(0x2d231423).into(), offset: point(px(0.), px(1.)), blur_radius: px(4.), spread_radius: px(0.), inset: false },
        ring(0x3329060a),
    ]
}
