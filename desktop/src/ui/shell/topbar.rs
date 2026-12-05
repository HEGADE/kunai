// The top bar (54px): the session's title with its project in grey and a
// caret (the session's menu), and on the right its state ("Working 1:42"
// behind a blue dot), Share and the header's other actions. On the other
// screens it names the screen instead.

use super::sidebar::ico;
use super::{Screen, Shell, no_drag, now_ms};
use crate::api::chat::{clock, project_name};
use crate::api::socket::ConnStatus;
use crate::model::SessionState;
use crate::theme;
use gpui::{AnyElement, ClickEvent, Context, FontWeight, IntoElement, Rgba, Window, div, prelude::*, px, rgb};

impl Shell {
    /// The open session's (title, project, status line, status colour).
    fn heading(&self) -> (String, Option<String>, Option<(String, Rgba, bool)>) {
        let t = theme::calm();
        if let Some(rows) = &self.fixture_rows {
            let row = rows.iter().find(|r| Some(&*r.id) == self.selected.as_deref());
            let title = row.map(|r| r.title.clone()).unwrap_or_default();
            let status = row.and_then(|r| match r.state {
                SessionState::Running => Some((format!("Working {}", r.note.clone().unwrap_or_default()), t.run, true)),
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
        // that is not happening.
        let status = match open.status {
            ConnStatus::Gone => Some(("Ended".into(), t.text3, false)),
            ConnStatus::Offline => Some(("Reconnecting".into(), t.text3, false)),
            _ if !chat.heard => None,
            _ => match chat.state.as_str() {
                "running" => {
                    let elapsed = chat.turn_started_ms.map(|s| format!(" {}", clock(now_ms() - s))).unwrap_or_default();
                    Some((format!("Working{elapsed}"), t.run, true))
                }
                "awaiting_permission" => Some(("Needs you".into(), t.ask, true)),
                _ => chat.note().map(|n| (format!("Loop {n}"), t.run, true)),
            },
        };
        (title, project, status)
    }

    pub(super) fn render_topbar(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::calm();
        let session = self.screen == Screen::Session;
        let (title, project, status) = match self.screen {
            Screen::Home => ("New session".into(), None, None),
            Screen::Usage => ("Usage".into(), None, None),
            Screen::Reviews => ("Reviews".into(), None, None),
            Screen::Settings => ("Settings".into(), None, None),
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
            .font_weight(FontWeight::MEDIUM)
            .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(title))
            .children(project.map(|p| div().flex_none().font_weight(FontWeight::NORMAL).text_color(t.text3).child(p)))
            .when(session, |d| {
                d.cursor_pointer()
                    .hover(|s| s.bg(theme::calm().sunk))
                    .child(ico("caret-down", 14., t.text3))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        let id = this.open.as_ref().map(|o| o.id.clone()).or_else(|| this.selected.clone());
                        if let Some(id) = id {
                            let at = Shell::under_bar(this.sidebar_width() + 16.);
                            this.open_menu(&id, at, cx);
                        }
                    }))
            });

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
                        let ring = if color == t.run { t.run_soft } else { rgb(0xf6e3cf) };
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
        if session {
            // Shared is a state, not just an action, so the button says so at
            // rest: a link you forgot you made is the failure to avoid.
            let id = self.open.as_ref().map(|o| o.id.clone()).or_else(|| self.selected.clone());
            let shared = self.shared.as_ref().is_some_and(|(s, on)| Some(s) == id.as_ref() && *on);
            right = right.child(
                no_drag(div().id("share"))
                    .h(px(32.))
                    .px(px(12.))
                    .rounded(px(9.))
                    .bg(t.box_bg)
                    .border_1()
                    .border_color(if shared { t.ok } else { t.line_strong })
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .text_size(px(13.5))
                    .font_weight(FontWeight::MEDIUM)
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::calm().canvas))
                    .child(ico("export", 16., if shared { t.ok } else { t.text }))
                    .child(if shared { "Shared" } else { "Share" })
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        if let Some(id) = id.clone() {
                            this.open_share(&id, window, cx);
                        }
                    })),
            );
            right = right.child(
                no_drag(div().id("more"))
                    .size(px(32.))
                    .rounded(px(8.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::calm().sunk))
                    .child(ico("dots-three", 18., t.text2))
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.open_more(window, cx))),
            );
        }

        // The empty part of the bar is the window's title bar: it drags.
        self.drag_area(div().id("topbar"), cx)
            .h(px(54.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(6.))
            .pl(px(16.))
            .pr(px(14.))
            .child(title_el)
            .child(right)
            .into_any_element()
    }
}
