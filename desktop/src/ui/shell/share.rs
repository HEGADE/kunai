// Handing one conversation to somebody who is not on your tailnet: the web's
// ShareDialog.svelte, same rungs, same words, same refusals.
//
// It is lending a key to a machine you own, so the permission ladder comes
// first and reads as rungs that nest (somebody who can work can also ask and
// watch). Once a link exists the dialog is about that link: copy it, say
// plainly when it cannot be opened from outside yet, let in (by the code they
// read out) or refuse the one guest who asked, and stop sharing.

use super::input::{InputEvent, TextInput};
use super::net::{Funnel, Share};
use super::overlay::{Overlay, button, field, panel};
use super::sidebar::ico;
use super::{Shell, toast};
use crate::theme;
use gpui::{ClickEvent, ClipboardItem, Context, Entity, FontWeight, IntoElement, SharedString, Subscription, Window, div, prelude::*, px};
use serde_json::json;

pub struct ShareDialog {
    pub id: String,
    pub title: String,
    /// None until the first read; Some(None) when not shared.
    pub share: Option<Option<Share>>,
    pub tier: &'static str,
    pub preset: usize,
    pub detail: bool,
    pub from_now: bool,
    pub unattended: bool,
    pub busy: bool,
    pub err: Option<String>,
    pub arm_revoke: bool,
    pub funnel: Option<Funnel>,
    pub code: Entity<TextInput>,
    pub code_text: String,
    pub _sub: Subscription,
}

/// The rungs, in order; each is the one above plus what it adds.
const RUNGS: [(&str, &str, &str); 3] = [
    ("view", "Watch", "Reads the conversation as it happens."),
    ("ask", "Ask", "Can also prompt. The agent reads and searches, changes nothing."),
    ("work", "Work", "Can also have it edit files, inside this folder only."),
];

/// The web's duration presets (label, seconds).
const PRESETS: [(&str, i64); 5] = [("15 min", 900), ("1 hour", 3600), ("8 hours", 8 * 3600), ("1 day", 86_400), ("5 days", 5 * 86_400)];

/// "expires in 3 hours", "expires in 4 days 2 hours".
pub fn expiry_words(expires_at_s: i64, now_ms: i64) -> String {
    let left = expires_at_s - now_ms / 1000;
    if left <= 0 {
        return "expired".into();
    }
    let (d, h, m) = (left / 86_400, (left % 86_400) / 3600, (left % 3600) / 60);
    let plural = |n: i64, w: &str| format!("{n} {w}{}", if n == 1 { "" } else { "s" });
    let words = match (d, h, m) {
        (0, 0, m) => plural(m.max(1), "minute"),
        (0, h, 0) => plural(h, "hour"),
        (0, h, m) => format!("{} {}", plural(h, "hour"), plural(m, "minute")),
        (d, 0, _) => plural(d, "day"),
        (d, h, _) => format!("{} {}", plural(d, "day"), plural(h, "hour")),
    };
    format!("expires in {words}")
}

/// Compared loosely on case and spacing, strictly on the characters: the
/// owner is transcribing something read aloud.
fn norm(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace() && *c != '-').collect::<String>().to_uppercase()
}

impl Shell {
    pub(super) fn open_share(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.target(id).map(|t| t.title).unwrap_or_default();
        let code = cx.new(|cx| TextInput::new("code", cx).mono());
        let sub = cx.subscribe_in(&code, window, |this, input, ev: &InputEvent, window, cx| {
            let text = input.read(cx).text().to_string();
            if let Some(Overlay::Share(s)) = this.overlay.as_mut() {
                s.code_text = text;
            }
            match ev {
                InputEvent::Submit => this.share_approve(cx),
                InputEvent::Cancel => this.close_overlay(window, cx),
                _ => cx.notify(),
            }
        });
        self.set_overlay(
            Overlay::Share(ShareDialog {
                id: id.into(),
                title,
                share: if self.fixture_rows.is_some() { Some(None) } else { None },
                tier: "view",
                preset: 1,
                detail: false,
                from_now: false,
                unattended: false,
                busy: false,
                err: None,
                arm_revoke: false,
                funnel: None,
                code,
                code_text: String::new(),
                _sub: sub,
            }),
            cx,
        );
        let sid = id.to_string();
        self.call_for(&self.share_sid(), cx, move |c| Ok((c.get_share(&sid)?, c.funnel().ok())), |this, res, _| {
            if let Some(Overlay::Share(s)) = this.overlay.as_mut() {
                match res {
                    Ok((share, funnel)) => {
                        s.share = Some(share);
                        s.funnel = funnel;
                    }
                    Err(e) => {
                        s.share = Some(None);
                        s.err = Some(format!("{e:#}"));
                    }
                }
            }
        });
    }

    /// The session the dialog is about, whose machine every call goes to.
    fn share_sid(&self) -> String {
        match self.overlay.as_ref() {
            Some(Overlay::Share(s)) => s.id.clone(),
            _ => self.open_id(),
        }
    }

    fn share_mut(&mut self) -> Option<&mut ShareDialog> {
        match self.overlay.as_mut() {
            Some(Overlay::Share(s)) => Some(s),
            _ => None,
        }
    }

    /// Records what the server now says about the link, for the dialog and the
    /// top bar's "Shared".
    fn share_landed(&mut self, res: anyhow::Result<Option<Share>>, cx: &mut Context<Self>) {
        let id = self.share_mut().map(|s| s.id.clone());
        let Some(s) = self.share_mut() else { return };
        s.busy = false;
        match res {
            Ok(share) => {
                s.err = None;
                let on = share.is_some();
                s.share = Some(share);
                if let Some(id) = id {
                    self.shared = Some((id, on));
                }
            }
            Err(e) => s.err = Some(format!("{e:#}")),
        }
        cx.notify();
    }

    fn share_create(&mut self, cx: &mut Context<Self>) {
        let Some(s) = self.share_mut() else { return };
        if s.busy {
            return;
        }
        s.busy = true;
        s.err = None;
        let can_prompt = s.tier != "view";
        let spec = json!({
            "session_id": s.id,
            "tier": s.tier,
            "ttl_secs": PRESETS[s.preset].1,
            "detail": s.detail,
            "from_now": s.from_now,
            // A standing yes applies only to calls the folder guard already cleared.
            "mode": if can_prompt && s.unattended { "acceptEdits" } else { "" },
            "max_turns": 0,
        });
        self.call_for(&self.share_sid(), cx, move |c| Ok((c.create_share(spec)?, c.funnel().ok())), |this, res, cx| {
            let (share, funnel) = match res {
                Ok((s, f)) => (Ok(Some(s)), f),
                Err(e) => (Err(e), None),
            };
            if let (Some(f), Some(s)) = (funnel, this.share_mut()) {
                s.funnel = Some(f);
            }
            this.share_landed(share, cx);
        });
        cx.notify();
    }

    fn share_approve(&mut self, cx: &mut Context<Self>) {
        let Some(s) = self.share_mut() else { return };
        let Some(Some(share)) = s.share.as_ref() else { return };
        let Some(pending) = share.pending.as_ref() else { return };
        if s.busy || norm(&s.code_text) != norm(&pending.code) {
            return;
        }
        let (token, code) = (share.token.clone(), pending.code.clone());
        s.busy = true;
        self.call_for(&self.share_sid(), cx, move |c| c.approve_share(&token, &code).map(Some), |this, res, cx| this.share_landed(res, cx));
    }

    fn share_deny(&mut self, unpair: bool, cx: &mut Context<Self>) {
        let Some(s) = self.share_mut() else { return };
        let Some(Some(share)) = s.share.as_ref() else { return };
        let token = share.token.clone();
        s.busy = true;
        self.call_for(&self.share_sid(), cx, move |c| c.deny_share(&token, unpair).map(Some), |this, res, cx| this.share_landed(res, cx));
    }

    /// Stopping is asking for a state, so it ends in that state: the dialog
    /// closes whatever happened, and a failure is said rather than trapped.
    fn share_revoke(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.share_mut() else { return };
        let Some(Some(share)) = s.share.as_ref() else { return };
        if !s.arm_revoke {
            s.arm_revoke = true;
            return cx.notify();
        }
        let (token, id) = (share.token.clone(), s.id.clone());
        self.close_overlay(window, cx);
        self.shared = Some((id, false));
        self.call_for(&self.share_sid(), cx, move |c| c.revoke_share(&token), |_, res, cx| match res {
            Ok(()) => toast::success(cx, "Stopped sharing", Some("The link no longer opens anything.".into())),
            Err(e) => toast::error(cx, "Could not stop sharing", Some(format!("{e:#}"))),
        });
    }

    fn share_funnel(&mut self, port: i64, cx: &mut Context<Self>) {
        let Some(s) = self.share_mut() else { return };
        s.busy = true;
        let id = s.id.clone();
        self.call_for(&self.share_sid(), cx, move |c| Ok((c.open_funnel(port)?, c.get_share(&id)?)), |this, res, cx| match res {
            Ok((f, share)) => {
                if let Some(s) = this.share_mut() {
                    s.funnel = Some(f);
                }
                this.share_landed(Ok(share), cx);
            }
            Err(e) => this.share_landed(Err(e), cx),
        });
    }

    pub(super) fn render_share(&self, s: &ShareDialog, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        let edit = |f: fn(&mut ShareDialog)| {
            cx.listener(move |this: &mut Shell, _: &ClickEvent, _, cx: &mut Context<Shell>| {
                if let Some(s) = this.share_mut() {
                    f(s);
                }
                cx.notify();
            })
        };
        let h3 = |text: &'static str| div().pt(px(6.)).text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(t.text3).child(text);
        let switch = |id: &'static str, on: bool, title: &'static str, hint: &'static str| {
            div()
                .id(id)
                .flex()
                .items_start()
                .gap(px(10.))
                .cursor_pointer()
                .child(
                    div()
                        .mt(px(2.))
                        .w(px(30.))
                        .h(px(18.))
                        .flex_none()
                        .rounded(px(9.))
                        .bg(if on { t.text } else { t.line_strong })
                        .flex()
                        .items_center()
                        .px(px(2.))
                        .when(on, |d| d.justify_end())
                        .child(div().size(px(14.)).rounded_full().bg(t.box_bg)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().text_size(px(13.5)).font_weight(FontWeight::MEDIUM).child(title))
                        .child(div().text_size(px(12.5)).text_color(t.text2).child(hint)),
                )
        };

        let title = if s.title.is_empty() { "this session".to_string() } else { s.title.clone() };
        let mut body = div().flex().flex_col().gap(px(10.)).px(px(18.)).py(px(14.));
        let mut footer = div().flex().items_center().gap(px(8.)).px(px(18.)).py(px(12.)).border_t_1().border_color(t.line);

        match &s.share {
            None => body = body.child(div().text_size(px(13.)).text_color(t.text3).child("Reading the link\u{2026}")),
            Some(None) => {
                body = body.child(
                    div()
                        .text_size(px(13.5))
                        .text_color(t.text2)
                        .child("Anyone with the link can watch this conversation in a browser, with no Tailscale and no account. Only one person you approve can send to it."),
                );
                body = body.child(h3("How far they get"));
                let current = RUNGS.iter().position(|r| r.0 == s.tier).unwrap_or(0);
                let mut ladder = div().flex().flex_col().gap(px(4.));
                for (i, (id, name, adds)) in RUNGS.into_iter().enumerate() {
                    let (reached, on) = (i <= current, i == current);
                    ladder = ladder.child(
                        div()
                            .id(SharedString::from(format!("rung-{id}")))
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .px(px(10.))
                            .py(px(8.))
                            .rounded(px(9.))
                            .border_1()
                            .border_color(if on { t.text } else { t.line })
                            .when(reached, |d| d.bg(t.sunk))
                            .cursor_pointer()
                            .child(div().size(px(10.)).flex_none().rounded_full().border_2().border_color(t.text).when(reached, |d| d.bg(t.text)))
                            .child(div().w(px(52.)).flex_none().text_size(px(13.5)).font_weight(FontWeight::MEDIUM).child(name))
                            .child(div().flex_1().min_w_0().text_size(px(12.5)).text_color(t.text2).child(adds))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                if let Some(s) = this.share_mut() {
                                    s.tier = id;
                                }
                                cx.notify();
                            })),
                    );
                }
                body = body.child(ladder);
                if s.tier != "view" {
                    body = body
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(t.text2)
                                .child("The agent runs without a shell while this is shared, and can only touch this session's folder. Every tool call is still yours to approve."),
                        )
                        .child(
                            switch(
                                "sw-away",
                                s.unattended,
                                "Let them work while you are away",
                                "Approves changes inside the folder automatically. Anything reaching outside it still waits for you.",
                            )
                            .on_click(edit(|s| s.unattended = !s.unattended)),
                        );
                }
                body = body.child(h3("How long"));
                let mut chips = div().flex().gap(px(6.));
                for (i, (label, _)) in PRESETS.into_iter().enumerate() {
                    let on = i == s.preset;
                    chips = chips.child(
                        div()
                            .id(SharedString::from(format!("ttl-{i}")))
                            .h(px(28.))
                            .px(px(11.))
                            .rounded(px(14.))
                            .border_1()
                            .border_color(if on { t.text } else { t.line_strong })
                            .when(on, |d| d.bg(t.text).text_color(t.box_bg))
                            .flex()
                            .items_center()
                            .text_size(px(12.5))
                            .cursor_pointer()
                            .child(label)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                if let Some(s) = this.share_mut() {
                                    s.preset = i;
                                }
                                cx.notify();
                            })),
                    );
                }
                let lands = expiry_words(super::now_ms() / 1000 + PRESETS[s.preset].1, super::now_ms());
                body = body
                    .child(chips)
                    .child(div().font_family(theme::MONO).text_size(px(12.)).text_color(t.text3).child(lands))
                    .child(h3("What they see"))
                    .child(
                        switch("sw-all", !s.from_now, "Everything so far", "Off shares only what happens from the moment you create the link.")
                            .on_click(edit(|s| s.from_now = !s.from_now)),
                    )
                    .child(
                        switch(
                            "sw-detail",
                            s.detail,
                            "File contents and command output",
                            "Off shows a tool call by name and shape, so a config file the agent happened to read does not travel with it.",
                        )
                        .on_click(edit(|s| s.detail = !s.detail)),
                    );
                footer = footer
                    .child(div().flex_1())
                    .child(button("sh-cancel", "Cancel", false, true).on_click(cx.listener(|this, _: &ClickEvent, w, cx| this.close_overlay(w, cx))))
                    .child(
                        button("sh-create", if s.busy { "Creating\u{2026}" } else { "Create link" }, true, !s.busy)
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.share_create(cx))),
                    );
            }
            Some(Some(share)) => {
                let url = share.url.clone();
                let mut linkbox = div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .p(px(10.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(if share.reachable { t.line } else { t.ask })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .font_family(theme::MONO)
                                    .text_size(px(12.5))
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .child(url.clone()),
                            )
                            .child(button("sh-copy", "Copy", false, true).on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(url.clone()));
                                toast::success(cx, "Link copied", None);
                            })),
                    );
                if !share.reachable {
                    linkbox = linkbox.child(div().text_size(px(12.5)).text_color(t.text2).child(
                        "Do not send this yet. Outside your tailnet this address does not exist, so they will get \"This site can't be reached\" (ERR_NAME_NOT_RESOLVED) rather than your session. Turn on public access below first.",
                    ));
                }
                let rung = RUNGS.iter().find(|r| r.0 == share.tier).map(|r| r.1).unwrap_or(share.tier.as_str());
                let mut summary = format!("{rung} \u{b7} {}", expiry_words(share.expires_at, super::now_ms()));
                if share.detail.tool_inputs {
                    summary.push_str(" \u{b7} full detail");
                }
                linkbox = linkbox.child(div().text_size(px(12.)).font_family(theme::MONO).text_color(t.text3).child(summary));
                body = body.child(linkbox);

                if !share.reachable {
                    let mut panel_ = div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .p(px(10.))
                        .rounded(px(10.))
                        .bg(t.sunk)
                        .child(div().text_size(px(13.)).child(
                            "Nobody outside your tailnet can open this yet. Tailscale Funnel has to serve it. Traffic is routed by name and stays encrypted until it reaches this machine.",
                        ));
                    match &s.funnel {
                        None => panel_ = panel_.child(div().text_size(px(12.5)).text_color(t.text3).child("Checking what Tailscale can serve\u{2026}")),
                        Some(f) if !f.error.is_empty() => panel_ = panel_.child(div().text_size(px(12.5)).text_color(t.text2).child(f.error.clone())),
                        Some(f) if f.free.as_ref().is_some_and(|v| !v.is_empty()) => {
                            let port = f.free.as_ref().map(|v| v[0]).unwrap_or(443);
                            panel_ = panel_
                                .child(div().font_family(theme::MONO).text_size(px(12.)).text_color(t.text3).child(format!("tailscale funnel --bg --https={port} \u{2026}")))
                                .child(
                                    div().flex().child(
                                        button("sh-funnel", "Turn on public access", true, !s.busy)
                                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.share_funnel(port, cx))),
                                    ),
                                );
                        }
                        Some(f) => {
                            panel_ = panel_.child(div().text_size(px(12.5)).text_color(t.text2).child("Every port Funnel can use is taken:"));
                            for (port, by) in &f.in_use {
                                panel_ = panel_.child(div().font_family(theme::MONO).text_size(px(12.)).child(format!(
                                    "{port} {}",
                                    if by.is_empty() { "in use" } else { by }
                                )));
                            }
                        }
                    }
                    body = body.child(panel_);
                }

                if let Some(p) = &share.pending {
                    let name = if p.name.is_empty() { "a guest".to_string() } else { p.name.clone() };
                    let matches = !p.code.is_empty() && norm(&s.code_text) == norm(&p.code);
                    body = body.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .p(px(10.))
                            .rounded(px(10.))
                            .bg(t.sunk)
                            .child(div().text_size(px(13.5)).child(format!("Someone calling themselves {name} wants to send to this session.")))
                            .child(div().text_size(px(12.5)).text_color(t.text2).child(
                                "Ask them to read you the code on their screen, and type it here. Do not let anyone in whose code you have not heard from them.",
                            ))
                            .child(div().w(px(180.)).child(field(&s.code)))
                            .child(
                                div()
                                    .flex()
                                    .gap(px(6.))
                                    .child(
                                        button("sh-approve", "Let them in", true, matches && !s.busy)
                                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.share_approve(cx))),
                                    )
                                    .child(button("sh-deny", "No", false, !s.busy).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.share_deny(false, cx)))),
                            ),
                    );
                } else if let Some(g) = &share.guest {
                    let name = if g.name.is_empty() { "A guest".to_string() } else { g.name.clone() };
                    body = body.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .p(px(10.))
                            .rounded(px(10.))
                            .bg(t.sunk)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(div().size(px(7.)).rounded_full().bg(t.ok))
                                    .child(div().text_size(px(13.5)).child(format!("{name} is paired and can send to this session."))),
                            )
                            .child(div().text_size(px(12.5)).text_color(t.text3).child(format!(
                                "{} turn{} sent",
                                share.turns,
                                if share.turns == 1 { "" } else { "s" }
                            )))
                            .child(
                                div().flex().child(
                                    button("sh-unpair", "Remove them", false, !s.busy)
                                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.share_deny(true, cx))),
                                ),
                            ),
                    );
                } else if share.tier != "view" {
                    body = body.child(div().text_size(px(12.5)).text_color(t.text2).child(
                        "Nobody is paired yet. The first person to open the link and ask will show up here for you to approve.",
                    ));
                }
                footer = footer
                    .child(
                        button("sh-stop", if s.arm_revoke { "Stop sharing \u{2014} sure?" } else { "Stop sharing" }, false, !s.busy)
                            .text_color(t.del)
                            .when(s.arm_revoke, |d| d.border_color(t.del))
                            .on_click(cx.listener(|this, _: &ClickEvent, w, cx| this.share_revoke(w, cx))),
                    )
                    .child(div().flex_1())
                    .child(button("sh-done", "Done", false, true).on_click(cx.listener(|this, _: &ClickEvent, w, cx| this.close_overlay(w, cx))));
            }
        }

        panel(520.)
            .p_0()
            .max_h(px(700.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(18.))
                    .pt(px(16.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(16.))
                            .font_weight(FontWeight::MEDIUM)
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(format!("Share {title}")),
                    )
                    .child(
                        div()
                            .id("sh-x")
                            .size(px(26.))
                            .rounded(px(7.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(theme::calm().sunk))
                            .child(ico("x", 15., t.text3))
                            .on_click(cx.listener(|this, _: &ClickEvent, w, cx| this.close_overlay(w, cx))),
                    ),
            )
            .child(div().id("share-body").flex_1().min_h_0().overflow_y_scroll().child(body))
            // Above the footer, outside the scrolling body, so the reason a
            // button did nothing is never itself off screen.
            .children(s.err.clone().map(|e| div().px(px(18.)).pb(px(8.)).text_size(px(12.5)).text_color(t.del).child(e)))
            .child(footer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expiry_reads_as_a_duration() {
        assert_eq!(expiry_words(3600, 0), "expires in 1 hour");
        assert_eq!(expiry_words(5400, 0), "expires in 1 hour 30 minutes");
        assert_eq!(expiry_words(86_400 * 4 + 7200, 0), "expires in 4 days 2 hours");
        assert_eq!(expiry_words(10, 20_000), "expired");
    }

    #[test]
    fn codes_compare_loosely() {
        assert_eq!(norm("ab 12-c"), norm("AB12C"));
    }
}
