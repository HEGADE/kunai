// Signing the new machine in to Claude, once its kunai answers: the same
// sign-in Settings > Accounts runs (internal/server/accountlogin.go), against
// THAT machine. Its link opens in this computer's browser; the machine
// notices the browser finishing on its own, and a pasted code finishes it too.
// Offered only when no account there is signed in already.

use super::AddMachine;
use super::model::{self, SignIn};
use crate::api::settings::{AccountInfo, LoginStart, LoginStatus, req};
use gpui::{AppContext as _, Context, Window};
use std::time::Duration;

/// How often the machine is asked whether the browser finished.
const POLL: Duration = Duration::from_secs(2);

impl AddMachine {
    /// Reads the machine's accounts: one signed in already means nothing
    /// to do; otherwise the sign-in is offered, with the name prefilled.
    pub(super) fn check_accounts(&mut self, cx: &mut Context<Self>) {
        let Some(api) = self.peer() else { return };
        self.account = SignIn::Checking;
        let epoch = self.epoch;
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { api.fetch::<Vec<AccountInfo>>(&req::accounts()) }).await;
            let _ = this.update(cx, |this, cx| {
                if this.epoch != epoch {
                    return;
                }
                match res {
                    Ok(list) if list.iter().any(|a| a.ready) => this.account = SignIn::Unneeded,
                    Ok(list) => {
                        let name = list.iter().find(|a| a.default).or(list.first()).map(|a| a.name.clone()).unwrap_or_else(|| "Claude".into());
                        this.peer_accounts = list.into_iter().map(|a| a.name).collect();
                        this.account_name.update(cx, |i, cx| i.set_text(&name, cx));
                        this.account = SignIn::Ready;
                    }
                    Err(e) => {
                        this.account = SignIn::Failed(format!("Could not ask kunai on {} about its accounts: {e}", this.host(cx)));
                    }
                }
                this.proceed(cx);
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn start_sign_in(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.account, SignIn::Ready | SignIn::Failed(_)) {
            return;
        }
        let Some(api) = self.peer() else { return };
        let mut name = self.text(&self.account_name, cx);
        if name.is_empty() {
            name = "Claude".into();
        }
        let reauth = model::is_existing_account(&name, &self.peer_accounts);
        self.editing_name = false;
        self.account = SignIn::Starting;
        let epoch = self.epoch;
        let worker = api.clone();
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { worker.fetch::<LoginStart>(&req::start_account_login(&name, reauth)) }).await;
            let _ = this.update(cx, |this, cx| {
                if this.epoch != epoch {
                    return;
                }
                match res {
                    Ok(s) if !s.url.is_empty() => {
                        cx.open_url(&s.url);
                        this.login_id = s.login_id;
                        this.login_url = s.url;
                        this.account = SignIn::Waiting;
                        this.poll_login(cx);
                    }
                    Ok(_) => this.account = SignIn::Failed("The machine started the sign-in but gave no link to open.".into()),
                    Err(e) => this.account = SignIn::Failed(format!("Could not start the sign-in: {e}")),
                }
                this.proceed(cx);
            });
        })
        .detach();
        cx.notify();
    }

    /// Asks the machine every few seconds whether the browser finished.
    fn poll_login(&mut self, cx: &mut Context<Self>) {
        let (Some(api), id, epoch) = (self.peer.clone(), self.login_id.clone(), self.epoch) else { return };
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(POLL).await;
                let still = this
                    .update(cx, |this, _| this.epoch == epoch && this.login_id == id && matches!(this.account, SignIn::Waiting | SignIn::Finishing))
                    .unwrap_or(false);
                if !still {
                    return;
                }
                let (a, i) = (api.clone(), id.clone());
                // A failed poll is harmless: the next beat retries, and the
                // paste is always there.
                let Ok(s) = cx.background_spawn(async move { a.fetch::<LoginStatus>(&req::account_login_status(&i)) }).await else { continue };
                let done = this
                    .update(cx, |this, cx| {
                        if this.epoch != epoch || this.login_id != id {
                            return true;
                        }
                        if s.done {
                            this.signed_in(cx);
                            return true;
                        }
                        if !s.error.is_empty() {
                            this.account = SignIn::Failed(s.error.clone());
                            this.login_id.clear();
                            this.proceed(cx);
                            return true;
                        }
                        false
                    })
                    .unwrap_or(true);
                if done {
                    return;
                }
            }
        })
        .detach();
    }

    fn signed_in(&mut self, cx: &mut Context<Self>) {
        // Registered on the machine by the login's own finish: nothing to cancel.
        self.login_id.clear();
        self.show_code = false;
        self.account = SignIn::Done;
        self.proceed(cx);
    }

    pub(super) fn open_again(&mut self, cx: &mut Context<Self>) {
        if !self.login_url.is_empty() {
            cx.open_url(&self.login_url);
        }
    }

    pub(super) fn reveal_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_code = true;
        self.code.update(cx, |i, cx| i.focus(window, cx));
        cx.notify();
    }

    pub(super) fn submit_code(&mut self, cx: &mut Context<Self>) {
        let code = self.text(&self.code, cx);
        if self.account != SignIn::Waiting || code.is_empty() {
            return;
        }
        let Some(api) = self.peer.clone() else { return };
        self.account = SignIn::Finishing;
        self.code_error = None;
        let (id, epoch) = (self.login_id.clone(), self.epoch);
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { api.send(&req::finish_account_login(&id, &code)) }).await;
            let _ = this.update(cx, |this, cx| {
                if this.epoch != epoch || this.account != SignIn::Finishing {
                    return;
                }
                match res {
                    Ok(_) => this.signed_in(cx),
                    Err(e) => {
                        this.account = SignIn::Waiting;
                        this.code_error = Some(format!("{e}"));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// "Sign in later": the machine is linked without it.
    pub(super) fn sign_in_later(&mut self, cx: &mut Context<Self>) {
        self.cancel_login(cx);
        self.account = SignIn::Later;
        self.proceed(cx);
    }

    /// Gives an unfinished sign-in back to the machine.
    pub(super) fn cancel_login(&mut self, cx: &mut Context<Self>) {
        if self.login_id.is_empty() {
            return;
        }
        let Some(api) = self.peer.clone() else { return };
        let id = std::mem::take(&mut self.login_id);
        cx.background_spawn(async move {
            let _ = api.send(&req::cancel_account_login(&id));
        })
        .detach();
    }
}
