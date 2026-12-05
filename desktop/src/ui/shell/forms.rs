// The frame's small forms: running a prompt in a loop (LoopSheet.svelte) and
// scheduling one for later (ScheduleAfter.svelte). Same words as the web;
// drawn as Calm dialogs. Choosing a folder has grown its own module (browse/).

use super::input::{InputEvent, TextInput};
use super::overlay::{Overlay, button, field, panel};
use super::sidebar::ico;
use super::{Shell, toast};
use crate::api::wire::Command;
use crate::theme;
use gpui::{ClickEvent, Context, Div, Entity, FontWeight, IntoElement, SharedString, Subscription, Window, div, prelude::*, px};
use serde_json::json;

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
    sheet_with(480., title, None, lede, cx)
}

/// The same frame at another width, with a quieter aside after the title
/// (the folder picker's "on linux").
pub(super) fn sheet_with(w: f32, title: &'static str, aside: Option<String>, lede: &'static str, cx: &mut Context<Shell>) -> Div {
    let t = theme::calm();
    panel(w)
        .p(px(16.))
        .gap(px(10.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(div().text_size(px(16.)).font_weight(FontWeight::MEDIUM).child(title))
                .children(aside.map(|a| div().text_size(px(14.)).text_color(t.text3).child(a)))
                .child(div().flex_1())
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
    }
}
