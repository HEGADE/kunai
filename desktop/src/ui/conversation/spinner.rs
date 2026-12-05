// The mockup's spinner: a soft 2px ring with a quarter of it in a strong
// colour, turning. GPUI borders take one colour, so it is painted as a path.

use gpui::{
    Animation, AnimationExt, App, ElementId, IntoElement, PathBuilder, Pixels, RenderOnce, Rgba, Styled, Window,
    canvas, div, point, prelude::*, px,
};
use std::f32::consts::TAU;
use std::time::Duration;

#[derive(IntoElement)]
pub struct Spinner {
    id: ElementId,
    size: Pixels,
    ring: Rgba,
    arc: Rgba,
}

impl Spinner {
    pub fn new(id: impl Into<ElementId>, ring: Rgba, arc: Rgba) -> Self {
        Self { id: id.into(), size: px(14.), ring, arc }
    }

    /// The same spinner at another size (the sidebar's status squares want 11px).
    pub fn sized(mut self, size: f32) -> Self {
        self.size = px(size);
        self
    }
}

#[derive(IntoElement)]
struct Frame {
    size: Pixels,
    ring: Rgba,
    arc: Rgba,
    turn: f32,
}

impl RenderOnce for Frame {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let Frame { size, ring, arc, turn } = self;
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let stroke = px(2.);
                let r = (size - stroke) / 2.;
                let c = point(bounds.origin.x + size / 2., bounds.origin.y + size / 2.);
                let at = |a: f32| point(c.x + r * a.cos(), c.y + r * a.sin());
                let radii = point(r, r);

                let mut full = PathBuilder::stroke(stroke);
                full.move_to(at(0.));
                full.arc_to(radii, px(0.), false, true, at(TAU / 2.));
                full.arc_to(radii, px(0.), false, true, at(0.));
                if let Ok(p) = full.build() {
                    window.paint_path(p, ring);
                }

                let start = turn * TAU - TAU / 4.;
                let mut quarter = PathBuilder::stroke(stroke);
                quarter.move_to(at(start));
                quarter.arc_to(radii, px(0.), false, true, at(start + TAU / 4.));
                if let Ok(p) = quarter.build() {
                    window.paint_path(p, arc);
                }
            },
        )
        .size(size)
    }
}

impl RenderOnce for Spinner {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let Spinner { id, size, ring, arc } = self;
        div().flex_none().size(size).child(
            Frame { size, ring, arc, turn: 0. }.with_animation(
                id,
                // 30 frames a second is smooth for a 14px ring and halves the
                // re-renders a 60 Hz spinner would cause.
                Animation::new(Duration::from_millis(800)).repeat().with_max_fps(30.),
                |mut f, delta| {
                    f.turn = delta;
                    f
                },
            ),
        )
    }
}
