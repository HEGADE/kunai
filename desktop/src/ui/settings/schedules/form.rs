// The schedule form, as rows in place: under the Schedules group's last row
// for a new one, under the job's own row for an edit. The prompt takes a
// full-width row; every other field is a label with its control in the same
// right-hand column as everywhere else in the panel. The last row reads back
// what will be armed, in the scheduler's own terms, beside the button that
// commits it. Only the presentation lives here, so a new design replaces
// this file alone.

use super::super::SettingsView;
use super::super::clock;
use super::super::rows::{self, Item};
use super::{MODELS, MODES, WINDOWS, clip, last_segment, summary};
use gpui::{AnyElement, Context, Div, Window, div, prelude::*};

impl SettingsView {
    fn set_form(&mut self, f: impl FnOnce(&mut super::Form)) {
        if let Some(form) = self.sched.form.as_mut() {
            f(form);
        }
    }

    pub(super) fn render_schedule_form(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(f) = self.sched.form.as_ref() else { return Vec::new() };
        let (target, trigger, window_key, model, mode, rearm) = (f.target.clone(), f.trigger.clone(), f.window.clone(), f.model.clone(), f.mode.clone(), f.rearm);
        let session_id = f.session_id.clone();
        let editing = f.editing.clone();
        let stats = self.sel_stats().cloned().unwrap_or_default();
        let mut out: Vec<AnyElement> = Vec::new();

        out.push(rows::flow_row().child(self.field(&self.inputs.sched_prompt, window, cx).flex_1().min_w_0()).into_any_element());

        let where_entries = vec![Item::new("new", "New session"), Item::new("resume", "Resume a session")];
        let where_label = if target == "new" { "New session" } else { "Resume a session" };
        let pick = self.dropdown("sched-target", where_label, where_entries, &target, true, cx, |this, v, _| this.set_form(|f| f.target = v));
        out.push(rows::field_row("Runs in", pick).into_any_element());

        if target == "new" {
            // The folder is typed or picked from the ones sessions ran in.
            let mut folders: Vec<Item> = Vec::new();
            for h in &self.sched.history {
                if !h.cwd.is_empty() && !folders.iter().any(|i| i.value == h.cwd) {
                    folders.push(Item::new(h.cwd.clone(), h.cwd.clone()));
                }
            }
            folders.truncate(15);
            let key = "sched-folders";
            let menu = self.row_menu(key, folders, cx, |this, v, cx| Self::set_text(&this.inputs.sched_cwd, &v, cx));
            out.push(
                rows::flow_row()
                    .relative()
                    .child(self.field(&self.inputs.sched_cwd, window, cx).flex_1().min_w_0())
                    .child(rows::link("sched-recent", "Recent", cx.listener(move |this, _, _, cx| this.toggle_menu(key, cx))))
                    .children(menu)
                    .into_any_element(),
            );
            let entries = MODELS.iter().map(|m| Item::new(m.to_string(), super::super::reviews::model_label(m, &stats.model_versions))).collect();
            let label = super::super::reviews::model_label(&model, &stats.model_versions);
            let pick = self.dropdown("sched-model", label, entries, &model, true, cx, |this, v, _| this.set_form(|f| f.model = v));
            out.push(rows::field_row("Model", pick).into_any_element());
        } else {
            let entries: Vec<Item> = self.sched.history.iter().map(|h| Item::new(h.id.clone(), if h.title.is_empty() { h.id.clone() } else { h.title.clone() })).collect();
            let current = entries.iter().find(|i| i.value == session_id).map(|i| i.label.clone()).unwrap_or_else(|| "Pick a session\u{2026}".into());
            let pick = self.dropdown("sched-session", current, entries, &session_id, true, cx, |this, v, _| this.set_form(|f| f.session_id = v));
            out.push(rows::field_row("Session", pick).into_any_element());
        }
        let mode_label = MODES.iter().find(|(v, _)| *v == mode).map(|(_, l)| l.to_string()).unwrap_or(mode.clone());
        let entries = MODES.iter().map(|(v, l)| Item::new(*v, *l)).collect();
        let pick = self.dropdown("sched-mode", mode_label, entries, &mode, true, cx, |this, v, _| this.set_form(|f| f.mode = v));
        out.push(rows::field_row("Mode", pick).into_any_element());

        let when_entries = vec![Item::new("reset", "After a limit resets"), Item::new("at", "At a set time")];
        let when_label = if trigger == "at" { "At a set time" } else { "After a limit resets" };
        let pick = self.dropdown("sched-trigger", when_label, when_entries, &trigger, true, cx, |this, v, _| this.set_form(|f| f.trigger = v));
        out.push(rows::field_row("When", pick).into_any_element());
        if trigger == "reset" {
            let wl = WINDOWS.iter().find(|(v, _)| *v == window_key).map(|(_, l)| l.to_string()).unwrap_or_default();
            let entries = WINDOWS.iter().map(|(v, l)| Item::new(*v, *l)).collect();
            let pick = self.dropdown("sched-window", wl, entries, &window_key, true, cx, |this, v, _| this.set_form(|f| f.window = v));
            out.push(rows::field_row("Which limit", pick).into_any_element());
            out.push(rows::field_row("Minutes after", self.col_field(&self.inputs.sched_offset, window, cx)).into_any_element());
        } else {
            out.push(rows::field_row("Date and time", self.col_field(&self.inputs.sched_at, window, cx)).into_any_element());
        }
        out.push(
            rows::field_row("Repeat after each run", div().ml_auto().child(rows::switch("sched-repeat", rearm, true, cx.listener(|this, _, _, cx| {
                this.set_form(|f| f.rearm = !f.rearm);
                cx.notify();
            }))))
            .into_any_element(),
        );

        // The read-back and the action.
        let can = self.draft_job(cx).is_some() && !self.sched.busy;
        let readback = self.readback(cx);
        let del = editing.as_ref().map(|j| {
            let id = j.id.clone();
            rows::danger_link("schedule-delete", "Delete", cx.listener(move |this, _, _, cx| this.delete_job(id.clone(), cx)))
        });
        let label = if self.sched.busy {
            "Saving\u{2026}"
        } else if editing.is_some() {
            "Save"
        } else {
            "Create"
        };
        out.push(
            rows::flow_row()
                .child(rows::mono(readback).flex_1())
                .children(del)
                .child(rows::button("schedule-submit", label, can, cx.listener(|this, _, _, cx| this.submit_schedule(cx))))
                .child(rows::cancel("schedule-cancel", cx.listener(|this, _, _, cx| {
                    this.sched.form = None;
                    cx.notify();
                })))
                .into_any_element(),
        );
        out
    }

    /// What will be armed, in the scheduler's own terms.
    fn readback(&self, cx: &Context<Self>) -> String {
        let Some(f) = self.sched.form.as_ref() else { return String::new() };
        let target = if f.target == "new" {
            let c = last_segment(self.inputs.sched_cwd.read(cx).text());
            if c.is_empty() { "new session".into() } else { c }
        } else {
            self.sched.history.iter().find(|h| h.id == f.session_id).map(|h| h.title.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| "a session".into())
        };
        let when = if f.trigger == "at" {
            match clock::parse_local(&self.text(&self.inputs.sched_at, cx), clock::local_offset()) {
                Some(at) => clock::short_local(at, clock::local_offset()),
                None => "at a set time".into(),
            }
        } else {
            format!("+{}m {}", self.text(&self.inputs.sched_offset, cx).trim(), if f.window == "seven_day" { "weekly" } else { "5h" })
        };
        format!("{} \u{b7} {when}{}", clip(&target, 16), if f.rearm { " \u{b7} repeats" } else { "" })
    }

    /// The line under the group while the form is open: whether the time
    /// typed reads, when the limit resets next, or what the job did last.
    pub(super) fn schedule_note(&self, cx: &Context<Self>) -> Option<Div> {
        let f = self.sched.form.as_ref()?;
        if f.trigger == "at" {
            let typed = self.text(&self.inputs.sched_at, cx);
            return Some(match clock::parse_local(&typed, clock::local_offset()) {
                Some(at) => rows::note(format!("Local time, {}.", clock::relative(at, clock::now_secs())), None),
                None if typed.trim().is_empty() => rows::note("Local time, written 2026-12-06 09:30.", None),
                None => rows::warn_note("Write it as 2026-12-06 09:30."),
            });
        }
        if let Some(j) = &f.editing {
            let what = summary(j, &self.sched.history, clock::local_offset());
            return Some(if j.last_status.starts_with("error") {
                rows::bad_note(format!("Last run: {}", j.last_status))
            } else if j.last_status.is_empty() {
                rows::note(what, None)
            } else {
                rows::note(format!("Last run: {}. {what}", j.last_status), None)
            });
        }
        let stats = self.sel_stats()?;
        let at = stats.rate_resets.get(&f.window)?;
        Some(rows::note(
            format!("The {} limit resets {}.", if f.window == "seven_day" { "weekly" } else { "5-hour" }, clock::relative(*at, clock::now_secs())),
            None,
        ))
    }
}
