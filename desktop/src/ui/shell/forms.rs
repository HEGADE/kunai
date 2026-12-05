// The frame's small forms: choosing a folder (AddProject.svelte, and the
// new-session screen's "Choose a folder"), running a prompt in a loop
// (LoopSheet.svelte) and scheduling one for later (ScheduleAfter.svelte).
// Same words as the web; drawn as Calm dialogs.

use super::input::{InputEvent, TextInput};
use super::net::Listing;
use super::overlay::{Overlay, button, field, panel};
use super::sidebar::ico;
use super::{Shell, toast};
use crate::api::wire::Command;
use crate::theme;
use gpui::{ClickEvent, Context, Div, Entity, FontWeight, IntoElement, SharedString, Subscription, Window, div, prelude::*, px};
use serde_json::json;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    /// The folder a new session starts in.
    NewSession,
    /// Another codebase for the open session.
    AddProject,
}

pub struct Browse {
    pub purpose: Purpose,
    pub listing: Option<Listing>,
    pub err: Option<String>,
}

pub struct LoopForm {
    pub task: Entity<TextInput>,
    pub promise: Entity<TextInput>,
    pub iters: i64,
    /// Whole quarters of a dollar, so the stepper moves by $0.25.
    pub quarters: i64,
    pub _subs: Vec<Subscription>,
}

pub struct ScheduleForm {
    pub prompt: Entity<TextInput>,
    /// 0 is after the 5-hour reset; the rest are hours from now.
    pub when: usize,
    pub offset_min: i64,
    pub rearm: bool,
    pub busy: bool,
    pub _sub: Subscription,
}

/// The schedule's "when" choices: (label, hours from now; 0 = after the reset).
const WHENS: [(&str, i64); 4] = [("After the 5-hour reset", 0), ("In 1 hour", 1), ("In 3 hours", 3), ("In 24 hours", 24)];

fn parent(path: &str) -> String {
    let p = path.trim_end_matches('/');
    match p.rfind('/') {
        Some(0) => "/".into(),
        Some(i) => p[..i].into(),
        None => String::new(),
    }
}

/// Unix milliseconds as an RFC 3339 time in UTC, which the scheduler reads.
pub fn iso_utc(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Civil date from days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, (rem % 3600) / 60, rem % 60)
}

/// The dialog's frame: a title with a close button, then the body.
fn sheet(title: &'static str, lede: &'static str, cx: &mut Context<Shell>) -> Div {
    let t = theme::calm();
    panel(480.)
        .p(px(16.))
        .gap(px(10.))
        .child(
            div()
                .flex()
                .items_center()
                .child(div().flex_1().text_size(px(16.)).font_weight(FontWeight::MEDIUM).child(title))
                .child(
                    div()
                        .id("sheet-x")
                        .size(px(26.))
                        .rounded(px(7.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(theme::calm().sunk))
                        .child(ico("x", 15., t.text3))
                        .on_click(cx.listener(|this, _: &ClickEvent, w, cx| this.close_overlay(w, cx))),
                ),
        )
        .child(div().text_size(px(13.)).text_color(t.text2).child(lede))
}

/// A number with less and more buttons.
fn stepper(id: &'static str, value: String, unit: &'static str, on_less: impl Fn(&mut Shell) + 'static, on_more: impl Fn(&mut Shell) + 'static, cx: &mut Context<Shell>) -> Div {
    let t = theme::calm();
    let btn = |id: String, label: &'static str| {
        div()
            .id(SharedString::from(id))
            .size(px(26.))
            .rounded(px(7.))
            .border_1()
            .border_color(t.line_strong)
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.bg(theme::calm().sunk))
            .child(label)
    };
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(btn(format!("{id}-less"), "\u{2212}").on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
            on_less(this);
            cx.notify();
        })))
        .child(div().min_w(px(44.)).text_center().font_family(theme::MONO).text_size(px(15.)).child(value))
        .child(btn(format!("{id}-more"), "+").on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
            on_more(this);
            cx.notify();
        })))
        .child(div().text_size(px(13.)).text_color(t.text2).child(unit))
}

impl Shell {
    // --- choosing a folder ---

    pub(super) fn open_browse(&mut self, purpose: Purpose, cx: &mut Context<Self>) {
        // Start beside the folder already in play: the next one is usually a sibling.
        let start = match purpose {
            Purpose::NewSession => self.home.project.as_deref().map(parent).unwrap_or_default(),
            Purpose::AddProject => self.open.as_ref().map(|o| parent(&o.chat.cwd)).unwrap_or_default(),
        };
        self.set_overlay(Overlay::Browse(Browse { purpose, listing: None, err: None }), cx);
        self.browse_to(start, cx);
    }

    fn browse_to(&mut self, path: String, cx: &mut Context<Self>) {
        self.call(cx, move |c| c.browse(&path), |this, res, _| {
            if let Some(Overlay::Browse(b)) = this.overlay.as_mut() {
                match res {
                    Ok(l) => {
                        b.listing = Some(l);
                        b.err = None;
                    }
                    Err(e) => b.err = Some(format!("{e:#}")),
                }
            }
        });
    }

    fn browse_pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Overlay::Browse(b)) = self.overlay.as_ref() else { return };
        let Some(path) = b.listing.as_ref().map(|l| l.path.clone()) else { return };
        let purpose = b.purpose;
        self.close_overlay(window, cx);
        match purpose {
            Purpose::NewSession => self.set_home_project(path, cx),
            Purpose::AddProject => {
                self.send(Command::add_project(path.clone()));
                toast::success(cx, "Project added", Some(path));
            }
        }
    }

    pub(super) fn render_browse(&self, b: &Browse, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        let (title, lede) = match b.purpose {
            Purpose::NewSession => ("Choose a folder", "The new session starts in this folder."),
            Purpose::AddProject => ("Add a project", "Claude gets its layout and path for context. Nothing is read until it needs it."),
        };
        let already = b.purpose == Purpose::AddProject
            && b.listing.as_ref().is_some_and(|l| self.open.as_ref().is_some_and(|o| o.chat.cwd == l.path));
        let mut crumbs = div().flex().flex_wrap().items_center().font_family(theme::MONO).text_size(px(12.5)).text_color(t.text2);
        let mut list = div().id("browse-list").h(px(300.)).overflow_y_scroll().flex().flex_col().border_1().border_color(t.line).rounded(px(9.)).p(px(4.));
        let row = |id: String, icon: &'static str, label: String| {
            div()
                .id(SharedString::from(id))
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(8.))
                .py(px(5.))
                .rounded(px(7.))
                .cursor_pointer()
                .hover(|s| s.bg(theme::calm().sunk))
                .child(ico(icon, 15., t.text3))
                .child(div().flex_1().min_w_0().text_size(px(13.5)).whitespace_nowrap().overflow_hidden().text_ellipsis().child(label))
        };
        if let Some(err) = &b.err {
            list = list.child(div().p(px(8.)).text_size(px(13.)).text_color(t.del).child(err.clone()));
        }
        match &b.listing {
            None if b.err.is_none() => list = list.child(div().p(px(8.)).text_size(px(13.)).text_color(t.text3).child("Reading the folder\u{2026}")),
            None => {}
            Some(l) => {
                crumbs = crumbs.child(
                    div().id("crumb-root").cursor_pointer().child("/").on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.browse_to("/".into(), cx))),
                );
                let mut acc = String::new();
                let parts: Vec<&str> = l.path.split('/').filter(|p| !p.is_empty()).collect();
                for (i, part) in parts.iter().enumerate() {
                    acc.push('/');
                    acc.push_str(part);
                    let leaf = i + 1 == parts.len();
                    let go = acc.clone();
                    if i > 0 {
                        crumbs = crumbs.child(div().px(px(2.)).child("/"));
                    }
                    crumbs = crumbs.child(
                        div()
                            .id(SharedString::from(format!("crumb-{i}")))
                            .when(leaf, |d| d.text_color(t.text).font_weight(FontWeight::MEDIUM))
                            .when(!leaf, |d| d.cursor_pointer().hover(|s| s.text_color(theme::calm().text)))
                            .child(part.to_string())
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.browse_to(go.clone(), cx))),
                    );
                }
                if !l.parent.is_empty() && l.parent != l.path {
                    let up = l.parent.clone();
                    list = list.child(row("up".into(), "arrow-elbow-down-left", "Up a level".into()).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.browse_to(up.clone(), cx))));
                }
                let dirs: Vec<_> = l.entries.iter().filter(|e| e.dir).collect();
                if dirs.is_empty() {
                    list = list.child(div().p(px(8.)).text_size(px(13.)).text_color(t.text3).child("No folders here. Go up a level, or pick this one."));
                }
                for (i, d) in dirs.into_iter().enumerate() {
                    let go = if d.path.is_empty() { format!("{}/{}", l.path.trim_end_matches('/'), d.name) } else { d.path.clone() };
                    list = list.child(row(format!("dir-{i}"), "folder-simple", d.name.clone()).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.browse_to(go.clone(), cx))));
                }
            }
        }
        let leaf = b.listing.as_ref().and_then(|l| crate::api::chat::project_name(&l.path)).unwrap_or_default();
        let label = if already {
            "Already in this session".to_string()
        } else if b.purpose == Purpose::AddProject {
            format!("Add {leaf}")
        } else {
            format!("Start in {leaf}")
        };
        let enabled = b.listing.is_some() && !already;
        sheet(title, lede, cx).child(crumbs).child(list).child(
            div().flex().justify_end().gap(px(6.)).child(button("browse-cancel", "Cancel", false, true).on_click(cx.listener(|this, _: &ClickEvent, w, cx| this.close_overlay(w, cx)))).child(
                button("browse-pick", label, true, enabled).on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                    if enabled {
                        this.browse_pick(w, cx);
                    }
                })),
            ),
        )
    }

    // --- running in a loop ---

    pub(super) fn open_loop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let task = cx.new(|cx| TextInput::new("Keep fixing the failing tests until the whole suite passes.", cx));
        let promise = cx.new(|cx| {
            let mut i = TextInput::new("DONE", cx).mono();
            i.set_text("DONE", cx);
            i
        });
        let on = |this: &mut Shell, ev: &InputEvent, window: &mut Window, cx: &mut Context<Shell>| match ev {
            InputEvent::Submit => this.start_loop(window, cx),
            InputEvent::Cancel => this.close_overlay(window, cx),
            _ => cx.notify(),
        };
        let subs = vec![
            cx.subscribe_in(&task, window, move |this, _, ev: &InputEvent, w, cx| on(this, ev, w, cx)),
            cx.subscribe_in(&promise, window, move |this, _, ev: &InputEvent, w, cx| on(this, ev, w, cx)),
        ];
        task.update(cx, |i, cx| i.focus(window, cx));
        self.set_overlay(Overlay::Loop(LoopForm { task, promise, iters: 10, quarters: 8, _subs: subs }), cx);
    }

    fn start_loop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Overlay::Loop(l)) = self.overlay.as_ref() else { return };
        let task = l.task.read(cx).text().trim().to_string();
        if task.is_empty() {
            return;
        }
        let config = json!({
            "prompt": task,
            "promise": l.promise.read(cx).text().trim(),
            "max_iters": l.iters,
            "max_usd": l.quarters as f64 / 4.,
        });
        self.close_overlay(window, cx);
        self.send(Command::start_loop(config));
        toast::success(cx, "Loop started", Some("It carries on if you close the app.".into()));
    }

    pub(super) fn render_loop(&self, l: &LoopForm, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        let ready = !l.task.read(cx).text().trim().is_empty();
        let usd = format!("${:.2}", l.quarters as f64 / 4.);
        sheet(
            "Run in a loop",
            "Claude reads this task again every time a turn ends, and keeps working without you. It carries on if you close the app, and accepts its own file edits while it runs so it never stalls waiting for a click.",
            cx,
        )
        .child(field(&l.task))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .p(px(10.))
                .rounded(px(10.))
                .bg(t.sunk)
                .child(div().text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(t.text3).child("Stops at whichever comes first"))
                .child(
                    div()
                        .flex()
                        .gap(px(22.))
                        .child(stepper(
                            "iters",
                            l.iters.to_string(),
                            "iterations",
                            |this| {
                                if let Some(Overlay::Loop(l)) = this.overlay.as_mut() {
                                    l.iters = (l.iters - 1).max(1);
                                }
                            },
                            |this| {
                                if let Some(Overlay::Loop(l)) = this.overlay.as_mut() {
                                    l.iters = (l.iters + 1).min(200);
                                }
                            },
                            cx,
                        ))
                        .child(stepper(
                            "usd",
                            usd.clone(),
                            "of spend",
                            |this| {
                                if let Some(Overlay::Loop(l)) = this.overlay.as_mut() {
                                    l.quarters = (l.quarters - 1).max(1);
                                }
                            },
                            |this| {
                                if let Some(Overlay::Loop(l)) = this.overlay.as_mut() {
                                    l.quarters = (l.quarters + 1).min(200);
                                }
                            },
                            cx,
                        )),
                )
                .child(div().text_size(px(12.5)).text_color(t.text2).child(format!(
                    "Both are hard. The loop ends itself at the first one it reaches: {} turns or {usd}.",
                    l.iters
                ))),
        )
        .child(div().text_size(px(12.5)).text_color(t.text2).child("Or the moment Claude says"))
        .child(field(&l.promise))
        .child(
            div().flex().justify_end().child(
                button("loop-go", "Start loop", true, ready).on_click(cx.listener(|this, _: &ClickEvent, w, cx| this.start_loop(w, cx))),
            ),
        )
    }

    // --- scheduling ---

    pub(super) fn open_schedule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = cx.new(|cx| TextInput::new("Prompt to run when it fires\u{2026}", cx));
        let sub = cx.subscribe_in(&prompt, window, |this, _, ev: &InputEvent, w, cx| match ev {
            InputEvent::Submit => this.submit_schedule(w, cx),
            InputEvent::Cancel => this.close_overlay(w, cx),
            _ => cx.notify(),
        });
        prompt.update(cx, |i, cx| i.focus(window, cx));
        self.set_overlay(Overlay::Schedule(ScheduleForm { prompt, when: 0, offset_min: 1, rearm: false, busy: false, _sub: sub }), cx);
    }

    fn submit_schedule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Overlay::Schedule(s)) = self.overlay.as_ref() else { return };
        let prompt = s.prompt.read(cx).text().trim().to_string();
        let Some((id, cwd)) = self.open.as_ref().map(|o| (o.id.clone(), o.chat.cwd.clone())) else { return };
        let id_for_call = id.clone();
        if prompt.is_empty() || s.busy {
            return;
        }
        let trigger = match WHENS[s.when].1 {
            0 => json!({ "kind": "reset", "window": "five_hour", "offset_sec": s.offset_min * 60 }),
            h => json!({ "kind": "at", "at": iso_utc(super::now_ms() + h * 3_600_000) }),
        };
        let job = json!({
            "name": prompt.chars().take(48).collect::<String>(),
            "rearm": s.rearm,
            "target": { "kind": "resume", "session_id": id, "cwd": cwd, "mode": "acceptEdits" },
            "prompt": prompt,
            "trigger": trigger,
        });
        if let Some(Overlay::Schedule(s)) = self.overlay.as_mut() {
            s.busy = true;
        }
        let _ = window;
        self.call_for(&id_for_call, cx, move |c| c.create_schedule(job), |this, res, cx| {
            if let Some(Overlay::Schedule(s)) = this.overlay.as_mut() {
                s.busy = false;
            }
            match res {
                Ok(()) => {
                    this.overlay = None;
                    toast::success(cx, "Scheduled", Some("When it fires, this session resumes and picks it up.".into()));
                }
                Err(e) => toast::error(cx, "Could not schedule it", Some(format!("{e:#}"))),
            }
        });
    }

    pub(super) fn render_schedule(&self, s: &ScheduleForm, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        let valid = !s.prompt.read(cx).text().trim().is_empty() && !s.busy;
        let mut seg = div().flex().flex_wrap().gap(px(6.));
        for (i, (label, _)) in WHENS.into_iter().enumerate() {
            let on = i == s.when;
            seg = seg.child(
                div()
                    .id(SharedString::from(format!("when-{i}")))
                    .h(px(28.))
                    .px(px(11.))
                    .rounded(px(14.))
                    .border_1()
                    .border_color(if on { t.text } else { t.line_strong })
                    .when(on, |d| d.bg(t.text).text_color(t.box_bg))
                    .flex()
                    .items_center()
                    .text_size(px(12.5))
                    .cursor_pointer()
                    .child(label)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if let Some(Overlay::Schedule(s)) = this.overlay.as_mut() {
                            s.when = i;
                        }
                        cx.notify();
                    })),
            );
        }
        let mut form = sheet(
            "Schedule this session",
            "Arm a prompt to run later. When it fires, this session resumes and picks it up, even if you have closed the app.",
            cx,
        )
        .child(field(&s.prompt))
        .child(seg);
        if s.when == 0 {
            let resets = self.stats_reset_line();
            form = form.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(stepper(
                        "offset",
                        s.offset_min.to_string(),
                        "min after 5-hour reset",
                        |this| {
                            if let Some(Overlay::Schedule(s)) = this.overlay.as_mut() {
                                s.offset_min = (s.offset_min - 1).max(0);
                            }
                        },
                        |this| {
                            if let Some(Overlay::Schedule(s)) = this.overlay.as_mut() {
                                s.offset_min += 1;
                            }
                        },
                        cx,
                    ))
                    .children(resets.map(|r| div().text_size(px(12.)).text_color(t.text3).child(r))),
            );
        }
        let rearm = s.rearm;
        form.child(
            div()
                .id("rearm")
                .flex()
                .items_center()
                .gap(px(8.))
                .cursor_pointer()
                .child(
                    div()
                        .size(px(16.))
                        .rounded(px(4.))
                        .border_1()
                        .border_color(t.line_strong)
                        .when(rearm, |d| d.bg(t.text))
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(rearm, |d| d.child(ico("check", 12., t.box_bg))),
                )
                .child(div().text_size(px(13.)).child("Repeat after each reset"))
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    if let Some(Overlay::Schedule(s)) = this.overlay.as_mut() {
                        s.rearm = !s.rearm;
                    }
                    cx.notify();
                })),
        )
        .child(
            div().flex().justify_end().child(
                button("sched-go", if s.busy { "Scheduling\u{2026}" } else { "Schedule" }, true, valid)
                    .on_click(cx.listener(|this, _: &ClickEvent, w, cx| this.submit_schedule(w, cx))),
            ),
        )
    }

    /// "resets in 2h 10m", from the account's 5-hour window.
    fn stats_reset_line(&self) -> Option<String> {
        let at = self.usage.as_ref()?.session.as_ref()?.resets_at;
        if at <= 0 {
            return None;
        }
        let s = at - super::now_ms() / 1000;
        if s <= 0 {
            return None;
        }
        let (h, m) = (s / 3600, (s % 3600) / 60);
        Some(if h > 0 { format!("resets in {h}h {m}m") } else { format!("resets in {m}m") })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_times() {
        assert_eq!(iso_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso_utc(1_796_407_430_418), "2026-12-04T18:03:50Z");
        assert_eq!(parent("/home/me/kunai/"), "/home/me");
        assert_eq!(parent("/home"), "/");
    }
}
