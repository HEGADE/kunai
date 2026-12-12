// One session taken apart: who it is, its figures, its context call by call
// at full size with the tracks aligned under it, and what it carried, ran,
// re-read and handed to subagents. The answer covers the WHOLE session, not
// the summary's period, because a session's waste is a property of how it ran
// from the start; where a finding's period figure differs, both are shown.

use super::fold::{self, count, session_name};
use super::ink::Ink;
use super::parts::{glyph, mono, note, sep, sheet, tabs, tile, tint};
use super::summary::NOT_A_BILL;
use super::trace::{self, Focus, Plot};
use super::words::{self, date, pct, short, usd};
use super::{Active, Drill, DrillState, XrayView, waiting};
use crate::api::xray::{Finding, SessionXray};
use crate::theme;
use gpui::{ClickEvent, Context, FontWeight, IntoElement, KeyDownEvent, SharedString, div, point, prelude::*, px, relative};
use std::rc::Rc;

impl XrayView {
    pub(super) fn session_body(&mut self, k: &Ink, cx: &mut Context<Self>) -> gpui::Div {
        let Some(d) = self.drill.as_ref() else {
            return div();
        };
        let span = match &d.state {
            DrillState::Ready(s) => {
                let first = s.timeline.first().map(|b| b.at).unwrap_or(0);
                if first > 0 && s.head.last > 0 {
                    format!("Whole session \u{b7} {} to {}", date(first, false), date(s.head.last, false))
                } else {
                    "Whole session".into()
                }
            }
            _ => String::new(),
        };
        let soft = k.a.soft;
        let blue = k.a.blue;
        let crumb = div()
            .pt(px(19.))
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .id("xray-back")
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(soft)
                    .cursor_pointer()
                    .hover(move |s| s.text_color(blue))
                    .child(glyph("x-back", 15., soft))
                    .child("X-ray summary")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.close_session(cx))),
            )
            .child(div().text_size(px(13.)).text_color(k.a.muted).child(span));
        let body = div().flex().flex_col().child(crumb);
        match &d.state {
            DrillState::Loading => body.child(title(&d.title, k)).child(waiting(
                "xray-session-loading",
                "Reading this session\u{2019}s transcript\u{2026} a long one takes several seconds.".into(),
                k,
            )),
            DrillState::Failed(e) => {
                let (source, id, name, origin) = (d.source, d.id.clone(), d.title.clone(), d.origin.clone());
                let hover = k.a.hover;
                body.child(title(&d.title, k)).child(div().mt(px(14.)).text_size(px(13.)).line_height(px(20.)).text_color(k.a.danger).child(e.clone())).child(
                    div().flex().mt(px(12.)).child(
                        div()
                            .id("xray-session-retry")
                            .h(px(32.))
                            .px(px(12.))
                            .rounded(px(9.))
                            .border_1()
                            .border_color(k.a.edge)
                            .bg(k.a.surface)
                            .flex()
                            .items_center()
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover))
                            .child("Try again")
                            .on_click(
                                cx.listener(move |this, _: &ClickEvent, _, cx| this.open_session(source, id.clone(), name.clone(), origin.clone(), true, cx)),
                            ),
                    ),
                )
            }
            DrillState::Ready(s) => {
                let s = s.clone();
                let periods = self.period_figures(d.source);
                body.child(title(&session_name(&s.head.title, &s.head.id), k))
                    .child(meta(&s, k))
                    .child(stats(&s, k))
                    .child(self.trace_sheet(&s, d, k, cx))
                    .child(self.detail_tabs(&s, d, &periods, k, cx))
                    .child(note(
                        {
                            let sub = s.spend_all_time - s.head.cost;
                            let mut t = String::new();
                            if sub > 0.005 {
                                t.push_str(&format!("Includes {} in subagents. ", usd(sub)));
                            }
                            t.push_str("Each cache rebuild writes context again.");
                            t
                        },
                        k,
                    ))
            }
        }
    }

    /// The summary's findings for the machine a session lives on, for their
    /// period figures.
    fn period_figures(&self, source: usize) -> Vec<Finding> {
        self.sources.get(source).and_then(|s| s.report.as_ref()).map(|r| r.findings.clone()).unwrap_or_default()
    }

    fn trace_sheet(&self, s: &Rc<SessionXray>, d: &Drill, k: &Ink, cx: &mut Context<Self>) -> impl IntoElement {
        let misses = if s.misses > 0 {
            s.misses
        } else {
            s.findings.iter().find(|f| f.kind == "cache_miss").and_then(|f| f.facts.as_ref()).map(|x| x.n).unwrap_or_else(|| fold::marks(&s.timeline).0 as i64)
        };
        let key = |swatch: gpui::Div, label: String| div().flex().items_center().gap(px(6.)).child(swatch).child(label);
        let legend = div()
            .flex()
            .items_center()
            .gap(px(19.))
            .text_size(px(12.5))
            .text_color(k.a.soft)
            .child(key(div().size(px(9.)).rounded(px(2.5)).bg(k.plot), "Peak context".into()))
            .child(key(div().child(glyph("x-tri", 8., k.bold)), format!("Compaction \u{b7} {}", count(s.compactions.len() as i64))))
            .child(key(div().w(px(2.)).h(px(11.)).bg(k.miss), format!("Cache rebuild \u{b7} {}", count(misses))))
            .child(key(div().size(px(9.)).rounded(px(2.5)).bg(k.meas), "Carried cost".into()));

        let entity = cx.entity().downgrade();
        let on_probe: trace::OnProbe = Rc::new(move |at, _, cx| {
            let _ = entity.update(cx, |this, cx| {
                if let Some(d) = this.drill.as_mut() {
                    d.probe = at;
                    cx.notify();
                }
            });
        });
        let plot = Plot { s: s.clone(), focus: d.focus.clone(), probe: d.probe, k: *k };
        let len = s.timeline.len();
        let graph = div()
            .id("xr-trace")
            .mt(px(4.))
            .relative()
            .w_full()
            .h(px(260.))
            .track_focus(&self.trace_focus)
            .cursor_crosshair()
            .child(trace::full(plot, on_probe).size_full())
            .children(d.probe.and_then(|i| readout(s, i, k)))
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, window, cx| window.focus(&this.trace_focus, cx)))
            .on_key_down(cx.listener(move |this, e: &KeyDownEvent, _, cx| {
                let Some(d) = this.drill.as_mut() else { return };
                if len == 0 {
                    return;
                }
                let at = d.probe.unwrap_or(0);
                d.probe = match e.keystroke.key.as_str() {
                    "left" => Some(at.saturating_sub(1)),
                    "right" => Some((at + 1).min(len - 1)),
                    "home" => Some(0),
                    "end" => Some(len - 1),
                    "escape" => None,
                    _ => return,
                };
                cx.stop_propagation();
                cx.notify();
            }));

        let caption = caption(s, &d.focus);
        sheet(k)
            .pt(px(18.))
            .px(px(22.))
            .pb(px(14.))
            .child(
                div()
                    .h(px(22.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_size(px(16.)).line_height(px(22.)).font_weight(FontWeight::SEMIBOLD).child("Context, call by call"))
                    .child(legend),
            )
            .child(graph)
            .child(
                div()
                    .mt(px(8.))
                    .pt(px(11.))
                    .border_t_1()
                    .border_color(k.fine)
                    .flex()
                    .justify_between()
                    .gap(px(16.))
                    .text_size(px(12.5))
                    .line_height(px(18.))
                    .text_color(k.a.soft)
                    .child(div().min_w_0().child(caption))
                    .child(div().flex_none().text_size(px(12.)).text_color(k.a.muted).child(format!(
                        "Up to {} call{} per point",
                        s.bucket.max(1),
                        if s.bucket > 1 { "s" } else { "" }
                    ))),
            )
    }

    fn detail_tabs(&self, s: &Rc<SessionXray>, d: &Drill, periods: &[Finding], k: &Ink, cx: &mut Context<Self>) -> impl IntoElement {
        let period_row = matches!(d.active, Some(Active::Period)) || (d.origin.as_ref().is_some_and(|o| !in_session(s, o)));
        let n_findings = s.findings.len() + usize::from(period_row);
        let entity = cx.entity().downgrade();
        let pick = move |i: usize, _: &mut gpui::Window, cx: &mut gpui::App| {
            let _ = entity.update(cx, |this, cx| {
                if let Some(d) = this.drill.as_mut()
                    && let DrillState::Ready(s) = &d.state
                {
                    d.tab = i;
                    d.focus = super::tables::focus_for_tab(s, i, d.active, d.result, d.origin.as_ref());
                    cx.notify();
                }
            });
        };
        let items = [
            ("Findings", Some(n_findings)),
            ("Carried results", Some(s.carried_items.len())),
            ("Tools", Some(s.tools.len())),
            ("Repeated reads", Some(s.files.len())),
            ("Subagents", Some(s.agents.len())),
        ];
        let content = if d.tab == 0 { self.findings(s, d, periods, period_row, k, cx) } else { self.session_table(s, d.tab, k, cx) };
        div().mt(px(14.)).child(tabs("xr-ses-tab", &items, d.tab, None, pick, k)).child(content)
    }

    fn findings(&self, s: &Rc<SessionXray>, d: &Drill, periods: &[Finding], period_row: bool, k: &Ink, cx: &mut Context<Self>) -> gpui::Div {
        // The open finding first, then the rest in the server's order.
        let mut order: Vec<Active> = (0..s.findings.len()).map(Active::Session).collect();
        if period_row {
            order.insert(0, Active::Period);
        }
        if let Some(a) = d.active
            && let Some(at) = order.iter().position(|x| *x == a)
        {
            let a = order.remove(at);
            order.insert(0, a);
        }
        let mut list = div().flex().flex_col();
        if s.findings.is_empty() && !period_row {
            return list.child(div().py(px(20.)).text_size(px(14.)).text_color(k.a.soft).child("Nothing in this session stood out enough to fix."));
        }
        for a in order {
            let f = match a {
                Active::Session(i) => &s.findings[i],
                Active::Period => match d.origin.as_ref() {
                    Some(o) => o,
                    None => continue,
                },
            };
            let open = d.active == Some(a);
            let period = match a {
                Active::Period => None,
                Active::Session(_) => periods
                    .iter()
                    .find(|p| p.kind == f.kind && p.call == f.call && p.target == f.target && p.session == f.session)
                    .filter(|p| (p.dollars - f.dollars).abs() > 0.005)
                    .map(|p| (p.dollars, self.period)),
            };
            let c = words::card(f, self.period);
            let right = match a {
                Active::Period => format!("Last {} days", self.period),
                Active::Session(_) => format!("{} of session", pct(f.dollars, s.spend_all_time)),
            };
            let tag = k.tag;
            let head = div()
                .id(SharedString::from(format!("xr-f-{a:?}")))
                .w_full()
                .py(px(13.))
                .flex()
                .items_center()
                .gap(px(12.))
                .cursor_pointer()
                .hover(move |s| s.text_color(tag))
                .child(tile(c.icon, tint(c.tone, k), 30., 9., 17.))
                .child(div().flex_1().min_w_0().text_size(px(14.)).line_height(px(21.)).font_weight(FontWeight::SEMIBOLD).child(words::title(&f.title)))
                .child(div().flex_none().text_size(px(13.)).text_color(k.a.muted).child(right))
                .child(mono(usd(f.dollars), 15., FontWeight::MEDIUM, k.a.ink).flex_none())
                .child(div().mx(px(6.)).child(glyph(if open { "x-up" } else { "x-down" }, 14., k.a.muted)))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.toggle_finding(a, cx)));
            let mut row = div().px(px(2.)).border_b_1().border_color(k.a.line).child(head);
            if open {
                let (seen, fix) = words::detail(f, period);
                let label =
                    |t: &str| div().w(px(54.)).flex_none().text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(k.a.muted).child(t.to_string());
                // The period figure is a number among words, so it is set
                // in the data face like every other figure.
                let figure = period.map(|(d, _)| usd(d));
                let soft = k.a.soft;
                let line = |l: &str, text: String| {
                    let runs = figure.as_deref().and_then(|fig| mono_runs(&text, fig, soft));
                    let body = match runs {
                        Some(r) => gpui::StyledText::new(text).with_runs(r).into_any_element(),
                        None => text.into_any_element(),
                    };
                    div().flex().child(label(l)).child(div().flex_1().min_w_0().child(body))
                };
                row = row.child(
                    div()
                        .mt(px(-1.))
                        .mx(px(42.))
                        .mb(px(17.))
                        .max_w(px(888.))
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .text_size(px(14.))
                        .line_height(px(22.))
                        .text_color(k.a.soft)
                        .when(!seen.is_empty(), |d| d.child(line("Seen", seen)))
                        .when(!fix.is_empty(), |d| d.child(line("Fix", fix))),
                );
            }
            list = list.child(row);
        }
        list
    }

    /// Opens a finding (or closes the open one), pins it on the trace and
    /// brings the trace back into view.
    fn toggle_finding(&mut self, a: Active, cx: &mut Context<Self>) {
        let Some(d) = self.drill.as_mut() else { return };
        let DrillState::Ready(s) = &d.state else {
            return;
        };
        if d.active == Some(a) {
            d.active = None;
            d.focus = Focus::None;
        } else {
            let f = match a {
                Active::Session(i) => s.findings.get(i).cloned(),
                Active::Period => d.origin.clone(),
            };
            d.active = Some(a);
            if let Some(f) = f {
                if f.kind == "big_result" {
                    d.result = trace::item_for(s, &f).and_then(|it| s.carried_items.iter().position(|r| r == it));
                }
                d.focus = Focus::Finding(Box::new(f));
            }
        }
        self.session_scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }
}

fn in_session(s: &SessionXray, o: &Finding) -> bool {
    s.findings.iter().any(|f| f.kind == o.kind && f.call == o.call && f.target == o.target)
}

fn title(t: &str, _k: &Ink) -> impl IntoElement {
    div().mt(px(16.)).mb(px(2.)).font_family(theme::SERIF).text_size(px(36.)).line_height(px(42.)).child(t.to_string())
}

fn meta(s: &SessionXray, k: &Ink) -> impl IntoElement {
    let h = &s.head;
    let mut left = div().flex().items_center().gap(px(10.)).text_size(px(13.)).text_color(k.a.soft).child(glyph("a-folder", 15., k.a.soft));
    let mut parts: Vec<gpui::AnyElement> = Vec::new();
    if !h.project.is_empty() {
        parts.push(div().child(h.project.clone()).into_any_element());
    }
    if !h.model.is_empty() {
        parts.push(mono(h.model.clone(), 12.5, FontWeight::NORMAL, k.a.soft).into_any_element());
    }
    if !h.account.is_empty() {
        parts.push(div().child(h.account.clone()).into_any_element());
    }
    if h.kind != "normal" && !h.kind.is_empty() {
        parts.push(div().child(h.kind.clone()).into_any_element());
    }
    if h.last > 0 {
        parts.push(div().child(format!("Last call {}", date(h.last, true))).into_any_element());
    }
    for (i, p) in parts.into_iter().enumerate() {
        if i > 0 {
            left = left.child(sep(k));
        }
        left = left.child(p);
    }
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(16.))
        .child(left)
        .child(div().min_w_0().text_size(px(13.)).text_color(k.a.muted).truncate().child(NOT_A_BILL))
}

fn stats(s: &SessionXray, k: &Ink) -> impl IntoElement {
    let h = &s.head;
    let spent = if s.spend_all_time > 0. { s.spend_all_time } else { h.cost };
    let priced = |v: f64| {
        if v == 0. && h.calls > 0 { "Unpriced".to_string() } else { usd(v) }
    };
    let all = [
        ("API estimate", priced(spent)),
        ("Calls", count(h.calls)),
        ("Turns", count(s.turns)),
        ("Peak context", count(h.max_context)),
        ("Compactions", count((s.compactions.len() as i64).max(h.compactions))),
        ("Subagents", count(h.subagents.max(s.agents.len() as i64))),
        ("Carried", if spent == 0. && h.calls > 0 { "Unpriced".into() } else { usd(h.carried) }),
    ];
    let mut row = div().mt(px(21.)).mb(px(18.)).flex().items_center().justify_between();
    for (i, (label, value)) in all.into_iter().enumerate() {
        row = row.child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .when(i > 0, |d| d.border_l_1().border_color(k.a.line).pl(px(36.)))
                .child(div().text_size(px(13.)).line_height(px(18.)).text_color(k.a.soft).child(label))
                .child(mono(value, 18., FontWeight::MEDIUM, k.a.ink).line_height(px(25.))),
        );
    }
    row
}

/// The sentence under the trace, for what it is showing.
fn caption(s: &SessionXray, focus: &Focus) -> String {
    match focus {
        Focus::Result(r) => format!(
            "Call {} \u{b7} {} \u{b7} {} later call{} reread this result.",
            count(r.call + 1),
            r.tool,
            count(r.later_calls),
            if r.later_calls == 1 { "" } else { "s" }
        ),
        Focus::Finding(f) => match (f.kind.as_str(), f.facts.as_ref()) {
            ("cache_miss", Some(x)) => words::rebuild_split(x, true),
            ("long_context", x) => format!(
                "The dashed line marks {} tokens. Each call pays to reread the context above it.",
                short(x.map(|x| x.threshold).filter(|t| *t > 0).unwrap_or(150_000))
            ),
            ("overhead", x) => {
                format!("The dashed line marks the starting prompt of {} tokens.", count(x.map(|x| x.tokens).filter(|t| *t > 0).unwrap_or(s.head.overhead)))
            }
            ("fanout", _) => format!("The {} subagents used separate contexts. This trace covers the parent session.", count(s.agents.len() as i64)),
            ("big_result", _) => {
                let later = trace::item_for(s, f).map(|r| r.later_calls).or(f.facts.as_ref().map(|x| x.n)).unwrap_or(0);
                let tool = f.facts.as_ref().map(|x| x.tool.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| "Read".into());
                format!("Call {} \u{b7} {tool} \u{b7} {} later calls reread this result.", count(f.call + 1), count(later))
            }
            _ => default_caption(s),
        },
        Focus::None => default_caption(s),
    }
}

fn default_caption(s: &SessionXray) -> String {
    match s.findings.iter().find(|f| f.kind == "long_context") {
        Some(f) => format!(
            "Each call resends its context. Rereads above {} tokens account for {}.",
            short(f.facts.as_ref().map(|x| x.threshold).filter(|t| *t > 0).unwrap_or(150_000)),
            usd(f.dollars)
        ),
        None => "Each call resends its context.".into(),
    }
}

/// The readout beside the probed bucket: a 236-wide card 14 to its right,
/// or to its left past the middle.
fn readout(s: &SessionXray, i: usize, k: &Ink) -> Option<gpui::AnyElement> {
    let (head, sub, rows, flags) = trace::readout(s, i)?;
    let x = trace::probe_x(s, i)?;
    let mut card = div()
        .w(px(236.))
        .px(px(14.))
        .py(px(12.))
        .rounded(px(12.))
        .bg(k.a.surface)
        .border_1()
        .border_color(k.a.edge)
        .shadow(theme::astra_float())
        .text_size(px(12.))
        .line_height(px(21.))
        .text_color(k.a.soft)
        .child(div().font_weight(FontWeight::SEMIBOLD).text_color(k.a.ink).child(head))
        .when(!sub.is_empty(), |d| d.child(sub));
    for (label, value) in rows {
        card = card.child(div().flex().justify_between().child(label).child(mono(value, 12., FontWeight::NORMAL, k.a.ink)));
    }
    for f in flags {
        card = card.child(div().child(f));
    }
    let right_side = x <= 600.;
    Some(
        div()
            .absolute()
            .top(px(27.))
            .left(relative(x / 986.))
            .child(div().absolute().top_0().when(right_side, |d| d.left(px(14.))).when(!right_side, |d| d.left(px(-250.))).child(card))
            .into_any_element(),
    )
}

/// Runs that set the last occurrence of `figure` in `text` in the mono face
/// and the rest in the sans, or None when the figure is not there.
fn mono_runs(text: &str, figure: &str, color: gpui::Rgba) -> Option<Vec<gpui::TextRun>> {
    let at = text.rfind(figure)?;
    let run = |len: usize, family: &'static str| {
        let mut font = gpui::font(family);
        if family == theme::MONO {
            font.features = theme::no_ligatures();
        }
        gpui::TextRun { len, font, color: color.into(), background_color: None, underline: None, strikethrough: None }
    };
    let mut v = Vec::new();
    if at > 0 {
        v.push(run(at, theme::SANS));
    }
    v.push(run(figure.len(), theme::MONO));
    let rest = text.len() - at - figure.len();
    if rest > 0 {
        v.push(run(rest, theme::SANS));
    }
    Some(v)
}
