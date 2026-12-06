// What is selected while pointing, as pure rules over rectangles so every one
// of them is a unit test.
//
// Pointing picks the frontmost window under the pointer. Scrolling walks a
// chain from there: each step is the next larger window that holds the one
// before, and the last step is the whole screen. Dragging selects an area of
// its own instead, and a click holds whatever is selected so the pointer can
// move off it (to the card, or out of the way) without losing it.

use kunai_capture::{Rect, Target};

/// One thing that can be selected.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub rect: Rect,
    /// What the label calls it.
    pub label: String,
    pub kind: Kind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Window,
    Screen,
    Area,
}

/// A window's label: its app, and its title when it has one worth adding.
pub fn label_of(t: &Target) -> String {
    let app = t.app.trim();
    let title = t.title.trim();
    match (app.is_empty(), title.is_empty()) {
        (false, false) if title != app => format!("{app} \u{b7} {title}"),
        (false, _) => app.to_string(),
        (true, false) => title.to_string(),
        (true, true) => "Window".to_string(),
    }
}

/// How far a window may poke out of another and still count as inside it:
/// a window's shadow or a rounding of its frame must not break the chain.
const SLACK: f32 = 2.;

fn inside(inner: &Rect, outer: &Rect) -> bool {
    inner.x >= outer.x - SLACK
        && inner.y >= outer.y - SLACK
        && inner.x + inner.w <= outer.x + outer.w + SLACK
        && inner.y + inner.h <= outer.y + outer.h + SLACK
}

/// The chain under the point, smallest first: the frontmost window there,
/// each larger window holding the step before it, then the whole screen.
/// A point over no window gives the screen alone.
pub fn chain(targets: &[Target], x: f32, y: f32, screen: Rect) -> Vec<Choice> {
    let mut out = Vec::new();
    if let Some(first) = targets.iter().find(|t| t.rect.contains(x, y)) {
        out.push(Choice { rect: first.rect, label: label_of(first), kind: Kind::Window });
        let mut holders: Vec<&Target> =
            targets.iter().filter(|t| t.id != first.id && t.rect.area() > first.rect.area() && inside(&first.rect, &t.rect)).collect();
        holders.sort_by(|a, b| a.rect.area().total_cmp(&b.rect.area()));
        for t in holders {
            let last = out.last().map(|c| c.rect).unwrap_or(first.rect);
            // Each step must hold the one before, or widening would jump
            // sideways onto a window that merely also holds the first.
            if inside(&last, &t.rect) && t.rect.area() > last.area() {
                out.push(Choice { rect: t.rect, label: label_of(t), kind: Kind::Window });
            }
        }
    }
    // A window as large as the screen is the screen: no second step for it.
    if out.last().is_none_or(|c| !inside(&screen, &c.rect)) {
        out.push(Choice { rect: screen, label: "Whole screen".into(), kind: Kind::Screen });
    }
    out
}

/// A drag from one corner to the other, either way round, kept on screen.
pub fn area(from: (f32, f32), to: (f32, f32), screen: Rect) -> Rect {
    let x0 = from.0.min(to.0).max(screen.x);
    let y0 = from.1.min(to.1).max(screen.y);
    let x1 = from.0.max(to.0).min(screen.x + screen.w);
    let y1 = from.1.max(to.1).min(screen.y + screen.h);
    Rect { x: x0, y: y0, w: (x1 - x0).max(0.), h: (y1 - y0).max(0.) }
}

/// A press that moved less than this is a click, not a drag.
pub const DRAG_FROM: f32 = 5.;
/// An area smaller than this on either side is a slip, not a selection.
pub const MIN_AREA: f32 = 12.;

/// Turns wheel movement into whole steps, so a trackpad's stream of small
/// deltas moves one window at a time rather than racing to the screen.
#[derive(Default, Debug)]
pub struct Wheel {
    acc: f32,
}

/// Pixels of wheel travel per step.
pub const WHEEL_STEP: f32 = 48.;

impl Wheel {
    /// Feeds one wheel delta (positive is away from the person, which
    /// widens) and returns how many steps to take: positive widens.
    pub fn feed(&mut self, dy: f32) -> i32 {
        // A change of direction starts afresh, so turning back is immediate.
        if dy.signum() != self.acc.signum() && self.acc != 0. {
            self.acc = 0.;
        }
        self.acc += dy;
        let steps = (self.acc / WHEEL_STEP).trunc();
        self.acc -= steps * WHEEL_STEP;
        steps as i32
    }
}

/// `level` moved by `steps` and kept on a chain of `len`.
pub fn step(level: usize, steps: i32, len: usize) -> usize {
    let top = len.saturating_sub(1) as i64;
    (level as i64 + steps as i64).clamp(0, top) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(id: u64, app: &str, x: f32, y: f32, w: f32, h: f32) -> Target {
        Target { id, app: app.into(), title: String::new(), rect: Rect { x, y, w, h } }
    }
    const SCREEN: Rect = Rect { x: 0., y: 0., w: 1000., h: 800. };

    #[test]
    fn widening_goes_from_the_window_under_the_pointer_to_the_screen() {
        // Front to back: a player inside a browser, and an editor beside it.
        let targets = vec![t(1, "Player", 100., 100., 300., 200.), t(2, "Editor", 500., 100., 400., 600.), t(3, "Browser", 50., 50., 900., 700.)];
        let c = chain(&targets, 150., 150., SCREEN);
        let names: Vec<&str> = c.iter().map(|c| c.label.as_str()).collect();
        assert_eq!(names, ["Player", "Browser", "Whole screen"]);
        // The editor does not hold the player, so it is never a step.
        let c = chain(&targets, 600., 600., SCREEN);
        let names: Vec<&str> = c.iter().map(|c| c.label.as_str()).collect();
        assert_eq!(names, ["Editor", "Browser", "Whole screen"]);
    }

    #[test]
    fn nothing_under_the_pointer_is_the_whole_screen() {
        let c = chain(&[t(1, "Player", 100., 100., 50., 50.)], 900., 700., SCREEN);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].kind, Kind::Screen);
    }

    #[test]
    fn a_full_screen_window_is_not_followed_by_the_screen_again() {
        let c = chain(&[t(1, "Video", 0., 0., 1000., 800.)], 10., 10., SCREEN);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].label, "Video");
    }

    #[test]
    fn the_frontmost_window_wins_where_two_overlap() {
        let targets = vec![t(1, "Front", 0., 0., 200., 200.), t(2, "Back", 100., 100., 300., 300.)];
        assert_eq!(chain(&targets, 150., 150., SCREEN)[0].label, "Front");
    }

    #[test]
    fn a_drag_either_way_is_the_same_area_and_stays_on_screen() {
        let a = area((300., 200.), (100., 50.), SCREEN);
        assert_eq!(a, Rect { x: 100., y: 50., w: 200., h: 150. });
        assert_eq!(area((100., 50.), (300., 200.), SCREEN), a);
        let off = area((900., 700.), (1200., 900.), SCREEN);
        assert_eq!(off, Rect { x: 900., y: 700., w: 100., h: 100. });
    }

    #[test]
    fn the_wheel_moves_one_step_per_notch_and_turns_back_at_once() {
        let mut w = Wheel::default();
        assert_eq!(w.feed(20.), 0);
        assert_eq!(w.feed(30.), 1);
        assert_eq!(w.feed(-10.), 0, "turning back drops what was gathered the other way");
        assert_eq!(w.feed(-40.), -1);
        assert_eq!(w.feed(200.), 4);
        assert_eq!(step(0, 4, 3), 2);
        assert_eq!(step(2, -5, 3), 0);
        assert_eq!(step(0, 1, 0), 0);
    }

    #[test]
    fn a_label_names_the_app_and_its_title() {
        let mut w = t(1, "Video", 0., 0., 1., 1.);
        assert_eq!(label_of(&w), "Video");
        w.title = "Ring buffers, explained".into();
        assert_eq!(label_of(&w), "Video \u{b7} Ring buffers, explained");
        w.app.clear();
        assert_eq!(label_of(&w), "Ring buffers, explained");
    }
}
