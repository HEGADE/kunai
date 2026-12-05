// Schedules: prompts this machine runs on its own (internal/schedule), at a set
// time or a few minutes after a usage window resets, as a new session in a
// folder or as the next turn of an existing one.
//
// Jobs live on the machine that runs them, so this section is about the
// picked machine like every other one under its name. A job can be paused,
// edited and deleted; its last outcome ("fired", "skipped (overdue)",
// "error: ...") is shown under it, because "did my job run?" must be
// answerable from here. A one-time job that has fired reads "done", not
// "paused": the scheduler turns it off itself.
//
// The form reads back what it will arm as a short expression before the
// button, so what is being committed is checked before it is.

use super::{SettingsView, fail};
use super::clock;
use super::widgets::{self, Weight, button, card, row, segmented};
use crate::api::settings::{HistoryEntry, Job, MachineStats, Target, Trigger, req};
use crate::theme;
use gpui::{AnyElement, App, Context, FontWeight, IntoElement, SharedString, div, prelude::*, px};

const MODES: [(&str, &str); 4] =
    [("acceptEdits", "Accept edits"), ("auto", "Auto"), ("default", "Ask (interactive)"), ("plan", "Plan (read-only)")];
const WINDOWS: [(&str, &str); 2] = [("five_hour", "5-hour limit"), ("seven_day", "weekly limit")];
const MODELS: [&str; 4] = ["opus", "sonnet", "haiku", "fable"];

pub struct Form {
    /// The job being edited; None for a new one.
    editing: Option<Job>,
    target: String,
    session_id: String,
    model: String,
    mode: String,
    trigger: String,
    window: String,
    rearm: bool,
}

impl Default for Form {
    fn default() -> Self {
        Form {
            editing: None,
            target: "new".into(),
            session_id: String::new(),
            model: "opus".into(),
            mode: "acceptEdits".into(),
            trigger: "reset".into(),
            window: "five_hour".into(),
            rearm: true,
        }
    }
}

#[derive(Default)]
pub struct State {
    jobs: Vec<Job>,
    loaded: bool,
    error: Option<String>,
    form: Option<Form>,
    history: Vec<HistoryEntry>,
    busy: bool,
}

/// What a form compiles to, or None while it is not yet a schedule.
pub struct Draft<'a> {
    pub form: &'a Form,
    pub prompt: &'a str,
    pub cwd: &'a str,
    pub offset: &'a str,
    pub at: &'a str,
}

impl Draft<'_> {
    pub fn job(&self, history: &[HistoryEntry], offset: i64) -> Option<Job> {
        let f = self.form;
        let prompt = self.prompt.trim();
        if prompt.is_empty() {
            return None;
        }
        let target = if f.target == "new" {
            let cwd = self.cwd.trim();
            if cwd.is_empty() {
                return None;
            }
            Target { kind: "new".into(), cwd: cwd.into(), model: f.model.clone(), mode: f.mode.clone(), ..Default::default() }
        } else {
            let h = history.iter().find(|h| h.id == f.session_id)?;
            Target { kind: "resume".into(), session_id: h.id.clone(), cwd: h.cwd.clone(), mode: f.mode.clone(), ..Default::default() }
        };
        let trigger = if f.trigger == "at" {
            let at = clock::parse_local(self.at, offset)?;
            Trigger { kind: "at".into(), at: clock::format_rfc3339(at), ..Default::default() }
        } else {
            let mins: i64 = self.offset.trim().parse().ok()?;
            Trigger { kind: "reset".into(), window: f.window.clone(), offset_sec: mins * 60, ..Default::default() }
        };
        let name: String = prompt.chars().take(48).collect();
        let (id, enabled) = f.editing.as_ref().map(|j| (j.id.clone(), j.enabled)).unwrap_or_default();
        Some(Job { id, name, enabled, trigger, rearm: f.rearm, target, prompt: prompt.into(), ..Default::default() })
    }
}

fn clip(s: &str, n: usize) -> String {
    if s.chars().count() > n { format!("{}\u{2026}", s.chars().take(n - 1).collect::<String>()) } else { s.to_string() }
}

fn last_segment(path: &str) -> String {
    path.trim_end_matches('/').rsplit('/').next().unwrap_or("").to_string()
}

/// The schedule's one-line description under its name.
pub fn summary(job: &Job, history: &[HistoryEntry], offset: i64) -> String {
    let t = &job.trigger;
    let trig = if t.kind == "at" {
        match clock::parse_rfc3339(&t.at) {
            Some(at) => format!("at {}", clock::short_local(at, offset)),
            None => "at a set time".into(),
        }
    } else {
        format!("{} min after {} reset", t.offset_sec / 60, if t.window == "seven_day" { "weekly" } else { "5-hour" })
    };
    let tgt = if job.target.kind == "resume" {
        format!("resume {}", history.iter().find(|h| h.id == job.target.session_id).map(|h| h.title.as_str()).filter(|s| !s.is_empty()).unwrap_or("session"))
    } else {
        format!("new session in {}", last_segment(&job.target.cwd))
    };
    format!("{trig} \u{b7} {tgt}{}", if job.rearm { " \u{b7} repeats" } else { "" })
}

/// When it fires next, or what it is.
pub fn status_text(job: &Job, stats: Option<&MachineStats>, now: i64) -> String {
    if !job.enabled {
        return if !job.rearm && !job.last_status.is_empty() { "done".into() } else { "paused".into() };
    }
    if let Some(at) = clock::parse_rfc3339(&job.next_fire) {
        return clock::relative(at, now);
    }
    if job.trigger.kind == "reset" {
        // Before the scheduler arms a reset job, the machine's own reset time
        // gives the identical answer (the job pins to it).
        if let Some(at) = stats.and_then(|s| s.rate_resets.get(&job.trigger.window)) {
            return clock::relative(at + job.trigger.offset_sec, now);
        }
        return "reading quota\u{2026}".into();
    }
    "\u{2014}".into()
}

impl SettingsView {
    pub(super) fn load_schedules(&mut self, cx: &mut Context<Self>) {
        self.call(req::schedules(), cx, |this, res: anyhow::Result<Vec<Job>>, _| {
            this.sched.loaded = true;
            match res {
                Ok(mut jobs) => {
                    jobs.sort_by(|a, b| a.next_fire.cmp(&b.next_fire));
                    this.sched.jobs = jobs;
                    this.sched.error = None;
                }
                Err(e) => this.sched.error = Some(e.to_string()),
            }
        });
        self.call(req::history(), cx, |this, res: anyhow::Result<Vec<HistoryEntry>>, _| this.sched.history = res.unwrap_or_default());
    }

    fn open_form(&mut self, job: Option<Job>, cx: &mut Context<Self>) {
        let mut f = Form::default();
        let (mut prompt, mut cwd, mut offset, mut at) = (String::new(), String::new(), "1".to_string(), String::new());
        if let Some(j) = &job {
            f.target = if j.target.kind == "resume" { "resume".into() } else { "new".into() };
            f.session_id = j.target.session_id.clone();
            if !j.target.model.is_empty() {
                f.model = j.target.model.clone();
            }
            if !j.target.mode.is_empty() {
                f.mode = j.target.mode.clone();
            }
            f.trigger = if j.trigger.kind == "at" { "at".into() } else { "reset".into() };
            if !j.trigger.window.is_empty() {
                f.window = j.trigger.window.clone();
            }
            f.rearm = j.rearm;
            prompt = j.prompt.clone();
            cwd = if j.target.kind == "new" { j.target.cwd.clone() } else { String::new() };
            offset = (j.trigger.offset_sec / 60).to_string();
            at = clock::parse_rfc3339(&j.trigger.at).map(|t| clock::format_local(t, clock::local_offset())).unwrap_or_default();
        }
        f.editing = job;
        Self::set_text(&self.inputs.sched_prompt, &prompt, cx);
        Self::set_text(&self.inputs.sched_cwd, &cwd, cx);
        Self::set_text(&self.inputs.sched_offset, &offset, cx);
        Self::set_text(&self.inputs.sched_at, &at, cx);
        self.sched.form = Some(f);
        self.sched.error = None;
    }

    fn draft_job(&self, cx: &App) -> Option<Job> {
        let f = self.sched.form.as_ref()?;
        let d = Draft {
            form: f,
            prompt: self.inputs.sched_prompt.read(cx).text(),
            cwd: self.inputs.sched_cwd.read(cx).text(),
            offset: self.inputs.sched_offset.read(cx).text(),
            at: self.inputs.sched_at.read(cx).text(),
        };
        d.job(&self.sched.history, clock::local_offset())
    }

    fn submit_schedule(&mut self, cx: &mut Context<Self>) {
        let Some(job) = self.draft_job(cx) else { return };
        if self.sched.busy {
            return;
        }
        self.sched.busy = true;
        let r = if job.id.is_empty() { req::create_schedule(&job) } else { req::replace_schedule(&job) };
        self.call(r, cx, |this, res: anyhow::Result<serde_json::Value>, cx| {
            this.sched.busy = false;
            match res {
                Ok(_) => {
                    this.sched.form = None;
                    this.load_schedules(cx);
                }
                Err(e) => fail(cx, "Could not save the schedule", e),
            }
        });
    }

    fn toggle_job(&mut self, mut job: Job, cx: &mut Context<Self>) {
        job.enabled = !job.enabled;
        self.call(req::replace_schedule(&job), cx, |this, res: anyhow::Result<serde_json::Value>, cx| {
            if let Err(e) = res {
                fail(cx, "Could not change the schedule", e);
            }
            this.load_schedules(cx);
        });
    }

    fn delete_job(&mut self, id: String, cx: &mut Context<Self>) {
        if self.sched.form.as_ref().and_then(|f| f.editing.as_ref()).is_some_and(|j| j.id == id) {
            self.sched.form = None;
        }
        self.call(req::delete_schedule(&id), cx, |this, res: anyhow::Result<serde_json::Value>, cx| {
            if let Err(e) = res {
                fail(cx, "Could not delete the schedule", e);
            }
            this.load_schedules(cx);
        });
    }

    pub(super) fn render_schedules(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::calm();
        let now = clock::now_secs();
        let off = clock::local_offset();
        let stats = self.sel_stats().cloned();
        let mut out = div().flex().flex_col();
        if let Some(e) = &self.sched.error {
            out = out.child(widgets::bad_text(e.clone()).mb(px(10.)));
        }
        let open = self.sched.form.is_some();
        out = out.child(
            div().mb(px(12.)).flex().child(button(
                "schedule-new",
                if open { "Cancel" } else { "New schedule" },
                if open { Weight::Ghost } else { Weight::Plain },
                true,
                cx.listener(move |this, _, window, cx| {
                    if this.sched.form.is_some() {
                        this.sched.form = None;
                    } else {
                        this.open_form(None, cx);
                        this.inputs.sched_prompt.update(cx, |i, cx| i.focus(window, cx));
                    }
                    cx.notify();
                }),
            )),
        );
        if open {
            out = out.child(self.render_schedule_form(cx));
        }

        let jobs = self.sched.jobs.clone();
        if jobs.is_empty() {
            if self.sched.loaded && !open {
                out = out.child(widgets::note("Nothing is scheduled on this machine. A schedule starts a session on its own, at a set time or a few minutes after a usage limit resets."));
            }
            return out.into_any_element();
        }
        let mut list = card().mt(px(if open { 16. } else { 0. }));
        for (i, job) in jobs.iter().enumerate() {
            let done = !job.enabled && !job.rearm && !job.last_status.is_empty() && !job.last_status.starts_with("error");
            let when = status_text(job, stats.as_ref(), now);
            let toggled = job.clone();
            let edit = job.clone();
            let del = job.id.clone();
            let editing = self.sched.form.as_ref().and_then(|f| f.editing.as_ref()).is_some_and(|j| j.id == job.id);
            list = list.child(
                row(i == 0)
                    .when(editing, |d| d.bg(t.canvas))
                    .child(widgets::switch(
                        SharedString::from(format!("job-toggle-{i}")),
                        job.enabled,
                        true,
                        cx.listener(move |this, _, _, cx| this.toggle_job(toggled.clone(), cx)),
                    ))
                    .child(
                        div()
                            .id(SharedString::from(format!("job-{i}")))
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .cursor_pointer()
                            .when(!job.enabled, |d| d.opacity(0.7))
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(if job.name.is_empty() { "Scheduled prompt".to_string() } else { job.name.clone() }),
                            )
                            .child(widgets::sub_text(summary(job, &self.sched.history, off)))
                            .when(!job.last_status.is_empty(), |d| {
                                let text = format!("last: {}", job.last_status);
                                d.child(if job.last_status.starts_with("error") { widgets::bad_text(text) } else { widgets::mono_text(text).text_color(theme::calm().text3) })
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.open_form(Some(edit.clone()), cx);
                                cx.notify();
                            })),
                    )
                    .child(widgets::mono_text(when).text_color(if done { t.ok } else { t.text2 }))
                    .child(
                        div()
                            .id(SharedString::from(format!("job-delete-{i}")))
                            .size(px(28.))
                            .rounded(px(7.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(theme::calm().sunk))
                            .child(widgets::ico("x", 15., t.text3))
                            .on_click(cx.listener(move |this, _, _, cx| this.delete_job(del.clone(), cx))),
                    ),
            );
        }
        out.child(list).into_any_element()
    }

    fn render_schedule_form(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        let Some(f) = self.sched.form.as_ref() else { return div() };
        let (target, trigger, window, model, mode, rearm) =
            (f.target.clone(), f.trigger.clone(), f.window.clone(), f.model.clone(), f.mode.clone(), f.rearm);
        let session_id = f.session_id.clone();
        let editing = f.editing.is_some();
        let stats = self.sel_stats().cloned().unwrap_or_default();
        let eyebrow = |s: &str| div().mb(px(8.)).text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(t.text3).child(s.to_uppercase());

        let set_target = self.pick(cx, |this, v, _| {
            if let Some(f) = this.sched.form.as_mut() {
                f.target = v
            }
        });
        let set_trigger = self.pick(cx, |this, v, _| {
            if let Some(f) = this.sched.form.as_mut() {
                f.trigger = v
            }
        });

        // Where it runs.
        let mut place = div().flex().flex_col().gap(px(10.)).child(eyebrow("Where it runs")).child(segmented(
            "sched-target",
            &[("new", "New session"), ("resume", "Resume a session")],
            &target,
            set_target,
        ));
        if target == "new" {
            let mut folders: Vec<(String, String)> = Vec::new();
            for h in &self.sched.history {
                if !h.cwd.is_empty() && !folders.iter().any(|(v, _)| *v == h.cwd) {
                    folders.push((h.cwd.clone(), h.cwd.clone()));
                }
            }
            let recent = self.menu_field("sched-folders", "Recent folders", folders.into_iter().take(15).collect(), "", cx, |this, v, cx| {
                Self::set_text(&this.inputs.sched_cwd, &v, cx)
            });
            place = place.child(
                div()
                    .child(widgets::field_label("Folder"))
                    .child(div().flex().gap(px(8.)).child(div().flex_1().child(self.inputs.sched_cwd.clone())).child(div().w(px(170.)).child(recent))),
            );
        } else {
            let items: Vec<(String, String)> = self
                .sched
                .history
                .iter()
                .map(|h| (h.id.clone(), if h.title.is_empty() { h.id.clone() } else { h.title.clone() }))
                .collect();
            let current = items.iter().find(|(v, _)| *v == session_id).map(|(_, l)| l.clone()).unwrap_or_else(|| "Pick a session\u{2026}".into());
            let picker = self.menu_field("sched-session", current, items, &session_id, cx, |this, v, _| {
                if let Some(f) = this.sched.form.as_mut() {
                    f.session_id = v
                }
            });
            place = place.child(div().child(widgets::field_label("Session")).child(picker));
        }
        let mut two = div().flex().gap(px(12.));
        if target == "new" {
            let items: Vec<(String, String)> = MODELS.iter().map(|m| (m.to_string(), super::reviews::model_label(m, &stats.model_versions))).collect();
            let label = super::reviews::model_label(&model, &stats.model_versions);
            let picker = self.menu_field("sched-model", label, items, &model, cx, |this, v, _| {
                if let Some(f) = this.sched.form.as_mut() {
                    f.model = v
                }
            });
            two = two.child(div().flex_1().child(widgets::field_label("Model")).child(picker));
        }
        let mode_label = MODES.iter().find(|(v, _)| *v == mode).map(|(_, l)| l.to_string()).unwrap_or(mode.clone());
        let picker = self.menu_field("sched-mode", mode_label, MODES.iter().map(|(v, l)| (v.to_string(), l.to_string())).collect(), &mode, cx, |this, v, _| {
            if let Some(f) = this.sched.form.as_mut() {
                f.mode = v
            }
        });
        two = two.child(div().flex_1().child(widgets::field_label("Mode")).child(picker));
        place = place.child(two);

        // When.
        let mut when = div().flex().flex_col().gap(px(10.)).child(eyebrow("When")).child(segmented(
            "sched-trigger",
            &[("reset", "After quota resets"), ("at", "At a set time")],
            &trigger,
            set_trigger,
        ));
        if trigger == "reset" {
            let wl = WINDOWS.iter().find(|(v, _)| *v == window).map(|(_, l)| l.to_string()).unwrap_or_default();
            let wpicker = self.menu_field("sched-window", wl, WINDOWS.iter().map(|(v, l)| (v.to_string(), l.to_string())).collect(), &window, cx, |this, v, _| {
                if let Some(f) = this.sched.form.as_mut() {
                    f.window = v
                }
            });
            when = when.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(13.5))
                    .text_color(t.text2)
                    .child(div().w(px(64.)).child(self.inputs.sched_offset.clone()))
                    .child("min after the")
                    .child(div().w(px(160.)).child(wpicker))
                    .child("resets"),
            );
            if let Some(at) = stats.rate_resets.get(&window) {
                when = when.child(widgets::sub_text(format!(
                    "Next {} reset {}",
                    if window == "seven_day" { "weekly" } else { "5-hour" },
                    clock::relative(*at, clock::now_secs())
                )));
            }
        } else {
            let typed = self.text(&self.inputs.sched_at, cx);
            let parsed = clock::parse_local(&typed, clock::local_offset());
            when = when.child(div().child(widgets::field_label("Date and time")).child(div().w(px(220.)).child(self.inputs.sched_at.clone()))).child(
                match parsed {
                    Some(at) => widgets::sub_text(format!("Local time \u{b7} {}", clock::relative(at, clock::now_secs()))),
                    None if typed.trim().is_empty() => widgets::sub_text("Local time, as 2026-12-06 09:30."),
                    None => widgets::warn_text("Write it as 2026-12-06 09:30."),
                },
            );
        }

        // The read-back and the action.
        let job = self.draft_job(cx);
        let target_name = clip(
            &if target == "new" {
                let c = last_segment(self.inputs.sched_cwd.read(cx).text());
                if c.is_empty() { "new session".into() } else { c }
            } else {
                self.sched.history.iter().find(|h| h.id == session_id).map(|h| h.title.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| "a session".into())
            },
            22,
        );
        let mode_short = match mode.as_str() {
            "acceptEdits" => "accept-edits",
            "default" => "ask",
            m => m,
        };
        let when_text = if trigger == "at" {
            match clock::parse_local(&self.text(&self.inputs.sched_at, cx), clock::local_offset()) {
                Some(at) => format!("at {}", clock::short_local(at, clock::local_offset())),
                None => "at a set time".into(),
            }
        } else {
            format!("+{}m after {} reset", self.text(&self.inputs.sched_offset, cx).trim(), if window == "seven_day" { "weekly" } else { "5h" })
        };
        let line1 = if target == "new" { format!("new  {target_name} \u{b7} {model} \u{b7} {mode_short}") } else { format!("resume  {target_name} \u{b7} {mode_short}") };
        let line2 = format!("{when_text} \u{b7} {}", if rearm { "repeats" } else { "once" });
        let can = job.is_some() && !self.sched.busy;

        card()
            .p(px(18.))
            .gap(px(18.))
            .child(div().child(eyebrow("Prompt")).child(self.inputs.sched_prompt.clone()))
            .child(place)
            .child(when)
            .child(
                div()
                    .id("sched-repeat")
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .cursor_pointer()
                    .child(widgets::switch_face(rearm))
                    .child(widgets::label(
                        "Repeat after each run",
                        Some(if rearm { "Re-arms itself when it finishes" } else { "Runs once, then removes itself" }.into()),
                    ))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(f) = this.sched.form.as_mut() {
                            f.rearm = !f.rearm;
                        }
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .p(px(12.))
                    .rounded(px(10.))
                    .bg(t.sunk)
                    .font_family(theme::MONO)
                    .text_size(px(12.5))
                    .text_color(t.text2)
                    .child(div().text_size(px(10.5)).text_color(t.text3).mb(px(4.)).child("SCHEDULE"))
                    .child(line1)
                    .child(line2),
            )
            .child(div().flex().justify_end().child(button(
                "schedule-submit",
                if self.sched.busy {
                    "Saving\u{2026}"
                } else if editing {
                    "Save changes"
                } else {
                    "Create schedule"
                },
                Weight::Solid,
                can,
                cx.listener(|this, _, _, cx| this.submit_schedule(cx)),
            )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hist() -> Vec<HistoryEntry> {
        vec![HistoryEntry { id: "s1".into(), title: "Fix the ring".into(), cwd: "/tmp/agent/proj".into() }]
    }

    #[test]
    fn a_new_reset_job_compiles() {
        let f = Form::default();
        let d = Draft { form: &f, prompt: " tidy up ", cwd: "/tmp/x", offset: "5", at: "" };
        let j = d.job(&hist(), 0).unwrap();
        assert_eq!(j.prompt, "tidy up");
        assert_eq!(j.target, Target { kind: "new".into(), cwd: "/tmp/x".into(), model: "opus".into(), mode: "acceptEdits".into(), ..Default::default() });
        assert_eq!(j.trigger, Trigger { kind: "reset".into(), window: "five_hour".into(), offset_sec: 300, ..Default::default() });
        assert!(j.rearm);
        assert!(j.id.is_empty());
    }

    #[test]
    fn a_resume_at_job_carries_the_sessions_folder() {
        let f = Form { target: "resume".into(), session_id: "s1".into(), trigger: "at".into(), rearm: false, ..Default::default() };
        let d = Draft { form: &f, prompt: "go on", cwd: "", offset: "", at: "2026-12-06 09:30" };
        let j = d.job(&hist(), 19800).unwrap();
        assert_eq!(j.target.cwd, "/tmp/agent/proj");
        assert_eq!(j.target.session_id, "s1");
        assert_eq!(j.trigger.at, "2026-12-06T04:00:00Z");
        assert!(j.target.model.is_empty());
    }

    #[test]
    fn incomplete_forms_are_not_schedules() {
        let f = Form::default();
        assert!(Draft { form: &f, prompt: "", cwd: "/x", offset: "1", at: "" }.job(&[], 0).is_none());
        assert!(Draft { form: &f, prompt: "p", cwd: "", offset: "1", at: "" }.job(&[], 0).is_none());
        let at = Form { trigger: "at".into(), ..Default::default() };
        assert!(Draft { form: &at, prompt: "p", cwd: "/x", offset: "", at: "soon" }.job(&[], 0).is_none());
        let resume = Form { target: "resume".into(), ..Default::default() };
        assert!(Draft { form: &resume, prompt: "p", cwd: "", offset: "1", at: "" }.job(&hist(), 0).is_none());
    }

    #[test]
    fn editing_keeps_the_id_and_the_enabled_state() {
        let old = Job { id: "j9".into(), enabled: false, ..Default::default() };
        let f = Form { editing: Some(old), ..Default::default() };
        let j = Draft { form: &f, prompt: "p", cwd: "/x", offset: "0", at: "" }.job(&[], 0).unwrap();
        assert_eq!((j.id.as_str(), j.enabled), ("j9", false));
    }

    #[test]
    fn status_reads_like_the_web() {
        let mut j = Job { enabled: false, rearm: false, last_status: "fired".into(), ..Default::default() };
        assert_eq!(status_text(&j, None, 0), "done");
        j.last_status.clear();
        assert_eq!(status_text(&j, None, 0), "paused");
        let mut s = MachineStats::default();
        s.rate_resets.insert("five_hour".into(), 1000 + 3600);
        let r = Job { enabled: true, trigger: Trigger { kind: "reset".into(), window: "five_hour".into(), offset_sec: 60, ..Default::default() }, ..Default::default() };
        assert_eq!(status_text(&r, Some(&s), 1000), "in 1h 1m");
        assert_eq!(status_text(&r, None, 1000), "reading quota\u{2026}");
        assert_eq!(summary(&r, &[], 0), "1 min after 5-hour reset \u{b7} new session in ");
    }
}
