// What a subagent did, opened from the agents card: summary first. The header
// says who it is and how long it has worked; NOW says what it is doing this
// moment and why; the tiles give the numbers the app actually has; CHANGED,
// READ and RAN say what it touched; LATEST STEPS is the last few things it
// did with what it said between them, and "Show all" opens the rest in
// place. It is read from the open session's state every frame, so a running
// agent's panel moves while it is open. The summarising is api::tracesum;
// this file and agenttrace_parts.rs only draw.

use super::Shell;
use super::agenttrace_parts::{chip_file, chip_ran, section, step_rows, thumbs};
use super::overlay::{Overlay, panel};
use super::sidebar::ico;
use super::tint::{Tint, square_at};
use crate::api::chat::clock;
use crate::api::tracesum::{self, Summary};
use crate::model::AgentTrace;
use crate::theme;
use crate::ui::conversation::spinner::Spinner;
use gpui::{AnyElement, ClickEvent, Context, FontWeight, IntoElement, div, prelude::*, px};

/// How many steps LATEST STEPS shows before "Show all".
const LATEST: usize = 7;

/// The square that stands for an agent's type.
fn kind_square(kind: &str) -> (&'static str, Tint) {
    match kind {
        "Explore" => ("magnifying-glass", Tint::Blue),
        "Plan" => ("list-checks", Tint::Purple),
        "" => ("robot", Tint::Grey),
        _ => ("sparkle", Tint::Peach),
    }
}

/// "general-purpose" as "General-purpose agent".
fn kind_name(kind: &str) -> String {
    if kind.is_empty() {
        return "Agent".into();
    }
    let mut c = kind.chars();
    let first = c.next().map(|f| f.to_uppercase().collect::<String>()).unwrap_or_default();
    format!("{first}{} agent", c.as_str())
}

/// 179000 as "179k", 20700 as "20.7k".
pub(super) fn short_count(n: i64) -> String {
    match n {
        n if n >= 100_000 => format!("{}k", n / 1000),
        n if n >= 1000 => format!("{:.1}k", n as f64 / 1000.).replace(".0k", "k"),
        n => n.to_string(),
    }
}

impl Shell {
    /// The trace to draw: the open session's, or in fixture mode the
    /// reference agent.
    fn trace_for(&self, tool_use_id: &str) -> Option<AgentTrace> {
        if self.fixture_rows.is_some() {
            return crate::api::tracefixture::trace(tool_use_id);
        }
        self.open.as_ref().and_then(|o| o.chat.agent_trace(tool_use_id))
    }

    pub(super) fn render_agent_trace(&self, tool_use_id: &str, all: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::calm();
        let close = div()
            .id("trace-close")
            .flex_none()
            .size(px(28.))
            .rounded(px(8.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.bg(theme::calm().sunk))
            .child(ico("x", 14., t.text3))
            .on_click(cx.listener(|this, _: &ClickEvent, w, cx| this.close_overlay(w, cx)));
        let Some(tr) = self.trace_for(tool_use_id) else {
            return panel(560.)
                .p(px(14.))
                .child(div().flex().items_center().child(div().flex_1().text_color(t.text2).child("This agent is no longer on record.")).child(close))
                .into_any_element();
        };
        let sum = tracesum::summarize(&tr);

        // Header: the type's square, the title, and who it is and how long.
        let (icon, tint) = kind_square(&tr.kind);
        let (status, status_color) = if tr.running {
            (format!("Working {}", clock(tr.elapsed_ms as i64)), t.run)
        } else if tr.elapsed_ms > 0 {
            (format!("Finished in {}", clock(tr.elapsed_ms as i64)), t.text3)
        } else {
            ("Finished".into(), t.text3)
        };
        let head = div()
            .flex()
            .items_start()
            .gap(px(12.))
            .child(square_at(icon, tint, 34., 10., 17.).mt(px(2.)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(div().text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).text_color(t.text).child(tr.title.clone()))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(5.))
                            .text_size(px(12.5))
                            .text_color(t.text3)
                            .child(kind_name(&tr.kind))
                            .child("\u{00b7}")
                            .child(div().text_color(status_color).child(status)),
                    ),
            )
            .child(close);

        let mut body = div().flex().flex_col().gap(px(18.)).px(px(18.)).pt(px(16.)).pb(px(14.)).child(head);
        if let Some(now) = &sum.now {
            body = body.child(now_block(now, tool_use_id));
        }
        if let Some(tiles) = tiles(&tr, &sum) {
            body = body.child(tiles);
        }
        if !sum.changed.is_empty() {
            let n = sum.changed.len();
            body = body.child(section(
                "CHANGED",
                if n == 1 { "1 file".into() } else { format!("{n} files") },
                div().flex().flex_wrap().gap(px(6.)).children(sum.changed.iter().map(|f| chip_file(f, true))).into_any_element(),
            ));
        }
        if !sum.read.is_empty() || !sum.images.is_empty() {
            let mut note = match sum.read.len() {
                0 => String::new(),
                1 => "1 file".into(),
                n => format!("{n} files"),
            };
            if !sum.images.is_empty() {
                let n = sum.images.len();
                if !note.is_empty() {
                    note.push_str(", ");
                }
                note.push_str(&if n == 1 { "1 image".into() } else { format!("{n} images") });
            }
            let mut col = div().flex().flex_col().gap(px(8.));
            if !sum.read.is_empty() {
                col = col.child(div().flex().flex_wrap().gap(px(6.)).children(sum.read.iter().map(|f| chip_file(f, false))));
            }
            if !sum.images.is_empty() {
                col = col.child(thumbs(self, &sum.images, cx));
            }
            body = body.child(section("READ", note, col.into_any_element()));
        }
        if !sum.ran.is_empty() {
            let n = sum.commands;
            body = body.child(section(
                "RAN",
                if n == 1 { "1 command".into() } else { format!("{n} commands") },
                div().flex().flex_wrap().gap(px(6.)).children(sum.ran.iter().map(|(p, n)| chip_ran(p, *n))).into_any_element(),
            ));
        }

        // LATEST STEPS sits under a full-width rule, then grows in place.
        let shown = if all { &sum.lines[..] } else { tracesum::latest(&sum.lines, LATEST) };
        let more = sum.steps > shown.iter().filter(|l| matches!(l, tracesum::Line::Step { .. })).count();
        let toggle = (more || all).then(|| {
            let id = tool_use_id.to_string();
            div()
                .id("trace-all")
                .cursor_pointer()
                .text_size(px(12.5))
                .text_color(t.run)
                .hover(|s| s.underline())
                .child(if all { "Show latest".to_string() } else { format!("Show all {}", sum.steps) })
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.set_overlay(Overlay::Agent { tool_use_id: id.clone(), all: !all }, cx)
                }))
        });
        let steps = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .px(px(18.))
            .pt(px(14.))
            .pb(px(16.))
            .border_t_1()
            .border_color(t.line)
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(div().flex_1().text_size(px(11.5)).font_weight(FontWeight::MEDIUM).text_color(t.text3).child("LATEST STEPS"))
                    .children(toggle),
            )
            .child(step_rows(shown, &tr.streaming, tr.running, tool_use_id));

        panel(600.)
            .p(px(0.))
            .child(div().id("trace-body").max_h(px(680.)).overflow_y_scroll().child(body).child(steps))
            .into_any_element()
    }
}

/// What it is doing this moment: the step, its command, and where it is in
/// what it set out to do.
fn now_block(now: &tracesum::Now, id: &str) -> AnyElement {
    let t = theme::calm();
    let label = match now.for_ms {
        Some(ms) => format!("NOW \u{00b7} FOR {}", clock(ms as i64)),
        None => "NOW".into(),
    };
    let mut col = div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(Spinner::new(gpui::SharedString::from(format!("now-{id}")), t.spin_track, t.run).sized(12.))
                .child(div().text_size(px(11.5)).font_weight(FontWeight::SEMIBOLD).text_color(t.run).child(label)),
        )
        .child(div().text_size(px(15.)).font_weight(FontWeight::MEDIUM).text_color(t.text).child(now.text.clone()));
    if !now.command.is_empty() {
        col = col.child(
            div()
                .font_family(theme::MONO)
                .text_size(px(11.5))
                .text_color(t.text3)
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(now.command.clone()),
        );
    }
    if let Some((chapter, prev)) = &now.chapter {
        let mut line = div().flex().flex_wrap().gap(px(4.)).text_size(px(12.5)).text_color(t.text2).child(div().text_color(t.text3).child("In"));
        match prev {
            Some(p) => line = line.child(format!("{chapter},")).child(div().text_color(t.text3).child("after")).child(p.clone()),
            None => line = line.child(chapter.clone()),
        }
        col = col.child(line);
    }
    col.into_any_element()
}

/// The numbers the app really has, one tile each; a tile with nothing to
/// show is left out rather than drawn as a dash.
fn tiles(tr: &AgentTrace, sum: &Summary) -> Option<AnyElement> {
    let t = theme::calm();
    let mut vals: Vec<(String, &str)> = Vec::new();
    if tr.elapsed_ms > 0 {
        vals.push((clock(tr.elapsed_ms as i64), "elapsed"));
    }
    let steps = sum.steps.max(tr.tools);
    if steps > 0 {
        vals.push((steps.to_string(), "steps"));
    }
    if tr.context_tokens > 0 {
        vals.push((short_count(tr.context_tokens), "context"));
    }
    if vals.is_empty() {
        return None;
    }
    let n = vals.len();
    let row = div().flex().rounded(px(10.)).border_1().border_color(t.line).children(vals.into_iter().enumerate().map(|(i, (v, l))| {
        let mut cell = div()
            .flex_1()
            .flex()
            .flex_col()
            .px(px(14.))
            .py(px(10.))
            .child(div().text_size(px(19.)).font_weight(FontWeight::SEMIBOLD).text_color(t.text).child(v))
            .child(div().text_size(px(12.)).text_color(t.text3).child(l));
        if i + 1 < n {
            cell = cell.border_r_1().border_color(t.line);
        }
        cell
    }));
    Some(row.into_any_element())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_and_kinds_read_short() {
        assert_eq!(short_count(179_400), "179k");
        assert_eq!(short_count(20_700), "20.7k");
        assert_eq!(short_count(3_000), "3k");
        assert_eq!(short_count(950), "950");
        assert_eq!(kind_name("general-purpose"), "General-purpose agent");
        assert_eq!(kind_name(""), "Agent");
    }
}
