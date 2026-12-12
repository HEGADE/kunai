// A block inside the log that scrolls on its own: a command, a tool's output,
// a diff, a code block. Two things GPUI's own overflow_scroll got wrong here.
//
// The content was never wider than the box. A nowrap line inside a plain div
// is laid out at the div's width and simply painted past it, so the box
// measured nothing to scroll and a long command was cut off at the edge for
// good. The content now sits in a flex row as its own max-content width,
// stretched to at least the box so a diff row's colour still spans it.
//
// And the wheel went to both. GPUI's scroll listener never stops the event, so
// a box that could scroll moved together with the list it sits in, and a box
// with only sideways room turned a vertical wheel into a sideways one. Here the
// box takes the wheel only while it can move in that direction, and hands it
// back to the conversation at its ends or when it has nothing to scroll.

use gpui::{
    Div, InteractiveElement, ParentElement, Pixels, Point, ScrollHandle, SharedString, Stateful, Styled, Window, div,
    point, prelude::*, px,
};
use std::cell::RefCell;
use std::collections::HashMap;

thread_local! {
    // A row is rebuilt every frame, so where each box is scrolled to lives
    // here, keyed by the box's id. Rows are few and the ids are reused.
    static HANDLES: RefCell<HashMap<SharedString, ScrollHandle>> = RefCell::new(HashMap::new());
}

fn handle(id: &SharedString) -> ScrollHandle {
    HANDLES.with(|h| h.borrow_mut().entry(id.clone()).or_default().clone())
}

/// Where the box moves to for a wheel `delta` (pixels, positive towards the
/// start), given where it is and how far it can go (`max`, positive). A
/// vertical wheel with shift held scrolls sideways, as it does everywhere.
pub fn step(offset: Point<Pixels>, max: Point<Pixels>, delta: Point<Pixels>, shift: bool) -> Point<Pixels> {
    let delta = if shift && delta.x == px(0.) { point(delta.y, px(0.)) } else { delta };
    point((offset.x + delta.x).clamp(-max.x, px(0.)), (offset.y + delta.y).clamp(-max.y, px(0.)))
}

/// A box with id `id` around `content`, at most `max_h` tall when given.
pub fn scroll_box(id: impl Into<SharedString>, max_h: Option<f32>, content: impl IntoElement) -> Stateful<Div> {
    let id: SharedString = id.into();
    let h = handle(&id);
    let wheel = h.clone();
    div()
        .id(id)
        .track_scroll(&h)
        .overflow_hidden()
        .when_some(max_h, |d, m| d.max_h(px(m)))
        // items_start: a stretched child is exactly as tall as the box, which
        // leaves nothing to scroll vertically.
        .flex()
        .items_start()
        .child(div().flex_none().min_w_full().child(content))
        .on_scroll(move |ev, window: &mut Window, cx| {
            let delta = ev.delta.pixel_delta(window.line_height());
            let from = wheel.offset();
            let to = step(from, wheel.max_offset(), delta, ev.modifiers.shift);
            if to != from {
                wheel.set_offset(to);
                window.refresh();
                cx.stop_propagation();
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: f32, y: f32) -> Point<Pixels> {
        point(px(x), px(y))
    }

    #[test]
    fn the_box_takes_the_wheel_only_while_it_can_move() {
        // Room to scroll down: it moves.
        assert_eq!(step(p(0., 0.), p(0., 200.), p(0., -50.), false), p(0., -50.));
        // At its bottom, a wheel further down leaves it where it is, so the
        // caller hands the event on to the conversation.
        assert_eq!(step(p(0., -200.), p(0., 200.), p(0., -50.), false), p(0., -200.));
        // At its top, the same for a wheel up.
        assert_eq!(step(p(0., 0.), p(0., 200.), p(0., 50.), false), p(0., 0.));
        // Nothing to scroll vertically: a vertical wheel never turns sideways.
        assert_eq!(step(p(0., 0.), p(300., 0.), p(0., -50.), false), p(0., 0.));
    }

    #[test]
    fn sideways_comes_from_a_sideways_wheel_or_shift() {
        assert_eq!(step(p(0., 0.), p(300., 0.), p(-40., 0.), false), p(-40., 0.));
        assert_eq!(step(p(0., 0.), p(300., 0.), p(0., -40.), true), p(-40., 0.));
        assert_eq!(step(p(-290., 0.), p(300., 0.), p(-40., 0.), false), p(-300., 0.));
    }
}
