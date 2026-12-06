// Minimise, maximise and close on Windows.
//
// The main window draws its own top edge (its title bar is transparent, so
// the sidebar and the top bar run to the top of the window). A Mac keeps its
// three buttons and places them in the sidebar header; Windows hides its
// caption entirely, buttons included, so the app has to draw them, and to
// tell the system which part of the window is a title bar to drag by.
//
// Each button names its window control area, so the system itself minimises,
// maximises (with snap layouts on hover) and closes, rather than the app
// imitating it. A button occludes what is under it, or the top bar's drag
// area would be found first and every click on one would start a move.
//
// The marks are drawn, never typed: the icon font Windows would use is not
// guaranteed to be the one installed, and a missing glyph renders as tofu.

use crate::theme;
use gpui::{AnyElement, App, Div, Window, WindowControlArea, div, prelude::*, px, rgb, svg};

/// One button's width, Windows' own.
const BUTTON_W: f32 = 46.;
pub const HEIGHT: f32 = 36.;
/// How far from the window's right edge the buttons reach: what anything
/// drawn under them must keep clear of.
pub const RESERVE: f32 = 3. * BUTTON_W;

/// Whether this build draws them.
pub const SHOWN: bool = cfg!(target_os = "windows");

/// The three buttons, for the window's top-right corner. None where the
/// system draws its own.
pub fn render(window: &Window, _cx: &App) -> Option<AnyElement> {
    if !SHOWN {
        return None;
    }
    let max = window.is_maximized();
    Some(
        div()
            .id("window-controls")
            .absolute()
            .top_0()
            .right_0()
            .h(px(HEIGHT))
            .flex()
            .child(button("win-min", WindowControlArea::Min, false, minimise_mark()))
            .child(button("win-max", WindowControlArea::Max, false, if max { restore_mark() } else { maximise_mark() }))
            .child(button("win-close", WindowControlArea::Close, true, svg()
                .path(crate::assets::icon("x"))
                .size(px(15.))
                .text_color(theme::calm().text2)
                .group_hover("win-close", |s| s.text_color(rgb(0xffffff)))))
            .into_any_element(),
    )
}

fn button(id: &'static str, area: WindowControlArea, close: bool, mark: impl IntoElement) -> impl IntoElement {
    let t = theme::calm();
    div()
        .id(id)
        .occlude()
        .w(px(BUTTON_W))
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .when(close, |d| d.group("win-close"))
        .window_control_area(area)
        // Close turns the system's red, the one colour every Windows user
        // already reads as "this closes the window"; the others take the
        // app's own quiet hover.
        .hover(move |s| if close { s.bg(rgb(0xc42b1c)) } else { s.bg(t.sunk) })
        .child(mark)
}

fn line(w: f32, h: f32) -> Div {
    div().w(px(w)).h(px(h)).bg(theme::calm().text2)
}

fn minimise_mark() -> Div {
    line(10., 1.)
}

fn maximise_mark() -> Div {
    div().size(px(10.)).border_1().border_color(theme::calm().text2)
}

/// Two squares, the front one whole and the back one peeking out above and
/// to the right of it.
fn restore_mark() -> Div {
    let c = theme::calm().text2;
    div()
        .relative()
        .size(px(10.))
        .child(div().absolute().top(px(-2.)).left(px(2.)).size(px(8.)).border_t_1().border_r_1().border_color(c))
        .child(div().absolute().bottom_0().left_0().size(px(8.)).border_1().border_color(c))
}
