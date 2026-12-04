// The new-session screen: "What should kunai work on?", the message box, and
// what the session will start with (project, machine, model) as pills. Sending
// creates the session in the chosen folder and sends the text as its first
// prompt. The message box is the conversation side's Composer; the pills sit
// under it because the box's insides are that side's to draw.

use super::Shell;
use super::sidebar::ico;
use crate::api::chat::project_name;
use crate::model::SessionState;
use crate::theme;
use gpui::{
    AnyElement, Anchor, ClickEvent, Context, FontWeight, IntoElement, SharedString, Window, anchored, deferred, div,
    prelude::*, px,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Menu {
    Project,
    Model,
}

const MODELS: [&str; 4] = ["opus", "sonnet", "haiku", "fable"];

/// "opus" -> "Opus", the label a family alias shows before a version is known.
pub(super) fn model_name(alias: &str) -> String {
    let mut c = alias.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// "/home/me/coding/kunai" -> "~/coding/kunai".
fn compact_path(path: &str) -> String {
    match std::env::var("HOME") {
        Ok(home) if !home.is_empty() && path.starts_with(&home) => format!("~{}", &path[home.len()..]),
        _ => path.to_string(),
    }
}

impl Shell {
    pub(super) fn render_home(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let project = self.home.project.as_deref().and_then(project_name).unwrap_or_else(|| "Pick a folder".into());
        let model = crate::api::chat::model_label(&self.home.model, &self.stats.model_versions);
        let menu = self.home.menu;

        let pills = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .mt(px(10.))
            .px(px(12.))
            .child(self.pill("pill-project", "folder-simple", project, Some(Menu::Project), menu == Some(Menu::Project), cx))
            .child(self.pill("pill-machine", "hard-drives", self.machine_name(), None, false, cx))
            .child(self.pill("pill-model", "sparkle", model, Some(Menu::Model), menu == Some(Menu::Model), cx));

        div()
            .id("home")
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .px(px(28.))
            .pb(px(60.))
            .child(
                div()
                    .font_family(theme::SERIF)
                    .text_size(px(34.))
                    .mb(px(22.))
                    .child("What should kunai work on?"),
            )
            .child(div().w_full().max_w(px(680.)).child(self.home_composer.clone()).child(pills))
            .child(self.starts(cx))
            .into_any_element()
    }

    fn pill(
        &self,
        id: &'static str,
        icon: &'static str,
        value: String,
        menu: Option<Menu>,
        open: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = theme::calm();
        let mut el = div()
            .id(id)
            .relative()
            .h(px(30.))
            .pl(px(10.))
            .pr(px(9.))
            .rounded(px(9.))
            .border_1()
            .border_color(t.line)
            .bg(t.box_bg)
            .flex()
            .items_center()
            .gap(px(6.))
            .text_size(px(13.))
            .font_weight(FontWeight::MEDIUM)
            .child(ico(icon, 16., t.text3))
            .child(div().text_color(t.text).child(value));
        if let Some(m) = menu {
            el = el
                .cursor_pointer()
                .hover(|s| s.bg(theme::calm().canvas))
                .child(ico("caret-down", 14., t.text3))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.home.menu = if this.home.menu == Some(m) { None } else { Some(m) };
                    cx.notify();
                }));
            if open {
                el = el.child(self.menu(m, cx));
            }
        }
        el
    }

    fn menu(&self, which: Menu, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        let items: Vec<(String, String, bool)> = match which {
            Menu::Project => self
                .project_choices()
                .into_iter()
                .take(12)
                .map(|p| {
                    let on = self.home.project.as_deref() == Some(p.as_str());
                    (project_name(&p).unwrap_or_else(|| p.clone()), p, on)
                })
                .collect(),
            Menu::Model => MODELS
                .iter()
                .map(|m| {
                    (crate::api::chat::model_label(m, &self.stats.model_versions), m.to_string(), self.home.model == *m)
                })
                .collect(),
        };
        let mut list = div()
            .w(px(240.))
            .p(px(4.))
            .rounded(px(12.))
            .bg(t.box_bg)
            .border_1()
            .border_color(t.line)
            .shadow_lg()
            .flex()
            .flex_col()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.home.menu = None;
                cx.notify();
            }));
        if items.is_empty() {
            list = list.child(div().px(px(10.)).py(px(8.)).text_size(px(13.)).text_color(t.text3).child("No folders yet"));
        }
        for (i, (label, value, on)) in items.into_iter().enumerate() {
            let detail = (which == Menu::Project).then(|| value.clone());
            list = list.child(
                div()
                    .id(SharedString::from(format!("menu-{i}")))
                    .px(px(10.))
                    .py(px(6.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .when(on, |d| d.bg(t.sunk))
                    .hover(|s| s.bg(theme::calm().sunk))
                    .child(div().text_size(px(13.5)).font_weight(FontWeight::MEDIUM).child(label))
                    .children(detail.map(|d| {
                        div()
                            .text_size(px(11.5))
                            .text_color(t.text3)
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(d)
                    }))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        match which {
                            Menu::Project => this.home.project = Some(value.clone()),
                            Menu::Model => {
                                this.home.model = value.clone();
                                let label = crate::api::chat::model_label(&value, &this.stats.model_versions);
                                this.home_composer.update(cx, |c, cx| c.set_state(false, label, None, cx));
                            }
                        }
                        this.home.menu = None;
                        cx.notify();
                    })),
            );
        }
        deferred(anchored().anchor(Anchor::TopLeft).snap_to_window_with_margin(px(8.)).child(div().mt(px(36.)).child(list)))
            .priority(1)
    }

    /// Cards under the box: the codebases with work in them, one tap to aim
    /// the new session there.
    fn starts(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        let mut cards: Vec<(String, String, usize, String)> = Vec::new();
        // Live sessions first (they say how many are working), then the
        // codebases of Recent.
        let live = self.live.iter().map(|m| {
            let working = crate::api::sidebar::state_of(&m.state) != SessionState::Idle;
            ([m.repo.as_str(), m.project.as_str(), m.cwd.as_str()], working as usize, m.branch.as_str())
        });
        let recent =
            self.history.iter().map(|h| ([h.repo.as_str(), h.project.as_str(), h.cwd.as_str()], 0, h.branch.as_str()));
        for (paths, working, branch) in live.chain(recent) {
            let Some(path) = paths.into_iter().find(|p| !p.is_empty()) else { continue };
            match cards.iter_mut().find(|c| c.1 == path) {
                Some(c) => c.2 += working,
                None => cards.push((project_name(path).unwrap_or_default(), path.to_string(), working, branch.to_string())),
            }
        }
        let mut row = div().flex().flex_wrap().justify_center().gap(px(10.)).mt(px(18.));
        for (i, (name, path, n, branch)) in cards.into_iter().take(3).enumerate() {
            let mut parts = Vec::new();
            if n > 0 {
                parts.push(format!("{n} working"));
            }
            if !branch.is_empty() {
                parts.push(branch);
            }
            if parts.is_empty() {
                parts.push(compact_path(&path));
            }
            let sub = parts.join(" \u{b7} ");
            let on = self.home.project.as_deref() == Some(path.as_str());
            row = row.child(
                div()
                    .id(SharedString::from(format!("start-{i}")))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .pl(px(12.))
                    .pr(px(14.))
                    .py(px(10.))
                    .rounded(px(12.))
                    .border_1()
                    .border_color(if on { t.line_strong } else { t.line })
                    .bg(t.canvas)
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::calm().box_bg))
                    .child(ico("folder-simple", 16., t.text3))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(div().text_size(px(14.)).font_weight(FontWeight::MEDIUM).line_height(px(18.)).child(name))
                            .child(div().text_size(px(12.5)).text_color(t.text3).child(sub)),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.home.project = Some(path.clone());
                        cx.notify();
                    })),
            );
        }
        row
    }
}
