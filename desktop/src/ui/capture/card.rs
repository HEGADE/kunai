// What the overlay says while the key is held, at the bottom centre of the
// display, out of the way of whatever is being pointed at:
//
//   the subtitle  the words as they arrive (settled ones in ink, the
//                 still-changing tail quieter, as the composer shows them),
//                 at most two lines, the oldest words dropping off the front
//   the pill      a recording dot (a check once a click holds the
//                 selection), the clay waveform from the real level, the
//                 timer, and who the picture is going to
//
// How to finish (the key, Escape) rides in the hint chip by the selection's
// name tag (mod.rs), so the pill stays this clean.
//
// Where both go is a pure rule (`layout`), and so is which words fit
// (`newest_that_fit`, handed a measure), so each is a unit test.

use crate::assets::icon;
use crate::theme;
use crate::ui::composer::voice::{CLAY, INTERIM};
use crate::ui::motion;
use gpui::{
    AnyElement, BoxShadow, Font, FontWeight, SharedString, TextRun, Window, div, point, prelude::*, px, rgb, rgba,
    svg,
};
use kunai_capture::Rect;

/// The waveform's bars, newest on the right.
pub const BARS: usize = 14;
/// The pill's bottom edge, above the bottom of the display.
const PILL_FROM_BOTTOM: f32 = 36.;
/// The subtitle's bottom edge, above the pill's.
const SUB_ABOVE_PILL: f32 = 56.;
/// The subtitle's widest, and the least room kept either side of it.
const SUB_MAX_W: f32 = 560.;
const SIDE: f32 = 24.;
/// The subtitle's padding either side: the words wrap inside it.
const SUB_PAD_X: f32 = 14.;
const SUB_SIZE: f32 = 19.;
const SUB_LINE: f32 = 26.6;
const SUB_LINES: usize = 2;
/// The widest the destination may run before it ellipsizes.
const TO_MAX_W: f32 = 180.;

/// What the overlay shows, from whoever drives the hold.
#[derive(Clone, Debug, Default)]
pub struct CardView {
    /// "To Ring buffer stops copying", or where a new session will start.
    pub to: String,
    /// The capture shortcut as the system spells it.
    pub key: String,
    /// Whether talking can work (a voice key is saved).
    pub has_key: bool,
    /// Settled words, then the still-changing tail.
    pub finals: String,
    pub interim: String,
    pub levels: [f32; BARS],
    pub secs: u64,
    /// Listening failed: one short sentence. The picture still goes.
    pub error: Option<String>,
    /// The selection is held by a click.
    pub locked: bool,
}

/// Where the two pieces go on `screen`, in the overlay's coordinates
/// (the overlay covers the screen exactly).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    /// The horizontal centre both are hung from.
    pub centre_x: f32,
    /// The pill's bottom edge.
    pub pill_bottom: f32,
    /// The subtitle's bottom edge; it grows upwards from here.
    pub sub_bottom: f32,
    /// The subtitle's widest, border included.
    pub sub_max_w: f32,
}

pub fn layout(screen: Rect) -> Layout {
    let pill_bottom = screen.y + screen.h - PILL_FROM_BOTTOM;
    Layout {
        centre_x: screen.x + screen.w / 2.,
        pill_bottom,
        sub_bottom: pill_bottom - SUB_ABOVE_PILL,
        sub_max_w: SUB_MAX_W.min(screen.w - 2. * SIDE).max(0.),
    }
}

/// How many words to drop from the front so what is left fits: the fewest
/// for which `fits` holds of the remainder (with a leading ellipsis once any
/// are dropped). The newest word always stays, even alone and too long.
pub fn newest_that_fit(words: &[&str], fits: impl Fn(&str) -> bool) -> usize {
    let text = |from: usize| {
        let rest = words[from..].join(" ");
        if from == 0 { rest } else { format!("\u{2026}{rest}") }
    };
    if words.len() <= 1 || fits(&text(0)) {
        return 0;
    }
    // Fewer words never take more lines, so the answer is a boundary.
    let (mut lo, mut hi) = (1, words.len() - 1);
    while lo < hi {
        let mid = (lo + hi) / 2;
        if fits(&text(mid)) { hi = mid } else { lo = mid + 1 }
    }
    lo
}

/// The soft shadow the composer floats on, as the design spells it.
fn soft_shadow() -> Vec<BoxShadow> {
    vec![
        BoxShadow { color: rgba(0x29251e1a).into(), offset: point(px(0.), px(4.)), blur_radius: px(14.), spread_radius: px(0.), inset: false },
        BoxShadow { color: rgba(0x29251e0f).into(), offset: point(px(0.), px(1.)), blur_radius: px(2.), spread_radius: px(0.), inset: false },
    ]
}

fn medium() -> Font {
    Font { weight: FontWeight::MEDIUM, ..gpui::font(theme::SANS) }
}

fn run(len: usize, color: gpui::Rgba) -> TextRun {
    TextRun { len, font: medium(), color: color.into(), background_color: None, underline: None, strikethrough: None }
}

/// The words as they will be drawn: settled, then the tail, the oldest
/// dropped until two lines at `width` hold them. Returns the text and where
/// the quieter tail starts.
fn fitted(finals: &str, interim: &str, width: f32, window: &Window) -> (String, usize) {
    let words: Vec<&str> = finals.split_whitespace().chain(interim.split_whitespace()).collect();
    let settled = finals.split_whitespace().count();
    let fits = |s: &str| {
        let runs = [run(s.len(), theme::calm().text)];
        match window.text_system().shape_text(SharedString::from(s.to_string()), px(SUB_SIZE), &runs, Some(px(width)), None) {
            Ok(lines) => lines.iter().map(|l| l.wrap_boundaries().len() + 1).sum::<usize>() <= SUB_LINES,
            Err(_) => s.chars().count() <= 80,
        }
    };
    let drop = newest_that_fit(&words, fits);
    let mut text = if drop > 0 { "\u{2026}".to_string() } else { String::new() };
    let mut split = None;
    for (i, w) in words.iter().enumerate().skip(drop) {
        if i > drop {
            text.push(' ');
        }
        if i == settled {
            split = Some(text.len());
        }
        text.push_str(w);
    }
    let split = split.unwrap_or(text.len());
    (text, split)
}

/// The subtitle, or None while there is nothing to say yet.
fn subtitle(view: &CardView, width: f32, window: &Window) -> Option<AnyElement> {
    let t = theme::calm();
    let note = |text: String, color: gpui::Rgba| {
        div().text_size(px(15.)).line_height(px(21.)).font_weight(FontWeight::MEDIUM).text_color(color).child(SharedString::from(text))
    };
    let inner: AnyElement = if let Some(e) = &view.error {
        note(e.clone(), t.del).into_any_element()
    } else if !view.has_key {
        note("Picture only. Talking needs a voice key in Settings.".into(), t.text3).into_any_element()
    } else if view.finals.trim().is_empty() && view.interim.trim().is_empty() {
        return None;
    } else {
        let (text, split) = fitted(view.finals.trim(), view.interim.trim(), width - 2. * SUB_PAD_X - 2., window);
        let runs: Vec<_> = [run(split, t.text), run(text.len() - split, rgb(INTERIM))].into_iter().filter(|r| r.len > 0).collect();
        div()
            .text_size(px(SUB_SIZE))
            .line_height(px(SUB_LINE))
            .child(gpui::StyledText::new(SharedString::from(text)).with_runs(runs))
            .into_any_element()
    };
    let boxed = div()
        .max_w(px(width))
        .px(px(SUB_PAD_X))
        .py(px(7.))
        .rounded(px(12.))
        .bg(t.box_bg)
        .border_1()
        .border_color(t.line)
        .shadow(soft_shadow())
        .text_center()
        .font_family(theme::SANS)
        .child(inner);
    // Fades in once, when the first words arrive; after that only the text
    // changes, so nothing moves per word.
    Some(motion::appear("capture-subtitle", boxed, 0., motion::QUICK).into_any_element())
}

fn pill(view: &CardView) -> gpui::Div {
    let t = theme::calm();
    let listening = view.has_key && view.error.is_none();
    let ink = if listening { t.del } else { t.text3 };
    let ring = if listening { rgba(0xb3452f24) } else { rgba(0x77736b1f) };
    // A click holds the selection: the dot becomes a check, the one quiet
    // change that says "kept" without another word in the pill.
    let mark = if view.locked {
        svg().path(icon("check")).size(px(11.)).text_color(ink).into_any_element()
    } else {
        div().size(px(8.)).rounded_full().bg(ink).into_any_element()
    };
    let dot = div().flex_none().size(px(16.)).rounded_full().bg(ring).flex().items_center().justify_center().child(mark);
    let mut row = div().flex().items_center().gap(px(12.)).child(dot);
    if listening {
        let mut bars = div().flex_none().flex().items_center().gap(px(2.)).h(px(16.));
        for l in view.levels {
            // Loud speech fills the bar; a pause still shows as a dot.
            let h = 3. + 10. * l.clamp(0., 1.).powf(1.4);
            bars = bars.child(div().w(px(3.)).h(px(h.round())).rounded(px(2.)).bg(rgb(CLAY)));
        }
        row = row.child(bars);
    }
    row.child(
        div()
            .flex_none()
            .font_family(theme::MONO)
            .text_size(px(12.))
            .text_color(t.text3)
            .child(SharedString::from(format!("{}:{:02}", view.secs / 60, view.secs % 60))),
    )
    .child(div().flex_none().w(px(1.)).h(px(16.)).bg(t.line))
    .child(
        div()
            .max_w(px(TO_MAX_W))
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(t.text2)
            .child(SharedString::from(view.to.clone())),
    )
    .h(px(36.))
    .px(px(16.))
    .rounded_full()
    .bg(t.canvas)
    .border_1()
    .border_color(t.line)
    .shadow(soft_shadow())
    .font_family(theme::SANS)
}

/// Both pieces over `screen`, each in a full-width band so it centres.
pub fn render(view: &CardView, screen: Rect, window: &Window) -> AnyElement {
    let at = layout(screen);
    let band = |bottom: f32| {
        div().absolute().left(px(screen.x)).w(px(screen.w)).bottom(px(screen.y + screen.h - bottom)).flex().justify_center()
    };
    let mut root = div().absolute().size_full();
    if let Some(sub) = subtitle(view, at.sub_max_w, window) {
        root = root.child(band(at.sub_bottom).child(sub));
    }
    // Rises a little and fades in as the hold starts.
    root.child(band(at.pill_bottom).child(motion::appear("capture-pill", pill(view), motion::travel::SLIDE, motion::SETTLE)))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pill_and_subtitle_hang_from_the_bottom_centre() {
        let l = layout(Rect { x: 0., y: 0., w: 1280., h: 820. });
        assert_eq!(l, Layout { centre_x: 640., pill_bottom: 784., sub_bottom: 728., sub_max_w: 560. });
        // A narrow display: the subtitle keeps room either side rather than
        // touching the edges.
        let l = layout(Rect { x: 0., y: 0., w: 400., h: 600. });
        assert_eq!(l, Layout { centre_x: 200., pill_bottom: 564., sub_bottom: 508., sub_max_w: 352. });
    }

    /// Stands in for two lines at the subtitle's size: about 50 characters
    /// to a line, breaking between words.
    fn two_lines(s: &str) -> bool {
        let mut lines = 1;
        let mut col = 0;
        for w in s.split(' ') {
            let n = w.chars().count();
            if col > 0 && col + 1 + n > 50 {
                lines += 1;
                col = n;
            } else {
                col += if col > 0 { 1 + n } else { n };
            }
        }
        lines <= 2
    }

    #[test]
    fn a_short_sentence_is_shown_whole() {
        let words: Vec<&str> = "why does this panic".split(' ').collect();
        assert_eq!(newest_that_fit(&words, two_lines), 0);
    }

    #[test]
    fn a_long_sentence_drops_its_oldest_words_and_keeps_the_newest() {
        let said = "so the gate opens the funnel first and then it listens but when the tailnet is not up yet the dial is refused and the whole thing panics instead of retrying which is what I want it to do here";
        let words: Vec<&str> = said.split(' ').collect();
        let drop = newest_that_fit(&words, two_lines);
        assert!(drop > 0);
        let shown = format!("\u{2026}{}", words[drop..].join(" "));
        assert!(two_lines(&shown), "{shown}");
        assert!(shown.ends_with("want it to do here"));
        // One word more would not have fitted: nothing is dropped needlessly.
        assert!(!two_lines(&format!("\u{2026}{}", words[drop - 1..].join(" "))));
    }

    #[test]
    fn one_word_too_long_to_fit_still_shows() {
        // A measure no amount of dropping can satisfy: the newest stays.
        let short = |s: &str| s.chars().count() <= 100;
        let long = "x".repeat(200);
        assert_eq!(newest_that_fit(&[long.as_str()], short), 0);
        assert_eq!(newest_that_fit(&["a", "b", long.as_str()], short), 2);
    }
}
