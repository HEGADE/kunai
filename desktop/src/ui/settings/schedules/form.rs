// The schedule form: a new schedule or an edit of one. It reads back what it
// will arm as a short expression before the button, so what is being
// committed is checked before it is.

use super::super::SettingsView;
use super::super::clock;
use super::super::widgets::{self, Weight, button, segmented};
use super::{MODELS, MODES, WINDOWS, clip, last_segment};
use crate::theme;
use gpui::{Context, IntoElement, div, prelude::*, px};

impl SettingsView {
    pub(super) fn render_schedule_form(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        let Some(f) = self.sched.form.as_ref() else { return div() };
        let (target, trigger, window, model, mode, rearm) =
            (f.target.clone(), f.trigger.clone(), f.window.clone(), f.model.clone(), f.mode.clone(), f.rearm);
        let session_id = f.session_id.clone();
        let editing = f.editing.is_some();
        let stats = self.sel_stats().cloned().unwrap_or_default();
        let eyebrow = |s: &str| widgets::field_label(s.to_string());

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
            let items: Vec<(String, String)> = MODELS.iter().map(|m| (m.to_string(), super::super::reviews::model_label(m, &stats.model_versions))).collect();
            let label = super::super::reviews::model_label(&model, &stats.model_versions);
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

        widgets::flow()
            .gap(px(20.))
            .child(widgets::flow_head(if editing { "Edit schedule" } else { "New schedule" }, None).mb(px(-6.)))
            .child(div().child(eyebrow("Prompt")).child(self.inputs.sched_prompt.clone()))
            .child(place)
            .child(when)
            .child(
                widgets::row(true)
                    .id("sched-repeat")
                    .cursor_pointer()
                    .child(widgets::label(
                        "Repeat after each run",
                        Some(if rearm { "Re-arms itself when it finishes" } else { "Runs once, then removes itself" }.into()),
                    ))
                    .child(widgets::switch_face(rearm))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(f) = this.sched.form.as_mut() {
                            f.rearm = !f.rearm;
                        }
                        cx.notify();
                    })),
            )
            // What will be armed, read back in the scheduler's own terms
            // before it is committed.
            .child(
                div()
                    .px(px(12.))
                    .py(px(10.))
                    .rounded(px(8.))
                    .bg(t.sunk)
                    .font_family(theme::MONO)
                    .text_size(px(12.5))
                    .line_height(px(19.))
                    .text_color(t.text2)
                    .child(line1)
                    .child(line2),
            )
            .child(
                widgets::actions()
                    .mt(px(0.))
                    .child(button(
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
                    ))
                    .child(button("schedule-cancel", "Cancel", Weight::Ghost, true, cx.listener(|this, _, _, cx| {
                        this.sched.form = None;
                        cx.notify();
                    }))),
            )
    }
}
