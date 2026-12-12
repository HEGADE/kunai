// One session opened, on the same frosted card as the list: one frame, no
// card inside it.
//
// Top to bottom, in the order it is read: a 52px header (the way back, the
// title and its project, and its state at the right), then the last thing
// you said as one small line, then the reply from its BEGINNING in the
// app's serif (reading.rs fades it out when it is longer than the room, with
// a way to read the rest in kunai), the live activity while a turn runs, an
// ask when there is one (ask.rs), the reply field, and one line of keys.

use super::brief::split_live;
use super::frame::footer_line;
use super::reading::{self, Reading};
use super::*;
use crate::ui::conversation::spinner::Spinner;

/// The most room the reply takes: nine lines of it.
const REPLY_ROOM: f32 = reading::LINE * 9.;
/// The body's inset above the first line, and under the reply.
const BODY_TOP: f32 = 16.;
const BODY_BOTTOM: f32 = 8.;
/// The "You" line and the gap under it.
const YOU_H: f32 = 18.;
const YOU_GAP: f32 = 12.;
/// "Read the rest in kunai", under a faded reply.
const MORE_H: f32 = 28.;
/// The live line while a turn runs.
const LIVE_H: f32 = 30.;
/// The reply field and the gap above it.
const FIELD_H: f32 = 46.;
const FIELD_GAP: f32 = 10.;
/// The field's inset from the card, so its text starts on the panel's edge.
pub(super) const FIELD_X: f32 = 10.;
/// The gap above the footer.
const FOOT_GAP: f32 = 2.;

/// The send button's arrow, white on ink.
fn send_button() -> gpui::Stateful<gpui::Div> {
    control(div().id("quick-send"))
        .flex_none()
        .size(px(34.))
        .rounded(px(10.))
        .bg(glass::ink())
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(|s| s.opacity(0.88))
        .active(|s| s.opacity(motion::press::DIM))
        .child(svg().path(icon("arrow-up")).size(px(16.)).text_color(crate::theme::pick(0xffffff, 0x000000)))
}

/// A footer hint that is also a button, for the mouse.
fn hint_button(id: &'static str, keys: &str, label: &'static str) -> gpui::Stateful<gpui::Div> {
    control(glass::hint(keys, label).id(id)).cursor_pointer().hover(|s| s.text_color(glass::ink()))
}

impl QuickPanel {
    /// The session view and how tall it is.
    pub(super) fn render_detail(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> (AnyElement, f32) {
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
        let rested = listed.as_ref().and_then(|s| s.last_ms);

        let live = f.live.clone().filter(|_| f.ask.is_none() && state == SessionState::Running);
        let ask = f.ask.clone().map(|a| self.render_ask(a, f.more_asks, cx));
        let ask_h = ask.as_ref().map(|(_, h)| *h + FIELD_GAP).unwrap_or(0.);
        let you_h = if f.asked.is_some() && !loading { YOU_H + YOU_GAP } else { 0. };
        let fixed = HEAD_H + 1. + BODY_TOP + you_h + BODY_BOTTOM + live.as_ref().map_or(0., |_| LIVE_H) + ask_h
            + FIELD_GAP + FIELD_H + FOOT_GAP + FOOTER_H;
        // The reply's room: nine lines, less if an ask needs the space.
        let room = REPLY_ROOM.min(MAX_H - fixed - MORE_H).max(reading::LINE * 3.);

        let (reply, reply_h) = self.render_reply(&f, loading, room, window, cx);
        let height = fixed + reply_h;

        let el = div()
            .size_full()
            .flex()
            .flex_col()
            .child(self.render_detail_header(&f, state, started, rested, cx))
            .child(div().flex_none().h(px(1.)).bg(glass::hairline()))
            .child(
                div()
                    .flex_none()
                    .px(px(EDGE))
                    .pt(px(BODY_TOP))
                    .pb(px(BODY_BOTTOM))
                    .flex()
                    .flex_col()
                    .when_some(f.asked.clone().filter(|_| !loading), |d, q| d.child(you_line(&q)))
                    .child(reply),
            )
            .children(live.map(|l| live_line(&l)))
            .children(ask.map(|(el, _)| el))
            .child(self.render_reply_field(id, state, cx))
            .child(self.render_detail_footer(id, state == SessionState::Running, cx))
            .into_any_element();
        (el, height)
    }

    /// The reply, from its beginning, in at most `room`: and how tall it
    /// came out, "Read the rest in kunai" included when it was cut.
    fn render_reply(&self, f: &QuickFocus, loading: bool, room: f32, window: &mut Window, cx: &mut Context<Self>) -> (AnyElement, f32) {
        if loading {
            let el = div()
                .h(px(reading::LINE))
                .flex()
                .items_center()
                .gap(px(9.))
                .text_size(px(13.))
                .text_color(glass::t3())
                .child(Spinner::new("quick-load", crate::theme::pick_a(0x3c32281f, 0xffffff1f), glass::t3()).sized(12.))
                .child("Opening\u{2026}");
            return (el.into_any_element(), reading::LINE);
        }
        if f.reply.trim().is_empty() {
            let el = div().h(px(reading::LINE)).flex().items_center().text_size(px(13.5)).text_color(glass::t3()).child("Nothing said yet.");
            return (el.into_any_element(), reading::LINE);
        }
        let r: Reading = reading::lay_out(&f.reply, PANEL_W - 2. * EDGE, window);
        if !r.overflows(room) {
            return (r.render(room), r.height);
        }
        let open_id = f.id.clone();
        let more = div().flex().h(px(MORE_H)).items_end().child(control(
            div()
                .id("quick-read-rest")
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(glass::clay())
                .cursor_pointer()
                .hover(|s| s.opacity(0.8))
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(QuickEvent::OpenInApp(open_id.clone()))))
                .child("Read the rest in kunai"),
        ));
        (div().flex().flex_col().child(r.render(room)).child(more).into_any_element(), room + MORE_H)
    }

    /// Back, the title and its project, and the state at the right.
    fn render_detail_header(
        &self,
        f: &QuickFocus,
        state: SessionState,
        started: Option<i64>,
        rested: Option<i64>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let now = clock::now();
        let status: AnyElement = match state {
            SessionState::AwaitingPermission => div()
                .flex()
                .items_center()
                .gap(px(5.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(glass::clay())
                .child(glass::ask_dot(7.))
                .child("Needs you")
                .into_any_element(),
            SessionState::Running => div()
                .flex()
                .items_center()
                .gap(px(7.))
                .child(Spinner::new("quick-head-spin", rgba(0x2f6fdb47), glass::blue()).sized(10.))
                .child("Working")
                .children(clock::label(started, now).map(|c| div().font_family(theme::MONO).text_size(px(11.5)).child(c)))
                .into_any_element(),
            _ => {
                let ago = rested.map(|t| crate::api::sidebar::short_ago(now - t)).filter(|a| !a.is_empty());
                div()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .child(div().size(px(7.)).rounded_full().bg(glass::green()))
                    .child(match ago {
                        Some(a) => format!("Idle \u{b7} {a}"),
                        None => "Idle".into(),
                    })
                    .into_any_element()
            }
        };
        div()
            .flex_none()
            .h(px(HEAD_H))
            // The caret's box is 28 wide around an 18px glyph, so the glyph
            // itself lands on the panel's left edge.
            .pl(px(EDGE - 5.))
            .pr(px(EDGE))
            .flex()
            .items_center()
            .gap(px(7.))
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
                    .hover(|s| s.bg(glass::chip()))
                    .on_click(cx.listener(|this, _, window, cx| this.back(window, cx)))
                    .child(svg().path(icon("caret-left")).size(px(SLOT)).text_color(glass::t2())),
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_baseline()
                    .gap(px(8.))
                    .text_size(px(15.))
                    .child(
                        div()
                            .min_w_0()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(glass::ink())
                            .truncate()
                            .child(SharedString::from(f.title.clone())),
                    )
                    .when_some(f.project.clone().filter(|p| *p != f.title), |d, p| d.child(div().flex_none().text_color(glass::t3()).child(p))),
            )
            .child(div().flex_none().text_size(px(12.5)).text_color(glass::t2()).child(status))
            .into_any_element()
    }

    /// The reply field: one box, a round send button inside it on the
    /// right. "Sent" (or "Queued", mid-turn) answers a send for a moment.
    fn render_reply_field(&self, _id: &str, state: SessionState, cx: &mut Context<Self>) -> AnyElement {
        let sent = self.sent_at.is_some_and(|at| at.elapsed() < std::time::Duration::from_millis(1600));
        control(div())
            .flex_none()
            .mx(px(FIELD_X))
            .mt(px(FIELD_GAP))
            .h(px(FIELD_H))
            .pl(px(EDGE - FIELD_X))
            .pr(px(6.))
            .rounded(px(13.))
            .bg(glass::field())
            .shadow(glass::field_edge())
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
            })
            .child(send_button().on_click(cx.listener(|this, _, _, cx| this.send_reply(cx))))
            .into_any_element()
    }

    /// One line of keys: Escape to go back on the left; on the right Stop
    /// while a turn runs, and Open in kunai. Each is also a button.
    fn render_detail_footer(&self, id: &str, running: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = primary();
        let stop_id = id.to_string();
        let open_id = id.to_string();
        footer_line()
            .mt(px(FOOT_GAP))
            .child(hint_button("quick-esc", "esc", "Back").on_click(cx.listener(|this, _, window, cx| this.back(window, cx))))
            .child(div().flex_1())
            .when(running, |d| {
                d.child(
                    hint_button("quick-stop", &format!("{p}."), "Stop")
                        .on_click(cx.listener(move |_, _, _, cx| cx.emit(QuickEvent::Stop(stop_id.clone())))),
                )
            })
            .child(
                hint_button("quick-open", &format!("{p}\u{21b5}"), "Open in kunai")
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(QuickEvent::OpenInApp(open_id.clone())))),
            )
            .into_any_element()
    }
}

/// The last thing you said, as one small line under a "YOU" label.
fn you_line(q: &str) -> AnyElement {
    let one = q.split_whitespace().collect::<Vec<_>>().join(" ");
    div()
        .flex_none()
        .h(px(YOU_H))
        .mb(px(YOU_GAP))
        .flex()
        .items_baseline()
        .gap(px(10.))
        .child(div().flex_none().text_size(px(11.)).font_weight(FontWeight::MEDIUM).text_color(glass::t3()).child("YOU"))
        .child(div().min_w_0().truncate().text_size(px(13.)).text_color(glass::t2()).child(SharedString::from(one)))
        .into_any_element()
}

/// The live activity as one quiet line: a spinner, the verb, and what it is
/// acting on in mono, cut in the middle so both ends show.
fn live_line(label: &str) -> AnyElement {
    let (verb, target) = split_live(label);
    div()
        .flex_none()
        .h(px(LIVE_H))
        .px(px(EDGE))
        .flex()
        .items_center()
        .gap(px(SLOT_GAP))
        .text_size(px(13.))
        .text_color(glass::blue())
        .child(div().flex_none().size(px(SLOT)).flex().items_center().justify_center().child(Spinner::new("quick-live", rgba(0x2f6fdb47), glass::blue()).sized(12.)))
        .child(div().flex_none().child(SharedString::from(verb)))
        .when_some(target, |d, c| {
            d.child(div().min_w_0().font_family(theme::MONO).text_size(px(12.)).text_color(glass::t3()).truncate().child(SharedString::from(c)))
        })
        .into_any_element()
}
