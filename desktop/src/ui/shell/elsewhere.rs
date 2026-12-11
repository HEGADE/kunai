// A conversation open here and in a terminal at the same time (the server's
// elsewhere.go). Two `claude` processes on one conversation both write its one
// transcript and drift apart in silence, so kunai says so and offers the way
// out, inline rather than as a dialog:
//
// - Resuming one a terminal still has open: the server refuses, nothing
//   starts, and a card above the composer offers a copy (a fork that never
//   writes the original), "open anyway", or cancel.
// - A terminal opening one kunai is driving: the session holds its prompts and
//   a banner above the composer offers to continue as a copy, or to dismiss.

use super::sidebar::ico;
use super::{Shell, now_ms, toast};
use crate::api::rest::OpenElsewhere;
use crate::api::wire::{CreateSession, Elsewhere};
use crate::theme;
use crate::ui::motion;
use gpui::{AnyElement, ClickEvent, Context, FontWeight, IntoElement, SharedString, div, prelude::*, px};

/// A resume the server refused, kept so the card can ask it again.
pub(super) struct ResumeAsk {
    machine: String,
    body: CreateSession,
    elsewhere: Elsewhere,
    /// When that process was last active, on this device's clock; 0 unknown.
    at_ms: i64,
}

/// What the person chose on the resume card.
#[derive(Clone, Copy)]
enum Choice {
    Copy,
    Anyway,
}

impl Shell {
    /// The resume was refused because the conversation is open elsewhere:
    /// keep what was asked and show the card.
    pub(super) fn ask_open_elsewhere(&mut self, machine: String, body: CreateSession, refused: &OpenElsewhere, cx: &mut Context<Self>) {
        let e = refused.elsewhere.clone();
        let at_ms = if e.ago_ms > 0 { now_ms() - e.ago_ms } else { 0 };
        self.resume_ask = Some(ResumeAsk { machine, body, elsewhere: e, at_ms });
        cx.notify();
    }

    /// Asks again the way the person chose. The server decides nothing new:
    /// a copy is a fork of the same conversation, "anyway" skips the check.
    fn answer_resume_ask(&mut self, choice: Choice, cx: &mut Context<Self>) {
        let Some(ask) = self.resume_ask.take() else { return };
        let mut body = ask.body;
        body.check_elsewhere = false;
        match choice {
            Choice::Copy => body.fork = true,
            Choice::Anyway => body.ignore_elsewhere = true,
        }
        self.create(ask.machine, body, None, None, cx);
    }

    /// The resume card, while a refused resume waits for an answer.
    pub(super) fn render_resume_ask(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = theme::calm();
        let ask = self.resume_ask.as_ref()?;
        let title = ask.body.title.clone();
        let sentence = resume_sentence(&ask.elsewhere, ask.at_ms, now_ms());

        let card = card()
            .child(head(&ask.elsewhere, if title.is_empty() { None } else { Some(title) }))
            .child(div().text_size(px(14.)).text_color(t.text).child(sentence))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .child(btn("ea-copy", "Open a copy", None, true).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.answer_resume_ask(Choice::Copy, cx)
                    })))
                    .child(btn("ea-anyway", "Open anyway", Some("I've closed it there"), false).on_click(cx.listener(
                        |this, _: &ClickEvent, _, cx| this.answer_resume_ask(Choice::Anyway, cx),
                    )))
                    .child(btn("ea-cancel", "Cancel", None, false).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.resume_ask = None;
                        cx.notify();
                    }))),
            );
        Some(wrap("ea-in", card))
    }

    /// The banner on a session holding its prompts because the conversation
    /// is open elsewhere too.
    pub(super) fn render_elsewhere_banner(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = theme::calm();
        let open = self.open.as_ref()?;
        let (e, _) = open.chat.elsewhere.clone()?;
        let busy = self.forking.as_deref() == Some(open.id.as_str());
        let card = card()
            .child(head(&e, None))
            .child(div().text_size(px(14.)).text_color(t.text).child(banner_sentence(&e)))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        btn("eb-copy", if busy { "Making a copy\u{2026}" } else { "Continue as a copy" }, None, true)
                            .when(!busy, |d| d.on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.fork_open(cx)))),
                    )
                    .child(btn("eb-dismiss", "Dismiss", None, false).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.dismiss_elsewhere(cx)
                    }))),
            );
        Some(wrap("eb-in", card))
    }

    /// "Continue as a copy": the server replaces the session with a fork under
    /// a new id and moves what it held there; the view follows, and the old
    /// tab goes, since its session has ended.
    fn fork_open(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.open.as_ref().map(|o| o.id.clone()) else { return };
        if self.forking.is_some() {
            return;
        }
        self.forking = Some(id.clone());
        cx.notify();
        let machine = self.machine_of(&id);
        let q = id.clone();
        self.call_for(&id.clone(), cx, move |c| c.fork_session(&q), move |this, res, cx| {
            this.forking = None;
            match res {
                Ok(mut meta) => {
                    meta.machine = machine;
                    let new = meta.id.clone();
                    if !this.live.iter().any(|m| m.id == new) {
                        this.live.push(meta);
                    }
                    this.open_session(&new, cx);
                    this.close_tab(&id, cx);
                    this.kick_all();
                }
                Err(e) => toast::error(cx, "Could not continue as a copy", Some(format!("{e:#}"))),
            }
        });
    }

    /// "Dismiss": carry on here. The banner goes at once; the server's release
    /// confirms it, and anything held runs.
    fn dismiss_elsewhere(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.open.as_ref().map(|o| o.id.clone()) else { return };
        if let Some(open) = self.open.as_mut() {
            open.chat.elsewhere = None;
        }
        cx.notify();
        let q = id.clone();
        self.call_for(&id, cx, move |c| c.dismiss_elsewhere(&q), |_, res, cx| {
            if let Err(e) = res {
                toast::error(cx, "Could not dismiss it", Some(format!("{e:#}")));
            }
        });
    }
}

/// Where the other process is, as a sentence fragment.
fn where_open(e: &Elsewhere) -> &'static str {
    if e.terminal { "in a terminal" } else { "in another Claude Code process" }
}

/// "This conversation is open in a terminal (active 12s ago)."
pub(crate) fn resume_sentence(e: &Elsewhere, at_ms: i64, now: i64) -> String {
    match active_ago(at_ms, now) {
        Some(ago) => format!("This conversation is open {} (active {ago}).", where_open(e)),
        None => format!("This conversation is open {}.", where_open(e)),
    }
}

/// The banner's sentence on a session holding its prompts.
pub(crate) fn banner_sentence(e: &Elsewhere) -> String {
    format!("This conversation is also open {}. Messages from here and there will diverge.", where_open(e))
}

/// "12s ago", "4m ago", "2h ago"; None when the time is unknown.
fn active_ago(at_ms: i64, now: i64) -> Option<String> {
    if at_ms <= 0 {
        return None;
    }
    let s = ((now - at_ms) / 1000).max(0);
    Some(if s < 60 {
        format!("{s}s ago")
    } else if s < 3600 {
        format!("{}m ago", s / 60)
    } else if s < 86_400 {
        format!("{}h ago", s / 3600)
    } else {
        format!("{}d ago", s / 86_400)
    })
}

/// The card: the permission ask's warm wash, since this too is a decision
/// waiting on the person.
fn card() -> gpui::Div {
    let t = theme::calm();
    div().flex().flex_col().gap(px(10.)).p(px(16.)).rounded(px(16.)).bg(t.ask_bg).border_1().border_color(t.ask_line)
}

/// The card's head: what holds it, and which conversation when that is not
/// the one on screen.
fn head(e: &Elsewhere, title: Option<String>) -> gpui::Div {
    let t = theme::calm();
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .text_size(px(12.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(t.ask)
        .child(ico("terminal-window", 15., t.ask))
        .child(if e.terminal { "Open in a terminal" } else { "Open elsewhere" })
        .when_some(title, |d, title| {
            d.child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .font_weight(FontWeight::NORMAL)
                    .text_color(t.text3)
                    .child(SharedString::from(title)),
            )
        })
}

/// A button, with an optional quieter line under its label.
fn btn(id: &'static str, label: &'static str, sub: Option<&'static str>, primary: bool) -> gpui::Stateful<gpui::Div> {
    let t = theme::calm();
    div()
        .id(id)
        .min_h(px(32.))
        .py(px(5.))
        .px(px(14.))
        .rounded(px(10.))
        .flex()
        .flex_col()
        .justify_center()
        .cursor_pointer()
        .text_size(px(13.5))
        .font_weight(FontWeight::MEDIUM)
        .when(primary, |d| d.bg(t.accent).text_color(t.on_accent).hover(|s| s.opacity(0.9)))
        .when(!primary, |d| d.bg(t.box_bg).border_1().border_color(t.line_strong).text_color(t.text).hover(|s| s.bg(theme::calm().sunk)))
        .child(label)
        .when_some(sub, |d, sub| {
            d.child(div().text_size(px(11.5)).font_weight(FontWeight::NORMAL).text_color(t.text3).child(sub))
        })
        .active(|s| s.opacity(motion::press::DIM))
}

/// Inset like the composer's own box and settled in the way a card in the
/// conversation arrives.
fn wrap(id: &'static str, card: gpui::Div) -> AnyElement {
    let card = motion::appear(id, card, motion::travel::RISE, motion::SETTLE);
    div().px(px(COMPOSER_INSET)).pb(px(10.)).child(card).into_any_element()
}

/// The composer draws its box inside this much side padding (previews.rs).
const COMPOSER_INSET: f32 = 28.;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_resume_card_says_where_and_how_recently() {
        let term = Elsewhere { terminal: true, pid: 1, ago_ms: 0 };
        assert_eq!(resume_sentence(&term, 1_000, 13_000), "This conversation is open in a terminal (active 12s ago).");
        assert_eq!(resume_sentence(&term, 0, 13_000), "This conversation is open in a terminal.");
        let other = Elsewhere::default();
        assert_eq!(resume_sentence(&other, 0, 0), "This conversation is open in another Claude Code process.");
        assert_eq!(resume_sentence(&term, 1, 1 + 5 * 60_000), "This conversation is open in a terminal (active 5m ago).");
    }

    #[test]
    fn the_banner_says_the_two_will_diverge() {
        assert_eq!(
            banner_sentence(&Elsewhere { terminal: true, ..Default::default() }),
            "This conversation is also open in a terminal. Messages from here and there will diverge."
        );
        assert!(banner_sentence(&Elsewhere::default()).contains("another Claude Code process"));
    }

    // Asking again must never carry the check AND a choice: a copy forks, and
    // "anyway" skips the check; the rest of what was asked is kept.
    #[test]
    fn a_retry_carries_exactly_the_choice() {
        let body = CreateSession { cwd: "/a".into(), resume: "r1".into(), check_elsewhere: true, ..Default::default() };
        let v = serde_json::to_value(&body).unwrap();
        assert_eq!(v["check_elsewhere"], true);
        assert!(v.get("fork").is_none() && v.get("ignore_elsewhere").is_none(), "false flags stay off the wire: {v}");
        let mut copy = body.clone();
        copy.check_elsewhere = false;
        copy.fork = true;
        let v = serde_json::to_value(&copy).unwrap();
        assert_eq!(v["fork"], true);
        assert_eq!(v["resume"], "r1");
        assert!(v.get("check_elsewhere").is_none());
    }
}
