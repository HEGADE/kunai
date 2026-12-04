// The message box (Calm, "C1 Quiet"): only what you type; + and settings on
// the left; the model as plain text and one Stop/Send button on the right.

use crate::theme;
use gpui::{Context, EventEmitter, IntoElement, Render, Window, div, prelude::*};

pub enum ComposerEvent {
    Send(String),
    Stop,
    Attach,
    OpenSettings,
    PickModel,
}

pub struct Composer {
    running: bool,
    model_label: String,
    effort_label: Option<String>,
}

impl EventEmitter<ComposerEvent> for Composer {}

impl Composer {
    pub fn new() -> Self {
        Self { running: false, model_label: String::new(), effort_label: None }
    }

    pub fn set_state(&mut self, running: bool, model_label: String, effort_label: Option<String>, cx: &mut Context<Self>) {
        self.running = running;
        self.model_label = model_label;
        self.effort_label = effort_label;
        cx.notify();
    }
}

impl Default for Composer {
    fn default() -> Self {
        Self::new()
    }
}

impl Render for Composer {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        div().p_4().text_color(t.text3).child(format!("Reply to kunai… [{}]", self.model_label))
    }
}
