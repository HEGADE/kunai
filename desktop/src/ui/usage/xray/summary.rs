// The X-ray summary: the period's spend and what it was made of, the waste
// ranked by dollars with a fix for each, the rollups, and the sessions that
// cost the most. A finding about one session, and every top session, opens
// that session's drill-down.

use super::fold::{self, count, kind_label, plural, priced, session_name};
use super::{Source, XrayView, column, waiting};
use crate::api::xray::{Finding, SessionStat, XrayReport};
use crate::theme::{self, Theme};
use crate::ui::usage::report::{compact, money, percent};
use crate::ui::usage::{card, card_head, ico, seg_toggle, tile};
use gpui::{ClickEvent, Context, FontWeight, IntoElement, Rgba, SharedString, div, prelude::*, px};

/// Which rollup the breakdown card shows.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum By {
    #[default]
    Project,
    Model,
    Tool,
    Kind,
}

/// The caption the Usage report puts under its headline, word for word: the
/// number is not a bill, and saying so is part of the number.
pub(super) const NOT_A_BILL: &str =
    "What these tokens would have cost at API rates. Not what you were billed \u{2014} this work ran on subscriptions.";

impl XrayView {
    pub(super) fn summary_body(&mut self, t: &Theme, cx: &mut Context<Self>) -> gpui::Div {
        let answered: Vec<(usize, &XrayReport)> =
            self.sources.iter().enumerate().filter_map(|(i, s)| s.report.as_ref().map(|r| (i, r))).collect();
        let fleet = fold::merge(&answered);
        let mut body = column();

        let error = (!self.loading && !self.sources.is_empty() && answered.is_empty())
            .then(|| self.sources[0].error.clone())
            .map(|e| if e.is_empty() { "could not read X-ray".into() } else { e });
        if let Some(e) = error {
            return body.child(div().my(px(24.)).text_size(px(13.)).text_color(t.del).child(e));
        }
        if answered.is_empty() {
            return body.child(waiting("xray-loading", "Reading transcripts\u{2026}".into(), t));
        }
        let r = &fleet.total;
        if r.scanning {
            let text = if fleet.findings.is_empty() {
                "The first scan is still reading transcripts. Findings appear when it finishes."
            } else {
                "Still reading transcripts \u{2014} these numbers are still growing."
            };
            body = body.child(div().mb(px(4.)).child(waiting("xray-scanning", text.into(), t)));
            if fleet.findings.is_empty() && r.spend == 0. {
                return body;
            }
        }
        let missing: Vec<&str> =
            self.sources.iter().filter(|s| s.report.is_none()).map(|s| s.target.label.as_str()).collect();
        if !missing.is_empty() {
            let who = if missing.len() == 1 { "it" } else { "they" };
            body = body.child(
                div()
                    .mb(px(16.))
                    .px(px(12.))
                    .py(px(9.))
                    .rounded(px(10.))
                    .border_1()
                    .border_l_2()
                    .border_color(t.ask)
                    .bg(t.box_bg)
                    .text_size(px(12.5))
                    .line_height(px(19.))
                    .text_color(t.text2)
                    .child(format!(
                        "{} did not answer, so nothing {who} ran is counted below. These totals are a floor.",
                        missing.join(", ")
                    )),
            );
        }
        if r.calls == 0 && r.spend == 0. {
            return body.child(
                div()
                    .mt(px(50.))
                    .mx_auto()
                    .max_w(px(420.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.))
                    .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).child("Nothing recorded yet"))
                    .child(div().text_size(px(13.)).line_height(px(21.)).text_color(t.text2).text_center().child(format!(
                        "No agent work in the last {} days. X-ray reads the same transcripts as the report, so it fills in on its own as soon as a session runs.",
                        self.period
                    ))),
            );
        }
        let where_ = where_label(&self.sources);
        body.child(self.band(r, t))
            .child(split_card(r, t))
            .child(self.findings_card(&fleet.findings, &fleet.sessions, t, cx))
            .child(self.rollup_card(r, t, cx))
            .child(self.sessions_card(&fleet.sessions, t, cx))
            .child(foot(r, &where_, t))
    }

    fn band(&self, r: &XrayReport, t: &Theme) -> impl IntoElement {
        let hero = card(t)
            .mb(px(0.))
            .flex_1()
            .min_w_0()
            .child(div().font_family(theme::MONO).text_size(px(10.5)).text_color(t.text3).child("WHERE YOUR TOKENS WENT"))
            .child(div().mt(px(8.)).font_family(theme::MONO).text_size(px(42.)).line_height(px(46.)).child(money(r.spend)))
            .child(div().mt(px(9.)).font_family(theme::MONO).text_size(px(12.5)).text_color(t.text3).child(format!(
                "{} session{} \u{b7} {} calls \u{b7} last {} days",
                count(r.sessions),
                if r.sessions == 1 { "" } else { "s" },
                count(r.calls),
                self.period
            )))
            .child(div().flex_1().min_h(px(12.)))
            .child(div().mt(px(14.)).max_w(px(400.)).text_size(px(12.5)).line_height(px(19.)).text_color(t.text2).child(NOT_A_BILL));
        let carried_share = if r.read > 0. { percent(r.carried / r.read) } else { "0%".into() };
        let sub_share = if r.spend > 0. { percent(r.subagents / r.spend) } else { "0%".into() };
        let tiles = div()
            .w(px(330.))
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(tile("Carried tool results", money(r.carried), format!("{carried_share} of cache reads re-read old results"), t))
            .child(tile("Subagents", money(r.subagents), format!("{sub_share} of the spend"), t));
        div().flex().gap(px(14.)).mb(px(14.)).child(hero).child(tiles)
    }

    fn findings_card(
        &self,
        findings: &[(usize, Finding)],
        sessions: &[(usize, SessionStat)],
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let spend = self.sources.iter().filter_map(|s| s.report.as_ref()).map(|r| r.spend).sum::<f64>();
        let mut c = card(t).child(card_head("What to fix", Some("ranked by what it cost"), t));
        if findings.is_empty() {
            return c.child(
                div()
                    .text_size(px(12.5))
                    .text_color(t.text2)
                    .child("Nothing stood out in this period: no repeated reads, oversized results or runaway contexts worth a change."),
            );
        }
        for (i, (src, f)) in findings.iter().enumerate() {
            // The drill-down is titled with the session's name, not the
            // finding's, while its own answer loads.
            let name = sessions
                .iter()
                .find(|(s, x)| s == src && x.id == f.session)
                .map(|(_, x)| session_name(&x.title, &x.id))
                .unwrap_or_else(|| session_name("", &f.session));
            let open = (!f.session.is_empty()).then(|| (*src, f.session.clone(), name));
            let share = if spend > 0. { Some(f.dollars / spend) } else { None };
            c = c.child(finding_row(SharedString::from(format!("xf-{i}")), f, share, i == 0, open.is_some(), t).when_some(
                open,
                |row, (src, id, title)| {
                    row.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.open_session(src, id.clone(), title.clone(), false, cx)
                    }))
                },
            ));
        }
        c
    }

    fn rollup_card(&self, r: &XrayReport, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let by = self.by;
        let toggle = seg_toggle(
            "xray-by",
            &[("Project", by == By::Project), ("Model", by == By::Model), ("Tool", by == By::Tool), ("Kind", by == By::Kind)],
            cx.listener(|this, i: &usize, _, cx| {
                this.by = match i {
                    0 => By::Project,
                    1 => By::Model,
                    2 => By::Tool,
                    _ => By::Kind,
                };
                cx.notify();
            }),
            t,
        );
        let mut table = div().flex().flex_col();
        match by {
            By::Tool => {
                // A tool's cost is what its results cost by staying in
                // context: re-read on every later call until a compaction.
                let total: f64 = r.by_tool.iter().map(|x| x.carried).sum();
                table = table.child(row(div().child("TOOL"), "CARRIED", Some((0., "SHARE".into())), &["CALLS", "ERRORS"], true, t));
                for x in &r.by_tool {
                    let f = if total > 0. { x.carried / total } else { 0. };
                    table = table.child(row(
                        name_cell(&x.name),
                        &money(x.carried),
                        Some((f, percent(f))),
                        &[&count(x.calls), &if x.errors > 0 { count(x.errors) } else { "\u{2014}".into() }],
                        false,
                        t,
                    ));
                }
            }
            _ => {
                let (head, rows) = match by {
                    By::Project => ("PROJECT", &r.by_project),
                    By::Model => ("MODEL", &r.by_model),
                    _ => ("KIND", &r.by_kind),
                };
                let sessions = by != By::Model;
                let cols: &[&str] = if sessions { &["CALLS", "SESSIONS"] } else { &["CALLS"] };
                table = table.child(row(div().child(head), "COST", Some((0., "SHARE".into())), cols, true, t));
                for x in rows.iter() {
                    let f = if r.spend > 0. { x.cost / r.spend } else { 0. };
                    // Work on a model with no published rate is "not priced",
                    // never $0, which would read as free.
                    let unpriced = x.cost == 0. && x.calls > 0;
                    let cost = priced(x.cost, x.calls);
                    let pct = if unpriced { "\u{2014}".to_string() } else { percent(f) };
                    let calls = count(x.calls);
                    let ses = count(x.sessions);
                    let cells: Vec<&str> = if sessions { vec![&calls, &ses] } else { vec![&calls] };
                    table = table.child(row(name_cell(&x.name), &cost, Some((f, pct)), &cells, false, t));
                }
            }
        }
        let hint = match by {
            By::Tool => "what each tool's results cost by being re-read later",
            By::Kind => "ordinary sessions, loops, reviews",
            _ => "",
        };
        card(t)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .mb(px(12.))
                    .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(t.text2).child("Breakdown"))
                    .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(11.5)).text_color(t.text3).child(hint))
                    .child(toggle),
            )
            .child(table)
    }

    fn sessions_card(&self, sessions: &[(usize, SessionStat)], t: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let mut c = card(t).child(card_head("Top sessions", Some("the whole session, opened to see each call"), t));
        for (i, (src, s)) in sessions.iter().take(12).enumerate() {
            let name = session_name(&s.title, &s.id);
            let mut meta = vec![s.project.clone(), s.model.clone(), plural(s.calls, "call")];
            meta.retain(|m| !m.is_empty());
            if s.max_context > 0 {
                meta.push(format!("peak {}", compact(s.max_context as f64)));
            }
            if s.compactions > 0 {
                meta.push(format!("{} compaction{}", s.compactions, if s.compactions == 1 { "" } else { "s" }));
            }
            if s.subagents > 0 {
                meta.push(format!("{} subagent{}", s.subagents, if s.subagents == 1 { "" } else { "s" }));
            }
            let (src, id, title) = (*src, s.id.clone(), name.clone());
            c = c.child(
                div()
                    .id(SharedString::from(format!("xs-{i}")))
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .mx(px(-8.))
                    .px(px(8.))
                    .py(px(9.))
                    .rounded(px(8.))
                    .when(i > 0, |d| d.border_t_1().border_color(t.line))
                    .cursor_pointer()
                    .hover(|d| d.bg(theme::calm().sunk))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(div().text_size(px(13.)).font_weight(FontWeight::MEDIUM).overflow_hidden().whitespace_nowrap().text_ellipsis().child(name))
                            .child(
                                div()
                                    .font_family(theme::MONO)
                                    .text_size(px(11.))
                                    .text_color(t.text3)
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(meta.join(" \u{b7} ")),
                            ),
                    )
                    .child(div().w(px(96.)).flex_none().flex().justify_end().font_family(theme::MONO).text_size(px(14.)).child(priced(s.cost, s.calls)))
                    .child(ico("caret-right", 13., t.text3))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.open_session(src, id.clone(), title.clone(), false, cx))),
            );
        }
        if sessions.is_empty() {
            c = c.child(div().text_size(px(12.5)).text_color(t.text2).child("No sessions in this period."));
        }
        c
    }
}

/// "this machine", the one machine's name, or "3 machines".
fn where_label(sources: &[Source]) -> String {
    match sources.len() {
        0 | 1 => sources.first().map(|s| s.target.label.clone()).unwrap_or_else(|| "this machine".into()),
        n => format!("{n} machines"),
    }
}

/// What the spend was made of: one bar in four greys (no hue: these are
/// kunai's own numbers, not somebody else's product), every part named
/// and repeated as text.
fn split_card(r: &XrayReport, t: &Theme) -> impl IntoElement {
    let parts: [(&str, f64, Rgba, &str); 4] = [
        ("Fresh input", r.fresh, t.line_strong, "new text"),
        ("Cache writes", r.write, t.text3, "stored to re-read"),
        ("Cache reads", r.read, t.text2, "re-read each call"),
        ("Output", r.output, t.text, "written"),
    ];
    let total = parts.iter().map(|p| p.1).sum::<f64>();
    let mut bar = div().flex().gap(px(2.)).h(px(9.)).mb(px(15.));
    let mut legend = div().flex().gap(px(18.));
    for (label, v, color, what) in parts {
        let share = if total > 0. { v / total } else { 0. };
        if share > 0. {
            bar = bar.child(div().h_full().rounded(px(5.)).bg(color).flex_basis(gpui::relative(share.max(0.012) as f32)));
        }
        legend = legend.child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .text_size(px(12.5))
                        .text_color(t.text2)
                        .child(div().size(px(9.)).flex_none().rounded(px(3.)).bg(color))
                        .child(label),
                )
                .child(div().font_family(theme::MONO).text_size(px(18.)).child(money(v)))
                .child(div().font_family(theme::MONO).text_size(px(11.)).text_color(t.text3).child(format!("{} \u{b7} {what}", percent(share)))),
        );
    }
    let carried = if r.read > 0. {
        format!(
            "Of the cache reads, {} ({}) was re-reading earlier tool results that stayed in context.",
            money(r.carried),
            percent(r.carried / r.read)
        )
    } else {
        String::new()
    };
    card(t)
        .child(card_head("What the spend was made of", Some("share of dollars"), t))
        .child(bar)
        .child(legend)
        .when(!carried.is_empty(), |c| c.child(div().mt(px(12.)).text_size(px(12.)).line_height(px(18.)).text_color(t.text3).child(carried)))
}

/// One finding: the dollars, then the claim, the evidence and the fix, each
/// on its own line so the eye can run down any one of them.
pub(super) fn finding_row(id: SharedString, f: &Finding, share: Option<f64>, first: bool, link: bool, t: &Theme) -> gpui::Stateful<gpui::Div> {
    let left = div()
        .w(px(104.))
        .flex_none()
        .flex()
        .flex_col()
        .gap(px(3.))
        .child(div().font_family(theme::MONO).text_size(px(16.)).child(money(f.dollars)))
        .children(share.map(|s| {
            div().font_family(theme::MONO).text_size(px(10.5)).text_color(t.text3).child(format!("{} of spend", percent(s)))
        }))
        .child(div().font_family(theme::MONO).text_size(px(10.5)).text_color(t.text3).child(kind_label(&f.kind)));
    let label = |s: &str| div().w(px(30.)).flex_none().font_family(theme::MONO).text_size(px(10.)).pt(px(2.)).text_color(t.text3).child(s.to_string());
    let line = |tag: &str, text: &str, color: Rgba| {
        div()
            .flex()
            .gap(px(6.))
            .child(label(tag))
            .child(div().flex_1().min_w_0().text_size(px(12.5)).line_height(px(19.)).text_color(color).child(text.to_string()))
    };
    let right = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(5.))
        .child(div().text_size(px(13.5)).font_weight(FontWeight::SEMIBOLD).line_height(px(19.)).child(f.title.clone()))
        .when(!f.evidence.is_empty(), |d| d.child(line("SEEN", &f.evidence, t.text2)))
        .when(!f.fix.is_empty(), |d| d.child(line("FIX", &f.fix, t.text)));
    div()
        .id(id)
        .flex()
        .gap(px(14.))
        .mx(px(-8.))
        .px(px(8.))
        .py(px(12.))
        .rounded(px(8.))
        .when(!first, |d| d.border_t_1().border_color(t.line))
        .when(link, |d| d.cursor_pointer().hover(|d| d.bg(theme::calm().sunk)))
        .child(left)
        .child(right)
        .when(link, |d| d.child(div().pt(px(2.)).child(ico("caret-right", 13., t.text3))))
}

pub(super) fn name_cell(name: &str) -> gpui::Div {
    div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(name.to_string())
}

/// A table row in the Usage report's shape: a name, a money column, an
/// optional share bar with its percent, then plain number columns.
pub(super) fn row(name: gpui::Div, money: &str, share: Option<(f64, String)>, cols: &[&str], head: bool, t: &Theme) -> impl IntoElement {
    let text = if head { t.text3 } else { t.text };
    let mut r = div()
        .flex()
        .items_center()
        .gap(px(14.))
        .py(px(if head { 0. } else { 7. }))
        .pb(px(8.))
        .when(!head, |d| d.border_t_1().border_color(theme::calm().line))
        .font_family(if head { theme::MONO } else { theme::SANS })
        .text_size(px(if head { 10.5 } else { 12.5 }))
        .text_color(text)
        .child(name.flex_1().min_w_0().when(!head, |d| d.font_family(theme::MONO)))
        .child(div().w(px(100.)).flex_none().flex().justify_end().font_family(theme::MONO).child(money.to_string()));
    if let Some((f, pct)) = share {
        let mut el = div().w(px(150.)).flex_none().flex().items_center().gap(px(8.)).font_family(theme::MONO).text_color(if head { t.text3 } else { t.text2 });
        if !head {
            el = el.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h(px(5.))
                    .rounded(px(3.))
                    .bg(t.sunk)
                    .overflow_hidden()
                    .child(div().h_full().w(gpui::relative(f.clamp(0., 1.) as f32)).bg(t.text3)),
            );
        }
        r = r.child(el.child(div().w(px(52.)).flex_none().flex().justify_end().child(pct)));
    }
    for c in cols {
        r = r.child(div().w(px(76.)).flex_none().flex().justify_end().font_family(theme::MONO).text_color(t.text3).child(c.to_string()));
    }
    r
}

fn foot(r: &XrayReport, where_: &str, t: &Theme) -> impl IntoElement {
    let mut text = format!("Read from {} session{} on {where_}.", count(r.sessions), if r.sessions == 1 { "" } else { "s" });
    if r.unpriced > 0 {
        text.push_str(&format!(
            " {} call{} ran on a model with no published rate: counted, not costed.",
            count(r.unpriced),
            if r.unpriced == 1 { "" } else { "s" }
        ));
    }
    div().mt(px(4.)).px(px(2.)).text_size(px(12.)).line_height(px(18.)).text_color(t.text3).child(text)
}
