// Cards inside the conversation that are not replies: a queued prompt, a
// permission ask, the model's reasoning, and the gutter that lines replies up.

use super::*;

/// The ask's warm amber wash and edge, quieter than the status colour itself.
pub(super) const ASK_BG: u32 = 0xfdf3e6;

pub(super) const ASK_LINE: u32 = 0xf1d6b0;

pub(super) fn ask_card() -> gpui::Div {
    div().flex().flex_col().gap(px(10.)).p(px(16.)).rounded(px(16.)).bg(rgb(ASK_BG)).border_1().border_color(rgb(ASK_LINE))
}

pub(super) fn ask_head(label: &'static str, tool: Option<String>, more: usize, t: &Theme) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .text_size(px(12.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(t.ask)
        .child(ic("shield-warning-fill", 15., t.ask))
        .child(label)
        .when_some(tool, |d, tool| {
            d.child(div().font_weight(FontWeight::NORMAL).text_color(t.text3).font_family(theme::MONO).child(SharedString::from(tool)))
        })
        .when(more > 0, |d| {
            d.child(div().ml_auto().font_weight(FontWeight::NORMAL).text_color(t.text3).child(SharedString::from(format!("+{more} more"))))
        })
}

pub(super) fn ask_button(id: impl Into<ElementId>, label: impl Into<SharedString>, primary: bool, t: &Theme) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .h(px(32.))
        .px(px(14.))
        .rounded(px(10.))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .text_size(px(13.5))
        .font_weight(FontWeight::MEDIUM)
        .when(primary, |d| d.bg(t.accent).text_color(rgb(0xffffff)).hover(|s| s.opacity(0.9)))
        .when(!primary, |d| d.bg(t.box_bg).border_1().border_color(t.line_strong).text_color(t.text).hover(|s| s.bg(theme::calm().sunk)))
        .child(label.into())
        .active(|s| s.opacity(motion::press::DIM))
}

/// The model's reasoning: quiet mono, beneath what it says.
pub(super) fn thinking(text: &str, sel: &SelHandle, row: usize, t: &Theme) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .pl(px(12.))
        .border_l_2()
        .border_color(t.line)
        .child(div().flex().items_center().gap(px(6.)).text_size(px(12.)).text_color(t.text3).child(ic("brain", 13., t.text3)).child("Thinking"))
        .child(
            div()
                .font_family(theme::MONO)
                .text_size(px(12.5))
                .line_height(px(19.))
                .text_color(t.text3)
                .child(markdown::selectable_text(sel, (row, 900), text.to_string(), None)),
        )
        .into_any_element()
}

/// A reply row: the avatar column (or its empty space) and the content.
pub(super) fn with_gutter(avatar: Option<crate::ui::brand::Brand>, el: AnyElement, t: &Theme) -> AnyElement {
    div()
        .flex()
        .gap(px(14.))
        .child(match avatar {
            Some(brand) => parts::avatar(brand, t),
            None => div().flex_none().w(px(28.)).into_any_element(),
        })
        .child(div().flex_1().min_w_0().child(el))
        .into_any_element()
}

impl ConversationView {
    pub(super) fn render_queued(&self, qi: usize, q: crate::model::Queued, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let id = q.id.clone();
        let edit_id = id.clone();
        let now_id = id.clone();
        let steer = q.steer;
        let action = |eid: ElementId, name: &'static str| {
            div()
                .id(eid)
                .size(px(22.))
                .rounded(px(6.))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|s| s.bg(theme::calm().sunk))
                .child(ic(name, 16., t.text2))
        };
        // Its files first, as a sent message shows them; a picture sent on its
        // own drew an empty dashed bubble before.
        let files = (!q.attachments.is_empty())
            .then(|| div().flex().flex_wrap().justify_end().gap(px(6.)).children(q.attachments.iter().map(|a| parts::file_chip(a, t))));
        let text = q.text.trim().to_string();
        div()
            .flex()
            .flex_col()
            .items_end()
            .gap(px(6.))
            .children(files)
            .when(!text.is_empty(), |d| d.child(
                div()
                    .max_w(px(560.))
                    .border(px(1.5))
                    .border_dashed()
                    .border_color(rgb(parts::QUEUED_LINE))
                    .rounded(px(16.))
                    .px(px(16.))
                    .py(px(10.))
                    .text_size(px(15.))
                    .line_height(px(24.))
                    .text_color(t.text2)
                    .child(SharedString::from(text)),
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(12.5))
                    .text_color(t.text3)
                    .child(ic(if steer { "paper-plane-tilt" } else { "hourglass-medium" }, 14., t.text3))
                    .child(if steer {
                        "Sent \u{b7} the agent reads it at its next step"
                    } else {
                        "Queued \u{b7} sends when this turn ends"
                    })
                    // Once sent the CLI holds it, so there is nothing to edit or cancel.
                    .when(!steer, |d| d.child(
                        div()
                            .flex()
                            .gap(px(2.))
                            .ml(px(4.))
                            .child(
                                action(ElementId::NamedInteger("q-now".into(), qi as u64), "paper-plane-tilt")
                                    .tooltip(|_, cx| crate::ui::tip::tip("Send now", Some("The running turn reads it at its next step".into()), cx))
                                    .on_click(cx.listener(move |_, _, _, cx| {
                                        cx.emit(ConversationEvent::SendNowQueued(now_id.clone()))
                                    })),
                            )
                            .child(action(ElementId::NamedInteger("q-edit".into(), qi as u64), "pencil-simple").on_click(
                                cx.listener(move |_, _, _, cx| cx.emit(ConversationEvent::EditQueued(edit_id.clone()))),
                            ))
                            .child(
                                action(ElementId::NamedInteger("q-remove".into(), qi as u64), "x")
                                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(ConversationEvent::RemoveQueued(id.clone())))),
                            ),
                    )),
            )
            .into_any_element()
    }

    /// The ask as a card in the chat, where the agent stopped: what it wants
    /// to do, and the three answers the web gives (deny, allow, always allow).
    pub(super) fn render_permission(&self, p: PermissionAsk, more: usize, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let answer = |id: Id, allow: bool, always: bool| {
            cx.listener(move |_, _, _, cx| cx.emit(ConversationEvent::Answer { id: id.clone(), allow, always }))
        };
        let head = ask_head(if p.question { "Claude has a question" } else { "Needs you" }, (!p.question).then(|| p.tool.clone()), more, t);
        let actions = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .when(!p.question, |d| {
                d.child(
                    div()
                        .id("perm-always")
                        .flex_1()
                        .cursor_pointer()
                        .text_size(px(13.))
                        .text_color(t.text2)
                        .hover(|s| s.text_color(theme::calm().text))
                        .child(SharedString::from(format!("Always allow {} this session", p.tool)))
                        .on_click(answer(p.id.clone(), true, true)),
                )
            })
            .when(p.question, |d| d.child(div().flex_1()))
            .child(ask_button("perm-deny", "Deny", false, t).on_click(answer(p.id.clone(), false, false)))
            .child(ask_button("perm-allow", "Allow", true, t).on_click(answer(p.id.clone(), true, false)));
        ask_card()
            .child(head)
            .child(div().text_size(px(15.)).line_height(px(22.)).text_color(t.text).child(SharedString::from(p.title.clone())))
            .when_some(p.detail.clone(), |d, detail| {
                d.child(
                    div()
                        .px(px(12.))
                        .py(px(9.))
                        .rounded(px(10.))
                        .bg(t.box_bg)
                        .border_1()
                        .border_color(rgb(ASK_LINE))
                        .font_family(theme::MONO)
                        .text_size(px(12.5))
                        .line_height(px(19.))
                        .text_color(t.text)
                        .child(SharedString::from(detail)),
                )
            })
            .child(actions)
            .into_any_element()
    }
}
