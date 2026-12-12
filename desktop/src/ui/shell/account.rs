// The card that opens from the sidebar footer, and the one question it
// answers: where do new sessions run, and on which account.
//
// The machine comes first, named and marked, because it decides everything
// under it: an account is a login ON a machine, and two machines give one
// name ("Claude") to two different logins. Its accounts are listed under it,
// the one in use ticked. Each says only what is known: a quota figure once
// one was read, and "Signed out" only when that machine said exactly that.
// Loading, a failed read, a provider that publishes no quota: nothing at all,
// because a wrong word here sends somebody to sign in to an account that is
// fine. The other machines follow, one click to start new sessions there.

use super::overlay::{panel, sep};
use super::sidebar::ico;
use super::{Screen, Shell, toast};
use crate::api::reach::Reach;
use crate::api::wire::{Usage, UsageWindow};
use crate::theme;
use crate::ui::composer::AccountChoice;
use crate::ui::usage::quota::{pct_label, trouble_of, window_name};
use gpui::{ClickEvent, Context, Div, FontWeight, IntoElement, SharedString, div, prelude::*, px};

/// What a row may say about an account's quota.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Standing<'a> {
    /// A window was read: the shortest one (`long` when only the long one was).
    Used(&'a UsageWindow, bool),
    /// The machine said this login is signed out.
    SignedOut,
    /// Nothing worth saying: not read yet, the read failed, or there is no
    /// quota to read. Never shown as "Signed out".
    Quiet,
}

/// The standing of an account from what its machine answered, if it has.
pub(super) fn standing(u: Option<&Usage>) -> Standing<'_> {
    let Some(u) = u else { return Standing::Quiet };
    if let Some(w) = &u.session {
        return Standing::Used(w, false);
    }
    if let Some(w) = &u.weekly {
        return Standing::Used(w, true);
    }
    if trouble_of(u).status.eq_ignore_ascii_case("signed out") { Standing::SignedOut } else { Standing::Quiet }
}

/// "41% of 5h", "16% weekly": the figure a row shows for a read window.
fn figure(w: &UsageWindow, long: bool, now: i64) -> String {
    let name = window_name(w, long, now);
    match name.strip_suffix("-hour") {
        Some(h) => format!("{} of {h}h", pct_label(w.percent)),
        None => format!("{} {}", pct_label(w.percent), name.to_lowercase()),
    }
}

/// A small heading inside the card.
fn label(s: &'static str) -> Div {
    div().px(px(12.)).pt(px(10.)).pb(px(4.)).text_size(px(11.5)).font_weight(FontWeight::MEDIUM).text_color(theme::calm().text3).child(s)
}

/// A machine's reachability, as every list of machines in the frame draws
/// it: green only for one that answered, a neutral dot while it is being
/// asked, and an empty ring for one that did not answer.
pub(super) fn reach_dot(reach: Reach, size: f32) -> Div {
    let t = theme::calm();
    let d = div().size(px(size)).flex_none().rounded_full();
    match reach {
        Reach::Online => d.bg(t.ok),
        Reach::Unknown => d.bg(t.faint),
        Reach::Offline => d.border(px(1.2)).border_color(t.faint),
    }
}

/// The word a machine's row carries for a state that is not online.
pub(super) fn reach_note(reach: Reach) -> Option<&'static str> {
    match reach {
        Reach::Online => None,
        Reach::Unknown => Some("checking"),
        Reach::Offline => Some("offline"),
    }
}

/// One clickable row of the card.
fn row(id: SharedString) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .h(px(32.))
        .px(px(8.))
        .rounded(px(8.))
        .flex()
        .items_center()
        .gap(px(8.))
        .cursor_pointer()
        .hover(|s| s.bg(theme::calm().sunk))
}

/// A name that gives way first when the row is short of room.
fn name(s: impl Into<SharedString>, size: f32) -> Div {
    div().flex_1().min_w_0().text_size(px(size)).whitespace_nowrap().overflow_hidden().text_ellipsis().child(s.into())
}

/// An account move under way: which session, where to, and which pick (only
/// the newest clears it).
pub(super) struct Moving {
    id: String,
    name: String,
    seq: u64,
}

impl Shell {
    /// The account a session runs on, by the freshest source: its own socket's
    /// hello, then the session list, then the machine's default. The list is a
    /// poll, and one fetched before an account switch but read after it put the
    /// old name back on the button for a cycle, which looked like a switch that
    /// had not taken.
    pub(super) fn session_account(&self, id: &str) -> String {
        let heard = self.tab_session(id).map(|o| o.chat.cli.clone()).filter(|c| !c.is_empty());
        let listed = self.live.iter().find(|m| m.id == id).map(|m| m.cli.clone()).filter(|c| !c.is_empty());
        heard.or(listed).unwrap_or_else(|| self.default_account_on(&self.machine_of(id)))
    }

    /// Every account and provider on `machine`, for the composer's account
    /// menu: its mark, and what is known of its quota (read when the menu
    /// opens), so an account with no room, or a login that is dead, shows as
    /// such before it is picked. For a session that is the session's machine:
    /// moving a session only ever moves it between accounts on the machine it
    /// runs on.
    pub(super) fn account_choices(&self, machine: &str) -> Vec<AccountChoice> {
        self.stats_on(machine)
            .clis
            .iter()
            .map(|c| {
                // The shortest window is the one that stops a session first;
                // and only a state worth stopping for is named: "no quota
                // published" (an API key, a free tier) is no reason not to
                // pick it, and an unread one is not a reason either.
                let (used, status) = match standing(self.quota_on(machine, c)) {
                    Standing::Used(w, _) => (Some(w.percent), None),
                    Standing::SignedOut => (None, Some("Signed out".to_string())),
                    Standing::Quiet => (None, None),
                };
                AccountChoice { name: c.clone(), brand: self.brand_on(machine, c), used, status }
            })
            .collect()
    }

    /// What `machine` last said about `cli`'s quota, if it has been asked.
    pub(super) fn quota_on(&self, machine: &str, cli: &str) -> Option<&Usage> {
        self.quotas.get(&(machine.to_string(), cli.to_string()))
    }

    /// Each account's quota, read now (the server caches them a minute) from
    /// the session's machine, or the machine new sessions start on. The menus
    /// that show them are redrawn as each arrives.
    pub(super) fn refresh_quotas(&mut self, session: Option<String>, cx: &mut Context<Self>) {
        if self.fixture_rows.is_some() {
            return; // fixture mode has its own quotas and no server to ask
        }
        // The accounts of the machine that is asked, or every name it does not
        // have is a failed request and every one it has but the target lacks
        // is never read.
        let machine = session.as_deref().map(|id| self.machine_of(id)).unwrap_or_else(|| self.target.clone());
        for cli in self.stats_on(&machine).clis.clone() {
            let key = (machine.clone(), cli.clone());
            let done = move |this: &mut Self, res: anyhow::Result<Usage>, cx: &mut Context<Self>| {
                // A read that failed forgets the last answer rather than
                // keeping it: an old "Signed out" outliving a sign-in is the
                // exact thing this card must not say.
                match res {
                    Ok(u) => this.quotas.insert(key, u),
                    Err(_) => this.quotas.remove(&key),
                };
                this.push_conversation(cx);
                this.refresh_home_composer(cx);
                cx.notify();
            };
            match &session {
                Some(id) => self.call_for(&id.clone(), cx, move |c| c.usage_for(&cli), done),
                None => self.call(cx, move |c| c.usage_for(&cli), done),
            }
        }
    }

    /// Where session id is being moved, while it is.
    pub(super) fn moving_to(&self, id: &str) -> Option<String> {
        self.account_move.as_ref().filter(|m| m.id == id).map(|m| m.name.clone())
    }

    /// Moves the open session to another account or provider (the server
    /// copies the transcript and resumes it there), or, with no live session
    /// open, picks where new sessions start.
    ///
    /// While the move runs, the composer's account pill names where it is
    /// going: a move takes a second or more (a sign-in check, then the
    /// transcript copied across), and with the old name still showing it read
    /// as a pick that had not taken, which invited the second pick. A pick made
    /// while one is under way is fine (the server takes them in turn); only the
    /// newest one clears the pill when it answers.
    pub(super) fn choose_account(&mut self, name: String, cx: &mut Context<Self>) {
        let live_open = self.screen == Screen::Session
            && self.open.as_ref().is_some_and(|o| self.live.iter().any(|m| m.id == o.id));
        if !live_open {
            self.home.cli = name.clone();
            toast::info(cx, format!("New sessions start on {name}"), None);
            return cx.notify();
        }
        let Some(id) = self.open.as_ref().map(|o| o.id.clone()) else { return };
        // Picking the account it is on does nothing, unless a switch made
        // mid-turn is waiting: then it is how the switch is taken back.
        let waiting = self.tab_session(&id).is_some_and(|o| !o.chat.pending_cli.is_empty());
        let staying = self.session_account(&id).eq_ignore_ascii_case(&name);
        if self.moving_to(&id).is_none() && !waiting && staying {
            return;
        }
        self.move_seq += 1;
        let seq = self.move_seq;
        self.account_move = Some(Moving { id: id.clone(), name: name.clone(), seq });
        self.push_conversation(cx);
        self.call_for(&id.clone(), cx, { let n = name.clone(); move |c| c.set_account(&id, &n) }, move |this, res, cx| {
            if this.account_move.as_ref().is_some_and(|m| m.seq == seq) {
                this.account_move = None;
            }
            match res {
                Ok(meta) if !meta.pending_cli.is_empty() => {
                    // Mid-turn: the move waits for the turn (it would kill the
                    // work otherwise). Nothing respawned, so nothing to reattach;
                    // the composer line says where it is going.
                    toast::info(cx, format!("Moves to {name} once it finishes"), Some("The work it is doing now carries on first.".into()));
                }
                Ok(_) if staying => toast::info(cx, format!("Stays on {name}"), None),
                Ok(meta) => {
                    if let Some(m) = this.live.iter_mut().find(|m| m.id == meta.id) {
                        m.cli = name.clone();
                    }
                    this.reattach(cx);
                    toast::success(cx, format!("Now on {name}"), Some("The new account re-reads the conversation once.".into()));
                    this.kick();
                }
                Err(e) => {
                    let msg = format!("{e:#}");
                    let msg = if msg.contains("not found") || msg.contains("no such session") {
                        "This session has ended, so there is nothing to switch. Reopen it from Recent to carry on.".to_string()
                    } else {
                        msg
                    };
                    toast::error(cx, format!("Could not move to {name}"), Some(msg));
                }
            }
            this.push_conversation(cx);
        });
    }

    pub(super) fn render_account(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        let current = self.current_account();
        let in_session = self.screen == Screen::Session && self.open.is_some();
        // A session's card is about the machine the session runs on, which
        // is not always the one the window is pointed at.
        let scope = if in_session { self.menu_machine() } else { self.target.clone() };
        let now = crate::ui::settings::clock::now_secs();

        // The machine, marked as the one in use.
        let reach = self.machine_reach(&scope);
        let here = div()
            .px(px(12.))
            .h(px(28.))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(reach_dot(reach, 7.))
            .child(name(self.machine_label(&scope), 13.5).font_weight(FontWeight::SEMIBOLD))
            .children(reach_note(reach).map(|n| div().text_size(px(11.5)).text_color(t.text3).child(n)));
        let mut card = panel(300.)
            .p(px(0.))
            .child(label(if in_session { "This session runs on" } else { "New sessions start on" }))
            .child(here);

        // Its accounts, nested under it, the one in use ticked. Picking one
        // moves the open session, or picks where new sessions start.
        let mut list = div().pl(px(14.)).pr(px(4.)).pb(px(4.)).flex().flex_col();
        for (i, cli) in self.stats_on(&scope).clis.iter().enumerate() {
            let chosen = cli.eq_ignore_ascii_case(&current);
            let note: Option<(String, gpui::Rgba)> = match standing(self.quota_on(&scope, cli)) {
                Standing::Used(w, long) => Some((figure(w, long, now), t.text3)),
                Standing::SignedOut => Some(("Signed out".into(), t.ask)),
                Standing::Quiet => None,
            };
            let pick = cli.clone();
            list = list.child(
                row(SharedString::from(format!("acct-{i}")))
                    .child(crate::ui::brand::mark(self.brand_on(&scope, cli), 14.))
                    .child(name(cli.clone(), 13.).when(chosen, |d| d.font_weight(FontWeight::MEDIUM)))
                    .children(note.map(|(s, c)| div().flex_none().font_family(theme::MONO).text_size(px(11.)).text_color(c).child(s)))
                    // A fixed slot, so the figures line up whether or not
                    // their row is the ticked one.
                    .child(div().w(px(14.)).flex_none().when(chosen, |d| d.child(ico("check", 14., t.text))))
                    .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                        this.close_overlay(w, cx);
                        this.choose_account(pick.clone(), cx);
                    })),
            );
        }
        card = card.child(list);

        // The other machines: one click starts new sessions there. In a
        // session, the machine new sessions start on says so.
        let machines: Vec<(String, String)> =
            self.machine_entries().into_iter().filter(|(k, _, _)| *k != scope).map(|(k, l, _)| (k, l)).collect();
        if !machines.is_empty() {
            card = card.child(sep()).child(label("Other machines"));
            let mut list = div().px(px(4.)).pb(px(4.)).flex().flex_col();
            for (i, (key, label)) in machines.into_iter().enumerate() {
                let reach = self.machine_reach(&key);
                let hint: Option<&'static str> = reach_note(reach).or((key == self.target).then_some("new sessions"));
                list = list.child(
                    row(SharedString::from(format!("mach-{i}")))
                        .child(reach_dot(reach, 7.))
                        .child(name(label, 13.))
                        .children(hint.map(|h| div().flex_none().text_size(px(11.5)).text_color(t.text3).child(h)))
                        .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                            this.close_overlay(w, cx);
                            if this.fixture_rows.is_some() {
                                return toast::info(cx, "Not connected to a server", None);
                            }
                            if key == this.target {
                                return this.go_home(cx);
                            }
                            this.set_target(key.clone(), cx);
                        })),
                );
            }
            card = card.child(list);
        }

        // What you might go on to do, as two quiet actions side by side.
        let action = |id: &'static str, icon: &'static str, text: &'static str| {
            div()
                .id(id)
                .flex_1()
                .h(px(32.))
                .rounded(px(8.))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(6.))
                .text_size(px(12.5))
                .text_color(t.text2)
                .cursor_pointer()
                .hover(|s| s.bg(theme::calm().sunk).text_color(theme::calm().text))
                .child(ico(icon, 14., t.text3))
                .child(text)
        };
        card.child(sep()).child(
            div()
                .p(px(4.))
                .flex()
                .gap(px(4.))
                .child(action("acct-add-machine", "plus", "Add machine").on_click(cx.listener(|this, _: &ClickEvent, w, cx| {
                    this.close_overlay(w, cx);
                    this.open_add_machine(w, cx);
                })))
                .child(action("acct-settings", "gear-six", "Settings").on_click(cx.listener(|this, _: &ClickEvent, w, cx| {
                    this.close_overlay(w, cx);
                    this.open_settings(cx);
                }))),
        )
    }
}

impl Shell {
    /// Fixture mode's composer: the bar as a live session on `work` shows it,
    /// with accounts and providers in the account menu and what their quotas
    /// say, so the bar and every menu can be screenshot without a server.
    pub(super) fn fixture_composer(&mut self, cx: &mut Context<Self>) {
        use crate::ui::composer::Choices;
        self.stats.clis = vec!["Claude".into(), "work".into(), "Shobit".into(), "Codex".into(), "Grok".into()];
        for (p, m) in [("Codex", "gpt-5.5"), ("Grok", "grok-code-fast-1")] {
            self.stats.provider_models.insert(p.into(), m.into());
            self.provider_served.insert(p.into(), vec![m.into()]);
        }
        let window = |percent| Some(UsageWindow { percent, ..Default::default() });
        // Codex has no quota read (a provider that has not answered), and
        // Claude's read failed: neither may say anything, least of all
        // "Signed out". Grok really is signed out.
        let on = self.target.clone();
        let key = |cli: &str| (on.clone(), cli.to_string());
        for (cli, used) in [("work", 12.), ("Shobit", 93.)] {
            self.quotas.insert(key(cli), Usage { session: window(used), cli: cli.into(), ..Default::default() });
        }
        let failed = Usage { status: "Unreadable".into(), cli: "Claude".into(), ..Default::default() };
        self.quotas.insert(key("Claude"), failed);
        self.quotas.insert(key("Grok"), Usage { status: "Signed out".into(), cli: "Grok".into(), ..Default::default() });
        // KUNAI_FIXTURE_ACCOUNT puts the bar on another account ("Codex"),
        // so a provider's own model menu can be screenshot too.
        let account = std::env::var("KUNAI_FIXTURE_ACCOUNT").unwrap_or_else(|_| "work".into());
        let label = self.stats.provider_models.get(&account).cloned();
        let mut choices = Choices {
            groups: self.model_groups(&account, &self.target.clone(), cx),
            brand: self.brand_for(&account),
            model: "opus".into(),
            effort: "high".into(),
            mode: std::env::var("KUNAI_FIXTURE_MODE").unwrap_or_else(|_| "auto".into()),
            placeholder: "",
            new_session: false,
            provider: false,
            accounts: self.account_choices(&self.target.clone()),
            account,
            moving: std::env::var_os("KUNAI_FIXTURE_MOVING").is_some(),
        };
        if let Some(runs) = label.clone() {
            choices.model = runs;
            choices.provider = true;
        }
        self.composer.update(cx, |c, cx| {
            if let Some(label) = label {
                c.set_state(true, label, None, cx);
            }
            c.set_choices(choices, cx)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(percent: f64) -> Option<UsageWindow> {
        Some(UsageWindow { percent, ..Default::default() })
    }

    #[test]
    fn unknown_is_never_signed_out() {
        // Not asked yet, or the read failed (the entry is dropped).
        assert_eq!(standing(None), Standing::Quiet);
        // Answered, but with something other than a sign-out.
        for status in ["Unreadable", "Unavailable", "Timed out", "API key", "No quota published", "CLI missing"] {
            let u = Usage { status: status.into(), ..Default::default() };
            assert_eq!(standing(Some(&u)), Standing::Quiet, "{status}");
        }
        // An older server's raw sentence that is not a sign-out either.
        let u = Usage { unavailable: "no usage in CLI output".into(), ..Default::default() };
        assert_eq!(standing(Some(&u)), Standing::Quiet);
        // An empty answer.
        assert_eq!(standing(Some(&Usage::default())), Standing::Quiet);
    }

    #[test]
    fn signed_out_only_when_the_machine_says_so() {
        let u = Usage { status: "Signed out".into(), ..Default::default() };
        assert_eq!(standing(Some(&u)), Standing::SignedOut);
        let old = Usage { unavailable: "Codex login has expired -- sign in again".into(), ..Default::default() };
        assert_eq!(standing(Some(&old)), Standing::SignedOut);
    }

    #[test]
    fn a_read_window_wins_over_any_status() {
        let u = Usage { session: window(41.), status: "Signed out".into(), ..Default::default() };
        assert!(matches!(standing(Some(&u)), Standing::Used(w, false) if w.percent == 41.));
        let weekly = Usage { weekly: window(16.), ..Default::default() };
        assert!(matches!(standing(Some(&weekly)), Standing::Used(w, true) if w.percent == 16.));
    }

    #[test]
    fn figures_name_their_window() {
        let five = UsageWindow { percent: 41., window_secs: 5 * 3600, ..Default::default() };
        assert_eq!(figure(&five, false, 0), "41% of 5h");
        let week = UsageWindow { percent: 16., window_secs: 7 * 86400, ..Default::default() };
        assert_eq!(figure(&week, true, 0), "16% weekly");
    }
}
