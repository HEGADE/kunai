// The Calm sidebar: open (268px, wordmark, nav, Pinned, Working and Recent)
// and closed (a 56px rail of icons centred vertically, the toggle on top, you
// at the bottom). Sizes are the mockup's CSS (calm-base.html) in pixels. What
// goes in which section is api::sidebar's to decide (the web's rules).

use super::{Screen, Shell, lights_inset, no_drag, now_ms};
use crate::api::chat::clock;
use crate::app::{NewSession, Search, ToggleSidebar};
use crate::assets::icon;
use crate::model::{SessionState, SessionSummary};
use crate::theme::{self, Theme};
use gpui::{
    AnyElement, ClickEvent, Context, FontWeight, Hsla, IntoElement, MouseButton, MouseDownEvent, Rgba, SharedString, Window,
    div, point, prelude::*, px, rgb, svg,
};

pub(super) fn ico(name: &str, size: f32, color: impl Into<Hsla>) -> impl IntoElement {
    svg().path(icon(name)).size(px(size)).flex_none().text_color(color)
}

/// The avatar's grey (`.who .av2`).
const AVATAR_BG: u32 = 0xe2ddd2;
/// A row's hover, and the active nav item's fill.
const HOVER: u32 = 0xf4f2ee;

fn initial() -> String {
    std::env::var("USER")
        .ok()
        .and_then(|u| u.chars().next())
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_else(|| "K".into())
}

impl Shell {
    pub(super) fn render_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.collapsed { self.render_rail(window, cx) } else { self.render_open_sidebar(window, cx) }
    }

    fn toggle_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        no_drag(div().id("toggle-sidebar"))
            .size(px(32.))
            .rounded(px(8.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.bg(theme::calm().sunk))
            .on_click(cx.listener(|_, _: &ClickEvent, window, cx| window.dispatch_action(Box::new(ToggleSidebar), cx)))
            .child(ico("sidebar-simple", 18., t.text2))
    }

    fn render_open_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::calm();
        let sb = self.sidebar_model();
        let needs = self.needs_you().len();
        let selected = self.selected.clone();
        let screen = self.screen;

        // The header is the window's title bar on this side: it drags the
        // window, and on a Mac the window buttons sit at its start.
        let header = self
            .drag_area(div().id("sidebar-header"), cx)
            .h(px(40.))
            .pl(px(8. + lights_inset(window)))
            .pr(px(2.))
            .flex()
            .items_center()
            .justify_between()
            .child(div().font_family(theme::SERIF).font_weight(FontWeight::MEDIUM).text_size(px(21.)).child("kunai"))
            .child(self.toggle_button(cx));

        let new_icon = div()
            .size(px(22.))
            .ml(px(-3.))
            .rounded_full()
            .bg(t.accent)
            .flex()
            .items_center()
            .justify_center()
            .child(ico("plus", 14., rgb(0xffffff)));
        let nav = div()
            .flex()
            .flex_col()
            .gap(px(1.))
            .mt(px(10.))
            .mb(px(6.))
            .child(
                nav_item("nav-new", new_icon.into_any_element(), "New session", Some(shortcut("N")), None, screen == Screen::Home)
                    .on_click(cx.listener(|_, _: &ClickEvent, window, cx| window.dispatch_action(Box::new(NewSession), cx))),
            )
            .child(
                nav_item("nav-search", ico("magnifying-glass", 18., t.text2).into_any_element(), "Search", Some(shortcut("K")), None, false)
                    .on_click(cx.listener(|_, _: &ClickEvent, window, cx| window.dispatch_action(Box::new(Search), cx))),
            )
            .child(
                nav_item("nav-needs", ico("bell", 18., t.text2).into_any_element(), "Needs you", None, (needs > 0).then(|| needs.to_string()), false)
                    .on_click(cx.listener(|this, ev: &ClickEvent, _, cx| {
                        let y = f32::from(ev.position().y);
                        this.open_needs(point(px(262.), px(y - 10.)), cx)
                    })),
            )
            .child(
                nav_item("nav-reviews", ico("eye", 18., t.text2).into_any_element(), "Reviews", None, None, screen == Screen::Reviews)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.show_screen(Screen::Reviews, cx))),
            )
            .child(
                nav_item("nav-usage", ico("chart-bar", 18., t.text2).into_any_element(), "Usage", None, None, screen == Screen::Usage)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.show_screen(Screen::Usage, cx))),
            )
            .child(
                nav_item("nav-settings", ico("gear-six", 18., t.text2).into_any_element(), "Settings", None, None, screen == Screen::Settings)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.show_screen(Screen::Settings, cx))),
            );

        let mut list = div().id("session-list").flex().flex_col().flex_1().min_h_0().overflow_y_scroll();
        // The machine filter, once there is more than one machine: every
        // machine's sessions by default, or one machine's.
        let machines = self.machine_labels();
        if machines.len() > 1 && self.fixture_rows.is_none() {
            let chip = |id: String, label: String, on: bool, offline: bool| {
                div()
                    .id(SharedString::from(id))
                    .h(px(24.))
                    .px(px(9.))
                    .rounded(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .text_size(px(12.5))
                    .cursor_pointer()
                    .when(on, |d| d.bg(t.sunk).text_color(t.text).font_weight(FontWeight::MEDIUM))
                    .when(!on, |d| d.text_color(t.text2).hover(|s| s.bg(rgb(HOVER))))
                    .when(offline, |d| d.child(div().size(px(6.)).rounded_full().bg(t.text3)))
                    .child(label)
            };
            let mut row = div().flex().flex_wrap().gap(px(4.)).px(px(6.)).mb(px(6.)).child(
                chip("mf-all".into(), "All machines".into(), self.machine_filter.is_none(), false).on_click(cx.listener(
                    |this, _: &ClickEvent, _, cx| {
                        this.machine_filter = None;
                        cx.notify();
                    },
                )),
            );
            for (key, label) in machines {
                let on = self.machine_filter.as_deref() == Some(key.as_str());
                let offline = self.machine_offline(&key);
                row = row.child(chip(format!("mf-{label}"), label, on, offline).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.machine_filter = Some(key.clone());
                    cx.notify();
                })));
            }
            list = list.child(row);
        }
        if !sb.pinned.is_empty() {
            list = list.child(group_label("Pinned".into(), false));
            for row in sb.pinned {
                let on = selected.as_deref() == Some(&*row.id);
                list = list.child(self.session_row(row, on, cx));
            }
        }
        if !sb.working.is_empty() {
            list = list.child(group_label("Working".into(), false));
            for row in sb.working {
                let on = selected.as_deref() == Some(&*row.id);
                list = list.child(self.session_row(row, on, cx));
            }
        }
        if !sb.groups.is_empty() {
            list = list.child(group_label("Recent".into(), false));
            // A single group needs no heading: a one-project machine looks as
            // it always did.
            let headings = sb.groups.len() > 1;
            for g in sb.groups {
                if headings {
                    list = list.child(folder_label(g.label.clone(), g.named));
                }
                for row in g.rows {
                    let on = selected.as_deref() == Some(&*row.id);
                    list = list.child(self.session_row(row, on, cx));
                }
            }
        }
        // The snoozed shelf: collapsed by default, because its whole job is to
        // be out of the way; the count says whether anything is parked.
        if !sb.snoozed.is_empty() {
            let open = self.snooze_open;
            list = list.child(
                div()
                    .id("snoozed-head")
                    .flex_none()
                    .mt(px(14.))
                    .mb(px(4.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(12.5))
                    .text_color(t.text3)
                    .cursor_pointer()
                    .hover(|s| s.text_color(theme::calm().text2))
                    .child(ico(if open { "caret-down" } else { "caret-right" }, 11., t.text3))
                    .child("Snoozed")
                    .child(div().font_family(theme::MONO).text_size(px(11.5)).child(sb.snoozed.len().to_string()))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.snooze_open = !this.snooze_open;
                        cx.notify();
                    })),
            );
            if open {
                for row in sb.snoozed {
                    let on = selected.as_deref() == Some(&*row.id);
                    list = list.child(self.session_row(row, on, cx));
                }
            }
        }
        if sb.more || !self.history.is_empty() || self.fixture_rows.is_some() {
            let label = match sb.hidden_groups {
                0 => "View all sessions \u{2192}".to_string(),
                1 => "View all sessions \u{b7} 1 more folder \u{2192}".to_string(),
                n => format!("View all sessions \u{b7} {n} more folders \u{2192}"),
            };
            list = list.child(
                div()
                    .id("view-all")
                    .flex_none()
                    .mt(px(6.))
                    .px(px(10.))
                    .py(px(6.))
                    .rounded(px(8.))
                    .text_size(px(13.))
                    .text_color(t.text3)
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(HOVER)).text_color(theme::calm().text2))
                    .child(label)
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.open_palette(true, window, cx))),
            );
        }
        if self.live.is_empty() && self.history.is_empty() && self.fixture_rows.is_none() && self.offline.is_none() {
            list = list.child(
                div()
                    .px(px(10.))
                    .pt(px(18.))
                    .child(div().text_size(px(13.5)).child("No sessions yet"))
                    .child(div().text_size(px(12.5)).text_color(t.text3).child("Start one in any project directory on your machine.")),
            );
        }

        div()
            .w(px(268.))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .pt(px(10.))
            .px(px(10.))
            .pb(px(12.))
            .child(header)
            .child(nav)
            .child(list)
            .child(self.account(false, cx))
            .into_any_element()
    }

    fn session_row(&self, row: SessionSummary, on: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        let status = row_status(&row, &t);
        let id = SharedString::from(format!("row-{}", row.id));
        let title = row.title.clone();
        let rid = row.id.to_string();
        let ended = row.state == SessionState::Ended;
        // Which machine, said only when the list mixes machines and the row
        // is not on this one (tagging every row would bury the titles).
        let elsewhere = !self.machine_of(&row.id).is_empty();
        let tag = (self.machine_filter.is_none() && elsewhere && !row.machine.is_empty()).then(|| {
            div().flex_none().font_family(theme::MONO).text_size(px(11.)).text_color(t.text3).child(row.machine.to_string())
        });
        // Whose model the session runs on, said only once the machine has more
        // than one to choose from: on a Claude-only machine every row would
        // carry the same mark and say nothing. A past session on a provider
        // since removed keeps its mark, since that is the one row that differs.
        let default = self.stats.clis.first().cloned().unwrap_or_else(|| "Claude".into());
        let elsewhere_account = !row.account.is_empty() && row.account != default;
        let mark = (self.stats.clis.len() > 1 || elsewhere_account).then(|| {
            let account = if row.account.is_empty() { default.clone() } else { row.account.clone() };
            crate::ui::brand::mark(self.brand_for(&account), 14.)
        });
        div()
            .id(id)
            .flex_none()
            .h(px(34.))
            .px(px(10.))
            .rounded(px(10.))
            .flex()
            .items_center()
            .gap(px(10.))
            .text_size(px(14.))
            .cursor_pointer()
            .when(on, |d| d.bg(t.sunk))
            .when(!on, |d| d.hover(|s| s.bg(rgb(HOVER))))
            .children(mark)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .when(ended, |d| d.text_color(t.text2))
                    .child(title),
            )
            .children(tag)
            .children(status)
            // Right-click offers the same actions as the web's row menu.
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.open_menu(&rid, ev.position, cx);
                }),
            )
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.select_row(&row, cx)))
    }

    /// The account footer: machine, account and its 5-hour quota. Opens the
    /// account and machine switcher.
    fn account(&self, rail: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        let avatar = div()
            .size(px(30.))
            .flex_none()
            .rounded_full()
            .bg(rgb(AVATAR_BG))
            .flex()
            .items_center()
            .justify_center()
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(13.))
            .text_color(t.text2)
            .child(initial());
        let open = cx.listener(|this, _: &ClickEvent, window, cx| this.open_account(window, cx));
        if rail {
            return div()
                .id("account")
                .flex()
                .justify_center()
                .cursor_pointer()
                .child(avatar)
                .on_click(open)
                .into_any_element();
        }
        let line2 = if self.offline.is_some() {
            let base = self.view_client.base();
            let host = base.split("://").nth(1).unwrap_or(base);
            format!("offline \u{b7} {host}")
        } else {
            let account = self.current_account();
            let quota = self.quotas.get(&account).or(self.usage.as_ref().filter(|u| u.cli.is_empty() || u.cli == account));
            match quota.and_then(|u| u.session.as_ref()) {
                Some(w) => format!("{account} \u{b7} {}% of 5h", w.percent.round() as i64),
                None => account,
            }
        };
        div()
            .id("account")
            .flex_none()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(8.))
            .pt(px(12.))
            .pb(px(8.))
            .border_t_1()
            .border_color(t.line)
            .cursor_pointer()
            .child(avatar)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .line_height(px(17.))
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(self.machine_name()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .min_w_0()
                            .when(self.offline.is_none(), |d| d.child(crate::ui::brand::mark(self.brand_for(&self.current_account()), 12.)))
                            .child(
                                div()
                                    .min_w_0()
                                    .text_size(px(12.))
                                    .text_color(if self.offline.is_some() { t.ask } else { t.text3 })
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .child(line2),
                            ),
                    ),
            )
            .child(
                div()
                    .size(px(26.))
                    .rounded(px(7.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(|s| s.bg(theme::calm().sunk))
                    .child(ico("caret-up-down", 16., t.text3)),
            )
            .on_click(open)
            .into_any_element()
    }

    fn render_rail(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::calm();
        let needs = !self.needs_you().is_empty();
        let screen = self.screen;
        let item = |id: &'static str, child: AnyElement, active: bool| {
            div()
                .id(id)
                .size(px(40.))
                .rounded(px(10.))
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .when(active, |d| d.bg(theme::calm().sunk))
                .hover(|s| s.bg(theme::calm().sunk))
                .child(child)
        };
        let new = div()
            .size(px(28.))
            .rounded_full()
            .bg(t.accent)
            .flex()
            .items_center()
            .justify_center()
            .child(ico("plus", 14., rgb(0xffffff)));
        let bell = div().relative().child(ico("bell", 18., t.text2)).when(needs, |d| {
            // `.nav a.ask::after`: an 8px dot ringed in the canvas colour.
            d.child(div().absolute().top(px(-3.)).right(px(-3.)).size(px(12.)).rounded_full().bg(t.ask).border_2().border_color(t.canvas))
        });
        let nav = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(1.))
            .child(
                item("rail-new", new.into_any_element(), false)
                    .on_click(cx.listener(|_, _: &ClickEvent, window, cx| window.dispatch_action(Box::new(NewSession), cx))),
            )
            .child(
                item("rail-search", ico("magnifying-glass", 18., t.text2).into_any_element(), false)
                    .on_click(cx.listener(|_, _: &ClickEvent, window, cx| window.dispatch_action(Box::new(Search), cx))),
            )
            .child(item("rail-needs", bell.into_any_element(), false).on_click(cx.listener(|this, ev: &ClickEvent, _, cx| {
                let y = f32::from(ev.position().y);
                this.open_needs(point(px(60.), px(y - 10.)), cx)
            })))
            .child(item("rail-sessions", ico("chat-circle-text", 18., t.text2).into_any_element(), false).on_click(cx.listener(
                |this, _: &ClickEvent, _, cx| {
                    this.collapsed = false;
                    cx.notify();
                },
            )))
            .child(
                item("rail-reviews", ico("eye", 18., t.text2).into_any_element(), screen == Screen::Reviews)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.show_screen(Screen::Reviews, cx))),
            )
            .child(
                item("rail-usage", ico("chart-bar", 18., t.text2).into_any_element(), screen == Screen::Usage)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.show_screen(Screen::Usage, cx))),
            )
            .child(
                item("rail-settings", ico("gear-six", 18., t.text2).into_any_element(), screen == Screen::Settings)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.show_screen(Screen::Settings, cx))),
            );

        div()
            .w(px(56.))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_between()
            .py(px(12.))
            // On a Mac the window buttons are wider than the rail, so they get
            // a strip of their own above it, and the strip drags the window.
            .child(
                self.drag_area(div().id("rail-top"), cx)
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .when(lights_inset(window) > 0., |d| d.pt(px(30.)))
                    .child(div().h(px(40.)).flex().items_center().child(self.toggle_button(cx))),
            )
            .child(nav)
            .child(self.account(true, cx))
            .into_any_element()
    }
}

fn shortcut(key: &str) -> String {
    if cfg!(target_os = "macos") { format!("\u{2318}{key}") } else { format!("Ctrl+{key}") }
}

fn nav_item(
    id: &'static str,
    icon: AnyElement,
    label: &'static str,
    hint: Option<String>,
    count: Option<String>,
    active: bool,
) -> gpui::Stateful<gpui::Div> {
    let t = theme::calm();
    div()
        .id(id)
        .h(px(36.))
        .px(px(10.))
        .rounded(px(10.))
        .flex()
        .items_center()
        .gap(px(11.))
        .text_size(px(14.))
        .cursor_pointer()
        .when(active, |d| d.bg(t.sunk).font_weight(FontWeight::MEDIUM))
        .when(!active, |d| d.hover(|s| s.bg(rgb(HOVER))))
        .child(icon)
        .child(label)
        .children(hint.map(|h| div().ml_auto().text_size(px(12.)).text_color(t.text3).child(h)))
        .children(count.map(|c| {
            div()
                .ml_auto()
                .h(px(18.))
                .min_w(px(18.))
                .px(px(6.))
                .rounded(px(9.))
                .bg(t.ask)
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(11.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(0xffffff))
                .child(c)
        }))
}

fn group_label(label: SharedString, _named: bool) -> impl IntoElement {
    div()
        .flex_none()
        .pt(px(16.))
        .px(px(10.))
        .pb(px(6.))
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme::calm().text3)
        .child(label)
}

/// A codebase heading inside Recent: mono, because a folder name is data. A
/// workspace somebody named gets a small mark so chosen and derived headings
/// can be told apart.
fn folder_label(label: String, named: bool) -> impl IntoElement {
    let t = theme::calm();
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(6.))
        .pt(px(10.))
        .px(px(10.))
        .pb(px(3.))
        .child(if named { ico("stack", 12., t.text3).into_any_element() } else { ico("folder-simple", 12., t.text3).into_any_element() })
        .child(
            div()
                .font_family(theme::MONO)
                .text_size(px(11.5))
                .text_color(t.text3)
                .whitespace_nowrap()
                .overflow_hidden()
                .text_ellipsis()
                .child(label),
        )
}

/// A row's right side: a blue clock while running, amber "Needs you", or a
/// quiet note (agents still at work, a loop's count, how long ago).
fn row_status(row: &SessionSummary, t: &Theme) -> Option<gpui::Div> {
    let (text, color, weight): (String, Rgba, FontWeight) = match row.state {
        SessionState::Running => {
            let text = match row.turn_started_ms {
                Some(start) => clock(now_ms() - start),
                None => row.note.clone().unwrap_or_else(|| "Working".into()),
            };
            (text, t.run, FontWeight::NORMAL)
        }
        SessionState::AwaitingPermission => (row.note.clone().unwrap_or_else(|| "Needs you".into()), t.ask, FontWeight::MEDIUM),
        // Back from a snooze and not yet looked at: amber, because you asked
        // to be shown it again.
        _ if row.note.as_deref() == Some(crate::api::sidebar::WOKE) => (row.note.clone()?, t.ask, FontWeight::MEDIUM),
        _ => (row.note.clone()?, t.text3, FontWeight::NORMAL),
    };
    Some(div().flex_none().ml_auto().text_size(px(12.)).font_weight(weight).text_color(color).child(text))
}
