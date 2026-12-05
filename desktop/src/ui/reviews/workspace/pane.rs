// The reading pane: every finding stacked, the one being edited, and what
// the check refuted.

use super::*;

impl ReviewsView {
    pub(super) fn render_pane(&self, findings: &[ReviewFinding], t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let ws = self.ws.as_ref().expect("workspace");
        let d = ws.draft.as_ref().expect("draft");
        let tally = deck::tally(findings, &ws.verdicts, &ws.edits);
        let mut pane = div()
            .id("rv-pane")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&ws.scroll)
            .on_scroll(cx.listener(|this, _: &ScrollEvent, _, cx| this.with_ws(cx, |w| w.spy = true)));
        pane = pane.child(
            div()
                .px(px(34.))
                .pt(px(26.))
                .pb(px(20.))
                .border_b_1()
                .border_color(t.line)
                .child(
                    div()
                        .flex()
                        .gap(px(10.))
                        .mb(px(12.))
                        .font_family(theme::MONO)
                        .text_size(px(10.5))
                        .text_color(t.text3)
                        .child(div().text_color(t.accent).child("SUMMARY"))
                        .child("\u{b7}")
                        .child(format!("{}/{}", d.owner, d.repo))
                        .child("\u{b7}")
                        .child("kunai[bot]"),
                )
                .child(div().text_size(px(22.)).font_weight(FontWeight::SEMIBOLD).child(deck::headline(&tally)))
                .when(!d.summary.is_empty(), |e| e.child(div().mt(px(10.)).max_w(px(720.)).child(prose(&d.summary, 1)))),
        );
        for (i, f) in findings.iter().enumerate() {
            pane = pane.child(self.render_block(i, f, findings.len(), t, cx));
        }
        if !d.dropped.is_empty() {
            pane = pane.child(div().px(px(34.)).py(px(22.)).child(self.dropped_list(&d.dropped, ws.dropped_open, t, cx)));
        }
        // Room for the last finding to reach the reading line.
        pane = pane.child(div().h(px(360.)));
        pane.into_any_element()
    }

    pub(super) fn render_block(&self, i: usize, f: &ReviewFinding, n: usize, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let ws = self.ws.as_ref().expect("workspace");
        let on = i == ws.active;
        let v = ws.verdicts.get(&f.index).copied();
        let sev = deck::effective_severity(f, &ws.edits).to_string();
        let lines = if f.end_line > 0 { format!(":{}-{}", f.line, f.end_line) } else { format!(":{}", f.line) };
        let mut block = div()
            .id(SharedString::from(format!("block-{i}")))
            .px(px(34.))
            .pt(px(28.))
            .pb(px(30.))
            .border_b_1()
            .border_color(t.line)
            .when(on, |d| d.bg(theme::calm().box_bg))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.with_ws(cx, |w| w.active = i)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .mb(px(10.))
                    .child(chip(v, &sev, t))
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .font_family(theme::MONO)
                            .text_size(px(12.))
                            .text_color(t.text2)
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(f.file.clone())
                            .child(div().text_color(t.text3).child(lines)),
                    )
                    .child(div().flex_1().min_w_0())
                    .child(div().font_family(theme::MONO).text_size(px(11.)).text_color(t.text3).child(format!("{} / {}", deck::pad(i + 1), deck::pad(n)))),
            );
        let editing = ws.editing.as_ref().filter(|e| e.index == f.index);
        if let Some(ed) = editing {
            block = block.child(self.render_editor(ed, t, cx));
        } else {
            block = block
                .child(div().text_size(px(18.)).line_height(px(25.)).font_weight(FontWeight::SEMIBOLD).child(deck::title_of(f, &ws.edits).to_string()));
            let body = deck::body_of(f, &ws.edits);
            if !body.is_empty() {
                block = block.child(div().mt(px(10.)).max_w(px(720.)).child(prose(body, 100 + i * 4)));
            }
            if ws.edits.contains_key(&f.index) {
                block = block.child(div().mt(px(6.)).font_family(theme::MONO).text_size(px(11.)).text_color(t.text3).child("edited by you before posting"));
            }
        }
        // The verifier's full working, behind a disclosure, gated on the prose
        // existing and NOT on the rail having rows.
        if !f.evidence.is_empty() {
            let open = ws.evidence_open.contains(&f.index);
            if open {
                block = block.child(div().mt(px(10.)).max_w(px(720.)).child(prose(&f.evidence, 101 + i * 4)));
            }
            let index = f.index;
            block = block.child(
                div()
                    .id(SharedString::from(format!("evidence-{i}")))
                    .mt(px(10.))
                    .font_family(theme::MONO)
                    .text_size(px(11.5))
                    .text_color(t.text2)
                    .cursor_pointer()
                    .hover(|s| s.text_color(theme::calm().text))
                    .child(if open { "\u{2014} less" } else { "+ the rest of the argument" })
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        this.with_ws(cx, |w| {
                            if !w.evidence_open.remove(&index) {
                                w.evidence_open.insert(index);
                            }
                        })
                    })),
            );
        }
        if !f.hunk.is_empty() {
            block = block.child(diff_panel(f, &f.hunk, t));
        }
        if !f.inline && !f.why.is_empty() {
            block = block.child(
                div().mt(px(10.)).font_family(theme::MONO).text_size(px(11.5)).text_color(t.text3).child(format!("In the summary, not on the line: {}", f.why)),
            );
        }
        block.into_any_element()
    }

    pub(super) fn render_editor(&self, ed: &Editor, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let mut sev = div().flex().items_center().gap(px(6.)).child(div().text_size(px(12.)).text_color(t.text3).child("Severity"));
        for s in deck::SEVERITIES {
            let on = ed.severity == s;
            sev = sev.child(
                div()
                    .id(SharedString::from(format!("sev-{s}")))
                    .px(px(9.))
                    .py(px(3.))
                    .rounded(px(7.))
                    .border_1()
                    .border_color(if on { severity_color(s, t) } else { t.line })
                    .font_family(theme::MONO)
                    .text_size(px(11.))
                    .text_color(if on { severity_color(s, t) } else { t.text2 })
                    .cursor_pointer()
                    .child(s.to_uppercase())
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        this.with_ws(cx, |w| {
                            if let Some(e) = w.editing.as_mut() {
                                e.severity = s.to_string();
                            }
                        })
                    })),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .max_w(px(720.))
            .child(ed.title.clone())
            .child(ed.body.clone())
            .child(sev)
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(button("edit-save", "Save", Tone::Strong, t).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        this.save_edit(cx)
                    })))
                    .child(button("edit-cancel", "Cancel", Tone::Plain, t).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        this.with_ws(cx, |w| w.editing = None)
                    })))
                    .child(div().text_size(px(11.5)).text_color(t.text3).child("Only the words and the severity change; where it lands stays put.")),
            )
    }

    pub(super) fn dropped_list(&self, dropped: &[DroppedFinding], open: bool, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let mut wrap = div().flex().flex_col().rounded(px(12.)).border_1().border_color(t.line).bg(t.box_bg).child(
            div()
                .id("dropped-head")
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(14.))
                .py(px(10.))
                .cursor_pointer()
                .text_size(px(13.))
                .child(div().font_family(theme::MONO).text_color(t.text3).child(if open { "\u{2212}" } else { "+" }))
                .child(format!("{} considered and dropped", dropped.len()))
                .child(div().flex_1().min_w_0())
                .child(div().font_family(theme::MONO).text_size(px(11.)).text_color(t.text3).child("refuted by the check"))
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.with_ws(cx, |w| w.dropped_open = !w.dropped_open))),
        );
        if open {
            for (i, d) in dropped.iter().enumerate() {
                wrap = wrap.child(
                    div()
                        .px(px(14.))
                        .py(px(10.))
                        .border_t_1()
                        .border_color(t.line)
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(
                            div()
                                .flex()
                                .gap(px(10.))
                                .child(div().flex_1().min_w_0().text_size(px(13.)).font_weight(FontWeight::MEDIUM).child(d.title.clone()))
                                .child(div().font_family(theme::MONO).text_size(px(11.)).text_color(t.text3).child(if d.line > 0 {
                                    format!("{}:{}", d.file, d.line)
                                } else {
                                    d.file.clone()
                                })),
                        )
                        .when(!d.why.is_empty(), |e| e.child(prose(&d.why, 5000 + i))),
                );
            }
        }
        wrap
    }
}
