// The card that opens from the sidebar footer: where you are, and where else
// you could be.
//
// The top says it plainly: this machine, this account, and how much of the
// account's quota is gone, drawn as two thin bars (the 5-hour window and the
// week) because a bar is read at a glance where "41% of 5h · 12% weekly" has
// to be read. Below, the other accounts (each with its own small bar) and the
// other machines, then the two things you might go on to do.
//
// A quota that cannot be read says so in two words: the state the server
// classified it as ("Signed out"), never its raw reason.

use super::overlay::{panel, sep};
use super::sidebar::ico;
use super::{Screen, Shell, toast};
use crate::api::wire::Usage;
use crate::theme;
use crate::ui::usage::quota::{pct_label, trouble_of, window_name};
use gpui::{ClickEvent, Context, Div, FontWeight, IntoElement, Rgba, SharedString, div, prelude::*, px, rgb};

/// A thin bar for a used percentage; it warms as the window fills.
fn bar(percent: f64, width: f32) -> Div {
    let t = theme::calm();
    let p = (percent / 100.).clamp(0., 1.) as f32;
    let fill: Rgba = if p >= 0.9 { t.ask } else if p >= 0.75 { rgb(0xc98a4a) } else { t.text2 };
    div().w(px(width)).h(px(4.)).rounded(px(2.)).bg(t.line).child(div().h_full().w(px(width * p)).rounded(px(2.)).bg(fill))
}

/// One quota window as a label, a bar and a number: "5-hour ▬▬── 41%".
fn window_line(label: String, percent: f64) -> Div {
    let t = theme::calm();
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(div().w(px(64.)).flex_none().whitespace_nowrap().text_size(px(11.5)).text_color(t.text3).child(label))
        .child(bar(percent, 140.))
        .child(div().font_family(theme::MONO).text_size(px(11.5)).text_color(t.text2).child(pct_label(percent)))
}

/// A small heading inside the card.
fn label(s: &'static str) -> Div {
    div().px(px(12.)).pt(px(10.)).pb(px(4.)).text_size(px(11.5)).font_weight(FontWeight::MEDIUM).text_color(theme::calm().text3).child(s)
}

impl Shell {
    pub(super) fn render_account(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        let current = self.current_account();
        let in_session = self.screen == Screen::Session && self.open.is_some();
        let machine = self.machine_label(&self.target);
        let offline = self.machine_offline(&self.target);

        // Where you are: the machine, the account, and its quota.
        let quota = self.quotas.get(&current);
        let model = self.stats.provider_models.get(&current).cloned();
        let mut here = div()
            .px(px(12.))
            .pt(px(12.))
            .pb(px(12.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().size(px(7.)).rounded_full().bg(if offline { t.line_strong } else { t.ok }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(machine),
                    )
                    .when(offline, |d| d.child(div().text_size(px(11.5)).text_color(t.text3).child("offline"))),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(crate::ui::brand::mark(self.brand_for(&current), 15.))
                    .child(div().text_size(px(13.5)).child(current.clone()))
                    .children(model.map(|m| div().font_family(theme::MONO).text_size(px(11.5)).text_color(t.text3).child(m))),
            );
        here = match quota {
            Some(Usage { session, weekly, .. }) if session.is_some() || weekly.is_some() => {
                // Named by length, as the Usage card names them: a ChatGPT
                // plan's one ~30-day window arrives as `weekly` and is not a week.
                let now = crate::ui::settings::clock::now_secs();
                let mut lines = div().flex().flex_col().gap(px(6.));
                if let Some(w) = session {
                    lines = lines.child(window_line(window_name(w, false, now), w.percent));
                }
                if let Some(w) = weekly {
                    lines = lines.child(window_line(window_name(w, true, now), w.percent));
                }
                here.child(lines)
            }
            Some(u) => here.child(div().text_size(px(12.)).text_color(t.text3).child(trouble_of(u).status)),
            None => here.child(div().text_size(px(12.)).text_color(t.text3).child("Reading quota\u{2026}")),
        };

        let mut card = panel(320.).p(px(0.)).child(here);

        // The other accounts, each with how full its 5-hour window is.
        let others: Vec<String> = self.stats.clis.iter().filter(|c| **c != current).cloned().collect();
        if !others.is_empty() {
            card = card.child(sep()).child(label(if in_session { "Move this session to" } else { "New sessions on" }));
            let mut list = div().px(px(4.)).pb(px(4.)).flex().flex_col();
            for (i, cli) in others.into_iter().enumerate() {
                let right: gpui::AnyElement = match (self.stats.provider_models.get(&cli), self.quotas.get(&cli).and_then(|u| u.session.as_ref())) {
                    (_, Some(w)) => div().flex().items_center().gap(px(6.)).child(bar(w.percent, 44.)).into_any_element(),
                    (Some(m), None) => div().font_family(theme::MONO).text_size(px(11.)).text_color(t.text3).child(m.clone()).into_any_element(),
                    (None, None) => div().into_any_element(),
                };
                let name = cli.clone();
                list = list.child(
                    div()
                        .id(SharedString::from(format!("acct-{i}")))
                        .h(px(32.))
                        .px(px(8.))
                        .rounded(px(8.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .cursor_pointer()
                        .hover(|s| s.bg(theme::calm().sunk))
                        .child(crate::ui::brand::mark(self.brand_for(&cli), 14.))
                        .child(div().flex_1().min_w_0().text_size(px(13.)).whitespace_nowrap().overflow_hidden().text_ellipsis().child(cli))
                        .child(right)
                        .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                            this.close_overlay(w, cx);
                            this.choose_account(name.clone(), cx);
                        })),
                );
            }
            card = card.child(list);
        }

        // The other machines.
        let machines: Vec<(String, String, String)> = self.machine_entries().into_iter().filter(|(k, _, _)| *k != self.target).collect();
        if !machines.is_empty() {
            card = card.child(sep()).child(label("Other machines"));
            let mut list = div().px(px(4.)).pb(px(4.)).flex().flex_col();
            for (i, (key, name, _)) in machines.into_iter().enumerate() {
                let off = self.machine_offline(&key);
                list = list.child(
                    div()
                        .id(SharedString::from(format!("mach-{i}")))
                        .h(px(32.))
                        .px(px(8.))
                        .rounded(px(8.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .cursor_pointer()
                        .hover(|s| s.bg(theme::calm().sunk))
                        .child(div().size(px(7.)).rounded_full().bg(if off { t.line_strong } else { t.ok }))
                        .child(div().flex_1().min_w_0().text_size(px(13.)).whitespace_nowrap().overflow_hidden().text_ellipsis().child(name))
                        .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                            this.close_overlay(w, cx);
                            if this.fixture_rows.is_some() {
                                return toast::info(cx, "Not connected to a server", None);
                            }
                            this.set_target(key.clone(), cx);
                        })),
                );
            }
            card = card.child(list);
        }

        // What you might go on to do, as two quiet actions side by side.
        let action = |id: &'static str, icon: &'static str, text: &'static str| {
            div()
                .id(id)
                .flex_1()
                .h(px(32.))
                .rounded(px(8.))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(6.))
                .text_size(px(12.5))
                .text_color(t.text2)
                .cursor_pointer()
                .hover(|s| s.bg(theme::calm().sunk).text_color(theme::calm().text))
                .child(ico(icon, 14., t.text3))
                .child(text)
        };
        card.child(sep()).child(
            div()
                .p(px(4.))
                .flex()
                .gap(px(4.))
                .child(action("acct-add-machine", "plus", "Add machine").on_click(cx.listener(|this, _: &ClickEvent, w, cx| {
                    this.close_overlay(w, cx);
                    this.open_add_machine(w, cx);
                })))
                .child(action("acct-settings", "gear-six", "Settings").on_click(cx.listener(|this, _: &ClickEvent, w, cx| {
                    this.close_overlay(w, cx);
                    this.open_settings(cx);
                }))),
        )
    }
}
