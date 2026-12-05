// The sidebar folded: a narrow rail of the open sidebar's own tinted squares,
// on the same warm ground and behind the same hairline, with the account at
// the foot.
//
// The rail runs the full height of the window, as the open sidebar does, and
// on a Mac the window buttons sit at its top with every icon centred under the
// middle one. The top bar starts after the rail, with the toggle first.

use super::sidebar::{HOVER, QUOTA_TRACK, SELECTED, count_badge, quota_color, shortcut};
use super::tint::{self, Tint, square};
use super::{SIDE_BG, SIDE_EDGE, Screen, Shell, lights_inset};
use crate::app::TRAFFIC_X;
use crate::app::{NewSession, Search};
use crate::ui::tip::tip;
use gpui::{
    AnyElement, ClickEvent, Context, IntoElement, SharedString, Stateful, Div, Window, div, point, prelude::*, px, rgb,
};

/// The rail's column off a Mac (and in full screen, where macOS hides the
/// window buttons). 62 puts each square's centre at x=31, exactly where the
/// open sidebar's squares sit, so folding leaves the icons where they were.
const COLUMN: f32 = 62.;
/// On a Mac the rail runs the full height and the window buttons sit at its
/// top, so it is as wide as the buttons with the same margin either side
/// (TRAFFIC_X), and every icon is centred under the middle button.
const MAC_COLUMN: f32 = TRAFFIC_X * 2. + LIGHTS_W;
/// The three window buttons from the left edge of the first to the right
/// edge of the last: 14px each, 9px apart, measured on a real Mac (an
/// assumed 6px gap put the icons 3px left of the middle button).
const LIGHTS_W: f32 = 60.;
/// The height of the rail's top, which is the window's title bar on that side
/// and matches the top bar beside it.
const TOP_H: f32 = 54.;

/// The rail's whole width, its hairline included.
pub(super) fn rail_w(window: &Window) -> f32 {
    let column = if lights_inset(window) > 0. { MAC_COLUMN } else { COLUMN };
    column + 1.
}

impl Shell {
    pub(super) fn render_rail(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let needs = self.needs_you().len();
        let rail_w = rail_w(window);
        let screen = self.screen;
        let needs_note = match needs {
            0 => None,
            1 => Some("1 session is waiting".to_string()),
            n => Some(format!("{n} sessions are waiting")),
        };
        let badge = (needs > 0).then(|| {
            // Ringed in the ground colour so it reads as sitting on the square.
            count_badge(needs.to_string())
                .absolute()
                .top(px(-1.))
                .right(px(1.))
                .h(px(16.))
                .min_w(px(16.))
                .px(px(4.))
                .text_size(px(10.5))
                .border_2()
                .border_color(rgb(SIDE_BG))
        });
        let nav = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(1.))
            .child(
                item("rail-new", square("plus", Tint::Clay), "New session", Some(shortcut("N")), screen == Screen::Home)
                    .on_click(cx.listener(|_, _: &ClickEvent, window, cx| window.dispatch_action(Box::new(NewSession), cx))),
            )
            .child(
                item("rail-search", square("magnifying-glass", Tint::Blue), "Search", Some(shortcut("K")), false)
                    .on_click(cx.listener(|_, _: &ClickEvent, window, cx| window.dispatch_action(Box::new(Search), cx))),
            )
            .child(
                item("rail-needs", square("bell", Tint::Peach), "Needs you", needs_note, false)
                    .children(badge)
                    .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                        let y = f32::from(ev.position().y);
                        this.open_needs(point(px(rail_w) + px(6.), px(y - 10.)), cx)
                    })),
            )
            // The open sidebar's session list, folded to one icon that opens it.
            .child(
                item("rail-sessions", square("chat-circle-text", Tint::Grey), "Sessions", Some("Open the sidebar".into()), false)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.collapsed = false;
                        cx.notify();
                    })),
            )
            .child(
                item("rail-reviews", square("eye", Tint::Purple), "Reviews", None, screen == Screen::Reviews)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.show_screen(Screen::Reviews, cx))),
            )
            .child(
                item("rail-usage", square("chart-bar", Tint::Green), "Usage", None, screen == Screen::Usage)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.show_screen(Screen::Usage, cx))),
            )
            .child(
                item("rail-settings", square("gear-six", Tint::Grey), "Settings", None, self.settings_open())
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_settings(cx))),
            );

        // The top of the rail is the window's title bar on this side: it
        // drags the window, and on a Mac the window buttons sit on it.
        let top = self.drag_area(div().id("rail-top"), cx).w_full().h(px(TOP_H)).flex_none();
        let nav = div().flex().flex_col().items_center().child(top).child(nav.mt(px(3.)));

        div()
            .id("rail")
            .w(px(rail_w))
            .flex_none()
            .h_full()
            .bg(rgb(SIDE_BG))
            // The same hairline the open sidebar has before the page.
            .border_r_1()
            .border_color(rgb(SIDE_EDGE))
            .flex()
            .flex_col()
            .items_center()
            .justify_between()
            .pb(px(12.))
            .child(nav)
            .child(self.rail_account(cx))
            .into_any_element()
    }

    /// The account at the foot: its mark in the same tinted square as the open
    /// card, and under it the 5-hour quota as a short bar in the same colours.
    /// A click opens the account card, as the open sidebar's footer does.
    fn rail_account(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let account = self.current_account();
        let mark = crate::ui::brand::mark(self.brand_for(&account), 16.);
        let session = self.session_quota(&account);
        let note: Option<SharedString> = session.map(|p| format!("{}% of 5h", p.round() as i64).into());
        let title: SharedString = account.into();
        let frac = session.map(|p| (p / 100.).clamp(0., 1.) as f32);
        div()
            .id("account")
            .w(px(40.))
            .py(px(7.))
            .rounded(px(10.))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(5.))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(HOVER)))
            .child(tint::mark_square(mark))
            .children(frac.map(|f| {
                div()
                    .w(px(22.))
                    .h(px(3.))
                    .rounded(px(2.))
                    .bg(rgb(QUOTA_TRACK))
                    .child(div().h_full().w(gpui::relative(f.max(0.04))).rounded(px(2.)).bg(quota_color(f)))
            }))
            .tooltip(move |_, cx| tip(title.clone(), note.clone(), cx))
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.open_account(window, cx)))
    }
}

/// One rail icon: the open nav's tinted square in a 40px target, selected and
/// hovered the way the open nav's rows are, named by a tooltip.
fn item(id: &'static str, icon: AnyElement, label: &'static str, note: Option<String>, active: bool) -> Stateful<Div> {
    let note: Option<SharedString> = note.map(Into::into);
    div()
        .id(id)
        .w(px(40.))
        .h(px(36.))
        .rounded(px(10.))
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .when(active, |d| d.bg(rgb(SELECTED)).shadow_xs())
        .when(!active, |d| d.hover(|s| s.bg(rgb(HOVER))))
        .child(icon)
        .tooltip(move |_, cx| tip(label, note.clone(), cx))
}
