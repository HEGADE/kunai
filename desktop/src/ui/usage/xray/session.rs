// One session taken apart: its head numbers, its context call by call, and
// what it carried, ran, re-read and handed to subagents. The answer covers
// the WHOLE session, not the summary's period, because a session's waste is
// a property of how it ran from the start.

use super::fold::{self, count, plural, priced, session_name};
use super::summary::{NOT_A_BILL, finding_row, name_cell, row};
use super::{DrillState, XrayView, column, waiting};
use crate::api::xray::{Point, SessionXray};
use crate::theme::{self, Theme};
use crate::ui::usage::report::{Metric, compact, money, nice_max, tick};
use crate::ui::usage::{card, card_head, ico};
use gpui::{ClickEvent, Context, FontWeight, IntoElement, SharedString, deferred, div, prelude::*, px};

/// The timeline's height and the ruler's gutter, the Usage chart's.
const PLOT_H: f32 = 168.;
const GUTTER: f32 = 50.;
/// Columns the timeline folds into: more than this and a column is narrower
/// than a pixel and a half at the screen's width.
const COLUMNS: usize = 240;
/// Rows a table shows before it says how many it left out.
const ROWS: usize = 12;

fn when_of(ms: i64, fmt: &str) -> String {
    jiff::Timestamp::from_millisecond(ms)
        .map(|ts| ts.to_zoned(jiff::tz::TimeZone::system()).strftime(fmt).to_string())
        .unwrap_or_default()
}

impl XrayView {
    pub(super) fn session_body(&mut self, t: &Theme, cx: &mut Context<Self>) -> gpui::Div {
        let mut body = column().child(
            div().flex().mb(px(14.)).child(
                div()
                    .id("xray-back")
                    .h(px(28.))
                    .pl(px(6.))
                    .pr(px(10.))
                    .rounded(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .text_size(px(12.5))
                    .text_color(t.text2)
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::calm().sunk).text_color(theme::calm().text))
                    .child(ico("caret-left", 13., t.text3))
                    .child("All findings")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.close_session(cx))),
            ),
        );
        let Some(d) = self.drill.as_ref() else { return body };
        match &d.state {
            DrillState::Loading => {
                body = body.child(title_block(&d.title, String::new(), t)).child(waiting(
                    "xray-session-loading",
                    "Reading this session\u{2019}s transcript\u{2026} a long one takes several seconds.".into(),
                    t,
                ));
            }
            DrillState::Failed(e) => {
                let (source, id, title) = (d.source, d.id.clone(), d.title.clone());
                body = body
                    .child(title_block(&d.title, String::new(), t))
                    .child(div().mt(px(14.)).text_size(px(13.)).line_height(px(20.)).text_color(t.del).child(e.clone()))
                    .child(
                        div().flex().mt(px(12.)).child(
                            div()
                                .id("xray-session-retry")
                                .h(px(30.))
                                .px(px(12.))
                                .rounded(px(9.))
                                .border_1()
                                .border_color(t.line)
                                .bg(t.box_bg)
                                .flex()
                                .items_center()
                                .text_size(px(12.5))
                                .cursor_pointer()
                                .hover(|s| s.bg(theme::calm().sunk))
                                .child("Try again")
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.open_session(source, id.clone(), title.clone(), true, cx)
                                })),
                        ),
                    );
            }
            DrillState::Ready(s) => {
                let hover = d.hover;
                body = body
                    .child(head_card(s, t))
                    .child(timeline_card(s, hover, t, cx))
                    .children(findings_card(s, t))
                    .children(carried_card(s, t))
                    .children(tools_card(s, t))
                    .children(files_card(s, t))
                    .children(agents_card(s, t));
            }
        }
        body
    }
}

fn title_block(title: &str, meta: String, t: &Theme) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .mb(px(14.))
        .child(div().text_size(px(19.)).line_height(px(25.)).font_weight(FontWeight::SEMIBOLD).child(title.to_string()))
        .when(!meta.is_empty(), |d| d.child(div().font_family(theme::MONO).text_size(px(12.)).text_color(t.text3).child(meta)))
}

fn head_card(s: &SessionXray, t: &Theme) -> impl IntoElement {
    let h = &s.head;
    let mut meta: Vec<String> = [&h.project, &h.model, &h.account].into_iter().filter(|x| !x.is_empty()).cloned().collect();
    if !h.kind.is_empty() && h.kind != "normal" {
        meta.push(h.kind.clone());
    }
    if h.last > 0 {
        meta.push(format!("last call {}", when_of(h.last, "%b %-d %H:%M")));
    }
    let spent = if s.spend_all_time > 0. { s.spend_all_time } else { h.cost };
    let stats = [
        ("Spent", priced(spent, h.calls)),
        ("Calls", count(h.calls)),
        ("Turns", count(s.turns)),
        ("Peak context", compact(h.max_context as f64)),
        // The drill-down's `compactions` is the list, which shadows the
        // summary's count of the same name.
        ("Compactions", count(s.compactions.len().max(h.compactions as usize) as i64)),
        ("Subagents", count(h.subagents)),
        ("Carried", money(h.carried)),
    ];
    let mut row_el = div().flex().gap(px(10.));
    for (label, value) in stats {
        row_el = row_el.child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(div().text_size(px(11.5)).text_color(t.text3).child(label))
                .child(div().font_family(theme::MONO).text_size(px(16.)).child(value)),
        );
    }
    let sub = spent - h.cost;
    let mut caption = String::from("The whole session, every call since it began");
    if sub > 0.005 {
        caption.push_str(&format!(", {} of it in subagents", money(sub)));
    }
    caption.push_str(". ");
    caption.push_str(NOT_A_BILL);
    div()
        .child(title_block(&session_name(&h.title, &h.id), meta.join(" \u{b7} "), t))
        .child(
            card(t)
                .child(row_el)
                .child(div().mt(px(12.)).text_size(px(12.)).line_height(px(18.)).text_color(t.text3).child(caption)),
        )
}

fn timeline_card(s: &SessionXray, hover: Option<usize>, t: &Theme, cx: &mut Context<XrayView>) -> impl IntoElement {
    let points = fold::fold_points(&s.timeline, COLUMNS);
    let per = if s.timeline.is_empty() { 1 } else { (s.bucket.max(1) as usize) * s.timeline.len().div_ceil(points.len().max(1)) };
    let peak = points.iter().map(|p| p.context).max().unwrap_or(0) as f64;
    let scale = nice_max(peak);
    let (misses, compacts) = fold::marks(&points);

    let rule = |top: f32, label: String, strength: f32| {
        div()
            .absolute()
            .left(px(0.))
            .right(px(0.))
            .top(px(top))
            .flex()
            .items_center()
            .child(
                div()
                    .w(px(GUTTER - 8.))
                    .flex_none()
                    .flex()
                    .justify_end()
                    .pr(px(4.))
                    .font_family(theme::MONO)
                    .text_size(px(9.5))
                    .text_color(t.text3)
                    .child(label),
            )
            .child(div().ml(px(8.)).flex_1().min_w_0().h(px(1.)).bg(t.line).opacity(strength))
    };
    let ruler = div()
        .absolute()
        .left(px(0.))
        .top(px(0.))
        .w_full()
        .h(px(PLOT_H))
        .child(rule(0., tick(scale, Metric::Tokens), 1.))
        .child(rule(PLOT_H / 2., tick(scale / 2., Metric::Tokens), 0.6));

    let n = points.len();
    let mut cols = div().absolute().left(px(GUTTER)).right(px(0.)).top(px(0.)).h(px(PLOT_H)).flex().items_end().gap(px(1.));
    let mut strip = div().ml(px(GUTTER)).mt(px(5.)).h(px(6.)).flex().gap(px(1.));
    for (i, p) in points.iter().enumerate() {
        let dim = hover.is_some_and(|h| h != i);
        let h = if scale > 0. { ((p.context as f64 / scale) as f32 * PLOT_H).max(1.5) } else { 1.5 };
        let mut col = div()
            .id(SharedString::from(format!("xt-{i}")))
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .justify_end()
            .on_hover(cx.listener(move |this, on: &bool, _, cx| {
                if let Some(d) = this.drill.as_mut() {
                    if *on {
                        d.hover = Some(i);
                    } else if d.hover == Some(i) {
                        d.hover = None;
                    }
                    cx.notify();
                }
            }))
            .child(div().w_full().h(px(h)).rounded_t(px(1.5)).bg(t.text3).when(dim, |s| s.opacity(0.35)));
        // A compaction is a seam through the whole plot: the context falls
        // away on the far side of it.
        if p.compact {
            col = col.child(div().absolute().top(px(0.)).bottom(px(0.)).left(px(0.)).w(px(1.5)).bg(t.accent));
        }
        if hover == Some(i) {
            col = col.child(point_tip(p, i, n, t));
        }
        cols = cols.child(col);
        strip = strip.child(div().flex_1().min_w_0().h_full().rounded(px(1.)).when(p.miss, |d| d.bg(t.ask)));
    }
    let plot = div().relative().w_full().h(px(PLOT_H)).child(ruler).child(cols);

    let at = |p: Option<&Point>| p.filter(|p| p.at > 0).map(|p| when_of(p.at, "%b %-d")).unwrap_or_default();
    let axis = div()
        .mt(px(6.))
        .pl(px(GUTTER))
        .flex()
        .justify_between()
        .font_family(theme::MONO)
        .text_size(px(10.))
        .text_color(t.text3)
        .child(at(points.first()))
        .child(if n > 2 { at(points.get(n / 2)) } else { String::new() })
        .child(at(points.last()));

    let key = |swatch: gpui::Div, label: String| {
        div().flex().items_center().gap(px(6.)).text_size(px(11.5)).text_color(t.text2).child(swatch).child(label)
    };
    let legend = div()
        .mt(px(10.))
        .flex()
        .flex_wrap()
        .gap(px(16.))
        .child(key(div().w(px(10.)).h(px(8.)).rounded(px(2.)).bg(t.text3), "context sent".into()))
        .child(key(div().w(px(10.)).h(px(3.)).rounded(px(1.)).bg(t.ask), format!("cache rebuilt ({misses})")))
        .child(key(div().w(px(2.)).h(px(10.)).bg(t.accent), format!("compaction ({compacts})")));

    let hint = format!("each column is the peak of {} call{}", per, if per == 1 { "" } else { "s" });
    card(t)
        .child(card_head("Context, call by call", Some(&hint), t))
        .child(plot)
        .child(strip)
        .child(axis)
        .child(legend)
        .child(div().mt(px(8.)).text_size(px(12.)).line_height(px(18.)).text_color(t.text3).child(
            "Every call re-sends the whole context, so the height of a column is what each of its calls paid to re-read. A rebuilt cache paid to write it all again.",
        ))
}

/// The column under the pointer: which calls, how big, what it cost.
fn point_tip(p: &Point, i: usize, n: usize, t: &Theme) -> impl IntoElement {
    let calls = if p.n > 1 { format!("Calls {}\u{2013}{}", count(p.call + 1), count(p.call + p.n)) } else { format!("Call {}", count(p.call + 1)) };
    let line = |k: &str, v: String| {
        div()
            .flex()
            .gap(px(7.))
            .py(px(1.5))
            .text_size(px(12.))
            .text_color(t.text2)
            .child(div().flex_1().min_w_0().child(k.to_string()))
            .child(div().font_family(theme::MONO).child(v))
    };
    let mut tip = div()
        .absolute()
        .top(px(4.))
        .w(px(196.))
        .px(px(11.))
        .pt(px(9.))
        .pb(px(10.))
        .rounded(px(10.))
        .bg(t.box_bg)
        .border_1()
        .border_color(t.line_strong)
        .shadow_lg()
        .child(div().text_size(px(11.)).text_color(t.text3).child(if p.at > 0 {
            format!("{calls} \u{b7} {}", when_of(p.at, "%b %-d %H:%M"))
        } else {
            calls
        }))
        .child(div().font_family(theme::MONO).text_size(px(17.)).mt(px(2.)).mb(px(7.)).child(format!("{} context", compact(p.context as f64))))
        .child(line("Cost", money(p.cost)))
        .child(line("Re-reading results", money(p.carried)))
        .when(!p.tool.is_empty(), |d| d.child(line("Tool", p.tool.clone())))
        .when(p.miss, |d| d.child(div().mt(px(4.)).text_size(px(11.5)).text_color(t.ask).child("The cache was rebuilt here")))
        .when(p.compact, |d| d.child(div().mt(px(4.)).text_size(px(11.5)).text_color(t.accent).child("Compacted here")));
    tip = if i * 2 < n { tip.left(px(0.)) } else { tip.right(px(0.)) };
    deferred(tip).priority(2)
}

fn findings_card(s: &SessionXray, t: &Theme) -> Option<impl IntoElement> {
    if s.findings.is_empty() {
        return None;
    }
    let mut c = card(t).child(card_head("What to fix here", Some("ranked by what it cost"), t));
    for (i, f) in s.findings.iter().enumerate() {
        let share = if s.spend_all_time > 0. { Some(f.dollars / s.spend_all_time) } else { None };
        c = c.child(finding_row(SharedString::from(format!("xsf-{i}")), f, share, i == 0, false, t));
    }
    Some(c)
}

/// "and 13 more", under a table that stopped at ROWS.
fn more(total: usize, t: &Theme) -> Option<impl IntoElement> {
    (total > ROWS).then(|| {
        div().pt(px(8.)).border_t_1().border_color(t.line).text_size(px(12.)).text_color(t.text3).child(format!("and {} more", total - ROWS))
    })
}

fn carried_card(s: &SessionXray, t: &Theme) -> Option<impl IntoElement> {
    if s.carried_items.is_empty() {
        return None;
    }
    let mut table = div().flex().flex_col().child(row(div().child("RESULT"), "CARRIED", None, &["TOKENS", "RE-READ", "CALL"], true, t));
    for x in s.carried_items.iter().take(ROWS) {
        let name = if x.target.is_empty() { x.tool.clone() } else { format!("{} {}", x.tool, tail(&x.target, 64)) };
        table = table.child(row(
            name_cell(&name),
            &money(x.carried),
            None,
            &[&compact(x.tokens as f64), &format!("{}\u{d7}", count(x.later_calls)), &count(x.call + 1)],
            false,
            t,
        ));
    }
    Some(
        card(t)
            .child(card_head("Results that stayed in context", Some("paid for again on every later call"), t))
            .child(table)
            .children(more(s.carried_items.len(), t)),
    )
}

fn tools_card(s: &SessionXray, t: &Theme) -> Option<impl IntoElement> {
    if s.tools.is_empty() {
        return None;
    }
    let total: f64 = s.tools.iter().map(|x| x.carried).sum();
    let mut table =
        div().flex().flex_col().child(row(div().child("TOOL"), "CARRIED", Some((0., "SHARE".into())), &["CALLS", "ERRORS"], true, t));
    for x in s.tools.iter().take(ROWS) {
        let f = if total > 0. { x.carried / total } else { 0. };
        table = table.child(row(
            name_cell(&x.name),
            &money(x.carried),
            Some((f, crate::ui::usage::report::percent(f))),
            &[&count(x.calls), &if x.errors > 0 { count(x.errors) } else { "\u{2014}".into() }],
            false,
            t,
        ));
    }
    Some(card(t).child(card_head("Tools", Some("what each tool's results cost by being re-read"), t)).child(table).children(more(s.tools.len(), t)))
}

fn files_card(s: &SessionXray, t: &Theme) -> Option<impl IntoElement> {
    if s.files.is_empty() {
        return None;
    }
    let mut table = div().flex().flex_col().child(row(div().child("FILE"), "REPEATS COST", None, &["READS", "REPEATS", "TOKENS"], true, t));
    for x in s.files.iter().take(ROWS) {
        table = table.child(row(
            name_cell(&tail(&x.path, 72)),
            &money(x.repeat_cost),
            None,
            &[&count(x.reads), &count(x.repeats), &compact(x.tokens as f64)],
            false,
            t,
        ));
    }
    Some(
        card(t)
            .child(card_head("Files read more than once", Some("a second read of an unchanged file buys nothing"), t))
            .child(table)
            .children(more(s.files.len(), t)),
    )
}

fn agents_card(s: &SessionXray, t: &Theme) -> Option<impl IntoElement> {
    if s.agents.is_empty() {
        return None;
    }
    let mut table = div().flex().flex_col().child(row(div().child("SUBAGENT"), "COST", None, &["CALLS", "PEAK", "CARRIED"], true, t));
    for x in s.agents.iter().take(ROWS) {
        let id: String = x.id.trim_start_matches("agent-").chars().take(8).collect();
        let name = if x.kind.is_empty() { id } else { format!("{} \u{b7} {id}", x.kind) };
        table = table.child(row(
            name_cell(&name),
            &money(x.cost),
            None,
            &[&count(x.calls), &compact(x.max_context as f64), &money(x.carried)],
            false,
            t,
        ));
    }
    let hint = plural(s.agents.len() as i64, "agent");
    Some(card(t).child(card_head("Subagents", Some(&hint), t)).child(table).children(more(s.agents.len(), t)))
}

/// The end of a long path, which is the part that names the file.
fn tail(path: &str, max: usize) -> String {
    let n = path.chars().count();
    if n <= max {
        return path.to_string();
    }
    let rest: String = path.chars().skip(n - (max - 1)).collect();
    format!("\u{2026}{rest}")
}
