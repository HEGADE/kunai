// The right rail: for the finding you are on, what to change, what checked
// it, who can reach it, and what to do about it.

use super::*;

impl ReviewsView {
    pub(super) fn render_detail(&self, f: &ReviewFinding, t: &Theme, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ws = self.ws.as_ref().expect("workspace");
        let d = ws.draft.as_ref().expect("draft");
        let sev = deck::effective_severity(f, &ws.edits).to_string();
        let span = if f.end_line > f.line { format!("{}-{}", f.line, f.end_line) } else { f.line.to_string() };
        let cap = |s: &str| div().mt(px(18.)).mb(px(8.)).font_family(theme::MONO).text_size(px(10.5)).text_color(t.text3).child(s.to_string());

        let mut body = div().flex().flex_col().px(px(16.)).pb(px(16.)).child(cap("SUGGESTED CHANGE"));
        let fix = deck::fix_of(f);
        match &fix {
            Fix::Patch => {
                let p = f.patch.as_ref().expect("patch");
                let mut lines = div().flex().flex_col().font_family(theme::MONO).text_size(px(11.5)).line_height(px(17.));
                for l in &p.lines {
                    let (bg, fg): (Rgba, Rgba) = match l.sign.as_str() {
                        "+" => (t.run_soft, t.text),
                        "-" => (gpui::rgb(0xf6e4de), t.text),
                        _ => (t.box_bg, t.text2),
                    };
                    lines = lines.child(
                        div()
                            .flex()
                            .gap(px(6.))
                            .px(px(8.))
                            .bg(bg)
                            .text_color(fg)
                            .child(div().w(px(10.)).flex_none().text_color(t.text3).child(l.sign.clone()))
                            .child(div().flex_1().min_w_0().child(l.text.clone())),
                    );
                }
                body = body.child(
                    div()
                        .rounded(px(10.))
                        .border_1()
                        .border_color(t.line)
                        .overflow_hidden()
                        .child(div().px(px(10.)).py(px(7.)).text_size(px(12.5)).font_weight(FontWeight::MEDIUM).border_b_1().border_color(t.line).child(p.title.clone()))
                        .child(lines),
                );
            }
            Fix::Text(text) => {
                let base = f.file.rsplit('/').next().unwrap_or(&f.file).to_string();
                body = body.child(
                    div()
                        .rounded(px(10.))
                        .border_1()
                        .border_color(t.line)
                        .overflow_hidden()
                        .child(div().px(px(10.)).py(px(7.)).text_size(px(12.5)).font_weight(FontWeight::MEDIUM).border_b_1().border_color(t.line).child(format!("Replacement for {base}:{span}")))
                        .child(div().px(px(10.)).py(px(8.)).font_family(theme::MONO).text_size(px(11.5)).line_height(px(17.)).bg(t.canvas).child(text.clone())),
                );
            }
            Fix::None => {
                body = body.child(div().text_size(px(12.5)).line_height(px(19.)).text_color(t.text2).child(
                    "None offered. The reviewer suggests a change only when the fix is small, local and unambiguous, and explains instead when it is not.",
                ));
            }
        }
        if fix != Fix::None {
            let applied = ws.applied.contains(&f.index);
            let applying = ws.applying == Some(f.index);
            let label = if applied {
                "Applied \u{2713}"
            } else if applying {
                "Applying\u{2026}"
            } else {
                "Apply the change"
            };
            body = body.child(
                div()
                    .mt(px(8.))
                    .flex()
                    .gap(px(8.))
                    .child(
                        button("rv-apply", label, Tone::Go, t)
                            .when(applied || applying, |b| b.opacity(0.6))
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.apply(cx))),
                    )
                    .child(
                        button("rv-copy", if ws.copied == Some(f.index) { "Copied" } else { "Copy" }, Tone::Plain, t)
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.copy_fix(cx))),
                    ),
            );
        }

        body = body.child(cap("WHAT CHECKED IT"));
        let mut grounds = div().flex().flex_col().gap(px(7.));
        for (k, v) in deck::check_rows(f) {
            grounds = grounds.child(
                div()
                    .flex()
                    .gap(px(10.))
                    .child(div().w(px(78.)).flex_none().font_family(theme::MONO).text_size(px(10.5)).text_color(t.text3).child(k))
                    .child(div().flex_1().min_w_0().text_size(px(12.5)).line_height(px(18.)).child(v)),
            );
        }
        body = body.child(grounds);

        if let Some(imp) = f.impact.as_ref().filter(|i| !i.who.is_empty() || !i.radius.is_empty() || !i.size.is_empty()) {
            body = body.child(cap("IMPACT"));
            for (k, v, hot) in [("Reachable by", &imp.who, false), ("Blast radius", &imp.radius, true), ("Fix size", &imp.size, false)] {
                if !v.is_empty() {
                    body = body.child(
                        div()
                            .flex()
                            .gap(px(10.))
                            .py(px(3.))
                            .text_size(px(12.5))
                            .child(div().w(px(92.)).flex_none().text_color(t.text3).child(k))
                            .child(div().flex_1().min_w_0().text_color(if hot { t.accent } else { t.text }).child(v.clone())),
                    );
                }
            }
        }
        // The code on GitHub at the commit that was READ, which is where the
        // code a finding describes actually is.
        if !d.head_sha.is_empty() {
            let url = format!("https://github.com/{}/{}/blob/{}/{}#L{}", d.owner, d.repo, d.head_sha, f.file, f.line);
            body = body.child(
                div()
                    .id("rv-where")
                    .mt(px(16.))
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .font_family(theme::MONO)
                    .text_size(px(11.5))
                    .text_color(t.text2)
                    .cursor_pointer()
                    .hover(|s| s.text_color(theme::calm().text))
                    .child(div().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().child(f.file.clone()))
                    .child(format!(":{span}"))
                    .child(ico("arrow-square-out", 12., t.text3))
                    .on_click(move |_, _, cx| cx.open_url(&url)),
            );
        }

        // The decision, at the bottom: what you do after reading the rest.
        let v = ws.verdicts.get(&f.index).copied();
        let mut decide = div().flex_none().p(px(14.)).border_t_1().border_color(t.line).flex().flex_col().gap(px(8.));
        if ws.posted() {
            decide = decide.child(div().font_family(theme::MONO).text_size(px(11.5)).text_color(t.text3).child("Posted. Decisions are spent."));
        } else if let Some(v) = v {
            decide = decide.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().size(px(8.)).rounded_full().bg(if v == Verdict::Accept { t.run } else { t.text3 }))
                    .child(div().text_size(px(13.)).child(if v == Verdict::Accept { "Accepted \u{2014} will be posted" } else { "Dismissed \u{2014} not sent" }))
                    .child(div().flex_1().min_w_0())
                    .child(text_button("rv-undo", "Undo".into(), t).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.decide(None, cx)))),
            );
        } else {
            decide = decide.child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        button("rv-accept", "Accept  A", Tone::Go, t)
                            .flex_1().min_w_0()
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.decide(Some(Verdict::Accept), cx))),
                    )
                    .child(
                        button("rv-dismiss", "Dismiss  X", Tone::Plain, t)
                            .flex_1().min_w_0()
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.decide(Some(Verdict::Dismiss), cx))),
                    ),
            );
        }
        if !ws.posted() && ws.editing.is_none() {
            decide = decide.child(
                button("rv-edit", "Edit the wording or severity", Tone::Plain, t)
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.start_edit(window, cx))),
            );
        }
        // Always, including after posting: arguing with the reviewer applies
        // to every finding, the unfixable ones most of all.
        decide = decide.child(
            button("rv-ask", if ws.waking { "Waking the reviewer\u{2026}" } else { "Ask the reviewer about this \u{2192}" }, Tone::Plain, t)
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.talk(cx))),
        );

        div()
            .w(px(344.))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .border_l_1()
            .border_color(t.line)
            .bg(t.box_bg)
            .child(
                div()
                    .flex_none()
                    .px(px(16.))
                    .py(px(10.))
                    .flex()
                    .justify_between()
                    .border_b_1()
                    .border_color(t.line)
                    .font_family(theme::MONO)
                    .text_size(px(10.5))
                    .text_color(t.text3)
                    .child(format!("FINDING {}", deck::pad(ws.active + 1)))
                    .child(div().text_color(severity_color(&sev, t)).child(sev.to_uppercase())),
            )
            .child(div().id("rv-detail").flex_1().min_w_0().min_h_0().overflow_y_scroll().child(body))
            .child(decide)
    }
}
