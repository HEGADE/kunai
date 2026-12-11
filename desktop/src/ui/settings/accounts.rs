// Accounts: the Claude subscriptions this machine runs sessions on, which one
// a new session starts on, and what happens at a usage limit. Adding one, and
// signing an existing one in again, need no terminal
// (internal/server/accountlogin.go): name it, sign in in the browser, and
// either the browser on this machine finishes it on its own (the status is
// polled) or the code it gives back is pasted. The flow's rows are
// accounts/flow.rs.
//
// A row says only what is true of it now (signed in or out) and offers the
// one thing most likely wanted (Sign in when it is signed out). Everything
// else an account can do (sign in again, remove) is on the row's own menu,
// opened by clicking the row.

mod flow;

use super::look::look;
use super::rows::{self, Dot, Item};
use super::{SettingsView, fail};
use crate::api::settings::{AccountInfo, Api, LoginStart, LoginStatus, req};
use gpui::{AnyElement, Context, FontWeight, IntoElement, SharedString, Window, div, prelude::*, px};

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Step {
    #[default]
    Idle,
    /// Naming a new account.
    Name,
    /// Asking the server for a sign-in link.
    Starting,
    /// The link is open in the browser; waiting for it, or for a pasted code.
    Link,
    /// A pasted code is being exchanged.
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
    pub(super) step: Step,
    name: String,
    login_id: String,
    url: String,
    /// The machine the login was started on, so a cancel or a finish goes
    /// there even if another machine has been picked since.
    login_api: Option<Api>,
    flow_error: Option<String>,
    /// Signing an existing account in again, rather than adding one.
    reauth: bool,
    copied: bool,
    failover_busy: bool,
    default_busy: bool,
    /// Bumped on every reset, so an answer to an abandoned flow is dropped.
    epoch: u64,
    polling: bool,
}

/// The order a list of profiles takes when `name` becomes the one new
/// sessions start on: it moves to the front, the rest keep their order.
pub fn with_default_first(list: Vec<serde_json::Value>, name: &str) -> Vec<serde_json::Value> {
    let (mut first, rest): (Vec<_>, Vec<_>) = list.into_iter().partition(|p| p.get("name").and_then(|n| n.as_str()) == Some(name));
    first.extend(rest);
    first
}

impl SettingsView {
    /// The fixture's accounts (fixture.rs), as if the machine had answered.
    pub(super) fn seed_accounts(&mut self, list: Vec<AccountInfo>) {
        self.acc.loaded = true;
        self.acc.rows = list.into_iter().map(|a| Row { name: a.name, default: a.default, ready: Some(a.ready) }).collect();
    }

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
        a.flow_error = None;
        a.reauth = false;
        a.copied = false;
        Self::set_text(&self.inputs.account_name, "", cx);
        Self::set_text(&self.inputs.account_code, "", cx);
    }

    fn start_add_account(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_flows(cx);
        self.acc.step = Step::Name;
        Self::focus(&self.inputs.account_name, window, cx);
        cx.notify();
    }

    fn sign_in_again(&mut self, name: String, cx: &mut Context<Self>) {
        self.close_flows(cx);
        self.acc.name = name;
        self.acc.reauth = true;
        self.begin_link(cx);
    }

    /// The name is given (Enter in the field, or Sign in).
    pub(super) fn begin_account_link(&mut self, cx: &mut Context<Self>) {
        if self.acc.step != Step::Name {
            return;
        }
        self.acc.name = self.text(&self.inputs.account_name, cx).trim().to_string();
        self.begin_link(cx);
    }

    fn begin_link(&mut self, cx: &mut Context<Self>) {
        if self.acc.name.is_empty() || self.acc.step == Step::Starting {
            return;
        }
        let Some(m) = self.sel() else { return };
        let api = m.api.clone();
        self.acc.step = Step::Starting;
        self.acc.flow_error = None;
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
            match res {
                Ok(s) => {
                    // The page opens at once: the next thing to do is in the
                    // browser, and the row under the account says so.
                    if !s.url.is_empty() {
                        cx.open_url(&s.url);
                    }
                    this.acc.login_id = s.login_id;
                    this.acc.url = s.url;
                    this.acc.login_api = Some(api);
                    this.acc.step = Step::Link;
                }
                Err(e) => {
                    this.acc.flow_error = Some(e.to_string());
                    this.acc.step = if this.acc.reauth { Step::Idle } else { Step::Name };
                    if this.acc.reauth {
                        fail(cx, format!("Could not start signing {} in", this.acc.name), anyhow::anyhow!(this.acc.flow_error.take().unwrap_or_default()));
                        this.acc.reauth = false;
                        this.acc.name.clear();
                    }
                }
            }
        });
    }

    pub(super) fn finish_account_login(&mut self, cx: &mut Context<Self>) {
        let code = self.text(&self.inputs.account_code, cx).trim().to_string();
        if self.acc.step != Step::Link || code.is_empty() {
            return;
        }
        let Some(api) = self.acc.login_api.clone() else { return };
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
                }
            }
        });
    }

    /// The login finished (pasted, or the browser completed it on its own):
    /// the progress rows go and the account is an ordinary row.
    fn account_added(&mut self, cx: &mut Context<Self>) {
        self.acc.login_id.clear(); // registered on the server; nothing to cancel
        let name = self.acc.name.clone();
        let title = if self.acc.reauth { format!("{name} is signed in again") } else { format!("{name} was added") };
        self.reset_account_flow(cx);
        crate::ui::shell::toast::success(cx, title, None);
        self.load_accounts(cx);
        self.reload_stats(cx);
    }

    /// While the link is out, a login the browser completed on this machine
    /// is noticed and finished without a paste.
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

    fn set_failover(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.acc.failover_busy || self.sel_stats().is_some_and(|s| s.failover == on) {
            return;
        }
        self.acc.failover_busy = true;
        self.call(req::set_failover(on), cx, |this, res: anyhow::Result<serde_json::Value>, cx| {
            this.acc.failover_busy = false;
            match res {
                Ok(_) => this.reload_stats(cx),
                Err(e) => fail(cx, "Could not change what happens at the limit", e),
            }
        });
    }

    /// Makes `name` the account new sessions start on: the machine's profile
    /// list is read whole and written back with it first.
    fn set_default_account(&mut self, name: String, cx: &mut Context<Self>) {
        if self.acc.default_busy || self.acc.rows.iter().any(|r| r.default && r.name == name) {
            return;
        }
        let Some(m) = self.sel() else { return };
        let (api, id) = (m.api.clone(), m.info.id.clone());
        self.acc.default_busy = true;
        self.spawn(
            cx,
            move || {
                let list: Vec<serde_json::Value> = api.fetch(&req::clis())?;
                api.send(&req::set_clis(&with_default_first(list, &name)))
            },
            move |this, res, cx| {
                this.acc.default_busy = false;
                if this.sel_id() != id {
                    return;
                }
                match res {
                    Ok(_) => {
                        this.load_accounts(cx);
                        this.reload_stats(cx);
                    }
                    Err(e) => fail(cx, "Could not change where new sessions start", e),
                }
            },
        );
    }

    pub(super) fn render_accounts_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = vec![self.render_accounts(window, cx)];
        out.extend(self.render_behaviour(cx));
        out.push(self.render_providers(window, cx));
        out
    }

    fn render_accounts(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let l = look();
        let a = &self.acc;
        let mut group = rows::group();
        if a.rows.is_empty() && !a.loaded {
            group = group.child(rows::row(true).child(rows::no_icon()).child(rows::quiet("Checking\u{2026}")));
        } else if a.rows.is_empty() && a.step == Step::Idle {
            group = group.child(rows::row(true).child(rows::no_icon()).child(rows::quiet("No accounts yet")));
        }
        let signing = (a.step != Step::Idle && a.reauth).then(|| a.name.clone());
        let rows_now = a.rows.clone();
        for (i, r) in rows_now.iter().enumerate() {
            let key = format!("account-{i}");
            let mine = signing.as_deref() == Some(r.name.as_str());
            let mut col = rows::col();
            if mine {
                col = col.child(rows::value("Signing in\u{2026}"));
            } else {
                match r.ready {
                    None => col = col.child(rows::quiet("Checking\u{2026}")),
                    Some(true) => {
                        // The row's own menu, offered where it can be seen.
                        let k = key.clone();
                        let open = self.menu.as_deref() == Some(key.as_str());
                        col = col
                            .child(rows::status(Dot::On, "Signed in"))
                            .child(rows::more(SharedString::from(format!("{key}-more")), open, cx.listener(move |this, _, _, cx| this.toggle_menu(&k, cx))));
                    }
                    Some(false) => {
                        let name = r.name.clone();
                        col = col
                            .child(rows::status(Dot::Warn, "Signed out"))
                            .child(rows::link(SharedString::from(format!("signin-{i}")), "Sign in", cx.listener(move |this, _, _, cx| this.sign_in_again(name.clone(), cx))));
                    }
                }
            }
            let mut menu = vec![Item::new("again", "Sign in again")];
            if !r.default {
                menu.push(Item::new("remove", format!("Remove {}", r.name)).danger().sep());
            }
            let name = r.name.clone();
            let row_menu = self.row_menu(&key, menu, cx, move |this, v, cx| match v.as_str() {
                "again" => this.sign_in_again(name.clone(), cx),
                "remove" => this.remove_account(name.clone(), cx),
                _ => {}
            });
            let k = key.clone();
            let el = rows::row(i == 0)
                .id(SharedString::from(key))
                .relative()
                .cursor_pointer()
                .hover(|s| s.bg(look().flow_bg))
                .child(rows::icon_cell(rows::line_icon("line-claude")))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .child(rows::label(r.name.clone()).flex_initial().min_w_0().when(r.default, |d| d.font_weight(FontWeight::MEDIUM)))
                        .when(r.default, |d| {
                            d.child(div().flex_none().ml(px(8.)).px(px(6.)).py(px(1.)).rounded(px(4.)).bg(l.tag_bg).text_size(px(11.)).text_color(l.text2).child("Default"))
                        }),
                )
                .child(col)
                .children(row_menu)
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_menu(&k, cx)));
            group = group.child(el);
            if mine {
                group = group.child(self.account_wait_row(window, cx));
            }
        }
        // A new account appears at once as an ordinary row with its status,
        // the wait under it.
        let a = &self.acc;
        if !a.reauth && matches!(a.step, Step::Starting | Step::Link | Step::Saving) {
            group = group
                .child(
                    rows::row(a.rows.is_empty())
                        .child(rows::icon_cell(rows::line_icon("line-claude")))
                        .child(rows::label(a.name.clone()))
                        .child(rows::col().child(rows::value("Signing in\u{2026}"))),
                )
                .child(self.account_wait_row(window, cx));
        }
        if self.acc.step == Step::Name {
            group = group.child(self.account_name_row(window, cx));
        }
        let mut body = div().flex().flex_col().child(group);
        if let Some(e) = self.acc.error.clone().or(self.acc.flow_error.clone()) {
            body = body.child(rows::bad_note(e));
        } else if self.acc.step == Step::Link {
            body = body.child(rows::note("Safe to send: the link opens Claude, not kunai.", None));
        }
        let add = (self.acc.step == Step::Idle && (self.acc.loaded || !self.acc.rows.is_empty()))
            .then(|| rows::add_action("add-account", "Add", cx.listener(|this, _, window, cx| this.start_add_account(window, cx))));
        rows::section("Accounts", add, body).into_any_element()
    }

    /// Which account new sessions start on, and what happens at the limit.
    /// Neither means anything with one account, so then there is no group.
    fn render_behaviour(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let stats = self.sel_stats().cloned()?;
        let accounts: Vec<String> = self.acc.rows.iter().map(|r| r.name.clone()).collect();
        let several = accounts.len() > 1;
        let anywhere = stats.clis.len() > 1;
        if !several && !anywhere {
            return None;
        }
        let mut group = rows::group();
        let mut first = true;
        if several {
            let current = self.acc.rows.iter().find(|r| r.default).map(|r| r.name.clone()).unwrap_or_default();
            let entries = accounts.iter().map(|a| Item::new(a.clone(), a.clone())).collect();
            let busy = self.acc.default_busy;
            let pick = self.dropdown("default-account", current.clone(), entries, &current, !busy, cx, |this, v, cx| this.set_default_account(v, cx));
            group = group.child(rows::irow(first, "line-start").child(rows::label("New sessions start on")).child(rows::col().child(pick)));
            first = false;
        }
        if anywhere {
            let current = if stats.failover { "move" } else { "stay" };
            let entries = vec![Item::new("stay", "Stay on it"), Item::new("move", "Move to another")];
            let shown = if stats.failover { "Move to another" } else { "Stay on it" };
            let busy = self.acc.failover_busy;
            let pick = self.dropdown("failover", shown, entries, current, !busy, cx, |this, v, cx| this.set_failover(v == "move", cx));
            group = group.child(rows::irow(first, "line-gauge").child(rows::label("At the limit")).child(rows::col().child(pick)));
        }
        Some(rows::section("Behaviour", None, group).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_new_default_moves_to_the_front_and_nothing_else_moves() {
        let list = vec![json!({"name": "Claude", "bin": "claude"}), json!({"name": "work", "bin": "claude", "dir": "/w"}), json!({"name": "home", "bin": "claude"})];
        let out = with_default_first(list.clone(), "home");
        let names: Vec<&str> = out.iter().map(|p| p["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["home", "Claude", "work"]);
        // Fields this app does not know ride along untouched.
        assert_eq!(out[2]["dir"], "/w");
        // An unknown name changes nothing.
        assert_eq!(with_default_first(list.clone(), "nobody"), list);
    }
}
