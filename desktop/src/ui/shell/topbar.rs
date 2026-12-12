// The top bar (54px): the session's title with its project in grey and a
// caret (the session's menu), and on the right its state ("Needs you",
// "Ended", a loop's progress) and the session's action icons (actions.rs). On the
// other screens it names the screen instead.

use super::sidebar::ico;
use super::{Screen, Shell, no_drag};
use crate::api::chat::project_name;
use crate::api::socket::ConnStatus;
use crate::model::SessionState;
use crate::theme;
use gpui::{AnyElement, ClickEvent, Context, FontWeight, IntoElement, Rgba, Window, div, prelude::*, px};

impl Shell {
    /// The open session's (title, project, status line, status colour).
    fn heading(&self) -> (String, Option<String>, Option<(String, Rgba, bool)>) {
        let t = theme::calm();
        if let Some(rows) = &self.fixture_rows {
            let row = rows.iter().find(|r| Some(&*r.id) == self.selected.as_deref());
            let title = row.map(|r| r.title.clone()).unwrap_or_default();
            let status = row.and_then(|r| match r.state {
                SessionState::AwaitingPermission => Some(("Needs you".into(), t.ask, true)),
                _ => None,
            });
            return (title, row.and_then(|r| r.project.clone()), status);
        }
        let Some(open) = &self.open else { return (String::new(), None, None) };
        let chat = &open.chat;
        let meta = self.live.iter().find(|m| m.id == open.id);
        let project = meta
            .and_then(|m| [m.repo.as_str(), m.project.as_str(), m.cwd.as_str()].into_iter().find(|p| !p.is_empty()))
            .and_then(project_name)
            .or_else(|| project_name(&chat.cwd));
        // An untitled session is called by its folder, as the sidebar calls it,
        // and the folder is then not repeated beside it.
        let (title, project) = match meta.map(|m| m.title.trim()).filter(|t| !t.is_empty()) {
            Some(t) if chat.title.trim().is_empty() => (t.to_string(), project),
            _ if !chat.title.trim().is_empty() => (chat.display_title(), project),
            _ => match project {
                Some(p) => (p, None),
                None => (chat.display_title(), None),
            },
        };
        // Only states worth trusting are named: a resumed session reports
        // `starting` until its first prompt, so naming it would claim work
        // that is not happening. A running turn is not named here at all: the
        // conversation already shows it working, and the owner found a
        // "Working 0:10" clock in the bar to be noise.
        let status = match open.status {
            ConnStatus::Gone => Some(("Ended".into(), t.text3, false)),
            ConnStatus::Offline => Some(("Reconnecting".into(), t.text3, false)),
            _ if !chat.heard => None,
            _ => match chat.state.as_str() {
                "awaiting_permission" => Some(("Needs you".into(), t.ask, true)),
                _ => chat.note().map(|n| (format!("Loop {n}"), t.run, true)),
            },
        };
        (title, project, status)
    }

    pub(super) fn render_topbar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::calm();
        let session = self.screen == Screen::Session;
        let (title, project, status) = match self.screen {
            Screen::Home => ("New session".into(), None, None),
            // These screens open with a header of their own that names them
            // and holds their controls; saying it again up here read as the
            // page being titled twice.
            Screen::Usage | Screen::Reviews => (String::new(), None, None),
            Screen::Session => self.heading(),
        };

        let title_el = no_drag(div().id("title"))
            .h(px(34.))
            .px(px(10.))
            .rounded(px(10.))
            .flex()
            .items_center()
            .gap(px(6.))
            .min_w_0()
            .text_size(px(15.))
            // The New session screen's title is the design's 15 semibold.
            .font_weight(if self.screen == Screen::Home { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
            .when(title.is_empty(), |d| d.invisible())
            .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(title))
            .children(project.map(|p| div().flex_none().font_weight(FontWeight::NORMAL).text_color(t.text3).child(p)))
            .when(session, |d| {
                d.cursor_pointer()
                    .hover(|s| s.bg(theme::calm().sunk))
                    .child(ico("caret-down", 14., t.text3))
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        let id = this.open.as_ref().map(|o| o.id.clone()).or_else(|| this.selected.clone());
                        if let Some(id) = id {
                            let at = Shell::under_bar(this.title_x(window));
                            this.open_menu(&id, at, window, cx);
                        }
                    }))
            });

        // With more than one session open, the title becomes the active tab
        // of a strip: each tab names its session and carries its live state.
        let tabbed = session && self.fixture_rows.is_none() && self.tabs.len() > 1;
        let left = if tabbed {
            let active = self.open.as_ref().map(|o| o.id.clone());
            let mut strip = div().id("tabs").flex_1().min_w_0().flex().items_center().gap(px(4.)).overflow_x_scroll();
            let mut title_el = Some(title_el);
            for id in self.tabs.clone() {
                if Some(&id) == active.as_ref()
                    && let Some(el) = title_el.take()
                {
                    // The active tab is the one raised surface, and keeps the
                    // title's caret for the session's menu.
                    // It keeps its full title (up to 420px) when the strip is
                    // crowded; the other tabs give way instead. It used to be
                    // the one that shrank, so with a few tabs open the title
                    // of the session in front of you read "kun...".
                    let (dot, _) = self.tab_state(&id);
                    strip = strip.child(
                        div()
                            .flex_none()
                            .max_w(px(420.))
                            .h(px(36.))
                            .pl(px(10.))
                            .pr(px(4.))
                            .rounded(px(11.))
                            .bg(t.box_bg)
                            .border_1()
                            .border_color(t.line_strong)
                            .flex()
                            .items_center()
                            .child(div().size(px(7.)).flex_none().rounded_full().bg(dot))
                            .child(el.px(px(6.)).h(px(30.)).rounded(px(8.)))
                            .child(self.tab_close(&id, cx)),
                    );
                } else {
                    strip = strip.child(self.tab(&id, cx));
                }
            }
            strip.into_any_element()
        } else if self.screen == Screen::Usage
            && let Some(v) = self.usage_view.clone()
        {
            // The Usage screen's own controls ride in the bar, so the screen
            // has one band of chrome rather than a bar over a header.
            v.update(cx, |v, cx| v.toolbar(cx))
        } else {
            title_el.into_any_element()
        };

        let mut right = div().ml_auto().flex().items_center().gap(px(4.)).flex_none();
        if let Some((text, color, dot)) = status {
            right = right.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .mr(px(8.))
                    .text_size(px(13.))
                    .text_color(t.text2)
                    .when(dot, |d| {
                        // The 7px dot with its 3px soft ring.
                        let ring = if color == t.run { t.run_soft } else { t.ask_ring };
                        d.child(
                            div()
                                .size(px(13.))
                                .rounded_full()
                                .bg(ring)
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(div().size(px(7.)).rounded_full().bg(color)),
                        )
                    })
                    .child(text),
            );
        }
        right = right.child(self.theme_button(cx));
        if session {
            right = right.children(self.render_actions(cx));
        }

        // Closed, the bar starts just after the rail, which holds the window
        // buttons and the expand button itself.
        let usage = self.screen == Screen::Usage && self.usage_view.is_some();
        let left_pad = if self.collapsed { super::rail::bar_pad(window) } else if usage { 25. } else { 16. };
        // The empty part of the bar is the window's title bar: it drags.
        self.drag_area(div().id("topbar"), cx)
            .h(px(if usage { 64. } else { 54. }))
            .when(usage, |d| d.border_b_1().border_color(theme::astra().line))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(6.))
            .pl(px(left_pad))
            .pr(px(if usage { 20. } else { 14. } + if crate::ui::wincontrols::SHOWN && !self.settings_open() { crate::ui::wincontrols::RESERVE } else { 0. }))
            .child(left)
            .child(right)
            .into_any_element()
    }

    /// A tab's dot colour and label: blue while it works, amber when it needs
    /// you, green when idle, grey when it cannot be reached or has ended.
    fn tab_state(&self, id: &str) -> (Rgba, String) {
        let t = theme::calm();
        let meta = self.live.iter().find(|m| m.id == id);
        let Some(o) = self.tab_session(id) else { return (t.text3, String::new()) };
        let label = [o.chat.title.trim(), meta.map(|m| m.title.trim()).unwrap_or("")]
            .into_iter()
            .find(|s| !s.is_empty())
            .map(crate::api::chat::display_title)
            .or_else(|| project_name(&o.chat.cwd))
            .or_else(|| meta.and_then(|m| project_name(&m.cwd)))
            .unwrap_or_else(|| "session".into());
        let dot = match (o.status, o.chat.state.as_str()) {
            (ConnStatus::Offline | ConnStatus::Gone, _) => t.text3,
            (_, "awaiting_permission") => t.ask,
            // Only a running turn is blue: a session still `starting` is doing nothing
            // yet, and a dot claiming work that is not happening is the lie to avoid.
            (_, "running") => t.run,
            _ if o.chat.heard => t.ok,
            _ => t.text3,
        };
        (dot, label)
    }

    /// An inactive tab: its dot, its name, and a close button.
    fn tab(&self, id: &str, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::calm();
        let (dot, label) = self.tab_state(id);
        let sid = id.to_string();
        // An inactive tab narrows when the strip is crowded, down to its dot,
        // a few letters and its close button.
        no_drag(div().id(gpui::SharedString::from(format!("tab-{id}"))))
            .flex_shrink(1.)
            .min_w(px(72.))
            .max_w(px(190.))
            .h(px(32.))
            .pl(px(10.))
            .pr(px(4.))
            .rounded(px(9.))
            .flex()
            .items_center()
            .gap(px(7.))
            .text_size(px(13.5))
            .text_color(t.text2)
            .cursor_pointer()
            .hover(|s| s.bg(theme::calm().sunk))
            .child(div().size(px(7.)).flex_none().rounded_full().bg(dot))
            .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(label))
            .child(self.tab_close(id, cx))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.open_session(&sid, cx)))
            .into_any_element()
    }

    /// The x on a tab. Closing only detaches: the session keeps running.
    fn tab_close(&self, id: &str, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        let sid = id.to_string();
        no_drag(div().id(gpui::SharedString::from(format!("tabx-{id}"))))
            .size(px(22.))
            .flex_none()
            .rounded(px(6.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.bg(theme::calm().line))
            .child(ico("x", 11., t.text3))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                cx.stop_propagation();
                this.close_tab(&sid, cx);
            }))
    }

    /// The moon (in light) or the sun (in dark): the other appearance, one
    /// click away on every screen.
    fn theme_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        let glyph = if t.dark { "sun" } else { "moon" };
        no_drag(div().id("theme-toggle"))
            .relative()
            .size(px(30.))
            .flex_none()
            .rounded_full()
            .border_1()
            .border_color(t.line_strong)
            .bg(t.box_bg)
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.bg(theme::calm().sunk))
            .child(ico(glyph, 15., t.text2))
            .child(self.reveal_anchor())
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.switch_theme(window, cx)))
    }
}
