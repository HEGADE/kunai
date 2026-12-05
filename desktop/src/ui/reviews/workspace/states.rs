// The screens a review shows when it is not a list of findings: blocked,
// stopped, empty, and still running.

use super::*;

impl ReviewsView {
    pub(super) fn render_blocked(&self, blocked: String, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let own = self.ws_id();
        let elsewhere = blocked != own;
        div()
            .p(px(34.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .max_w(px(720.))
            .child(div().text_size(px(22.)).font_weight(FontWeight::SEMIBOLD).child("This review is waiting for an answer"))
            .child(div().text_size(px(14.)).line_height(px(22.)).text_color(t.text2).child(format!(
                "It stopped to ask permission for something, and it cannot carry on until somebody says yes or no.{}",
                if elsewhere { " The question is in the session it borrowed to check its findings, not this one." } else { "" }
            )))
            .child(
                div().child(
                    button("rv-answer", "Answer it \u{2192}", Tone::Strong, t)
                        .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| cx.emit(ReviewsEvent::OpenSession(blocked.clone())))),
                ),
            )
            .into_any_element()
    }

    pub(super) fn render_stopped(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let ws = self.ws.as_ref().expect("workspace");
        let d = ws.draft.as_ref().expect("draft");
        let phase = phase_word(&d.phase);
        let mut el = div()
            .p(px(34.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .max_w(px(720.))
            .child(div().text_size(px(22.)).font_weight(FontWeight::SEMIBOLD).child("This review stopped before it finished"))
            .child(div().text_size(px(14.)).line_height(px(22.)).text_color(t.text2).child(format!(
                "It was {} when it ended, so it never reached a verdict. Nothing here is a finding, and nothing here says the change is fine.",
                if d.phase.is_empty() { "still working".to_string() } else { format!("still {phase}") }
            )));
        if d.resumable {
            let kept = if d.candidates_kept > 0 {
                format!("the survey and {} candidate{}", d.candidates_kept, if d.candidates_kept == 1 { "" } else { "s" })
            } else {
                "the reading it already did".into()
            };
            el = el.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        button("rv-resume", &if ws.resuming { "Resuming".to_string() } else { format!("Pick it up at {phase}") }, Tone::Go, t)
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.resume(cx))),
                    )
                    .child(div().flex_1().min_w_0().text_size(px(12.5)).line_height(px(19.)).text_color(t.text3).child(format!(
                        "Keeps {kept}. Reviewing again from the list re-reads everything."
                    ))),
            );
        }
        el.into_any_element()
    }

    pub(super) fn render_empty(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let ws = self.ws.as_ref().expect("workspace");
        let d = ws.draft.as_ref().expect("draft");
        let mut el = div()
            .id("rv-empty")
            .size_full()
            .overflow_y_scroll()
            .child(
                div()
                    .p(px(34.))
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .max_w(px(760.))
                    .child(div().text_size(px(22.)).font_weight(FontWeight::SEMIBOLD).child(deck::empty_headline(d.dropped.len())))
                    .child(if d.summary.is_empty() {
                        div().text_size(px(14.)).text_color(t.text2).child("Posting sends that as the review, which is worth saying out loud.").into_any_element()
                    } else {
                        prose(&d.summary, 1)
                    }),
            );
        if !d.dropped.is_empty() {
            el = el.child(div().px(px(34.)).pb(px(34.)).max_w(px(794.)).child(self.dropped_list(&d.dropped, true, t, cx)));
        }
        el.into_any_element()
    }

    /// While it runs: one column, read top to bottom, the thing a waiting
    /// reader came for (what it is doing, in words) the largest thing on it.
    pub(super) fn render_running(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let ws = self.ws.as_ref().expect("workspace");
        let d = ws.draft.as_ref().expect("draft");
        let all = [
            ("survey", "Read", "Reading the change", "Opening every diff to work out what this change is for, and where the risk is likely to sit."),
            ("find", "Find", "Looking for problems", "Following the questions it decided are worth asking, and reading past the diff wherever one needs it."),
            (
                "verify",
                "Check",
                "Checking what it found",
                "Every claim goes to a separate reader whose job is to refute it. Anything that cannot be demonstrated is dropped rather than reported.",
            ),
        ];
        let steps: Vec<_> = if d.surveyed { all.to_vec() } else { all[1..].to_vec() };
        let phase = if d.phase.is_empty() { "find" } else { d.phase.as_str() };
        let at = steps.iter().position(|s| s.0 == phase).unwrap_or(0);
        let step = steps[at];
        let now = now_ms();
        let span_of = |key: &str| -> (i64, f64) {
            let i = d.timeline.iter().position(|m| m.phase == key);
            let Some(i) = i else { return (0, 0.) };
            let from = d.timeline[i].at.parse::<jiff::Timestamp>().map(|t| t.as_millisecond()).unwrap_or(0);
            let next = d.timeline.get(i + 1).and_then(|m| m.at.parse::<jiff::Timestamp>().ok()).map(|t| t.as_millisecond()).unwrap_or(now);
            (if from > 0 && next > from { next - from } else { 0 }, d.timeline[i].spent_usd)
        };
        let spent: f64 = d.timeline.iter().map(|m| m.spent_usd).sum();

        let mut strip = div().mt(px(18.)).flex().gap(px(8.));
        for (i, s) in steps.iter().enumerate() {
            let (ms, usd) = span_of(s.0);
            let color = if i < at { t.text2 } else if i == at { t.accent } else { t.line_strong };
            strip = strip.child(
                div()
                    .flex_1().min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(div().h(px(3.)).rounded(px(2.)).bg(color))
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .font_family(theme::MONO)
                            .text_size(px(11.))
                            .text_color(if i == at { t.text } else { t.text3 })
                            .child(format!("{} {}", s.1, i + 1))
                            .when(ms > 0, |e| e.child(div().text_color(theme::calm().text3).child(deck::clock(ms))))
                            .when(usd > 0., |e| {
                                e.child(div().text_color(theme::calm().text3).child(if usd < 1. { format!("${usd:.2}") } else { format!("${usd:.1}") }))
                            }),
                    ),
            );
        }

        let right_now = if phase == "verify" {
            // Nothing streams here during the check, by design: it runs in a
            // session of its own. Said out loud, or a quiet screen reads as a hang.
            ("Handing each claim to a separate reader".to_string(), "In its own session, with none of the reasoning that produced the claim.".to_string())
        } else {
            (step.2.to_string(), "Open the conversation to watch every file it reads.".to_string())
        };

        let mut col = div()
            .p(px(34.))
            .max_w(px(760.))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .font_family(theme::MONO)
                    .text_size(px(11.))
                    .text_color(t.text3)
                    .child(div().size(px(7.)).rounded_full().bg(t.accent))
                    .child(div().text_color(t.accent).child(format!("Step {} of {}", at + 1, steps.len())))
                    .child("\u{b7}")
                    .child(step.1)
                    .when(spent > 0., |e| e.child("\u{b7}").child(format!("${spent:.2} so far"))),
            )
            .child(div().mt(px(10.)).text_size(px(24.)).font_weight(FontWeight::SEMIBOLD).child(step.2))
            .child(div().mt(px(6.)).text_size(px(14.)).line_height(px(22.)).text_color(t.text2).child(step.3))
            .child(strip)
            .child(
                div()
                    .mt(px(22.))
                    .p(px(14.))
                    .rounded(px(12.))
                    .border_1()
                    .border_color(t.line)
                    .bg(t.box_bg)
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(div().font_family(theme::MONO).text_size(px(10.5)).text_color(t.text3).child("RIGHT NOW"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(div().size(px(7.)).rounded_full().bg(t.run))
                            .child(div().font_family(theme::MONO).text_size(px(13.)).child(right_now.0)),
                    )
                    .child(div().text_size(px(12.5)).text_color(t.text3).child(right_now.1)),
            );

        if let Some(s) = d.survey.as_ref().filter(|s| !s.areas.is_empty()) {
            col = col
                .child(div().mt(px(22.)).font_family(theme::MONO).text_size(px(10.5)).text_color(t.text3).child("WHAT IT DECIDED TO LOOK AT"))
                .child(div().mt(px(4.)).mb(px(8.)).text_size(px(12.5)).text_color(t.text3).child(
                    "The questions it thinks are worth asking of this change, written before it went looking. Open one to see why.",
                ));
            let mut leads = div().flex().flex_col().rounded(px(12.)).border_1().border_color(t.line).bg(t.box_bg);
            for (i, a) in s.areas.iter().enumerate() {
                let open = ws.areas_open.contains(&i);
                let mut lead = div()
                    .when(i > 0, |d| d.border_t_1().border_color(theme::calm().line))
                    .child(
                        div()
                            .id(SharedString::from(format!("area-{i}")))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .px(px(14.))
                            .py(px(10.))
                            .cursor_pointer()
                            .child(div().flex_none().size(px(6.)).rounded_full().bg(t.text3))
                            .child(div().flex_1().min_w_0().text_size(px(13.5)).child(a.what.clone()))
                            .child(div().flex_none().font_family(theme::MONO).text_color(t.text3).child(if open { "\u{2212}" } else { "+" }))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.with_ws(cx, |w| {
                                    if !w.areas_open.remove(&i) {
                                        w.areas_open.insert(i);
                                    }
                                })
                            })),
                    );
                if open {
                    let mut inner = div().px(px(28.)).pb(px(12.)).flex().flex_col().gap(px(8.));
                    if !a.why.is_empty() {
                        inner = inner.child(div().text_size(px(12.5)).line_height(px(19.)).text_color(t.text2).child(a.why.clone()));
                    }
                    if !a.files.is_empty() {
                        let mut chips = div().flex().flex_wrap().gap(px(6.));
                        for f in &a.files {
                            chips = chips.child(
                                div()
                                    .px(px(6.))
                                    .py(px(1.))
                                    .rounded(px(5.))
                                    .bg(t.sunk)
                                    .font_family(theme::MONO)
                                    .text_size(px(11.))
                                    .child(f.rsplit('/').next().unwrap_or(f).to_string()),
                            );
                        }
                        inner = inner.child(chips);
                    }
                    lead = lead.child(inner);
                }
                leads = leads.child(lead);
            }
            col = col.child(leads);
        }

        if !d.files.is_empty() {
            let (adds, dels) = d.files.iter().fold((0, 0), |a, f| (a.0 + f.additions, a.1 + f.deletions));
            let open = ws.files_open;
            col = col.child(
                div()
                    .id("rv-files")
                    .mt(px(14.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(14.))
                    .py(px(10.))
                    .rounded(px(12.))
                    .border_1()
                    .border_color(t.line)
                    .bg(t.box_bg)
                    .cursor_pointer()
                    .text_size(px(13.))
                    .child(div().font_family(theme::MONO).text_color(t.text3).child(if open { "\u{2212}" } else { "+" }))
                    .child(format!("The {} changed file{}", d.files.len(), if d.files.len() == 1 { "" } else { "s" }))
                    .child(div().flex_1().min_w_0())
                    .child(div().font_family(theme::MONO).text_size(px(11.5)).text_color(t.ok).child(format!("+{adds}")))
                    .child(div().font_family(theme::MONO).text_size(px(11.5)).text_color(t.del).child(format!("\u{2212}{dels}")))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.with_ws(cx, |w| w.files_open = !w.files_open))),
            );
            if open {
                let mut files = d.files.clone();
                files.sort_by_key(|f| -(f.additions + f.deletions));
                let mut list = div().mt(px(6.)).flex().flex_col().gap(px(3.));
                for f in files.iter().take(14) {
                    list = list.child(
                        div()
                            .flex()
                            .gap(px(10.))
                            .px(px(14.))
                            .font_family(theme::MONO)
                            .text_size(px(11.5))
                            .child(div().flex_1().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().text_color(t.text2).child(f.path.clone()))
                            .child(div().text_color(t.ok).child(format!("+{}", f.additions)))
                            .child(div().text_color(t.del).child(format!("\u{2212}{}", f.deletions))),
                    );
                }
                if files.len() > 14 {
                    list = list.child(div().px(px(14.)).text_size(px(12.)).text_color(t.text3).child(format!("and {} smaller", files.len() - 14)));
                }
                col = col.child(list);
            }
        }
        div().id("rv-running").size_full().overflow_y_scroll().child(col).into_any_element()
    }
}
