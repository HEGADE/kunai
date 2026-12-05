// Where the panel opens. The first time, centred and hung from the upper
// third, where the eye already is when somebody reaches for a shortcut.
// After the panel has been dragged somewhere, it opens there again for the
// rest of the app's run: somebody who moved it out of the way of what they
// were watching wants it out of the way the next time too.
//
// The place is remembered with the display it was on and is checked against
// that display's bounds, which are in the same coordinates as a window's
// origin on every platform (measured from that display's corner on a Mac,
// from the whole desktop's on X11). A display that has gone (a laptop
// unplugged from its monitor) forgets the place, and a place that would hang
// the panel off the edge of a smaller display is pulled back onto it.

use super::{WINDOW_H, WINDOW_W};
use gpui::{App, Bounds, DisplayId, Pixels, Point, Size, point, px, size};
use std::cell::Cell;

thread_local! {
    static LAST: Cell<Option<(Point<Pixels>, Option<DisplayId>)>> = const { Cell::new(None) };
}

/// Records where the panel is as it closes.
pub fn remember(origin: Point<Pixels>, display: Option<DisplayId>) {
    LAST.with(|l| l.set(Some((origin, display))));
}

/// The bounds and display to open the panel with.
pub fn opening(cx: &App) -> (Bounds<Pixels>, Option<DisplayId>) {
    let panel = size(px(WINDOW_W), px(WINDOW_H));
    if let Some((origin, display)) = LAST.with(|l| l.get()) {
        let screen = match display {
            Some(id) => cx.find_display(id),
            None => cx.primary_display(),
        };
        if let Some(screen) = screen {
            return (Bounds::new(keep_on(origin, panel, screen.bounds()), panel), display);
        }
    }
    let b = Bounds::centered(None, panel, cx);
    (Bounds::new(point(b.origin.x, (b.origin.y - px(120.)).max(px(40.))), b.size), None)
}

/// `origin` moved just enough that a window of `panel` size lies inside `screen`.
fn keep_on(origin: Point<Pixels>, panel: Size<Pixels>, screen: Bounds<Pixels>) -> Point<Pixels> {
    let clamp = |v: Pixels, lo: Pixels, room: Pixels| v.min(lo + room).max(lo);
    point(
        clamp(origin.x, screen.origin.x, screen.size.width - panel.width),
        clamp(origin.y, screen.origin.y, screen.size.height - panel.height),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_on_screen_is_kept_and_one_off_it_is_pulled_back() {
        let panel = size(px(700.), px(600.));
        let screen = Bounds::new(point(px(0.), px(0.)), size(px(1440.), px(900.)));
        assert_eq!(keep_on(point(px(300.), px(120.)), panel, screen), point(px(300.), px(120.)));
        // Dragged past the right and bottom edges of a display that has since shrunk.
        assert_eq!(keep_on(point(px(1300.), px(800.)), panel, screen), point(px(740.), px(300.)));
        assert_eq!(keep_on(point(px(-50.), px(-10.)), panel, screen), point(px(0.), px(0.)));
        // A second display to the right of the first keeps its own coordinates.
        let right = Bounds::new(point(px(1440.), px(0.)), size(px(1920.), px(1080.)));
        assert_eq!(keep_on(point(px(2000.), px(200.)), panel, right), point(px(2000.), px(200.)));
    }
}
