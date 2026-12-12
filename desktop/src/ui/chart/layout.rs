// Where every mark goes, for a chart of a given size: pure geometry, no GPUI,
// so it is testable and the painter only has to draw what this says.
//
// The mark rules are the dataviz ones and are the same on the web: bars at
// most 24px thick with a 4px rounded data end and a square baseline, a 2px gap
// in the surface colour between touching bars and between stacked segments,
// 2px lines, dots of radius 4 with a 2px surface ring, an area as a 10% wash
// under its line (a stacked one as bands), and a pie as a donut with 2px gaps.

use super::spec::{Data, Kind, Spec, XType, categorical};

pub const BAR_MAX: f32 = 24.;
pub const GAP: f32 = 2.;
pub const DOT_R: f32 = 4.;
/// Markers on a line only while there are few enough points to read them.
pub const DOTS_UPTO: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plot {
    pub l: f32,
    pub t: f32,
    pub r: f32,
    pub b: f32,
}

impl Plot {
    pub fn w(&self) -> f32 {
        (self.r - self.l).max(1.)
    }
    pub fn h(&self) -> f32 {
        (self.b - self.t).max(1.)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Round {
    Top,
    Bottom,
    None,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    /// A bar or a stacked segment: x is its left edge, y0 < y1 in pixels.
    Bar { x: f32, w: f32, y0: f32, y1: f32, color: usize, round: Round, slot: usize },
    Line { pts: Vec<(f32, f32)>, color: usize },
    /// A filled region between two polylines (top left to right, bottom left
    /// to right), at `alpha` of the series colour.
    Fill { top: Vec<(f32, f32)>, bottom: Vec<(f32, f32)>, color: usize, alpha: f32 },
    Dot { x: f32, y: f32, color: usize, slot: usize },
    /// A donut slice; angles in radians clockwise from twelve o'clock.
    Wedge { cx: f32, cy: f32, r0: f32, r1: f32, a0: f32, a1: f32, color: usize, slot: usize },
}

/// What the pointer can land on.
#[derive(Clone, Debug, PartialEq)]
pub enum Hits {
    /// A category band per slot: [left, right).
    Bands(Vec<(f32, f32)>),
    /// The nearest of these x positions (a crosshair).
    Xs(Vec<f32>),
    /// The nearest of these points within reach.
    Points(Vec<(f32, f32)>),
    /// A slice of the donut.
    Ring { cx: f32, cy: f32, r0: f32, r1: f32, spans: Vec<(f32, f32)> },
}

pub const REACH: f32 = 24.;

impl Hits {
    /// The slot under (x, y), if any.
    pub fn at(&self, x: f32, y: f32, plot: &Plot) -> Option<usize> {
        let inside = x >= plot.l - 4. && x <= plot.r + 4. && y >= plot.t - 4. && y <= plot.b + 4.;
        match self {
            Hits::Bands(b) => inside.then(|| b.iter().position(|(l, r)| x >= *l && x < *r)).flatten(),
            Hits::Xs(xs) => {
                if !inside {
                    return None;
                }
                xs.iter().enumerate().min_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs())).map(|(i, _)| i)
            }
            Hits::Points(ps) => ps
                .iter()
                .enumerate()
                .map(|(i, p)| (i, ((p.0 - x).powi(2) + (p.1 - y).powi(2)).sqrt()))
                .filter(|(_, d)| *d <= REACH / 2. + DOT_R)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(i, _)| i),
            Hits::Ring { cx, cy, r0, r1, spans } => {
                let (dx, dy) = (x - cx, y - cy);
                let d = (dx * dx + dy * dy).sqrt();
                if d < r0 - 4. || d > r1 + 4. {
                    return None;
                }
                let mut a = dx.atan2(-dy);
                if a < 0. {
                    a += std::f32::consts::TAU;
                }
                spans.iter().position(|(a0, a1)| a >= *a0 && a < *a1)
            }
        }
    }
}

/// The geometry of one chart at one size.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub plot: Plot,
    pub marks: Vec<Mark>,
    pub hits: Hits,
    /// The x pixel of each hover slot, for the crosshair and the tooltip.
    pub slot_x: Vec<f32>,
    /// The values each slot stands for, for the tooltip: for bars and lines
    /// the x (a category index or a number), for a scatter (series, point),
    /// for a pie the slice.
    pub slot_xs: Vec<f64>,
}

impl Layout {
    pub fn y_px(&self, d: &Data, v: f64) -> f32 {
        y_px(d, &self.plot, v)
    }
}

fn y_px(d: &Data, p: &Plot, v: f64) -> f32 {
    let Some(y) = &d.y else { return p.b };
    let span = (y.hi - y.lo).max(f64::MIN_POSITIVE);
    p.t + ((y.hi - v) / span) as f32 * p.h()
}

/// The x pixel of an x value: a band centre for categorical x, linear
/// otherwise (in time for a temporal axis).
pub fn x_px(s: &Spec, d: &Data, p: &Plot, x: f64) -> f32 {
    if categorical(s) {
        let n = d.categories.len().max(1) as f32;
        return p.l + (x as f32 + 0.5) * p.w() / n;
    }
    let (lo, hi) = d.x_domain.unwrap_or((0., 1.));
    if hi <= lo {
        return p.l + p.w() / 2.;
    }
    p.l + ((x - lo) / (hi - lo)) as f32 * p.w()
}

/// Every distinct x any series has, ascending.
fn xs_union(d: &Data) -> Vec<f64> {
    let mut xs: Vec<f64> = d.points.iter().flatten().map(|p| p.x).collect();
    xs.sort_by(f64::total_cmp);
    xs.dedup();
    xs
}

/// Series `si`'s value at x, if it has one.
pub fn value_at(d: &Data, si: usize, x: f64) -> Option<f64> {
    d.points.get(si)?.iter().find(|p| p.x == x).map(|p| p.y)
}

pub fn layout(s: &Spec, d: &Data, plot: Plot) -> Layout {
    match s.kind {
        Kind::Bar => bars(s, d, plot),
        Kind::Line | Kind::Area => lines(s, d, plot),
        Kind::Scatter => scatter(s, d, plot),
        Kind::Pie => pie(d, plot),
    }
}

fn bars(s: &Spec, d: &Data, p: Plot) -> Layout {
    let n = d.categories.len().max(1);
    let band = p.w() / n as f32;
    let k = d.series.len().max(1);
    let base = y_px(d, &p, 0.);
    let mut marks = Vec::new();
    let mut bands = Vec::new();
    let mut slot_x = Vec::new();
    let room = band * 0.72;
    let thick = if s.stack || k == 1 {
        room.min(BAR_MAX).max(1.)
    } else {
        ((room - GAP * (k - 1) as f32) / k as f32).min(BAR_MAX).max(1.)
    };
    for ci in 0..n {
        let cx = p.l + (ci as f32 + 0.5) * band;
        bands.push((p.l + ci as f32 * band, p.l + (ci as f32 + 1.) * band));
        slot_x.push(cx);
        let x = ci as f64;
        if s.stack {
            let mut cum = 0.;
            let top_si = (0..k).rev().find(|si| value_at(d, *si, x).is_some_and(|v| v > 0.));
            let mut first = true;
            for si in 0..k {
                let Some(v) = value_at(d, si, x).filter(|v| *v > 0.) else { continue };
                let (yb, yt) = (y_px(d, &p, cum), y_px(d, &p, cum + v));
                cum += v;
                let yb = if first { yb } else { yb - GAP };
                first = false;
                if yb - yt < 0.5 {
                    continue;
                }
                let round = if Some(si) == top_si { Round::Top } else { Round::None };
                marks.push(Mark::Bar { x: cx - thick / 2., w: thick, y0: yt, y1: yb, color: si, round, slot: ci });
            }
        } else {
            let group = thick * k as f32 + GAP * (k - 1) as f32;
            for si in 0..k {
                let Some(v) = value_at(d, si, x) else { continue };
                let left = cx - group / 2. + si as f32 * (thick + GAP);
                let yv = y_px(d, &p, v);
                let (y0, y1, round) = if v >= 0. { (yv, base, Round::Top) } else { (base, yv, Round::Bottom) };
                // A zero still shows where it is: a hairline on the baseline.
                let (y0, y1) = if y1 - y0 < 1. { (base - 1., base) } else { (y0, y1) };
                marks.push(Mark::Bar { x: left, w: thick, y0, y1, color: si, round, slot: ci });
            }
        }
    }
    let slot_xs = (0..n).map(|i| i as f64).collect();
    Layout { plot: p, marks, hits: Hits::Bands(bands), slot_x, slot_xs }
}

fn lines(s: &Spec, d: &Data, p: Plot) -> Layout {
    let xs = if categorical(s) { (0..d.categories.len()).map(|i| i as f64).collect() } else { xs_union(d) };
    let slot_x: Vec<f32> = xs.iter().map(|x| x_px(s, d, &p, *x)).collect();
    let mut marks = Vec::new();
    let base = y_px(d, &p, 0f64.max(d.y.as_ref().map_or(0., |y| y.lo)));
    if s.kind == Kind::Area && s.stack {
        // Bands over the union of x, a missing value counting as nothing.
        let mut below: Vec<(f32, f32)> = slot_x.iter().map(|x| (*x, base)).collect();
        let mut cum = vec![0f64; xs.len()];
        let mut layers = Vec::new();
        for si in 0..d.series.len() {
            for (i, x) in xs.iter().enumerate() {
                cum[i] += value_at(d, si, *x).unwrap_or(0.);
            }
            let top: Vec<(f32, f32)> = slot_x.iter().zip(&cum).map(|(x, v)| (*x, y_px(d, &p, *v))).collect();
            layers.push((si, top.clone(), below.clone()));
            below = top;
        }
        for (si, top, bottom) in &layers {
            marks.push(Mark::Fill { top: top.clone(), bottom: bottom.clone(), color: *si, alpha: 0.18 });
        }
        for (si, top, _) in layers {
            marks.push(Mark::Line { pts: top, color: si });
        }
    } else {
        for (si, pts) in d.points.iter().enumerate() {
            let line: Vec<(f32, f32)> = pts.iter().map(|pt| (x_px(s, d, &p, pt.x), y_px(d, &p, pt.y))).collect();
            if s.kind == Kind::Area {
                let bottom = line.iter().map(|(x, _)| (*x, base)).collect();
                marks.push(Mark::Fill { top: line.clone(), bottom, color: si, alpha: 0.10 });
            }
            marks.push(Mark::Line { pts: line, color: si });
        }
        // Markers only on a short line, and on the dots that make the line
        // readable rather than on every one of hundreds.
        if s.kind == Kind::Line {
            for (si, pts) in d.points.iter().enumerate() {
                if pts.len() <= DOTS_UPTO {
                    for pt in pts {
                        let slot = xs.iter().position(|x| *x == pt.x).unwrap_or(0);
                        marks.push(Mark::Dot { x: x_px(s, d, &p, pt.x), y: y_px(d, &p, pt.y), color: si, slot });
                    }
                }
            }
        }
    }
    Layout { plot: p, marks, hits: Hits::Xs(slot_x.clone()), slot_x, slot_xs: xs }
}

fn scatter(s: &Spec, d: &Data, p: Plot) -> Layout {
    let mut marks = Vec::new();
    let mut pts = Vec::new();
    let mut slot_xs = Vec::new();
    for (si, ser) in d.points.iter().enumerate() {
        for (pi, pt) in ser.iter().enumerate() {
            let (x, y) = (x_px(s, d, &p, pt.x), y_px(d, &p, pt.y));
            marks.push(Mark::Dot { x, y, color: si, slot: pts.len() });
            pts.push((x, y));
            // (series, point) packed into one number for the tooltip.
            slot_xs.push((si * 100_000 + pi) as f64);
        }
    }
    let slot_x = pts.iter().map(|p| p.0).collect();
    Layout { plot: p, marks, hits: Hits::Points(pts), slot_x, slot_xs }
}

fn pie(d: &Data, p: Plot) -> Layout {
    let slices = d.points.first().cloned().unwrap_or_default();
    let total: f64 = slices.iter().map(|s| s.y.max(0.)).sum();
    let r1 = (p.w().min(p.h()) / 2. - 2.).max(4.);
    let r0 = r1 * 0.6;
    let (cx, cy) = (p.l + p.w() / 2., p.t + p.h() / 2.);
    let tau = std::f32::consts::TAU;
    let mut a = 0f32;
    let mut marks = Vec::new();
    let mut spans = Vec::new();
    for (i, sl) in slices.iter().enumerate() {
        let sweep = if total > 0. { (sl.y.max(0.) / total) as f32 * tau } else { 0. };
        spans.push((a, a + sweep));
        if sweep > 0. {
            marks.push(Mark::Wedge { cx, cy, r0, r1, a0: a, a1: a + sweep, color: i, slot: i });
        }
        a += sweep;
    }
    let slot_xs = (0..slices.len()).map(|i| i as f64).collect();
    let slot_x = spans.iter().map(|(a0, a1)| cx + r1 * ((a0 + a1) / 2.).sin()).collect();
    Layout { plot: p, marks, hits: Hits::Ring { cx, cy, r0, r1, spans }, slot_x, slot_xs }
}

/// Picks which labels (centred on `xs`, each `widths` wide) to print so no
/// two collide and none runs off [lo, hi], and where each one's left edge
/// goes. A label at an end is pulled inwards rather than dropped, and the last
/// one is kept even at the cost of its neighbour, because the end of an axis
/// is the value a reader looks for first.
pub fn thin(xs: &[f32], widths: &[f32], lo: f32, hi: f32, pad: f32) -> Vec<(usize, f32)> {
    let left = |i: usize| (xs[i] - widths[i] / 2.).min(hi - widths[i]).max(lo);
    let mut out: Vec<(usize, f32)> = Vec::new();
    let mut right = f32::NEG_INFINITY;
    for i in 0..xs.len().min(widths.len()) {
        let l = left(i);
        if l >= right + pad {
            out.push((i, l));
            right = l + widths[i];
        }
    }
    let n = xs.len().min(widths.len());
    if n > 1 && out.last().is_some_and(|(i, _)| *i != n - 1) {
        let l = left(n - 1);
        while out.len() > 1 && out.last().is_some_and(|(i, ol)| ol + widths[*i] + pad > l) {
            out.pop();
        }
        if out.last().is_none_or(|(i, ol)| ol + widths[*i] + pad <= l) {
            out.push((n - 1, l));
        }
    }
    out
}

/// Whether x is a continuous time axis (labels are the points' own strings).
pub fn temporal_axis(s: &Spec) -> bool {
    !categorical(s) && s.x_type == XType::Temporal
}

#[cfg(test)]
mod tests {
    use super::super::spec::{derive, parse};
    use super::*;
    use serde_json::json;

    const PLOT: Plot = Plot { l: 40., t: 10., r: 440., b: 210. };

    fn lay(v: serde_json::Value) -> (Spec, Data, Layout) {
        let s = parse(&v).unwrap();
        let d = derive(&s);
        let l = layout(&s, &d, PLOT);
        (s, d, l)
    }

    #[test]
    fn bars_are_capped_and_grow_from_the_baseline() {
        let (_, d, l) = lay(json!({"type": "bar", "title": "t", "x": {"field": "k"}, "y": {"field": "v"},
            "rows": [{"k": "a", "v": 10}, {"k": "b", "v": -5}]}));
        let base = l.y_px(&d, 0.);
        let mut n = 0;
        for m in &l.marks {
            if let Mark::Bar { w, y0, y1, round, .. } = m {
                assert!(*w <= BAR_MAX);
                assert!(y0 < y1);
                match round {
                    Round::Top => assert!((y1 - base).abs() < 0.01, "a positive bar ends on the baseline"),
                    Round::Bottom => assert!((y0 - base).abs() < 0.01, "a negative bar starts on the baseline"),
                    Round::None => panic!("a lone bar has a data end"),
                }
                n += 1;
            }
        }
        assert_eq!(n, 2);
    }

    #[test]
    fn grouped_bars_keep_a_gap_and_stacks_leave_one_between_segments() {
        let rows = json!([{"q": "Q1", "s": "a", "v": 3}, {"q": "Q1", "s": "b", "v": 4}]);
        let (_, _, l) = lay(json!({"type": "bar", "title": "t", "x": {"field": "q"}, "y": {"field": "v"}, "series": {"field": "s"}, "rows": rows}));
        let bars: Vec<(f32, f32)> = l.marks.iter().filter_map(|m| if let Mark::Bar { x, w, .. } = m { Some((*x, *w)) } else { None }).collect();
        assert!((bars[1].0 - (bars[0].0 + bars[0].1) - GAP).abs() < 0.01);

        let (_, _, l) = lay(json!({"type": "bar", "title": "t", "x": {"field": "q"}, "y": {"field": "v"}, "series": {"field": "s"}, "stack": true, "rows": rows}));
        let segs: Vec<(f32, f32, Round)> =
            l.marks.iter().filter_map(|m| if let Mark::Bar { y0, y1, round, .. } = m { Some((*y0, *y1, *round)) } else { None }).collect();
        assert_eq!(segs.len(), 2);
        assert!((segs[0].0 - segs[1].1 - GAP).abs() < 0.01, "2px between segments: {segs:?}");
        assert_eq!((segs[0].2, segs[1].2), (Round::None, Round::Top), "only the top of a stack is rounded");
    }

    #[test]
    fn the_pointer_finds_the_nearest_x_and_the_slice() {
        let (_, _, l) = lay(json!({"type": "line", "title": "t", "x": {"field": "x"}, "y": {"field": "v"},
            "rows": [{"x": 0, "v": 1}, {"x": 10, "v": 2}, {"x": 20, "v": 3}]}));
        assert_eq!(l.hits.at(l.slot_x[1] + 3., 100., &l.plot), Some(1));
        assert_eq!(l.hits.at(l.slot_x[1], 400., &l.plot), None, "below the plot is outside");

        let (_, _, l) = lay(json!({"type": "pie", "title": "t", "x": {"field": "k"}, "y": {"field": "v"},
            "rows": [{"k": "a", "v": 1}, {"k": "b", "v": 1}]}));
        let Hits::Ring { cx, cy, r0, r1, .. } = l.hits.clone() else { panic!() };
        let r = (r0 + r1) / 2.;
        assert_eq!(l.hits.at(cx + r, cy, &l.plot), Some(0), "three o'clock is in the first half");
        assert_eq!(l.hits.at(cx - r, cy, &l.plot), Some(1));
        assert_eq!(l.hits.at(cx, cy, &l.plot), None, "the hole is nothing");
    }

    #[test]
    fn thinning_never_lets_labels_touch() {
        let xs: Vec<f32> = (0..20).map(|i| 10. + i as f32 * 20.).collect();
        let keep = thin(&xs, &[36.; 20], 0., 400., 8.);
        for w in keep.windows(2) {
            assert!(w[1].1 - w[0].1 >= 36. + 8. - 0.01, "{keep:?}");
        }
        assert_eq!(keep[0].0, 0);
        let last = keep.last().unwrap();
        assert_eq!(last.0, 19, "the end of the axis is kept");
        assert!(last.1 + 36. <= 400.01, "and pulled inside it");
    }
}
