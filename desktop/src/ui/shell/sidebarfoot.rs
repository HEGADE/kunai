// The foot of the open sidebar, under its hairline: Usage and Settings as nav
// rows, then the account new work runs on. They are places you go now and
// then, so they sit out of the way of the session list rather than above it.

use super::sidebar::{HOVER, ico, nav_item};
use super::tint::{self, Tint, square};
use super::{Screen, Shell};
use crate::theme;
use gpui::{AnyElement, ClickEvent, Context, IntoElement, div, prelude::*, px, rgb};

/// The hairline between the session list and the foot.
const RULE: u32 = 0xe2ded6;

impl Shell {
    /// The hairline and everything pinned under it.
    pub(super) fn sidebar_foot(&self, cx: &mut Context<Self>) -> AnyElement {
        let screen = self.screen;
        div()
            .flex_none()
            .flex()
            .flex_col()
            .child(div().h(px(1.)).mt(px(10.)).mb(px(8.)).bg(rgb(RULE)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .child(
                        nav_item("nav-usage", square("chart-bar", Tint::Green), "Usage", None, None, screen == Screen::Usage)
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.show_screen(Screen::Usage, cx))),
                    )
                    .child(
                        nav_item("nav-settings", square("gear-six", Tint::Grey), "Settings", None, None, self.settings_open())
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_settings(cx))),
                    )
                    .child(self.account_row(cx)),
            )
            .into_any_element()
    }

    /// Which account new work runs on and how much of its 5-hour window is
    /// gone, as one row in the nav's shape; and (only when there is more than
    /// one machine, or this one cannot be reached) which machine. The row
    /// opens the account card (account.rs). The account's own mark says
    /// which account it is.
    fn account_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::calm();
        let account = self.current_account();
        let machine = self.menu_machine();
        let mark = crate::ui::brand::mark(self.brand_on(&machine, &account), 14.);
        let session = self.session_quota(&account);
        let fleet = self.machine_entries().len() > 1;
        // "Shobit  linux": the machine the account belongs to (the open
        // session's, else where new sessions start), by the name the fleet
        // gives it, and only when there is more than one. It is the part that
        // gives way when the row is short. An unreachable one says so in the
        // ask colour.
        let label = if fleet || self.offline.is_some() { self.machine_label(&machine) } else { String::new() };
        let label = if label.is_empty() { self.machine_name() } else { label };
        let offline = self.machine_offline(&machine) || (machine == self.target && self.offline.is_some());
        let place: Option<(String, gpui::Rgba)> = if offline {
            Some((format!("{label} offline"), t.ask))
        } else if fleet {
            Some((label, t.text3))
        } else {
            None
        };
        div()
            .id("account")
            .flex_none()
            .h(px(36.))
            .px(px(8.))
            .rounded(px(10.))
            .flex()
            .items_center()
            .gap(px(10.))
            .text_size(px(14.))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(HOVER)))
            .child(tint::mark_square(mark))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_baseline()
                    .gap(px(5.))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .child(div().flex_none().child(account))
                    .children(place.map(|(p, c)| {
                        div().min_w_0().overflow_hidden().text_ellipsis().text_size(px(12.5)).text_color(c).child(p)
                    })),
            )
            .children(session.map(|p| {
                div()
                    .flex_none()
                    .font_family(theme::MONO)
                    .text_size(px(11.))
                    .text_color(t.text3)
                    .child(format!("{}% of 5h", p.round() as i64))
            }))
            // Without a quota to show, the caret is what says the row opens
            // something.
            .when(session.is_none(), |d| d.child(ico("caret-up-down", 13., t.text3)))
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.open_account(window, cx)))
            .into_any_element()
    }
}
