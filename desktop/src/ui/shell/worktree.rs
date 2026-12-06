// What a session in a kunai worktree shows about where it is and how to land
// it (the web's WorktreeCard). A quiet line under the top bar rather than a
// panel: for most of a session's life the answer is "on its own branch,
// nothing to land yet", which does not deserve chrome. Opened, it names the
// checkout and offers the ways out: merge back, a pull request, and cleaning
// up afterwards. It renders nothing at all for an ordinary session.

use super::overlay::button;
use crate::api::worktrees::{Worktree, explain};
use super::sidebar::ico;
use super::{Shell, toast};
use crate::theme;
use gpui::{AnyElement, ClickEvent, Context, FontWeight, IntoElement, div, prelude::*, px};

#[derive(Default)]
pub(super) struct WtCard {
    /// The folder last asked about, so a session is asked about once.
    cwd: String,
    pub(super) info: Option<Worktree>,
    open: bool,
    /// The action in flight: "merge", "pr", "remove".
    busy: &'static str,
    confirm: bool,
}

impl Shell {
    /// Asks whether the open session works in a kunai worktree, once per folder
    /// (and again on `force`, after an action or on opening the card).
    pub(super) fn probe_worktree(&mut self, force: bool, cx: &mut Context<Self>) {
        let Some(cwd) = self.open.as_ref().map(|o| o.chat.cwd.clone()).filter(|c| !c.is_empty()) else { return };
        if !force && self.wt.cwd == cwd {
            return;
        }
        if self.wt.cwd != cwd {
            self.wt = WtCard { cwd: cwd.clone(), ..Default::default() };
        }
        let q = cwd.clone();
        self.call_for(&self.open_id(), cx, move |c| c.worktree_at(&q), move |this, res, cx| {
            // A machine that cannot answer simply shows nothing: this is
            // context, not an operation anyone asked for.
            if this.wt.cwd != cwd {
                return;
            }
            this.wt.info = res.ok().flatten();
            // While its setup runs there is something to watch, so it is read
            // again shortly; otherwise it only changes when the agent commits.
            if this.wt.info.as_ref().is_some_and(|w| w.setup_running()) {
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(std::time::Duration::from_millis(1500)).await;
                    let _ = this.update(cx, |this, cx| {
                        if this.wt.cwd == cwd {
                            this.probe_worktree(true, cx);
                        }
                    });
                })
                .detach();
            }
        });
    }

    fn wt_act(
        &mut self,
        kind: &'static str,
        work: impl FnOnce(&crate::api::Client, String) -> anyhow::Result<String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self.wt.info.as_ref().map(|w| w.path.clone()) else { return };
        if !self.wt.busy.is_empty() {
            return;
        }
        self.wt.busy = kind;
        cx.notify();
        self.call_for(&self.open_id(), cx, move |c| work(c, path), move |this, res, cx| {
            this.wt.busy = "";
            this.wt.confirm = false;
            match res {
                Ok(done) if kind == "pr" => {
                    toast::success(cx, "Pull request opened", (!done.is_empty()).then(|| done.clone()));
                    if !done.is_empty() {
                        cx.open_url(&done);
                    }
                }
                Ok(done) => toast::success(cx, done, None),
                Err(e) => {
                    // The refusal becomes what to do, in the folder to do it in.
                    let (title, detail) = explain(kind, &format!("{e:#}"), this.wt.info.as_ref());
                    toast::error(cx, title, Some(detail));
                }
            }
            this.probe_worktree(true, cx);
        });
    }

    fn wt_merge(&mut self, cx: &mut Context<Self>) {
        self.wt_act(
            "merge",
            |c, path| {
                let r = c.merge_worktree(&path)?;
                Ok(if r.already_merged {
                    format!("Nothing to merge; it is already on {}.", r.base)
                } else {
                    format!("Merged {} commit{} into {}.", r.commits, if r.commits == 1 { "" } else { "s" }, r.base)
                })
            },
            cx,
        );
    }

    /// Cleaning up ends the session working in the worktree (the server will
    /// not remove a checkout somebody is in) and then removes it and its
    /// branch. The conversation stays in Recent. `force` is the discard: it
    /// throws away what was never landed, which the confirmation named.
    fn wt_remove(&mut self, force: bool, cx: &mut Context<Self>) {
        let Some(id) = self.open.as_ref().map(|o| o.id.clone()) else { return };
        let sid = id.clone();
        let Some(path) = self.wt.info.as_ref().map(|w| w.path.clone()) else { return };
        if !self.wt.busy.is_empty() {
            return;
        }
        self.wt.busy = "remove";
        cx.notify();
        self.call_for(&sid.clone(),
            cx,
            move |c| {
                c.close_session(&id)?;
                c.delete_worktree(&path, force)
            },
            move |this, res, cx| {
                this.wt.busy = "";
                this.wt.confirm = false;
                match res {
                    Ok(()) => {
                        this.wt = WtCard::default();
                        this.live.retain(|m| m.id != sid);
                        this.close_tab(&sid, cx);
                        if this.open.as_ref().is_some_and(|o| o.id == sid) {
                            this.open = None;
                            this.go_home(cx);
                        }
                        toast::success(cx, "Worktree removed", Some("The session ended; its conversation stays in Recent.".into()));
                        this.kick();
                    }
                    Err(e) => {
                        let (title, detail) = explain("remove", &format!("{e:#}"), this.wt.info.as_ref());
                        toast::error(cx, title, Some(detail));
                        this.kick();
                    }
                }
            },
        );
    }

    pub(super) fn render_worktree(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = theme::calm();
        let wt = self.wt.info.clone()?;
        if self.open.as_ref().is_none_or(|o| o.chat.cwd != wt.path) {
            return None;
        }
        let bad = wt.setup_failed();
        let summary = wt.summary();
        let mono = |s: String| div().font_family(theme::MONO).text_size(px(12.)).child(s);
        let sep = || div().text_color(t.text3).child("\u{b7}");

        let head = div()
            .id("wt-head")
            .flex()
            .items_center()
            .gap(px(7.))
            .h(px(28.))
            .px(px(8.))
            .rounded(px(8.))
            .text_size(px(13.))
            .text_color(t.text2)
            .cursor_pointer()
            .hover(|s| s.bg(theme::calm().sunk))
            .child(ico("git-branch", 14., t.text3))
            .child(mono(wt.branch_name().to_string()).text_color(t.text))
            .child(sep())
            .child(mono(wt.base.clone()).text_color(t.text3))
            .when(!summary.is_empty(), |d| {
                d.child(sep()).child(div().when(bad, |d| d.text_color(t.del).font_weight(FontWeight::MEDIUM)).child(summary))
            })
            .child(ico(if self.wt.open { "caret-up" } else { "caret-down" }, 12., t.text3))
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.wt.open = !this.wt.open;
                this.wt.confirm = false;
                if this.wt.open {
                    this.probe_worktree(true, cx);
                }
                cx.notify();
            }));

        let mut card = div().flex().flex_col().items_start().gap(px(8.)).child(head);
        if self.wt.open {
            let fact = |k: &str, v: String| {
                div()
                    .flex()
                    .gap(px(10.))
                    .child(div().w(px(64.)).flex_none().text_color(t.text3).child(k.to_string()))
                    .child(div().min_w_0().text_color(t.text2).child(v))
            };
            let mut body = div()
                .w_full()
                .p(px(14.))
                .rounded(px(12.))
                .bg(t.box_bg)
                .border_1()
                .border_color(if bad { t.del } else { t.line })
                .flex()
                .flex_col()
                .gap(px(10.))
                .text_size(px(13.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .font_family(theme::MONO)
                        .text_size(px(12.))
                        .child(fact("worktree", wt.path.clone()))
                        .child(fact("main", wt.repo.clone()))
                        .child(fact("branch", wt.branch.clone())),
                );
            if bad {
                let code = if wt.setup.exit_code != 0 { format!(" (exit {})", wt.setup.exit_code) } else { String::new() };
                body = body.child(div().text_color(t.del).child(format!("Setup failed{code}. Dependencies may be missing.")));
                if !wt.setup.output.is_empty() {
                    let tail: String = wt.setup.output.lines().rev().take(8).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n");
                    body = body.child(mono(tail).text_color(t.text2).p(px(8.)).rounded(px(8.)).bg(t.sunk).w_full());
                }
            } else if wt.setup.state == "running" {
                body = body.child(div().text_color(t.text2).child(format!("Preparing: {}", wt.setup.command)));
            }
            if !wt.shared.is_empty() {
                body = body.child(div().text_color(t.text2).child(format!(
                    "Shared with the main checkout, so writing through one changes the original: {}",
                    wt.shared.join(", ")
                )));
            }
            let files = wt.status.as_ref().and_then(|s| s.files.clone()).unwrap_or_default();
            if !files.is_empty() {
                let mut list = div().flex().flex_col().gap(px(2.)).font_family(theme::MONO).text_size(px(12.)).text_color(t.text2);
                for f in files.iter().take(12) {
                    list = list.child(f.clone());
                }
                if files.len() > 12 {
                    list = list.child(div().text_color(t.text3).child(format!("and {} more", files.len() - 12)));
                }
                body = body.child(list);
            }
            // A merge lands commits; what the agent never committed stays here,
            // which is worth saying before the button rather than after.
            if let Some(left) = wt.left_behind() {
                body = body.child(
                    div().flex().items_start().gap(px(6.)).text_color(t.ask).child(ico("warning-circle", 14., t.ask)).child(div().min_w_0().child(left)),
                );
            }

            let busy = self.wt.busy;
            let idle = busy.is_empty();
            let mut acts = div().flex().items_center().gap(px(8.)).flex_wrap();
            if self.wt.confirm {
                // The confirmation names what goes.
                let q = if wt.clean() {
                    "End this session and remove the worktree and its branch?".to_string()
                } else {
                    format!("Delete this worktree{}? This ends the session.", wt.loss())
                };
                let force = !wt.clean();
                acts = acts
                    .child(div().text_color(if force { t.del } else { t.text }).child(q))
                    .child(button("wt-keep", "Keep", false, true).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.wt.confirm = false;
                        cx.notify();
                    })))
                    .child(
                        button("wt-yes", if busy == "remove" { "Removing\u{2026}" } else if force { "Delete" } else { "Remove" }, true, idle)
                            .when(force && idle, |d| d.bg(t.del))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.wt_remove(force, cx))),
                    );
            } else {
                if wt.can_land() {
                    let base = wt.base.strip_prefix("origin/").unwrap_or(&wt.base).to_string();
                    acts = acts
                        .child(
                            button("wt-merge", if busy == "merge" { "Merging\u{2026}".into() } else { format!("Merge into {base}") }, true, idle)
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.wt_merge(cx))),
                        )
                        .child(
                            button("wt-pr", if busy == "pr" { "Opening\u{2026}" } else { "Pull request" }, false, idle).on_click(
                                cx.listener(|this, _: &ClickEvent, _, cx| {
                                    this.wt_act("pr", |c, path| c.pull_request_worktree(&path), cx)
                                }),
                            ),
                        )
                        .child(div().w(px(12.)));
                }
                // Clean: nothing would be lost, so it is the next step after
                // landing. Otherwise it is a discard, and quiet.
                let (label, clean) = if wt.clean() { ("Clean up", true) } else { ("Discard", false) };
                acts = acts.child(
                    button("wt-remove", label, false, idle)
                        .when(!clean, |d| d.border_color(t.line).text_color(t.text2))
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.wt.confirm = true;
                            cx.notify();
                        })),
                );
            }
            card = card.child(body.child(acts));
        }
        Some(div().flex_none().px(px(28.)).pt(px(2.)).child(div().w_full().max_w(px(760.)).mx_auto().child(card)).into_any_element())
    }
}
