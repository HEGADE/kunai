// AskUserQuestion, answered here (the web's QuestionForm): one question a
// step, its options as choices (several when it allows that), and a line for
// an answer of your own. The answer goes back as an allow carrying
// { question text: chosen answer }, several comma-joined; a question skipped
// is left out, and nothing answered at all declines the ask.

use super::parts::ic;
use super::{ConversationEvent, ConversationView, ask_button, ask_card, ask_head};
use crate::model::{Id, PermissionAsk, Question};
use crate::theme::{self, Theme};
use crate::ui::composer::{Composer, ComposerEvent};
use gpui::{
    AnyElement, Context, ElementId, Entity, FontWeight, IntoElement, ParentElement, SharedString, Styled, Subscription,
    Window, div, prelude::*, px,
};
use std::collections::BTreeMap;

pub struct QuestionForm {
    pub id: Id,
    step: usize,
    selected: Vec<Vec<String>>,
    /// The typed answer per question; the input holds the current step's.
    other: Vec<String>,
    input: Entity<Composer>,
    _sub: Subscription,
}

impl ConversationView {
    fn form_for(&mut self, p: &PermissionAsk, cx: &mut Context<Self>) {
        if self.question.as_ref().is_some_and(|q| q.id == p.id) {
            return;
        }
        let input = cx.new(|_| Composer::bare("Type another answer\u{2026}"));
        // Enter in the answer line is Continue.
        let sub = cx.subscribe(&input, |this, _, ev: &ComposerEvent, cx| {
            if let ComposerEvent::Send(text) = ev
                && let Some(q) = this.question.as_mut()
            {
                if let Some(o) = q.other.get_mut(q.step) {
                    *o = text.clone();
                }
                this.advance(cx);
            }
        });
        let n = p.questions.len();
        self.question = Some(QuestionForm {
            id: p.id.clone(),
            step: 0,
            selected: vec![Vec::new(); n],
            other: vec![String::new(); n],
            input,
            _sub: sub,
        });
    }

    /// Takes what is typed into the current step before moving off it.
    fn stash_other(&mut self, cx: &mut Context<Self>) {
        if let Some(q) = self.question.as_mut() {
            let text = q.input.read(cx).text().trim().to_string();
            if let Some(o) = q.other.get_mut(q.step) {
                *o = text;
            }
        }
    }

    fn go_to(&mut self, step: usize, cx: &mut Context<Self>) {
        self.stash_other(cx);
        if let Some(q) = self.question.as_mut() {
            q.step = step;
            let text = q.other.get(step).cloned().unwrap_or_default();
            q.input.update(cx, |c, cx| c.set_text(&text, cx));
        }
        self.remeasure_kind(|k| matches!(k, super::RowKind::Permission));
        cx.notify();
    }

    fn advance(&mut self, cx: &mut Context<Self>) {
        let n = self.conversation.pending.first().map(|p| p.questions.len()).unwrap_or(0);
        let step = self.question.as_ref().map(|q| q.step).unwrap_or(0);
        if step + 1 < n {
            self.go_to(step + 1, cx);
        } else {
            self.finish(cx);
        }
    }

    fn answer_for(q: &QuestionForm, i: usize) -> String {
        let mut parts: Vec<String> = q.selected.get(i).cloned().unwrap_or_default();
        let o = q.other.get(i).map(|s| s.trim().to_string()).unwrap_or_default();
        if !o.is_empty() {
            parts.push(o);
        }
        parts.join(", ")
    }

    fn finish(&mut self, cx: &mut Context<Self>) {
        self.stash_other(cx);
        let Some(p) = self.conversation.pending.first().cloned() else { return };
        let Some(q) = self.question.take() else { return };
        let mut answers = BTreeMap::new();
        for (i, question) in p.questions.iter().enumerate() {
            let a = Self::answer_for(&q, i);
            if !a.is_empty() {
                answers.insert(question.question.clone(), a);
            }
        }
        if answers.is_empty() {
            cx.emit(ConversationEvent::Answer { id: p.id, allow: false, always: false });
        } else {
            cx.emit(ConversationEvent::Answers { id: p.id, answers });
        }
        cx.notify();
    }

    fn skip_step(&mut self, cx: &mut Context<Self>) {
        if let Some(q) = self.question.as_mut() {
            let s = q.step;
            q.selected[s].clear();
            q.other[s].clear();
            q.input.update(cx, |c, cx| c.set_text("", cx));
        }
        self.advance(cx);
    }

    fn toggle_option(&mut self, label: String, multi: bool, cx: &mut Context<Self>) {
        if let Some(q) = self.question.as_mut() {
            let cur = &mut q.selected[q.step];
            if multi {
                if let Some(i) = cur.iter().position(|l| *l == label) {
                    cur.remove(i);
                } else {
                    cur.push(label);
                }
            } else {
                *cur = vec![label];
            }
        }
        cx.notify();
    }

    pub(super) fn render_question(
        &mut self,
        _ix: usize,
        p: PermissionAsk,
        more: usize,
        t: &Theme,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.form_for(&p, cx);
        let Some(form) = self.question.as_ref() else { return div().into_any_element() };
        let n = p.questions.len();
        let step = form.step.min(n.saturating_sub(1));
        let Some(q): Option<&Question> = p.questions.get(step) else { return div().into_any_element() };
        let last = step + 1 >= n;
        let typed = !form.input.read(cx).text().trim().is_empty();
        let answered = form.selected.get(step).is_some_and(|s| !s.is_empty()) || typed;
        let chosen = form.selected.get(step).cloned().unwrap_or_default();
        let input = form.input.clone();
        let id = p.id.clone();

        let head = ask_head("Claude is asking", None, more, t)
            .when(n > 1, |d| d.child(div().ml_auto().font_family(theme::MONO).font_weight(FontWeight::NORMAL).text_color(t.text3).child(format!("{} / {n}", step + 1))))
            .child(
                div()
                    .id("q-dismiss")
                    .when(n <= 1 && more == 0, |d| d.ml_auto())
                    .size(px(24.))
                    .rounded(px(7.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::calm().sunk))
                    .child(ic("x", 14., t.text3))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.question = None;
                        cx.emit(ConversationEvent::Answer { id: id.clone(), allow: false, always: false });
                    })),
            );
        let multi = q.multi;
        let options = q.options.iter().enumerate().map(|(i, o)| {
            let on = chosen.contains(&o.label);
            let label = o.label.clone();
            div()
                .id(ElementId::NamedInteger("q-opt".into(), i as u64))
                .flex()
                .items_start()
                .gap(px(10.))
                .px(px(12.))
                .py(px(9.))
                .rounded(px(10.))
                .border_1()
                .border_color(if on { t.accent } else { gpui::rgb(super::ASK_LINE) })
                .bg(t.box_bg)
                .cursor_pointer()
                .hover(|s| s.border_color(theme::calm().line_strong))
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_option(label.clone(), multi, cx)))
                .child(div().pt(px(2.)).child(ic(
                    match (multi, on) {
                        (true, true) => "check-square",
                        (true, false) => "square",
                        (false, true) => "check-circle-fill",
                        (false, false) => "dot-outline",
                    },
                    16.,
                    if on { t.accent } else { t.text3 },
                )))
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(div().text_size(px(14.)).font_weight(FontWeight::MEDIUM).text_color(t.text).child(SharedString::from(o.label.clone())))
                        .when(!o.description.is_empty(), |d| {
                            d.child(div().text_size(px(12.5)).line_height(px(18.)).text_color(t.text2).child(SharedString::from(o.description.clone())))
                        }),
                )
        });
        let foot = div()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(8.))
            .when(step > 0, |d| d.child(ask_button("q-back", "Back", false, t).on_click(cx.listener(move |this, _, _, cx| this.go_to(step - 1, cx)))))
            .when(n > 1, |d| d.child(ask_button("q-skip", "Skip question", false, t).on_click(cx.listener(|this, _, _, cx| this.skip_step(cx)))))
            .child(
                ask_button("q-continue", if last { "Submit" } else { "Continue" }, true, t)
                    .when(!answered, |d| d.opacity(0.45).cursor_default())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if answered {
                            this.stash_other(cx);
                            this.advance(cx);
                        }
                    })),
            );
        ask_card()
            .child(head)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .when(!q.header.is_empty(), |d| {
                        d.child(
                            div()
                                .px(px(7.))
                                .py(px(1.))
                                .rounded(px(6.))
                                .bg(t.box_bg)
                                .text_size(px(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.text2)
                                .child(SharedString::from(q.header.clone())),
                        )
                    })
                    .when(multi, |d| d.child(div().text_size(px(12.)).text_color(t.text3).child("Choose any"))),
            )
            .child(div().text_size(px(15.)).line_height(px(22.)).text_color(t.text).child(SharedString::from(q.question.clone())))
            .child(div().flex().flex_col().gap(px(6.)).children(options))
            .child(
                div()
                    .rounded(px(10.))
                    .border_1()
                    .border_color(gpui::rgb(super::ASK_LINE))
                    .bg(t.box_bg)
                    .px(px(12.))
                    .py(px(6.))
                    .child(input),
            )
            .child(foot)
            .into_any_element()
    }
}
