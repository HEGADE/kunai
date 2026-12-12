// Who can use the machine over the tailnet (internal/server/tailnetgate.go).
//
// The tailnet is no longer the perimeter: the owner's identity on it is. Every
// device signed in as the owner gets in and nothing else does unless it is
// listed here. The server refuses a change that would lock out the device
// making it, so nothing on this page can strand anybody.
//
// The tag switch is for kunai's own device only: tagged as tag:kunai, it
// belongs to the tailnet instead of acting as the owner. It needs the owner's
// login (a tagged device has no person of its own) and a policy in the
// tailnet that allows the tag, which is what Copy policy hands over.

use super::super::rows::{self, Dot};
use super::super::{SettingsView, fail};
use crate::api::settings::{TailnetAccess, req};
use gpui::{AnyElement, ClipboardItem, Context, Window, div, prelude::*};

/// The logins typed into the allowed field: commas or spaces between them.
pub fn split_logins(text: &str) -> Vec<String> {
    text.split(|c: char| c == ',' || c.is_whitespace())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase)
        .collect()
}

impl SettingsView {
    pub(super) fn load_access(&mut self, cx: &mut Context<Self>) {
        self.call(
            req::tailnet_access(),
            cx,
            |this, res: anyhow::Result<TailnetAccess>, cx| match res {
                Ok(a) => this.fill_access(a, cx),
                Err(_) => this.net.access = None,
            },
        );
    }

    fn fill_access(&mut self, a: TailnetAccess, cx: &mut Context<Self>) {
        let owner = if a.owner.is_empty() {
            a.last_owner.clone()
        } else {
            a.owner.clone()
        };
        Self::set_text(&self.inputs.tn_owner, &owner, cx);
        Self::set_text(&self.inputs.tn_allowed, &a.allowed.join(", "), cx);
        self.net.access = Some(a);
    }

    pub(in super::super) fn save_access(&mut self, cx: &mut Context<Self>) {
        if self.net.access_busy {
            return;
        }
        let owner = self.text(&self.inputs.tn_owner, cx).trim().to_lowercase();
        let allowed = split_logins(&self.text(&self.inputs.tn_allowed, cx));
        self.net.access_busy = true;
        self.call(
            req::set_tailnet_access(&owner, &allowed),
            cx,
            |this, res: anyhow::Result<TailnetAccess>, cx| {
                this.net.access_busy = false;
                match res {
                    Ok(a) => this.fill_access(a, cx),
                    Err(e) => fail(cx, "Could not save who can use this machine", e),
                }
            },
        );
    }

    fn flip_tag(&mut self, on: bool, cx: &mut Context<Self>) {
        self.net.access_busy = true;
        self.call(
            req::set_tailnet_tag(on),
            cx,
            move |this, res: anyhow::Result<TailnetAccess>, cx| {
                this.net.access_busy = false;
                match res {
                    Ok(a) => this.fill_access(a, cx),
                    Err(e) => fail(
                        cx,
                        if on {
                            "Could not tag the device"
                        } else {
                            "Could not untag the device"
                        },
                        e,
                    ),
                }
            },
        );
    }

    pub(super) fn render_access(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(a) = self.net.access.clone() else {
            let group = rows::group().child(
                rows::row(true)
                    .child(rows::no_icon())
                    .child(rows::quiet("Reading who can use it\u{2026}")),
            );
            return rows::section("Who can use it", None, group).into_any_element();
        };
        let busy = self.net.access_busy;
        let who = if a.any_user {
            rows::col().child(rows::status(Dot::Warn, "Any person"))
        } else {
            rows::col().child(rows::value(a.owners.join(", ")))
        };
        let mut group = rows::group()
            .child(
                rows::irow(true, "line-shield")
                    .child(rows::label("Owner"))
                    .child(who),
            )
            .child(
                rows::flow_row().child(
                    self.field(&self.inputs.tn_owner, window, cx)
                        .flex_1()
                        .min_w_0(),
                ),
            )
            .child(
                rows::flow_row()
                    .child(
                        self.field(&self.inputs.tn_allowed, window, cx)
                            .flex_1()
                            .min_w_0(),
                    )
                    .child(rows::button(
                        "access-save",
                        if busy { "Saving\u{2026}" } else { "Save" },
                        !busy,
                        cx.listener(|this, _, _, cx| this.save_access(cx)),
                    )),
            );
        let node_on = self.net.node.as_ref().is_some_and(|n| n.enabled);
        if node_on || a.tag_device {
            let on = a.tag_device;
            let can = !busy && (on || !a.owner.is_empty());
            group = group.child(
                rows::irow(false, "line-key")
                    .child(rows::label(format!("Join as {}", a.tag)))
                    .child(rows::switch_col(rows::switch(
                        "tag-switch",
                        on,
                        can,
                        cx.listener(move |this, _, _, cx| this.flip_tag(!on, cx)),
                    ))),
            );
            let snippet = a.snippet.clone();
            let copied = self.net.copied.as_deref() == Some(snippet.as_str());
            group = group.child(
                rows::irow(false, "line-link")
                    .child(rows::label("Access policy"))
                    .child(rows::col().child(div().ml_auto().child(rows::link(
                        "policy-copy",
                        if copied { "Copied" } else { "Copy policy" },
                        cx.listener(move |this, _, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(snippet.clone()));
                            this.net.copied = Some(snippet.clone());
                            cx.notify();
                        }),
                    )))),
            );
        }
        let note = if a.any_user {
            rows::warn_note(
                "This machine's owner is not known, so every device signed in as a person is let in. Type the owner's Tailscale login and Save.",
            )
        } else if a.tag_device && !a.tag_active {
            rows::note(
                format!(
                    "Paste the policy into your tailnet's access controls; the device then asks for a fresh sign-in to take {}.",
                    a.tag
                ),
                None,
            )
        } else if node_on && !a.tag_device && a.owner.is_empty() {
            rows::note(
                "Tagging the device needs the owner's login saved first.",
                None,
            )
        } else {
            rows::note(
                "Your devices, and the people listed, can use this machine. Another kunai tagged tag:kunai only reaches what machines need.",
                None,
            )
        };
        rows::section(
            "Who can use it",
            None,
            div().flex().flex_col().child(group).child(note),
        )
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::split_logins;

    #[test]
    fn logins_split_on_commas_and_spaces() {
        assert_eq!(
            split_logins(" A@x.com, b@y.com\nc@z.com  "),
            vec!["a@x.com", "b@y.com", "c@z.com"]
        );
        assert!(split_logins(" , ").is_empty());
    }
}
