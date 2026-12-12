// The battery, drawn: the instrument at the top of the Power page, and the
// small battery a machine row carries while it runs on one. The rules (how
// many cells are full, which colour) are api/battery.rs's; this file only
// draws them.
//
// The instrument is the page's one bold element and is built to tell the
// truth rather than to decorate: 50 cells of 2% each, the alert thresholds
// marked ON it (a tick under the cell that holds each, and that cell a shade
// darker while empty), a charge limit drawn as the capacity it will not
// charge into (dashes), and colour that follows the battery's state and
// nothing else. Under it, the plate: the health numbers as labelled cells.

use super::look::{self, Look, look};
use super::rows::{Dot, dot, ico};
use crate::api::battery::{self, Cell, Glyph, Mood};
use crate::api::wire::{Power, PowerSettings};
use crate::ui::motion;
use gpui::{Animation, AnimationExt, AnyElement, Div, ElementId, FontWeight, Rgba, SharedString, div, prelude::*, px};

/// The icon of the state block's first line.
pub enum StateIcon {
    Line(&'static str),
    /// Offline: a hollow ring, as the tree draws an unreachable machine.
    Ring,
}

/// What sits beside the number: what the battery is doing, and what that means.
pub struct StateBlock {
    pub icon: StateIcon,
    pub title: String,
    /// The second line, and whether it is the quiet kind ("Working out time left").
    pub detail: Option<(String, bool)>,
    /// The third line, in warn ink ("Below your 20% alert").
    pub warn: Option<String>,
}

/// One cell of the plate.
pub struct PlateCell {
    pub label: &'static str,
    pub value: String,
    pub dot: Option<Dot>,
    /// A charge limit kunai only reads: a small lock says so.
    pub lock: bool,
    /// "Not connected": the quiet weight.
    pub quiet: bool,
}

const CASE_H: f32 = 36.;
const CASE_BORDER: f32 = 1.5;
const CASE_PAD: f32 = 4.;
const NUB_ROOM: f32 = 6.;
const GAP: f32 = 3.;

fn tnum() -> gpui::FontFeatures {
    gpui::FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)]))
}

/// The colour the full cells and the number take.
fn ink(mood: Mood, l: &Look) -> (Rgba, Rgba) {
    match mood {
        Mood::Fine => (l.cell_full, l.text),
        Mood::Low => (l.warn, l.warn),
        Mood::Critical => (l.danger, l.danger),
        Mood::Gone => (l.text3, l.text3),
    }
}

/// The whole instrument, as one group. `key` scopes its animations, so they
/// play again when the page opens on another machine.
#[allow(clippy::too_many_arguments)]
pub fn instrument(key: &str, p: &Power, s: &PowerSettings, offline: bool, state: StateBlock, plate: Vec<PlateCell>, reduced: bool) -> Div {
    let l = look();
    let mood = battery::mood(p, s, offline);
    let (full_ink, number_ink) = ink(mood, &l);

    let big = div()
        .flex()
        .items_baseline()
        .font_weight(FontWeight::SEMIBOLD)
        .font_features(tnum())
        .child(div().text_size(px(48.)).line_height(px(48.)).text_color(number_ink).child(p.level.to_string()))
        .child(div().ml(px(3.)).text_size(px(22.)).line_height(px(22.)).text_color(l.text3).child("%"));
    let icon = match state.icon {
        StateIcon::Line(name) => ico(name, 16., l.icon).into_any_element(),
        StateIcon::Ring => div()
            .size(px(16.))
            .flex()
            .items_center()
            .justify_center()
            .child(div().size(px(7.)).rounded_full().border(px(1.2)).border_color(l.text3))
            .into_any_element(),
    };
    let line = |text: String, color: Rgba, top: f32| div().mt(px(top)).pl(px(24.)).text_size(px(13.)).line_height(px(17.)).text_color(color).child(text);
    let block = div()
        .ml_auto()
        .w(px(look::COL_W))
        .flex_none()
        .pt(px(4.))
        .flex()
        .flex_col()
        .child(div().flex().items_center().gap(px(8.)).font_weight(FontWeight::MEDIUM).text_size(px(look::TEXT)).text_color(l.text).child(icon).child(state.title))
        .children(state.detail.map(|(t, quiet)| line(t, if quiet { l.text3 } else { l.text2 }, 4.)))
        .children(state.warn.map(|t| line(t, l.warn_ink, 2.)));
    let readout = div().flex().items_start().child(big).child(block);

    // The case and its cells.
    let cells = battery::cells(p, s);
    let mut row = div().size_full().flex().gap(px(GAP));
    for (i, c) in cells.iter().enumerate() {
        let k = i as i64 + 1;
        let cell = div().flex_1().h_full().rounded(px(2.));
        let id = ElementId::Name(SharedString::from(format!("pw-cell-{key}-{k}")));
        let el: AnyElement = match c {
            Cell::Full => {
                let cell = cell.bg(full_ink);
                if reduced {
                    cell.into_any_element()
                } else {
                    // Left to right on arrival: each cell fades in a stagger
                    // after the one before it.
                    let delay = motion::battery::STAGGER.as_secs_f32() * (k - 1) as f32;
                    let each = motion::battery::CELL.as_secs_f32();
                    let total = delay + each;
                    cell.with_animation(id, Animation::new(std::time::Duration::from_secs_f32(total)), move |d, t| {
                        let local = ((t * total - delay) / each).clamp(0., 1.);
                        d.opacity(motion::ease_out(local))
                    })
                    .into_any_element()
                }
            }
            Cell::Next => {
                let cell = cell.bg(l.cell_full);
                if reduced {
                    cell.opacity(0.35).into_any_element()
                } else {
                    cell.with_animation(id, Animation::new(motion::battery::BREATHE).repeat(), |d, t| {
                        let v = 0.5 - 0.5 * (std::f32::consts::TAU * t).cos();
                        d.opacity(0.14 + 0.41 * v)
                    })
                    .into_any_element()
                }
            }
            Cell::Held => cell
                .flex()
                .items_center()
                .child(div().w_full().h(px(3.)).rounded(px(1.5)).bg(l.off))
                .into_any_element(),
            Cell::Mark => cell.bg(l.off).into_any_element(),
            Cell::Empty => cell.bg(l.cell_empty).into_any_element(),
        };
        row = row.child(el);
    }
    let case = div()
        .size_full()
        .rounded(px(9.))
        .border(px(CASE_BORDER))
        .border_color(l.off)
        .when(offline, |d| d.border_dashed())
        .p(px(CASE_PAD))
        .child(row);
    let nub = div().absolute().right(px(-NUB_ROOM)).top(px(10.5)).w(px(3.)).h(px(12.)).rounded_tr(px(3.)).rounded_br(px(3.)).bg(l.off);
    let case = div().relative().mt(px(22.)).mr(px(NUB_ROOM)).h(px(CASE_H)).child(case).child(nub);

    // The scale: the same 50 columns as the cells, so a tick sits on the
    // centre of the cell that holds its value without any arithmetic.
    let mut ticks: Vec<(i64, &'static str, i64)> = vec![(battery::cell_of(s.critical_at), "Critical", s.critical_at), (battery::cell_of(s.low_at), "Low", s.low_at)];
    if p.limit > 0 {
        ticks.push((battery::cell_of(p.limit), "Charge limit", p.limit));
    }
    let mut scale = div().h(px(34.)).mr(px(NUB_ROOM)).px(px(CASE_BORDER + CASE_PAD)).flex().gap(px(GAP));
    for k in 1..=battery::CELLS {
        let mut col = div().flex_1().relative();
        if let Some((_, word, value)) = ticks.iter().find(|t| t.0 == k) {
            let tick = div()
                .absolute()
                .top_0()
                .left(gpui::relative(0.5))
                .flex()
                .flex_col()
                .items_start()
                .whitespace_nowrap()
                .child(div().mt(px(3.)).mb(px(4.)).w(px(1.)).h(px(6.)).bg(l.text3))
                .child(
                    div()
                        .ml(px(-1.))
                        .flex()
                        .text_size(px(11.5))
                        .line_height(px(14.))
                        .text_color(l.text3)
                        .child(format!("{word}\u{a0}"))
                        .child(div().font_weight(FontWeight::MEDIUM).text_color(l.text2).font_features(tnum()).child(format!("{value}%"))),
                );
            col = col.child(tick);
        }
        scale = scale.child(col);
    }

    let meter = div().pt(px(20.)).px(px(look::INSET)).flex().flex_col().child(readout).child(case).child(scale);

    let mut plate_row = div().mt(px(4.)).border_t_1().border_color(l.hairline).flex();
    for (i, c) in plate.into_iter().enumerate() {
        let value = div()
            .mt(px(4.))
            .flex()
            .items_center()
            .gap(px(6.))
            .whitespace_nowrap()
            .text_size(px(look::TEXT))
            .line_height(px(17.))
            .font_weight(if c.quiet { FontWeight::NORMAL } else { FontWeight::MEDIUM })
            .text_color(if c.quiet { l.text3 } else { l.text })
            .children(c.dot.map(dot))
            .child(c.value)
            .when(c.lock, |d| d.child(ico("line-lock", 12., l.text3)));
        plate_row = plate_row.child(
            div()
                .flex_1()
                .min_w_0()
                .pt(px(12.))
                .pb(px(13.))
                .px(px(look::INSET))
                .when(i > 0, |d| d.border_l_1().border_color(l.hairline))
                .child(div().text_size(px(12.)).line_height(px(15.)).text_color(l.text3).child(c.label))
                .child(value),
        );
    }
    super::rows::group().child(meter).child(plate_row)
}

/// The small battery itself: 17 x 10, a 1.2 outline at three quarters, its
/// nub, and the fill inset by 2.2 in the level's share of 12.6.
pub fn small_battery(level: i64, ink: Rgba) -> Div {
    let line = Rgba { a: ink.a * 0.75, ..ink };
    let w = (12.6 * level.clamp(0, 100) as f32 / 100.).max(1.2);
    div()
        .relative()
        .flex_none()
        .w(px(19.))
        .h(px(10.))
        .child(div().absolute().left_0().top_0().w(px(17.)).h(px(10.)).rounded(px(3.)).border(px(1.2)).border_color(line))
        .child(div().absolute().right_0().top(px(3.)).w(px(1.6)).h(px(4.)).rounded_tr(px(1.)).rounded_br(px(1.)).bg(line))
        .child(div().absolute().left(px(2.2)).top(px(2.2)).w(px(w)).h(px(5.6)).rounded(px(1.)).bg(ink))
}

/// A Settings tree heading's glyph: the battery and "18%" (or the time it was
/// last heard from), in mono, text3, or warn ink at or below the low alert.
pub fn tree_glyph(g: &Glyph, size: f32) -> Div {
    let l = look();
    let ink = if g.warn { l.warn_ink } else { l.text3 };
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(px(size))
        .font_weight(FontWeight::NORMAL)
        .font_family(crate::theme::MONO)
        .text_color(ink)
        .child(small_battery(g.level, ink))
        .child(g.text.clone())
}
