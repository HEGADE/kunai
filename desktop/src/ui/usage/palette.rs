// One colour per agent, the same on every part of the Usage screen and the
// same values as the web (web/src/lib/agentColors.ts), so a reader who learned
// "Codex is green" on the phone reads the desktop chart without relearning it.
//
// This is the sanctioned break in the near-monochrome rule: a colour is spent
// only where it stands for somebody else's product, because there the colour
// IS the information, and a stacked column split three ways is unreadable in
// three steps of one grey. Colour is never the only channel: every segment
// carries a 2px gap in the surface colour, every legend row names itself, and
// the breakdown table repeats every number as text.

use gpui::{Rgba, rgb};

/// Fixed order, and that is a correctness rule rather than tidiness: segments
/// are stacked and legends listed in THIS order, never by size, so a quiet week
/// for one agent cannot reshuffle the stack and repaint what the reader had
/// already learned. Colour follows the agent, never its rank.
///
/// GLM's violet was found by searching against the same validator the web's
/// palette went through: beside the three that occur it moves no worst pair
/// and clears 3:1 on the cream canvas as well as the web's dark one, where an
/// amber collapses onto Claude's clay and a blue-violet onto Grok's blue for a
/// reader with deuteranopia (web/src/lib/agentColors.ts has the numbers).
pub const PALETTE: [(&str, u32); 5] =
    [("Claude", 0xd95926), ("Codex", 0x199e70), ("Grok", 0x3987e5), ("Kimi", 0xd55181), ("GLM", 0xa030b0)];

/// The residual bucket for an unrecognised family: a neutral, because it is
/// the absence of an identity, not a fifth one.
pub const OTHER: u32 = 0x82838a;

pub const AGENT_ORDER: [&str; 6] = ["Claude", "Codex", "Grok", "Kimi", "GLM", "Other"];

pub fn agent_color(name: &str) -> Rgba {
    rgb(PALETTE.iter().find(|p| p.0 == name).map(|p| p.1).unwrap_or(OTHER))
}

/// Position in the fixed order; unknown names sort last, beside Other.
pub fn agent_rank(name: &str) -> usize {
    AGENT_ORDER.iter().position(|a| *a == name).unwrap_or(AGENT_ORDER.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(hex: u32) -> f64 {
        let ch = |v: u32| {
            let c = v as f64 / 255.0;
            if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * ch(hex >> 16 & 0xff) + 0.7152 * ch(hex >> 8 & 0xff) + 0.0722 * ch(hex & 0xff)
    }

    fn contrast(a: u32, b: u32) -> f64 {
        let (x, y) = (luminance(a), luminance(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    #[test]
    fn the_order_is_fixed_and_unknowns_sort_last() {
        assert_eq!(agent_rank("Claude"), 0);
        assert_eq!(agent_rank("Codex"), 1);
        assert_eq!(agent_rank("Grok"), 2);
        assert_eq!(agent_rank("Kimi"), 3);
        assert_eq!(agent_rank("GLM"), 4);
        assert_eq!(agent_rank("Other"), 5);
        assert_eq!(agent_rank("Mystery"), 6);
        assert_eq!(agent_color("Mystery"), rgb(OTHER));
    }

    // The web's palette was validated against a near-black canvas; this app's
    // is cream. A graphical mark needs 3:1 against what it sits on, so the
    // same values are checked against the Calm canvas and card colours here.
    #[test]
    fn every_agent_colour_reads_on_the_calm_surfaces() {
        for (name, hex) in PALETTE {
            for surface in [0xfaf9f6, 0xffffff] {
                let c = contrast(hex, surface);
                assert!(c >= 3.0, "{name} is {c:.2}:1 on {surface:06x}");
            }
        }
    }
}
