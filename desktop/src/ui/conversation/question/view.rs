// The question card as drawn: a white card on the canvas with a hairline and
// a soft shadow, the ask colour spent on one small mark. A header row (the
// question's own short header, "Choose any" when it takes several, where you
// are in a several-question ask, and dismiss), the question at reading size,
// the options as compact numbered rows, Other as one more row, and one
// primary button.
//
// Every text here wraps inside the card. An option's words sit in a flex
// column, and a flex item will not shrink below its content's width unless
// told it may (min_w_0): without it a long description set on one line and
// ran out past the card's edge, which was the bug in the first card.

use super::super::parts::ic;
use super::super::ConversationView;
use super::QuestionForm;
use crate::model::{PermissionAsk, Question};
use crate::theme::{self, Theme};
use crate::ui::composer::Composer;
use gpui::{
    AnyElement, BoxShadow, Context, ElementId, Entity, FontWeight, IntoElement, ParentElement, SharedString, Styled, Window,
    div, hsla, point, prelude::*, px, transparent_black,
};

/// A picked row: the clay accent at a whisper, and its edge a step deeper.
fn sel_bg() -> gpui::Rgba {
    crate::theme::pick(0xfbf2ed, 0x1f1008)
}
fn sel_line() -> gpui::Rgba {
    crate::theme::pick(0xefd2c4, 0x6a321c)
}
/// A row under the pointer.
fn hover_bg() -> gpui::Rgba {
    crate::theme::pick(0xf6f4ef, 0x0e0e0e)
}

fn shadow() -> Vec<BoxShadow> {
    vec![
        BoxShadow { color: hsla(40. / 360., 0.33, 0.18, 0.04 * crate::theme::calm().shadow), offset: point(px(0.), px(1.)), blur_radius: px(2.), spread_radius: px(0.), inset: false },
        BoxShadow { color: hsla(40. / 360., 0.33, 0.18, 0.06 * crate::theme::calm().shadow), offset: point(px(0.), px(4.)), blur_radius: px(14.), spread_radius: px(0.), inset: false },
    ]
}

/// The key that picks a row, drawn as a small key.
fn keycap(label: impl Into<SharedString>, t: &Theme) -> gpui::Div {
    div()
        .flex_none()
        .size(px(20.))
        .rounded(px(6.))
        .border_1()
        .border_color(t.line)
        .bg(t.canvas)
        .flex()
        .items_center()
        .justify_center()
        .font_family(theme::MONO)
        .text_size(px(11.))
        .line_height(px(14.))
        .text_color(t.text3)
        .child(label.into())
}

/// The radio or checkbox: what kind of choice this is, and whether it is made.
fn mark(multi: bool, on: bool, t: &Theme) -> gpui::Svg {
    let name = match (multi, on) {
        (true, true) => "check-square",
        (true, false) => "square",
        (false, true) => "check-circle-fill",
        (false, false) => "circle",
    };
    ic(name, 16., if on { t.accent } else { t.text3 })
}

/// A row's frame: picked, or answering the pointer.
fn row(id: ElementId, on: bool, t: &Theme) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex()
        .items_start()
        .gap(px(10.))
        .px(px(10.))
        .py(px(8.))
        .rounded(px(10.))
        .border_1()
        .border_color(if on { sel_line() } else { transparent_black().into() })
        .when(on, |d| d.bg(sel_bg()))
        .when(!on, |d| d.hover(|s| s.bg(hover_bg())))
        .cursor_pointer()
        .text_color(t.text)
}

fn small_button(id: &'static str, icon: &'static str, enabled: bool, t: &Theme) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .size(px(24.))
        .rounded(px(7.))
        .flex()
        .items_center()
        .justify_center()
        .when(enabled, |d| d.cursor_pointer().hover(|s| s.bg(theme::calm().sunk)).active(|s| s.opacity(crate::ui::motion::press::DIM)))
        .child(ic(icon, 14., if enabled { t.text2 } else { t.line_strong }))
}

impl ConversationView {
    pub(in crate::ui::conversation) fn render_question(
        &mut self,
        _ix: usize,
        p: PermissionAsk,
        more: usize,
        t: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.form_for(&p, window, cx);
        let Some(form) = self.question.as_mut() else { return div().into_any_element() };
        if std::mem::take(&mut form.want_focus) {
            Self::q_take_focus(form, window, cx);
        }
        let QuestionForm { state: s, focus, editing, input, .. } = form;
        let (n, step, picks, answered, last) = (s.len(), s.step.min(s.len().saturating_sub(1)), s.current().clone(), s.answered(), s.last());
        let (focus, editing, input) = (focus.clone(), *editing, input.clone());
        let Some(q): Option<&Question> = p.questions.get(step) else { return div().into_any_element() };
        let focused = focus.contains_focused(window, cx);
        let multi = q.multi;

        let head = self.question_head(q, step, n, more, t, cx);
        let options: Vec<_> = q.options.iter().enumerate().map(|(i, o)| {
            let on = picks.options.contains(&i);
            row(ElementId::NamedInteger("q-opt".into(), i as u64), on, t)
                .on_click(cx.listener(move |this, _, window, cx| this.q_pick(i, window, cx)))
                .child(keycap((i + 1).to_string(), t))
                .child(div().flex_none().pt(px(2.)).child(mark(multi, on, t)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(1.))
                        .child(
                            div()
                                .text_size(px(14.))
                                .line_height(px(20.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(SharedString::from(o.label.clone())),
                        )
                        .when(!o.description.is_empty(), |d| {
                            d.child(
                                div()
                                    .text_size(px(13.))
                                    .line_height(px(19.))
                                    .text_color(t.text3)
                                    .child(SharedString::from(o.description.clone())),
                            )
                        }),
                )
        }).collect();
        let other = self.other_row(q.options.len(), multi, editing, &picks, &input, t, cx);

        let primary = div()
            .id("q-primary")
            .h(px(32.))
            .pl(px(14.))
            .pr(px(if focused { 10. } else { 14. }))
            .rounded(px(10.))
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(px(13.5))
            .font_weight(FontWeight::MEDIUM)
            .when(answered, |d| {
                d.bg(t.accent).text_color(t.on_accent).cursor_pointer().hover(|s| s.opacity(0.9)).on_click(
                    cx.listener(|this, _, window, cx| this.q_primary(window, cx)),
                )
            })
            .when(!answered, |d| d.bg(t.sunk).text_color(t.text3))
            .child(if last { "Submit" } else { "Next" })
            // The shortcut, only while it would work: Enter goes to whatever
            // has the keyboard, which is the composer until the card is used.
            .when(focused, |d| {
                d.child(ic("arrow-elbow-down-left", 13., if answered { t.on_accent } else { t.text3 }).opacity(0.85))
            });
        let foot = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .pt(px(10.))
            .when(focused, |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_size(px(12.))
                        .text_color(t.text3)
                        .child(keycap("esc", t).w(px(30.)))
                        .child("to dismiss"),
                )
            })
            .child(div().flex_1())
            .when(n > 1, |d| {
                d.child(
                    div()
                        .id("q-skip")
                        .h(px(32.))
                        .px(px(12.))
                        .rounded(px(10.))
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .text_size(px(13.5))
                        .text_color(t.text2)
                        .hover(|s| s.bg(theme::calm().sunk))
                        .child(if last { "Skip and submit" } else { "Skip" })
                        .on_click(cx.listener(|this, _, window, cx| this.q_skip(window, cx))),
                )
            })
            .child(primary);

        div()
            .id("question-card")
            .key_context("KunaiQuestion")
            .track_focus(&focus)
            .on_key_down(cx.listener(Self::q_key))
            // The keyboard goes back where it came from when the card goes.
            .capture_any_mouse_down(cx.listener(|this, _, window, cx| {
                if let Some(q) = this.question.as_mut()
                    && !q.focus.contains_focused(window, cx)
                {
                    q.restore = window.focused(cx);
                }
            }))
            .w_full()
            .flex()
            .flex_col()
            .px(px(16.))
            .pt(px(14.))
            .pb(px(14.))
            .rounded(px(18.))
            .bg(t.box_bg)
            .border_1()
            .border_color(if focused { t.line_strong } else { t.line })
            .shadow(shadow())
            .child(head)
            .child(
                div()
                    .pt(px(8.))
                    .px(px(2.))
                    .text_size(px(15.))
                    .line_height(px(23.))
                    .text_color(t.text)
                    .child(SharedString::from(q.question.clone())),
            )
            .child(div().mx(px(-6.)).pt(px(10.)).flex().flex_col().gap(px(2.)).children(options).child(other))
            .child(foot)
            .into_any_element()
    }

    /// The header row: the one amber mark, the question's own header, how it
    /// is answered, where you are among several, and dismiss.
    fn question_head(&self, q: &Question, step: usize, n: usize, more: usize, t: &Theme, cx: &mut Context<Self>) -> gpui::Div {
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .h(px(24.))
            .px(px(2.))
            .text_size(px(12.5))
            .child(ic("chat-circle-text-fill", 15., t.ask))
            .when(!q.header.is_empty(), |d| {
                d.child(
                    div()
                        .px(px(7.))
                        .py(px(1.))
                        .rounded(px(6.))
                        .bg(t.sunk)
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.text2)
                        .child(SharedString::from(q.header.clone())),
                )
            })
            .when(q.header.is_empty(), |d| d.child(div().text_color(t.text2).child("Claude is asking")))
            .when(q.multi, |d| d.child(div().text_color(t.text3).child("Choose any")))
            .child(div().flex_1())
            .when(more > 0, |d| d.child(div().text_color(t.text3).child(SharedString::from(format!("+{more} more")))))
            .when(n > 1, |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(2.))
                        .child(small_button("q-prev", "caret-left", step > 0, t).when(step > 0, |b| {
                            b.on_click(cx.listener(move |this, _, window, cx| this.q_go(step - 1, window, cx)))
                        }))
                        .child(
                            div()
                                .px(px(4.))
                                .font_family(theme::MONO)
                                .text_size(px(12.))
                                .text_color(t.text3)
                                .child(SharedString::from(format!("{} of {n}", step + 1))),
                        )
                        .child(small_button("q-next", "caret-right", step + 1 < n, t).when(step + 1 < n, |b| {
                            b.on_click(cx.listener(move |this, _, window, cx| this.q_go(step + 1, window, cx)))
                        })),
                )
            })
            .child(
                small_button("q-dismiss", "x", true, t)
                    .tooltip(|_, cx| crate::ui::tip::tip("Dismiss without answering", None, cx))
                    .on_click(cx.listener(|this, _, window, cx| this.q_dismiss(window, cx))),
            )
    }

    /// Other: one more row, numbered after the options. At rest it reads as
    /// the field it opens into; picked, it is that field.
    #[allow(clippy::too_many_arguments)]
    fn other_row(
        &self,
        options: usize,
        multi: bool,
        editing: bool,
        picks: &super::state::Picks,
        input: &Entity<Composer>,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let on = picks.other_on && (editing || !picks.other.trim().is_empty());
        // While the field is open the row is the field's; the mark alone
        // still switches Other (unticks it on a multiple choice).
        let mark_el = div()
            .id("q-other-mark")
            .flex_none()
            .pt(px(5.))
            .child(mark(multi, picks.other_on, t))
            .when(editing, |d| d.on_click(cx.listener(|this, _, window, cx| this.q_other(window, cx))));
        let base = row("q-other".into(), on, t).child(keycap((options + 1).to_string(), t).mt(px(3.))).child(mark_el);
        if editing {
            base.cursor_default().child(div().flex_1().min_w_0().child(input.clone())).into_any_element()
        } else {
            let typed = picks.other.trim();
            base.on_click(cx.listener(|this, _, window, cx| this.q_other(window, cx)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .py(px(3.))
                        .text_size(px(14.))
                        .line_height(px(21.))
                        .text_color(if typed.is_empty() { t.text3 } else { t.text2 })
                        .child(SharedString::from(if typed.is_empty() { "Type another answer\u{2026}".to_string() } else { typed.to_string() })),
                )
                .into_any_element()
        }
    }
}
