// Where a new session's work happens, chosen on the new-session screen: this
// checkout, or a worktree of its own (the web's WorktreeStart). The choice is
// the "This checkout" pill; picking New worktree keeps its panel open to say
// the rest of what a worktree is decided by: what it is called (optional,
// since the first message names it otherwise) and what runs in it before the
// agent may touch it. That setup is arbitrary shell run on the machine, so it
// is shown before anything is made, never discovered afterwards.

use super::input::{InputEvent, TextInput};
use super::astrapop::{glyph, pop, pop_detail, pop_heading, pop_row, pop_sep};
use super::sidebar::ico;
use super::{Shell, toast};
use crate::api::worktrees::{NewWorktree, SetupProposal, slug_preview};
use crate::theme;
use gpui::{AnyElement, ClickEvent, Context, Entity, FontWeight, IntoElement, Subscription, Window, div, prelude::*, px};

#[derive(Default)]
pub(super) struct WtStart {
    /// The optional name, typed in the worktree panel.
    name: Option<(Entity<TextInput>, Subscription)>,
    /// What a new worktree of this repository runs first, once asked.
    setup: Option<(String, SetupProposal)>,
}

impl Shell {
    /// The name typed for the next worktree, trimmed ("" lets the first
    /// message name it).
    fn wt_name(&self, cx: &gpui::App) -> String {
        self.wts.name.as_ref().map(|(i, _)| i.read(cx).text().trim().to_string()).unwrap_or_default()
    }

    /// The worktree the new session asks for, when it asks for one.
    pub(super) fn new_worktree(&self, cwd: &str, cx: &gpui::App) -> Option<NewWorktree> {
        (self.home.worktree && self.home.is_repo.get(cwd) == Some(&true)).then(|| NewWorktree {
            repo: cwd.to_string(),
            base: self.home.wt_base.clone(),
            name: self.wt_name(cx),
        })
    }

    /// A session was started from it: the next one is named afresh.
    pub(super) fn wt_started(&mut self, cx: &mut Context<Self>) {
        if let Some((input, _)) = &self.wts.name {
            input.update(cx, |i, cx| i.set_text("", cx));
        }
    }

    /// Reads what a new worktree of the chosen repository would run first,
    /// once per repository.
    pub(super) fn probe_wt_setup(&mut self, cx: &mut Context<Self>) {
        let Some(repo) = self.home.project.clone() else { return };
        if self.wts.setup.as_ref().is_some_and(|(r, _)| *r == repo) || self.client.is_none() {
            return;
        }
        self.wts.setup = Some((repo.clone(), SetupProposal::default()));
        self.call(cx, { let r = repo.clone(); move |c| c.worktree_setup(&r) }, move |this, res, cx| {
            if let Ok(p) = res
                && this.wts.setup.as_ref().is_some_and(|(r, _)| *r == repo)
            {
                this.wts.setup = Some((repo, p));
                cx.notify();
            }
        });
    }

    fn wt_setup_line(&self) -> Option<SetupProposal> {
        let repo = self.home.project.as_deref()?;
        self.wts.setup.as_ref().filter(|(r, _)| r == repo).map(|(_, p)| p.clone())
    }

    /// The name field, made the first time the panel needs it.
    fn wt_name_input(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<TextInput> {
        if let Some((input, _)) = &self.wts.name {
            return input.clone();
        }
        let input = cx.new(|cx| TextInput::new("named from your first message", cx).mono());
        let sub = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::Submit | InputEvent::Cancel => this.close_overlay(window, cx),
            InputEvent::Changed => cx.notify(),
            _ => {}
        });
        self.wts.name = Some((input.clone(), sub));
        input
    }

    /// Opening the panel with a worktree already chosen puts the cursor in its
    /// name, the one thing left to decide there.
    pub(super) fn focus_wt_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.probe_wt_setup(cx);
        if self.home.worktree {
            let input = self.wt_name_input(window, cx);
            input.update(cx, |i, cx| i.focus(window, cx));
        }
    }

    /// The pill's label: the name once there is one.
    pub(super) fn wt_pill_label(&self, cx: &gpui::App) -> String {
        if !self.home.worktree {
            return "This checkout".into();
        }
        let base = if self.home.wt_base.is_empty() { String::new() } else { format!(" \u{b7} {}", self.home.wt_base) };
        match slug_preview(&self.wt_name(cx)) {
            s if s.is_empty() => format!("New worktree{base}"),
            s => format!("Worktree {s}{base}"),
        }
    }

    /// The quiet line under the pills while a worktree is chosen: what runs
    /// in it before the agent starts.
    pub(super) fn render_wt_setup_note(&self) -> Option<AnyElement> {
        if !self.home.worktree {
            return None;
        }
        let t = theme::calm();
        let p = self.wt_setup_line()?;
        let line = p.line()?;
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .mt(px(10.))
                .px(px(30.))
                .text_size(px(12.5))
                .text_color(t.text3)
                .child(ico("terminal-window", 13., t.text3))
                .child("Runs")
                .child(div().font_family(theme::MONO).text_size(px(12.)).text_color(t.text2).child(line))
                .child("first")
                .when(!p.why.is_empty(), |d| d.child(format!("\u{b7} from {}", p.why)))
                .into_any_element(),
        )
    }

    /// The base a new worktree is cut from, as the picker names it.
    fn wt_base_label(&self) -> String {
        if !self.home.wt_base.is_empty() {
            return self.home.wt_base.clone();
        }
        self.home.branches.as_ref().map(|(_, b)| b.default.clone()).filter(|b| !b.is_empty()).unwrap_or_else(|| "Default branch".into())
    }

    /// "Where to work" (the design's worktree picker): this checkout or a new
    /// worktree, each with what it means; a new worktree keeps the panel open
    /// for what else decides it, its name and what runs in it first; and the
    /// base branch, which opens the branch picker.
    pub(super) fn render_wt_pick(&self, cx: &mut Context<Self>) -> gpui::Div {
        let a = theme::astra();
        let folder = self.home.project.as_deref().and_then(crate::api::chat::project_name).unwrap_or_else(|| "this folder".into());
        let mut p = pop(296., 15.)
            .child(pop_heading("Where to work"))
            .child(
                pop_row(
                    "wt-checkout",
                    Some(glyph("a-git", 18., a.soft).into_any_element()),
                    "This checkout",
                    Some(pop_detail(format!("Use the files in {folder}"), false)),
                    None,
                    !self.home.worktree,
                    false,
                    53.,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, w, cx| {
                    this.close_overlay(w, cx);
                    this.home.worktree = false;
                    cx.notify();
                })),
            )
            .child(
                pop_row(
                    "wt-new",
                    Some(glyph("a-tree", 18., a.soft).into_any_element()),
                    "New worktree",
                    Some(pop_detail("Work in a separate folder", false)),
                    None,
                    self.home.worktree,
                    false,
                    53.,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, w, cx| {
                    // Stays open: the name and the setup are decided here too.
                    this.home.worktree = true;
                    this.focus_wt_name(w, cx);
                    cx.notify();
                })),
            );
        if self.home.worktree {
            let label = |s: &'static str| div().w(px(46.)).flex_none().text_size(px(12.)).text_color(a.muted).child(s);
            let mut name_row = div().flex().items_center().gap(px(8.)).px(px(10.)).py(px(4.)).child(label("Name"));
            if let Some((input, _)) = &self.wts.name {
                name_row = name_row.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h(px(33.))
                        .px(px(10.))
                        .rounded(px(7.))
                        .border_1()
                        .border_color(a.edge)
                        .bg(a.surface)
                        .flex()
                        .items_center()
                        .text_size(px(13.))
                        .child(input.clone()),
                );
            }
            let slug = slug_preview(&self.wt_name(cx));
            let branch = if slug.is_empty() { "kunai/\u{2026} from your first message".to_string() } else { format!("kunai/{slug}") };
            let setup = self.wt_setup_line();
            let setup_el = match setup.as_ref().and_then(|p| p.line().map(|l| (l, p.why.clone()))) {
                Some((cmd, why)) => div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(div().font_family(theme::MONO).text_size(px(11.5)).text_color(a.ink).child(cmd))
                    .when(!why.is_empty(), |d| d.child(div().text_size(px(11.5)).text_color(a.muted).child(format!("from {why}")))),
                None if setup.is_none() => div().text_size(px(12.)).text_color(a.muted).child("Reading\u{2026}"),
                None => div().text_size(px(12.)).text_color(a.muted).child("Nothing to run first"),
            };
            p = p
                .child(pop_sep())
                .child(name_row)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .px(px(10.))
                        .py(px(4.))
                        .child(label("Branch"))
                        .child(div().min_w_0().font_family(theme::MONO).text_size(px(11.5)).text_color(a.soft).child(branch)),
                )
                .child(div().flex().items_start().gap(px(8.)).px(px(10.)).py(px(4.)).child(label("Setup")).child(setup_el));
        }
        let base = self.wt_base_label();
        p.child(pop_sep()).child(
            pop_row(
                "wt-base",
                None,
                "Base branch",
                None,
                Some(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .max_w(px(160.))
                        .text_size(px(12.5))
                        .font_weight(FontWeight::NORMAL)
                        .text_color(a.muted)
                        .child(div().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(base))
                        .child(glyph("a-right", 14., a.muted))
                        .into_any_element(),
                ),
                false,
                false,
                34.,
            )
            .on_click(cx.listener(|this, ev: &ClickEvent, _, cx| {
                // The branch picker takes the worktree picker's place.
                let at = match &this.overlay {
                    Some(super::Overlay::Pick { at, .. }) => *at,
                    _ => ev.position(),
                };
                this.open_pick(super::home::Pick::Branch, at, cx);
            })),
        )
    }

    /// A worktree that could not be made says what to do about it.
    pub(super) fn wt_create_failed(&self, err: &anyhow::Error, cx: &mut Context<Self>) {
        let (title, detail) = crate::api::worktrees::explain("create", &err.root_cause().to_string(), None);
        toast::error(cx, title, Some(detail));
    }
}

/// Marks a start that failed at making its worktree rather than at starting
/// the session, so the toast can say which and what to do.
#[derive(Debug)]
pub(super) struct WorktreeFailed;

impl std::fmt::Display for WorktreeFailed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the worktree could not be made")
    }
}
