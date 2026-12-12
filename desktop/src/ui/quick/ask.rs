// A permission ask in an opened session: what wants doing, the command or
// path in mono, and Deny and Allow with the keys that do the same (Cmd+N,
// Cmd+Y). It sits on the glass in the reply field's own box (the same white,
// the same half-pixel edge), so the two read as one family, and Allow is set
// in ink like the send button: the answer you most likely want.

use super::brief::line_count;
use super::detail::FIELD_X;
use super::*;

/// The command shown at most this many lines, and how many mono characters
/// a line holds across the card.
const DETAIL_LINES: usize = 3;
const DETAIL_COLS: usize = 72;
const DETAIL_LINE: f32 = 18.;
/// The card's parts, so its height is known before it is drawn.
const PAD_Y: f32 = 10.;
const TITLE_H: f32 = 20.;
const GAP: f32 = 8.;
const BUTTON_H: f32 = 28.;

/// How strongly a button asks to be pressed.
#[derive(Clone, Copy, PartialEq)]
enum Tone {
    /// The answer you most likely want (Allow): ink, white words.
    Primary,
    /// A real answer that is not the default (Deny): white, a hairline.
    Secondary,
}

/// One of the ask's two buttons: a label and the key that does the same.
fn answer_button(id: &'static str, label: &'static str, keys: String, tone: Tone) -> gpui::Stateful<gpui::Div> {
    control(div().id(id))
        .flex_none()
        .h(px(BUTTON_H))
        .pl(px(11.))
        .pr(px(5.))
        .rounded(px(8.))
        .flex()
        .items_center()
        .gap(px(8.))
        .cursor_pointer()
        .text_size(px(12.5))
        .font_weight(FontWeight::MEDIUM)
        .active(|s| s.opacity(motion::press::DIM))
        .map(|d| match tone {
            Tone::Primary => d.bg(glass::ink()).text_color(crate::theme::pick(0xffffff, 0x000000)).hover(|s| s.opacity(0.88)),
            Tone::Secondary => d.bg(crate::theme::pick(0xffffff, 0x161616)).shadow(glass::field_edge()).text_color(glass::ink()).hover(|s| s.bg(glass::chip())),
        })
        .child(label)
        .child(
            div()
                .flex_none()
                .h(px(18.))
                .px(px(5.))
                .rounded(px(4.))
                .flex()
                .items_center()
                .font_family(theme::MONO)
                .text_size(px(10.5))
                .font_weight(FontWeight::NORMAL)
                .map(|d| match tone {
                    Tone::Primary => d.bg(crate::theme::pick_a(0xffffff26, 0x00000026)).text_color(crate::theme::pick_a(0xffffffcc, 0x000000cc)),
                    Tone::Secondary => d.bg(glass::chip()).text_color(glass::t3()),
                })
                .child(keys),
        )
}

impl QuickPanel {
    /// A permission ask, between the reply and the field, with its two
    /// answers; and how tall it is.
    pub(super) fn render_ask(&mut self, a: QuickAsk, more: usize, cx: &mut Context<Self>) -> (AnyElement, f32) {
        let p = primary();
        let lines = a.detail.as_deref().map(|d| line_count(d, DETAIL_COLS).min(DETAIL_LINES));
        let detail_h = lines.map(|n| n as f32 * DETAIL_LINE + 12.);
        let height = PAD_Y + TITLE_H + detail_h.map_or(0., |h| GAP + h) + GAP + BUTTON_H + PAD_Y;
        let el = div()
            .flex_none()
            .mx(px(FIELD_X))
            .mt(px(10.))
            .h(px(height))
            .py(px(PAD_Y))
            .px(px(EDGE - FIELD_X))
            .rounded(px(13.))
            .bg(glass::field())
            .shadow(glass::field_edge())
            .flex()
            .flex_col()
            .gap(px(GAP))
            // The header already says it needs you: the card says what for.
            .child(
                div()
                    .h(px(TITLE_H))
                    .flex()
                    .items_center()
                    .gap(px(SLOT_GAP))
                    .child(div().flex_none().size(px(SLOT)).flex().items_center().justify_center().child(
                        div().size(px(8.)).rounded_full().bg(glass::clay()),
                    ))
                    .child(div().flex_1().min_w_0().truncate().text_size(px(13.5)).font_weight(FontWeight::MEDIUM).text_color(glass::ink()).child(a.title.clone()))
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(12.))
                            .text_color(glass::t3())
                            .child(if more > 0 { format!("{} \u{b7} +{more} more", a.tool) } else { a.tool.clone() }),
                    ),
            )
            .when_some(a.detail.clone().zip(detail_h), |d, (detail, h)| {
                d.child(
                    div()
                        .h(px(h))
                        .px(px(10.))
                        .py(px(6.))
                        .rounded(px(8.))
                        .bg(crate::theme::pick_a(0x3c32280f, 0xffffff0f))
                        .overflow_hidden()
                        .font_family(theme::MONO)
                        .text_size(px(12.5))
                        .line_height(px(DETAIL_LINE))
                        .text_color(glass::ink())
                        .line_clamp(DETAIL_LINES)
                        .child(detail),
                )
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(answer_button("quick-deny", "Deny", format!("{p}N"), Tone::Secondary).on_click(cx.listener(|this, _, _, cx| this.answer(false, cx))))
                    .child(answer_button("quick-allow", "Allow", format!("{p}Y"), Tone::Primary).on_click(cx.listener(|this, _, _, cx| this.answer(true, cx)))),
            )
            .with_animation(ElementId::Name(format!("ask-{}", a.id).into()), motion::arrive(motion::SETTLE), |d, p| {
                d.opacity(p).relative().top(px(motion::travel::RISE * (1. - p)))
            })
            .into_any_element();
        (el, height)
    }
}
