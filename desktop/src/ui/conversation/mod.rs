// Renders a crate::model::Conversation in the Calm design: the user's bubble,
// markdown replies in Newsreader, folded tool steps, diff cards, the live
// activity line, running agents as a card in the chat, queued messages as
// dashed bubbles.

use crate::model::{Conversation, Id};
use crate::theme;
use gpui::{Context, EventEmitter, IntoElement, Render, Window, div, prelude::*};

pub enum ConversationEvent {
    EditQueued(Id),
    RemoveQueued(Id),
}

pub struct ConversationView {
    conversation: Conversation,
}

impl EventEmitter<ConversationEvent> for ConversationView {}

impl ConversationView {
    pub fn new(conversation: Conversation) -> Self {
        Self { conversation }
    }

    pub fn set_conversation(&mut self, conversation: Conversation, cx: &mut Context<Self>) {
        self.conversation = conversation;
        cx.notify();
    }
}

impl Render for ConversationView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        div()
            .flex_1()
            .p_4()
            .text_color(t.text2)
            .child(format!("{} ({} turns)", self.conversation.title, self.conversation.turns.len()))
    }
}
