// One review. While it runs, the running screen (what step it is on, what it
// decided to look at, what each step took and cost); once it has an answer,
// the three-column workspace: the QUEUE says where you are in a fixed list
// (and what was checked and found clean), the PANE is the reading, and the
// DETAIL rail is what to do about the finding you are reading.
//
// Load-bearing rules, each a real bug once (see CLAUDE.md, "reviewing a pull
// request"):
// - Whether the review is running comes from the SERVER, never from the
//   session: verification runs in a session of its own, so the review's own
//   session is idle while the review is still working. There are three
//   states, not two: running, finished, and stopped (never answered and
//   nothing driving it), which is neither a review nor a clean bill of health
//   and can never be posted.
// - An UNDECIDED finding is sent. Dismissing is the only thing that removes one.
// - Edits change only the words and the severity, and the headline counts the
//   EDITED severity.
// - What verification refuted is kept and shown, and an empty review says how
//   many candidates it refuted rather than "nothing".

use super::deck::{self, Edits, FindingEdit, Fix, Verdict, Verdicts};
use super::list::text_button;
use super::textbox::{TextBox, TextBoxEvent};
use super::{ReviewsEvent, ReviewsView, ico, now_ms};
use crate::api::reviews::{DroppedFinding, HunkLine, ReviewDraft, ReviewFinding};
use crate::theme::{self, Theme};
use crate::ui::conversation::markdown;
mod actions;
mod queue;
mod pane;
mod rail;
mod states;
mod parts;
use parts::*;
use gpui::{
    AnyElement, ClickEvent, ClipboardItem, Context, Entity, FontWeight, IntoElement, KeyDownEvent, Rgba, ScrollHandle,
    ScrollEvent, SharedString, Task, Window, div, prelude::*, px,
};
use std::collections::HashSet;
use std::time::Duration;

/// How far down the pane a finding's head must pass to become the one being
/// read: the topmost past this line, which does not flicker on a finding
/// taller than the window the way "nearest the centre" does.
const READING_LINE: f32 = 220.;

pub(super) struct Workspace {
    id: String,
    draft: Option<ReviewDraft>,
    error: Option<String>,
    pending: bool,
    verdicts: Verdicts,
    edits: Edits,
    active: usize,
    left_open: bool,
    right_open: bool,
    posting: bool,
    stopping: bool,
    resuming: bool,
    waking: bool,
    finishing: bool,
    applying: Option<usize>,
    applied: HashSet<usize>,
    copied: Option<usize>,
    evidence_open: HashSet<usize>,
    dropped_open: bool,
    areas_open: HashSet<usize>,
    files_open: bool,
    /// The finding being rewritten, by index, with its fields.
    editing: Option<Editor>,
    scroll: ScrollHandle,
    /// The scroll offset when the pane was last laid out, so the spy can turn
    /// last frame's child bounds into positions in the content.
    laid_offset: f32,
    spy: bool,
    _load: Option<Task<()>>,
    _follow: Option<Task<()>>,
}

struct Editor {
    index: usize,
    title: Entity<TextBox>,
    body: Entity<TextBox>,
    severity: String,
}

impl Workspace {
    pub(super) fn new(id: String) -> Self {
        Self {
            id,
            draft: None,
            error: None,
            pending: true,
            verdicts: Verdicts::new(),
            edits: Edits::new(),
            active: 0,
            left_open: true,
            right_open: true,
            posting: false,
            stopping: false,
            resuming: false,
            waking: false,
            finishing: false,
            applying: None,
            applied: HashSet::new(),
            copied: None,
            evidence_open: HashSet::new(),
            dropped_open: false,
            areas_open: [0].into_iter().collect(),
            files_open: false,
            editing: None,
            scroll: ScrollHandle::new(),
            laid_offset: 0.,
            spy: false,
            _load: None,
            _follow: None,
        }
    }

    fn reviewing(&self) -> bool {
        self.draft.as_ref().is_some_and(|d| d.running == Some(true))
    }

    fn blocked(&self) -> Option<String> {
        self.draft.as_ref().map(|d| d.blocked_session.clone()).filter(|s| !s.is_empty())
    }

    fn stopped(&self) -> bool {
        self.draft.as_ref().is_some_and(|d| d.stopped)
    }

    fn posted(&self) -> bool {
        self.draft.as_ref().is_some_and(|d| !d.posted_url.is_empty())
    }

    fn findings(&self) -> Vec<ReviewFinding> {
        deck::ordered(self.draft.as_ref().map(|d| d.findings.as_slice()).unwrap_or(&[]), &self.edits)
    }

    fn show_rails(&self) -> bool {
        self.draft.is_some() && !self.reviewing() && self.blocked().is_none() && !self.stopped() && !self.findings().is_empty()
    }
}

impl ReviewsView {

    pub(super) fn render_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::calm();
        self.spy_active(window);
        let Some(ws) = self.ws.as_ref() else { return div().into_any_element() };
        let rails = ws.show_rails();
        let findings = ws.findings();

        let mid: AnyElement = if ws.pending {
            div().p(px(34.)).text_size(px(13.)).text_color(t.text3).child("Reading the review\u{2026}").into_any_element()
        } else if let (None, err) = (&ws.draft, &ws.error) {
            message(err.as_deref().unwrap_or("This session is not a pull-request review."), &t).into_any_element()
        } else if let Some(blocked) = ws.blocked() {
            self.render_blocked(blocked, &t, cx)
        } else if ws.reviewing() {
            self.render_running(&t, cx)
        } else if ws.stopped() {
            self.render_stopped(&t, cx)
        } else if ws.draft.as_ref().is_some_and(|d| !d.parse_error.is_empty()) {
            message(
                "This review finished but did not produce findings kunai could read, twice over. Open the conversation and ask it to answer again in the required format.",
                &t,
            )
            .into_any_element()
        } else if findings.is_empty() {
            self.render_empty(&t, cx)
        } else {
            self.render_pane(&findings, &t, cx)
        };

        let mut cols = div().flex_1().min_w_0().min_h_0().flex();
        if rails {
            cols = cols.child(self.render_queue(&findings, &t, cx));
        }
        cols = cols.child(div().flex_1().min_w_0().h_full().child(mid));
        if rails && ws.right_open {
            if let Some(f) = findings.get(ws.active) {
                cols = cols.child(self.render_detail(f, &t, window, cx));
            }
        }

        div()
            .size_full()
            .flex()
            .flex_col()
            .child(self.render_bar(&findings, &t, cx))
            .child(cols)
            .child(self.render_status(&findings, &t))
            .into_any_element()
    }

    /// Scroll spy: the topmost finding whose head has passed the reading line.
    fn spy_active(&mut self, _window: &mut Window) {
        let Some(ws) = self.ws.as_mut() else { return };
        let offset: f32 = ws.scroll.offset().y.into();
        if ws.spy {
            let top: f32 = ws.scroll.bounds().top().into();
            let n = ws.findings().len();
            let mut next = 0;
            for i in 0..n {
                if let Some(b) = ws.scroll.bounds_for_item(i + 1) {
                    // Last frame's bounds, moved by however far it has
                    // scrolled since.
                    let y: f32 = f32::from(b.top()) - ws.laid_offset + offset - top;
                    if y < READING_LINE {
                        next = i;
                    }
                }
            }
            ws.active = next;
            ws.spy = false;
        }
        ws.laid_offset = offset;
    }

    fn render_bar(&self, findings: &[ReviewFinding], t: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let ws = self.ws.as_ref().expect("workspace");
        let rails = ws.show_rails();
        let tally = deck::tally(findings, &ws.verdicts, &ws.edits);
        let mut bar = div().flex_none().h(px(52.)).px(px(16.)).flex().items_center().gap(px(10.)).border_b_1().border_color(t.line);
        bar = bar.child(
            text_button("rv-back", "\u{2190} Pull requests".into(), t)
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.back_to_list(cx))),
        );
        if rails {
            bar = bar.child(
                icon_toggle("rv-left", "sidebar-simple", ws.left_open, t)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.with_ws(cx, |w| w.left_open = !w.left_open))),
            );
        }
        if let Some(d) = &ws.draft {
            bar = bar
                .child(div().size(px(7.)).rounded_full().bg(t.accent))
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .font_family(theme::MONO)
                        .text_size(px(12.5))
                        .whitespace_nowrap()
                        .child(format!("{}/{}", d.owner, d.repo))
                        .child(div().text_color(t.text3).child("\u{b7}"))
                        .child(format!("#{}", d.number))
                        .when(!d.base_ref.is_empty(), |e| e.child(div().text_color(t.text3).child(format!("\u{2192}{}", d.base_ref)))),
                )
                .when(!d.files.is_empty(), |b| {
                    b.child(
                        div()
                            .px(px(6.))
                            .rounded(px(5.))
                            .border_1()
                            .border_color(theme::calm().line_strong)
                            .font_family(theme::MONO)
                            .text_size(px(10.5))
                            .text_color(theme::calm().text2)
                            .child(format!("{} FILES", d.files.len())),
                    )
                });
        }
        bar = bar.child(div().flex_1().min_w_0());
        if rails {
            let mut pips = div().flex().items_center().gap(px(3.));
            for f in findings {
                let c = match ws.verdicts.get(&f.index) {
                    Some(Verdict::Accept) => t.run,
                    Some(Verdict::Dismiss) => t.text3,
                    None => t.line_strong,
                };
                pips = pips.child(div().w(px(10.)).h(px(4.)).rounded(px(2.)).bg(c));
            }
            bar = bar
                .child(div().font_family(theme::MONO).text_size(px(11.5)).text_color(t.text2).child(format!("{}/{} resolved", tally.resolved, tally.total)))
                .child(pips);
        }
        bar = bar.child(
            button("rv-conversation", if ws.waking { "Opening\u{2026}" } else { "Conversation" }, Tone::Plain, t)
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.talk(cx))),
        );
        if let Some(url) = ws.draft.as_ref().map(|d| d.posted_url.clone()).filter(|u| !u.is_empty()) {
            bar = bar.child(
                button("rv-github", "Read on GitHub", Tone::Plain, t)
                    .child(ico("arrow-square-out", 13., t.text3))
                    .on_click(move |_, _, cx| cx.open_url(&url)),
            );
        }
        // A way out of a review that is still working. Not the conversation's
        // Stop, which interrupts a TURN that the engine follows with the next
        // phase: this cancels the run.
        if ws.reviewing() || ws.blocked().is_some() {
            bar = bar.child(
                button("rv-stop", if ws.stopping { "Stopping" } else { "Stop the review" }, Tone::Danger, t)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.stop(cx))),
            );
        }
        // Never offered on a review that stopped part-way: posting it would
        // tell the author their change was read and found clean.
        if ws.draft.is_some() && !ws.reviewing() && ws.blocked().is_none() && !ws.stopped() && !ws.posted() {
            let ready = tally.total > 0 && tally.resolved == tally.total;
            bar = bar.child(
                button("rv-post", &deck::send_label(&tally, ws.posting), if ready { Tone::Go } else { Tone::Strong }, t)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.post(cx))),
            );
        } else if ws.posted() {
            bar = bar.child(button("rv-done", "Done", Tone::Strong, t).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.finish(cx))));
        }
        if rails {
            bar = bar.child(
                icon_toggle("rv-right", "sidebar-simple", ws.right_open, t)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.with_ws(cx, |w| w.right_open = !w.right_open))),
            );
        }
        bar
    }

    fn render_status(&self, findings: &[ReviewFinding], t: &Theme) -> impl IntoElement {
        let ws = self.ws.as_ref().expect("workspace");
        let tally = deck::tally(findings, &ws.verdicts, &ws.edits);
        let mut left = div().flex().items_center().gap(px(10.));
        if ws.posted() {
            left = left.child(div().text_color(t.run).child(format!(
                "{} finding{} posted as kunai[bot]",
                tally.sending,
                if tally.sending == 1 { "" } else { "s" }
            )));
        } else if ws.show_rails() {
            left = left.child(format!("{} of {} resolved", tally.resolved, tally.total));
            if tally.dismissed > 0 {
                left = left.child("|").child(format!("{} dismissed", tally.dismissed));
            }
        } else if ws.reviewing() {
            left = left.child("reviewing");
        } else if ws.stopped() {
            left = left.child("stopped before it finished");
        }
        let keys = if ws.show_rails() { "J next  K prev  A accept  X dismiss  [ ] panels  Ctrl+Enter post" } else { "" };
        div()
            .flex_none()
            .h(px(30.))
            .px(px(16.))
            .flex()
            .items_center()
            .border_t_1()
            .border_color(t.line)
            .font_family(theme::MONO)
            .text_size(px(11.))
            .text_color(t.text3)
            .child(left)
            .child(div().flex_1().min_w_0())
            .child(keys)
    }

}
