// The reply in a session's view, read from its beginning and faded out at
// the bottom when it is longer than the room.
//
// The fade belongs to the TEXT, not to a band painted over it: on the Mac's
// frosted glass a band in the card's colour shows as a stripe of thicker
// tint, since the glass under it is not one flat colour. GPUI has no alpha
// mask, so the reply is laid out here line by line (the markdown flattened to
// paragraphs, list items and code lines, each shaped at the panel's width to
// find where it wraps), and each visual line is drawn on its own with an
// opacity read off the mask at its height: solid down to 62% of the room,
// gone by 92%, the same stops as the design's CSS mask. Lines past the room
// are not drawn at all, so nothing is ever cut through the middle.

use super::*;
use crate::ui::conversation::markdown::{Inline, MdBlock, parse};
use gpui::{Font, FontStyle, StyledText, TextRun, font};

/// The reply's type: the app's serif, a step under the conversation's 17px.
pub(super) const SIZE: f32 = 15.5;
pub(super) const LINE: f32 = SIZE * 1.6;
/// Space between paragraphs, and between list items.
const PARA_GAP: f32 = 9.;
const ITEM_GAP: f32 = 4.;
/// A list item's text starts this far in; the marker sits in the gutter.
const INDENT: f32 = 18.;
/// The mask's stops, as fractions of the room.
const FADE_FROM: f32 = 0.62;
const FADE_TO: f32 = 0.92;

/// One line as it will be drawn.
#[derive(Clone)]
pub(super) struct VLine {
    y: f32,
    indent: f32,
    marker: Option<SharedString>,
    text: SharedString,
    runs: Vec<TextRun>,
}

/// The reply laid out at a width: its lines, and how tall it all is.
#[derive(Clone, Default)]
pub(super) struct Reading {
    lines: Vec<VLine>,
    pub height: f32,
}

/// A paragraph-like piece of the flattened reply.
struct Piece {
    inline: Inline,
    indent: f32,
    marker: Option<String>,
    gap: f32,
    mono: bool,
    muted: bool,
}

fn flatten(blocks: &[MdBlock], indent: f32, muted: bool, out: &mut Vec<Piece>) {
    for b in blocks {
        let gap = if out.is_empty() { 0. } else { PARA_GAP };
        let plain = |text: &str| Inline { text: text.to_string(), spans: Vec::new(), links: Vec::new() };
        match b {
            MdBlock::Para(i) => out.push(Piece { inline: i.clone(), indent, marker: None, gap, mono: false, muted }),
            MdBlock::Heading(_, i) => {
                let mut i = i.clone();
                for s in &mut i.spans {
                    s.bold = true;
                }
                out.push(Piece { inline: i, indent, marker: None, gap, mono: false, muted })
            }
            MdBlock::Code { text, .. } => {
                for (n, l) in text.lines().enumerate() {
                    let g = if n == 0 { gap } else { 0. };
                    out.push(Piece { inline: plain(l), indent, marker: None, gap: g, mono: true, muted: true });
                }
            }
            MdBlock::Quote(inner) => flatten(inner, indent + 14., true, out),
            MdBlock::List { start, items } => {
                for (n, item) in items.iter().enumerate() {
                    let marker = match start {
                        Some(s) => format!("{}.", s + n as u64),
                        None => "\u{2022}".into(),
                    };
                    let first = out.len();
                    flatten(item, indent + INDENT, muted, out);
                    if let Some(p) = out.get_mut(first) {
                        p.marker = Some(marker);
                        p.gap = if first == 0 { 0. } else if n == 0 { PARA_GAP - 1. } else { ITEM_GAP };
                    }
                }
            }
            MdBlock::Table { head, rows } => {
                for row in std::iter::once(head).chain(rows.iter()) {
                    let text = row.iter().map(|c| c.text.as_str()).collect::<Vec<_>>().join("  \u{b7}  ");
                    out.push(Piece { inline: plain(&text), indent, marker: None, gap: ITEM_GAP, mono: false, muted });
                }
            }
            MdBlock::Rule => {}
            MdBlock::Image { alt, .. } => out.push(Piece { inline: plain(alt), indent, marker: None, gap, mono: false, muted: true }),
        }
    }
}

fn font_for(mono: bool, bold: bool, italic: bool) -> Font {
    let mut f = font(if mono { theme::MONO } else { theme::SERIF });
    if bold {
        f.weight = FontWeight::MEDIUM;
    }
    if italic {
        f.style = FontStyle::Italic;
    }
    f
}

fn runs_for(p: &Piece) -> Vec<TextRun> {
    let color: gpui::Hsla = if p.muted { glass::t2().into() } else { glass::ink().into() };
    let code: gpui::Hsla = glass::t2().into();
    let run = |len: usize, mono: bool, bold: bool, italic: bool| TextRun {
        len,
        font: font_for(mono, bold, italic),
        // Code inside prose is set apart by its face and a quieter ink.
        color: if mono && !p.mono { code } else { color },
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    if p.inline.spans.is_empty() {
        return vec![run(p.inline.text.len(), p.mono, false, false)];
    }
    p.inline.spans.iter().map(|s| run(s.len, p.mono || s.code, s.bold, s.italic)).collect()
}

/// The runs covering `range` of the text `runs` cover.
fn slice_runs(runs: &[TextRun], range: std::ops::Range<usize>) -> Vec<TextRun> {
    let mut out = Vec::new();
    let mut at = 0;
    for r in runs {
        let (a, z) = (at.max(range.start), (at + r.len).min(range.end));
        if z > a {
            out.push(TextRun { len: z - a, ..r.clone() });
        }
        at += r.len;
    }
    out
}

/// Lays `md` out at `width`: every visual line and where it sits.
pub(super) fn lay_out(md: &str, width: f32, window: &mut Window) -> Reading {
    let mut pieces = Vec::new();
    flatten(&parse(md), 0., false, &mut pieces);
    let mut lines = Vec::new();
    let mut y = 0.;
    for p in pieces {
        if p.inline.text.trim().is_empty() {
            continue;
        }
        y += p.gap;
        let runs = runs_for(&p);
        let mut marker = p.marker.map(SharedString::from);
        let mut start = 0;
        // Each hard line of the piece is shaped on its own.
        for hard in p.inline.text.split('\n') {
            let range = start..start + hard.len();
            start = range.end + 1;
            let hard_runs = slice_runs(&runs, range);
            let text: SharedString = hard.to_string().into();
            let wraps = if p.mono || hard.is_empty() {
                Vec::new()
            } else {
                window
                    .text_system()
                    .shape_text(text.clone(), px(SIZE), &hard_runs, Some(px(width - p.indent)), None)
                    .ok()
                    .and_then(|w| w.into_iter().next())
                    .map(|w| {
                        let l = &w.unwrapped_layout;
                        w.wrap_boundaries()
                            .iter()
                            .filter_map(|b| l.runs.get(b.run_ix).and_then(|r| r.glyphs.get(b.glyph_ix)).map(|g| g.index))
                            .collect()
                    })
                    .unwrap_or_default()
            };
            let mut cuts = vec![0];
            cuts.extend(wraps.into_iter().filter(|&i| i > 0 && i < hard.len()));
            cuts.push(hard.len());
            cuts.dedup();
            for pair in cuts.windows(2) {
                let (a, z) = (pair[0], pair[1]);
                let seg = hard[a..z].trim_end();
                let lead = hard[a..z].len() - hard[a..z].trim_start().len();
                let seg = seg.trim_start();
                let a = a + lead;
                lines.push(VLine {
                    y,
                    indent: p.indent,
                    marker: marker.take(),
                    text: seg.to_string().into(),
                    runs: slice_runs(&hard_runs, a..a + seg.len()),
                });
                y += LINE;
            }
        }
    }
    Reading { lines, height: y }
}

/// How opaque a line is when its middle sits `at` of the way down the room.
pub(super) fn mask(at: f32) -> f32 {
    ((FADE_TO - at) / (FADE_TO - FADE_FROM)).clamp(0., 1.)
}

impl Reading {
    /// Whether the reply is longer than `room`.
    pub(super) fn overflows(&self, room: f32) -> bool {
        self.height > room + 0.5
    }

    /// The reply in `room`: whole when it fits, faded out by the mask when
    /// it does not.
    pub(super) fn render(&self, room: f32) -> AnyElement {
        let cut = self.overflows(room);
        let shown = if cut { room } else { self.height };
        let mut col = div().relative().w_full().h(px(shown)).overflow_hidden();
        for l in &self.lines {
            if l.y + LINE > shown + 0.5 && !cut {
                break;
            }
            let alpha = if cut { mask((l.y + LINE / 2.) / room) } else { 1. };
            if alpha < 0.04 || l.y >= shown {
                continue;
            }
            let text = StyledText::new(l.text.clone()).with_runs(l.runs.clone());
            col = col.child(
                div()
                    .absolute()
                    .top(px(l.y))
                    .left(px(l.indent))
                    .right_0()
                    .h(px(LINE))
                    .opacity(alpha)
                    .whitespace_nowrap()
                    .text_size(px(SIZE))
                    .line_height(px(LINE))
                    .child(text)
                    .when_some(l.marker.clone(), |d, m| {
                        d.child(
                            div()
                                .absolute()
                                .left(px(-INDENT + 2.))
                                .top_0()
                                .font_family(theme::SERIF)
                                .text_color(glass::t3())
                                .child(m),
                        )
                    }),
            );
        }
        col.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mask_holds_then_fades_to_nothing() {
        assert_eq!(mask(0.1), 1.);
        assert_eq!(mask(FADE_FROM), 1.);
        let mid = mask((FADE_FROM + FADE_TO) / 2.);
        assert!((mid - 0.5).abs() < 0.01, "{mid}");
        assert_eq!(mask(FADE_TO), 0.);
        assert_eq!(mask(1.2), 0.);
    }

    #[test]
    fn runs_are_cut_to_a_line() {
        let r = |len| TextRun { len, font: font("x"), color: gpui::black(), background_color: None, underline: None, strikethrough: None };
        let cut = slice_runs(&[r(5), r(10), r(5)], 3..12);
        assert_eq!(cut.iter().map(|r| r.len).collect::<Vec<_>>(), vec![2, 7]);
        assert!(slice_runs(&[r(5)], 5..5).is_empty());
    }

    #[test]
    fn a_list_marks_its_items_and_a_quote_is_muted() {
        let mut out = Vec::new();
        flatten(&parse("All merged:\n\n- one\n- two\n\n> said before"), 0., false, &mut out);
        let marks: Vec<_> = out.iter().map(|p| p.marker.clone()).collect();
        assert_eq!(marks, vec![None, Some("\u{2022}".into()), Some("\u{2022}".into()), None]);
        assert_eq!(out[1].indent, INDENT);
        assert!(out[3].muted);
    }
}
