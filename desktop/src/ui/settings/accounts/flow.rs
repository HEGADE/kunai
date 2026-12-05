// The account flow's rows, inside the Accounts group: the name row (an input,
// Sign in, Cancel) and the wait row under an account being signed in. Only
// the presentation lives here, so a new design replaces this file alone.

use super::super::SettingsView;
use super::super::rows;
use super::Step;
use gpui::{ClipboardItem, Context, IntoElement, Window, prelude::*};

impl SettingsView {
    pub(super) fn account_name_row(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let can = !self.text(&self.inputs.account_name, cx).trim().is_empty();
        rows::flow_row()
            .child(self.field(&self.inputs.account_name, window, cx).flex_1().min_w_0())
            .child(rows::button("account-signin", "Sign in", can, cx.listener(|this, _, _, cx| this.begin_account_link(cx))))
            .child(rows::cancel("account-cancel", cx.listener(|this, _, _, cx| {
                this.reset_account_flow(cx);
                cx.notify();
            })))
    }

    pub(super) fn account_wait_row(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let a = &self.acc;
        let what = match a.step {
            Step::Starting => "Preparing the page\u{2026}",
            Step::Saving => "Signing in\u{2026}",
            _ => "Waiting for browser",
        };
        let url = (a.step == Step::Link && !a.url.is_empty()).then(|| a.url.clone());
        let copy = a.url.clone();
        rows::wait_row(
            "account-wait",
            what,
            url,
            a.copied,
            self.field(&self.inputs.account_code, window, cx),
            cx.listener(move |this, _, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                this.acc.copied = true;
                cx.notify();
            }),
            cx.listener(|this, _, _, cx| {
                this.reset_account_flow(cx);
                cx.notify();
            }),
        )
    }
}
