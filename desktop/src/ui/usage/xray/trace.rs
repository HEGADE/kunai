// The context trace: a session's context call by call, with the tracks under
// it (compactions, cache rebuilds, carried cost), drawn into a canvas.
//
// The x axis measures CALLS, not time: equal distances are equal numbers of
// calls, and dates label only the ends. Each timeline point is a bucket of
// calls and stands for its peak. The geometry is the design's, in a fixed
// local space (986 x 260 for the full trace, 527 x 145 for the summary's
// compact one) whose x is stretched to the width the trace is given; the
// height never stretches.
//
// Only two hues: blue is context, orange is a rebuild. Every other mark is a
// neutral, because the trace is kunai's own data, not somebody's product.

use super::ink::{Ink, alpha};
use super::words::{date, short, usd};
use crate::api::xray::{CarriedItem, Finding, Point as Bucket, SessionXray};
use crate::theme;
use gpui::{
    App, Bounds, DispatchPhase, FontWeight, Hitbox, HitboxBehavior, MouseMoveEvent, PathBuilder, Pixels, Point, Rgba, SharedString, TextAlign, TextRun, Window,
    canvas, fill, linear_color_stop, linear_gradient, point, px, size,
};
use std::rc::Rc;

/// What the trace is showing a reader, beyond the context itself.
#[derive(Clone, Debug, PartialEq)]
pub enum Focus {
    /// Nothing chosen: the peak is pinned.
    None,
    Finding(Box<Finding>),
    /// A carried result picked from its table.
    Result(CarriedItem),
}

/// A local coordinate space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geo {
    pub w: f32,
    pub h: f32,
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub base: f32,
    /// Calls the x axis spans.
    pub calls: f32,
}

impl Geo {
    pub fn full(calls: i64) -> Geo {
        Geo { w: 986., h: 260., left: 62., right: 977., top: 36., base: 177., calls: calls.max(1) as f32 }
    }

    pub fn compact(calls: i64) -> Geo {
        Geo { w: 527., h: 145., left: 0., right: 527., top: 31., base: 124., calls: calls.max(1) as f32 }
    }

    /// x of a zero-based call boundary.
    pub fn x(&self, call: f32) -> f32 {
        self.left + (self.right - self.left) * call / self.calls
    }

    /// y of a token count; the scale is a fixed 1M at the top.
    pub fn y(&self, tokens: i64) -> f32 {
        self.base - (self.base - self.top) * tokens as f32 / 1_000_000.
    }

    /// The bucket under a local x, clamped to the timeline.
    pub fn bucket_at(&self, x: f32, bucket: i64, len: usize) -> usize {
        if len == 0 {
            return 0;
        }
        let call = (x - self.left) / (self.right - self.left) * self.calls;
        let i = (call / bucket.max(1) as f32).floor();
        (i.max(0.) as usize).min(len - 1)
    }
}

/// The pinned mark: where, what it says, and whether it is a rebuild.
#[derive(Clone, Debug, PartialEq)]
pub struct Pin {
    pub x_call: f32,
    pub tokens: i64,
    pub label: String,
    pub miss: bool,
    /// A carried result's span: from its call to the last call that re-read it.
    pub band: Option<(f32, f32)>,
}

fn containing(s: &SessionXray, call: i64) -> Option<&Bucket> {
    s.timeline.iter().find(|b| b.call <= call && call < b.call + b.n.max(1))
}

fn peak(s: &SessionXray) -> Option<&Bucket> {
    s.timeline.iter().max_by_key(|b| b.context)
}

/// The carried result a finding is about, from the session's list.
pub fn item_for<'a>(s: &'a SessionXray, f: &Finding) -> Option<&'a CarriedItem> {
    s.carried_items.iter().find(|r| r.call == f.call && (f.target.is_empty() || r.target == f.target))
}

pub fn pin(s: &SessionXray, focus: &Focus) -> Option<Pin> {
    let carried = |call: i64, tool: &str, later: i64| {
        let b = containing(s, call)?;
        Some(Pin {
            x_call: call as f32 + 0.5,
            tokens: b.context,
            label: format!("Call {} \u{b7} {}", super::fold::count(call + 1), if tool.is_empty() { "Read" } else { tool }),
            miss: false,
            band: Some((call as f32 + 0.5, (call + 1 + later) as f32)),
        })
    };
    match focus {
        Focus::Result(r) => return carried(r.call, &r.tool, r.later_calls),
        Focus::Finding(f) if f.kind == "big_result" && f.call >= 0 => {
            let later = item_for(s, f).map(|r| r.later_calls).or(f.facts.as_ref().map(|x| x.n)).unwrap_or(0);
            let tool = item_for(s, f).map(|r| r.tool.clone()).or(f.facts.as_ref().map(|x| x.tool.clone())).unwrap_or_default();
            if let Some(p) = carried(f.call, &tool, later) {
                return Some(p);
            }
        }
        Focus::Finding(f) if f.kind == "cache_miss" && f.call >= 0 => {
            if let Some(b) = containing(s, f.call) {
                let size = f.facts.as_ref().map(|x| x.tokens).unwrap_or(0);
                let what = if size > 0 { format!("{} rewritten", short(size)) } else { "cache rebuilt".into() };
                return Some(Pin {
                    x_call: f.call as f32 + 0.5,
                    tokens: b.context,
                    label: format!("Call {} \u{b7} {what}", super::fold::count(f.call + 1)),
                    miss: true,
                    band: None,
                });
            }
        }
        _ => {}
    }
    let p = peak(s)?;
    Some(Pin {
        x_call: p.call as f32 + p.n as f32 / 2.,
        tokens: p.context,
        label: format!("{} peak", short(s.head.max_context.max(p.context))),
        miss: false,
        band: None,
    })
}

/// A dashed line across the plot: 150k for long context, the starting
/// prompt for overhead.
pub fn threshold(s: &SessionXray, focus: &Focus) -> Option<i64> {
    let Focus::Finding(f) = focus else {
        return None;
    };
    match f.kind.as_str() {
        "long_context" => Some(f.facts.as_ref().map(|x| x.threshold).filter(|t| *t > 0).unwrap_or(150_000)),
        "overhead" => Some(f.facts.as_ref().map(|x| x.tokens).filter(|t| *t > 0).unwrap_or(s.head.overhead)).filter(|t| *t > 0),
        _ => None,
    }
}

type Shape = (f32, f32, f32, f32);

fn text(window: &Window, s: &str, sz: f32, color: Rgba, mono: bool, weight: FontWeight) -> gpui::ShapedLine {
    let mut f = gpui::font(if mono { theme::MONO } else { theme::SANS });
    f.weight = weight;
    if mono {
        f.features = theme::no_ligatures();
    }
    let run = TextRun { len: s.len(), font: f, color: color.into(), background_color: None, underline: None, strikethrough: None };
    window.text_system().shape_line(SharedString::from(s.to_string()), px(sz), &[run], None)
}

/// Where text is anchored on its baseline.
#[derive(Clone, Copy)]
enum Anchor {
    Start,
    Middle,
    End,
}

/// A painter in local coordinates over the bounds it was given.
struct Pen {
    ox: f32,
    oy: f32,
    sx: f32,
}

impl Pen {
    fn p(&self, x: f32, y: f32) -> Point<Pixels> {
        point(px(self.ox + x * self.sx), px(self.oy + y))
    }

    fn rect(&self, w: &mut Window, (x, y, rw, rh): Shape, c: Rgba) {
        w.paint_quad(fill(Bounds::new(self.p(x, y), size(px(rw * self.sx), px(rh))), c));
    }

    /// A rect whose width is in screen pixels, centred on a local x.
    fn bar(&self, w: &mut Window, x: f32, y0: f32, y1: f32, width: f32, c: Rgba) {
        let at = self.p(x, y0);
        w.paint_quad(fill(Bounds::new(point(at.x - px(width / 2.), at.y), size(px(width), px(y1 - y0))), c));
    }

    fn line(&self, w: &mut Window, pts: &[(f32, f32)], width: f32, dash: Option<(f32, f32)>, c: Rgba) {
        let mut b = PathBuilder::stroke(px(width));
        if let Some((on, off)) = dash {
            b = b.dash_array(&[px(on), px(off)]);
        }
        for (i, (x, y)) in pts.iter().enumerate() {
            if i == 0 { b.move_to(self.p(*x, *y)) } else { b.line_to(self.p(*x, *y)) }
        }
        if let Ok(path) = b.build() {
            w.paint_path(path, c);
        }
    }

    fn poly(&self, w: &mut Window, pts: &[(f32, f32)], bg: impl Into<gpui::Background>) {
        let mut b = PathBuilder::fill();
        for (i, (x, y)) in pts.iter().enumerate() {
            if i == 0 { b.move_to(self.p(*x, *y)) } else { b.line_to(self.p(*x, *y)) }
        }
        b.close();
        if let Ok(path) = b.build() {
            w.paint_path(path, bg);
        }
    }

    fn disc(&self, w: &mut Window, x: f32, y: f32, r: f32, c: Rgba) {
        let c0 = self.p(x, y);
        let mut b = PathBuilder::fill();
        b.move_to(point(c0.x + px(r), c0.y));
        b.arc_to(point(px(r), px(r)), px(0.), false, true, point(c0.x - px(r), c0.y));
        b.arc_to(point(px(r), px(r)), px(0.), false, true, point(c0.x + px(r), c0.y));
        b.close();
        if let Ok(path) = b.build() {
            w.paint_path(path, c);
        }
    }

    /// A 4px dot with a 1.5 ring in the surface colour.
    fn dot(&self, w: &mut Window, x: f32, y: f32, c: Rgba, ring: Rgba) {
        self.disc(w, x, y, 5.5, ring);
        self.disc(w, x, y, 4., c);
    }

    /// Text with its baseline at local y, anchored at local x.
    #[allow(clippy::too_many_arguments)]
    fn say(&self, w: &mut Window, cx: &mut App, s: &str, x: f32, base: f32, anchor: Anchor, style: (f32, Rgba, bool, FontWeight)) -> f32 {
        let (sz, c, mono, weight) = style;
        let line = text(w, s, sz, c, mono, weight);
        let lw = f32::from(line.width);
        let (a, d) = (f32::from(line.ascent), f32::from(line.descent));
        let lh = sz * 1.4;
        let top = base - (lh - a - d) / 2. - a;
        let at = self.p(x, top);
        let left = match anchor {
            Anchor::Start => at.x,
            Anchor::Middle => at.x - px(lw / 2.),
            Anchor::End => at.x - px(lw),
        };
        let _ = line.paint(point(left, at.y), px(lh), TextAlign::Left, None, w, cx);
        lw
    }
}

/// Called with the bucket under the pointer, or None once it leaves.
pub type OnProbe = Rc<dyn Fn(Option<usize>, &mut Window, &mut App)>;

/// Everything the painter needs, cloned out of the session so the canvas
/// closure owns it.
#[derive(Clone)]
pub struct Plot {
    pub s: Rc<SessionXray>,
    pub focus: Focus,
    pub probe: Option<usize>,
    pub k: Ink,
}

fn compaction_at<'a>(s: &'a SessionXray, b: &Bucket) -> Option<&'a crate::api::xray::Compaction> {
    s.compactions.iter().find(|c| c.call >= b.call && c.call < b.call + b.n.max(1))
}

/// The full trace. `on_probe` reports hovering; the readout is drawn by the
/// caller from `probe`, since it is laid out rather than painted.
pub fn full(plot: Plot, on_probe: OnProbe) -> gpui::Canvas<Hitbox> {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds, hitbox, window, cx| {
            let Plot { s, focus, probe, k } = &plot;
            let g = Geo::full(s.head.calls.max(s.timeline.last().map(|b| b.call + b.n).unwrap_or(1)));
            let pen = Pen { ox: f32::from(bounds.origin.x), oy: f32::from(bounds.origin.y), sx: f32::from(bounds.size.width) / g.w };
            let axis = (11.5, k.a.muted, true, FontWeight::NORMAL);

            for v in [0, 250_000, 500_000, 750_000, 1_000_000] {
                let y = g.y(v);
                pen.rect(window, (g.left, y - 0.5, g.right - g.left, 1.), k.a.line);
                let label = match v {
                    1_000_000 => "1M".to_string(),
                    0 => "0".to_string(),
                    _ => short(v),
                };
                pen.say(window, cx, &label, g.left - 12., y + 4., Anchor::End, axis);
            }
            context(&pen, window, s, &g, k, 1.5);
            if let Some(t) = threshold(s, focus) {
                rule_at(&pen, window, cx, &g, t, k);
            }
            for c in &s.compactions {
                let x = g.x(c.call as f32);
                let at = pen.p(x, 181.);
                let mut b = PathBuilder::fill();
                b.move_to(point(at.x - px(3.6), at.y));
                b.line_to(point(at.x + px(3.6), at.y));
                b.line_to(point(at.x, at.y + px(6.)));
                b.close();
                if let Ok(path) = b.build() {
                    window.paint_path(path, k.bold);
                }
            }
            pen.say(window, cx, "Rebuild", g.left - 12., 204., Anchor::End, axis);
            pen.say(window, cx, "Carried", g.left - 12., 231., Anchor::End, axis);
            pen.rect(window, (g.left, 195., g.right - g.left, 10.), k.fine);
            for b in s.timeline.iter().filter(|b| b.miss) {
                pen.bar(window, g.x(b.call as f32 + b.n as f32 / 2.), 195., 205., 1.4, k.miss);
            }
            let max = s.timeline.iter().map(|b| b.carried).fold(0., f64::max);
            if max > 0. {
                let mut pts = vec![(g.left, 237.)];
                pts.extend(s.timeline.iter().map(|b| (g.x(b.call as f32 + b.n as f32 / 2.), 237. - 25. * (b.carried / max) as f32)));
                pts.push((g.right, 237.));
                pen.poly(window, &pts, k.meas);
            }
            let calls = g.calls as i64;
            let first = s.timeline.first().map(|b| b.at).unwrap_or(0);
            for n in x_ticks(calls) {
                let (label, anchor) = if n == 1 {
                    (format!("Call 1{}", if first > 0 { format!(" \u{b7} {}", date(first, false)) } else { String::new() }), Anchor::Start)
                } else if n == calls {
                    (
                        format!("{}{}", super::fold::count(n), if s.head.last > 0 { format!(" \u{b7} {}", date(s.head.last, false)) } else { String::new() }),
                        Anchor::End,
                    )
                } else {
                    (super::fold::count(n), Anchor::Middle)
                };
                pen.say(window, cx, &label, g.x(n as f32 - 0.5), 256., anchor, axis);
            }
            pin_mark(&pen, window, cx, s, focus, &g, k, 237.);
            if let Some(b) = probe.and_then(|i| s.timeline.get(i)) {
                let x = g.x(b.call as f32 + b.n as f32 / 2.);
                pen.line(window, &[(x, 30.), (x, 237.)], 1., Some((3., 2.)), k.a.soft);
                pen.dot(window, x, g.y(b.context), k.a.ink, k.a.surface);
            }

            let (timeline, bucket, last) = (s.timeline.len(), s.bucket, *probe);
            let on_probe = on_probe.clone();
            window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble {
                    return;
                }
                let at = if hitbox.is_hovered(window) {
                    let lx = (f32::from(e.position.x) - f32::from(bounds.origin.x)) / f32::from(bounds.size.width) * g.w;
                    Some(g.bucket_at(lx, bucket, timeline))
                } else {
                    None
                };
                if at != last && (at.is_some() || hitbox.is_hovered(window) || last.is_some()) {
                    on_probe(at, window, cx);
                }
            });
        },
    )
}

/// The x labels: call 1, the round thousands that fit, the last call.
pub fn x_ticks(calls: i64) -> Vec<i64> {
    let step = match calls {
        0..=12 => 0,
        13..=120 => 25,
        121..=1200 => 250,
        1201..=6000 => 1000,
        6001..=30000 => 5000,
        _ => 20000,
    };
    let mut v = vec![1];
    if step > 0 {
        let mut n = step;
        while n < calls && (calls - n) as f64 > step as f64 * 0.45 {
            v.push(n);
            n += step;
        }
    }
    if calls > 1 {
        v.push(calls);
    }
    v
}

fn context(pen: &Pen, window: &mut Window, s: &SessionXray, g: &Geo, k: &Ink, stroke: f32) {
    if s.timeline.is_empty() {
        return;
    }
    let pts: Vec<(f32, f32)> = s.timeline.iter().map(|b| (g.x(b.call as f32 + b.n as f32 / 2.), g.y(b.context))).collect();
    let mut area = pts.clone();
    area.push((g.right, g.base));
    area.push((g.left, g.base));
    // The design's wash fades from 38% to 6% top to bottom.
    let wash = linear_gradient(180., linear_color_stop(alpha(k.plot, 0.38), 0.), linear_color_stop(alpha(k.plot, 0.06), 1.));
    pen.poly(window, &area, wash);
    pen.line(window, &pts, stroke, None, k.plot);
}

fn rule_at(pen: &Pen, window: &mut Window, cx: &mut App, g: &Geo, tokens: i64, k: &Ink) {
    let y = g.y(tokens);
    pen.line(window, &[(g.left, y), (g.right, y)], 1.2, Some((4., 3.)), k.bold);
    let at = pen.p(g.right, y - 9.);
    window.paint_quad(gpui::quad(
        Bounds::new(point(at.x - px(46.), at.y), size(px(46.), px(17.))),
        gpui::Corners::all(px(4.)),
        k.a.surface,
        px(0.),
        k.a.surface,
        Default::default(),
    ));
    // Centred in the label box, which is 46 screen pixels wide.
    let cx_local = g.right - 23. / pen.sx;
    pen.say(window, cx, &short(tokens), cx_local, y + 4., Anchor::Middle, (12., k.a.ink, true, FontWeight::MEDIUM));
}

#[allow(clippy::too_many_arguments)]
fn pin_mark(pen: &Pen, window: &mut Window, cx: &mut App, s: &SessionXray, focus: &Focus, g: &Geo, k: &Ink, floor: f32) {
    let Some(p) = pin(s, focus) else { return };
    let x = g.x(p.x_call);
    let y = g.y(p.tokens);
    let col = if p.miss { k.miss } else { k.plot };
    if p.miss {
        pen.bar(window, x, g.top, floor, 6., alpha(k.miss, 0.16));
        pen.line(window, &[(x, 23.), (x, floor)], 1.5, None, col);
    } else if let Some((a, b)) = p.band {
        let (xa, xb) = (g.x(a), g.x(b).min(g.right));
        pen.rect(window, (xa, g.top, (xb - xa).max(1. / pen.sx), floor - g.top), alpha(col, 0.16));
        pen.line(window, &[(x, 23.), (x, floor)], 1.5, None, col);
    }
    pen.line(window, &[(x, 17.), (x, y)], 1.2, None, col);
    pen.dot(window, x, y, col, k.a.surface);
    let style = if p.miss { (12., k.a.ink, true, FontWeight::MEDIUM) } else { (12., k.tag, false, FontWeight::MEDIUM) };
    // Kept inside the plot: right-aligned against the edge when it would run off.
    let probe_w = f32::from(text(window, &p.label, 12., k.a.ink, p.miss, FontWeight::MEDIUM).width) / pen.sx;
    let lx = (x + 9. / pen.sx).max(g.left).min(g.right - probe_w);
    pen.say(window, cx, &p.label, lx, 18., Anchor::Start, style);
}

/// The summary's compact trace: the same samples, no event tracks.
pub fn compact(s: Rc<SessionXray>, focus: Focus, k: Ink) -> gpui::Canvas<()> {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, cx| {
            let g = Geo::compact(s.head.calls.max(s.timeline.last().map(|b| b.call + b.n).unwrap_or(1)));
            let pen = Pen { ox: f32::from(bounds.origin.x), oy: f32::from(bounds.origin.y), sx: f32::from(bounds.size.width) / g.w };
            for v in [0, 500_000, 1_000_000] {
                pen.rect(window, (g.left, g.y(v) - 0.5, g.right - g.left, 1.), k.a.line);
            }
            context(&pen, window, &s, &g, &k, 1.12);
            if let Some(t) = threshold(&s, &focus) {
                rule_at(&pen, window, cx, &g, t, &k);
            }
            pin_mark(&pen, window, cx, &s, &focus, &g, &k, g.base);
            let axis = (11.5, k.a.muted, true, FontWeight::NORMAL);
            let first = s.timeline.first().map(|b| b.at).unwrap_or(0);
            if first > 0 {
                pen.say(window, cx, &date(first, false), g.left, 141., Anchor::Start, axis);
            }
            let mid = format!(
                "{} calls  \u{b7}  {} compaction{}",
                super::fold::count(g.calls as i64),
                s.compactions.len(),
                if s.compactions.len() == 1 { "" } else { "s" }
            );
            pen.say(window, cx, &mid, g.w / 2., 141., Anchor::Middle, axis);
            if s.head.last > 0 {
                pen.say(window, cx, &date(s.head.last, false), g.right, 141., Anchor::End, axis);
            }
        },
    )
}

/// The fan-out preview: each subagent's cost as a bar, most first, the
/// highest in blue. An unpriced agent has no bar and is counted in the label.
pub fn agent_bars(s: Rc<SessionXray>, k: Ink) -> gpui::Canvas<()> {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, cx| {
            let g = Geo::compact(1);
            let pen = Pen { ox: f32::from(bounds.origin.x), oy: f32::from(bounds.origin.y), sx: f32::from(bounds.size.width) / g.w };
            let max = s.agents.iter().map(|a| a.cost).fold(0., f64::max);
            let n = s.agents.len().max(1) as f32;
            let step = (g.w / n).min(7.75 * 4.);
            for (i, a) in s.agents.iter().enumerate() {
                if a.cost <= 0. || max <= 0. {
                    continue;
                }
                let h = (98.6 * a.cost / max) as f32;
                let c = if i == 0 { k.plot } else { k.meas };
                pen.rect(window, (step * i as f32, g.base - h, step * 0.71, h), c);
            }
            if let Some(top) = s.agents.first().filter(|a| a.cost > 0.) {
                pen.say(window, cx, &usd(top.cost), 0., 12., Anchor::Start, (12., k.tag, false, FontWeight::MEDIUM));
            }
            let axis = (11.5, k.a.muted, true, FontWeight::NORMAL);
            pen.say(window, cx, "Highest cost", 0., 141., Anchor::Start, axis);
            let unpriced = s.agents.iter().filter(|a| a.cost <= 0.).count();
            let priced = s.agents.len() - unpriced;
            let label = if unpriced > 0 { format!("{priced} priced \u{b7} {unpriced} unpriced") } else { format!("{priced} priced") };
            pen.say(window, cx, &label, g.w, 141., Anchor::End, axis);
        },
    )
}

/// What the readout says about one bucket, line by line: (label, value).
/// A readout: its heading, the line under it, (label, value) rows, and flags.
pub type Readout = (String, String, Vec<(String, String)>, Vec<String>);

pub fn readout(s: &SessionXray, i: usize) -> Option<Readout> {
    let b = s.timeline.get(i)?;
    let n = b.n.max(1);
    let head = if n > 1 {
        format!("Calls {} to {}", super::fold::count(b.call + 1), super::fold::count(b.call + n))
    } else {
        format!("Call {}", super::fold::count(b.call + 1))
    };
    let mut sub = if b.at > 0 { date(b.at, true) } else { String::new() };
    if !b.tool.is_empty() {
        sub = if sub.is_empty() { b.tool.clone() } else { format!("{sub} \u{b7} {}", b.tool) };
    }
    let rows = vec![
        ("Peak tokens".to_string(), super::fold::count(b.context)),
        ("API estimate".to_string(), usd(b.cost)),
        ("Carried results".to_string(), usd(b.carried)),
    ];
    let mut flags = Vec::new();
    if b.miss {
        flags.push("Cache rebuilt".to_string());
    }
    if let Some(c) = compaction_at(s, b) {
        flags.push(format!("{} compaction at {}", if c.trigger == "manual" { "Manual" } else { "Auto" }, super::fold::count(c.call + 1)));
        flags.push(format!("{} \u{2192} {} tokens", super::fold::count(c.pre_tokens), super::fold::count(c.post_tokens)));
    }
    Some((head, sub, rows, flags))
}

/// The local x (in the full trace's space) of a bucket's centre, for
/// placing the readout beside it.
pub fn probe_x(s: &SessionXray, i: usize) -> Option<f32> {
    let b = s.timeline.get(i)?;
    let g = Geo::full(s.head.calls.max(s.timeline.last().map(|b| b.call + b.n).unwrap_or(1)));
    Some(g.x(b.call as f32 + b.n as f32 / 2.))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::xray::Facts;

    fn session() -> SessionXray {
        let mut s = SessionXray::default();
        s.head.calls = 20137;
        s.head.max_context = 976_395;
        s.bucket = 17;
        s.timeline = (0..1185)
            .map(|i| Bucket { call: i * 17, n: if i == 1184 { 9 } else { 17 }, context: if i == 4947 / 17 { 976_395 } else { 1000 }, ..Default::default() })
            .collect();
        s.carried_items =
            vec![CarriedItem { call: 9899, tool: "Read".into(), target: "a/Sidebar.svelte".into(), tokens: 16247, later_calls: 669, carried: 6.09 }];
        s
    }

    #[test]
    fn the_axis_measures_calls() {
        let g = Geo::full(20137);
        assert_eq!(g.x(0.), 62.);
        assert!((g.x(20137.) - 977.).abs() < 0.01);
        assert_eq!(g.y(1_000_000), 36.);
        assert_eq!(g.y(0), 177.);
        // Inverting the scale finds the bucket, clamped at both ends.
        assert_eq!(g.bucket_at(0., 17, 1185), 0);
        assert_eq!(g.bucket_at(2000., 17, 1185), 1184);
        assert_eq!(g.bucket_at(g.x(5952.5), 17, 1185), 350);
    }

    #[test]
    fn pins_follow_the_focus() {
        let s = session();
        let p = pin(&s, &Focus::None).unwrap();
        assert_eq!(p.label, "976k peak");
        let miss = Finding { kind: "cache_miss".into(), call: 5952, facts: Some(Facts { tokens: 946_812, ..Default::default() }), ..Default::default() };
        let p = pin(&s, &Focus::Finding(Box::new(miss))).unwrap();
        assert!(p.miss);
        assert_eq!(p.label, "Call 5,953 \u{b7} 947k rewritten");
        let big = Finding { kind: "big_result".into(), call: 9899, target: "a/Sidebar.svelte".into(), ..Default::default() };
        let p = pin(&s, &Focus::Finding(Box::new(big))).unwrap();
        assert_eq!(p.band, Some((9899.5, 10569.)));
        assert_eq!(p.label, "Call 9,900 \u{b7} Read");
        let lc = Finding { kind: "long_context".into(), ..Default::default() };
        assert_eq!(threshold(&s, &Focus::Finding(Box::new(lc))), Some(150_000));
    }

    #[test]
    fn x_ticks_are_round_and_reach_the_end() {
        assert_eq!(x_ticks(20137), vec![1, 5000, 10000, 15000, 20137]);
        assert_eq!(x_ticks(3), vec![1, 3]);
        assert_eq!(x_ticks(1), vec![1]);
    }

    #[test]
    fn the_readout_names_the_range() {
        let s = session();
        let (head, _, rows, _) = readout(&s, 1).unwrap();
        assert_eq!(head, "Calls 18 to 34");
        assert_eq!(rows[0].0, "Peak tokens");
    }
}
