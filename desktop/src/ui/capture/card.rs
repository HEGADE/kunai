// The card by the pointer: who the picture is going to, that the mic is
// listening (a recording dot, a clay waveform from the real level, a timer),
// the words as they arrive (settled ones in ink, the still-changing tail
// quieter, as the composer shows them), and how to finish.
//
// Where it goes is a pure rule (`place`): beside the pointer, kept on the
// screen, and never over the middle of what is selected, which is the thing
// the person is pointing at.

use crate::theme;
use crate::ui::composer::voice::{CLAY, INTERIM};
use gpui::{AnyElement, BoxShadow, FontWeight, SharedString, div, point, prelude::*, px, rgb, rgba};
use kunai_capture::Rect;

pub const WIDTH: f32 = 320.;
/// Room left between the card and the screen's edge.
const MARGIN: f32 = 14.;
/// How far from the pointer the card sits, so the pointer never hides it.
const OFFSET: f32 = 22.;
/// The waveform's bars, newest on the right.
pub const BARS: usize = 14;
/// The most of what was said the card shows: the end, which is what is
/// being said now.
const KEEP_CHARS: usize = 150;

/// What the card shows, from whoever drives the hold.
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

/// The card's height for `view`, measured off screenshots: placement needs
/// it before the card is drawn. Generous rather than tight, since an
/// estimate that comes up short is a card over the thing being pointed at.
pub fn height(view: &CardView) -> f32 {
    let lines = if !view.has_key || view.error.is_some() {
        2
    } else {
        // About 36 characters to a line at the card's size.
        let words = view.finals.chars().count() + view.interim.chars().count() + 1;
        words.min(KEEP_CHARS + 1).div_ceil(34).clamp(1, 5)
    };
    // Two lines, always: what releasing does, then what a click does. One
    // sentence of both fitted a Mac's short key names and wrapped at a random
    // word with "Alt+Shift+Space", leaving "to send" alone on a line.
    let foot = 2;
    83. + 21. * lines as f32 + 24. * foot as f32
}

/// Where the card's top-left goes: below and right of the pointer if that
/// fits, else the other corners around it, else beside the selection's
/// centre, each pulled onto the screen. The
/// first that leaves the selection's centre uncovered wins; if every one
/// covers it, the one whose nearest edge is farthest from the centre.
pub fn place(pointer: (f32, f32), card: (f32, f32), selection: Rect, screen: Rect) -> (f32, f32) {
    let (px_, py_) = pointer;
    let (w, h) = card;
    let centre = (selection.x + selection.w / 2., selection.y + selection.h / 2.);
    let clamp = |x: f32, y: f32| {
        let x = x.min(screen.x + screen.w - w - MARGIN).max(screen.x + MARGIN);
        let y = y.min(screen.y + screen.h - h - MARGIN).max(screen.y + MARGIN);
        (x, y)
    };
    let candidates = [
        clamp(px_ + OFFSET, py_ + OFFSET),
        clamp(px_ - OFFSET - w, py_ + OFFSET),
        clamp(px_ + OFFSET, py_ - OFFSET - h),
        clamp(px_ - OFFSET - w, py_ - OFFSET - h),
        // Pinned in a corner of the screen, every corner can still cover a
        // centre that is near the pointer: then step aside of the centre
        // itself, keeping the pointer's other coordinate.
        clamp(centre.0 - OFFSET - w, py_ + OFFSET),
        clamp(centre.0 + OFFSET, py_ + OFFSET),
        clamp(px_ + OFFSET, centre.1 - OFFSET - h),
        clamp(px_ + OFFSET, centre.1 + OFFSET),
    ];
    let covers = |(x, y): (f32, f32)| Rect { x, y, w, h }.contains(centre.0, centre.1);
    if let Some(c) = candidates.iter().copied().find(|c| !covers(*c)) {
        return c;
    }
    // Every corner covers it (a tiny selection under a huge card, say): the
    // one that leaves the centre nearest an edge, so most of it shows.
    let room = |(x, y): (f32, f32)| {
        let d = [centre.0 - x, x + w - centre.0, centre.1 - y, y + h - centre.1];
        -d.into_iter().fold(f32::INFINITY, f32::min)
    };
    candidates.into_iter().max_by(|a, b| room(*a).total_cmp(&room(*b))).unwrap_or(candidates[0])
}

/// The end of what was said, so a long sentence shows its newest words.
fn tail(finals: &str, interim: &str) -> (String, String) {
    let total = finals.chars().count() + interim.chars().count();
    if total <= KEEP_CHARS {
        return (finals.to_string(), interim.to_string());
    }
    let drop = total - KEEP_CHARS;
    let n = finals.chars().count();
    if drop >= n {
        let i: String = interim.chars().skip(drop - n).collect();
        return (String::new(), format!("\u{2026}{}", i.trim_start()));
    }
    let f: String = finals.chars().skip(drop).collect();
    (format!("\u{2026}{}", f.trim_start()), interim.to_string())
}

fn keycap(text: &str) -> impl IntoElement {
    div()
        .flex_none()
        .px(px(6.))
        .py(px(1.))
        .rounded(px(5.))
        .bg(rgb(0xf0ece5))
        .font_family(theme::MONO)
        .text_size(px(11.5))
        .text_color(theme::calm().text2)
        .child(SharedString::from(text.to_string()))
}

/// The card itself, `view` at the top-left `at`.
pub fn render(view: &CardView, at: (f32, f32)) -> AnyElement {
    let t = theme::calm();
    let listening = view.has_key && view.error.is_none();
    let dot = div()
        .size(px(14.))
        .rounded_full()
        .bg(rgba(if listening { 0xe5484d33 } else { 0x77736b26 }))
        .flex()
        .items_center()
        .justify_center()
        .child(div().size(px(8.)).rounded_full().bg(if listening { rgb(0xe5484d) } else { t.text3 }));
    let mut bars = div().flex().items_center().gap(px(3.)).h(px(18.));
    for l in view.levels {
        // Loud speech fills the bar; a pause still shows as a dot.
        let h = 3. + 13. * l.clamp(0., 1.).powf(1.4);
        bars = bars.child(div().w(px(3.)).h(px(h.round())).rounded(px(2.)).bg(rgb(CLAY)));
    }
    let what: AnyElement = if listening {
        bars.into_any_element()
    } else {
        div().text_size(px(12.)).text_color(t.text3).child("Picture only").into_any_element()
    };
    let head = div()
        .flex()
        .items_center()
        .gap(px(10.))
        .child(dot)
        .child(div().flex_1().min_w_0().child(what))
        .child(
            div()
                .font_family(theme::MONO)
                .text_size(px(12.))
                .text_color(t.text3)
                .child(SharedString::from(format!("{}:{:02}", view.secs / 60, view.secs % 60))),
        );
    let words: AnyElement = if let Some(e) = &view.error {
        div().text_size(px(13.)).line_height(px(19.)).text_color(t.del).child(SharedString::from(e.clone())).into_any_element()
    } else if !view.has_key {
        div()
            .text_size(px(13.))
            .line_height(px(19.))
            .text_color(t.text2)
            .child("Talking needs a voice key in Settings. Letting go still sends the picture.")
            .into_any_element()
    } else if view.finals.trim().is_empty() && view.interim.trim().is_empty() {
        div().text_size(px(15.)).line_height(px(21.)).text_color(rgb(INTERIM)).child("Say what you want\u{2026}").into_any_element()
    } else {
        let (f, i) = tail(view.finals.trim(), view.interim.trim());
        let gap = if !f.is_empty() && !i.is_empty() { " " } else { "" };
        // One flowing paragraph: the settled words, then the tail, quieter.
        let text = format!("{f}{gap}{i}");
        let split = f.len() + gap.len();
        let runs = vec![
            gpui::TextRun { len: split, font: gpui::font(theme::SANS), color: t.text.into(), background_color: None, underline: None, strikethrough: None },
            gpui::TextRun { len: text.len() - split, font: gpui::font(theme::SANS), color: rgb(INTERIM).into(), background_color: None, underline: None, strikethrough: None },
        ];
        let runs: Vec<_> = runs.into_iter().filter(|r| r.len > 0).collect();
        div()
            .text_size(px(15.))
            .line_height(px(21.))
            .child(gpui::StyledText::new(SharedString::from(text)).with_runs(runs))
            .into_any_element()
    };
    let to = div()
        .text_size(px(12.))
        .text_color(t.text3)
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .child(SharedString::from(view.to.clone()));
    let release = div()
        .flex()
        .items_center()
        .gap(px(5.))
        .whitespace_nowrap()
        .child("Release")
        .child(keycap(&view.key))
        .child("to send");
    let click = if view.locked { "Captured: move freely, the selection stays" } else { "Click to keep this selection" };
    let foot = div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .text_size(px(12.))
        .text_color(t.text3)
        .child(release)
        .child(div().whitespace_nowrap().child(click));
    div()
        .absolute()
        .left(px(at.0))
        .top(px(at.1))
        .w(px(WIDTH))
        .px(px(14.))
        .pt(px(12.))
        .pb(px(12.))
        .rounded(px(14.))
        .bg(rgb(0xfdfbf7))
        .border_1()
        .border_color(rgba(0x1f1e1c14))
        .shadow(vec![
            BoxShadow { color: rgba(0x0000002e).into(), offset: point(px(0.), px(10.)), blur_radius: px(30.), spread_radius: px(0.), inset: false },
            BoxShadow { color: rgba(0x0000001f).into(), offset: point(px(0.), px(1.)), blur_radius: px(3.), spread_radius: px(0.), inset: false },
        ])
        .flex()
        .flex_col()
        .gap(px(9.))
        .font_family(theme::SANS)
        .child(head)
        .child(words)
        .child(div().flex().flex_col().gap(px(4.)).child(to).child(foot))
        .font_weight(FontWeight::NORMAL)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect { x: 0., y: 0., w: 1280., h: 800. };
    const CARD: (f32, f32) = (300., 150.);

    fn covers(at: (f32, f32), sel: Rect) -> bool {
        Rect { x: at.0, y: at.1, w: CARD.0, h: CARD.1 }.contains(sel.x + sel.w / 2., sel.y + sel.h / 2.)
    }

    fn on_screen(at: (f32, f32)) -> bool {
        at.0 >= 0. && at.1 >= 0. && at.0 + CARD.0 <= SCREEN.w && at.1 + CARD.1 <= SCREEN.h
    }

    #[test]
    fn the_card_sits_below_right_of_the_pointer_when_it_can() {
        let sel = Rect { x: 0., y: 0., w: 400., h: 300. };
        assert_eq!(place((500., 300.), CARD, sel, SCREEN), (522., 322.));
    }

    #[test]
    fn the_card_never_covers_the_middle_of_the_selection() {
        // The pointer right at the middle of a window: below-right is clear.
        let sel = Rect { x: 100., y: 100., w: 600., h: 400. };
        let at = place((400., 300.), CARD, sel, SCREEN);
        assert!(!covers(at, sel) && on_screen(at));
        // Just above and left of the centre: below-right would cover it.
        let at = place((390., 290.), CARD, sel, SCREEN);
        assert!(!covers(at, sel), "{at:?}");
        assert!(on_screen(at));
    }

    #[test]
    fn the_card_stays_on_screen_at_every_edge() {
        let sel = Rect { x: 900., y: 600., w: 380., h: 200. };
        for p in [(1275., 795.), (2., 2.), (1275., 2.), (2., 795.), (640., 400.)] {
            let at = place(p, CARD, sel, SCREEN);
            assert!(on_screen(at), "{p:?} -> {at:?}");
            assert!(!covers(at, sel), "{p:?} -> {at:?}");
        }
    }

    #[test]
    fn the_whole_screen_selected_still_leaves_its_middle_clear() {
        let at = place((640., 400.), CARD, SCREEN, SCREEN);
        assert!(!covers(at, SCREEN));
    }

    #[test]
    fn a_long_sentence_shows_its_end() {
        let finals = "word ".repeat(60);
        let (f, i) = tail(finals.trim(), "and now this");
        assert!(f.starts_with('\u{2026}'));
        assert_eq!(i, "and now this");
        assert!(f.chars().count() + i.chars().count() <= KEEP_CHARS + 1);
    }
}
