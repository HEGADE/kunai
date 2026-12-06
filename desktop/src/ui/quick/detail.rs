// One session opened. The frosted window stays as the edge, and the session
// is read off a solid canvas card inside it, so every word is ink on light at
// the contrast the rest of the app reads at.
//
// Top to bottom, in the order it is read: a 44px header (the way back, the
// title, its project, and its state as the sidebar names a live row), then
// what you last asked as a short quote (a pasted log is clamped, with a way
// to see all of it), the reply in the app's reply type at a size that fits a
// paragraph, the live activity as one quiet line, an ask when there is one
// (ask.rs), and the reply field. Under the field, only the actions that apply.

use super::ask::{Tone, action_button};
use super::brief::{clamp_lines, split_live};
use super::*;
use crate::ui::conversation::markdown;
use crate::ui::conversation::spinner::Spinner;

/// The canvas card's inset from the frosted edge.
const CARD_INSET: f32 = 8.;
const DETAIL_HEAD_H: f32 = 44.;
/// The quote of what you asked: lines shown before "Show all", and how many
/// characters a line holds at 13px across the card.
const ASKED_LINES: usize = 3;
const ASKED_COLS: usize = 92;
/// The reply, a step under the conversation's 17px so a paragraph fits.
const REPLY_SIZE: f32 = 15.;
const REPLY_LINE: f32 = 24.;

/// The composer's soft shadow, so the reply field reads as the same box.
fn box_shadow() -> Vec<BoxShadow> {
    vec![
        BoxShadow { color: hsla(40. / 360., 0.33, 0.18, 0.04), offset: point(px(0.), px(1.)), blur_radius: px(2.), spread_radius: px(0.), inset: false },
        BoxShadow { color: hsla(40. / 360., 0.33, 0.18, 0.07), offset: point(px(0.), px(4.)), blur_radius: px(14.), spread_radius: px(0.), inset: false },
    ]
}

impl QuickPanel {
    pub(super) fn render_detail(&mut self, id: &str, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::calm();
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

        let card = div()
            .flex_1()
            .min_h_0()
            .m(px(CARD_INSET))
            .rounded(px(RADIUS - CARD_INSET))
            .bg(rgba(0xfaf9f6f5))
            .border_1()
            .border_color(t.line)
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(self.render_detail_header(&f, state, started, cx))
            .child(div().flex_none().h(px(1.)).bg(t.line))
            .child(self.render_detail_body(&f, loading, cx))
            .children(f.ask.clone().map(|a| self.render_ask(a, f.more_asks, cx)))
            .child(self.render_reply_field(state))
            .child(self.render_detail_actions(id, state == SessionState::Running, cx));
        div().flex_1().min_h_0().flex().flex_col().child(card).into_any_element()
    }

    /// Back, the title and its project, and the state as the sidebar says it.
    fn render_detail_header(&self, f: &QuickFocus, state: SessionState, started: Option<i64>, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::calm();
        let status: Option<(String, Rgba, FontWeight)> = match state {
            SessionState::AwaitingPermission => Some(("Needs you".into(), t.ask, FontWeight::MEDIUM)),
            SessionState::Running => Some((
                clock::label(started, clock::now()).map(|c| format!("Working {c}")).unwrap_or_else(|| "Working".into()),
                t.run,
                FontWeight::NORMAL,
            )),
            _ => None,
        };
        div()
            .flex_none()
            .h(px(DETAIL_HEAD_H))
            .pl(px(8.))
            .pr(px(16.))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(control(
                div()
                    .id("quick-back")
                    .flex_none()
                    .size(px(28.))
                    .rounded(px(7.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::calm().sunk))
                    .on_click(cx.listener(|this, _, window, cx| this.back(window, cx)))
                    .child(svg().path(icon("caret-left")).size(px(15.)).text_color(t.text2)),
            ))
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
                            .text_size(px(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text)
                            .truncate()
                            .child(SharedString::from(f.title.clone())),
                    )
                    .when_some(f.project.clone().filter(|p| *p != f.title), |d, p| {
                        d.child(div().flex_none().text_size(px(13.)).text_color(t.text3).child(p))
                    }),
            )
            .when_some(status, |d, (label, color, weight)| {
                d.child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_size(px(12.5))
                        .font_weight(weight)
                        .text_color(color)
                        .child(div().size(px(6.)).rounded_full().bg(color))
                        .child(label),
                )
            })
            .into_any_element()
    }

    /// What you asked, the reply, and the live line, scrolling in the room
    /// the field leaves.
    fn render_detail_body(&self, f: &QuickFocus, loading: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::calm();
        let mut body = div().id("quick-body").flex_1().min_h_0().flex().flex_col().gap(px(14.)).px(px(22.)).pt(px(16.)).pb(px(12.)).overflow_y_scroll();
        if loading {
            return body
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(9.))
                        .text_size(px(13.))
                        .text_color(t.text3)
                        .child(Spinner::new("quick-load", t.sunk, t.text3).sized(12.))
                        .child("Opening\u{2026}"),
                )
                .into_any_element();
        }
        if let Some(q) = f.asked.clone() {
            body = body.child(self.render_asked(&q, cx));
        }
        if !f.reply.trim().is_empty() {
            // The conversation's markdown, set a step smaller. Selection and
            // copy buttons are the app's job; a picture is named by its alt.
            let sel: crate::ui::conversation::select::SelHandle = Default::default();
            let image = |_: &str, alt: &str| div().text_color(theme::calm().text3).child(alt.to_string()).into_any_element();
            let copy = |_: ElementId, _: String| div().into_any_element();
            let mcx = markdown::MdCx { scope: 9_000, sel: &sel, image: &image, copy: &copy };
            body = body.child(markdown::render_sized(&markdown::parse(&f.reply), &mcx, REPLY_SIZE, REPLY_LINE));
        } else if f.asked.is_none() {
            body = body.child(div().text_size(px(13.5)).text_color(t.text3).child("Nothing said yet."));
        }
        // While an ask is waiting, its card says everything the live line would.
        if let Some(live) = f.live.clone().filter(|_| f.ask.is_none()) {
            body = body.child(live_line(&live));
        }
        body.into_any_element()
    }

    /// The last thing you asked, as a quote: a rule down its left, in the
    /// secondary ink, clamped to a few lines with a quiet way to see it all.
    fn render_asked(&self, q: &str, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::calm();
        let open = self.asked_open;
        let (shown, cut) = if open { (q.trim().to_string(), true) } else { clamp_lines(q, ASKED_LINES, ASKED_COLS) };
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .pl(px(12.))
            .border_l_2()
            .border_color(t.line_strong)
            .child(
                div()
                    .text_size(px(13.))
                    .line_height(px(19.))
                    .text_color(t.text2)
                    .when(!open, |d| d.line_clamp(ASKED_LINES))
                    .child(SharedString::from(shown)),
            )
            .when(cut, |d| {
                d.child(
                    div().flex().child(control(
                        div()
                            .id("quick-asked-all")
                            .text_size(px(12.))
                            .text_color(t.text3)
                            .cursor_pointer()
                            .hover(|s| s.text_color(theme::calm().text))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.asked_open = !this.asked_open;
                                cx.notify();
                            }))
                            .child(if open { "Show less" } else { "Show all" }),
                    )),
                )
            })
            .into_any_element()
    }

    /// The reply field, in the composer's box: white, a hairline, its soft
    /// shadow. "Sent" (or "Queued", mid-turn) answers a send for a moment.
    fn render_reply_field(&self, state: SessionState) -> AnyElement {
        let t = theme::calm();
        let sent = self.sent_at.is_some_and(|at| at.elapsed() < std::time::Duration::from_millis(1600));
        control(div())
            .flex_none()
            .mx(px(14.))
            .mt(px(6.))
            .h(px(44.))
            .pl(px(14.))
            .pr(px(10.))
            .rounded(px(14.))
            .bg(t.box_bg)
            .border_1()
            .border_color(t.line)
            .shadow(box_shadow())
            .flex()
            .items_center()
            .gap(px(10.))
            .child(div().flex_1().min_w_0().text_size(px(14.)).text_color(t.text).child(self.reply.clone()))
            .when(sent, |d| {
                let ok = t.ok;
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
            })
            .when(!sent, |d| d.child(glass::kbd("\u{21b5}")))
            .into_any_element()
    }

    /// Under the field: Esc to go back on the left; on the right Stop while a
    /// turn runs, and Open in kunai. Nothing that does not apply is shown.
    fn render_detail_actions(&self, id: &str, running: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::calm();
        let p = primary();
        let stop_id = id.to_string();
        let open_id = id.to_string();
        div()
            .flex_none()
            .h(px(44.))
            .px(px(14.))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(12.))
                    .text_color(t.text3)
                    .child(glass::kbd("esc"))
                    .child("Back"),
            )
            .child(div().flex_1())
            .when(running, |d| {
                d.child(
                    action_button("quick-stop", "Stop", format!("{p}."), Tone::Secondary)
                        .on_click(cx.listener(move |_, _, _, cx| cx.emit(QuickEvent::Stop(stop_id.clone())))),
                )
            })
            .child(
                action_button("quick-open", "Open in kunai", format!("{p}\u{21b5}"), Tone::Quiet)
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(QuickEvent::OpenInApp(open_id.clone())))),
            )
            .into_any_element()
    }
}

/// The live activity as one quiet line: a spinner, the verb, and what it is
/// acting on in mono, cut in the middle so both ends show.
fn live_line(label: &str) -> AnyElement {
    let t = theme::calm();
    let (verb, target) = split_live(label);
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .text_size(px(13.))
        .text_color(t.text2)
        .child(Spinner::new("quick-live", t.run_soft, t.run).sized(12.))
        .child(div().flex_none().child(SharedString::from(verb)))
        .when_some(target, |d, c| {
            d.child(div().min_w_0().font_family(theme::MONO).text_size(px(12.)).text_color(t.text3).truncate().child(SharedString::from(c)))
        })
        .into_any_element()
}
