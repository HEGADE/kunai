// The left half of the sheet: this computer and the new machine as two
// tiles on a warm panel, joined by a curve that says how far along things
// are. Dashed while nothing is reached, clay with a dot travelling along it
// while work is under way, and ink once the two are linked, when the new
// machine gets its check. A line of serif under it says one thing.
//
// Pure drawing from the state it is handed; the timings are motion.rs's.

use super::parts::{SOFT, color};
use crate::assets::icon;
use crate::theme;
use crate::ui::motion;
use gpui::{
    Animation, AnimationExt, AnyElement, App, BoxShadow, Bounds, FontWeight, Hsla, PathBuilder, Pixels, Point, Window, canvas, div,
    ease_in_out, hsla, linear_color_stop, linear_gradient, point, prelude::*, px, rgb, rgba, svg,
};

pub const WIDTH: f32 = 340.;

/// The curve's ends and handles, in the panel's own pixels (the design's
/// `M118 168 C 170 168, 170 318, 222 318`).
const P0: (f32, f32) = (118., 168.);
const C1: (f32, f32) = (170., 168.);
const C2: (f32, f32) = (170., 318.);
const P3: (f32, f32) = (222., 318.);

const HERE: (f32, f32) = (22., 132.);
const THERE: (f32, f32) = (222., 282.);
const TILE_W: f32 = 96.;
const TILE_H: f32 = 72.;

const QUIET_LINE: u32 = 0xd8cdbd;
const EMPTY_EDGE: u32 = 0xd2c6b4;
const EMPTY_PLUS: u32 = 0xc2b6a4;
const CAPTION: u32 = 0x8a7d6b;
const PANEL_MID: u32 = 0xefe3d2;
const OK: u32 = 0x3d8a52;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Line {
    /// Nothing typed or tried yet.
    Dashed,
    /// Being set up: a plain light line.
    Quiet,
    /// Work under way: clay, with a dot travelling along it.
    Working,
    /// Linked: ink, filling in once.
    Linked,
}

pub struct Art {
    pub line: Line,
    /// The new machine has been reached: a tile with a machine in it, not "+".
    pub reached: bool,
    /// Every step done: the check.
    pub done: bool,
    pub there: String,
    pub caption: &'static str,
}

/// A point on the curve at `t` (0 at this computer, 1 at the new machine).
pub fn at(t: f32) -> (f32, f32) {
    let u = 1. - t;
    let b = |a: f32, b: f32, c: f32, d: f32| u * u * u * a + 3. * u * u * t * b + 3. * u * t * t * c + t * t * t * d;
    (b(P0.0, C1.0, C2.0, P3.0), b(P0.1, C1.1, C2.1, P3.1))
}

fn pt(o: Point<Pixels>, p: (f32, f32)) -> Point<Pixels> {
    point(o.x + px(p.0), o.y + px(p.1))
}

/// The curve from 0 to `upto`, as short straight steps.
fn stroke(window: &mut Window, b: Bounds<Pixels>, upto: f32, width: f32, dash: bool, c: gpui::Rgba) {
    if upto <= 0. {
        return;
    }
    let steps = (64. * upto).ceil().max(2.) as usize;
    let mut path = PathBuilder::stroke(px(width));
    if dash {
        path = path.dash_array(&[px(4.), px(5.)]);
    }
    path.move_to(pt(b.origin, at(0.)));
    for i in 1..=steps {
        path.line_to(pt(b.origin, at(upto * i as f32 / steps as f32)));
    }
    if let Ok(p) = path.build() {
        window.paint_path(p, c);
    }
}

fn dot(window: &mut Window, b: Bounds<Pixels>, t: f32) {
    let (x, y) = at(t);
    for (r, c) in [(13., rgba(0xc9644226)), (6., theme::calm().accent)] {
        let mut path = PathBuilder::fill();
        let c0 = point(b.origin.x + px(x + r), b.origin.y + px(y));
        let c1 = point(b.origin.x + px(x - r), b.origin.y + px(y));
        path.move_to(c0);
        path.arc_to(point(px(r), px(r)), px(0.), false, true, c1);
        path.arc_to(point(px(r), px(r)), px(0.), false, true, c0);
        path.close();
        if let Ok(p) = path.build() {
            window.paint_path(p, c);
        }
    }
}

/// The curve as it stands, for `line`, at `phase` of its motion: where the
/// dot is (Working) or how far the ink has filled (Linked).
fn curve(line: Line, phase: f32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |b, _, window, _| {
            let t = theme::calm();
            match line {
                Line::Dashed => stroke(window, b, 1., 1.6, true, color(QUIET_LINE)),
                Line::Quiet => stroke(window, b, 1., 1.6, false, color(QUIET_LINE)),
                Line::Working => {
                    stroke(window, b, 1., 1.6, false, t.accent);
                    dot(window, b, phase);
                }
                Line::Linked => {
                    stroke(window, b, 1., 1.6, false, color(QUIET_LINE));
                    stroke(window, b, phase, 1.6, false, color(super::parts::INK));
                }
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .w(px(WIDTH))
    .h(px(500.))
}

fn tile_shadow() -> Vec<BoxShadow> {
    let warm = |a: f32| -> Hsla { hsla(30. / 360., 0.38, 0.16, a) };
    vec![
        BoxShadow { color: warm(0.10), offset: point(px(0.), px(1.)), blur_radius: px(2.), spread_radius: px(0.), inset: false },
        BoxShadow { color: warm(0.25), offset: point(px(0.), px(10.)), blur_radius: px(24.), spread_radius: px(-8.), inset: false },
    ]
}

fn machine_icon() -> impl IntoElement {
    svg().path(icon("laptop")).size(px(30.)).flex_none().text_color(rgb(SOFT))
}

fn tile(at: (f32, f32), filled: bool) -> gpui::Div {
    let d = div().absolute().left(px(at.0)).top(px(at.1)).w(px(TILE_W)).h(px(TILE_H)).rounded(px(14.)).flex().items_center().justify_center();
    if filled {
        d.bg(rgb(0xfffdf9)).shadow(tile_shadow()).child(machine_icon())
    } else {
        d.shadow(vec![BoxShadow {
            color: rgb(EMPTY_EDGE).into(),
            offset: point(px(0.), px(0.)),
            blur_radius: px(0.),
            spread_radius: px(1.5),
            inset: true,
        }])
        .child(svg().path(icon("plus")).size(px(26.)).flex_none().text_color(rgb(EMPTY_PLUS)))
    }
}

fn caption_label(at: (f32, f32), text: String) -> gpui::Div {
    div()
        .absolute()
        .left(px(at.0 - 12.))
        .top(px(at.1 + TILE_H + 10.))
        .w(px(TILE_W + 24.))
        .flex()
        .justify_center()
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(SOFT))
        .child(text)
}

/// The green check on the new machine's corner, `scale` of its size.
fn check(scale: f32) -> impl IntoElement {
    let s = 24. * scale;
    let (cx, cy) = (THERE.0 + TILE_W + 8. - 12., THERE.1 - 8. + 12.);
    div()
        .absolute()
        .left(px(cx - s / 2.))
        .top(px(cy - s / 2.))
        .size(px(s))
        .rounded_full()
        .bg(rgb(OK))
        .shadow(vec![BoxShadow { color: rgb(PANEL_MID).into(), offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(3.), inset: false }])
        .flex()
        .items_center()
        .justify_center()
        .child(svg().path(icon("check")).size(px(13. * scale)).flex_none().text_color(rgb(0xffffff)))
}

/// What this computer is called on its tile.
pub fn here_name() -> &'static str {
    if cfg!(target_os = "macos") { "This Mac" } else { "This computer" }
}

pub fn render(a: Art, cx: &App) -> AnyElement {
    let still = motion::reduced(cx);
    let line: AnyElement = match a.line {
        Line::Working if !still => div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .with_animation("am-travel", Animation::new(motion::addmachine::TRAVEL).repeat().with_easing(ease_in_out), move |d, t| {
                d.child(curve(Line::Working, t))
            })
            .into_any_element(),
        Line::Linked if !still => div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .with_animation("am-fill", Animation::new(motion::addmachine::FILL).with_easing(ease_in_out), move |d, t| {
                d.child(curve(Line::Linked, t))
            })
            .into_any_element(),
        // Still: the dot rests halfway, the ink is all in.
        l => curve(l, if l == Line::Working { 0.5 } else { 1. }).into_any_element(),
    };
    let check_el: Option<AnyElement> = a.done.then(|| {
        if still {
            check(1.).into_any_element()
        } else {
            let fill = motion::addmachine::FILL.as_secs_f32();
            let total = motion::addmachine::FILL + motion::addmachine::POP;
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .with_animation("am-pop", Animation::new(total), move |d, t| {
                    // Waits for the ink to arrive, then grows in.
                    let at = t * total.as_secs_f32();
                    let p = ((at - fill) / motion::addmachine::POP.as_secs_f32()).max(0.);
                    let s = motion::addmachine::pop(p);
                    if s <= 0.01 { d } else { d.child(check(s)) }
                })
                .into_any_element()
        }
    });
    div()
        .relative()
        .w(px(WIDTH))
        .flex_none()
        .min_h(px(500.))
        .rounded_l(px(22.))
        .bg(linear_gradient(150., linear_color_stop(rgb(0xf6ede1), 0.), linear_color_stop(rgb(0xe8d9c4), 1.)))
        .child(line)
        .child(tile(HERE, true))
        .child(caption_label(HERE, here_name().into()))
        .child(tile(THERE, a.reached))
        .child(caption_label(THERE, a.there))
        .children(check_el)
        .child(
            div()
                .absolute()
                .left(px(32.))
                .right(px(32.))
                .bottom(px(30.))
                .font_family(theme::SERIF)
                .italic()
                .text_size(px(13.))
                .line_height(px(19.5))
                .text_color(rgb(CAPTION))
                .child(a.caption),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_curve_runs_from_one_tile_to_the_other() {
        assert_eq!(at(0.), P0);
        assert_eq!(at(1.), P3);
        // Halfway is the design's dot: (170, 243).
        let (x, y) = at(0.5);
        assert!((x - 170.).abs() < 0.01 && (y - 243.).abs() < 0.01, "{x},{y}");
        assert!(motion::addmachine::pop(1.) > 0.99 && motion::addmachine::pop(1.) < 1.01);
        assert!(motion::addmachine::pop(0.7) > 1.);
    }
}
