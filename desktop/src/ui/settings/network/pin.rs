// The network PIN (internal/lanauth): another device on the same Wi-Fi can
// open kunai once a PIN is set, and setting one turns that on. The PIN is
// shown as it is typed, on purpose: this is where it is chosen, at the
// machine, and a PIN mistyped behind dots is one you cannot use from the
// tablet. It is typed twice for the same reason. Whether a PIN is too obvious
// is the server's call; its sentence is shown as it is.

use super::super::clock;
use super::super::rows::{self, Dot};
use super::super::{SettingsView, fail};
use crate::api::settings::{LanDevice, LanPin, req};
use gpui::{AnyElement, Context, IntoElement, SharedString, Window, div, prelude::*};

/// The one live line under the PIN rows: what is still missing, so Save is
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
    (format!("{n} digits. Runs and repeats are refused: they get guessed first."), true)
}

impl SettingsView {
    pub(super) fn load_pin(&mut self, cx: &mut Context<Self>) {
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

    fn pin_limits(&self) -> (usize, usize) {
        let p = self.net.pin.as_ref();
        (p.map(|p| p.min_len).filter(|n| *n > 0).unwrap_or(6), p.map(|p| p.max_len).filter(|n| *n > 0).unwrap_or(12))
    }

    /// Whether the two PINs typed make one that can be saved.
    fn pin_ready(&self, cx: &Context<Self>) -> bool {
        let (min, max) = self.pin_limits();
        let pin = self.text(&self.inputs.pin, cx);
        pin_rule(&pin, min).1 && pin.len() <= max && pin == self.text(&self.inputs.pin_again, cx)
    }

    pub(in super::super) fn save_pin(&mut self, cx: &mut Context<Self>) {
        if !self.net.editing || self.net.pin_busy || !self.pin_ready(cx) {
            return;
        }
        let pin = self.text(&self.inputs.pin, cx);
        self.net.pin_busy = true;
        self.net.pin_error = None;
        self.call(req::set_lan_pin(&pin), cx, |this, res: anyhow::Result<serde_json::Value>, cx| {
            this.net.pin_busy = false;
            match res {
                Ok(_) => {
                    this.cancel_pin(cx);
                    this.net.pin_saved = true;
                    this.load_pin(cx);
                }
                Err(e) => this.net.pin_error = Some(e.to_string()),
            }
        });
    }

    /// Puts the PIN rows away, and the digits typed with them.
    pub(in super::super) fn cancel_pin(&mut self, cx: &mut Context<Self>) {
        self.net.editing = false;
        self.net.pin_error = None;
        Self::set_text(&self.inputs.pin, "", cx);
        Self::set_text(&self.inputs.pin_again, "", cx);
    }

    fn start_pin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_flows(cx);
        self.net.editing = true;
        self.net.pin_saved = false;
        Self::focus(&self.inputs.pin, window, cx);
        cx.notify();
    }

    fn remove_pin(&mut self, cx: &mut Context<Self>) {
        self.net.pin_busy = true;
        self.net.pin_error = None;
        self.call(req::clear_lan_pin(), cx, |this, res: anyhow::Result<serde_json::Value>, cx| {
            this.net.pin_busy = false;
            this.net.arm_remove = false;
            match res {
                Ok(_) => this.load_pin(cx),
                Err(e) => fail(cx, "Could not remove the PIN", e),
            }
        });
    }

    fn sign_out_all(&mut self, cx: &mut Context<Self>) {
        self.net.pin_busy = true;
        self.call(req::forget_lan_devices(), cx, |this, res: anyhow::Result<serde_json::Value>, cx| {
            this.net.pin_busy = false;
            match res {
                Ok(_) => this.load_pin(cx),
                Err(e) => fail(cx, "Could not sign the devices out", e),
            }
        });
    }

    /// The two rows a PIN is typed into, the second with Save.
    fn pin_rows(&self, window: &Window, cx: &mut Context<Self>) -> [AnyElement; 2] {
        let can = !self.net.pin_busy && self.pin_ready(cx);
        [
            rows::flow_row().child(self.field(&self.inputs.pin, window, cx).flex_1().min_w_0()).into_any_element(),
            rows::flow_row()
                .child(self.field(&self.inputs.pin_again, window, cx).flex_1().min_w_0())
                .child(rows::button("pin-save", if self.net.pin_busy { "Saving\u{2026}" } else { "Save" }, can, cx.listener(|this, _, _, cx| this.save_pin(cx))))
                .child(rows::cancel("pin-cancel", cx.listener(|this, _, _, cx| {
                    this.cancel_pin(cx);
                    cx.notify();
                })))
                .into_any_element(),
        ]
    }

    /// What the line under the group says about the PIN being typed.
    fn pin_rule_note(&self, cx: &Context<Self>) -> gpui::Div {
        let (min, _) = self.pin_limits();
        let pin = self.text(&self.inputs.pin, cx);
        let again = self.text(&self.inputs.pin_again, cx);
        let (rule, ok) = pin_rule(&pin, min);
        if ok && !again.is_empty() && again != pin {
            rows::warn_note("The two PINs differ.")
        } else {
            rows::note(rule, None)
        }
    }

    pub(super) fn render_pin(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let n = &self.net;
        let mut group = rows::group();
        let Some(p) = n.pin.clone() else {
            group = group.child(rows::row(true).child(rows::no_icon()).child(rows::quiet("Reading the network lock\u{2026}")));
            return rows::section("Local network", None, group).into_any_element();
        };
        let access = if !p.set {
            rows::status(Dot::Off, "Off")
        } else if p.enabled {
            rows::status(Dot::On, "Allowed")
        } else {
            rows::status(Dot::Warn, "No address")
        };
        group = group.child(rows::irow(true, "line-wifi").child(rows::label("Devices on this Wi-Fi")).child(rows::col().child(access)));
        let editing = n.editing;
        let mut pin_col = rows::col().child(if p.set { rows::value("Set") } else { rows::quiet("Not set") });
        if !editing {
            pin_col = pin_col.child(div().ml_auto().child(rows::link("pin-edit", if p.set { "Change" } else { "Set PIN" }, cx.listener(|this, _, window, cx| this.start_pin(window, cx)))));
        }
        group = group.child(rows::irow(false, "line-lock").child(rows::label("PIN")).child(pin_col));
        if editing {
            group = group.children(self.pin_rows(window, cx));
        }
        if p.set {
            for (i, u) in p.urls.iter().enumerate() {
                let copy = self.copy_link(&format!("lan-copy-{i}"), u.clone(), cx);
                group = group.child(rows::row2(false, "line-link", "Open on another device", u.clone(), Some(copy)));
            }
            if let Some(fw) = &p.firewall {
                let copy = self.copy_link("firewall-copy", fw.command.clone(), cx);
                group = group.child(rows::row2(false, "line-shield", format!("{} may be blocking it", fw.tool), fw.command.clone(), Some(copy)));
            }
            if !n.devices.is_empty() {
                let now = clock::now_secs();
                let seen = n.devices.iter().map(|d| d.seen).max().unwrap_or(0);
                let busy = n.pin_busy;
                group = group.child(
                    rows::irow(false, "line-laptop")
                        .child(rows::label(format!("Signed in ({})", n.devices.len())))
                        .child(rows::col().child(rows::value(format!("seen {}", clock::ago(seen, now)))).child(div().ml_auto().child(if busy {
                            rows::idle_link("pin-signout", "Sign out").into_any_element()
                        } else {
                            rows::link("pin-signout", "Sign out", cx.listener(|this, _, _, cx| this.sign_out_all(cx))).into_any_element()
                        }))),
                );
            }
            if !editing {
                let mut col = rows::col();
                if n.arm_remove {
                    col = col
                        .child(rows::link("pin-remove-keep", "Keep", cx.listener(|this, _, _, cx| {
                            this.net.arm_remove = false;
                            cx.notify();
                        })))
                        // Keep already sits on the right; Remove follows it.
                        .child(rows::danger_link("pin-remove-yes", "Remove", cx.listener(|this, _, _, cx| this.remove_pin(cx))).ml_0());
                } else {
                    col = col.child(div().ml_auto().child(rows::danger_link("pin-remove", "Remove", cx.listener(|this, _, _, cx| {
                        this.net.arm_remove = true;
                        cx.notify();
                    }))));
                }
                let what: SharedString = if n.arm_remove { "Stop serving this network?".into() } else { "Remove the PIN".into() };
                group = group.child(rows::irow(false, "line-lock").child(rows::label(what)).child(col));
            }
        }
        let note = if let Some(e) = &n.pin_error {
            rows::bad_note(e.clone())
        } else if editing {
            self.pin_rule_note(cx)
        } else if n.pin_saved {
            rows::note("PIN saved. Every device was signed out.", None)
        } else if p.set {
            rows::note("The certificate is self-signed, so a browser warns once per device.", None)
        } else {
            rows::note("Setting a PIN lets a device on this Wi-Fi in, with no Tailscale.", None)
        };
        rows::section("Local network", None, div().flex().flex_col().child(group).child(note)).into_any_element()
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
}
