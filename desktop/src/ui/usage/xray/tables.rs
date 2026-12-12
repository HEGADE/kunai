// X-ray's tables: the summary's breakdowns and session list, and the session
// page's carried results, tools, repeated reads and subagents. One table
// shape for all of them (parts::head / parts::row); every row is in, since
// the server already bounds each list.

use super::fold::{count, session_name};
use super::ink::Ink;
use super::parts::{W, extra, glyph, head, name, num, row, share, unpriced};
use super::summary::By;
use super::trace::Focus;
use super::words::{pct, usd};
use super::{Active, XrayView};
use crate::api::xray::{SessionStat, SessionXray, ToolStat, XrayReport};
use crate::theme;
use gpui::{AnyElement, ClickEvent, Context, FontWeight, IntoElement, SharedString, div, point, prelude::*, px};

/// Subagents listed before "Show more".
const AGENTS: usize = 12;

fn money_or_unpriced(cost: f64, calls: i64, k: &Ink) -> AnyElement {
    if cost == 0. && calls > 0 { unpriced(k) } else { num(usd(cost)) }
}

pub(super) fn tools_table(items: &[ToolStat], k: &Ink) -> gpui::Div {
    let total: f64 = items.iter().map(|t| t.carried).sum();
    let mut t = div()
        .flex()
        .flex_col()
        .child(head(&[("Tool", W::Flex), ("Carried", W::Num), ("Share", W::Share), ("Calls", W::Num), ("Errors", W::Num), ("Result tokens", W::Num)], k));
    for (i, x) in items.iter().enumerate() {
        t = t.child(row(
            SharedString::from(format!("xr-tool-{i}")),
            vec![
                (name(x.name.clone(), k), W::Flex),
                (num(usd(x.carried)), W::Num),
                (share(if total > 0. { x.carried / total } else { 0. }, pct(x.carried, total), k), W::Share),
                (num(count(x.calls)), W::Num),
                (num(count(x.errors)), W::Num),
                (num(count(x.result_tokens)), W::Num),
            ],
            false,
            false,
            k,
        ));
    }
    t
}

/// The Breakdown tab: a four-way switch over project, model, tool and kind.
pub(super) fn breakdown(r: &XrayReport, by: By, seg: AnyElement, k: &Ink) -> gpui::Div {
    let caption = if by == By::Tool { "Tool results across whole sessions, ranked by carried cost" } else { "Share of the API estimate" };
    let top = extra(caption, Some(seg), k);
    if by == By::Tool {
        return div().child(top).child(tools_table(&r.by_tool, k));
    }
    let (label, rows) = match by {
        By::Project => ("Project", &r.by_project),
        By::Model => ("Model", &r.by_model),
        _ => ("Kind", &r.by_kind),
    };
    let sessions = by != By::Model;
    let mut cols = vec![(label, W::Flex), ("Cost", W::Num), ("Share", W::Share), ("Calls", W::Num)];
    if sessions {
        cols.push(("Sessions", W::Num));
    }
    let mut t = div().flex().flex_col().child(head(&cols, k));
    for (i, x) in rows.iter().enumerate() {
        // A model with no published rate has no cost and so no share; it is
        // named unpriced rather than shown as free.
        let priced = !(x.cost == 0. && x.calls > 0);
        let mut cells = vec![
            (name(x.name.clone(), k), W::Flex),
            (money_or_unpriced(x.cost, x.calls, k), W::Num),
            (if priced { share(if r.spend > 0. { x.cost / r.spend } else { 0. }, pct(x.cost, r.spend), k) } else { div().into_any_element() }, W::Share),
            (num(count(x.calls)), W::Num),
        ];
        if sessions {
            cells.push((num(count(x.sessions)), W::Num));
        }
        t = t.child(row(SharedString::from(format!("xr-roll-{i}")), cells, false, false, k));
    }
    div().child(top).child(t)
}

/// The Top sessions tab: costs over the period, activity over each session's
/// life. Each row opens the session.
pub(super) fn top_sessions(sessions: &[(usize, SessionStat)], k: &Ink, cx: &mut Context<XrayView>) -> gpui::Div {
    let mut t = div().flex().flex_col().child(head(
        &[
            ("Session", W::Flex),
            ("Calls", W::Num),
            ("Peak tokens", W::Num),
            ("Compactions", W::Num),
            ("Subagents", W::Num),
            ("API estimate", W::Num),
            ("", W::Chev),
        ],
        k,
    ));
    for (i, (src, s)) in sessions.iter().enumerate() {
        let title = session_name(&s.title, &s.id);
        let sub = [s.project.as_str(), s.model.as_str()].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" \u{b7} ");
        let cell = div()
            .flex()
            .flex_col()
            .child(div().font_family(theme::SANS).text_size(px(13.5)).line_height(px(22.)).font_weight(FontWeight::MEDIUM).child(title.clone()))
            .child(div().text_size(px(12.)).line_height(px(18.)).text_color(k.a.muted).child(sub))
            .into_any_element();
        let (src, id) = (*src, s.id.clone());
        let focus = k.focus;
        t = t.child(
            row(
                SharedString::from(format!("xr-ses-{i}")),
                vec![
                    (cell, W::Flex),
                    (num(count(s.calls)), W::Num),
                    (num(count(s.max_context)), W::Num),
                    (num(count(s.compactions)), W::Num),
                    (num(count(s.subagents)), W::Num),
                    (money_or_unpriced(s.cost, s.calls, k), W::Num),
                    (glyph("x-right", 14., k.a.muted).into_any_element(), W::Chev),
                ],
                true,
                false,
                k,
            )
            .cursor_pointer()
            .hover(move |s| s.bg(focus))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.open_session(src, id.clone(), title.clone(), None, false, cx))),
        );
    }
    div().child(extra("Costs cover the selected period. Activity counts cover each whole session.", None, k)).child(t)
}

impl XrayView {
    /// The session page's tables, by tab (1 to 4; 0 is the findings list).
    pub(super) fn session_table(&self, s: &SessionXray, tab: usize, k: &Ink, cx: &mut Context<Self>) -> gpui::Div {
        match tab {
            1 => self.carried(s, k, cx),
            2 => div().child(extra("Tools ranked by the cost of rereading their results", None, k)).child(tools_table(&s.tools, k)),
            3 => {
                let mut t = div()
                    .flex()
                    .flex_col()
                    .child(head(&[("File", W::Flex), ("Repeat cost", W::Num), ("Reads", W::Num), ("Repeats", W::Num), ("Tokens", W::Num)], k));
                for (i, x) in s.files.iter().enumerate() {
                    t = t.child(row(
                        SharedString::from(format!("xr-file-{i}")),
                        vec![
                            (name(x.path.clone(), k), W::Flex),
                            (num(usd(x.repeat_cost)), W::Num),
                            (num(count(x.reads)), W::Num),
                            (num(count(x.repeats)), W::Num),
                            (num(count(x.tokens)), W::Num),
                        ],
                        false,
                        false,
                        k,
                    ));
                }
                div().child(extra("Files read more than once. Repeat cost counts rereads of unchanged files.", None, k)).child(t)
            }
            _ => self.agents(s, k, cx),
        }
    }

    fn carried(&self, s: &SessionXray, k: &Ink, cx: &mut Context<Self>) -> gpui::Div {
        let marked = self.drill.as_ref().and_then(|d| d.result);
        let mut t =
            div().flex().flex_col().child(head(&[("Result", W::Flex), ("Carried", W::Num), ("Tokens", W::Num), ("Rereads", W::Num), ("Call", W::Num)], k));
        for (i, x) in s.carried_items.iter().enumerate() {
            let label = if x.target.is_empty() { x.tool.clone() } else { format!("{} {}", x.tool, x.target) };
            let focus = k.focus;
            t = t.child(
                row(
                    SharedString::from(format!("xr-carried-{i}")),
                    vec![
                        (name(label, k), W::Flex),
                        (num(usd(x.carried)), W::Num),
                        (num(count(x.tokens)), W::Num),
                        (num(count(x.later_calls)), W::Num),
                        (num(count(x.call + 1)), W::Num),
                    ],
                    false,
                    marked == Some(i),
                    k,
                )
                .cursor_pointer()
                .hover(move |s| s.bg(focus))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if let Some(d) = this.drill.as_mut()
                        && let super::DrillState::Ready(s) = &d.state
                        && let Some(item) = s.carried_items.get(i).cloned()
                    {
                        d.result = Some(i);
                        d.focus = Focus::Result(item);
                        this.session_scroll.set_offset(point(px(0.), px(0.)));
                        cx.notify();
                    }
                })),
            );
        }
        div().child(extra("Results that stayed in context. Select a row to see when it was read and carried.", None, k)).child(t)
    }

    fn agents(&self, s: &SessionXray, k: &Ink, cx: &mut Context<Self>) -> gpui::Div {
        let all = self.drill.as_ref().is_some_and(|d| d.all_agents);
        let total: f64 = s.agents.iter().map(|a| a.cost).sum();
        let mut t =
            div().flex().flex_col().child(head(&[("Subagent", W::Flex), ("Cost", W::Num), ("Calls", W::Num), ("Peak tokens", W::Num), ("Carried", W::Num)], k));
        for (i, a) in s.agents.iter().take(if all { usize::MAX } else { AGENTS }).enumerate() {
            let who = div()
                .flex()
                .flex_wrap()
                .gap_x(px(6.))
                .child(div().font_family(theme::SANS).text_size(px(13.)).child(if a.kind.is_empty() { "agent".to_string() } else { a.kind.clone() }))
                .child(div().text_size(px(12.)).text_color(k.a.muted).child(a.id.clone()))
                .into_any_element();
            // An agent with no rate is unpriced, and so is what it carried.
            let carried = if a.cost == 0. && a.calls > 0 { unpriced(k) } else { num(usd(a.carried)) };
            t = t.child(row(
                SharedString::from(format!("xr-agent-{i}")),
                vec![
                    (who, W::Flex),
                    (money_or_unpriced(a.cost, a.calls, k), W::Num),
                    (num(count(a.calls)), W::Num),
                    (num(count(a.max_context)), W::Num),
                    (carried, W::Num),
                ],
                false,
                false,
                k,
            ));
        }
        let more = (s.agents.len() > AGENTS).then(|| {
            let label = if all { "Show fewer".to_string() } else { format!("Show {} more", s.agents.len() - AGENTS) };
            div()
                .id("xr-agents-more")
                .mt(px(9.))
                .h(px(38.))
                .px(px(10.))
                .rounded(px(7.))
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(k.a.soft)
                .cursor_pointer()
                .hover(|s| s.bg(theme::astra().hover))
                .child(label)
                .child(glyph(if all { "x-up" } else { "x-down" }, 14., k.a.muted))
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    if let Some(d) = this.drill.as_mut() {
                        d.all_agents = !d.all_agents;
                        cx.notify();
                    }
                }))
        });
        let right = div().font_family(theme::MONO).text_size(px(13.)).child(format!("{} total", usd(total))).into_any_element();
        div().child(extra("Subagents ranked by API cost", Some(right), k)).child(t).children(more)
    }
}

/// Which session tab a finding belongs beside, for the trace's focus on a
/// tab switch: the carried row, the open finding, or the fan-out.
pub(super) fn focus_for_tab(s: &SessionXray, tab: usize, active: Option<Active>, result: Option<usize>, origin: Option<&crate::api::xray::Finding>) -> Focus {
    match tab {
        0 => match active {
            Some(Active::Session(i)) => s.findings.get(i).map(|f| Focus::Finding(Box::new(f.clone()))).unwrap_or(Focus::None),
            Some(Active::Period) => origin.map(|f| Focus::Finding(Box::new(f.clone()))).unwrap_or(Focus::None),
            None => Focus::None,
        },
        1 => result.and_then(|i| s.carried_items.get(i)).map(|r| Focus::Result(r.clone())).unwrap_or(Focus::None),
        4 => s.findings.iter().find(|f| f.kind == "fanout").map(|f| Focus::Finding(Box::new(f.clone()))).unwrap_or(Focus::None),
        _ => Focus::None,
    }
}
