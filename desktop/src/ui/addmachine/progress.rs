// The right half once the machine is reached: one checklist, top to bottom,
// on one strict grid (a 20px icon slot, a 12px gap, every icon on the
// heading's left edge). The current row is marked only by darker, medium
// text, with whatever it needs from the person at its right. Then Done.

use super::art::{Art, Line};
use super::model::{self, ClaudeCode, Facts, Key, Linger, Mark, Row, SignIn};
use super::parts::{self, CLAUDE, DONE_TEXT, FAINT, ICON_GAP, ICON_SLOT, INK, QUIET, RING};
use super::{AddMachine, Stage};
use crate::remote::ssh::Auth;
use crate::theme;
use crate::ui::conversation::spinner::Spinner;
use crate::ui::settings::widgets::ico;
use gpui::{AnyElement, App, ClickEvent, ClipboardItem, Context, Div, Focusable, FontWeight, SharedString, Window, div, prelude::*, px, rgb};

impl AddMachine {
    fn signed_in_words(&self) -> String {
        match self.target.as_ref().map(|t| &t.auth) {
            Some(Auth::Password(_)) => "Signed in with your password".into(),
            Some(Auth::Key { path, .. }) => {
                format!("Signed in with {}", path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "your key".into()))
            }
            _ => "Signed in with your key".into(),
        }
    }

    pub(super) fn checklist(&self, cx: &App) -> Vec<Row> {
        let host = self.host(cx);
        let signed = self.signed_in_words();
        let system = self.probe.as_ref().map(|p| p.system_words()).unwrap_or_default();
        let unsupported = self.unsupported();
        let link = self.link();
        let name = self.text(&self.account_name, cx);
        model::rows(&Facts {
            host: &host,
            signed_in: &signed,
            system: &system,
            unsupported: unsupported.as_deref(),
            claude: &self.claude,
            kunai: &self.kunai,
            run: self.run.as_ref(),
            link: link.as_deref(),
            account: &self.account,
            account_name: if name.is_empty() { "Claude" } else { &name },
            register: &self.register,
        })
    }

    /// The picture on the left, for where things are.
    pub(super) fn art(&self, cx: &App) -> Art {
        let host = self.host(cx);
        let (line, caption) = match &self.stage {
            Stage::Where if self.options_open => (Line::Quiet, "Most machines need none of this: your keys are tried first."),
            Stage::Where if self.error.is_some() => (Line::Quiet, "Nothing you enter here is saved."),
            Stage::Where => (Line::Dashed, "One kunai on every machine you own, all in one window."),
            Stage::Connecting => (Line::Working, "Your keys are tried first."),
            Stage::NoKey | Stage::HostKey { .. } | Stage::HostChanged { .. } => (Line::Quiet, "Nothing you enter here is saved."),
            Stage::Work => match (&self.claude, &self.account) {
                (ClaudeCode::Missing | ClaudeCode::Installing | ClaudeCode::Failed { .. } | ClaudeCode::Skipped, _) => {
                    (Line::Working, "Each machine runs its own Claude Code.")
                }
                (_, SignIn::Ready | SignIn::Starting | SignIn::Waiting | SignIn::Finishing | SignIn::Failed(_)) => (Line::Working, "One sign-in per machine."),
                _ => (Line::Working, "The line fills as it goes."),
            },
            Stage::Done => (Line::Linked, "Linked. They talk directly; nothing goes through a server."),
        };
        let plain_where = self.stage == Stage::Where && !self.options_open && self.error.is_none();
        Art {
            line,
            reached: matches!(self.stage, Stage::Work | Stage::Done),
            done: self.stage == Stage::Done,
            there: if plain_where || host.is_empty() { "\u{a0}".into() } else { host },
            caption,
        }
    }

    /// A row's mark, placed so what is DRAWN starts on the heading's left
    /// edge: a phosphor glyph carries ~1.7px of air inside its 18px box, so
    /// it is pulled left by that much (1.5px lands it on the pixel); the ring and the spinner are drawn
    /// edge to edge and sit on the slot's start as they are.
    fn icon(&self, r: &Row) -> AnyElement {
        let t = theme::calm();
        let glyph = |name: &str, color| div().ml(px(-1.5)).child(ico(name, 18., color)).into_any_element();
        match (r.mark, r.key) {
            (Mark::Done, _) => glyph("check-circle-fill", t.ok),
            (Mark::Failed, _) => glyph("warning-circle", t.del),
            (Mark::Doing, _) => Spinner::new(SharedString::from(format!("am-spin-{:?}", r.key)), rgb(RING), t.accent).sized(16.).into_any_element(),
            // Claude's mark is drawn to the edge of its box.
            (Mark::Ask, Key::Claude | Key::Account) => ico("brand-claude", 18., rgb(CLAUDE)).into_any_element(),
            (Mark::Ask, _) => glyph("info", t.accent),
            (Mark::Waiting, _) => div().size(px(16.)).rounded_full().border(px(1.5)).border_color(rgb(RING)).into_any_element(),
        }
    }

    /// What the current row asks for, at its right.
    fn actions(&self, r: &Row, cx: &mut Context<Self>) -> Div {
        let mut a = div().flex_none().flex().items_center().gap(px(14.));
        let l = |f: fn(&mut AddMachine, &mut Context<AddMachine>)| cx.listener(move |this, _: &ClickEvent, _, cx| f(this, cx));
        match (r.key, r.mark) {
            (Key::Claude, Mark::Ask) => {
                a = a.child(parts::soft("am-skip", "Skip", l(AddMachine::skip_claude))).child(parts::pill("am-claude", "Install", l(AddMachine::install_claude)));
            }
            (Key::Claude, Mark::Failed) => {
                let label = if self.claude == ClaudeCode::Skipped { "Install" } else { "Try again" };
                a = a.child(parts::pill("am-claude", label, l(AddMachine::install_claude)));
            }
            (Key::Kunai, Mark::Ask) => {
                a = a.child(parts::soft("am-reinstall", "Reinstall", l(AddMachine::install_kunai))).child(parts::pill("am-keep", "Use it", l(AddMachine::keep_kunai)));
            }
            (Key::Kunai, Mark::Failed) if self.run.as_ref().is_some_and(|r| r.failed.is_some()) => {
                a = a.child(parts::pill("am-kunai", "Try again", l(AddMachine::install_kunai)));
            }
            (Key::Kunai, Mark::Failed) => {
                a = a.child(parts::pill("am-recheck", if self.rechecking { "Checking\u{2026}" } else { "Check again" }, l(AddMachine::recheck)));
            }
            (Key::Kunai, Mark::Doing) => {
                if let Some(url) = self.run.as_ref().filter(|r| r.phone.is_none()).and_then(|r| r.sign_in.clone()) {
                    a = a.child(parts::link("am-tailnet", "Open", 13., move |_, _, cx| cx.open_url(&url)));
                } else if let Some(p) = r.pct {
                    a = a.child(div().font_family(theme::MONO).text_size(px(12.5)).text_color(rgb(QUIET)).child(format!("{p}%")));
                }
            }
            (Key::Account, Mark::Ask) => a = a.child(parts::pill("am-signin", "Sign in", l(AddMachine::start_sign_in))),
            (Key::Account, Mark::Doing) if matches!(self.account, SignIn::Waiting | SignIn::Finishing) => {
                a = a.child(parts::link("am-open-again", "Open again", 13., l(AddMachine::open_again)));
            }
            (Key::Account, Mark::Failed) => {
                a = a.child(parts::pill(
                    "am-signin-retry",
                    "Try again",
                    cx.listener(|this, _: &ClickEvent, _, cx| {
                        // Reaching the machine failed: ask it again. The
                        // sign-in itself failed: start it again.
                        if this.peer_accounts.is_empty() {
                            this.account = SignIn::Unknown;
                            this.proceed(cx);
                        } else {
                            this.start_sign_in(cx);
                        }
                    }),
                ));
            }
            (Key::Link, Mark::Failed) => a = a.child(parts::pill("am-link", "Try again", l(AddMachine::register))),
            _ => {}
        }
        a
    }

    /// The quieter line under the current row; the sign-in's carries a name
    /// that can be changed and a code that can be pasted.
    fn detail(&self, r: &Row, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let small = || div().mt(px(3.)).flex().flex_wrap().items_baseline().text_size(px(12.5)).line_height(px(17.)).font_weight(FontWeight::NORMAL).text_color(rgb(QUIET));
        let name = || {
            let n = self.text(&self.account_name, cx);
            div().font_family(theme::MONO).text_size(px(12.)).text_color(rgb(INK)).child(if n.is_empty() { "Claude".to_string() } else { n })
        };
        if r.key == Key::Account {
            match self.account {
                SignIn::Ready if self.editing_name => {
                    let focused = self.account_name.focus_handle(cx).is_focused(window);
                    return Some(
                        small().gap(px(8.)).items_center().child("Signs in as").child(
                            div()
                                .w(px(160.))
                                .h(px(28.))
                                .px(px(10.))
                                .rounded(px(8.))
                                .bg(rgb(0xffffff))
                                .flex()
                                .items_center()
                                .text_color(rgb(INK))
                                .shadow(if focused { parts::focus_ring() } else { parts::hairline(parts::EDGE) })
                                .child(self.account_name.clone()),
                        ),
                    );
                }
                SignIn::Ready => {
                    return Some(small().child("Signs in as\u{a0}").child(name()).child(".\u{a0}").child(parts::link(
                        "am-rename",
                        "Change",
                        12.5,
                        cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.editing_name = true;
                            this.account_name.update(cx, |i, cx| i.focus(window, cx));
                            cx.notify();
                        }),
                    )));
                }
                SignIn::Waiting | SignIn::Finishing => {
                    let d = small().child("Signs in as\u{a0}").child(name()).child(". Got a code?\u{a0}").child(parts::link(
                        "am-paste",
                        "Paste it",
                        12.5,
                        cx.listener(|this, _: &ClickEvent, window, cx| this.reveal_code(window, cx)),
                    ));
                    return Some(d);
                }
                _ => {}
            }
        }
        r.detail.clone().map(|detail| small().child(detail))
    }

    /// What hangs under the current row, outside its grid so the row keeps
    /// its shape: the pasted-code field, or a failed command's last lines.
    fn extra(&self, r: &Row, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let t = theme::calm();
        let indent = || div().pl(px(ICON_SLOT + ICON_GAP)).pb(px(10.));
        if r.key == Key::Account && self.show_code && matches!(self.account, SignIn::Waiting | SignIn::Finishing) {
            let focused = self.code.focus_handle(cx).is_focused(window);
            let busy = self.account == SignIn::Finishing;
            let mut d = indent().child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex_1()
                            .h(px(32.))
                            .px(px(10.))
                            .rounded(px(8.))
                            .bg(rgb(0xffffff))
                            .flex()
                            .items_center()
                            .text_size(px(13.))
                            .text_color(rgb(INK))
                            .shadow(if focused { parts::focus_ring() } else { parts::hairline(parts::EDGE) })
                            .child(self.code.clone()),
                    )
                    .child(parts::pill("am-code", if busy { "Sending\u{2026}" } else { "Send" }, cx.listener(|this, _: &ClickEvent, _, cx| this.submit_code(cx)))),
            );
            if let Some(e) = &self.code_error {
                d = d.child(div().mt(px(6.)).text_size(px(12.5)).text_color(t.del).child(e.clone()));
            }
            return Some(d);
        }
        if r.tail.is_empty() {
            return None;
        }
        Some(
            indent().child(
                div()
                    .px(px(10.))
                    .py(px(8.))
                    .rounded(px(8.))
                    .bg(rgb(parts::WELL))
                    .font_family(theme::MONO)
                    .text_size(px(11.5))
                    .line_height(px(16.))
                    .text_color(t.text2)
                    .children(r.tail.iter().map(|l| div().child(l.clone()))),
            ),
        )
    }

    fn row(&self, r: &Row, now: bool, window: &Window, cx: &mut Context<Self>) -> Div {
        let color = match (now, r.mark) {
            (true, _) => INK,
            (_, Mark::Done) => DONE_TEXT,
            _ => FAINT,
        };
        div()
            .flex()
            .items_center()
            .gap(px(ICON_GAP))
            .min_h(px(if now { 58. } else { 40. }))
            .text_size(px(14.5))
            .text_color(rgb(color))
            .when(now, |d| d.font_weight(FontWeight::MEDIUM))
            .child(div().w(px(ICON_SLOT)).h(px(20.)).flex_none().flex().items_center().child(self.icon(r)))
            .child(div().flex_1().min_w_0().py(px(if now { 8. } else { 0. })).child(r.title.clone()).when(now, |d| d.children(self.detail(r, window, cx))))
            .when(now, |d| d.child(self.actions(r, cx)))
    }

    fn linger_row(&self, cx: &mut Context<Self>) -> Option<Div> {
        let host = self.host(cx);
        let user = self.target.as_ref().map(|t| t.user.clone()).unwrap_or_default();
        let has_pw = self.target.as_ref().is_some_and(|t| t.password().is_some());
        let row = |mark: Mark, title: String, detail: Option<String>| Row { key: Key::Link, mark, title, detail, tail: vec![], pct: None };
        let (r, now) = match &self.linger {
            Linger::Unneeded => return None,
            Linger::On => (row(Mark::Done, "Keeps running after you log out".into(), None), false),
            Linger::Working => (row(Mark::Doing, "Turning on lingering".into(), None), true),
            Linger::Failed(e) => (row(Mark::Failed, format!("It stops when you log out of {host}"), Some(e.clone())), true),
            Linger::Off if has_pw => (row(Mark::Ask, format!("It stops when you log out of {host}"), Some("Lingering keeps it running. Turning it on needs sudo.".into())), true),
            Linger::Off => (row(Mark::Ask, format!("It stops when you log out of {host}"), Some(format!("Run `sudo loginctl enable-linger {user}` there to keep it running."))), true),
        };
        let mut d = div()
            .flex()
            .items_center()
            .gap(px(ICON_GAP))
            .min_h(px(if now { 58. } else { 40. }))
            .text_size(px(14.5))
            .text_color(rgb(if now { INK } else { DONE_TEXT }))
            .when(now, |d| d.font_weight(FontWeight::MEDIUM))
            .child(div().w(px(ICON_SLOT)).h(px(20.)).flex_none().flex().items_center().child(match r.mark {
                Mark::Ask => div().ml(px(-1.5)).child(ico("warning-circle", 18., theme::calm().ask)).into_any_element(),
                _ => self.icon(&r),
            }))
            .child(div().flex_1().min_w_0().py(px(if now { 8. } else { 0. })).child(r.title.clone()).when_some(r.detail.clone(), |d, x| {
                d.child(div().mt(px(3.)).text_size(px(12.5)).font_weight(FontWeight::NORMAL).text_color(rgb(QUIET)).child(x))
            }));
        if matches!(self.linger, Linger::Off | Linger::Failed(_)) {
            d = d.child(if has_pw {
                parts::pill("am-linger", "Turn on", cx.listener(|this, _: &ClickEvent, _, cx| this.enable_linger(cx)))
            } else {
                let cmd = crate::remote::plan::linger_hint(&user);
                parts::pill("am-linger-copy", "Copy", move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(cmd.clone()));
                    crate::ui::shell::toast::info(cx, "Copied", None);
                })
            });
        }
        Some(d)
    }

    fn work_heading(&self, cx: &App) -> (String, String) {
        let host = self.host(cx);
        let name = self.text(&self.account_name, cx);
        if self.stage == Stage::Done {
            let lede = match (&self.claude, &self.account) {
                (ClaudeCode::Installed(_), SignIn::Done) => format!("kunai and Claude Code are installed, and {host} is signed in as {name}. It is in your sidebar."),
                (_, SignIn::Done) => format!("kunai is installed and signed in to Claude as {name}. It is in your sidebar."),
                _ => "It is in your sidebar. Sessions can start on it from anywhere you use kunai.".into(),
            };
            return (format!("{host} is in"), lede);
        }
        let stopped = self.checklist(cx).iter().any(|r| r.mark == Mark::Failed);
        match (&self.claude, &self.account) {
            (_, SignIn::Ready) => ("Sign in to Claude".into(), format!("{host} has Claude Code but no account signed in to it yet.")),
            (_, SignIn::Starting | SignIn::Waiting | SignIn::Finishing) => ("Sign in to Claude".into(), "Approve it in the browser that just opened.".into()),
            (_, SignIn::Failed(_)) => ("Sign in to Claude".into(), "It did not finish. Try again, or sign in later.".into()),
            (ClaudeCode::Missing, _) => {
                let p = self.probe.clone().unwrap_or_default();
                (format!("Installing on {host}"), format!("{}. One thing is missing.", model::system_phrase(&p.os, &p.arch)))
            }
            _ if stopped => (format!("Installing on {host}"), "It stopped. What happened is below.".into()),
            _ => (format!("Installing on {host}"), "You can close this; it carries on.".into()),
        }
    }

    pub(super) fn render_work(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let done = self.stage == Stage::Done;
        let mut rows = self.checklist(cx);
        if done {
            rows.retain(|r| r.key != Key::System);
        }
        let now = if done { None } else { model::current(&rows) };
        let mut list = div().mt(px(24.)).flex().flex_col().gap(px(2.));
        for (i, r) in rows.iter().enumerate() {
            list = list.child(self.row(r, Some(i) == now, window, cx));
            if Some(i) == now {
                list = list.children(self.extra(r, window, cx));
            }
        }
        if done {
            list = list.children(self.linger_row(cx));
        }
        let (title, lede) = self.work_heading(cx);
        let host = self.host(cx);
        let mut bot = div().mt_auto().pt(px(26.)).flex().items_center().justify_end().gap(px(20.));
        if done {
            let start = self.hooks.start_session.clone();
            let info = self.added.clone();
            bot = bot
                .child(parts::ghost("am-another", "Add another", cx.listener(|this, _: &ClickEvent, window, cx| this.add_another(window, cx))))
                .child(parts::cta("am-start", format!("Start a session on {host}"), info.is_some(), move |_, window, cx| {
                    if let Some(info) = &info {
                        super::close(cx);
                        start(info, window, cx);
                    }
                }));
        } else if matches!(self.account, SignIn::Ready | SignIn::Starting | SignIn::Waiting | SignIn::Finishing | SignIn::Failed(_)) {
            bot = bot.child(parts::ghost("am-later", "Sign in later", cx.listener(|this, _: &ClickEvent, _, cx| this.sign_in_later(cx))));
        } else if !rows.iter().any(|r| r.mark == Mark::Failed) {
            // Out of sight, it carries on (or waits on its question) and
            // comes back when it needs an answer or is done.
            bot = bot.child(parts::ghost("am-hide", "Hide", cx.listener(|this, _: &ClickEvent, _, cx| this.hide(cx))));
        } else {
            bot = bot.child(parts::ghost("am-close", "Close", cx.listener(|this, _: &ClickEvent, _, cx| this.dismiss(cx))));
        }
        div().flex_1().flex().flex_col().child(parts::heading(title, lede)).child(list).child(bot)
    }
}
