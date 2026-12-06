// A permission ask in an opened session, and the panel's one button.
//
// The ask is a white card on the canvas with a warm edge: what wants doing,
// the command or path in mono on the sunk fill, and Deny and Allow with the
// keys that do the same (Cmd+N, Cmd+Y). The button is shared with the
// actions under the reply field, so Stop and Open in kunai read as the same
// kind of thing as Allow and Deny.

use super::*;

/// How strongly a button asks to be pressed.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Tone {
    /// The answer you most likely want (Allow): the accent, white words.
    Primary,
    /// A real action that is not the default (Deny, Stop): white, a hairline.
    Secondary,
    /// A way elsewhere (Open in kunai): words only until hovered.
    Quiet,
}

/// The panel's one button: a label and the key that does the same, as a cap.
pub(super) fn action_button(id: &'static str, label: &'static str, keys: String, tone: Tone) -> gpui::Stateful<gpui::Div> {
    let t = theme::calm();
    control(div().id(id))
        .flex_none()
        .h(px(28.))
        .pl(px(10.))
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
            Tone::Primary => d.bg(t.accent).text_color(rgb(0xffffff)).hover(|s| s.opacity(0.9)),
            Tone::Secondary => d.bg(t.box_bg).border_1().border_color(t.line_strong).text_color(t.text).hover(|s| s.bg(theme::calm().canvas)),
            Tone::Quiet => d.text_color(t.text2).hover(|s| s.bg(theme::calm().sunk).text_color(theme::calm().text)),
        })
        .child(label)
        .child(
            div()
                .flex_none()
                .min_w(px(18.))
                .h(px(18.))
                .px(px(4.))
                .rounded(px(4.))
                .flex()
                .items_center()
                .justify_center()
                .font_family(theme::MONO)
                .text_size(px(10.5))
                .font_weight(FontWeight::NORMAL)
                .map(|d| match tone {
                    Tone::Primary => d.bg(rgba(0xffffff2e)).text_color(rgb(0xfbe3d9)),
                    _ => d.bg(theme::calm().sunk).text_color(theme::calm().text3),
                })
                .child(keys),
        )
}

impl QuickPanel {
    /// A permission ask, between the reply and the field, with its two answers.
    pub(super) fn render_ask(&mut self, a: QuickAsk, more: usize, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::calm();
        let p = primary();
        div()
            .flex_none()
            .mx(px(14.))
            .mb(px(8.))
            .p(px(14.))
            .rounded(px(12.))
            .bg(t.box_bg)
            .border_1()
            .border_color(rgba(0xb8620e40))
            .shadow(vec![BoxShadow {
                color: hsla(30. / 360., 0.5, 0.2, 0.05),
                offset: point(px(0.), px(1.)),
                blur_radius: px(3.),
                spread_radius: px(0.),
                inset: false,
            }])
            .flex()
            .flex_col()
            .gap(px(10.))
            // The header already says it needs you: the card says what for.
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(svg().path(icon("bell")).size(px(15.)).text_color(t.ask))
                    .child(div().flex_1().min_w_0().truncate().text_size(px(14.)).font_weight(FontWeight::MEDIUM).text_color(t.text).child(a.title.clone()))
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(12.))
                            .text_color(t.text3)
                            .child(if more > 0 { format!("{} \u{b7} +{more} more", a.tool) } else { a.tool.clone() }),
                    ),
            )
            .when_some(a.detail.clone(), |d, detail| {
                d.child(
                    div()
                        .px(px(10.))
                        .py(px(7.))
                        .rounded(px(8.))
                        .bg(t.sunk)
                        .font_family(theme::MONO)
                        .text_size(px(12.5))
                        .line_height(px(18.))
                        .text_color(t.text)
                        .line_clamp(4)
                        .child(detail),
                )
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(action_button("quick-deny", "Deny", format!("{p}N"), Tone::Secondary).on_click(cx.listener(|this, _, _, cx| this.answer(false, cx))))
                    .child(action_button("quick-allow", "Allow", format!("{p}Y"), Tone::Primary).on_click(cx.listener(|this, _, _, cx| this.answer(true, cx)))),
            )
            .with_animation(ElementId::Name(format!("ask-{}", a.id).into()), motion::arrive(motion::SETTLE), |d, p| {
                d.opacity(p).relative().top(px(motion::travel::RISE * (1. - p)))
            })
            .into_any_element()
    }
}
