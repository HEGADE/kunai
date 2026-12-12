// Draws a chart into a GPUI canvas: gridlines, marks, axis labels, the hover
// layer and its tooltip. Everything inside the plot is painted rather than
// laid out, because labels have to be MEASURED to be thinned (a label that
// would collide is left out rather than overlapped), and only a painter knows
// the real width of the text it is about to draw.
//
// Colour comes only from the theme and the chart palette: series colours on
// marks, text tokens on every word (text never wears a series colour), the
// canvas colour for the gaps and rings that separate touching marks.

use super::layout::{self, DOT_R, GAP, Hits, Layout, Mark, Plot, Round};
use super::palette;
use super::scale::format_value;
use super::spec::{Data, Kind, Spec, XType, categorical};
use crate::theme::{self, Theme};
use gpui::{
    App, Bounds, Corners, DispatchPhase, FontWeight, Hitbox, HitboxBehavior, MouseMoveEvent, PathBuilder, Pixels, Point, Rgba,
    ShapedLine, SharedString, TextAlign, TextRun, Window, canvas, fill, point, px, quad, size,
};
use std::rc::Rc;
use std::sync::Arc;

/// Called with the hover slot under the pointer, or None once it leaves.
pub type OnHover = Rc<dyn Fn(Option<usize>, &mut Window, &mut App)>;

const TICK: f32 = 10.5;
const X_LABELS: f32 = 22.;

fn text(window: &Window, s: &str, size: f32, color: Rgba, mono: bool, weight: FontWeight) -> ShapedLine {
    let mut f = gpui::font(if mono { theme::MONO } else { theme::SANS });
    f.weight = weight;
    let run = TextRun { len: s.len(), font: f, color: color.into(), background_color: None, underline: None, strikethrough: None };
    window.text_system().shape_line(SharedString::from(s.to_string()), px(size), &[run], None)
}

fn draw(line: &ShapedLine, at: Point<Pixels>, lh: f32, window: &mut Window, cx: &mut App) {
    let _ = line.paint(at, px(lh), TextAlign::Left, None, window, cx);
}

fn p(x: f32, y: f32) -> Point<Pixels> {
    point(px(x), px(y))
}

fn short(s: &str, n: usize) -> String {
    if s.chars().count() <= n { s.to_string() } else { format!("{}\u{2026}", s.chars().take(n - 1).collect::<String>()) }
}

/// The chart's canvas. `hover` is the slot the view last reported.
pub fn chart_canvas(spec: Arc<Spec>, data: Arc<Data>, hover: Option<usize>, on_hover: OnHover) -> gpui::Canvas<Hitbox> {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds, hitbox, window, cx| {
            let t = theme::calm();
            let (ox, oy) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
            let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));

            // y tick labels first: their width sets the gutter.
            let ticks: Vec<ShapedLine> = data.y_ticks.iter().map(|s| text(window, s, TICK, t.text3, true, FontWeight::NORMAL)).collect();
            let gutter = if spec.kind == Kind::Pie { 2. } else { ticks.iter().map(|l| f32::from(l.width())).fold(0., f32::max) + 10. };
            let plot = if spec.kind == Kind::Pie {
                Plot { l: ox + 2., t: oy + 2., r: ox + w - 2., b: oy + h - 2. }
            } else {
                Plot { l: ox + gutter, t: oy + 8., r: ox + w - 10., b: oy + h - X_LABELS }
            };
            let lay = layout::layout(&spec, &data, plot);

            if spec.kind != Kind::Pie {
                paint_grid(&lay, &data, &ticks, ox, &t, window, cx);
            }
            // The hovered band sits behind its bars.
            if let (Some(i), Hits::Bands(b)) = (hover, &lay.hits) {
                if let Some((l, r)) = b.get(i) {
                    window.paint_quad(quad(
                        Bounds::new(p(*l + 2., plot.t - 4.), size(px(r - l - 4.), px(plot.h() + 4.))),
                        Corners::all(px(6.)),
                        t.sunk,
                        px(0.),
                        t.sunk,
                        Default::default(),
                    ));
                }
            }
            for m in &lay.marks {
                paint_mark(m, &spec, hover, &t, window);
            }
            if spec.kind != Kind::Pie {
                paint_x_labels(&spec, &data, &lay, oy + h, &t, window, cx);
            }
            if let Some(i) = hover {
                paint_hover(&spec, &data, &lay, i, &t, window);
                paint_tooltip(&spec, &data, &lay, i, bounds, &t, window, cx);
            }

            let hits = lay.hits.clone();
            window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble {
                    return;
                }
                let slot = if hitbox.is_hovered(window) {
                    hits.at(f32::from(e.position.x), f32::from(e.position.y), &plot)
                } else {
                    None
                };
                if slot != hover {
                    on_hover(slot, window, cx);
                }
            });
        },
    )
}

#[allow(clippy::too_many_arguments)]
fn paint_grid(lay: &Layout, d: &Data, ticks: &[ShapedLine], ox: f32, t: &Theme, window: &mut Window, cx: &mut App) {
    let plot = lay.plot;
    if let Some(y) = &d.y {
        for (tick, line) in y.ticks.iter().zip(ticks) {
            let yy = lay.y_px(d, *tick).round();
            let zero = *tick == 0.;
            window.paint_quad(fill(
                Bounds::new(p(plot.l, yy), size(px(plot.w()), px(1.))),
                if zero { t.line_strong } else { t.rule },
            ));
            let lw = f32::from(line.width());
            draw(line, p(plot.l - 8. - lw, yy - TICK * 0.75), TICK * 1.4, window, cx);
        }
        let _ = ox;
    }
}

fn paint_mark(m: &Mark, spec: &Spec, hover: Option<usize>, t: &Theme, window: &mut Window) {
    match m {
        Mark::Bar { x, w, y0, y1, color, round, .. } => {
            let r = 4f32.min(w / 2.).min(y1 - y0);
            let corners = match round {
                Round::Top => Corners { top_left: px(r), top_right: px(r), bottom_left: px(0.), bottom_right: px(0.) },
                Round::Bottom => Corners { top_left: px(0.), top_right: px(0.), bottom_left: px(r), bottom_right: px(r) },
                Round::None => Corners::all(px(0.)),
            };
            let c = palette::series(*color);
            window.paint_quad(quad(Bounds::new(p(*x, *y0), size(px(*w), px(y1 - y0))), corners, c, px(0.), c, Default::default()));
        }
        Mark::Line { pts, color } => {
            if pts.len() < 2 {
                return;
            }
            let mut path = PathBuilder::stroke(px(2.));
            path.move_to(p(pts[0].0, pts[0].1));
            for (x, y) in &pts[1..] {
                path.line_to(p(*x, *y));
            }
            if let Ok(path) = path.build() {
                window.paint_path(path, palette::series(*color));
            }
        }
        Mark::Fill { top, bottom, color, alpha } => {
            if top.len() < 2 {
                return;
            }
            let mut path = PathBuilder::fill();
            path.move_to(p(top[0].0, top[0].1));
            for (x, y) in &top[1..] {
                path.line_to(p(*x, *y));
            }
            for (x, y) in bottom.iter().rev() {
                path.line_to(p(*x, *y));
            }
            path.close();
            if let Ok(path) = path.build() {
                window.paint_path(path, palette::wash(*color, *alpha));
            }
        }
        Mark::Dot { x, y, color, slot } => {
            let big = spec.kind == Kind::Scatter && hover == Some(*slot);
            let r = if big { DOT_R + 1.5 } else { DOT_R };
            circle(window, *x, *y, r + GAP, t.canvas);
            circle(window, *x, *y, r, palette::series(*color));
        }
        Mark::Wedge { cx, cy, r0, r1, a0, a1, color, slot } => {
            let mut c = palette::series(*color);
            if hover.is_some_and(|h| h != *slot) {
                c.a = 0.45;
            }
            wedge(window, *cx, *cy, *r0, *r1, *a0, *a1, c);
        }
    }
}

fn circle(window: &mut Window, x: f32, y: f32, r: f32, c: Rgba) {
    let mut path = PathBuilder::fill();
    path.move_to(p(x + r, y));
    path.arc_to(p(r, r), px(0.), false, true, p(x - r, y));
    path.arc_to(p(r, r), px(0.), false, true, p(x + r, y));
    path.close();
    if let Ok(path) = path.build() {
        window.paint_path(path, c);
    }
}

/// A donut slice with a 2px gap at both edges, the same width at the inner
/// and outer radius (so the angle it gives up differs between them).
#[allow(clippy::too_many_arguments)]
fn wedge(window: &mut Window, cx: f32, cy: f32, r0: f32, r1: f32, a0: f32, a1: f32, c: Rgba) {
    let full = a1 - a0 >= std::f32::consts::TAU - 1e-3;
    let (g1, g0) = if full { (0., 0.) } else { (GAP / 2. / r1, GAP / 2. / r0) };
    let (o0, o1, i0, i1) = (a0 + g1, a1 - g1, a0 + g0, a1 - g0);
    if o1 <= o0 || i1 <= i0 {
        return;
    }
    let at = |r: f32, a: f32| p(cx + r * a.sin(), cy - r * a.cos());
    if full {
        // A ring: two half-circles out, two back.
        let mut path = PathBuilder::fill();
        path.move_to(at(r1, 0.));
        path.arc_to(p(r1, r1), px(0.), false, true, at(r1, std::f32::consts::PI));
        path.arc_to(p(r1, r1), px(0.), false, true, at(r1, 0.));
        path.line_to(at(r0, 0.));
        path.arc_to(p(r0, r0), px(0.), false, false, at(r0, std::f32::consts::PI));
        path.arc_to(p(r0, r0), px(0.), false, false, at(r0, 0.));
        path.close();
        if let Ok(path) = path.build() {
            window.paint_path(path, c);
        }
        return;
    }
    let mut path = PathBuilder::fill();
    path.move_to(at(r1, o0));
    path.arc_to(p(r1, r1), px(0.), o1 - o0 > std::f32::consts::PI, true, at(r1, o1));
    path.line_to(at(r0, i1));
    path.arc_to(p(r0, r0), px(0.), i1 - i0 > std::f32::consts::PI, false, at(r0, i0));
    path.close();
    if let Ok(path) = path.build() {
        window.paint_path(path, c);
    }
}

fn paint_x_labels(s: &Spec, d: &Data, lay: &Layout, bottom: f32, t: &Theme, window: &mut Window, cx: &mut App) {
    let plot = lay.plot;
    let (xs, labels): (Vec<f32>, Vec<String>) = if categorical(s) {
        d.categories.iter().enumerate().map(|(i, c)| (layout::x_px(s, d, &plot, i as f64), short(c, 18))).unzip()
    } else if s.x_type == XType::Temporal {
        // The points' own strings, as the model wrote them.
        let mut seen: Vec<(f64, String)> = d.points.iter().flatten().map(|p| (p.x, p.label.clone())).collect();
        seen.sort_by(|a, b| a.0.total_cmp(&b.0));
        seen.dedup_by(|a, b| a.0 == b.0);
        seen.into_iter().map(|(x, l)| (layout::x_px(s, d, &plot, x), short(&l, 18))).unzip()
    } else if let Some(sc) = &d.x {
        sc.ticks.iter().zip(&d.x_ticks).map(|(v, l)| (layout::x_px(s, d, &plot, *v), l.clone())).unzip()
    } else {
        return;
    };
    let shaped: Vec<ShapedLine> = labels.iter().map(|l| text(window, l, TICK, t.text3, true, FontWeight::NORMAL)).collect();
    let widths: Vec<f32> = shaped.iter().map(|l| f32::from(l.width())).collect();
    let lo = plot.l - 30f32.min(plot.l);
    for (i, x) in layout::thin(&xs, &widths, lo, plot.r + 8., 10.) {
        draw(&shaped[i], p(x, bottom - X_LABELS + 6.), TICK * 1.4, window, cx);
    }
}

/// The crosshair and the dots it lands on, for a line or an area.
fn paint_hover(s: &Spec, d: &Data, lay: &Layout, i: usize, t: &Theme, window: &mut Window) {
    if !matches!(s.kind, Kind::Line | Kind::Area) {
        return;
    }
    let (Some(x), Some(xv)) = (lay.slot_x.get(i), lay.slot_xs.get(i)) else { return };
    let plot = lay.plot;
    window.paint_quad(fill(Bounds::new(p(x.round(), plot.t), size(px(1.), px(plot.h()))), t.line_strong));
    let mut cum = 0.;
    for si in 0..d.series.len() {
        let Some(v) = layout::value_at(d, si, *xv) else { continue };
        let v = if s.stack {
            cum += v;
            cum
        } else {
            v
        };
        let y = lay.y_px(d, v);
        circle(window, *x, y, DOT_R + GAP, t.canvas);
        circle(window, *x, y, DOT_R, palette::series(si));
    }
}

/// One tooltip row: a series key (or none), the value, and what it is.
struct TipRow {
    color: Option<usize>,
    value: String,
    name: String,
}

fn tip_rows(s: &Spec, d: &Data, lay: &Layout, i: usize) -> Option<(String, Vec<TipRow>)> {
    let xv = *lay.slot_xs.get(i)?;
    let named = d.series.len() > 1 || !d.series[0].is_empty();
    let y_name = if s.y.label.is_empty() { s.y.field.clone() } else { s.y.label.clone() };
    match s.kind {
        Kind::Scatter => {
            let (si, pi) = ((xv as usize) / 100_000, (xv as usize) % 100_000);
            let pt = d.points.get(si)?.get(pi)?;
            let x_name = if s.x.label.is_empty() { s.x.field.clone() } else { s.x.label.clone() };
            let title = if named { d.series[si].clone() } else { String::new() };
            Some((title, vec![
                TipRow { color: Some(si), value: format_value(pt.x, &s.x.unit), name: x_name },
                TipRow { color: None, value: format_value(pt.y, &s.y.unit), name: y_name },
            ]))
        }
        Kind::Pie => {
            let sl = d.points.first()?.get(i)?;
            let total: f64 = d.points[0].iter().map(|p| p.y.max(0.)).sum();
            let share = if total > 0. { sl.y / total * 100. } else { 0. };
            Some((sl.label.clone(), vec![
                TipRow { color: Some(i), value: format_value(sl.y, &s.y.unit), name: y_name },
                TipRow { color: None, value: format!("{}%", format_value(share, "")), name: "of the whole".into() },
            ]))
        }
        _ => {
            let title = if categorical(s) {
                d.categories.get(xv as usize)?.clone()
            } else {
                d.points.iter().flatten().find(|p| p.x == xv).map(|p| p.label.clone()).unwrap_or_default()
            };
            let mut rows = Vec::new();
            for (si, name) in d.series.iter().enumerate() {
                if let Some(v) = layout::value_at(d, si, xv) {
                    rows.push(TipRow { color: Some(si), value: format_value(v, &s.y.unit), name: if named { name.clone() } else { y_name.clone() } });
                }
            }
            if s.stack && rows.len() > 1 {
                let total: f64 = (0..d.series.len()).filter_map(|si| layout::value_at(d, si, xv)).sum();
                rows.push(TipRow { color: None, value: format_value(total, &s.y.unit), name: "total".into() });
            }
            Some((title, rows))
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_tooltip(s: &Spec, d: &Data, lay: &Layout, i: usize, bounds: Bounds<Pixels>, t: &Theme, window: &mut Window, cx: &mut App) {
    let Some((title, rows)) = tip_rows(s, d, lay, i) else { return };
    let head = (!title.is_empty()).then(|| text(window, &short(&title, 40), 11.5, t.text2, false, FontWeight::NORMAL));
    let lines: Vec<(Option<usize>, ShapedLine, ShapedLine)> = rows
        .iter()
        .map(|r| {
            (
                r.color,
                text(window, &r.value, 12., t.text, true, FontWeight::SEMIBOLD),
                text(window, &short(&r.name, 28), 11.5, t.text2, false, FontWeight::NORMAL),
            )
        })
        .collect();
    let val_w = lines.iter().map(|l| f32::from(l.1.width())).fold(0., f32::max);
    let name_w = lines.iter().map(|l| f32::from(l.2.width())).fold(0., f32::max);
    let key_w = 16.;
    let inner = (key_w + val_w + 10. + name_w).max(head.as_ref().map_or(0., |h| f32::from(h.width())));
    let (pad, row_h) = (10., 19.);
    let bw = inner + pad * 2.;
    let bh = pad * 2. + head.as_ref().map_or(0., |_| row_h) + row_h * lines.len() as f32 - 2.;
    let (bl, bt) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
    let br = bl + f32::from(bounds.size.width);
    let bb = bt + f32::from(bounds.size.height);
    let anchor_x = lay.slot_x.get(i).copied().unwrap_or(lay.plot.l);
    let mut x = anchor_x + 14.;
    if x + bw > br - 2. {
        x = anchor_x - 14. - bw;
    }
    x = x.max(bl + 2.);
    let y = match &lay.marks.iter().find_map(|m| match m {
        Mark::Dot { y, slot, .. } if s.kind == Kind::Scatter && *slot == i => Some(*y),
        _ => None,
    }) {
        Some(y) => (y - bh / 2.).clamp(bt + 2., bb - bh - 2.),
        None => lay.plot.t + 2.,
    };
    window.paint_quad(quad(Bounds::new(p(x, y), size(px(bw), px(bh))), Corners::all(px(8.)), t.box_bg, px(1.), t.line, Default::default()));
    let mut cy = y + pad;
    if let Some(h) = &head {
        draw(h, p(x + pad, cy), 15., window, cx);
        cy += row_h;
    }
    for (color, val, name) in &lines {
        if let Some(c) = color {
            window.paint_quad(quad(
                Bounds::new(p(x + pad, cy + 6.5), size(px(10.), px(2.))),
                Corners::all(px(1.)),
                palette::series(*c),
                px(0.),
                palette::series(*c),
                Default::default(),
            ));
        }
        draw(val, p(x + pad + key_w, cy), 15., window, cx);
        draw(name, p(x + pad + key_w + val_w + 10., cy + 0.5), 15., window, cx);
        cy += row_h;
    }
}
