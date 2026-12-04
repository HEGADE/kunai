// The Usage screen: what the work cost and how full the quota windows are,
// as the web's Usage page shows it (web/src/components/Usage*.svelte,
// GET /api/usage/stats). The shell renders it as a screen and never looks
// inside.
//
// Contract with the shell (do not change the signatures without changing the
// shell): `UsageView::new(client, cx)` builds it, the shell calls `refresh`
// each time the screen is opened, and the view emits nothing.

use crate::api::Client;
use gpui::{Context, IntoElement, Render, Window, div, prelude::*};

pub struct UsageView {
    _client: Client,
}

impl UsageView {
    pub fn new(client: Client, _cx: &mut Context<Self>) -> Self {
        Self { _client: client }
    }

    /// Called by the shell whenever the screen is shown.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        cx.notify();
    }
}

impl Render for UsageView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().flex().items_center().justify_center().child("Usage")
    }
}
