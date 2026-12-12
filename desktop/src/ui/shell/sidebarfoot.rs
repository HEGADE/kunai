// The foot of the open sidebar, under its rule (the approved "astra" design):
// Usage and Settings side by side, then the account new work runs on, full
// width, with the machine beside it. They are places you go now and then, so
// they sit out of the way of the session list rather than above it.

use super::sidebar::{bar, ico, nav_tile};
use super::{Screen, Shell};
use crate::theme;
use gpui::{AnyElement, ClickEvent, Context, FontWeight, IntoElement, div, prelude::*, px};

impl Shell {
    /// The rule and everything pinned under it: 5 above, 10 across, 8
    /// below; two equal columns 35 high, 2, then the account at 37.
    pub(super) fn sidebar_foot(&self, cx: &mut Context<Self>) -> AnyElement {
        let a = theme::astra();
        let screen = self.screen;
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(2.))
            .pt(px(5.))
            .px(px(10.))
            .pb(px(8.))
            .border_t_1()
            .border_color(a.rule)
            .child(
                div()
                    .flex()
                    .child(
                        div().flex_1().min_w_0().child(
                            bar("nav-usage", nav_tile("a-usage-b", a.mint, 16.5), "Usage", None, None, screen == Screen::Usage)
                                .text_size(px(13.5))
                                .gap(px(10.))
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.show_screen(Screen::Usage, cx))),
                        ),
                    )
                    .child(
                        div().flex_1().min_w_0().child(
                            bar("nav-settings", nav_tile("a-settings-b", a.grey, 16.5), "Settings", None, None, self.settings_open())
                                .text_size(px(13.5))
                                .gap(px(10.))
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_settings(cx))),
                        ),
                    ),
            )
            .child(self.account_row(cx))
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
        let mark = crate::ui::brand::mark(self.brand_on(&machine, &account), 18.);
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
        // The design names the machine always: the account's host.
        let place: Option<(String, gpui::Rgba)> = if offline {
            Some((format!("{label} offline"), t.ask))
        } else {
            Some((label, theme::astra().muted))
        };
        let _ = fleet;
        let a = theme::astra();
        let rose = a.rose;
        div()
            .id("account")
            .flex_none()
            .h(px(37.))
            .pl(px(7.))
            .pr(px(10.))
            .rounded(px(7.))
            .flex()
            .items_center()
            .gap(px(10.))
            .text_size(px(13.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(a.ink)
            .cursor_pointer()
            .hover(move |s| s.bg(a.hover))
            .child(div().flex_none().size(px(24.)).rounded(px(7.)).bg(rose.0).flex().items_center().justify_center().child(mark))
            // The account, the machine and the quota share one text baseline.
            // The quota used to sit in the row's centred flex on its own, and
            // at 11px mono beside 13.5px names it floated about a point high.
            // The machine is the part that gives way when the row is short.
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_baseline()
                    .gap(px(8.))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .child(div().flex_none().line_height(on_baseline(13.5)).child(account))
                    .children(place.map(|(p, c)| {
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .text_size(px(12.5))
                            .line_height(on_baseline(12.5))
                            .font_weight(FontWeight::NORMAL)
                            .text_color(c)
                            .child(p)
                    }))
                    .children(session.map(|p| {
                        div()
                            .flex_none()
                            .ml_auto()
                            .font_family(theme::MONO)
                            .text_size(px(11.))
                            .line_height(on_baseline(11.))
                            .text_color(a.muted)
                            .child(format!("{}% of 5h", p.round() as i64))
                    })),
            )
            .child(ico("a-switch", 15., a.muted))
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.open_account(window, cx)))
            .into_any_element()
    }
}

/// How far the account row's baseline sits above the bottom of each text's
/// box.
const ROW_BASELINE: f32 = 6.;

/// A line height that puts text of `size` on the account row's baseline.
/// A flex row's baseline alignment lines GPUI's text boxes up by their
/// bottoms, and a line centres the font's ascent plus descent, so the
/// baseline sits at half the line height less 0.36 of the size above the
/// bottom (Inter and JetBrains Mono alike). Text of three sizes on their
/// default line heights therefore sat on three baselines, a point apart.
fn on_baseline(size: f32) -> gpui::Pixels {
    px(2. * (ROW_BASELINE + 0.36 * size))
}
