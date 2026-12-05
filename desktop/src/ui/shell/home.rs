// The new-session screen: "What should kunai work on?", the message box, and
// what the session will start with as pills: the folder (any folder, through
// the browser), the machine, the account when there is more than one, and
// where the work happens (this checkout or a worktree of its own, the web's
// WorktreeChoice). Sending creates the session there and sends the text as
// its first prompt. The message box is the conversation side's Composer; the
// pills sit under it because the box's insides are that side's to draw.

use super::overlay::{heading, item, note, panel, sep};
use super::sidebar::ico;
use super::{Shell, forms, toast};
use crate::api::chat::project_name;
use crate::model::SessionState;
use crate::theme;
use gpui::{AnyElement, ClickEvent, Context, FontWeight, IntoElement, SharedString, Window, div, point, prelude::*, px};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pick {
    Project,
    Machine,
    Account,
    Worktree,
    Branch,
}

/// "/home/me/coding/kunai" -> "~/coding/kunai".
pub(super) fn compact_path(path: &str) -> String {
    match std::env::var("HOME") {
        Ok(home) if !home.is_empty() && path.starts_with(&home) => format!("~{}", &path[home.len()..]),
        _ => path.to_string(),
    }
}

impl Shell {
    pub(super) fn render_home(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let project = self.home.project.as_deref().and_then(project_name).unwrap_or_else(|| "Pick a folder".into());
        let open = match &self.overlay {
            Some(super::Overlay::Pick { which, .. }) => Some(*which),
            _ => None,
        };
        let repo = self.home.project.as_ref().is_some_and(|p| self.home.is_repo.get(p) == Some(&true));
        let account = if self.home.cli.is_empty() { self.stats.clis.first().cloned().unwrap_or_else(|| "Claude".into()) } else { self.home.cli.clone() };

        let mut pills = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .mt(px(10.))
            .px(px(12.))
            .child(self.pill("pill-project", "folder-simple", project, Pick::Project, open, cx))
            .child(self.pill("pill-machine", "hard-drives", self.machine_name(), Pick::Machine, open, cx));
        if self.stats.clis.len() > 1 {
            pills = pills.child(self.pill("pill-account", "user-circle", account, Pick::Account, open, cx));
        }
        if repo {
            let label = if self.home.worktree { "New worktree" } else { "This checkout" };
            pills = pills.child(self.pill("pill-worktree", "git-branch", label.into(), Pick::Worktree, open, cx));
            if self.home.worktree {
                let base = if self.home.wt_base.is_empty() {
                    self.home.branches.as_ref().map(|(_, b)| b.default.clone()).filter(|b| !b.is_empty()).unwrap_or_else(|| "default branch".into())
                } else {
                    self.home.wt_base.clone()
                };
                pills = pills.child(self.pill("pill-branch", "git-branch", format!("from {base}"), Pick::Branch, open, cx));
            }
        }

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
            .child(div().font_family(theme::SERIF).text_size(px(34.)).mb(px(22.)).child("What should kunai work on?"))
            .child(div().w_full().max_w(px(680.)).child(self.home_composer.clone()).child(pills).child(self.starts(cx)))
            .into_any_element()
    }

    fn pill(&self, id: &'static str, icon: &'static str, value: String, which: Pick, open: Option<Pick>, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        let on = open == Some(which);
        div()
            .id(id)
            .h(px(30.))
            .pl(px(10.))
            .pr(px(9.))
            .rounded(px(9.))
            .border_1()
            .border_color(if on { t.line_strong } else { t.line })
            .bg(t.box_bg)
            .flex()
            .items_center()
            .gap(px(6.))
            .text_size(px(13.))
            .font_weight(FontWeight::MEDIUM)
            .cursor_pointer()
            .hover(|s| s.bg(theme::calm().canvas))
            .child(ico(icon, 16., t.text3))
            .child(div().text_color(t.text).child(value))
            .child(ico("caret-down", 14., t.text3))
            .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                let p = ev.position();
                let at = point(p.x - px(40.), p.y + px(20.));
                this.open_pick(which, at, cx);
            }))
    }

    pub(super) fn render_pick(&self, which: Pick, cx: &mut Context<Self>) -> impl IntoElement {
        let pick = |this: &mut Shell, window: &mut Window, cx: &mut Context<Shell>| this.close_overlay(window, cx);
        match which {
            Pick::Project => {
                let mut p = panel(280.).child(heading("Start in"));
                let choices = self.project_choices();
                if choices.is_empty() {
                    p = p.child(note("No folders yet"));
                }
                for (i, path) in choices.into_iter().take(10).enumerate() {
                    let on = self.home.project.as_deref() == Some(path.as_str());
                    let label = project_name(&path).unwrap_or_else(|| path.clone());
                    p = p.child(item(SharedString::from(format!("proj-{i}")), label, Some(compact_path(&path)), on, false).on_click(cx.listener(
                        move |this, _: &ClickEvent, w, cx| {
                            pick(this, w, cx);
                            this.set_home_project(path.clone(), cx);
                        },
                    )));
                }
                p.child(sep()).child(
                    item("proj-browse", "Choose a folder\u{2026}", Some("Any folder on this machine".into()), false, false)
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.open_browse(forms::Purpose::NewSession, cx))),
                )
            }
            Pick::Machine => {
                let mut p = panel(300.).child(heading("Start on"));
                let base = self.client.as_ref().map(|c| c.base().to_string()).unwrap_or_default();
                let machines = if self.machines.is_empty() {
                    vec![super::net::Machine { id: "self".into(), label: self.machine_name(), url: String::new(), is_self: true }]
                } else {
                    self.machines.clone()
                };
                for (i, m) in machines.into_iter().enumerate() {
                    let url = if m.is_self || m.url.is_empty() { self.home_server.clone() } else { m.url.clone() };
                    let on = url.trim_end_matches('/') == base || (self.client.is_none() && m.is_self);
                    let hint = Some(if m.is_self { "this machine".to_string() } else { m.url.clone() });
                    p = p.child(item(SharedString::from(format!("hm-{i}")), m.label.clone(), hint, on, false).on_click(cx.listener(
                        move |this, _: &ClickEvent, w, cx| {
                            pick(this, w, cx);
                            if this.fixture_rows.is_some() {
                                return toast::info(cx, "Not connected to a server", None);
                            }
                            this.switch_machine(m.clone(), cx);
                        },
                    )));
                }
                if self.machines.len() <= 1 {
                    p = p.child(note("Other machines on your tailnet that run kunai appear here."));
                }
                p
            }
            Pick::Account => {
                let current = if self.home.cli.is_empty() { self.stats.clis.first().cloned().unwrap_or_default() } else { self.home.cli.clone() };
                let mut p = panel(280.).child(heading("Account"));
                for (i, cli) in self.stats.clis.clone().into_iter().enumerate() {
                    let on = cli == current;
                    let hint = self.stats.provider_models.get(&cli).cloned();
                    p = p.child(item(SharedString::from(format!("ha-{i}")), cli.clone(), hint, on, false).on_click(cx.listener(
                        move |this, _: &ClickEvent, w, cx| {
                            pick(this, w, cx);
                            this.home.cli = cli.clone();
                            cx.notify();
                        },
                    )));
                }
                p
            }
            Pick::Worktree => {
                let current = self.home.branches.as_ref().and_then(|(_, b)| b.refs.iter().find(|r| r.current).map(|r| r.name.clone()));
                panel(300.)
                    .child(heading("Where should this work happen"))
                    .child(item("wt-checkout", "This checkout", current, !self.home.worktree, false).on_click(cx.listener(
                        move |this, _: &ClickEvent, w, cx| {
                            pick(this, w, cx);
                            this.home.worktree = false;
                            cx.notify();
                        },
                    )))
                    .child(item("wt-new", "New worktree", Some("its own branch, in parallel".into()), self.home.worktree, false).on_click(
                        cx.listener(move |this, _: &ClickEvent, w, cx| {
                            pick(this, w, cx);
                            this.home.worktree = true;
                            cx.notify();
                        }),
                    ))
                    .child(note("A worktree is its own checkout of this repository, so another agent can work there without touching the main one. git's own worktree feature."))
            }
            Pick::Branch => {
                let mut p = panel(300.).child(heading("Cut the worktree from"));
                match &self.home.branches {
                    None => p = p.child(note("Reading the branches\u{2026}")),
                    Some((_, b)) => {
                        let current = if self.home.wt_base.is_empty() { b.default.clone() } else { self.home.wt_base.clone() };
                        let list = div().id("branches").max_h(px(320.)).overflow_y_scroll().flex().flex_col();
                        let mut list = list;
                        for (i, r) in b.refs.iter().enumerate() {
                            let name = r.name.clone();
                            let hint = (r.name == b.default).then(|| "default".to_string());
                            list = list.child(item(SharedString::from(format!("br-{i}")), r.name.clone(), hint, name == current, false).on_click(
                                cx.listener(move |this, _: &ClickEvent, w, cx| {
                                    pick(this, w, cx);
                                    this.home.wt_base = name.clone();
                                    cx.notify();
                                }),
                            ));
                        }
                        p = p.child(list);
                    }
                }
                p
            }
        }
    }

    /// Cards under the box: the codebases with work in them, one tap to aim
    /// the new session there.
    fn starts(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        let mut cards: Vec<(String, String, usize, String)> = Vec::new();
        // Live sessions first (they say how many are working), then the
        // codebases of Recent.
        let live = self.live.iter().map(|m| {
            let working = matches!(crate::api::sidebar::state_of(&m.state), SessionState::Running | SessionState::AwaitingPermission);
            ([m.repo.as_str(), m.project.as_str(), m.cwd.as_str()], working as usize, m.branch.as_str())
        });
        let recent = self.history.iter().map(|h| ([h.repo.as_str(), h.project.as_str(), h.cwd.as_str()], 0, h.branch.as_str()));
        for (paths, working, branch) in live.chain(recent) {
            let Some(path) = paths.into_iter().find(|p| !p.is_empty()) else { continue };
            match cards.iter_mut().find(|c| c.1 == path) {
                Some(c) => c.2 += working,
                None => cards.push((project_name(path).unwrap_or_default(), path.to_string(), working, branch.to_string())),
            }
        }
        // Three equal columns under the box, so the cards line up with it
        // whatever their names; a long path is cut, never allowed to widen one.
        let mut row = div().w_full().flex().gap(px(10.)).mt(px(18.)).px(px(12.));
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
                    .flex_1()
                    .min_w_0()
                    .max_w(px(210.))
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
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .line_height(px(18.))
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .child(name),
                            )
                            .child(div().text_size(px(12.5)).text_color(t.text3).whitespace_nowrap().overflow_hidden().text_ellipsis().child(sub)),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.set_home_project(path.clone(), cx))),
            );
        }
        row
    }
}
