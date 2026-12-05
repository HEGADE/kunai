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
    fn ws_id(&self) -> String {
        self.ws.as_ref().map(|w| w.id.clone()).unwrap_or_default()
    }

    pub(super) fn load_draft(&mut self, cx: &mut Context<Self>) {
        let Some(ws) = self.ws.as_mut() else { return };
        let (client, id) = (self.client.clone(), ws.id.clone());
        ws._load = Some(cx.spawn(async move |this, cx| {
            let c = client.clone();
            let i = id.clone();
            let (res, live) = cx.background_spawn(async move { (c.review_draft(&i), c.sessions().ok()) }).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(live) = live {
                    this.live = live;
                }
                let Some(ws) = this.ws.as_mut().filter(|w| w.id == id) else { return };
                ws.pending = false;
                match res {
                    Ok(d) => {
                        ws.draft = Some(d);
                        ws.error = None;
                    }
                    Err(e) => ws.error = Some(format!("{e:#}")),
                }
                let n = ws.findings().len();
                if ws.active >= n {
                    ws.active = n.saturating_sub(1);
                }
                this.follow_draft(cx);
                cx.notify();
            });
        }));
    }

    /// While the review works: the clock each second, the draft every three.
    /// Stops the moment the server says it is no longer running.
    fn follow_draft(&mut self, cx: &mut Context<Self>) {
        let Some(ws) = self.ws.as_mut() else { return };
        if !(ws.reviewing() || ws.blocked().is_some()) {
            ws._follow = None;
            return;
        }
        if ws._follow.is_some() {
            return;
        }
        let id = ws.id.clone();
        ws._follow = Some(cx.spawn(async move |this, cx| {
            for tick in 1.. {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let alive = this
                    .update(cx, |this, cx| {
                        if this.ws.as_ref().is_none_or(|w| w.id != id) {
                            return false;
                        }
                        cx.notify();
                        if tick % 3 == 0 {
                            this.load_draft(cx);
                        }
                        true
                    })
                    .unwrap_or(false);
                if !alive {
                    break;
                }
            }
        }));
    }

    fn with_ws(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Workspace)) {
        if let Some(ws) = self.ws.as_mut() {
            f(ws);
            cx.notify();
        }
    }

    fn decide(&mut self, v: Option<Verdict>, cx: &mut Context<Self>) {
        let Some(ws) = self.ws.as_mut() else { return };
        if ws.posted() {
            return;
        }
        let Some(f) = ws.findings().get(ws.active).cloned() else { return };
        match v {
            Some(v) => ws.verdicts.insert(f.index, v),
            None => ws.verdicts.remove(&f.index),
        };
        cx.notify();
    }

    fn go(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(ws) = self.ws.as_mut() else { return };
        let n = ws.findings().len();
        ws.active = deck::step(i, 0, n);
        // The pane's children are the summary and then each finding.
        ws.scroll.scroll_to_top_of_item(ws.active + 1);
        ws.spy = false;
        cx.notify();
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        let Some(ws) = self.ws.as_mut().filter(|w| !w.stopping) else { return };
        ws.stopping = true;
        let (client, id) = (self.client.clone(), ws.id.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { client.stop_review(&id) }).await;
            let _ = this.update(cx, |this, cx| {
                this.with_ws(cx, |w| w.stopping = false);
                match res {
                    Ok(()) => this.toast(false, "Review stopped", "Nothing was posted. The conversation is still there to read.", cx),
                    Err(e) => this.toast(true, format!("{e:#}"), "", cx),
                }
                this.load_draft(cx);
            });
        })
        .detach();
    }

    fn resume(&mut self, cx: &mut Context<Self>) {
        let Some(ws) = self.ws.as_mut().filter(|w| !w.resuming) else { return };
        ws.resuming = true;
        let (client, id) = (self.client.clone(), ws.id.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { client.resume_review(&id) }).await;
            let _ = this.update(cx, |this, cx| {
                this.with_ws(cx, |w| w.resuming = false);
                match res {
                    Ok(r) => this.toast(false, format!("Resumed at {}", r.phase), "The survey and anything already found were kept.", cx),
                    Err(e) => this.toast(true, "Could not resume the review", format!("{e:#}"), cx),
                }
                this.load_draft(cx);
            });
        })
        .detach();
    }

    /// Opens the reviewer's conversation. The wake goes first and always: a
    /// review's session ends and its checkout is swept, so the ordinary reopen
    /// cannot bring it back, and the server can (it is idempotent, so a live
    /// review pays one round trip).
    fn talk(&mut self, cx: &mut Context<Self>) {
        let Some(ws) = self.ws.as_mut().filter(|w| !w.waking) else { return };
        ws.waking = true;
        let (client, id) = (self.client.clone(), ws.id.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let c = client.clone();
            let i = id.clone();
            let res = cx.background_spawn(async move { c.reopen_review(&i) }).await;
            let _ = this.update(cx, |this, cx| {
                this.with_ws(cx, |w| w.waking = false);
                match res {
                    Ok(id) => cx.emit(ReviewsEvent::OpenSession(id)),
                    // A wake that fails is fatal only when nothing is there:
                    // a session still live does not need one.
                    Err(e) if this.live.iter().any(|m| m.id == id) => {
                        let _ = e;
                        cx.emit(ReviewsEvent::OpenSession(id));
                    }
                    Err(e) => this.toast(true, "Could not reopen the reviewer", format!("{e:#}"), cx),
                }
            });
        })
        .detach();
    }

    /// Writes one finding's fix into the working checkout. The server matches
    /// on the quoted text, so a file that has moved on is refused rather than
    /// written at a stale line, and it does not commit: `git diff` is the
    /// whole record of what this did.
    fn apply(&mut self, cx: &mut Context<Self>) {
        let Some(ws) = self.ws.as_mut() else { return };
        let Some(f) = ws.findings().get(ws.active).cloned() else { return };
        if ws.applying.is_some() || ws.applied.contains(&f.index) {
            return;
        }
        ws.applying = Some(f.index);
        let (client, id) = (self.client.clone(), ws.id.clone());
        cx.notify();
        let (index, file) = (f.index, f.file.clone());
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { client.apply_review_fix(&id, index, &file) }).await;
            let _ = this.update(cx, |this, cx| {
                this.with_ws(cx, |w| w.applying = None);
                match res {
                    Ok(r) => {
                        this.with_ws(cx, |w| {
                            w.applied.insert(index);
                        });
                        let base = r.file.rsplit('/').next().unwrap_or(&r.file).to_string();
                        this.toast(
                            false,
                            format!("Applied to {base}:{}", r.line),
                            format!("\u{2212}{} +{}, not committed \u{2014} git diff has it.", r.removed, r.added),
                            cx,
                        );
                    }
                    Err(e) => this.toast(true, format!("{e:#}"), "", cx),
                }
            });
        })
        .detach();
    }

    fn copy_fix(&mut self, cx: &mut Context<Self>) {
        let Some(ws) = self.ws.as_mut() else { return };
        let Some(f) = ws.findings().get(ws.active).cloned() else { return };
        let text = match deck::fix_of(&f) {
            Fix::Patch => f.patch.as_ref().map(|p| p.lines.iter().map(|l| format!("{} {}", l.sign, l.text)).collect::<Vec<_>>().join("\n")).unwrap_or_default(),
            Fix::Text(t) => t,
            Fix::None => return,
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        ws.copied = Some(f.index);
        cx.notify();
        let index = f.index;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(1400)).await;
            let _ = this.update(cx, |this, cx| {
                this.with_ws(cx, |w| {
                    if w.copied == Some(index) {
                        w.copied = None;
                    }
                })
            });
        })
        .detach();
    }

    fn post(&mut self, cx: &mut Context<Self>) {
        let Some(ws) = self.ws.as_mut() else { return };
        if ws.posting || ws.posted() || ws.draft.is_none() || ws.reviewing() || ws.stopped() || ws.blocked().is_some() {
            return;
        }
        ws.posting = true;
        // Dismissed findings are the only ones held back: silence is not a
        // dismissal.
        let keep = deck::keep(&ws.findings(), &ws.verdicts);
        let edits = deck::edit_payload(&ws.edits);
        let (client, id) = (self.client.clone(), ws.id.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { client.post_review(&id, &keep, &edits) }).await;
            let _ = this.update(cx, |this, cx| {
                this.with_ws(cx, |w| w.posting = false);
                if let Err(e) = res {
                    this.toast(true, format!("{e:#}"), "", cx);
                }
                // Re-read rather than patching: the server decides what went out.
                this.load_draft(cx);
            });
        })
        .detach();
    }

    /// Done: the agent and its throwaway checkout go, the draft stays on disk.
    fn finish(&mut self, cx: &mut Context<Self>) {
        let Some(ws) = self.ws.as_mut().filter(|w| !w.finishing) else { return };
        ws.finishing = true;
        let (client, id) = (self.client.clone(), ws.id.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { client.close_session(&id) }).await;
            let _ = this.update(cx, |this, cx| {
                if let Err(e) = res {
                    // Already ended is the same outcome.
                    let msg = format!("{e:#}");
                    if !msg.contains("not found") && !msg.contains("404") {
                        this.toast(true, msg, "", cx);
                    }
                }
                this.back_to_list(cx);
            });
        })
        .detach();
    }

    fn start_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ws) = self.ws.as_ref() else { return };
        let Some(f) = ws.findings().get(ws.active).cloned() else { return };
        let title_text = deck::title_of(&f, &ws.edits).to_string();
        let body_text = deck::body_of(&f, &ws.edits).to_string();
        let severity = deck::effective_severity(&f, &ws.edits).to_string();
        let title = cx.new(|cx| {
            let mut b = TextBox::new("Title", false, cx).with_size(15.);
            b.set_text(&title_text, cx);
            b
        });
        let body = cx.new(|cx| {
            let mut b = TextBox::new("What is wrong, and why it matters", true, cx);
            b.set_text(&body_text, cx);
            b
        });
        for b in [&title, &body] {
            cx.subscribe(b, |this, _, ev: &TextBoxEvent, cx| match ev {
                TextBoxEvent::Submit => this.save_edit(cx),
                TextBoxEvent::Cancel => this.with_ws(cx, |w| w.editing = None),
                TextBoxEvent::Changed => cx.notify(),
            })
            .detach();
        }
        title.update(cx, |b, cx| b.focus(window, cx));
        if let Some(ws) = self.ws.as_mut() {
            ws.editing = Some(Editor { index: f.index, title, body, severity });
        }
        cx.notify();
    }

    fn save_edit(&mut self, cx: &mut Context<Self>) {
        let Some(ws) = self.ws.as_mut() else { return };
        let Some(ed) = ws.editing.take() else { return };
        let Some(f) = ws.draft.as_ref().and_then(|d| d.findings.iter().find(|f| f.index == ed.index)).cloned() else { return };
        let edit = FindingEdit {
            title: ed.title.read(cx).content.trim().to_string(),
            body: ed.body.read(cx).content.trim().to_string(),
            severity: ed.severity.clone(),
        };
        // Back to the record when nothing differs, so the edit list holds
        // only real changes.
        if edit.title == f.title && edit.body == f.body && edit.severity == f.severity {
            ws.edits.remove(&f.index);
        } else if !edit.title.is_empty() {
            ws.edits.insert(f.index, edit);
        }
        // The overrule can move the row; keep the cursor on the same finding.
        if let Some(pos) = ws.findings().iter().position(|x| x.index == f.index) {
            ws.active = pos;
        }
        cx.notify();
    }

    pub(super) fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ws) = self.ws.as_ref() else { return };
        // A key typed into a field is text, not a command.
        if self.filter.read(cx).is_focused(window)
            || ws.editing.as_ref().is_some_and(|e| e.title.read(cx).is_focused(window) || e.body.read(cx).is_focused(window))
        {
            return;
        }
        let rails = ws.show_rails();
        let n = ws.findings().len();
        let active = ws.active;
        let k = &ev.keystroke;
        let m = &k.modifiers;
        if (m.platform || m.control) && k.key == "enter" {
            self.post(cx);
            cx.stop_propagation();
            return;
        }
        if m.platform || m.control || m.alt {
            return;
        }
        match k.key.as_str() {
            "j" if rails => self.go(deck::step(active, 1, n), cx),
            "k" if rails => self.go(deck::step(active, -1, n), cx),
            "a" if rails => self.decide(Some(Verdict::Accept), cx),
            "x" if rails => self.decide(Some(Verdict::Dismiss), cx),
            "[" if rails => self.with_ws(cx, |w| w.left_open = !w.left_open),
            "]" if rails => self.with_ws(cx, |w| w.right_open = !w.right_open),
            _ => return,
        }
        cx.stop_propagation();
    }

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

    fn render_queue(&self, findings: &[ReviewFinding], t: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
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

    fn render_pane(&self, findings: &[ReviewFinding], t: &Theme, cx: &mut Context<Self>) -> AnyElement {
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

    fn render_block(&self, i: usize, f: &ReviewFinding, n: usize, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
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

    fn render_editor(&self, ed: &Editor, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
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

    fn dropped_list(&self, dropped: &[DroppedFinding], open: bool, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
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

    fn render_detail(&self, f: &ReviewFinding, t: &Theme, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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

    fn render_blocked(&self, blocked: String, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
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

    fn render_stopped(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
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

    fn render_empty(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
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
    fn render_running(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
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

/// What the review was doing when it stopped, in the running screen's words.
fn phase_word(phase: &str) -> &'static str {
    match phase {
        "survey" => "reading the change",
        "verify" => "checking what it found",
        _ => "looking",
    }
}

fn message(text: &str, t: &Theme) -> impl IntoElement {
    div().p(px(34.)).max_w(px(720.)).text_size(px(14.)).line_height(px(22.)).text_color(t.text2).child(text.to_string())
}

/// A finding's prose, rendered by the conversation's markdown. The selection
/// handle is a throwaway: this text is read, not copied out of a span.
fn prose(text: &str, scope: usize) -> AnyElement {
    let sel: crate::ui::conversation::select::SelHandle = Default::default();
    let image = |_: &str, alt: &str| div().child(alt.to_string()).into_any_element();
    let copy = |_: gpui::ElementId, _: String| div().into_any_element();
    let mcx = markdown::MdCx { scope, sel: &sel, image: &image, copy: &copy };
    markdown::render(&markdown::parse(text), &mcx)
}

fn severity_color(s: &str, t: &Theme) -> Rgba {
    match s {
        "blocker" => t.del,
        "major" => t.accent,
        _ => t.text2,
    }
}

fn tag_text(v: Option<Verdict>, sev: &str) -> String {
    match v {
        Some(Verdict::Accept) => "ACCEPTED".into(),
        Some(Verdict::Dismiss) => "DISMISSED".into(),
        None => sev.to_uppercase(),
    }
}

fn tag_color(v: Option<Verdict>, sev: &str, t: &Theme) -> Rgba {
    match v {
        Some(Verdict::Accept) => t.run,
        Some(Verdict::Dismiss) => t.text3,
        None => severity_color(sev, t),
    }
}

fn chip(v: Option<Verdict>, sev: &str, t: &Theme) -> impl IntoElement {
    let c = tag_color(v, sev, t);
    div().px(px(7.)).py(px(2.)).rounded(px(6.)).border_1().border_color(c).font_family(theme::MONO).text_size(px(10.5)).text_color(c).child(tag_text(v, sev))
}

/// The diff lines a finding is about, so a card carries its own evidence.
fn diff_panel(f: &ReviewFinding, hunk: &[HunkLine], t: &Theme) -> impl IntoElement {
    let base = f.file.rsplit('/').next().unwrap_or(&f.file).to_string();
    let lang = f.file.rsplit('.').next().filter(|e| *e != f.file).map(|e| e.to_uppercase()).unwrap_or_default();
    let mut lines = div().flex().flex_col().font_family(theme::MONO).text_size(px(11.5)).line_height(px(18.));
    for l in hunk {
        let num = if l.kind == "-" { l.old } else { l.new };
        let bg: Rgba = match l.kind.as_str() {
            "+" => t.run_soft,
            "-" => gpui::rgb(0xf6e4de),
            _ => t.box_bg,
        };
        lines = lines.child(
            div()
                .flex()
                .bg(bg)
                .border_l_2()
                .border_color(if l.focus { t.accent } else { gpui::transparent_black().into() })
                .child(div().w(px(44.)).flex_none().pr(px(8.)).flex().justify_end().text_color(t.text3).child(if num > 0 { num.to_string() } else { String::new() }))
                .child(div().w(px(14.)).flex_none().text_color(t.text3).child(l.kind.trim().to_string()))
                .child(div().flex_1().min_w_0().pr(px(8.)).child(l.text.clone())),
        );
    }
    div()
        .mt(px(14.))
        .max_w(px(760.))
        .rounded(px(10.))
        .border_1()
        .border_color(t.line)
        .overflow_hidden()
        .child(
            div()
                .flex()
                .justify_between()
                .px(px(10.))
                .py(px(6.))
                .bg(t.canvas)
                .border_b_1()
                .border_color(t.line)
                .font_family(theme::MONO)
                .text_size(px(11.))
                .text_color(t.text2)
                .child(base)
                .child(div().text_color(t.text3).child(format!("{} lines{}", hunk.len(), if lang.is_empty() { String::new() } else { format!(" \u{b7} {lang}") }))),
        )
        .child(lines)
}

#[derive(Clone, Copy)]
enum Tone {
    Plain,
    Strong,
    Go,
    Danger,
}

fn button(id: &str, label: &str, tone: Tone, t: &Theme) -> gpui::Stateful<gpui::Div> {
    let (bg, fg, border) = match tone {
        Tone::Plain => (t.box_bg, t.text, t.line),
        Tone::Strong => (t.text, t.box_bg, t.text),
        Tone::Go => (t.run, gpui::rgb(0xffffff), t.run),
        Tone::Danger => (t.box_bg, t.del, t.del),
    };
    div()
        .id(SharedString::from(id.to_string()))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .h(px(32.))
        .px(px(12.))
        .rounded(px(9.))
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_color(fg)
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .hover(|s| s.opacity(0.88))
        .child(label.to_string())
}

fn icon_toggle(id: &str, name: &'static str, on: bool, t: &Theme) -> gpui::Stateful<gpui::Div> {
    div()
        .id(SharedString::from(id.to_string()))
        .size(px(30.))
        .rounded(px(8.))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .when(on, |d| d.bg(theme::calm().sunk))
        .hover(|d| d.bg(theme::calm().sunk))
        .child(ico(name, 16., if on { t.text } else { t.text3 }))
}
