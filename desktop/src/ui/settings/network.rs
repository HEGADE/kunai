// Network: who can reach this machine, and how they prove it. Two parts.
//
// The tailnet device (internal/tailnode): kunai joining your tailnet as a
// device of its own. Everything is a button: Turn on starts it at once, Sign in
// is the one link that joins it, Restart finishes the step that needs one and
// says first how many sessions it closes, Turn off keeps the identity so
// turning it back on is one click. It is followed while something is still
// happening and left alone once settled.
//
// The network PIN (internal/lanauth): another device on the same wifi can open
// kunai once a PIN is set. The PIN is shown as it is typed, on purpose: this is
// where it is chosen, at the machine, and a PIN mistyped behind dots is one you
// cannot use from the tablet. Whether a PIN is too obvious is the server's
// call; its sentence is shown as it is.

use super::SettingsView;
use super::clock;
use super::widgets::{self, Dot, Weight, button, card, dot, row};
use crate::api::settings::{LanDevice, LanPin, TailnetNode, req};
use crate::theme;
use gpui::{AnyElement, ClipboardItem, Context, FontWeight, IntoElement, div, prelude::*, px};

#[derive(Default)]
pub struct State {
    node: Option<TailnetNode>,
    node_busy: bool,
    node_error: Option<String>,
    /// kunai is restarting: briefly unreachable, which is not a fault.
    restarting: bool,
    copied: bool,
    polling: bool,
    pin: Option<LanPin>,
    devices: Vec<LanDevice>,
    editing: bool,
    pin_busy: bool,
    pin_error: Option<String>,
    pin_saved: bool,
    arm_remove: bool,
}

/// The one live line under the PIN field: what is still missing, so Save is
/// never a button pressed to find out.
pub fn pin_rule(pin: &str, min: usize) -> (String, bool) {
    if !pin.chars().all(|c| c.is_ascii_digit()) {
        return ("Digits only.".into(), false);
    }
    let n = pin.chars().count();
    if n < min {
        let k = min - n;
        return (format!("{k} more digit{}.", if k == 1 { "" } else { "s" }), false);
    }
    (format!("{n} digits. Avoid runs and repeats \u{2014} those get guessed first."), true)
}

/// "3 running sessions close; reopen them from Recent."
pub fn closes_text(n: i64) -> String {
    if n <= 0 {
        return String::new();
    }
    format!(
        " {n} running {} close{}; reopen {} from Recent.",
        if n == 1 { "session" } else { "sessions" },
        if n == 1 { "s" } else { "" },
        if n == 1 { "it" } else { "them" }
    )
}

impl SettingsView {
    pub(super) fn load_network(&mut self, cx: &mut Context<Self>) {
        self.load_node(cx);
        self.load_pin(cx);
    }

    fn load_node(&mut self, cx: &mut Context<Self>) {
        self.net.polling = true;
        self.call(req::tailnet_node(), cx, |this, res: anyhow::Result<TailnetNode>, _| {
            this.net.polling = false;
            match res {
                Ok(n) => {
                    this.net.node = Some(n);
                    this.net.restarting = false; // it answered: it is back
                }
                Err(_) if this.net.restarting => {}
                Err(_) => this.net.node = None,
            }
        });
    }

    fn load_pin(&mut self, cx: &mut Context<Self>) {
        self.call(req::lan_pin(), cx, |this, res: anyhow::Result<LanPin>, cx| match res {
            Ok(p) => {
                let set = p.set;
                this.net.pin = Some(p);
                if set {
                    this.call(req::lan_devices(), cx, |this, res: anyhow::Result<Vec<LanDevice>>, _| this.net.devices = res.unwrap_or_default());
                } else {
                    this.net.devices.clear();
                }
            }
            Err(_) => this.net.pin = None,
        });
    }

    pub(super) fn poll_network(&mut self, cx: &mut Context<Self>) {
        let settled = !self.net.restarting && self.net.node.as_ref().is_some_and(|n| n.settled());
        if !settled && !self.net.polling {
            self.load_node(cx);
        }
    }

    fn flip_node(&mut self, on: bool, cx: &mut Context<Self>) {
        self.net.node_busy = true;
        self.net.node_error = None;
        self.call(req::set_tailnet_node(on), cx, |this, res: anyhow::Result<TailnetNode>, _| {
            this.net.node_busy = false;
            match res {
                Ok(n) => this.net.node = Some(n),
                Err(e) => this.net.node_error = Some(e.to_string()),
            }
        });
    }

    fn restart_kunai(&mut self, cx: &mut Context<Self>) {
        self.net.node_busy = true;
        self.net.node_error = None;
        self.call(req::restart(), cx, |this, res: anyhow::Result<serde_json::Value>, _| {
            this.net.node_busy = false;
            match res {
                Ok(_) => this.net.restarting = true,
                Err(e) => this.net.node_error = Some(e.to_string()),
            }
        });
    }

    pub(super) fn save_pin(&mut self, cx: &mut Context<Self>) {
        let pin = self.text(&self.inputs.pin, cx);
        let min = self.net.pin.as_ref().map(|p| p.min_len).filter(|n| *n > 0).unwrap_or(6);
        let max = self.net.pin.as_ref().map(|p| p.max_len).filter(|n| *n > 0).unwrap_or(12);
        if !self.net.editing || self.net.pin_busy || !pin_rule(&pin, min).1 || pin.len() > max {
            return;
        }
        self.net.pin_busy = true;
        self.net.pin_error = None;
        self.call(req::set_lan_pin(&pin), cx, |this, res: anyhow::Result<serde_json::Value>, cx| {
            this.net.pin_busy = false;
            match res {
                Ok(_) => {
                    Self::set_text(&this.inputs.pin, "", cx);
                    this.net.editing = false;
                    this.net.pin_saved = true;
                    this.load_pin(cx);
                }
                Err(e) => this.net.pin_error = Some(e.to_string()),
            }
        });
    }

    fn remove_pin(&mut self, cx: &mut Context<Self>) {
        self.net.pin_busy = true;
        self.net.pin_error = None;
        self.call(req::clear_lan_pin(), cx, |this, res: anyhow::Result<serde_json::Value>, cx| {
            this.net.pin_busy = false;
            this.net.arm_remove = false;
            match res {
                Ok(_) => this.load_pin(cx),
                Err(e) => this.net.pin_error = Some(e.to_string()),
            }
        });
    }

    fn sign_out_all(&mut self, cx: &mut Context<Self>) {
        self.net.pin_busy = true;
        self.call(req::forget_lan_devices(), cx, |this, res: anyhow::Result<serde_json::Value>, cx| {
            this.net.pin_busy = false;
            match res {
                Ok(_) => this.load_pin(cx),
                Err(e) => this.net.pin_error = Some(e.to_string()),
            }
        });
    }

    pub(super) fn render_network(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let label = self.sel().map(|m| m.info.label.clone()).unwrap_or_else(|| "this machine".into());
        div()
            .flex()
            .flex_col()
            .child(widgets::subhead("Own tailnet device").mt(px(0.)))
            .child(self.render_node(cx))
            .child(widgets::subhead("Wifi, with a PIN"))
            .child(self.render_pin(&label, cx))
            .into_any_element()
    }

    fn render_node(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let n = &self.net;
        if n.restarting {
            return card()
                .child(
                    row(true)
                        .child(dot(Dot::Warn))
                        .child(widgets::label("Restarting kunai", Some("Back in a few seconds. This page reconnects on its own.".into()))),
                )
                .into_any_element();
        }
        let Some(st) = n.node.clone() else {
            return widgets::sub_text("Reading the device\u{2026}").into_any_element();
        };
        let busy = n.node_busy;
        let mut c = card();
        if !st.enabled {
            c = c.child(
                row(true)
                    .child(widgets::label(
                        "Off",
                        Some("Gives this machine its own device on your tailnet, with its own address. The Tailscale app on this machine is then not needed.".into()),
                    ))
                    .child(button("node-on", if busy { "Turning on\u{2026}" } else { "Turn on" }, Weight::Solid, !busy, cx.listener(|this, _, _, cx| this.flip_node(true, cx)))),
            );
        } else if st.state == "needs_login" {
            let url = st.auth_url.clone();
            c = c.child(
                row(true)
                    .child(widgets::label(
                        format!("Sign in {}", st.hostname),
                        Some("Opens Tailscale. The account you sign in with decides which tailnet this device joins.".into()),
                    ))
                    .when(!url.is_empty(), |d| d.child(button("node-signin", "Sign in", Weight::Solid, true, move |_, _, cx| cx.open_url(&url)))),
            );
        } else if st.state == "running" {
            let ready = st.serving && st.cert_ready;
            let mut left = div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(dot(if ready { Dot::On } else { Dot::Warn }))
                        .child(div().text_size(px(14.)).font_weight(FontWeight::MEDIUM).child(format!("On your tailnet as {}", st.hostname))),
                );
            if !st.url.is_empty() {
                left = left.child(widgets::mono_text(st.url.clone()));
            }
            if st.serving && !st.cert_ready {
                // Said, because otherwise a tab times out on a device that is
                // up, which reads as broken.
                left = left.child(widgets::warn_text("Getting its HTTPS certificate. First time only; give it a minute before opening the address."));
            }
            if let Some(exp) = clock::parse_rfc3339(&st.key_expiry) {
                let soon = exp - clock::now_secs() < 30 * 86400;
                let text = format!(
                    "Sign-in expires {}{}",
                    clock::day_local(exp, clock::local_offset()),
                    if soon { ". Turn off key expiry for this device in the Tailscale admin console." } else { "" }
                );
                left = left.child(if soon { widgets::warn_text(text) } else { widgets::sub_text(text) });
            }
            let url = st.url.clone();
            c = c.child(row(true).child(left).when(!url.is_empty() && ready, |d| {
                d.child(button("node-copy", if n.copied { "Copied" } else { "Copy" }, Weight::Plain, true, cx.listener(move |this, _, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(url.clone()));
                    this.net.copied = true;
                    cx.notify();
                })))
            }));
        } else {
            c = c.child(row(true).child(widgets::label("Connecting to your tailnet", Some(st.hostname.clone().into()))));
        }

        if st.restart_needed {
            let closes = st.running_sessions;
            let what = if st.enabled {
                "Notifications and previews switch to it after a restart."
            } else {
                "Previews, public links and notifications go back to normal after a restart."
            };
            let line = format!("{what}{}", closes_text(closes));
            c = c.child(
                row(false)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(div().text_size(px(14.)).font_weight(FontWeight::MEDIUM).child(if st.enabled {
                                "Use this address everywhere"
                            } else {
                                "Finish turning it off"
                            }))
                            .child(if closes > 0 { widgets::warn_text(line) } else { widgets::sub_text(line) }),
                    )
                    .child(button("restart-kunai", "Restart kunai", Weight::Plain, !busy, cx.listener(|this, _, _, cx| this.restart_kunai(cx)))),
            );
        }
        if st.enabled && !st.error.is_empty() {
            c = c.child(row(false).child(widgets::bad_text(st.error.clone())));
        }
        if st.enabled {
            c = c.child(
                row(false)
                    .child(div().flex_1().child(widgets::sub_text("Turning it off keeps the sign-in, so turning it back on is one click.")))
                    .child(button("node-off", "Turn off", Weight::Ghost, !busy, cx.listener(|this, _, _, cx| this.flip_node(false, cx)))),
            );
        }
        if let Some(e) = &n.node_error {
            c = c.child(row(false).child(widgets::bad_text(e.clone())));
        }
        c.into_any_element()
    }

    fn render_pin(&mut self, label: &str, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::calm();
        let n = &self.net;
        let Some(p) = n.pin.clone() else {
            return widgets::sub_text("Reading the network lock\u{2026}").into_any_element();
        };
        let (min, max) = (if p.min_len > 0 { p.min_len } else { 6 }, if p.max_len > 0 { p.max_len } else { 12 });
        let (title, sub) = if !p.set {
            (
                "Off \u{2014} no PIN set".to_string(),
                format!("Another device on your wifi can reach {label} without Tailscale, once you set a PIN. Setting one turns it on straight away."),
            )
        } else if p.enabled {
            ("Locked with a PIN".into(), "Devices on your wifi need this PIN. They stay signed in afterwards.".into())
        } else {
            ("PIN ready \u{2014} network access is off".into(), "A PIN is set, but no network address was found to serve.".into())
        };
        let mut c = card().child(
            row(true).child(widgets::label(title, Some(sub.into()))).when(!n.editing, |d| {
                d.child(button("pin-edit", if p.set { "Change" } else { "Set a PIN" }, Weight::Plain, true, cx.listener(|this, _, window, cx| {
                    this.net.editing = true;
                    this.net.pin_saved = false;
                    this.net.pin_error = None;
                    Self::set_text(&this.inputs.pin, "", cx);
                    this.inputs.pin.update(cx, |i, cx| i.focus(window, cx));
                    cx.notify();
                })))
            }),
        );
        if n.editing {
            let pin = self.text(&self.inputs.pin, cx);
            let (rule, ok) = pin_rule(&pin, min);
            let can = ok && pin.len() <= max && !n.pin_busy;
            c = c.child(
                div()
                    .px(px(16.))
                    .pb(px(14.))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(div().w(px(180.)).child(self.inputs.pin.clone()))
                            .child(button("pin-save", "Save", Weight::Solid, can, cx.listener(|this, _, _, cx| this.save_pin(cx))))
                            .child(button("pin-cancel", "Cancel", Weight::Ghost, true, cx.listener(|this, _, _, cx| {
                                this.net.editing = false;
                                this.net.pin_error = None;
                                Self::set_text(&this.inputs.pin, "", cx);
                                cx.notify();
                            }))),
                    )
                    .child(div().text_size(px(12.5)).text_color(if ok { t.ok } else { t.text3 }).child(rule)),
            );
        }
        if n.pin_saved {
            c = c.child(div().px(px(16.)).pb(px(12.)).text_size(px(12.5)).text_color(t.ok).child("PIN saved. Every device was signed out."));
        }
        if let Some(e) = &n.pin_error {
            c = c.child(div().px(px(16.)).pb(px(12.)).child(widgets::bad_text(e.clone())));
        }
        if p.set && !p.urls.is_empty() {
            let mut left = div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(div().text_size(px(14.)).font_weight(FontWeight::MEDIUM).child("Open on another device"));
            for u in &p.urls {
                left = left.child(widgets::mono_text(u.clone()));
            }
            left = left.child(widgets::sub_text("The certificate is self-signed, so the browser warns once per device."));
            c = c.child(row(false).child(left));
            if let Some(fw) = &p.firewall {
                c = c.child(
                    row(false).child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(div().text_size(px(14.)).font_weight(FontWeight::MEDIUM).text_color(t.ask).child(format!("{} may be blocking it", fw.tool)))
                            .child(widgets::sub_text(
                                "This machine's firewall drops incoming connections by default. If the other device cannot reach the address, run this once:",
                            ))
                            .child(widgets::mono_text(fw.command.clone()).p(px(8.)).rounded(px(7.)).bg(t.sunk)),
                    ),
                );
            }
        }
        if p.set && !n.devices.is_empty() {
            let now = clock::now_secs();
            let mut left = div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(div().text_size(px(14.)).font_weight(FontWeight::MEDIUM).child(format!("Signed in ({})", n.devices.len())));
            for d in &n.devices {
                left = left.child(widgets::sub_text(format!(
                    "{} \u{b7} added {} \u{b7} seen {}",
                    if d.label.is_empty() { "device" } else { &d.label },
                    clock::ago(d.created, now),
                    clock::ago(d.seen, now)
                )));
            }
            c = c.child(row(false).child(left).child(button("pin-signout", "Sign out all", Weight::Ghost, !n.pin_busy, cx.listener(|this, _, _, cx| this.sign_out_all(cx)))));
        }
        if p.set && !n.editing {
            let mut r = row(false).child(widgets::label("Remove the PIN", Some("Removes the PIN and stops serving this network straight away.".into())));
            if n.arm_remove {
                r = r
                    .child(button("pin-remove-yes", "Remove", Weight::Danger, !n.pin_busy, cx.listener(|this, _, _, cx| this.remove_pin(cx))))
                    .child(button("pin-remove-keep", "Keep", Weight::Ghost, true, cx.listener(|this, _, _, cx| {
                        this.net.arm_remove = false;
                        cx.notify();
                    })));
            } else {
                r = r.child(button("pin-remove", "Remove", Weight::Ghost, true, cx.listener(|this, _, _, cx| {
                    this.net.arm_remove = true;
                    cx.notify();
                })));
            }
            c = c.child(r);
        }
        c.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_rule_says_what_is_missing() {
        assert_eq!(pin_rule("12a", 6), ("Digits only.".to_string(), false));
        assert_eq!(pin_rule("48291", 6), ("1 more digit.".to_string(), false));
        assert_eq!(pin_rule("4", 6).0, "5 more digits.");
        assert!(pin_rule("482915", 6).1);
    }

    #[test]
    fn restart_names_what_it_closes() {
        assert_eq!(closes_text(0), "");
        assert_eq!(closes_text(1), " 1 running session closes; reopen it from Recent.");
        assert_eq!(closes_text(3), " 3 running sessions close; reopen them from Recent.");
    }
}
