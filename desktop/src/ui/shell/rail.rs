// The sidebar folded: a narrow column of the open sidebar's own tinted
// squares, centred top to bottom, with the account at the foot.
//
// It has no ground of its own: folded, the rail is part of the page, so it
// takes the page's canvas and keeps only a hairline. On a Mac the window
// buttons (18 to 78pt) are wider than the column and run on into the top
// bar; with one colour under both they need no box around them, the top
// bar's content starts after them (`bar_pad`), and the hairline starts under
// the title row, since through it the hairline would cut the green button.

use super::sidebar::{QUOTA_TRACK, count_badge, quota_color, shortcut};
use super::tint::{self, Tint, square};
use super::{SIDE_EDGE, Screen, Shell, lights_inset};
use crate::app::{NewSession, Search};
use crate::theme;
use crate::ui::tip::tip;
use gpui::{
    AnyElement, ClickEvent, Context, IntoElement, SharedString, Stateful, Div, Window, div, point, prelude::*, px, rgb,
};

/// The rail's column. 62 puts each square's centre at x=31, exactly where the
/// open sidebar's squares sit, so folding leaves the icons where they were.
const COLUMN: f32 = 62.;
/// The title row's height: the top bar beside the rail is as tall, and the
/// rail's top is the window's title bar on this side.
const TOP_H: f32 = 54.;

/// The rail's whole width, its hairline included.
pub(super) const RAIL_W: f32 = COLUMN + 1.;

/// Where the top bar's content starts, measured from the page's left edge,
/// while the sidebar is folded: 10px off a Mac, and on a Mac 8px clear of the
/// window buttons, which overhang the rail into the bar (the same 8px the
/// open sidebar's header leaves them, sidebar.rs).
pub(super) fn bar_pad(window: &Window) -> f32 {
    let inset = lights_inset(window);
    if inset > 0. { (8. + inset - RAIL_W).max(10.) } else { 10. }
}

impl Shell {
    pub(super) fn render_rail(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let needs = self.needs_you().len();
        let rail_w = RAIL_W;
        let screen = self.screen;
        let needs_note = match needs {
            0 => None,
            1 => Some("1 session is waiting".to_string()),
            n => Some(format!("{n} sessions are waiting")),
        };
        let badge = (needs > 0).then(|| {
            // Ringed in the page colour so it reads as sitting on the square.
            count_badge(needs.to_string())
                .absolute()
                .top(px(-1.))
                .right(px(1.))
                .h(px(16.))
                .min_w(px(16.))
                .px(px(4.))
                .text_size(px(10.5))
                .border_2()
                .border_color(theme::calm().canvas)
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
                        this.sidebar_set_by_hand();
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
        // drags the window, and on a Mac the window buttons sit on it. An
        // empty block as tall at the foot balances it, so the squares sit in
        // the middle of the window rather than of what is left below the top.
        let top = self.drag_area(div().id("rail-top"), cx).w_full().h(px(TOP_H)).flex_none();
        let middle = div().flex_1().min_h_0().flex().flex_col().items_center().justify_center().child(nav);
        // The account floats at the foot, outside that balance.
        let account = div().absolute().bottom(px(12.)).left_0().w(px(COLUMN)).flex().justify_center().child(self.rail_account(cx));
        // The hairline before the page, from under the title row down.
        let hairline = div().absolute().top(px(TOP_H)).bottom_0().right_0().w(px(1.)).bg(rgb(SIDE_EDGE));

        div()
            .id("rail")
            .relative()
            .w(px(RAIL_W))
            .flex_none()
            .h_full()
            // The page's own colour: folded, the rail has no ground of its own.
            .bg(theme::calm().canvas)
            .flex()
            .flex_col()
            .child(top)
            .child(middle)
            .child(div().h(px(TOP_H)).flex_none())
            .child(hairline)
            .child(account)
            .into_any_element()
    }

    /// The account at the foot: its mark in the same tinted square as the open
    /// card, and under it the 5-hour quota as a short bar in the same colours.
    /// A click opens the account card, as the open sidebar's footer does.
    fn rail_account(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let account = self.current_account();
        let mark = crate::ui::brand::mark(self.brand_on(&self.menu_machine(), &account), 16.);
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
            .hover(|s| s.bg(theme::calm().sunk))
            .child(tint::mark_square(mark))
            .children(frac.map(|f| {
                div()
                    .w(px(22.))
                    .h(px(3.))
                    .rounded(px(2.))
                    .bg(rgb(QUOTA_TRACK))
                    .when(f > 0., |d| d.child(div().h_full().w(gpui::relative(f.max(0.04))).rounded(px(2.)).bg(quota_color(f))))
            }))
            .tooltip(move |_, cx| tip(title.clone(), note.clone(), cx))
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.open_account(window, cx)))
    }
}

/// One rail icon: the open nav's tinted square in a 40px target, named by a
/// tooltip. The rail is on the page's canvas, so a hover sinks as the top
/// bar's controls do and the selected one is raised in white.
fn item(id: &'static str, icon: AnyElement, label: &'static str, note: Option<String>, active: bool) -> Stateful<Div> {
    let note: Option<SharedString> = note.map(Into::into);
    let t = theme::calm();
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
        .when(active, |d| d.bg(t.box_bg).shadow_xs())
        .when(!active, |d| d.hover(|s| s.bg(t.sunk)))
        .child(icon)
        .tooltip(move |_, cx| tip(label, note.clone(), cx))
}
