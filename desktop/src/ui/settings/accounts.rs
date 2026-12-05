// Accounts: the Claude subscriptions this machine runs sessions on, and adding
// one with no terminal (internal/server/accountlogin.go).
//
// The flow is the web's: name the account, open the sign-in link (in the
// browser, or send it to whoever owns the account; it opens Claude, not
// kunai), paste the code back. A newer CLI can finish on its own when the
// browser is on this machine, so while the paste box is up the status is
// polled and the flow closes hands-free when it says done.
//
// Below the list sits the one account setting that is not a credential:
// moving a session to another account when one hits its limit.

use super::widgets::{self, Dot, Weight, button, card, dot, row};
use super::{SettingsView, fail};
use crate::api::settings::{AccountInfo, Api, LoginStart, LoginStatus, req};
use crate::theme;
use gpui::{AnyElement, Context, FontWeight, IntoElement, SharedString, Window, div, prelude::*, px};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Step {
    #[default]
    Idle,
    Name,
    Reauth,
    Link,
    Saving,
}

/// One row; `ready` None while its signed-in check is still in flight.
#[derive(Clone)]
pub struct Row {
    name: String,
    default: bool,
    ready: Option<bool>,
}

#[derive(Default)]
pub struct State {
    rows: Vec<Row>,
    loaded: bool,
    error: Option<String>,
    step: Step,
    name: String,
    login_id: String,
    url: String,
    /// The machine the login was started on, so a cancel or a finish goes
    /// there even if another machine has been picked since.
    login_api: Option<Api>,
    busy: bool,
    flow_error: Option<String>,
    reauth: bool,
    success: Option<String>,
    copied: bool,
    failover_busy: bool,
    /// Bumped on every reset, so an answer to an abandoned flow is dropped.
    epoch: u64,
    polling: bool,
}

impl SettingsView {
    /// Seeds the list from the machine's cached account names so it paints at
    /// once, then asks for the real status. Providers are filtered out: the
    /// cached list is what a New Session picker offers, accounts AND providers.
    pub(super) fn load_accounts(&mut self, cx: &mut Context<Self>) {
        if !self.acc.loaded
            && let Some(s) = self.sel_stats()
        {
            self.acc.rows = s
                .clis
                .iter()
                .filter(|n| !s.provider_models.contains_key(*n))
                .enumerate()
                .map(|(i, n)| Row { name: n.clone(), default: i == 0, ready: None })
                .collect();
        }
        self.call(req::accounts(), cx, |this, res: anyhow::Result<Vec<AccountInfo>>, _| {
            this.acc.loaded = true;
            match res {
                Ok(list) => {
                    this.acc.error = None;
                    this.acc.rows = list.into_iter().map(|a| Row { name: a.name, default: a.default, ready: Some(a.ready) }).collect();
                }
                Err(e) => this.acc.error = Some(e.to_string()),
            }
        });
    }

    pub(super) fn reset_account_flow(&mut self, cx: &mut Context<Self>) {
        self.acc.epoch += 1;
        if !self.acc.login_id.is_empty()
            && let Some(api) = self.acc.login_api.clone()
        {
            let id = std::mem::take(&mut self.acc.login_id);
            self.spawn(cx, move || api.send(&req::cancel_account_login(&id)), |_, _, _| {});
        }
        let a = &mut self.acc;
        a.step = Step::Idle;
        a.name.clear();
        a.login_id.clear();
        a.url.clear();
        a.login_api = None;
        a.busy = false;
        a.flow_error = None;
        a.reauth = false;
        a.copied = false;
        Self::set_text(&self.inputs.account_name, "", cx);
        Self::set_text(&self.inputs.account_code, "", cx);
    }

    fn sign_in_again(&mut self, name: String, cx: &mut Context<Self>) {
        self.reset_account_flow(cx);
        self.acc.success = None;
        self.acc.name = name;
        self.acc.reauth = true;
        self.acc.step = Step::Reauth;
        self.begin_link(cx);
    }

    /// Step 1 -> 2 for a new account (Enter in the name field lands here).
    pub(super) fn begin_account_link(&mut self, cx: &mut Context<Self>) {
        if self.acc.step != Step::Name {
            return;
        }
        self.acc.name = self.text(&self.inputs.account_name, cx).trim().to_string();
        self.begin_link(cx);
    }

    fn begin_link(&mut self, cx: &mut Context<Self>) {
        if self.acc.name.is_empty() || self.acc.busy {
            return;
        }
        let Some(m) = self.sel() else { return };
        let api = m.api.clone();
        self.acc.busy = true;
        self.acc.flow_error = None;
        self.acc.success = None;
        let epoch = self.acc.epoch;
        let (name, reauth) = (self.acc.name.clone(), self.acc.reauth);
        let worker = api.clone();
        self.spawn(cx, move || worker.fetch::<LoginStart>(&req::start_account_login(&name, reauth)), move |this, res, cx| {
            if epoch != this.acc.epoch {
                // Abandoned while it was being prepared: give the login back.
                if let Ok(s) = res {
                    this.spawn(cx, move || api.send(&req::cancel_account_login(&s.login_id)), |_, _, _| {});
                }
                return;
            }
            this.acc.busy = false;
            match res {
                Ok(s) => {
                    this.acc.login_id = s.login_id;
                    this.acc.url = s.url;
                    this.acc.login_api = Some(api);
                    this.acc.step = Step::Link;
                }
                Err(e) => this.acc.flow_error = Some(e.to_string()),
            }
        });
    }

    pub(super) fn finish_account_login(&mut self, cx: &mut Context<Self>) {
        let code = self.text(&self.inputs.account_code, cx).trim().to_string();
        if self.acc.step != Step::Link || code.is_empty() || self.acc.busy {
            return;
        }
        let Some(api) = self.acc.login_api.clone() else { return };
        self.acc.busy = true;
        self.acc.flow_error = None;
        self.acc.step = Step::Saving;
        self.inputs.account_code.update(cx, |i, cx| i.set_disabled(true, cx));
        let epoch = self.acc.epoch;
        let id = self.acc.login_id.clone();
        self.spawn(cx, move || api.send(&req::finish_account_login(&id, &code)), move |this, res, cx| {
            this.inputs.account_code.update(cx, |i, cx| i.set_disabled(false, cx));
            if epoch != this.acc.epoch {
                return;
            }
            match res {
                Ok(_) => this.account_added(cx),
                Err(e) => {
                    this.acc.flow_error = Some(e.to_string());
                    this.acc.step = Step::Link;
                    this.acc.busy = false;
                }
            }
        });
    }

    /// The login finished (pasted, or the browser completed it on its own).
    fn account_added(&mut self, cx: &mut Context<Self>) {
        self.acc.login_id.clear(); // registered on the server; nothing to cancel
        let name = self.acc.name.clone();
        let msg = if self.acc.reauth {
            format!("{name} is signed in again. Retry your message or account switch.")
        } else {
            format!("{name} was added.")
        };
        self.reset_account_flow(cx);
        self.acc.success = Some(msg);
        self.load_accounts(cx);
        self.reload_stats(cx);
    }

    /// While the paste box is up, a login the browser completed on this
    /// machine is noticed and finished without a paste.
    pub(super) fn poll_account_login(&mut self, cx: &mut Context<Self>) {
        if self.acc.step != Step::Link || self.acc.login_id.is_empty() || self.acc.polling {
            return;
        }
        let Some(api) = self.acc.login_api.clone() else { return };
        self.acc.polling = true;
        let (epoch, id) = (self.acc.epoch, self.acc.login_id.clone());
        self.spawn(cx, move || api.fetch::<LoginStatus>(&req::account_login_status(&id)), move |this, res, cx| {
            this.acc.polling = false;
            // A failed poll is harmless: the next beat retries, and the paste
            // is always there.
            if epoch == this.acc.epoch && this.acc.step == Step::Link && res.is_ok_and(|s| s.done) {
                this.account_added(cx);
            }
        });
    }

    fn remove_account(&mut self, name: String, cx: &mut Context<Self>) {
        let title = format!("Could not remove {name}");
        self.call(req::remove_account(&name), cx, move |this, res: anyhow::Result<serde_json::Value>, cx| match res {
            Ok(_) => {
                this.load_accounts(cx);
                this.reload_stats(cx);
            }
            Err(e) => fail(cx, title, e),
        });
    }

    fn toggle_failover(&mut self, cx: &mut Context<Self>) {
        if self.acc.failover_busy {
            return;
        }
        let on = self.sel_stats().is_some_and(|s| s.failover);
        self.acc.failover_busy = true;
        self.call(req::set_failover(!on), cx, |this, res: anyhow::Result<serde_json::Value>, cx| {
            this.acc.failover_busy = false;
            match res {
                Ok(_) => this.reload_stats(cx),
                Err(e) => fail(cx, "Could not change failover", e),
            }
        });
    }

    pub(super) fn render_accounts(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::calm();
        let a = &self.acc;
        let idle = a.step == Step::Idle;
        let mut out = div().flex().flex_col();
        if let Some(s) = &a.success {
            out = out.child(widgets::sub_text(s.clone()).text_color(t.ok).mb(px(10.)));
        }
        if let Some(e) = &a.error {
            out = out.child(widgets::bad_text(e.clone()).mb(px(10.)));
        }

        let mut list = card();
        if a.rows.is_empty() && !a.loaded {
            list = list.child(row(true).child(dot(Dot::Checking)).child(widgets::sub_text("Checking\u{2026}")));
        }
        for (i, r) in a.rows.iter().enumerate() {
            let status = match r.ready {
                None => Some("checking"),
                Some(false) => Some("signed out"),
                Some(true) => None,
            };
            let d = match r.ready {
                None => Dot::Checking,
                Some(true) => Dot::On,
                Some(false) => Dot::Off,
            };
            let name = r.name.clone();
            let mut el = row(i == 0)
                .when(r.ready == Some(false), |d| d.opacity(0.75))
                .child(dot(d))
                .child(widgets::label(r.name.clone(), status.map(SharedString::from)));
            el = el.child(button(
                SharedString::from(format!("reauth-{i}")),
                "Sign in again",
                Weight::Ghost,
                idle,
                cx.listener(move |this, _, _, cx| this.sign_in_again(name.clone(), cx)),
            ));
            // The last slot is the same width on every row (Remove, or DEFAULT
            // where an account cannot be removed), so the actions line up.
            let slot = div().w(px(72.)).flex_none().flex().justify_end();
            el = el.child(if r.default {
                slot.child(div().text_size(px(10.5)).font_weight(FontWeight::SEMIBOLD).text_color(t.text3).child("DEFAULT"))
            } else {
                let name = r.name.clone();
                slot.child(button(
                    SharedString::from(format!("remove-account-{i}")),
                    "Remove",
                    Weight::Danger,
                    idle,
                    cx.listener(move |this, _, _, cx| this.remove_account(name.clone(), cx)),
                ))
            });
            list = list.child(el);
        }
        if idle {
            list = list.child(
                row(a.rows.is_empty() && a.loaded)
                    .id("add-account")
                    .cursor_pointer()
                    .hover(|d| d.bg(theme::calm().canvas))
                    .child(div().size(px(22.)).rounded_full().bg(t.sunk).flex().items_center().justify_center().child(widgets::ico("plus", 13., t.text2)))
                    .child(widgets::label("Add account", Some("Sign in another Claude subscription".into())))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.acc.success = None;
                        this.acc.step = Step::Name;
                        this.inputs.account_name.update(cx, |i, cx| i.focus(window, cx));
                        cx.notify();
                    })),
            );
        }
        out = out.child(list);

        if !idle {
            out = out.child(self.render_account_flow(window, cx));
        }

        // The failover switch: only meaningful with somewhere to move to.
        if let Some(s) = self.sel_stats()
            && s.clis.len() > 1
        {
            let on = s.failover;
            out = out.child(
                card().mt(px(20.)).child(
                    row(true)
                        .child(widgets::label(
                            "Move to another account at the limit",
                            Some("When one hits its 5-hour or weekly wall, carry on from the account with the most left, Claude or provider.".into()),
                        ))
                        .child(widgets::switch("failover", on, !self.acc.failover_busy, cx.listener(|this, _, _, cx| this.toggle_failover(cx)))),
                ),
            );
        }
        out.into_any_element()
    }

    fn render_account_flow(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        let a = &self.acc;
        let head = |title: String, step: Option<&str>| {
            div()
                .flex()
                .items_center()
                .justify_between()
                .mb(px(10.))
                .child(div().text_size(px(14.5)).font_weight(FontWeight::SEMIBOLD).child(title))
                .children(step.map(|s| div().text_size(px(12.)).text_color(t.text3).child(s.to_string())))
        };
        let lead = |s: String| div().text_size(px(13.5)).line_height(px(20.)).text_color(t.text2).mb(px(8.)).child(s);
        let mut flow = card().mt(px(14.)).p(px(18.));
        let cancel = |enabled: bool, cx: &mut Context<Self>| {
            button("account-cancel", "Cancel", Weight::Ghost, enabled, cx.listener(|this, _, _, cx| {
                this.reset_account_flow(cx);
                cx.notify();
            }))
        };
        match a.step {
            Step::Name => {
                let can = !a.busy && !self.text(&self.inputs.account_name, cx).trim().is_empty();
                flow = flow
                    .child(head("New account".into(), Some("Step 1 of 2")))
                    .child(widgets::field_label("Name this account"))
                    .child(self.inputs.account_name.clone())
                    .child(widgets::sub_text("A label only, so you can tell your accounts apart.").mt(px(6.)))
                    .children(a.flow_error.clone().map(|e| widgets::bad_text(e).mt(px(10.))))
                    .child(
                        div().mt(px(14.)).flex().justify_end().gap(px(8.)).child(cancel(true, cx)).child(button(
                            "account-continue",
                            if a.busy { "Preparing\u{2026}" } else { "Continue" },
                            Weight::Solid,
                            can,
                            cx.listener(|this, _, _, cx| this.begin_account_link(cx)),
                        )),
                    );
            }
            Step::Reauth => {
                flow = flow
                    .child(head(format!("Sign in again to {}", a.name), None))
                    .child(lead(if a.busy {
                        "Preparing the sign-in link\u{2026}".into()
                    } else {
                        "Sign in to reconnect this account. Your existing conversations stay with it.".into()
                    }))
                    .children(a.flow_error.clone().map(|e| widgets::bad_text(e).mt(px(4.))))
                    .child(div().mt(px(14.)).flex().justify_end().gap(px(8.)).child(cancel(true, cx)).when(!a.busy, |d| {
                        d.child(button("account-retry", "Try again", Weight::Solid, true, cx.listener(|this, _, _, cx| this.begin_link(cx))))
                    }));
            }
            Step::Link | Step::Saving => {
                let saving = a.step == Step::Saving;
                let can = !saving && !self.text(&self.inputs.account_code, cx).trim().is_empty();
                let url = a.url.clone();
                let url2 = a.url.clone();
                flow = flow
                    .child(head(
                        format!("{} {}", if a.reauth { "Sign in again to" } else { "Sign in" }, a.name),
                        (!a.reauth).then_some("Step 2 of 2"),
                    ))
                    .when(a.reauth, |d| {
                        d.child(lead("Use the same Claude account to renew its login. Your account name and conversations will stay in place.".into()))
                    })
                    .child(lead(format!(
                        "Open the sign-in page, log in as the account you want {} to be, then paste the code it gives back.",
                        a.name
                    )))
                    .child(widgets::sub_text(
                        "The link opens Claude, not kunai, so it is safe to send to whoever owns the account: they sign in, and only the code comes back. Copy all of what the page gives back, including everything after the #. If it ends on a \"can't reach the site\" error instead, that is expected too: copy the whole address out of the browser bar.",
                    ))
                    .child(
                        div()
                            .mt(px(14.))
                            .flex()
                            .gap(px(8.))
                            .child(button("open-signin", "Open the sign-in page", Weight::Solid, !url.is_empty(), move |_, _, cx| cx.open_url(&url)))
                            .child(button(
                                "copy-signin",
                                if a.copied { "Copied" } else { "Copy link" },
                                Weight::Plain,
                                !url2.is_empty(),
                                cx.listener(move |this, _, _, cx| {
                                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(url2.clone()));
                                    this.acc.copied = true;
                                    cx.notify();
                                }),
                            )),
                    )
                    .child(div().mt(px(16.)).child(widgets::field_label("Paste the code")).child(self.inputs.account_code.clone()))
                    .children(a.flow_error.clone().map(|e| widgets::bad_text(e).mt(px(10.))))
                    .child(
                        div().mt(px(14.)).flex().justify_end().gap(px(8.)).child(cancel(!saving, cx)).child(button(
                            "account-finish",
                            if saving { "Signing in\u{2026}" } else { "Finish" },
                            Weight::Solid,
                            can,
                            cx.listener(|this, _, _, cx| this.finish_account_login(cx)),
                        )),
                    );
            }
            Step::Idle => {}
        }
        flow
    }
}
