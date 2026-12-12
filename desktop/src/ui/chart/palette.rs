// The categorical palette for charts an agent draws, the same eight values as
// the web (web/src/lib/chart/palette.ts), so a series reads the same colour on
// the phone and on the desktop.
//
// Hue is spent here because a chart's series ARE the information: three steps
// of one grey cannot be told apart. The first five are the Usage page's agent
// hues (usage/palette.rs) in a different order, so kunai has one set of chart
// colours rather than two; the last three were searched for against the
// validator rather than picked by eye.
//
// Validated with the dataviz palette validator (OKLab dE, protan/deutan
// simulation, contrast) against the cream canvas #faf9f6 (light), the K3
// black #000000 and the web's #0b0b0c (dark), in this exact order. Every check
// passes in every mode:
//
//   lightness band  PASS   chroma floor  PASS   contrast  all >= 3:1
//   CVD (adjacent)  worst green<->clay dE 9.4 (deutan), target >= 8
//   normal vision   worst magenta<->violet dE 15.9, floor 15
//
// Two caps come from the same run and are enforced by the server's validator.
// A scatter puts EVERY pair of series side by side, and only the first four
// pass all-pairs (CVD 9.4, normal 20.9), so a scatter takes four series at
// most. A pie is a ring whose last slice touches its first: up to five slices
// the wrap (magenta back to blue, dE 15.9 CVD / 26.5 normal) passes, and a
// sixth slice would put indigo next to blue (dE 5.3). Lines, bars and areas
// only meet their neighbours and take all eight.
//
// The same hex in light and dark: every value sits inside both lightness
// bands and clears 3:1 on both surfaces, so a second set would only be a
// second thing to keep in step. Colour is never the only channel: a legend
// names every series, the tooltip names what is under the pointer, and the
// spec disclosure holds every number as text.

use gpui::{Rgba, rgb};

/// Fixed order: series are coloured by first appearance, never by size, so
/// the same data always paints the same way.
pub const PALETTE: [u32; 8] = [
    0x3987e5, // blue
    0xd95926, // clay
    0x199e70, // green
    0xa030b0, // violet
    0xd55181, // magenta
    0x6f62e0, // indigo
    0xb8860b, // ochre
    0x0f9bb0, // teal
];

/// The colour of the i-th series (or pie slice). Past eight it repeats, which
/// the server's validator never lets happen.
pub fn series(i: usize) -> Rgba {
    rgb(PALETTE[i % PALETTE.len()])
}

/// The same with an alpha, for an area's wash.
pub fn wash(i: usize, alpha: f32) -> Rgba {
    let mut c = series(i);
    c.a = alpha;
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lum(hex: u32) -> f64 {
        let ch = |v: u32| {
            let c = v as f64 / 255.0;
            if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * ch(hex >> 16 & 0xff) + 0.7152 * ch(hex >> 8 & 0xff) + 0.0722 * ch(hex & 0xff)
    }

    // A graphical mark needs 3:1 against what it sits on, in both themes.
    #[test]
    fn every_hue_reads_on_both_surfaces() {
        for hex in PALETTE {
            for surface in [0xfaf9f6, 0xffffff, 0x000000, 0x0b0b0c] {
                let (a, b) = (lum(hex), lum(surface));
                let c = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                assert!(c >= 3.0, "{hex:06x} is {c:.2}:1 on {surface:06x}");
            }
        }
    }

    // Kept identical to the web's copy; a change to one is a change to both.
    #[test]
    fn the_web_palette_matches() {
        let p = concat!(env!("CARGO_MANIFEST_DIR"), "/../web/src/lib/chart/palette.ts");
        let Ok(ts) = std::fs::read_to_string(p) else { return };
        for hex in PALETTE {
            assert!(ts.to_lowercase().contains(&format!("#{hex:06x}")), "#{hex:06x} missing from palette.ts");
        }
    }
}
