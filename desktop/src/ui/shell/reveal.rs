// Switching between light and dark from the top bar's moon and sun: the new
// theme grows as a circle from the button to the farthest corner of the
// window, and switching back shrinks the old one into the button.
//
// GPUI can only clip to rectangles, so the circle is not a mask. Instead the
// window is pictured just before the switch (on a Mac, GPUI renders its own
// last frame into a texture: no screen recording, no permission), the theme
// flips at once so the live window underneath is already the new one and
// stays clickable, and the picture is painted over it everywhere the old
// theme should still show. Each row of device pixels is a strip of the
// picture: going dark, the parts of the row left and right of the circle's
// chord; going light, the chord itself. One texture and a few thousand
// clipped quads a frame, which is nothing for the GPU. A hairline on the
// circle's edge hides the one-pixel steps.
//
// A second press mid-sweep pictures the window again (half old, half new),
// flips back, and runs the other way from the radius it had reached, so a
// reversal never jumps.
//
// Where there is no picture to be had (Linux, Windows), a disc of the new
// page colour grows over the old theme, the theme flips once the disc covers
// the window, and the disc fades into the new content.

use super::Shell;
use crate::theme;
use crate::ui::motion;
use gpui::{
    App, Bounds, Context, Corners, Edges, Hsla, IntoElement, Pixels, Point, RenderImage, Rgba, Window, canvas, fill, point,
    prelude::*, px, size, transparent_black,
};
use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::time::{Duration, Instant};

thread_local! {
    /// Where the moon/sun button was last drawn, in window coordinates: the
    /// switch starts from its centre.
    static ANCHOR: Cell<Option<Bounds<Pixels>>> = const { Cell::new(None) };
    /// The sweep under way, if any.
    static SWEEP: RefCell<Option<Sweep>> = const { RefCell::new(None) };
}

enum Cover {
    /// The window as it was, painted outside the circle (going dark) or
    /// inside it (going light).
    Picture(Arc<RenderImage>),
    /// No picture: a disc of the new page colour. `dark` is the theme it
    /// brings; it is applied once the disc covers the window, then the disc
    /// fades over `motion::reveal::HANDOVER`.
    Disc { color: Rgba, dark: bool, covered: Option<Instant> },
    /// A disc shrinking back because it was pressed again before it covered
    /// the window: nothing has changed underneath.
    Retreat { color: Rgba },
}

struct Sweep {
    cover: Cover,
    /// The picture shows inside the circle rather than outside it.
    inside: bool,
    center: Point<Pixels>,
    from: f32,
    to: f32,
    duration: Duration,
    /// Set by the first frame that draws it, so the time spent picturing the
    /// window is never taken out of the sweep.
    start: Option<Instant>,
    /// When each frame was drawn and how long drawing the sweep took in it.
    frames: Vec<(Instant, Duration)>,
}

impl Sweep {
    fn progress(&self, now: Instant) -> f32 {
        let Some(start) = self.start else { return 0. };
        (now.duration_since(start).as_secs_f32() / self.duration.as_secs_f32()).min(1.)
    }

    fn radius(&self, now: Instant) -> f32 {
        self.from + (self.to - self.from) * motion::ease_out(self.progress(now))
    }
}

impl Shell {
    /// Drawn inside the toggle, so the button's bounds are known to the switch.
    pub(super) fn reveal_anchor(&self) -> impl IntoElement {
        canvas(|bounds, _, _| ANCHOR.with(|a| a.set(Some(bounds))), |_, _, _, _| {}).absolute().size_full()
    }

    pub(super) fn switch_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let to_dark = !theme::is_dark();
        let previous = SWEEP.with(|s| s.borrow_mut().take());
        if motion::reduced(cx) {
            if let Some(Sweep { cover: Cover::Picture(img), .. }) = previous {
                let _ = window.drop_image(img);
            }
            crate::ui::appearance::choose(to_dark, cx);
            return;
        }
        let vp = window.viewport_size();
        let (w, h) = (f32::from(vp.width), f32::from(vp.height));
        let center = ANCHOR
            .with(|a| a.get())
            .map(|b| b.center())
            .unwrap_or_else(|| point(px(w - 40.), px(27.)));
        let (cx0, cy0) = (f32::from(center.x), f32::from(center.y));
        let full = [(0., 0.), (w, 0.), (0., h), (w, h)]
            .iter()
            .map(|(x, y)| ((x - cx0) * (x - cx0) + (y - cy0) * (y - cy0)).sqrt())
            .fold(0., f32::max);
        let now = Instant::now();

        // Where the circle is now, if one is moving.
        let mut current = previous.as_ref().map(|s| s.radius(now));
        match previous {
            Some(Sweep { cover: Cover::Picture(img), .. }) => {
                let _ = window.drop_image(img);
            }
            // Pressed again before the disc covered the window: nothing has
            // flipped yet, so the disc just goes back into the button.
            Some(Sweep { cover: Cover::Disc { color, covered: None, .. }, .. }) => {
                let r = current.unwrap_or(0.);
                let sweep = Sweep {
                    cover: Cover::Retreat { color },
                    inside: true,
                    center,
                    from: r,
                    to: 0.,
                    duration: share(r, full),
                    start: None,
                    frames: Vec::new(),
                };
                SWEEP.with(|s| *s.borrow_mut() = Some(sweep));
                window.refresh();
                return;
            }
            // A disc already handing over, or one retreating: start afresh.
            Some(_) => current = None,
            None => {}
        }

        let (from, to) = (current.unwrap_or(if to_dark { 0. } else { full }), if to_dark { full } else { 0. });
        let sweep = match picture(window) {
            Some(img) => {
                crate::ui::appearance::choose(to_dark, cx);
                Sweep {
                    cover: Cover::Picture(img),
                    inside: !to_dark,
                    center,
                    from,
                    to,
                    duration: share((to - from).abs(), full),
                    start: None,
                    frames: Vec::new(),
                }
            }
            None => {
                let color = if to_dark { theme::K3.canvas } else { theme::LIGHT.canvas };
                Sweep {
                    cover: Cover::Disc { color, dark: to_dark, covered: None },
                    inside: true,
                    center,
                    from: 0.,
                    to: full,
                    duration: motion::reveal::SWEEP,
                    start: None,
                    frames: Vec::new(),
                }
            }
        };
        SWEEP.with(|s| *s.borrow_mut() = Some(sweep));
        window.refresh();
    }
}

/// The time a sweep over `distance` takes: the full sweep's speed, but never
/// shorter than its floor.
fn share(distance: f32, full: f32) -> Duration {
    let f = if full > 0. { (distance / full).clamp(motion::reveal::MIN_SHARE, 1.) } else { 1. };
    motion::reveal::SWEEP.mul_f32(f)
}

/// The window's last frame as an image GPUI can paint.
#[cfg(target_os = "macos")]
fn picture(window: &mut Window) -> Option<Arc<RenderImage>> {
    // KUNAI_REVEAL=solid takes the no-picture path, should picturing ever
    // misbehave on some Mac.
    if std::env::var("KUNAI_REVEAL").is_ok_and(|v| v == "solid") {
        return None;
    }
    let t = Instant::now();
    let mut img = match window.render_to_image() {
        Ok(img) => img,
        Err(e) => {
            eprintln!("kunai: could not picture the window for the theme switch: {e:#}");
            return None;
        }
    };
    // GPUI keeps image pixels in BGRA; the picture comes back as RGBA.
    for p in img.chunks_exact_mut(4) {
        p.swap(0, 2);
    }
    let (w, h) = img.dimensions();
    if std::env::var_os("KUNAI_REVEAL_LOG").is_some() {
        eprintln!("kunai: reveal: pictured {w}x{h} in {:?}", t.elapsed());
    }
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(img)])))
}

/// Elsewhere there is no picture, except a stand-in from disk for checking
/// the sweep on a machine that cannot take one: KUNAI_REVEAL_PICTURE, a
/// screenshot path with `%s` where the theme being left goes ("light", "dark").
#[cfg(not(target_os = "macos"))]
fn picture(_window: &mut Window) -> Option<Arc<RenderImage>> {
    let path = std::env::var("KUNAI_REVEAL_PICTURE").ok()?.replace("%s", if theme::is_dark() { "dark" } else { "light" });
    let mut img = image::open(path).ok()?.to_rgba8();
    for p in img.chunks_exact_mut(4) {
        p.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(img)])))
}

/// The layer the sweep is drawn on: the whole window, over everything, and
/// never in the way of a click.
pub(super) fn overlay() -> impl IntoElement {
    canvas(|_, _, _| (), |bounds, _, window, cx| paint(bounds, window, cx)).absolute().top_0().left_0().size_full()
}

fn paint(bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    SWEEP.with(|cell| {
        let mut slot = cell.borrow_mut();
        let Some(sweep) = slot.as_mut() else { return };
        let began = Instant::now();
        sweep.start.get_or_insert(began);
        let t = sweep.progress(began);
        let r = sweep.radius(began);
        let done = match &mut sweep.cover {
            Cover::Picture(img) => {
                if t < 1. {
                    let img = img.clone();
                    strips(bounds, &img, sweep.center, r, sweep.inside, window);
                    edge(sweep.center, r, window);
                }
                t >= 1.
            }
            Cover::Retreat { color } => {
                if t < 1. {
                    disc(sweep.center, r, *color, window);
                }
                t >= 1.
            }
            Cover::Disc { color, dark, covered } => {
                if covered.is_none() && t >= 1. {
                    *covered = Some(began);
                    let dark = *dark;
                    cx.defer(move |cx| crate::ui::appearance::choose(dark, cx));
                    window.request_animation_frame();
                }
                match covered {
                    None => {
                        disc(sweep.center, r, *color, window);
                        false
                    }
                    // Covered and flipped: the page colour fades off the new content.
                    Some(c) => {
                        let f = (began.duration_since(*c).as_secs_f32() / motion::reveal::HANDOVER.as_secs_f32()).min(1.);
                        window.paint_quad(fill(bounds, Rgba { a: 1. - motion::ease_in(f), ..*color }));
                        f >= 1.
                    }
                }
            }
        };
        sweep.frames.push((began, began.elapsed()));
        if done {
            if let Some(s) = slot.take() {
                report(&s.frames);
                if let Cover::Picture(img) = s.cover {
                    let _ = window.drop_image(img);
                }
            }
        } else {
            window.request_animation_frame();
        }
    });
}

/// The picture everywhere the old theme still shows, one strip per row of
/// device pixels.
fn strips(bounds: Bounds<Pixels>, img: &Arc<RenderImage>, center: Point<Pixels>, r: f32, inside: bool, window: &mut Window) {
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let (cx, cy) = (f32::from(center.x), f32::from(center.y));
    let step = 1. / window.scale_factor();
    let mut put = |x0: f32, y0: f32, x1: f32, y1: f32| {
        let (x0, x1) = (x0.max(0.), x1.min(w));
        if x1 - x0 <= 0. || y1 - y0 <= 0. {
            return;
        }
        let b = Bounds { origin: point(px(x0), px(y0)), size: size(px(x1 - x0), px(y1 - y0)) };
        let _ = window.paint_image(b, bounds, Corners::default(), img.clone(), 0, false);
    };
    // Rows the circle does not reach are whole strips (or nothing).
    let top = ((cy - r) / step).floor().max(0.) * step;
    let bottom = (((cy + r) / step).ceil() * step).min(h);
    if !inside {
        put(0., 0., w, top);
        put(0., bottom, w, h);
    }
    let mut y = top;
    while y < bottom {
        let dy = y + step / 2. - cy;
        if dy.abs() >= r {
            if !inside {
                put(0., y, w, y + step);
            }
        } else {
            let half = (r * r - dy * dy).sqrt();
            if inside {
                put(cx - half, y, cx + half, y + step);
            } else {
                put(0., y, cx - half, y + step);
                put(cx + half, y, w, y + step);
            }
        }
        y += step;
    }
}

/// A hairline on the circle, which turns the one-pixel steps of the strips
/// into an edge.
fn edge(center: Point<Pixels>, r: f32, window: &mut Window) {
    if r < 1. {
        return;
    }
    let ink = Hsla { h: 0., s: 0., l: 0.5, a: motion::reveal::EDGE_ALPHA };
    let b = Bounds { origin: point(center.x - px(r), center.y - px(r)), size: size(px(2. * r), px(2. * r)) };
    let mut q = fill(b, transparent_black()).corner_radii(Corners::all(px(r)));
    q.border_widths = Edges::all(px(1.));
    q.border_color = ink;
    window.paint_quad(q);
}

fn disc(center: Point<Pixels>, r: f32, color: Rgba, window: &mut Window) {
    if r < 0.5 {
        return;
    }
    let b = Bounds { origin: point(center.x - px(r), center.y - px(r)), size: size(px(2. * r), px(2. * r)) };
    window.paint_quad(fill(b, color).corner_radii(Corners::all(px(r))));
}

/// How smooth it was, for KUNAI_REVEAL_LOG: frame intervals and the time the
/// sweep itself took to draw.
fn report(frames: &[(Instant, Duration)]) {
    if std::env::var_os("KUNAI_REVEAL_LOG").is_none() || frames.len() < 2 {
        return;
    }
    let gaps: Vec<f32> = frames.windows(2).map(|w| w[1].0.duration_since(w[0].0).as_secs_f32() * 1000.).collect();
    let avg = gaps.iter().sum::<f32>() / gaps.len() as f32;
    let max = gaps.iter().copied().fold(0., f32::max);
    let mut sorted = gaps.clone();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let p95 = sorted[((sorted.len() as f32 * 0.95) as usize).min(sorted.len() - 1)];
    let draw_max = frames.iter().map(|f| f.1.as_secs_f32() * 1000.).fold(0., f32::max);
    let draw_avg = frames.iter().map(|f| f.1.as_secs_f32() * 1000.).sum::<f32>() / frames.len() as f32;
    eprintln!(
        "kunai: reveal: {} frames, interval avg {avg:.2}ms p95 {p95:.2}ms max {max:.2}ms; drawing the sweep avg {draw_avg:.2}ms max {draw_max:.2}ms",
        frames.len()
    );
}
