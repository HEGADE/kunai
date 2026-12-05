// Seeing what the agent built (the web's Previews): the dev servers the open
// session is running, each with a way to open it and, on a tailnet, to put it
// where another device can reach it. It sits on the composer, matched to its
// width, and is not there at all while the session serves nothing.

use super::net::Preview;
use super::overlay::button;
use super::sidebar::ico;
use super::{Screen, Shell, now_ms, toast};
use crate::theme;
use gpui::{AnyElement, ClickEvent, Context, FontWeight, IntoElement, SharedString, div, prelude::*, px};

/// How often the card looks again while a session is on screen.
const EVERY_MS: i64 = 15_000;

#[derive(Default)]
pub(super) struct PreviewCard {
    /// Whose servers these are.
    id: String,
    servers: Vec<Preview>,
    fetched_ms: i64,
    /// The port an action is in flight on.
    busy: i64,
}

impl Shell {
    /// Looks again when the open session changed or the last look is stale.
    pub(super) fn poll_previews(&mut self, force: bool, cx: &mut Context<Self>) {
        if self.screen != Screen::Session {
            return;
        }
        let Some(id) = self.open.as_ref().map(|o| o.id.clone()) else { return };
        let now = now_ms();
        if id != self.previews.id {
            self.previews = PreviewCard { id: id.clone(), fetched_ms: now, ..Default::default() };
        } else if !force && now - self.previews.fetched_ms < EVERY_MS {
            return;
        }
        self.previews.fetched_ms = now;
        let q = id.clone();
        self.call_for(&id.clone(), cx, move |c| c.previews(&q), move |this, res, _| {
            // Context, not an operation anyone asked for: a machine that cannot
            // answer just shows nothing.
            if this.previews.id == id {
                this.previews.servers = res.unwrap_or_default();
            }
        });
    }

    fn preview_act(
        &mut self,
        port: i64,
        what: &'static str,
        work: impl FnOnce(&crate::api::Client, &str) -> anyhow::Result<()> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.previews.busy != 0 {
            return;
        }
        let id = self.previews.id.clone();
        self.previews.busy = port;
        cx.notify();
        self.call_for(&self.previews.id.clone(), cx, move |c| work(c, &id), move |this, res, cx| {
            this.previews.busy = 0;
            if let Err(e) = res {
                toast::error(cx, what, Some(format!("{e:#}")));
            }
            this.poll_previews(true, cx);
        });
    }

    /// Where this computer can open a port: its tailnet address when it has
    /// one, else the machine itself when the session runs on this computer.
    fn preview_link(&self, s: &Preview) -> Option<String> {
        if !s.url.is_empty() {
            return Some(s.url.clone());
        }
        let base = self.session_client(&self.previews.id)?.base().to_string();
        let host = base.split("://").nth(1)?.split(['/', ':']).next()?.to_string();
        let here = host == "localhost" || host == "127.0.0.1" || host == "[::1]" || host.ends_with(".localhost");
        here.then(|| format!("http://localhost:{}", s.port))
    }

    pub(super) fn render_previews(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = theme::calm();
        if self.open.as_ref().map(|o| &o.id) != Some(&self.previews.id) || self.previews.servers.is_empty() {
            return None;
        }
        let servers = self.previews.servers.clone();
        let shown: Vec<&Preview> = servers.iter().filter(|s| !s.hidden).collect();
        let hidden = servers.len() - shown.len();
        let busy = self.previews.busy;

        let mut card = div().flex().flex_col().text_size(px(13.));
        if !shown.is_empty() {
            card = card.rounded(px(12.)).bg(t.box_bg).border_1().border_color(t.line);
        }
        for (i, s) in shown.iter().enumerate() {
            let port = s.port;
            let idle = busy == 0;
            let tag = if s.forwarding {
                ("shared on your tailnet", t.ok)
            } else if !s.url.is_empty() {
                ("on your tailnet", t.text3)
            } else {
                ("this machine only", t.text3)
            };
            let mut row = div()
                .flex()
                .items_center()
                .gap(px(10.))
                .h(px(44.))
                .px(px(12.))
                .when(i > 0, |d| d.border_t_1().border_color(t.line))
                .child(ico("globe-simple", 15., t.text3))
                .child(div().flex_none().font_family(theme::MONO).font_weight(FontWeight::MEDIUM).child(format!(":{port}")))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_color(t.text3)
                        .child(s.command.clone()),
                )
                .child(div().flex_none().text_size(px(12.)).text_color(tag.1).child(tag.0));
            if let Some(link) = self.preview_link(s) {
                row = row.child(
                    button(SharedString::from(format!("pv-open-{port}")), "Open", false, true)
                        .h(px(28.))
                        .px(px(11.))
                        .child(ico("arrow-square-out", 13., t.text2))
                        .gap(px(6.))
                        .on_click(move |_: &ClickEvent, _, cx| cx.open_url(&link)),
                );
            }
            // Sharing puts the port on the tailnet; a port already reachable
            // there without kunai has nothing to share.
            if s.forwarding || s.url.is_empty() {
                let (label, on) = if s.forwarding {
                    ("Stop", false)
                } else if busy == port {
                    ("Sharing\u{2026}", true)
                } else {
                    ("Share", true)
                };
                let what = if on { "Could not share it" } else { "Could not stop sharing it" };
                row = row.child(
                    button(SharedString::from(format!("pv-fwd-{port}")), label, false, idle)
                        .h(px(28.))
                        .px(px(11.))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.preview_act(port, what, move |c, id| c.forward_preview(id, port, on), cx)
                        })),
                );
            }
            row = row.child(
                div()
                    .id(SharedString::from(format!("pv-hide-{port}")))
                    .size(px(26.))
                    .flex_none()
                    .rounded(px(7.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::calm().sunk))
                    .child(ico("x", 12., t.text3))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.preview_act(port, "Could not remove it", move |c, id| c.hide_preview(id, port, true), cx)
                    })),
            );
            card = card.child(row);
        }
        // Always said, never merely absent: it is the way back, and the only
        // thing that tells a server held back from one that is missing.
        if hidden > 0 {
            let ports: Vec<i64> = servers.iter().filter(|s| s.hidden).map(|s| s.port).collect();
            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(30.))
                    .px(px(12.))
                    .text_size(px(12.5))
                    .text_color(t.text3)
                    .when(!shown.is_empty(), |d| d.border_t_1().border_color(t.line))
                    .child(format!("{hidden} hidden"))
                    .child(
                        div()
                            .id("pv-show")
                            .text_color(t.text2)
                            .font_weight(FontWeight::MEDIUM)
                            .cursor_pointer()
                            .hover(|s| s.text_color(theme::calm().text))
                            .child("Show")
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                let ports = ports.clone();
                                this.preview_act(
                                    -1,
                                    "Could not bring it back",
                                    move |c, id| ports.iter().try_for_each(|p| c.hide_preview(id, *p, false)),
                                    cx,
                                )
                            })),
                    ),
            );
        }
        Some(div().pb(px(8.)).child(card).into_any_element())
    }
}
