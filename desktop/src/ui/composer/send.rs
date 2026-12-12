// The one Send/Stop button, and how it moves. Pressing it gives a little (the
// fill insets to about 0.97 of itself and the glyph shrinks), on a spring, so
// letting go mid-press or pressing again carries on from where it was rather
// than restarting. When it turns from Send into Stop or back, the new glyph
// grows in from small, so the change is seen rather than swapped.
//
// Its few pieces of state (pressed, which glyph it showed last) live in the
// window's keyed state, not in the composer, so this stays one file.

use crate::assets::icon;
use crate::theme;
use crate::ui::motion;
use gpui::{
    AnimationExt as _, App, BoxShadow, ElementId, MouseButton, SpringAnimation, Stateful, Transformation, Window, div,
    point, prelude::*, px, rgba, size, svg,
};

/// The button's side.
const SIDE: f32 = 36.;

/// Which glyph the button showed, and how many times it has changed, so the
/// change animates once and a fresh button (a session opened) does not.
struct Glyph {
    stop: bool,
    changes: u64,
}

/// The button, unwired: the composer adds what a click does.
/// `listening`: the mic is held, so Send is dimmed (what is said is never
/// sent by itself) and does not press.
/// `astra`: the New session sheet's button, which is clay at rest as the
/// design draws it (a click with nothing to send still does nothing) and
/// carries the design's own arrow.
pub(super) fn button(stop: bool, enabled: bool, listening: bool, astra: bool, window: &mut Window, cx: &mut App) -> Stateful<gpui::Div> {
    let t = theme::calm();
    let pressed = window.use_keyed_state("send-pressed", cx, |_, _| false);
    let glyph = window.use_keyed_state("send-glyph", cx, |_, _| Glyph { stop, changes: 0 });
    let changes = glyph.update(cx, |g, _| {
        if g.stop != stop {
            g.stop = stop;
            g.changes += 1;
        }
        g.changes
    });
    let down = *pressed.read(cx) && enabled && !listening;
    let inset = SIDE * (1. - motion::press::SCALE) / 2.;
    let fill = div()
        .absolute()
        .rounded(px(11.))
        .bg(if listening {
            theme::pick(super::voice::SEND_DIM, 0x4a2414)
        } else if astra {
            theme::astra().clay
        } else if enabled {
            t.accent
        } else {
            t.sunk
        })
        .when(enabled && !listening && !astra, |d| {
            d.shadow(vec![BoxShadow {
                color: rgba(0xc9644259).into(),
                offset: point(px(0.), px(2.)),
                blur_radius: px(6.),
                spread_radius: px(0.),
                inset: false,
            }])
        })
        .with_spring("send-fill", SpringAnimation::new(motion::spring::PRESS).to(if down { inset } else { 0. }), |d, i| {
            d.top(px(i)).left(px(i)).right(px(i)).bottom(px(i))
        });
    let mark = if stop {
        svg().path(icon("stop-fill")).size(px(13.)).text_color(t.on_accent)
    } else if astra {
        svg().path(icon("a-up-send")).size(px(22.)).text_color(t.on_accent)
    } else {
        svg().path(icon("arrow-up")).size(px(17.)).text_color(if enabled || listening { t.on_accent } else { t.text3 })
    };
    // The new glyph grows in from small (a fresh spring, keyed by the
    // change); the first one a button shows just appears.
    let target = if down { motion::press::ICON } else { 1. };
    let spring = SpringAnimation::new(motion::spring::TOGGLE).to(target);
    let spring = if changes == 0 { spring } else { spring.from(motion::press::SWAP_FROM) };
    let mark = mark.with_spring(ElementId::NamedInteger("send-mark".into(), changes), spring, |s, k| {
        s.with_transformation(Transformation::scale(size(k, k)))
    });
    let mark = if changes == 0 {
        mark.into_any_element()
    } else {
        div()
            .child(mark)
            .with_animation(ElementId::NamedInteger("send-swap".into(), changes), motion::arrive(motion::QUICK), |d, p| {
                d.opacity(p)
            })
            .into_any_element()
    };
    let (on_down, on_up, on_out) = (pressed.clone(), pressed.clone(), pressed);
    let set = |e: gpui::Entity<bool>, v: bool| {
        move |_: &gpui::MouseDownEvent, _: &mut Window, cx: &mut App| {
            e.update(cx, |p, cx| {
                *p = v;
                cx.notify();
            })
        }
    };
    let release = |e: gpui::Entity<bool>| {
        move |_: &gpui::MouseUpEvent, _: &mut Window, cx: &mut App| {
            e.update(cx, |p, cx| {
                if *p {
                    *p = false;
                    cx.notify();
                }
            })
        }
    };
    div()
        .id("send")
        .relative()
        .flex_none()
        .size(px(SIDE))
        .flex()
        .items_center()
        .justify_center()
        .when(enabled, |d| d.cursor_pointer())
        .child(fill)
        .child(mark)
        .on_mouse_down(MouseButton::Left, set(on_down, true))
        .on_mouse_up(MouseButton::Left, release(on_up))
        .on_mouse_up_out(MouseButton::Left, release(on_out))
}
