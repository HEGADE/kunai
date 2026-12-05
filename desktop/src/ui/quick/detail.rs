// One session opened: what you asked, its last reply, what it is doing now,
// an ask to answer, and a field to reply in.

use super::*;

impl QuickPanel {
    pub(super) fn render_detail(&mut self, id: &str, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let listed = self.sessions.iter().find(|s| s.id == id).cloned();
        let f = self.focus.clone().unwrap_or_else(|| QuickFocus {
            id: id.to_string(),
            title: listed.as_ref().map(|s| s.title.clone()).unwrap_or_default(),
            project: listed.as_ref().and_then(|s| s.project.clone()),
            state: listed.as_ref().map(|s| s.state),
            ..Default::default()
        });
        let loading = self.focus.is_none();
        let state = f.state.unwrap_or(SessionState::Idle);
        // Until the session's own connection answers, the list's start time
        // keeps the clock going rather than blanking it.
        let started = f.started_ms.or(listed.as_ref().and_then(|s| s.started_ms));
        let status: Option<(String, Rgba)> = match state {
            SessionState::AwaitingPermission => Some(("Needs you".into(), t.ask)),
            SessionState::Running => Some((
                clock::label(started, clock::now()).map(|c| format!("Working {c}")).unwrap_or_else(|| "Working".into()),
                t.run,
            )),
            _ => None,
        };
        let header = div()
            .flex_none()
            .h(px(HEADER_H))
            .pl(px(14.))
            .pr(px(22.))
            .flex()
            .items_center()
            .gap(px(12.))
            .child(control(
                div()
                    .id("quick-back")
                    .size(px(32.))
                    .rounded(px(9.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::calm().sunk))
                    .on_click(cx.listener(|this, _, window, cx| this.back(window, cx)))
                    .child(svg().path(icon("caret-left")).size(px(16.)).text_color(t.text2)),
            ))
            .child(crate::ui::shell::tint::status(&format!("qd-{id}"), state))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_baseline()
                    .gap(px(8.))
                    .child(
                        div()
                            .min_w_0()
                            .text_size(px(15.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(SharedString::from(f.title.clone())),
                    )
                    .when_some(f.project.clone(), |d, p| d.child(div().flex_none().font_family(theme::MONO).text_size(px(11.5)).text_color(t.text3).child(p))),
            )
            .when_some(status, |d, (label, color)| d.child(div().flex_none().font_family(theme::MONO).text_size(px(12.)).text_color(color).child(label)));

        // The reply has the rest of the panel, and scrolls within it.
        let mut body = div().id("quick-body").flex_1().min_h_0().flex().flex_col().gap(px(16.)).px(px(26.)).py(px(20.)).overflow_y_scroll();
        if loading {
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(13.))
                    .text_color(t.text3)
                    .child(crate::ui::conversation::spinner::Spinner::new("quick-load", t.line, t.text3))
                    .child("Opening\u{2026}"),
            );
        } else {
            if let Some(q) = f.asked.clone() {
                body = body.child(
                    div().flex().justify_end().child(
                        div()
                            .max_w(px(460.))
                            .px(px(13.))
                            .py(px(8.))
                            .rounded(px(14.))
                            .bg(t.me_bg)
                            .text_size(px(13.5))
                            .line_height(px(20.))
                            .text_color(t.text)
                            .child(q),
                    ),
                );
            }
            if !f.reply.is_empty() {
                body = body.child(
                    div()
                        .font_family(theme::SERIF)
                        .text_size(px(17.))
                        .line_height(px(27.))
                        .text_color(t.text)
                        .child(SharedString::from(f.reply.clone())),
                );
            } else if f.asked.is_none() {
                body = body.child(div().text_size(px(13.5)).text_color(t.text3).child("Nothing said yet."));
            }
            // While an ask is waiting, its card says everything the live line would.
            if let Some(live) = f.live.clone().filter(|_| f.ask.is_none()) {
                body = body.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_size(px(13.))
                        .text_color(t.text2)
                        .child(crate::ui::conversation::spinner::Spinner::new("quick-live", t.run_soft, t.run))
                        .child(live),
                );
            }
        }

        let ask = f.ask.clone().map(|a| self.render_ask(a, f.more_asks, t, cx));
        let sent = self.sent_at.is_some_and(|at| at.elapsed() < std::time::Duration::from_millis(1600));
        let composer = control(div())
            .flex_none()
            .mx(px(16.))
            .mb(px(14.))
            .h(px(48.))
            .px(px(16.))
            .rounded(px(14.))
            .bg(t.box_bg)
            .border_1()
            .border_color(t.line_strong)
            .flex()
            .items_center()
            .gap(px(10.))
            .child(div().flex_1().min_w_0().text_size(px(14.)).child(self.reply.clone()))
            .child(if sent {
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .text_size(px(12.5))
                    .text_color(t.ok)
                    .child(
                        svg().path(icon("check")).size(px(14.)).text_color(t.ok).with_animation(
                            "quick-sent",
                            motion::arrive(motion::QUICK),
                            |svg, p| {
                                let s = motion::lerp(0.55, 1., p);
                                svg.with_transformation(gpui::Transformation::scale(gpui::size(s, s)))
                            },
                        ),
                    )
                    .child(if state == SessionState::Running { "Queued" } else { "Sent" })
                    .into_any_element()
            } else {
                // Enter is named in the footer's pill.
                div().into_any_element()
            });

        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(header)
            .child(div().mx(px(LIST_X + ROW_X)).h(px(1.)).bg(t.line))
            .child(body)
            .children(ask)
            .child(composer)
            .into_any_element()
    }

    pub(super) fn render_ask(&mut self, a: QuickAsk, more: usize, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let p = primary();
        let button = |id: &'static str, label: &'static str, keys: String, primary_btn: bool| {
            control(div().id(id))
                .h(px(32.))
                .pl(px(12.))
                .pr(px(8.))
                .rounded(px(10.))
                .flex()
                .items_center()
                .gap(px(8.))
                .cursor_pointer()
                .text_size(px(13.5))
                .font_weight(FontWeight::MEDIUM)
                .when(primary_btn, |d| d.bg(theme::calm().accent).text_color(rgb(0xffffff)).hover(|s| s.opacity(0.9)))
                .when(!primary_btn, |d| {
                    d.bg(theme::calm().box_bg).border_1().border_color(theme::calm().line_strong).hover(|s| s.bg(theme::calm().sunk))
                })
                .child(label)
                .child(
                    div()
                        .font_family(theme::MONO)
                        .text_size(px(11.))
                        .when(primary_btn, |d| d.text_color(rgb(0xf7d9cd)))
                        .when(!primary_btn, |d| d.text_color(theme::calm().text3))
                        .child(keys),
                )
        };
        div()
            .flex_none()
            .mx(px(16.))
            .mb(px(12.))
            .p(px(14.))
            .rounded(px(14.))
            .bg(rgb(0xfdf3e6))
            .border_1()
            .border_color(rgb(0xf1d6b0))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.ask)
                    .child(svg().path(icon("shield-warning-fill")).size(px(15.)).text_color(t.ask))
                    .child("Needs you")
                    .child(div().font_weight(FontWeight::NORMAL).font_family(theme::MONO).text_color(t.text3).child(a.tool.clone()))
                    .when(more > 0, |d| d.child(div().ml_auto().font_weight(FontWeight::NORMAL).text_color(t.text3).child(format!("+{more} more")))),
            )
            .child(div().text_size(px(14.5)).text_color(t.text).child(a.title.clone()))
            .when_some(a.detail.clone(), |d, detail| {
                d.child(
                    div()
                        .px(px(10.))
                        .py(px(7.))
                        .rounded(px(9.))
                        .bg(t.box_bg)
                        .border_1()
                        .border_color(rgb(0xf1d6b0))
                        .font_family(theme::MONO)
                        .text_size(px(12.5))
                        .line_height(px(18.))
                        .child(detail),
                )
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(button("quick-deny", "Deny", format!("{p}N"), false).on_click(cx.listener(|this, _, _, cx| this.answer(false, cx))))
                    .child(button("quick-allow", "Allow", format!("{p}Y"), true).on_click(cx.listener(|this, _, _, cx| this.answer(true, cx)))),
            )
            .with_animation(ElementId::Name(format!("ask-{}", a.id).into()), motion::arrive(motion::SETTLE), |d, p| {
                d.opacity(p).relative().top(px(motion::travel::RISE * (1. - p)))
            })
            .into_any_element()
    }
}
