// The card that opens from the sidebar footer: where you are, and where else
// you could be.
//
// The top says it plainly: this machine, this account, and how much of the
// account's quota is gone, drawn as two thin bars (the 5-hour window and the
// week) because a bar is read at a glance where "41% of 5h · 12% weekly" has
// to be read. Below, the other accounts (each with its own small bar) and the
// other machines, then the two things you might go on to do.
//
// A quota that cannot be read says so in two words: the state the server
// classified it as ("Signed out"), never its raw reason.

use super::overlay::{panel, sep};
use super::sidebar::ico;
use super::{Screen, Shell, toast};
use crate::api::wire::Usage;
use crate::theme;
use crate::ui::composer::AccountChoice;
use crate::ui::usage::quota::{pct_label, trouble_of, window_name};
use gpui::{ClickEvent, Context, Div, FontWeight, IntoElement, Rgba, SharedString, div, prelude::*, px, rgb};

/// A thin bar for a used percentage; it warms as the window fills.
fn bar(percent: f64, width: f32) -> Div {
    let t = theme::calm();
    let p = (percent / 100.).clamp(0., 1.) as f32;
    let fill: Rgba = if p >= 0.9 { t.ask } else if p >= 0.75 { rgb(0xc98a4a) } else { t.text2 };
    div().w(px(width)).h(px(4.)).rounded(px(2.)).bg(t.line).child(div().h_full().w(px(width * p)).rounded(px(2.)).bg(fill))
}

/// One quota window as a label, a bar and a number: "5-hour ▬▬── 41%".
fn window_line(label: String, percent: f64) -> Div {
    let t = theme::calm();
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(div().w(px(64.)).flex_none().whitespace_nowrap().text_size(px(11.5)).text_color(t.text3).child(label))
        .child(bar(percent, 140.))
        .child(div().font_family(theme::MONO).text_size(px(11.5)).text_color(t.text2).child(pct_label(percent)))
}

/// A small heading inside the card.
fn label(s: &'static str) -> Div {
    div().px(px(12.)).pt(px(10.)).pb(px(4.)).text_size(px(11.5)).font_weight(FontWeight::MEDIUM).text_color(theme::calm().text3).child(s)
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
                let quota = self.quotas.get(c);
                let has_windows = quota.is_some_and(|u| u.session.is_some() || u.weekly.is_some());
                AccountChoice {
                    name: c.clone(),
                    brand: self.brand_on(machine, c),
                    // The shortest window is the one that stops a session first.
                    used: quota.and_then(|u| u.session.as_ref().or(u.weekly.as_ref())).map(|w| w.percent),
                    // Only a state worth stopping for: "no quota published"
                    // (an API key, a free tier) is no reason not to pick it.
                    status: quota
                        .filter(|_| !has_windows)
                        .map(|u| trouble_of(u).status)
                        .filter(|s| s.eq_ignore_ascii_case("signed out")),
                }
            })
            .collect()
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
            let name = cli.clone();
            let done = move |this: &mut Self, res: anyhow::Result<Usage>, cx: &mut Context<Self>| {
                if let Ok(u) = res {
                    this.quotas.insert(name, u);
                    this.push_conversation(cx);
                    this.refresh_home_composer(cx);
                    cx.notify();
                }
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
        // A session's panel is about the machine the session runs on, which
        // is not always the one the window is pointed at.
        let scope = if in_session { self.menu_machine() } else { self.target.clone() };
        let stats = self.stats_on(&scope);
        let machine = self.machine_label(&scope);
        let offline = self.machine_offline(&scope);

        // Where you are: the machine, the account, and its quota.
        let quota = self.quotas.get(&current);
        let model = stats.provider_models.get(&current).cloned();
        let mut here = div()
            .px(px(12.))
            .pt(px(12.))
            .pb(px(12.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().size(px(7.)).rounded_full().bg(if offline { t.line_strong } else { t.ok }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(machine),
                    )
                    .when(offline, |d| d.child(div().text_size(px(11.5)).text_color(t.text3).child("offline"))),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(crate::ui::brand::mark(self.brand_on(&scope, &current), 15.))
                    .child(div().text_size(px(13.5)).child(current.clone()))
                    .children(model.map(|m| div().font_family(theme::MONO).text_size(px(11.5)).text_color(t.text3).child(m))),
            );
        here = match quota {
            Some(Usage { session, weekly, .. }) if session.is_some() || weekly.is_some() => {
                // Named by length, as the Usage card names them: a ChatGPT
                // plan's one ~30-day window arrives as `weekly` and is not a week.
                let now = crate::ui::settings::clock::now_secs();
                let mut lines = div().flex().flex_col().gap(px(6.));
                if let Some(w) = session {
                    lines = lines.child(window_line(window_name(w, false, now), w.percent));
                }
                if let Some(w) = weekly {
                    lines = lines.child(window_line(window_name(w, true, now), w.percent));
                }
                here.child(lines)
            }
            Some(u) => here.child(div().text_size(px(12.)).text_color(t.text3).child(trouble_of(u).status)),
            None => here.child(div().text_size(px(12.)).text_color(t.text3).child("Reading quota\u{2026}")),
        };

        let mut card = panel(320.).p(px(0.)).child(here);

        // The other accounts, each with how full its 5-hour window is.
        let others: Vec<String> = stats.clis.iter().filter(|c| **c != current).cloned().collect();
        if !others.is_empty() {
            card = card.child(sep()).child(label(if in_session { "Move this session to" } else { "New sessions on" }));
            let mut list = div().px(px(4.)).pb(px(4.)).flex().flex_col();
            for (i, cli) in others.into_iter().enumerate() {
                let right: gpui::AnyElement = match (stats.provider_models.get(&cli), self.quotas.get(&cli).and_then(|u| u.session.as_ref())) {
                    (_, Some(w)) => div().flex().items_center().gap(px(6.)).child(bar(w.percent, 44.)).into_any_element(),
                    (Some(m), None) => div().font_family(theme::MONO).text_size(px(11.)).text_color(t.text3).child(m.clone()).into_any_element(),
                    (None, None) => div().into_any_element(),
                };
                let name = cli.clone();
                list = list.child(
                    div()
                        .id(SharedString::from(format!("acct-{i}")))
                        .h(px(32.))
                        .px(px(8.))
                        .rounded(px(8.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .cursor_pointer()
                        .hover(|s| s.bg(theme::calm().sunk))
                        .child(crate::ui::brand::mark(self.brand_on(&scope, &cli), 14.))
                        .child(div().flex_1().min_w_0().text_size(px(13.)).whitespace_nowrap().overflow_hidden().text_ellipsis().child(cli))
                        .child(right)
                        .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                            this.close_overlay(w, cx);
                            this.choose_account(name.clone(), cx);
                        })),
                );
            }
            card = card.child(list);
        }

        // The other machines.
        let machines: Vec<(String, String, String)> = self.machine_entries().into_iter().filter(|(k, _, _)| *k != self.target).collect();
        if !machines.is_empty() {
            card = card.child(sep()).child(label("Other machines"));
            let mut list = div().px(px(4.)).pb(px(4.)).flex().flex_col();
            for (i, (key, name, _)) in machines.into_iter().enumerate() {
                let off = self.machine_offline(&key);
                list = list.child(
                    div()
                        .id(SharedString::from(format!("mach-{i}")))
                        .h(px(32.))
                        .px(px(8.))
                        .rounded(px(8.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .cursor_pointer()
                        .hover(|s| s.bg(theme::calm().sunk))
                        .child(div().size(px(7.)).rounded_full().bg(if off { t.line_strong } else { t.ok }))
                        .child(div().flex_1().min_w_0().text_size(px(13.)).whitespace_nowrap().overflow_hidden().text_ellipsis().child(name))
                        .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                            this.close_overlay(w, cx);
                            if this.fixture_rows.is_some() {
                                return toast::info(cx, "Not connected to a server", None);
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
        use crate::api::wire::UsageWindow;
        use crate::ui::composer::Choices;
        self.stats.clis = vec!["Claude".into(), "work".into(), "Shobit".into(), "Codex".into(), "Grok".into()];
        for (p, m) in [("Codex", "gpt-5.5"), ("Grok", "grok-code-fast-1")] {
            self.stats.provider_models.insert(p.into(), m.into());
            self.provider_served.insert(p.into(), vec![m.into()]);
        }
        let window = |percent| Some(UsageWindow { percent, ..Default::default() });
        for (cli, used) in [("Claude", 41.), ("work", 12.), ("Shobit", 93.), ("Codex", 64.)] {
            self.quotas.insert(cli.into(), Usage { session: window(used), cli: cli.into(), ..Default::default() });
        }
        self.quotas.insert("Grok".into(), Usage { status: "Signed out".into(), cli: "Grok".into(), ..Default::default() });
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
