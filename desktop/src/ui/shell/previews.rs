// Seeing what the agent built (the web's Previews): the dev servers the open
// session is running, each with a way to open it and, on a tailnet, to put it
// where another device can reach it. It sits on the composer, matched to its
// width, and is not there at all while the session serves nothing.

use super::net::Preview;
use super::actions::tip;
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

    /// The servers as a row of small pills on the composer's left edge, one
    /// per port, in the same register as the running-agents pill: the port
    /// and what serves it, then icon buttons to open, share and put it away.
    /// Where it is reachable is said by the share icon's colour and its
    /// tooltip rather than by a line of text in every row.
    pub(super) fn render_previews(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = theme::calm();
        if self.open.as_ref().map(|o| &o.id) != Some(&self.previews.id) || self.previews.servers.is_empty() {
            return None;
        }
        let servers = self.previews.servers.clone();
        let shown: Vec<&Preview> = servers.iter().filter(|s| !s.hidden).collect();
        let hidden = servers.len() - shown.len();
        let busy = self.previews.busy;

        let mut row = div().flex().flex_wrap().items_center().gap(px(6.)).text_size(px(12.5));
        for s in &shown {
            let port = s.port;
            let idle = busy == 0;
            let mut pill = div()
                .flex()
                .items_center()
                .gap(px(6.))
                .h(px(30.))
                .pl(px(10.))
                .pr(px(3.))
                .rounded(px(15.))
                .bg(t.box_bg)
                .border_1()
                .border_color(if s.forwarding { t.ok } else { t.line })
                .child(ico("globe-simple", 13., if s.forwarding { t.ok } else { t.text3 }))
                .child(div().flex_none().font_family(theme::MONO).text_size(px(12.)).font_weight(FontWeight::MEDIUM).child(format!(":{port}")))
                .child(
                    div()
                        .max_w(px(140.))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_color(t.text3)
                        .child(s.command.clone()),
                )
                .child(div().w(px(2.)));
            if let Some(link) = self.preview_link(s) {
                pill = pill.child(
                    mini(SharedString::from(format!("pv-open-{port}")), "arrow-square-out", t.text2, "Open", None).on_click(
                        move |_: &ClickEvent, _, cx| cx.open_url(&link),
                    ),
                );
            }
            // Sharing puts the port on the tailnet; a port already reachable
            // there without kunai has nothing to share.
            if s.forwarding || s.url.is_empty() {
                let on = !s.forwarding;
                let (title, note) = if s.forwarding {
                    ("Stop sharing", "Shared on your tailnet")
                } else if busy == port {
                    ("Sharing\u{2026}", "Putting it on your tailnet")
                } else {
                    ("Share on your tailnet", "Only this machine can open it now")
                };
                let what = if on { "Could not share it" } else { "Could not stop sharing it" };
                let mut b = mini(
                    SharedString::from(format!("pv-fwd-{port}")),
                    "share-network",
                    if s.forwarding { t.ok } else { t.text2 },
                    title,
                    Some(note.into()),
                );
                if idle {
                    b = b.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.preview_act(port, what, move |c, id| c.forward_preview(id, port, on), cx)
                    }));
                }
                pill = pill.child(b);
            } else {
                pill = pill.child(
                    div()
                        .id(SharedString::from(format!("pv-where-{port}")))
                        .size(px(24.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(ico("share-network", 13., t.text3))
                        .tooltip(|_, cx| tip("On your tailnet", None, cx)),
                );
            }
            pill = pill.child(
                mini(SharedString::from(format!("pv-hide-{port}")), "x", t.text3, "Hide", None).on_click(cx.listener(
                    move |this, _: &ClickEvent, _, cx| {
                        this.preview_act(port, "Could not remove it", move |c, id| c.hide_preview(id, port, true), cx)
                    },
                )),
            );
            row = row.child(pill);
        }
        // Always said, never merely absent: it is the way back, and the only
        // thing that tells a server held back from one that is missing.
        if hidden > 0 {
            let ports: Vec<i64> = servers.iter().filter(|s| s.hidden).map(|s| s.port).collect();
            row = row.child(
                div()
                    .id("pv-show")
                    .h(px(30.))
                    .px(px(10.))
                    .rounded(px(15.))
                    .flex()
                    .items_center()
                    .text_color(t.text3)
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::calm().sunk).text_color(theme::calm().text2))
                    .child(format!("{hidden} hidden \u{b7} Show"))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        let ports = ports.clone();
                        this.preview_act(
                            -1,
                            "Could not bring it back",
                            move |c, id| ports.iter().try_for_each(|p| c.hide_preview(id, *p, false)),
                            cx,
                        )
                    })),
            );
        }
        // Inset like the composer's own box, so the pills start on its left
        // edge instead of hanging out past both sides of it.
        Some(div().px(px(COMPOSER_INSET)).pb(px(8.)).child(row).into_any_element())
    }
}

/// The composer draws its box inside this much side padding of its own.
const COMPOSER_INSET: f32 = 28.;

/// A 24px round icon button inside a pill, with a tooltip.
fn mini(id: SharedString, icon: &'static str, color: gpui::Rgba, title: &'static str, note: Option<SharedString>) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .size(px(24.))
        .flex_none()
        .rounded(px(12.))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(|s| s.bg(theme::calm().sunk))
        .child(ico(icon, 13., color))
        .tooltip(move |_, cx| tip(title, note.clone(), cx))
}
