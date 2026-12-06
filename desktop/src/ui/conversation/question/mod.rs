// AskUserQuestion, answered in the conversation (the web's QuestionForm for
// behaviour and words; the look is the desktop's own). One question at a time,
// its options as numbered rows (checkboxes when it takes several), "Other" as
// one more row that opens into a field, and a single primary button. The
// answer goes back as an allow carrying { question text: chosen answer },
// several comma-joined; a question skipped is left out, and nothing answered
// at all declines the ask.
//
// The keyboard: the card takes it when the question arrives and the composer
// is empty (the shell decides, since only it can see the composer), or when
// clicked. Then 1-9 pick, the key after the last option opens Other, Enter is
// the primary button, Left and Right move between questions, and Escape
// dismisses (from the Other field it only leaves the field). The keyboard
// goes back where it was when the card goes.
//
// A single-choice question that is not the last moves on by itself a moment
// after a pick, which is reversible (the step arrows go back); the last one
// never submits on a pick, because a sent answer cannot be taken back and the
// model acts on it at once. One Enter is the price of that.

mod state;
mod view;

use super::{ConversationEvent, ConversationView, RowKind};
use crate::model::{Id, PermissionAsk};
use crate::ui::composer::{Composer, ComposerEvent};
use gpui::{AppContext as _, Context, Entity, FocusHandle, Focusable, KeyDownEvent, Subscription, Window};
use state::QuestionState;
use std::time::Duration;

/// How long a pick shows before a single-choice question moves on.
const ADVANCE: Duration = Duration::from_millis(220);

pub struct QuestionForm {
    pub id: Id,
    state: QuestionState,
    input: Entity<Composer>,
    focus: FocusHandle,
    /// The Other row shows its field.
    editing: bool,
    /// Take the keyboard at the next draw.
    want_focus: bool,
    /// Where the keyboard was before the card took it.
    pub(super) restore: Option<FocusHandle>,
    _subs: Vec<Subscription>,
}

impl ConversationView {
    fn form_for(&mut self, p: &PermissionAsk, window: &mut Window, cx: &mut Context<Self>) {
        if self.question.as_ref().is_some_and(|q| q.id == p.id) {
            return;
        }
        let input = cx.new(|_| Composer::bare("Type another answer\u{2026}"));
        let subs = vec![
            // Enter in the answer line is the primary button.
            cx.subscribe_in(&input, window, |this, _, ev: &ComposerEvent, window, cx| {
                if let ComposerEvent::Send(_) = ev {
                    this.q_primary(window, cx);
                }
            }),
            // What is typed is the answer as it is typed, so the button and the
            // choice beside it follow every key.
            cx.observe(&input, |this, input, cx| {
                let text = input.read(cx).text().to_string();
                let Some(q) = this.question.as_mut() else { return };
                let before = q.state.current().clone();
                q.state.set_other(&text);
                if *q.state.current() != before {
                    this.q_changed(cx);
                }
            }),
        ];
        self.question = Some(QuestionForm {
            id: p.id.clone(),
            state: QuestionState::new(&p.questions),
            input,
            focus: cx.focus_handle(),
            editing: false,
            want_focus: false,
            restore: None,
            _subs: subs,
        });
        // Said after this draw: the shell may answer by asking for focus.
        cx.spawn(async move |this, cx| {
            let _ = this.update(cx, |_, cx| cx.emit(ConversationEvent::QuestionShown));
        })
        .detach();
    }

    /// Gives the question card the keyboard at its next draw. The shell calls
    /// this when a question arrives and nothing is being typed.
    pub fn focus_question(&mut self, cx: &mut Context<Self>) {
        if let Some(q) = self.question.as_mut() {
            q.want_focus = true;
            cx.notify();
        }
    }

    /// The card's height follows what it shows.
    fn q_changed(&mut self, cx: &mut Context<Self>) {
        self.remeasure_kind(|k| matches!(k, RowKind::Permission));
        cx.notify();
    }

    fn q_take_focus(q: &mut QuestionForm, window: &mut Window, cx: &mut Context<Self>) {
        if !q.focus.contains_focused(window, cx) {
            q.restore = window.focused(cx);
        }
        window.focus(&q.focus, cx);
    }

    fn q_pick(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(q) = self.question.as_mut() else { return };
        q.state.pick(i);
        if !q.state.multi() {
            q.editing = false;
        }
        if q.input.focus_handle(cx).is_focused(window) {
            window.focus(&q.focus, cx);
        }
        if q.state.advances_on_pick() && q.state.answered() {
            let (step, picks) = (q.state.step, q.state.current().clone());
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(ADVANCE).await;
                let _ = this.update_in(cx, |this, window, cx| {
                    // Only if nothing changed while it showed.
                    if this.question.as_ref().is_some_and(|q| q.state.step == step && *q.state.current() == picks) {
                        this.q_go(step + 1, window, cx);
                    }
                });
            })
            .detach();
        }
        self.q_changed(cx);
    }

    /// Opens Other (or, on a multiple choice, ticks and unticks it).
    fn q_other(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(q) = self.question.as_mut() else { return };
        q.state.toggle_other();
        q.editing = q.state.current().other_on;
        if q.state.current().other_on {
            window.focus(&q.input.focus_handle(cx), cx);
        } else {
            window.focus(&q.focus, cx);
        }
        self.q_changed(cx);
    }

    fn q_go(&mut self, step: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(q) = self.question.as_mut() else { return };
        q.state.go(step);
        let p = q.state.current().clone();
        q.editing = p.other_on;
        q.input.update(cx, |c, cx| c.set_text(&p.other, cx));
        // Off the field it was typing in: the next question starts with the
        // number keys, not inside a field it may not even show.
        if q.input.focus_handle(cx).is_focused(window) {
            window.focus(&q.focus, cx);
        }
        self.q_changed(cx);
    }

    /// Next, or Submit on the last question; nothing until this one is answered.
    fn q_primary(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(q) = self.question.as_ref() else { return };
        if !q.state.answered() {
            return;
        }
        if q.state.last() {
            self.q_finish(window, cx);
        } else {
            let next = q.state.step + 1;
            self.q_go(next, window, cx);
        }
    }

    /// Leaves this question out and moves on (or sends what there is).
    fn q_skip(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(q) = self.question.as_mut() else { return };
        q.state.clear();
        q.input.update(cx, |c, cx| c.set_text("", cx));
        if q.state.last() {
            self.q_finish(window, cx);
        } else {
            let next = q.state.step + 1;
            self.q_go(next, window, cx);
        }
    }

    fn q_give_back(q: &QuestionForm, window: &mut Window, cx: &mut Context<Self>) {
        if q.focus.contains_focused(window, cx)
            && let Some(r) = &q.restore
        {
            window.focus(r, cx);
        }
    }

    fn q_finish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.conversation.pending.first().cloned() else { return };
        let Some(q) = self.question.take() else { return };
        Self::q_give_back(&q, window, cx);
        let answers = q.state.answers(&p.questions);
        if answers.is_empty() {
            cx.emit(ConversationEvent::Answer { id: p.id, allow: false, always: false });
        } else {
            cx.emit(ConversationEvent::Answers { id: p.id, answers });
        }
        cx.notify();
    }

    fn q_dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(q) = self.question.take() else { return };
        Self::q_give_back(&q, window, cx);
        cx.emit(ConversationEvent::Answer { id: q.id.clone(), allow: false, always: false });
        cx.notify();
    }

    fn q_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(q) = self.question.as_ref() else { return };
        let in_field = q.input.focus_handle(cx).is_focused(window);
        let ks = &ev.keystroke;
        let key = ks.key.as_str();
        if key == "escape" {
            if in_field {
                window.focus(&q.focus, cx);
                self.q_changed(cx);
            } else {
                self.q_dismiss(window, cx);
            }
            cx.stop_propagation();
            return;
        }
        // Everything else typed into the field is the field's.
        if in_field || ks.modifiers.modified() {
            return;
        }
        let (step, n, options) = (q.state.step, q.state.len(), q.state.options());
        match key {
            "enter" => self.q_primary(window, cx),
            "left" if step > 0 => self.q_go(step - 1, window, cx),
            "right" if step + 1 < n => self.q_go(step + 1, window, cx),
            _ => match key.parse::<usize>() {
                Ok(d) if (1..=options).contains(&d) => self.q_pick(d - 1, window, cx),
                Ok(d) if d == options + 1 => self.q_other(window, cx),
                _ => return,
            },
        }
        cx.stop_propagation();
    }
}
