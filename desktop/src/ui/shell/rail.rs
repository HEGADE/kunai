// The sidebar folded into its rail (the approved "astra" design): 76 wide on
// the sidebar's own ground with its rule, the window buttons and the expand
// button stacked at the top, then New session, Search, Needs you (with its
// count) and Reviews as 40px targets around their tiles; at the foot the
// history button (which opens the tree with every session showing), Usage,
// Settings and the account. Each is named by a tooltip, its open name.
//
// On a Mac the window buttons sit on the rail itself (TRAFFIC_X/Y), so the
// rail is wide enough to hold them and the top bar's content starts just
// after it.

use super::sidebar::{nav_tile, shortcut};
use super::{Screen, Shell, lights_inset};
use crate::app::{NewSession, Search};
use crate::theme;
use crate::ui::tip::tip;
use gpui::{AnyElement, ClickEvent, Context, Div, FontWeight, IntoElement, SharedString, Stateful, Window, div, point, prelude::*, px};

/// The rail's whole width, its rule included.
pub(super) const RAIL_W: f32 = 76.;
/// The title area: the window buttons and the expand button, centred as a
/// group with 13 between them.
const TOP_H: f32 = 86.;

/// Where the top bar's content starts, measured from the page's left edge,
/// while the sidebar is folded: the window buttons now sit on the rail, so
/// the bar starts 10 in.
pub(super) fn bar_pad(window: &Window) -> f32 {
    let inset = lights_inset(window);
    if inset > 0. { (8. + inset - RAIL_W).max(10.) } else { 10. }
}

impl Shell {
    pub(super) fn render_rail(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let a = theme::astra();
        let needs = self.needs_you().len();
        let screen = self.screen;
        let needs_note = match needs {
            0 => None,
            1 => Some("1 session is waiting".to_string()),
            n => Some(format!("{n} sessions are waiting")),
        };
        // The red count, a 15px circle at the target's top right.
        let badge = (needs > 0).then(|| {
            div()
                .absolute()
                .top_0()
                .right_0()
                .h(px(15.))
                .min_w(px(15.))
                .px(px(3.))
                .rounded_full()
                .bg(a.badge)
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(10.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme::calm().on_accent)
                .child(needs.to_string())
        });
        let nav = div()
            .flex()
            .flex_col()
            .items_center()
            .child(
                item("rail-new", nav_tile("a-plus-b", (a.clay, theme::calm().on_accent), 18.), "New session", Some(shortcut("N")), screen == Screen::Home)
                    .on_click(cx.listener(|_, _: &ClickEvent, window, cx| window.dispatch_action(Box::new(NewSession), cx))),
            )
            .child(
                item("rail-search", nav_tile("a-search-b", a.azure, 16.5), "Search", Some(shortcut("K")), false)
                    .on_click(cx.listener(|_, _: &ClickEvent, window, cx| window.dispatch_action(Box::new(Search), cx))),
            )
            .child(
                item("rail-needs", nav_tile("a-bell-b", a.peach, 16.5), "Needs you", needs_note, false)
                    .children(badge)
                    .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                        let y = f32::from(ev.position().y);
                        this.open_needs(point(px(RAIL_W + 6.), px(y - 5.)), cx)
                    })),
            )
            .child(
                item("rail-reviews", nav_tile("a-eye-b", a.violet, 16.5), "Reviews", None, screen == Screen::Reviews)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.show_screen(Screen::Reviews, cx))),
            );
        let history = item("rail-history", nav_tile("a-history", (gpui::transparent_black().into(), a.soft), 17.), "View all sessions", None, false)
            .mb(px(7.))
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                // The rail's history opens the tree with every session showing.
                this.collapsed = false;
                this.view_all = true;
                this.kept_open.clear();
                cx.notify();
            }));
        let account = self.current_account();
        let mark = crate::ui::brand::mark(self.brand_on(&self.menu_machine(), &account), 18.);
        let machine = self.machine_label(&self.menu_machine());
        let rose = a.rose.0;
        let foot = div()
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .pt(px(5.))
            .pb(px(8.))
            .border_t_1()
            .border_color(a.rule)
            .child(
                item("rail-usage", nav_tile("a-usage-b", a.mint, 16.5), "Usage", None, screen == Screen::Usage)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.show_screen(Screen::Usage, cx))),
            )
            .child(
                item("rail-settings", nav_tile("a-settings-b", a.grey, 16.5), "Settings", None, self.settings_open())
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_settings(cx))),
            )
            .child(
                div()
                    .id("account")
                    .size(px(40.))
                    .my(px(1.))
                    .rounded(px(7.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(move |s| s.bg(a.hover))
                    .child(div().size(px(24.)).rounded(px(7.)).bg(rose).flex().items_center().justify_center().child(mark))
                    .tooltip(move |_, cx| tip(SharedString::from(account.clone()), Some(SharedString::from(machine.clone())), cx))
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.open_account(window, cx))),
            );
        // The title area is the window's title bar on this side: it drags
        // the window. The expand button sits under the window buttons (on a
        // Mac at TRAFFIC_Y, 14 tall), 13 below them.
        let lights = lights_inset(window) > 0.;
        let top = self
            .drag_area(div().id("rail-top"), cx)
            .w_full()
            .h(px(TOP_H))
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .when(lights, |d| d.pt(px(crate::app::TRAFFIC_Y + 14. + 13.)))
            .when(!lights, |d| d.justify_center())
            .child(self.toggle_button(cx));
        let _ = window;
        div()
            .id("rail")
            .relative()
            .w(px(RAIL_W - 1.))
            .flex_none()
            .h_full()
            .bg(a.side)
            .flex()
            .flex_col()
            .child(top)
            .child(nav)
            .child(div().flex_1())
            .child(div().flex().justify_center().child(history))
            .child(foot)
            .into_any_element()
    }
}

/// One rail icon: a tile centred in a 40px target, 1 above and below,
/// named by a tooltip; the screen you are on rests on the nav fill.
fn item(id: &'static str, icon: AnyElement, label: &'static str, note: Option<String>, active: bool) -> Stateful<Div> {
    let note: Option<SharedString> = note.map(Into::into);
    let a = theme::astra();
    div()
        .id(id)
        .size(px(40.))
        .my(px(1.))
        .rounded(px(7.))
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .when(active, move |d| d.bg(a.nav))
        .when(!active, move |d| d.hover(move |s| s.bg(a.hover)))
        .child(icon)
        .tooltip(move |_, cx| tip(label, note.clone(), cx))
}
