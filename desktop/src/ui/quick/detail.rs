// One session opened, on the same glass: a header with the way back, what
// you asked as a pane on the right, its last reply in the serif, the live
// line, an ask to answer, and a reply field at the bottom.

use super::*;
use crate::ui::conversation::spinner::Spinner;

/// The live line in two voices: the verb in words and, when it is running a
/// command, the command in mono ("Running" + "npm test -- table.spec.ts").
fn split_live(label: &str) -> (&str, Option<&str>) {
    for verb in ["Running", "Ran", "Testing", "Tested"] {
        if let Some(rest) = label.strip_prefix(verb).and_then(|r| r.strip_prefix(' ')) {
            let rest = rest.trim();
            if !rest.is_empty() {
                return (verb, Some(rest));
            }
        }
    }
    (label, None)
}

impl QuickPanel {
    pub(super) fn render_detail(&mut self, id: &str, cx: &mut Context<Self>) -> AnyElement {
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
        // (label, colour, set in mono): a clock is a number and reads in
        // mono, "Needs you" is a word.
        let status: Option<(String, Rgba, bool)> = match state {
            SessionState::AwaitingPermission => Some(("Needs you".into(), glass::ask(), false)),
            SessionState::Running => Some((
                clock::label(started, clock::now()).map(|c| format!("Working {c}")).unwrap_or_else(|| "Working".into()),
                glass::run(),
                true,
            )),
            _ => None,
        };
        // The caret sits where the list's magnifier does, the square and the
        // title where a row's do; its hit area reaches past the caret.
        let header = div()
            .flex_none()
            .h(px(HEADER_H))
            .pl(px(HEAD_X - 6.))
            .pr(px(HEAD_X))
            .flex()
            .items_center()
            .child(control(
                div()
                    .id("quick-back")
                    .flex_none()
                    .w(px(28.))
                    .h(px(32.))
                    .rounded(px(8.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(glass::pane()))
                    .on_click(cx.listener(|this, _, window, cx| this.back(window, cx)))
                    .child(svg().path(icon("caret-left")).size(px(16.)).text_color(glass::quiet())),
            ))
            .child(
                crate::ui::shell::tint::status_at(&format!("qd-{id}"), state, SQUARE, 8., 14., 11.)
                    .ml(px(6.))
                    .shadow(glass::square_rim()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .ml(px(12.))
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(glass::ink())
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(SharedString::from(f.title.clone())),
            )
            .when_some(status, |d, (label, color, mono)| {
                d.child(
                    div()
                        .flex_none()
                        .ml(px(12.))
                        .text_size(px(13.))
                        .when(mono, |d| d.font_family(theme::MONO).text_size(px(12.5)))
                        .text_color(color)
                        .child(label),
                )
            });

        // The conversation has the room the reply field leaves, and scrolls in it.
        let mut body = div().id("quick-body").flex_1().min_h_0().flex().flex_col().gap(px(14.)).px(px(24.)).pt(px(18.)).pb(px(6.)).overflow_y_scroll();
        if loading {
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .text_size(px(13.))
                    .text_color(glass::soft())
                    .child(Spinner::new("quick-load", rgba(0x0000001a), glass::quiet()).sized(12.))
                    .child("Opening\u{2026}"),
            );
        } else {
            if let Some(q) = f.asked.clone() {
                body = body.child(
                    div().flex().justify_end().child(
                        div()
                            .max_w(px(480.))
                            .px(px(13.))
                            .py(px(8.))
                            .rounded(px(14.))
                            .bg(glass::pane())
                            .shadow(glass::pane_shadow())
                            .text_size(px(13.5))
                            .line_height(px(16.))
                            .text_color(glass::ink())
                            .child(q),
                    ),
                );
            }
            if !f.reply.is_empty() {
                body = body.child(
                    div()
                        .font_family(theme::SERIF)
                        .text_size(px(16.5))
                        .line_height(px(26.))
                        .text_color(glass::ink())
                        .child(SharedString::from(f.reply.clone())),
                );
            } else if f.asked.is_none() {
                body = body.child(div().text_size(px(13.5)).text_color(glass::quiet()).child("Nothing said yet."));
            }
            // While an ask is waiting, its card says everything the live line would.
            if let Some(live) = f.live.clone().filter(|_| f.ask.is_none()) {
                let (verb, command) = split_live(&live);
                body = body.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(9.))
                        .text_size(px(13.))
                        .text_color(glass::soft())
                        .child(Spinner::new("quick-live", rgb(0xc9d7f7), glass::run()).sized(12.))
                        .child(SharedString::from(verb.to_string()))
                        .when_some(command, |d, c| {
                            d.child(
                                div()
                                    .min_w_0()
                                    .font_family(theme::MONO)
                                    .text_size(px(12.))
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .child(SharedString::from(c.to_string())),
                            )
                        }),
                );
            }
        }

        let ask = f.ask.clone().map(|a| self.render_ask(a, f.more_asks, cx));
        let sent = self.sent_at.is_some_and(|at| at.elapsed() < std::time::Duration::from_millis(1600));
        let composer = control(div())
            .flex_none()
            .mx(px(24.))
            .mt(px(14.))
            .mb(px(18.))
            .h(px(44.))
            .px(px(14.))
            .rounded(px(12.))
            .bg(glass::pane())
            .shadow(glass::pane_shadow())
            .flex()
            .items_center()
            .gap(px(10.))
            .child(div().flex_1().min_w_0().text_size(px(14.)).text_color(glass::ink()).child(self.reply.clone()))
            .when(sent, |d| {
                let ok = theme::calm().ok;
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .text_size(px(12.5))
                        .text_color(ok)
                        .child(svg().path(icon("check")).size(px(14.)).text_color(ok).with_animation(
                            "quick-sent",
                            motion::arrive(motion::QUICK),
                            |svg, p| {
                                let s = motion::lerp(0.55, 1., p);
                                svg.with_transformation(gpui::Transformation::scale(gpui::size(s, s)))
                            },
                        ))
                        .child(if state == SessionState::Running { "Queued" } else { "Sent" }),
                )
            });

        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(header)
            .child(div().flex_none().h(px(1.)).bg(glass::hairline()))
            .child(body)
            .children(ask)
            .child(composer)
            .into_any_element()
    }

    /// A permission ask, as a warm pane over the reply field, with its two answers.
    pub(super) fn render_ask(&mut self, a: QuickAsk, more: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = primary();
        let button = |id: &'static str, label: &'static str, keys: String, strong: bool| {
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
                .when(strong, |d| d.bg(theme::calm().accent).text_color(rgb(0xffffff)).hover(|s| s.opacity(0.9)))
                .when(!strong, |d| d.bg(glass::pane()).shadow(glass::pane_shadow()).text_color(glass::ink()).hover(|s| s.bg(rgb(0xffffff))))
                .child(label)
                .child(
                    div()
                        .font_family(theme::MONO)
                        .text_size(px(11.))
                        .when(strong, |d| d.text_color(rgb(0xf7d9cd)))
                        .when(!strong, |d| d.text_color(glass::faint()))
                        .child(keys),
                )
        };
        div()
            .flex_none()
            .mx(px(24.))
            .mt(px(8.))
            .p(px(14.))
            .rounded(px(14.))
            .bg(rgba(0xfff3e8d9))
            .shadow(glass::pane_shadow())
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(glass::ask())
                    .child(svg().path(icon("bell")).size(px(14.)).text_color(glass::ask()))
                    .child("Needs you")
                    .child(div().font_weight(FontWeight::NORMAL).font_family(theme::MONO).text_size(px(12.)).text_color(glass::quiet()).child(a.tool.clone()))
                    .when(more > 0, |d| {
                        d.child(div().ml_auto().font_weight(FontWeight::NORMAL).text_color(glass::quiet()).child(format!("+{more} more")))
                    }),
            )
            .child(div().text_size(px(14.5)).text_color(glass::ink()).child(a.title.clone()))
            .when_some(a.detail.clone(), |d, detail| {
                d.child(
                    div()
                        .px(px(10.))
                        .py(px(7.))
                        .rounded(px(9.))
                        .bg(rgba(0xffffffb3))
                        .font_family(theme::MONO)
                        .text_size(px(12.5))
                        .line_height(px(18.))
                        .text_color(glass::ink())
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

#[cfg(test)]
mod tests {
    use super::split_live;

    #[test]
    fn a_command_is_set_apart_from_its_verb() {
        assert_eq!(split_live("Running npm test -- table.spec.ts"), ("Running", Some("npm test -- table.spec.ts")));
        assert_eq!(split_live("Tested go test ./..."), ("Tested", Some("go test ./...")));
        assert_eq!(split_live("Writing the wrap-around test"), ("Writing the wrap-around test", None));
        // A verb alone, or one that only starts a longer word, is left whole.
        assert_eq!(split_live("Running"), ("Running", None));
        assert_eq!(split_live("Ranking the rows"), ("Ranking the rows", None));
    }
}
