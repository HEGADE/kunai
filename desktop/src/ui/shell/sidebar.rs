// The Calm sidebar: open (268px, wordmark, nav, Working and Recent) and closed
// (a 56px rail of icons centred vertically, the toggle on top, you at the
// bottom). Sizes are the mockup's CSS (calm-base.html) in pixels.

use super::{Shell, lights_inset, no_drag, now_ms};
use crate::api::chat::clock;
use crate::app::{NewSession, Search, ToggleSidebar};
use crate::assets::icon;
use crate::model::{SessionState, SessionSummary};
use crate::theme::{self, Theme};
use gpui::{
    AnyElement, ClickEvent, Context, FontWeight, Hsla, IntoElement, Rgba, SharedString, Window, div, prelude::*, px, rgb,
    svg,
};

pub(super) fn ico(name: &str, size: f32, color: impl Into<Hsla>) -> impl IntoElement {
    svg().path(icon(name)).size(px(size)).flex_none().text_color(color)
}

/// The avatar's grey (`.who .av2`).
const AVATAR_BG: u32 = 0xe2ddd2;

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
        let (working, recent) = self.rows();
        let needs = working.iter().filter(|r| r.state == SessionState::AwaitingPermission).count();
        let selected = self.selected.clone();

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
            .child(
                div()
                    .font_family(theme::SERIF)
                    .font_weight(FontWeight::MEDIUM)
                    .text_size(px(21.))
                    .child("kunai"),
            )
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
            .child(nav_item("nav-new", new_icon.into_any_element(), "New session", Some(shortcut("N")), None).on_click(
                cx.listener(|_, _: &ClickEvent, window, cx| window.dispatch_action(Box::new(NewSession), cx)),
            ))
            .child(
                nav_item("nav-search", ico("magnifying-glass", 18., t.text2).into_any_element(), "Search", Some(shortcut("K")), None)
                    .on_click(cx.listener(|_, _: &ClickEvent, window, cx| window.dispatch_action(Box::new(Search), cx))),
            )
            .child(
                nav_item(
                    "nav-needs",
                    ico("bell", 18., t.text2).into_any_element(),
                    "Needs you",
                    None,
                    (needs > 0).then(|| needs.to_string()),
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.open_needs_you(cx))),
            )
            .child(nav_item("nav-reviews", ico("eye", 18., t.text2).into_any_element(), "Reviews", None, None))
            .child(nav_item("nav-usage", ico("chart-bar", 18., t.text2).into_any_element(), "Usage", None, None));

        let mut list = div().id("session-list").flex().flex_col().flex_1().min_h_0().overflow_y_scroll();
        if !working.is_empty() {
            list = list.child(group_label("Working"));
            for row in working {
                let on = selected.as_deref() == Some(&*row.id);
                list = list.child(self.session_row(row, on, cx));
            }
        }
        if !recent.is_empty() {
            list = list.child(group_label("Recent"));
            for row in recent {
                let on = selected.as_deref() == Some(&*row.id);
                list = list.child(self.session_row(row, on, cx));
            }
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
            .child(self.account(false))
            .into_any_element()
    }

    fn session_row(&self, row: SessionSummary, on: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        let status = row_status(&row, &t);
        let id = SharedString::from(format!("row-{}", row.id));
        let title = row.title.clone();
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
            .when(!on, |d| d.hover(|s| s.bg(rgb(0xf4f2ee))))
            .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(title))
            .children(status)
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.select_row(&row, cx)))
    }

    fn open_needs_you(&mut self, cx: &mut Context<Self>) {
        if let Some(row) = self.needs_you().into_iter().next() {
            self.select_row(&row, cx);
        }
    }

    /// The account footer: machine, account and its 5-hour quota.
    fn account(&self, rail: bool) -> impl IntoElement {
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
        if rail {
            return div().flex().justify_center().child(avatar);
        }
        let line2 = if self.offline.is_some() {
            let base = self.client.as_ref().map(|c| c.base()).unwrap_or("");
            let host = base.split("://").nth(1).unwrap_or(base);
            format!("offline \u{b7} {host}")
        } else {
            let usage = self.usage.as_ref();
            let account = usage
                .map(|u| u.cli.clone())
                .filter(|c| !c.is_empty())
                .or_else(|| self.stats.clis.first().cloned())
                .unwrap_or_else(|| "Claude".into());
            match usage.and_then(|u| u.session.as_ref()) {
                Some(w) => format!("{account} \u{b7} {}% of 5h", w.percent.round() as i64),
                None => account,
            }
        };
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(8.))
            .pt(px(12.))
            .pb(px(8.))
            .border_t_1()
            .border_color(t.line)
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
                            .text_size(px(12.))
                            .text_color(if self.offline.is_some() { t.ask } else { t.text3 })
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(line2),
                    ),
            )
            .child(ico("caret-up-down", 16., t.text3))
    }

    fn render_rail(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::calm();
        let needs = !self.needs_you().is_empty();
        let item = |id: &'static str, child: AnyElement| {
            div()
                .id(id)
                .size(px(40.))
                .rounded(px(10.))
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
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
        let bell = div()
            .relative()
            .child(ico("bell", 18., t.text2))
            .when(needs, |d| {
                // `.nav a.ask::after`: an 8px dot ringed in the canvas colour.
                d.child(
                    div()
                        .absolute()
                        .top(px(-3.))
                        .right(px(-3.))
                        .size(px(12.))
                        .rounded_full()
                        .bg(t.ask)
                        .border_2()
                        .border_color(t.canvas),
                )
            });
        let nav = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(1.))
            .child(item("rail-new", new.into_any_element()).on_click(
                cx.listener(|_, _: &ClickEvent, window, cx| window.dispatch_action(Box::new(NewSession), cx)),
            ))
            .child(
                item("rail-search", ico("magnifying-glass", 18., t.text2).into_any_element())
                    .on_click(cx.listener(|_, _: &ClickEvent, window, cx| window.dispatch_action(Box::new(Search), cx))),
            )
            .child(
                item("rail-needs", bell.into_any_element())
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.open_needs_you(cx))),
            )
            .child(
                item("rail-sessions", ico("chat-circle-text", 18., t.text2).into_any_element())
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.collapsed = false;
                        cx.notify();
                    })),
            )
            .child(item("rail-reviews", ico("eye", 18., t.text2).into_any_element()))
            .child(item("rail-usage", ico("chart-bar", 18., t.text2).into_any_element()));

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
            .child(self.account(true))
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
        .hover(|s| s.bg(rgb(0xf4f2ee)))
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

fn group_label(label: &'static str) -> impl IntoElement {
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

/// A row's right side: a blue clock while running, amber "Needs you", or a
/// quiet note.
fn row_status(row: &SessionSummary, t: &Theme) -> Option<gpui::Div> {
    let (text, color, weight): (String, Rgba, FontWeight) = match row.state {
        SessionState::Running => {
            let text = match row.turn_started_ms {
                Some(start) => clock(now_ms() - start),
                None => row.note.clone()?,
            };
            (text, t.run, FontWeight::NORMAL)
        }
        SessionState::AwaitingPermission => {
            (row.note.clone().unwrap_or_else(|| "Needs you".into()), t.ask, FontWeight::MEDIUM)
        }
        SessionState::Starting => (row.note.clone().unwrap_or_else(|| "Starting".into()), t.text3, FontWeight::NORMAL),
        _ => (row.note.clone()?, t.text3, FontWeight::NORMAL),
    };
    Some(div().flex_none().ml_auto().text_size(px(12.)).font_weight(weight).text_color(color).child(text))
}
