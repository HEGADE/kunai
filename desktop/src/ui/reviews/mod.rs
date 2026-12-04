// The Reviews screen: pull requests to review and the reviews kunai has made
// (the web's Home pull-request card, ReviewView.svelte and
// web/src/components/review/*, over /api/github/* and
// /api/sessions/{id}/review*). The shell renders it as a screen.
//
// Contract with the shell (do not change the signatures without changing the
// shell): `ReviewsView::new(client, cx)` builds it, the shell calls `refresh`
// each time the screen is opened, and the view emits `ReviewsEvent` for what
// the shell has to do.

use crate::api::Client;
use gpui::{Context, EventEmitter, IntoElement, Render, Window, div, prelude::*};

pub enum ReviewsEvent {
    /// Open this session's conversation (a review is an ordinary session).
    OpenSession(String),
}

pub struct ReviewsView {
    _client: Client,
}

impl EventEmitter<ReviewsEvent> for ReviewsView {}

impl ReviewsView {
    pub fn new(client: Client, _cx: &mut Context<Self>) -> Self {
        Self { _client: client }
    }

    /// Called by the shell whenever the screen is shown.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        cx.notify();
    }
}

impl Render for ReviewsView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().flex().items_center().justify_center().child("Reviews")
    }
}
