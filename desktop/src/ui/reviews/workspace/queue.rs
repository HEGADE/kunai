// The left rail: where you are in the findings, and the areas that were
// checked and came back clean.

use super::*;

impl ReviewsView {
    pub(super) fn render_queue(&self, findings: &[ReviewFinding], t: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let ws = self.ws.as_ref().expect("workspace");
        let rail = div().id("rv-queue").flex_none().h_full().border_r_1().border_color(t.line).bg(t.sunk).overflow_y_scroll();
        if !ws.left_open {
            // Collapsed to numbered stubs, not to nothing: knowing where you
            // are in a fixed list survives at 44px.
            let mut stubs = div().w(px(46.)).py(px(8.)).flex().flex_col().items_center().gap(px(4.));
            for i in 0..findings.len() {
                let on = i == ws.active;
                stubs = stubs.child(
                    div()
                        .id(SharedString::from(format!("stub-{i}")))
                        .w(px(32.))
                        .py(px(5.))
                        .rounded(px(7.))
                        .flex()
                        .justify_center()
                        .font_family(theme::MONO)
                        .text_size(px(11.))
                        .cursor_pointer()
                        .text_color(if on { t.accent } else { t.text3 })
                        .when(on, |d| d.bg(theme::calm().box_bg))
                        .hover(|d| d.bg(theme::calm().box_bg))
                        .child(deck::pad(i + 1))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.go(i, cx))),
                );
            }
            return rail.child(stubs);
        }
        let mut rows = div().w(px(272.)).flex().flex_col().child(
            div()
                .px(px(12.))
                .py(px(10.))
                .flex()
                .justify_between()
                .border_b_1()
                .border_color(t.line)
                .font_family(theme::MONO)
                .text_size(px(10.5))
                .text_color(t.text3)
                .child("QUEUE")
                .child("J / K"),
        );
        for (i, f) in findings.iter().enumerate() {
            let on = i == ws.active;
            let v = ws.verdicts.get(&f.index).copied();
            let sev = deck::effective_severity(f, &ws.edits).to_string();
            let file = f.file.rsplit('/').next().unwrap_or(&f.file).to_string();
            let short = if f.short.is_empty() { deck::title_of(f, &ws.edits).to_string() } else { f.short.clone() };
            rows = rows.child(
                div()
                    .id(SharedString::from(format!("queue-{i}")))
                    .flex()
                    .gap(px(10.))
                    .pl(px(12.))
                    .pr(px(14.))
                    .py(px(12.))
                    .border_l_2()
                    .border_color(if on { t.accent } else { gpui::transparent_black().into() })
                    .when(on, |d| d.bg(theme::calm().box_bg))
                    .when(v.is_some(), |d| d.opacity(0.6))
                    .cursor_pointer()
                    .hover(|d| d.bg(theme::calm().box_bg))
                    .child(div().w(px(16.)).flex_none().font_family(theme::MONO).text_size(px(10.5)).text_color(t.text3).child(deck::pad(i + 1)))
                    .child(
                        div()
                            .flex_1().min_w_0()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(div().text_size(px(13.)).line_height(px(18.)).child(short))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .font_family(theme::MONO)
                                    .text_size(px(10.5))
                                    .child(div().text_color(tag_color(v, &sev, t)).child(tag_text(v, &sev)))
                                    .child(div().text_color(t.text3).child("|"))
                                    .child(div().min_w_0().text_color(t.text3).whitespace_nowrap().overflow_hidden().text_ellipsis().child(file)),
                            ),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.go(i, cx))),
            );
        }
        // Checked and clean: the half of a review that normally goes unsaid,
        // and the only thing that tells a thorough reviewer from one that
        // stopped looking.
        if let Some(clean) = ws.draft.as_ref().map(|d| d.clean.clone()).filter(|c| !c.is_empty()) {
            let mut box_ = div()
                .mt(px(8.))
                .px(px(12.))
                .py(px(10.))
                .border_t_1()
                .border_color(t.line)
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(div().font_family(theme::MONO).text_size(px(10.5)).text_color(t.text3).child("CHECKED \u{b7} CLEAN"));
            for c in clean {
                box_ = box_.child(
                    div()
                        .flex()
                        .gap(px(7.))
                        .text_size(px(12.))
                        .line_height(px(17.))
                        .text_color(t.text2)
                        .child(div().pt(px(1.)).child(ico("check", 12., t.ok)))
                        .child(div().flex_1().min_w_0().child(c)),
                );
            }
            rows = rows.child(box_);
        }
        rail.child(rows)
    }
}
