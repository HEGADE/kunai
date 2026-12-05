// What a subagent did (the web's AgentTrace), opened from the agents card: its
// tool calls in order, each with how it went, and what it said, under a
// hairline rail that says "this happened inside the agent". It is read from
// the open session's state every frame, so a running agent's trace grows while
// it is open.

use super::overlay::panel;
use super::sidebar::ico;
use super::Shell;
use crate::api::chat::clock;
use crate::model::TraceRow;
use crate::theme;
use gpui::{AnyElement, ClickEvent, Context, FontWeight, IntoElement, div, prelude::*, px};

impl Shell {
    pub(super) fn render_agent_trace(&self, tool_use_id: &str, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::calm();
        let trace = self.open.as_ref().and_then(|o| o.chat.agent_trace(tool_use_id));
        let close = div()
            .id("trace-close")
            .size(px(28.))
            .rounded(px(8.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.bg(theme::calm().sunk))
            .child(ico("x", 14., t.text3))
            .on_click(cx.listener(|this, _: &ClickEvent, w, cx| this.close_overlay(w, cx)));
        let Some(tr) = trace else {
            return panel(560.)
                .p(px(14.))
                .child(div().flex().items_center().child(div().flex_1().text_color(t.text2).child("This agent is no longer on record.")).child(close))
                .into_any_element();
        };
        let status = if tr.running {
            format!("Working {}", clock(tr.elapsed_ms as i64))
        } else if tr.elapsed_ms > 0 {
            format!("Finished in {}", clock(tr.elapsed_ms as i64))
        } else {
            "Finished".into()
        };
        let head = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(10.))
            .pt(px(8.))
            .pb(px(10.))
            .child(ico("robot", 18., t.accent))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().text_size(px(15.)).font_weight(FontWeight::MEDIUM).child(tr.title.clone()))
                    .child(div().text_size(px(12.5)).text_color(if tr.running { t.run } else { t.text3 }).child(status)),
            )
            .child(close);

        let mut rail = div().flex().flex_col().gap(px(6.)).ml(px(18.)).pl(px(14.)).border_l_1().border_color(t.line_strong);
        let empty = tr.rows.is_empty() && tr.streaming.is_empty();
        for row in tr.rows {
            rail = rail.child(match row {
                TraceRow::Step(s) => {
                    let (mark, color) = match (&s.output, s.ok) {
                        (None, _) => ("circle-notch", t.run),
                        (Some(o), _) if o.is_error => ("warning-circle", t.del),
                        _ => ("check", t.ok),
                    };
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .min_w_0()
                        .text_size(px(13.))
                        .child(ico(mark, 13., color))
                        .child(div().flex_none().font_weight(FontWeight::MEDIUM).text_color(t.text).child(s.verb.clone()))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .font_family(theme::MONO)
                                .text_size(px(12.))
                                .text_color(t.text2)
                                .child(s.target.clone()),
                        )
                        .children(s.note.clone().map(|n| {
                            div().flex_none().text_size(px(12.)).text_color(if n == "failed" { t.del } else { t.text3 }).child(n)
                        }))
                        .into_any_element()
                }
                // The agent's own words: the answer it reports back, quieter
                // than the conversation because it is a step inside one turn.
                TraceRow::Text(text) => div()
                    .py(px(2.))
                    .font_family(theme::SERIF)
                    .text_size(px(14.))
                    .line_height(px(21.))
                    .text_color(t.text2)
                    .child(text)
                    .into_any_element(),
            });
        }
        if !tr.streaming.is_empty() {
            rail = rail.child(div().font_family(theme::SERIF).text_size(px(14.)).line_height(px(21.)).text_color(t.text3).child(tr.streaming.clone()));
        }
        if empty {
            rail = rail.child(div().text_size(px(13.)).text_color(t.text3).child(if tr.running {
                "Nothing yet: its first step will show here."
            } else {
                "Nothing it did was recorded here. A trace is kept while the session is open, not in the transcript."
            }));
        }
        panel(600.)
            .p(px(8.))
            .child(head)
            .child(div().id("trace-rows").max_h(px(520.)).overflow_y_scroll().pb(px(10.)).pr(px(8.)).child(rail))
            .into_any_element()
    }
}
