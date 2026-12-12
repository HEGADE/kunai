// Network: who can reach this machine, and how they prove it. Two groups.
//
// The tailnet device (internal/tailnode): kunai joining your tailnet as a
// device of its own, so a phone reaches it with no Tailscale app on this
// machine. The switch starts it at once, Sign in is the one link that joins
// it, Restart finishes the step that needs one and says first how many
// sessions it closes, and turning it off keeps the identity so turning it
// back on is one click. It is followed while something is still happening
// and left alone once settled.
//
// The network PIN (network/pin.rs): another device on the same Wi-Fi can open
// kunai once a PIN is set.

mod access;
mod pin;

use super::clock;
use super::rows::{self, Dot};
use super::{SettingsView, fail};
use crate::api::settings::{LanDevice, LanPin, TailnetNode, req};
use gpui::{AnyElement, ClipboardItem, Context, SharedString, Window, div, prelude::*};

#[derive(Default)]
pub struct State {
    node: Option<TailnetNode>,
    node_busy: bool,
    /// kunai is restarting: briefly unreachable, which is not a fault.
    restarting: bool,
    copied: Option<String>,
    polling: bool,
    pin: Option<LanPin>,
    devices: Vec<LanDevice>,
    pub(super) editing: bool,
    pin_busy: bool,
    pin_error: Option<String>,
    pin_saved: bool,
    arm_remove: bool,
    access: Option<crate::api::settings::TailnetAccess>,
    access_busy: bool,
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
        self.load_access(cx);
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

    pub(super) fn poll_network(&mut self, cx: &mut Context<Self>) {
        let settled = !self.net.restarting && self.net.node.as_ref().is_some_and(|n| n.settled());
        if !settled && !self.net.polling {
            self.load_node(cx);
        }
    }

    fn flip_node(&mut self, on: bool, cx: &mut Context<Self>) {
        self.net.node_busy = true;
        self.call(req::set_tailnet_node(on), cx, move |this, res: anyhow::Result<TailnetNode>, cx| {
            this.net.node_busy = false;
            match res {
                Ok(n) => this.net.node = Some(n),
                Err(e) => fail(cx, if on { "Could not turn the device on" } else { "Could not turn the device off" }, e),
            }
        });
    }

    fn restart_kunai(&mut self, cx: &mut Context<Self>) {
        self.net.node_busy = true;
        self.call(req::restart(), cx, |this, res: anyhow::Result<serde_json::Value>, cx| {
            this.net.node_busy = false;
            match res {
                Ok(_) => this.net.restarting = true,
                Err(e) => fail(cx, "Could not restart kunai", e),
            }
        });
    }

    /// A blue Copy that says Copied once it has.
    fn copy_link(&self, id: &str, text: String, cx: &mut Context<Self>) -> AnyElement {
        let done = self.net.copied.as_deref() == Some(text.as_str());
        rows::link(SharedString::from(id.to_string()), if done { "Copied" } else { "Copy" }, cx.listener(move |this, _, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
            this.net.copied = Some(text.clone());
            cx.notify();
        }))
        .into_any_element()
    }

    pub(super) fn render_network(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        vec![self.render_access(window, cx), self.render_node(cx), self.render_pin(window, cx)]
    }

    fn render_node(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let n = &self.net;
        let mut group = rows::group();
        let Some(st) = n.node.clone() else {
            group = group.child(rows::row(true).child(rows::no_icon()).child(rows::quiet("Reading the device\u{2026}")));
            return rows::section("Phone", None, group).into_any_element();
        };
        let busy = n.node_busy;
        let on = st.enabled;
        group = group.child(
            rows::irow(true, "line-phone")
                .child(rows::label("Own tailnet device"))
                .child(rows::switch_col(rows::switch("node-switch", on, !busy && !n.restarting, cx.listener(move |this, _, _, cx| this.flip_node(!on, cx))))),
        );
        let mut note: Option<gpui::Div> = None;
        if n.restarting {
            group = group.child(rows::irow(false, "line-server").child(rows::label("kunai")).child(rows::col().child(rows::status(Dot::Warn, "Restarting"))));
            note = Some(rows::note("Back in a few seconds; this reconnects on its own.", None));
        } else if on && st.state == "needs_login" {
            let url = st.auth_url.clone();
            let mut col = rows::col().child(rows::status(Dot::Warn, "Signed out"));
            if !url.is_empty() {
                col = col.child(div().ml_auto().child(rows::link("node-signin", "Sign in", move |_, _, cx| cx.open_url(&url))));
            }
            group = group.child(rows::irow(false, "line-server").child(rows::label(st.hostname.clone())).child(col));
            note = Some(rows::note("The account you sign in with decides which tailnet it joins.", None));
        } else if on && st.state == "running" {
            if !st.url.is_empty() {
                let copy = st.cert_ready.then(|| self.copy_link("node-copy", st.url.clone(), cx));
                group = group.child(rows::row2(false, "line-link", "Address", st.url.clone(), copy));
            }
            let cert = if st.serving && st.cert_ready {
                rows::status(Dot::On, "Ready")
            } else {
                rows::status(Dot::Warn, "On its way")
            };
            group = group.child(rows::irow(false, "line-shield").child(rows::label("Certificate")).child(rows::col().child(cert)));
            if st.serving && !st.cert_ready {
                // Said, because otherwise a tab times out on a device that
                // is up, which reads as broken.
                note = Some(rows::warn_note("First time only: give it a minute before opening the address."));
            }
            if let Some(exp) = clock::parse_rfc3339(&st.key_expiry) {
                let soon = exp - clock::now_secs() < 30 * 86400;
                let day = clock::day_local(exp, clock::local_offset());
                let col = if soon { rows::col().child(rows::status(Dot::Warn, day)) } else { rows::col().child(rows::value(day)) };
                group = group.child(rows::irow(false, "line-key").child(rows::label("Sign-in expires")).child(col));
                if soon && note.is_none() {
                    note = Some(rows::warn_note("Turn off key expiry for this device in the Tailscale admin console."));
                }
            }
        } else if on {
            group = group.child(rows::irow(false, "line-server").child(rows::label(st.hostname.clone())).child(rows::col().child(rows::status(Dot::Warn, "Connecting"))));
        }
        if st.restart_needed && !n.restarting {
            let what = if on { "Use this address everywhere" } else { "Finish turning it off" };
            group = group.child(
                rows::irow(false, "line-update").child(rows::label(what)).child(rows::col().child(div().ml_auto().child(if busy {
                    rows::idle_link("restart-kunai", "Restart").into_any_element()
                } else {
                    rows::link("restart-kunai", "Restart", cx.listener(|this, _, _, cx| this.restart_kunai(cx))).into_any_element()
                }))),
            );
            let why = if on { "Notifications and previews switch to it after a restart." } else { "Previews and notifications go back to normal after a restart." };
            let closes = closes_text(st.running_sessions);
            note = Some(if closes.is_empty() { rows::note(why, None) } else { rows::warn_note(format!("{why}{closes}")) });
        }
        if on && !st.error.is_empty() {
            note = Some(rows::bad_note(st.error.clone()));
        }
        let note = note.unwrap_or_else(|| rows::note("With its own device, the Tailscale app here is not needed.", None));
        rows::section("Phone", None, div().flex().flex_col().child(group).child(note)).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restart_names_what_it_closes() {
        assert_eq!(closes_text(0), "");
        assert_eq!(closes_text(1), " 1 running session closes; reopen it from Recent.");
        assert_eq!(closes_text(3), " 3 running sessions close; reopen them from Recent.");
    }
}
