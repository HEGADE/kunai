// The X-ray summary: what to fix, ranked by what it cost. The ranking sits
// beside a preview of the selected finding (its fix, the evidence drawn from
// its session, the session it lives in), and under both the period's spend,
// its breakdown and the sessions that cost the most.
//
// A finding measures attributed API cost. Findings overlap, so they are never
// added up into a "savings" figure, and the ranking is the server's.

use super::fold::{self, count, session_name};
use super::ink::Ink;
use super::parts::{glyph, mono, note, segment, sheet, tabs, tile, tint};
use super::trace::{self, Focus};
use super::words::{self, Card, date, pct, usd};
use super::{DrillState, XrayView, waiting};
use crate::api::xray::{Finding, SessionStat, XrayReport};
use crate::theme;
use crate::ui::motion;
use gpui::{ClickEvent, Context, FontWeight, IntoElement, KeyDownEvent, SharedString, div, prelude::*, px, relative};

/// Which rollup the Breakdown tab shows.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum By {
    #[default]
    Project,
    Model,
    Tool,
    Kind,
}

/// The estimate's caption, on both pages: the number is not a bill, and
/// saying so is part of the number.
pub(super) const NOT_A_BILL: &str = "This is an estimate at API prices, not a bill. Your sessions ran on subscriptions.";

/// Rows the ranking shows before "Show more": as many as the preview is tall.
const RANKED: usize = 7;
const ROW_H: f32 = 62.;

impl XrayView {
    pub(super) fn summary_body(&mut self, k: &Ink, cx: &mut Context<Self>) -> gpui::Div {
        let answered: Vec<(usize, &XrayReport)> = self.sources.iter().enumerate().filter_map(|(i, s)| s.report.as_ref().map(|r| (i, r))).collect();
        let fleet = fold::merge(&answered);
        let mut body = div().flex().flex_col();

        let error = (!self.loading && !self.sources.is_empty() && answered.is_empty())
            .then(|| self.sources[0].error.clone())
            .map(|e| if e.is_empty() { "could not read X-ray".into() } else { e });
        if let Some(e) = error {
            return body.child(div().my(px(24.)).text_size(px(13.)).text_color(k.a.danger).child(e));
        }
        if answered.is_empty() {
            return body.child(waiting("xray-loading", "Reading transcripts\u{2026}".into(), k));
        }
        let r = &fleet.total;
        if r.scanning {
            let text = if fleet.findings.is_empty() {
                "The first scan is still reading transcripts. Findings appear when it finishes."
            } else {
                "Still reading transcripts. These numbers are still growing."
            };
            body = body.child(waiting("xray-scanning", text.into(), k));
            if fleet.findings.is_empty() && r.spend == 0. {
                return body;
            }
        }
        let missing: Vec<(&str, bool)> = self.sources.iter().filter(|s| s.report.is_none()).map(|s| (s.target.label.as_str(), s.older)).collect();
        if let Some(text) = crate::ui::usage::report::missing_note(&missing) {
            body = body.child(
                div()
                    .mt(px(16.))
                    .px(px(12.))
                    .py(px(9.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(k.a.line)
                    .bg(k.a.surface)
                    .text_size(px(12.5))
                    .line_height(px(19.))
                    .text_color(k.a.soft)
                    .child(text),
            );
        }
        if r.calls == 0 && r.spend == 0. {
            return body.child(self.lead(r, k)).child(div().mt(px(30.)).text_size(px(14.)).line_height(px(22.)).text_color(k.a.soft).child(format!(
                "No agent work in the last {} days. X-ray reads the same transcripts as the report, so it fills in on its own as soon as a session runs.",
                self.period
            )));
        }
        if self.selected >= fleet.findings.len() {
            self.selected = 0;
        }
        if let Some((src, f)) = fleet.findings.get(self.selected) {
            let (src, id) = (*src, f.session.clone());
            self.ensure_preview(src, &id, cx);
        }
        body = body.child(self.lead(r, k));
        body = if fleet.findings.is_empty() {
            body.child(
                div()
                    .pb(px(8.))
                    .text_size(px(14.))
                    .line_height(px(22.))
                    .text_color(k.a.soft)
                    .child("Nothing stood out in this period: no repeated reads, oversized results or runaway contexts worth a change."),
            )
        } else {
            body.child(div().flex().gap(px(28.)).items_start().child(self.ranking(&fleet.findings, k, cx)).child(self.preview_sheet(
                &fleet.findings,
                &fleet.sessions,
                k,
                cx,
            )))
        };
        let right =
            (r.scanned_at > 0).then(|| div().text_size(px(12.5)).text_color(k.a.muted).child(format!("Read {}", date(r.scanned_at, true))).into_any_element());
        let this = cx.entity().downgrade();
        let pick = move |i: usize, _: &mut gpui::Window, cx: &mut gpui::App| {
            let _ = this.update(cx, |v, cx| {
                v.sum_tab = i;
                cx.notify();
            });
        };
        let n = fleet.sessions.len();
        body = body
            .child(div().mt(px(23.)).child(tabs(
                "xray-sum-tab",
                &[("Spend", None), ("Breakdown", None), ("Top sessions", Some(n))],
                self.sum_tab,
                right,
                pick,
                k,
            )))
            .child(match self.sum_tab {
                0 => spend(r, k).into_any_element(),
                1 => self.breakdown(r, k, cx).into_any_element(),
                _ => self.top_sessions(&fleet.sessions, k, cx).into_any_element(),
            });
        if r.unpriced > 0 {
            body = body.child(note(
                format!("{} used unpriced models. They count toward calls and are excluded from the API estimate.", fold::plural(r.unpriced, "call")),
                k,
            ));
        }
        body
    }

    /// "What to fix" and, on the right, the period's estimate.
    fn lead(&self, r: &XrayReport, k: &Ink) -> impl IntoElement {
        let figure = |n: String, word: &str| {
            div()
                .flex()
                .items_center()
                .gap(px(5.))
                .child(mono(n, 14., FontWeight::MEDIUM, k.a.ink))
                .child(div().text_size(px(14.)).text_color(k.a.soft).child(word.to_string()))
        };
        div()
            .h(px(120.))
            .pb(px(25.))
            .flex()
            .justify_between()
            .items_end()
            .gap(px(24.))
            .child(
                div().flex().flex_col().child(div().font_family(theme::SERIF).text_size(px(40.)).line_height(px(46.)).child("What to fix")).child(
                    div().text_size(px(13.5)).line_height(px(20.)).text_color(k.a.soft).child("Ranked by cost. Findings can overlap, and savings vary."),
                ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_end()
                    .child(
                        div()
                            .mb(px(5.))
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(mono(usd(r.spend), 24., FontWeight::MEDIUM, k.a.ink).line_height(px(32.)))
                            .child(div().mx(px(3.)).w(px(1.)).h(px(15.)).bg(k.a.line))
                            .child(figure(count(r.sessions), if r.sessions == 1 { "session" } else { "sessions" }))
                            .child(super::parts::sep(k))
                            .child(figure(count(r.calls), if r.calls == 1 { "call" } else { "calls" })),
                    )
                    .child(div().text_size(px(13.)).text_color(k.a.muted).child(NOT_A_BILL)),
            )
    }

    fn ranking(&self, findings: &[(usize, Finding)], k: &Ink, cx: &mut Context<Self>) -> impl IntoElement {
        let spend = self.sources.iter().filter_map(|s| s.report.as_ref()).map(|r| r.spend).sum::<f64>();
        let shown = if self.all_findings { findings.len() } else { findings.len().min(RANKED) };
        let sel = self.selected;
        let mut list = div().id("xray-ranks").track_focus(&self.rank_focus).flex().flex_col().on_key_down(cx.listener(move |this, e: &KeyDownEvent, _, cx| {
            let n = if this.all_findings { usize::MAX } else { RANKED };
            match e.keystroke.key.as_str() {
                "down" => this.select((this.selected + 1).min(n.min(this.findings_len()).saturating_sub(1)), cx),
                "up" => this.select(this.selected.saturating_sub(1), cx),
                "enter" => this.open_selected(cx),
                _ => return,
            }
            cx.stop_propagation();
        }));
        for (i, (_, f)) in findings.iter().take(shown).enumerate() {
            let c = words::card(f, self.period);
            let on = i == sel;
            // A hairline between two rows, unless either is the selected one.
            let rule = i > 0 && !on && i - 1 != sel;
            let (fill, glyph_ink) = if on { (k.a.surface, k.tag) } else { tint(c.tone, k) };
            let hover = k.a.hover;
            list = list.child(
                div()
                    .id(SharedString::from(format!("xr-rank-{i}")))
                    .relative()
                    .h(px(ROW_H))
                    .flex_none()
                    .px(px(13.))
                    .rounded(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(13.))
                    .cursor_pointer()
                    .when(on, |d| d.bg(k.focus))
                    .when(!on, move |d| d.hover(move |s| s.bg(hover)))
                    .when(rule, |d| d.child(div().absolute().top_0().left(px(60.)).right(px(12.)).h(px(1.)).bg(k.a.line)))
                    .child(tile(c.icon, (fill, glyph_ink), 34., 10., 19.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().text_size(px(14.5)).line_height(px(21.)).font_weight(FontWeight::MEDIUM).truncate().child(c.name.clone()))
                            .child(div().mt(px(2.)).text_size(px(12.5)).line_height(px(18.)).text_color(k.a.muted).truncate().child(c.sub.clone())),
                    )
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .flex_col()
                            .items_end()
                            .child(mono(usd(f.dollars), 15., FontWeight::MEDIUM, k.a.ink).line_height(px(20.)))
                            .child(mono(pct(f.dollars, spend), 13., FontWeight::NORMAL, k.a.muted).line_height(px(18.))),
                    )
                    .child(glyph(if on { "x-right-b" } else { "x-right" }, 15., if on { k.tag } else { k.a.muted }))
                    .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                        if !*over {
                            this._dwell = None;
                            return;
                        }
                        // The preview follows a pointer that rests, not one passing through.
                        this._dwell = Some(cx.spawn(async move |this, cx| {
                            cx.background_executor().timer(motion::DWELL).await;
                            let _ = this.update(cx, |this, cx| this.select(i, cx));
                        }));
                    }))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        window.focus(&this.rank_focus, cx);
                        this.selected = i;
                        this.open_selected(cx);
                    })),
            );
        }
        if findings.len() > RANKED {
            let label = if self.all_findings { "Show fewer".to_string() } else { format!("Show {} more", findings.len() - RANKED) };
            list = list.child(
                div()
                    .id("xr-rank-more")
                    .mt(px(6.))
                    .h(px(38.))
                    .px(px(13.))
                    .rounded(px(10.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(k.a.soft)
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::astra().hover))
                    .child(label)
                    .child(glyph(if self.all_findings { "x-up" } else { "x-down" }, 14., k.a.muted))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.all_findings = !this.all_findings;
                        if !this.all_findings && this.selected >= RANKED {
                            this.selected = 0;
                        }
                        cx.notify();
                    })),
            );
        }
        div().w(relative(0.41)).flex_none().child(list)
    }

    fn findings_len(&self) -> usize {
        self.sources.iter().filter_map(|s| s.report.as_ref()).map(|r| r.findings.len()).sum()
    }

    fn select(&mut self, i: usize, cx: &mut Context<Self>) {
        if self.selected != i {
            self.selected = i;
            cx.notify();
        }
    }

    /// Opens the selected finding's session with that finding pinned.
    fn open_selected(&mut self, cx: &mut Context<Self>) {
        let answered: Vec<(usize, &XrayReport)> = self.sources.iter().enumerate().filter_map(|(i, s)| s.report.as_ref().map(|r| (i, r))).collect();
        let fleet = fold::merge(&answered);
        let Some((src, f)) = fleet.findings.get(self.selected).cloned() else {
            return;
        };
        if f.session.is_empty() {
            return;
        }
        let title = fleet
            .sessions
            .iter()
            .find(|(s, x)| *s == src && x.id == f.session)
            .map(|(_, x)| session_name(&x.title, &x.id))
            .unwrap_or_else(|| session_name("", &f.session));
        self.open_session(src, f.session.clone(), title, Some(f), false, cx);
    }

    fn preview_sheet(&self, findings: &[(usize, Finding)], sessions: &[(usize, SessionStat)], k: &Ink, cx: &mut Context<Self>) -> impl IntoElement {
        let Some((src, f)) = findings.get(self.selected) else {
            return div();
        };
        let c: Card = words::card(f, self.period);
        let fan = f.kind == "fanout";
        let ready = self.preview.as_ref().filter(|p| p.source == *src && p.id == f.session).and_then(|p| match &p.state {
            DrillState::Ready(s) => Some(s.clone()),
            _ => None,
        });
        let failed = self.preview.as_ref().is_some_and(|p| p.source == *src && p.id == f.session && matches!(p.state, DrillState::Failed(_)));
        let graph = match (&ready, f.session.is_empty()) {
            (_, true) => None,
            (Some(s), _) if fan => Some(trace::agent_bars(s.clone(), *k).w_full().h(px(145.)).into_any_element()),
            (Some(s), _) => Some(trace::compact(s.clone(), Focus::Finding(Box::new(f.clone())), *k).w_full().h(px(145.)).into_any_element()),
            (None, _) if failed => Some(
                div()
                    .h(px(145.))
                    .flex()
                    .items_center()
                    .text_size(px(12.5))
                    .text_color(k.a.muted)
                    .child("This session could not be read for a preview.")
                    .into_any_element(),
            ),
            (None, _) => {
                Some(div().h(px(145.)).flex().items_center().child(waiting("xr-preview-wait", "Reading this session\u{2026}".into(), k)).into_any_element())
            }
        };
        let proof = div()
            .mt_auto()
            .mx(px(26.))
            .mb(px(18.))
            .when_some(graph, |d, g| {
                d.child(
                    div()
                        .mb(px(6.))
                        .flex()
                        .justify_between()
                        .items_center()
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(if fan { "Cost by subagent" } else { "Context per call" })
                        .child(div().text_size(px(12.)).font_weight(FontWeight::NORMAL).text_color(k.a.muted).child(if fan {
                            "Ranked by cost"
                        } else {
                            "Whole session"
                        })),
                )
                .child(g)
            })
            .when(!c.proof.is_empty(), |d| d.child(div().mt(px(9.)).text_size(px(12.5)).line_height(px(18.)).text_color(k.a.soft).child(c.proof.clone())));
        let session = (!f.session.is_empty()).then(|| {
            let found = sessions.iter().find(|(s, x)| s == src && x.id == f.session).map(|(_, x)| x);
            let name = found.map(|x| session_name(&x.title, &x.id)).unwrap_or_else(|| session_name("", &f.session));
            let project = found.map(|x| x.project.clone()).filter(|p| !p.is_empty()).unwrap_or_else(|| f.project.clone());
            let control = k.a.control;
            div()
                .id("xr-open")
                .h(px(68.))
                .flex_none()
                .pl(px(25.))
                .pr(px(22.))
                .flex()
                .items_center()
                .gap(px(11.))
                .bg(k.a.shelf)
                .border_t_1()
                .border_color(k.a.line)
                .cursor_pointer()
                .hover(move |s| s.bg(control))
                .child(tile("a-folder", (k.a.surface, k.neutral.1), 34., 10., 19.).border_1().border_color(k.a.line))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(div().text_size(px(13.5)).line_height(px(21.)).font_weight(FontWeight::MEDIUM).truncate().child(name))
                        .child(mono(project, 12., FontWeight::NORMAL, k.a.muted).line_height(px(18.))),
                )
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(k.a.soft)
                        .child("View session")
                        .child(glyph("x-arrow", 18., k.a.soft)),
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.open_selected(cx)))
        });
        sheet(k)
            .flex_1()
            .min_w_0()
            .h(px(RANKED as f32 * ROW_H))
            .flex()
            .flex_col()
            .child(
                div()
                    .px(px(26.))
                    .pt(px(24.))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(div().font_family(theme::SERIF).text_size(px(29.)).line_height(px(36.)).child(c.action.clone()))
                    .child(div().text_size(px(14.5)).line_height(px(22.)).text_color(k.a.soft).child(c.fix.clone())),
            )
            .child(proof)
            .children(session)
    }

    fn top_sessions(&self, sessions: &[(usize, SessionStat)], k: &Ink, cx: &mut Context<Self>) -> impl IntoElement {
        super::tables::top_sessions(sessions, k, cx)
    }
}

/// What the spend was made of: one bar in three neutrals and the context
/// blue, every part named and repeated as text (the width is proportional to
/// the dollars; the figures are printed independently of it).
fn spend(r: &XrayReport, k: &Ink) -> impl IntoElement {
    let parts = [
        ("Fresh input", r.fresh, k.light, "New text"),
        ("Cache writes", r.write, k.meas, "Stored for later"),
        ("Cache reads", r.read, k.plot, "Reread on each call"),
        ("Output", r.output, k.bold, "Generated text"),
    ];
    let mut bar = div().flex().gap(px(3.)).h(px(10.));
    let mut keys = div().mt(px(16.)).flex();
    for (i, (label, v, color, what)) in parts.into_iter().enumerate() {
        if v > 0. {
            bar = bar.child(div().h_full().rounded(px(3.)).bg(color).flex_basis(relative(0.)).flex_grow(v as f32).flex_shrink(1.).min_w(px(2.)));
        }
        keys = keys.child(
            div()
                .id(SharedString::from(format!("xr-spend-{i}")))
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(4.))
                .tooltip(move |_, cx| crate::ui::tip::tip(label, Some(what.into()), cx))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_size(px(13.5))
                        .text_color(k.a.soft)
                        .child(div().size(px(9.)).flex_none().rounded(px(2.5)).bg(color))
                        .child(label),
                )
                .child(div().flex().items_baseline().gap(px(9.)).child(mono(usd(v), 19., FontWeight::MEDIUM, k.a.ink).line_height(px(26.))).child(mono(
                    pct(v, r.spend),
                    12.5,
                    FontWeight::NORMAL,
                    k.a.muted,
                ))),
        );
    }
    let fact = |icon: &str, label: &str, v: f64, share: String| {
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(glyph(icon, 16., k.a.muted))
            .child(label.to_string())
            .child(mono(usd(v), 13.5, FontWeight::MEDIUM, k.a.ink))
            .child(div().text_size(px(13.)).text_color(k.a.muted).child(share))
    };
    div().mt(px(22.)).child(bar).child(keys).child(
        div()
            .mt(px(20.))
            .pt(px(15.))
            .border_t_1()
            .border_color(k.a.line)
            .flex()
            .flex_wrap()
            .gap(px(28.))
            .text_size(px(13.5))
            .text_color(k.a.soft)
            .child(fact("x-box", "Carried tool results", r.carried, format!("{} of cache reads", pct(r.carried, r.read))))
            .child(fact("x-agents", "Subagents", r.subagents, format!("{} of spend", pct(r.subagents, r.spend)))),
    )
}

impl XrayView {
    fn breakdown(&self, r: &XrayReport, k: &Ink, cx: &mut Context<Self>) -> impl IntoElement {
        let by = self.by;
        let this = cx.entity().downgrade();
        let seg = segment(
            "xr-by",
            &[("Project", None), ("Model", None), ("Tool", None), ("Kind", None)],
            by as usize,
            true,
            move |i, _, cx| {
                let _ = this.update(cx, |v, cx| {
                    v.by = match i {
                        0 => By::Project,
                        1 => By::Model,
                        2 => By::Tool,
                        _ => By::Kind,
                    };
                    cx.notify();
                });
            },
            k,
        );
        super::tables::breakdown(r, by, seg.into_any_element(), k)
    }
}
