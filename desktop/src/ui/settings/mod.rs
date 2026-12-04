// The Settings screen: accounts, providers, channels, schedules, the GitHub
// App, network and the machine itself, as the web's Settings shows them
// (web/src/components/Settings.svelte and what it opens). The shell renders
// it as a screen and never looks inside.
//
// Contract with the shell (do not change the signatures without changing the
// shell): `SettingsView::new(client, cx)` builds it, the shell calls `refresh`
// each time the screen is opened, and the view emits nothing.

use crate::api::Client;
use gpui::{Context, IntoElement, Render, Window, div, prelude::*};

pub struct SettingsView {
    _client: Client,
}

impl SettingsView {
    pub fn new(client: Client, _cx: &mut Context<Self>) -> Self {
        Self { _client: client }
    }

    /// Called by the shell whenever the screen is shown.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        cx.notify();
    }
}

impl Render for SettingsView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().flex().items_center().justify_center().child("Settings")
    }
}
