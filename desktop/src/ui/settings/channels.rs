// Channels: ways to reach this machine other than the app. Telegram today,
// Slack listed as coming, so the server's list of channels decides what is
// shown and a new one is another group, not another screen.
//
// Pairing is by code: somebody messages the bot, gets a code, and it appears
// under People to approve. The list is polled so a code read out over the
// phone shows up on its own. Your files and command output stay here unless
// the privacy switch says otherwise: a channel carries the conversation and
// the buttons.

use super::look::look;
use super::rows::{self, Dot, Item, ico};
use super::{SettingsView, fail};
use crate::api::settings::{ChannelInfo, Req, req, who};
use gpui::{AnyElement, Context, FontWeight, IntoElement, SharedString, Window, div, prelude::*, px};

#[derive(Default)]
pub struct State {
    pub channels: Vec<ChannelInfo>,
    loaded: bool,
    error: Option<String>,
    /// The channel whose token row is open.
    pub(super) connecting: Option<String>,
    /// What is being worked on: a channel id, a pairing code or a person id.
    busy: Option<String>,
}

/// A round initial for a person, or "?" for somebody not yet let in.
fn avatar(name: &str) -> impl IntoElement {
    let l = look();
    let ch = name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "?".into());
    div()
        .flex_none()
        .size(px(22.))
        .mr(px(8.))
        .rounded_full()
        .bg(l.button_off)
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(l.text2)
        .child(ch)
}

impl SettingsView {
    /// The fixture's channels (fixture.rs), as if the machine had answered.
    pub(super) fn seed_channels(&mut self, list: Vec<ChannelInfo>) {
        self.chan.loaded = true;
        self.chan.channels = list;
    }
}

impl SettingsView {
    pub(super) fn load_channels(&mut self, cx: &mut Context<Self>) {
        self.call(req::channels(), cx, |this, res: anyhow::Result<Vec<ChannelInfo>>, _| {
            this.chan.loaded = true;
            match res {
                Ok(l) => {
                    this.chan.channels = l;
                    this.chan.error = None;
                }
                Err(e) => this.chan.error = Some(e.to_string()),
            }
        });
    }

    /// Sends a change and takes the channel the server hands back.
    fn channel_change(&mut self, r: Req, busy: String, cx: &mut Context<Self>, after: impl FnOnce(&mut Self, &mut Context<Self>) + 'static) {
        self.chan.busy = Some(busy);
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
                    fail(cx, "The channel did not take that", e);
                    this.load_channels(cx);
                }
            }
        });
    }

    pub(super) fn connect_channel(&mut self, cx: &mut Context<Self>) {
        let token = self.text(&self.inputs.channel_token, cx).trim().to_string();
        let Some(id) = self.chan.connecting.clone() else { return };
        if token.is_empty() || self.chan.busy.is_some() {
            return;
        }
        self.channel_change(req::set_channel_token(&id, &token), id, cx, |this, cx| {
            this.chan.connecting = None;
            Self::set_text(&this.inputs.channel_token, "", cx);
        });
    }

    fn start_connect(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.close_flows(cx);
        self.chan.connecting = Some(id);
        Self::focus(&self.inputs.channel_token, window, cx);
        cx.notify();
    }

    pub(super) fn render_channels(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = Vec::new();
        if !self.chan.loaded {
            out.push(rows::section("Channels", None, rows::group().child(rows::row(true).child(rows::quiet("Checking\u{2026}")))).into_any_element());
            return out;
        }
        if let Some(e) = self.chan.error.clone()
            && self.chan.channels.is_empty()
        {
            out.push(rows::section("Channels", None, rows::bad_note(e)).into_any_element());
            return out;
        }
        for ch in self.chan.channels.clone() {
            if ch.available {
                out.push(self.render_channel(&ch, window, cx));
                if ch.has_secret || !ch.people.is_empty() || !ch.waiting.is_empty() {
                    out.push(self.render_people(&ch, cx));
                }
            } else {
                let l = look();
                let group = rows::group().child(
                    rows::row(true)
                        .child(rows::icon_cell(ico("chat-circle-text", 15., l.text2)))
                        .child(rows::label(ch.name.clone()))
                        .child(rows::col().child(rows::quiet("Coming soon"))),
                );
                out.push(rows::section(ch.name.clone(), None, group).into_any_element());
            }
        }
        out
    }

    /// The bot, connecting it, and what it may send.
    fn render_channel(&mut self, ch: &ChannelInfo, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let l = look();
        let busy = self.chan.busy.clone();
        let mine = busy.as_deref() == Some(ch.id.as_str());
        let open = self.chan.connecting.as_deref() == Some(ch.id.as_str());
        let status = if ch.connected {
            rows::status(Dot::On, "On")
        } else if ch.has_secret {
            rows::status(Dot::Warn, "Starting")
        } else {
            rows::status(Dot::Off, "Off")
        };
        let id = ch.id.clone();
        let action = if ch.has_secret {
            let cid = ch.id.clone();
            rows::danger_link("channel-disconnect", "Disconnect", cx.listener(move |this, _, _, cx| this.channel_change(req::set_channel_token(&cid, ""), cid.clone(), cx, |_, _| {})))
                .into_any_element()
        } else if open || mine {
            rows::idle_link("channel-connect-link", "Connect").into_any_element()
        } else {
            rows::link("channel-connect-link", "Connect", cx.listener(move |this, _, window, cx| this.start_connect(id.clone(), window, cx))).into_any_element()
        };
        let mut group = rows::group().child(
            rows::row(true)
                .child(rows::icon_cell(ico("chat-circle-text", 15., l.text2)))
                .child(rows::label("Bot"))
                .child(rows::col().child(status).child(div().ml_auto().child(action))),
        );
        if open {
            let can = !mine && !self.text(&self.inputs.channel_token, cx).trim().is_empty();
            group = group.child(
                rows::flow_row()
                    .child(self.field(&self.inputs.channel_token, window, cx).flex_1().min_w_0())
                    .child(rows::button("channel-connect", if mine { "Connecting\u{2026}" } else { "Connect" }, can, cx.listener(|this, _, _, cx| this.connect_channel(cx))))
                    .child(rows::cancel("channel-cancel", cx.listener(|this, _, _, cx| {
                        this.chan.connecting = None;
                        Self::set_text(&this.inputs.channel_token, "", cx);
                        cx.notify();
                    }))),
            );
        }
        // The privacy switch, stated as what it sends, because that is the
        // decision being made.
        let (cid, detail) = (ch.id.clone(), ch.detail);
        group = group.child(
            rows::row(false)
                .child(rows::label("Send file contents and output"))
                .child(rows::switch_col(rows::switch(
                    "channel-detail",
                    detail,
                    busy.is_none() && ch.has_secret,
                    cx.listener(move |this, _, _, cx| this.channel_change(req::set_channel_detail(&cid, !detail), cid.clone(), cx, |_, _| {})),
                ))),
        );
        let note = if open {
            let help = if ch.help.is_empty() { "Then message the bot: its pairing code appears under People.".to_string() } else { ch.help.clone() };
            rows::note(help, None)
        } else if detail {
            rows::note("On: a chat sees file contents and command output.", None)
        } else {
            rows::note("Off: a chat sees what the agent did, never what files contain.", None)
        };
        rows::section(ch.name.clone(), None, div().flex().flex_col().child(group).child(note)).into_any_element()
    }

    /// Who may use the channel, and who is waiting to be let in.
    fn render_people(&mut self, ch: &ChannelInfo, cx: &mut Context<Self>) -> AnyElement {
        let l = look();
        let busy = self.chan.busy.clone();
        let is_busy = |k: &str| busy.as_deref() == Some(k);
        let mut group = rows::group();
        let mut first = true;
        // Anyone waiting comes first: it is the only thing here blocking a
        // person on the other end.
        for r in &ch.waiting {
            let key = format!("waiting-{}", r.code);
            let (cid, code) = (ch.id.clone(), r.code.clone());
            let (cid2, code2) = (cid.clone(), code.clone());
            let approve = if is_busy(&code) {
                rows::idle_link(SharedString::from(format!("approve-{code}")), "Approve").into_any_element()
            } else {
                rows::link(SharedString::from(format!("approve-{code}")), "Approve", cx.listener(move |this, _, _, cx| {
                    this.channel_change(req::answer_channel_request(&cid, &code, true), code.clone(), cx, |_, _| {})
                }))
                .into_any_element()
            };
            let menu = self.row_menu(&key, vec![Item::new("approve", "Approve"), Item::new("deny", "Deny").danger().sep()], cx, move |this, v, cx| {
                let yes = v == "approve";
                this.channel_change(req::answer_channel_request(&cid2, &code2, yes), code2.clone(), cx, |_, _| {});
            });
            let k = key.clone();
            group = group.child(
                rows::row(first)
                    .id(SharedString::from(key))
                    .relative()
                    .cursor_pointer()
                    .hover(|s| s.bg(look().flow_bg))
                    .child(avatar(""))
                    .child(div().flex_none().mr(px(8.)).font_family(crate::theme::MONO).text_size(px(12.)).font_weight(FontWeight::MEDIUM).child(r.code.clone()))
                    .child(rows::label(who(&r.name, &r.username, "")).text_color(l.text2))
                    .child(rows::col().child(rows::status(Dot::Warn, "Waiting")).child(div().ml_auto().child(approve)))
                    .children(menu)
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_menu(&k, cx))),
            );
            first = false;
        }
        for p in &ch.people {
            let (cid, pid) = (ch.id.clone(), p.id.clone());
            let name = who(&p.name, &p.username, &p.id);
            let remove = if is_busy(&pid) {
                rows::idle_link(SharedString::from(format!("revoke-{}", p.id)), "Remove").into_any_element()
            } else {
                rows::danger_link(SharedString::from(format!("revoke-{}", p.id)), "Remove", cx.listener(move |this, _, _, cx| {
                    this.channel_change(req::revoke_channel_person(&cid, &pid), pid.clone(), cx, |_, _| {})
                }))
                .into_any_element()
            };
            group = group.child(
                rows::row(first)
                    .child(avatar(&name))
                    .child(rows::label(name.clone()))
                    .child(rows::col().child(rows::status(Dot::On, "Approved")).child(div().ml_auto().child(remove))),
            );
            first = false;
        }
        let mut body = div().flex().flex_col();
        if first {
            body = body.child(group.child(rows::row(true).child(rows::quiet("Nobody yet")))).child(rows::note("Message the bot and approve the code it gives you.", None));
        } else {
            body = body.child(group);
        }
        rows::section("People", None, body).into_any_element()
    }
}
