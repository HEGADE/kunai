// Channels: ways to reach this machine other than the app. Telegram today,
// Slack listed as coming, so this is a list of channels rather than a Telegram
// screen: a new one is another row, not another page.
//
// Closed, a row is a status line readable at a glance ("is it on, is anyone
// waiting"); open, it is everything that channel needs. Pairing is by code:
// somebody messages the bot, gets a code, and it appears here to approve. The
// waiting list is polled so a code read out over the phone shows up on its own.

use super::{SettingsView, fail};
use super::widgets::{self, Dot, Weight, button, card, checkbox, dot};
use crate::api::settings::{ChannelInfo, req, who};
use crate::theme;
use gpui::{AnyElement, Context, FontWeight, IntoElement, SharedString, div, prelude::*, px};

#[derive(Default)]
pub struct State {
    pub channels: Vec<ChannelInfo>,
    loaded: bool,
    error: Option<String>,
    open: Option<String>,
    /// What is being worked on: a channel id, a pairing code or a person id.
    busy: Option<String>,
}

impl SettingsView {
    pub(super) fn load_channels(&mut self, cx: &mut Context<Self>) {
        self.call(req::channels(), cx, |this, res: anyhow::Result<Vec<ChannelInfo>>, _| {
            this.chan.loaded = true;
            match res {
                Ok(l) => this.chan.channels = l,
                Err(e) => this.chan.error = Some(e.to_string()),
            }
        });
    }

    /// Sends a change and takes the channel the server hands back.
    fn channel_change(&mut self, r: crate::api::settings::Req, busy: String, cx: &mut Context<Self>, after: impl FnOnce(&mut Self, &mut Context<Self>) + 'static) {
        self.chan.busy = Some(busy);
        self.chan.error = None;
        self.call(r, cx, move |this, res: anyhow::Result<ChannelInfo>, cx| {
            this.chan.busy = None;
            match res {
                Ok(next) => {
                    if let Some(c) = this.chan.channels.iter_mut().find(|c| c.id == next.id) {
                        *c = next;
                    }
                    after(this, cx);
                }
                Err(e) => {
                    fail(cx, "Telegram did not take that", e);
                    this.load_channels(cx);
                }
            }
        });
    }

    pub(super) fn connect_channel(&mut self, cx: &mut Context<Self>) {
        let token = self.text(&self.inputs.channel_token, cx).trim().to_string();
        let Some(id) = self.chan.open.clone() else { return };
        if token.is_empty() || self.chan.busy.is_some() {
            return;
        }
        self.channel_change(req::set_channel_token(&id, &token), id, cx, |this, cx| Self::set_text(&this.inputs.channel_token, "", cx));
    }

    pub(super) fn render_channels(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::calm();
        let c = &self.chan;
        let mut out = div().flex().flex_col().child(
            div()
                .mb(px(14.))
                .text_size(px(13.5))
                .line_height(px(20.))
                .text_color(t.text2)
                .child("Your files and command output stay here. A channel carries the conversation and the buttons, nothing else."),
        );
        let waiting: usize = c.channels.iter().map(|c| c.waiting.len()).sum();
        if waiting > 0 {
            out = out.child(
                widgets::warn_text(format!("{waiting} {} waiting to be let in.", if waiting == 1 { "person is" } else { "people are" })).mb(px(10.)),
            );
        }
        if let Some(e) = &c.error {
            out = out.child(widgets::bad_text(e.clone()).mb(px(10.)));
        }
        let mut list = card();
        if !c.loaded {
            list = list.child(widgets::row(true).child(dot(Dot::Checking)).child(widgets::sub_text("Checking\u{2026}")));
        }
        let channels = c.channels.clone();
        for (i, ch) in channels.iter().enumerate() {
            let open = self.chan.open.as_deref() == Some(&ch.id) && ch.available;
            let sub = if !ch.available {
                "soon".to_string()
            } else if ch.connected {
                format!("{} {}", ch.people.len(), if ch.people.len() == 1 { "person" } else { "people" })
            } else {
                "not connected".into()
            };
            let id = ch.id.clone();
            let mut head = div()
                .id(SharedString::from(format!("channel-{}", ch.id)))
                .flex()
                .items_center()
                .gap(px(12.))
                .px(px(16.))
                .min_h(px(54.))
                .when(i > 0, |d| d.border_t_1().border_color(t.line))
                .child(dot(if ch.connected { Dot::On } else { Dot::Off }))
                .child(div().flex_1().text_size(px(14.)).font_weight(FontWeight::MEDIUM).child(ch.name.clone()))
                .when(!ch.waiting.is_empty(), |d| {
                    d.child(
                        div()
                            .px(px(8.))
                            .py(px(2.))
                            .rounded_full()
                            .bg(theme::calm().sunk)
                            .text_size(px(11.5))
                            .text_color(theme::calm().ask)
                            .child(format!("{} waiting", ch.waiting.len())),
                    )
                })
                .child(widgets::mono_text(sub).text_color(t.text3));
            if ch.available {
                head = head
                    .cursor_pointer()
                    .hover(|d| d.bg(theme::calm().canvas))
                    .child(widgets::ico(if open { "caret-up" } else { "caret-down" }, 14., t.text3))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.chan.open = if this.chan.open.as_deref() == Some(&id) { None } else { Some(id.clone()) };
                        Self::set_text(&this.inputs.channel_token, "", cx);
                        cx.notify();
                    }));
            } else {
                head = head.opacity(0.6);
            }
            list = list.child(head);
            if open {
                list = list.child(self.render_channel_body(ch, cx));
            }
        }
        out.child(list).into_any_element()
    }

    fn render_channel_body(&mut self, ch: &ChannelInfo, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        let busy = self.chan.busy.clone();
        let is_busy = |k: &str| busy.as_deref() == Some(k);
        let mut body = div().px(px(16.)).pb(px(16.)).pt(px(4.)).flex().flex_col().gap(px(12.));

        // Anyone waiting comes first: it is the only thing here blocking a
        // person on the other end.
        for r in &ch.waiting {
            let (cid, code) = (ch.id.clone(), r.code.clone());
            let (cid2, code2) = (cid.clone(), code.clone());
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .p(px(12.))
                    .rounded(px(10.))
                    .bg(t.canvas)
                    .border_1()
                    .border_color(t.line)
                    .child(div().font_family(theme::MONO).text_size(px(15.)).font_weight(FontWeight::MEDIUM).child(r.code.clone()))
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .child(div().text_size(px(13.5)).font_weight(FontWeight::MEDIUM).child(who(&r.name, &r.username, "")))
                            .child(widgets::sub_text("wants access")),
                    )
                    .child(button(
                        SharedString::from(format!("deny-{code}")),
                        "Deny",
                        Weight::Ghost,
                        !is_busy(&code),
                        cx.listener(move |this, _, _, cx| {
                            this.channel_change(req::answer_channel_request(&cid, &code, false), code.clone(), cx, |_, _| {})
                        }),
                    ))
                    .child(button(
                        SharedString::from(format!("approve-{code2}")),
                        "Approve",
                        Weight::Solid,
                        !is_busy(&code2),
                        cx.listener(move |this, _, _, cx| {
                            this.channel_change(req::answer_channel_request(&cid2, &code2, true), code2.clone(), cx, |_, _| {})
                        }),
                    )),
            );
        }

        if !ch.has_secret {
            let can = !is_busy(&ch.id) && !self.text(&self.inputs.channel_token, cx).trim().is_empty();
            body = body
                .when(!ch.help.is_empty(), |d| d.child(widgets::sub_text(ch.help.clone())))
                .child(
                    div().flex().gap(px(8.)).items_center().child(div().flex_1().child(self.inputs.channel_token.clone())).child(button(
                        "channel-connect",
                        if is_busy(&ch.id) { "Saving\u{2026}" } else { "Connect" },
                        Weight::Solid,
                        can,
                        cx.listener(|this, _, _, cx| this.connect_channel(cx)),
                    )),
                )
                .child(widgets::sub_text("Then message the bot. It replies with a code, and it appears here for you to approve."));
        } else {
            if ch.people.is_empty() {
                body = body.child(widgets::sub_text("Nobody can use it yet. Message the bot and approve the code it gives you."));
            } else {
                let mut people = div().flex().flex_col().rounded(px(10.)).border_1().border_color(t.line);
                for (i, p) in ch.people.iter().enumerate() {
                    let (cid, pid) = (ch.id.clone(), p.id.clone());
                    people = people.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .px(px(12.))
                            .py(px(8.))
                            .when(i > 0, |d| d.border_t_1().border_color(t.line))
                            .child(div().flex_1().text_size(px(13.5)).child(who(&p.name, &p.username, &p.id)))
                            .child(widgets::mono_text(p.id.clone()).text_color(t.text3))
                            .child(
                                div()
                                    .id(SharedString::from(format!("revoke-{}", p.id)))
                                    .size(px(28.))
                                    .rounded(px(7.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .when(!is_busy(&pid), |d| d.cursor_pointer().hover(|s| s.bg(theme::calm().sunk)))
                                    .child(widgets::ico("trash", 15., t.text3))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if this.chan.busy.is_none() {
                                            this.channel_change(req::revoke_channel_person(&cid, &pid), pid.clone(), cx, |_, _| {})
                                        }
                                    })),
                            ),
                    );
                }
                body = body.child(people);
            }
            // The privacy switch, stated as what it sends rather than as a
            // feature name, because that is the decision being made.
            let (cid, detail) = (ch.id.clone(), ch.detail);
            body = body.child(checkbox(
                "channel-detail",
                ch.detail,
                busy.is_none(),
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(div().text_size(px(13.5)).font_weight(FontWeight::MEDIUM).child("Send file contents and command output"))
                    .child(widgets::sub_text(format!(
                        "Off by default. Leaving it off means {} sees which file was edited, never what is in it.",
                        ch.name
                    )))
                    .into_any_element(),
                cx.listener(move |this, _, _, cx| this.channel_change(req::set_channel_detail(&cid, !detail), cid.clone(), cx, |_, _| {})),
            ));
            let cid = ch.id.clone();
            body = body.child(div().flex().child(button(
                "channel-disconnect",
                format!("Disconnect {}", ch.name),
                Weight::Danger,
                !is_busy(&ch.id),
                cx.listener(move |this, _, _, cx| this.channel_change(req::set_channel_token(&cid, ""), cid.clone(), cx, |_, _| {})),
            )));
        }
        body
    }
}
