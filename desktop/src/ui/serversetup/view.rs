// The server setup sheet, drawn: small and quiet, in the app's Calm look.
// A title, a sentence, at most a few rows, and the buttons. Clay is spent on
// the one primary button and nowhere else.

use super::{ServerSetup, View, close};
use crate::local::handover::Phase;
use crate::local::legacy::Legacy;
use crate::theme;
use crate::ui::conversation::spinner::Spinner;
use crate::ui::settings::widgets::{Weight, bad_text, button, card, ico};
use gpui::{AnyElement, ClickEvent, ClipboardItem, Context, Div, FontWeight, IntoElement, SharedString, div, prelude::*, px};
use std::path::Path;

/// Claude Code's own install guide, and the one line it boils down to.
const CLAUDE_GUIDE: &str = "https://docs.claude.com/en/docs/claude-code/setup";
const CLAUDE_LINE: &str = "curl -fsSL https://claude.ai/install.sh | bash";

fn para(s: impl Into<SharedString>) -> Div {
    div().text_size(px(13.)).line_height(px(19.)).text_color(theme::calm().text2).child(s.into())
}

fn small(s: impl Into<SharedString>) -> Div {
    div().text_size(px(12.)).line_height(px(17.)).text_color(theme::calm().text3).child(s.into())
}

/// One fact in the offer: an icon, what it is, and the value in mono.
fn fact(icon: &str, name: &str, value: String, first: bool) -> Div {
    let t = theme::calm();
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .px(px(14.))
        .py(px(10.))
        .when(!first, |d| d.border_t_1().border_color(t.line))
        .child(ico(icon, 16., t.text2))
        .child(div().w(px(104.)).flex_none().text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(t.text).child(name.to_string()))
        .child(div().flex_1().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().font_family(theme::MONO).text_size(px(12.)).text_color(t.text2).child(value))
}

/// A phase of the handover: waiting, under way, or done.
fn phase_row(p: Phase, at: Phase, first: bool) -> Div {
    let t = theme::calm();
    let mark: AnyElement = if p < at {
        ico("check-circle-fill", 16., t.ok).into_any_element()
    } else if p == at {
        Spinner::new(SharedString::from(format!("phase-{p:?}")), t.line, t.text2).into_any_element()
    } else {
        ico("circle", 16., t.line_strong).into_any_element()
    };
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .px(px(14.))
        .py(px(10.))
        .when(!first, |d| d.border_t_1().border_color(t.line))
        .child(div().size(px(17.)).flex_none().flex().items_center().justify_center().child(mark))
        .child(div().text_size(px(13.)).text_color(if p <= at { t.text } else { t.text3 }).child(p.label()))
}

/// A command in a sunken box with a copy button.
fn command(id: &str, text: String) -> Div {
    let t = theme::calm();
    let copy = text.clone();
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(12.))
        .py(px(8.))
        .rounded(px(9.))
        .bg(t.sunk)
        .child(div().flex_1().min_w_0().font_family(theme::MONO).text_size(px(12.)).line_height(px(17.)).text_color(t.text).child(text))
        .child(
            div()
                .id(SharedString::from(format!("copy-{id}")))
                .flex_none()
                .size(px(26.))
                .rounded(px(7.))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|s| s.bg(theme::calm().line))
                .child(ico("copy", 15., t.text2))
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                    crate::ui::shell::toast::info(cx, "Copied", None);
                }),
        )
}

impl ServerSetup {
    fn tilde(&self, p: &str) -> String {
        self.paths.tilde(Path::new(p))
    }

    fn offer_body(&self, old: &Legacy) -> Div {
        let t = theme::calm();
        let data = self.paths.tilde(&old.data_dir(&self.paths));
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(para("kunai on this Mac was set up by install.sh. The app can run it from now on, with the same settings and data."))
            .child(
                card()
                    .child(fact("gear-six", "Same settings", old.addr(), true))
                    .child(fact("folder-simple", "Same data", data, false))
                    .child(fact("archive", "Old copy kept", self.paths.tilde(&self.paths.old_dir()), false)),
            );
        if let Some(n) = self.working.filter(|n| *n > 0) {
            let who = if n == 1 { "1 session is".to_string() } else { format!("{n} sessions are") };
            body = body.child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .child(div().pt(px(1.)).child(ico("warning-circle", 16., t.ask)))
                    .child(para(format!("{who} working. Switching stops them; they reopen from Recent."))),
            );
        }
        body
    }

    fn body(&self) -> (&'static str, Div) {
        let t = theme::calm();
        match &self.view {
            View::Offer(old) => ("Run kunai from the app", self.offer_body(old)),
            View::Waiting(_) => {
                let n = self.working.unwrap_or(0);
                let what = match n {
                    0 => "Switching now".to_string(),
                    1 => "Waiting for 1 session to finish".to_string(),
                    n => format!("Waiting for {n} sessions to finish"),
                };
                (
                    "Run kunai from the app",
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(10.))
                                .child(Spinner::new("wait-spin", t.line, t.text2))
                                .child(div().text_size(px(13.5)).font_weight(FontWeight::MEDIUM).child(what)),
                        )
                        .child(small("It switches by itself. Keep working; this can stay open.")),
                )
            }
            View::Running { at, phases } => {
                let mut c = card();
                for (i, p) in phases.iter().enumerate() {
                    c = c.child(phase_row(*p, *at, i == 0));
                }
                ("Moving kunai into the app", div().child(c))
            }
            View::Done => (
                "kunai now runs from the app",
                div().flex().flex_col().gap(px(6.)).child(para(format!(
                    "Same settings, same data. The old copy is in {}.",
                    self.paths.tilde(&self.paths.old_dir())
                ))),
            ),
            View::Failed { fresh, failure } => {
                let mut b = div().flex().flex_col().gap(px(10.)).child(bad_text(failure.why.clone()));
                if failure.undo_failed.is_empty() {
                    b = b.child(para(if *fresh {
                        "Nothing was changed. The app tries again next time it opens."
                    } else {
                        "The old server is back and running as before. Nothing was lost."
                    }));
                } else {
                    b = b.child(para("Some of it could not be put back:"));
                    for e in &failure.undo_failed {
                        b = b.child(small(e.clone()));
                    }
                    if !fresh {
                        let plist = self.tilde(&self.paths.old_plist().display().to_string());
                        b = b
                            .child(para("To start the old server again by hand:"))
                            .child(command("restore", format!("launchctl bootstrap {} {plist}", self.paths.domain())));
                    }
                }
                (if *fresh { "kunai's server did not start" } else { "Kept the old server" }, b)
            }
            View::ClaudeMissing => (
                "Install Claude Code",
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(para("kunai runs Claude Code, and this Mac does not have it yet. Install it in Terminal, then start a session."))
                    .child(command("claude", CLAUDE_LINE.into())),
            ),
            View::MoveToApplications => (
                "Move kunai to Applications",
                div().child(para("It is running from the disk image. Drag it to Applications and open it from there, and it sets up its server.")),
            ),
            View::NeedsApproval => (
                "Turn kunai on in Login Items",
                div().child(para("Its server is switched off in System Settings, so nothing runs until it is allowed in the background.")),
            ),
        }
    }

    fn buttons(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let me = cx.entity().downgrade();
        let act = move |f: fn(&mut ServerSetup, &mut Context<ServerSetup>)| {
            let me = me.clone();
            move |_: &ClickEvent, _: &mut gpui::Window, cx: &mut gpui::App| {
                let _ = me.update(cx, |this, cx| f(this, cx));
            }
        };
        let closer = |_: &ClickEvent, _: &mut gpui::Window, cx: &mut gpui::App| close(cx);
        let b = |el: gpui::Stateful<Div>| el.into_any_element();
        match &self.view {
            View::Offer(_) => {
                let busy = self.working.is_some_and(|n| n > 0);
                let mut out = vec![b(button("ss-later", "Not now", Weight::Ghost, true, closer))];
                if busy {
                    out.push(b(button("ss-now", "Switch now", Weight::Plain, true, act(ServerSetup::switch))));
                    out.push(b(button("ss-idle", "Switch when they finish", Weight::Solid, true, act(ServerSetup::switch_when_idle))));
                } else {
                    out.push(b(button("ss-go", "Switch", Weight::Solid, true, act(ServerSetup::switch))));
                }
                out
            }
            View::Waiting(_) => vec![
                b(button("ss-cancel", "Cancel", Weight::Ghost, true, act(ServerSetup::cancel_wait))),
                b(button("ss-now", "Switch now", Weight::Plain, true, act(ServerSetup::switch))),
            ],
            View::Running { .. } => Vec::new(),
            View::Done => vec![b(button("ss-done", "Done", Weight::Solid, true, closer))],
            View::Failed { .. } => vec![b(button("ss-close", "Close", Weight::Plain, true, closer))],
            View::ClaudeMissing => vec![
                b(button("ss-later", "Later", Weight::Ghost, true, closer)),
                b(button("ss-guide", "Open the guide", Weight::Solid, true, |_, _, cx| {
                    cx.open_url(CLAUDE_GUIDE);
                    close(cx);
                })),
            ],
            View::MoveToApplications => vec![b(button("ss-ok", "OK", Weight::Plain, true, closer))],
            View::NeedsApproval => vec![
                b(button("ss-later", "Later", Weight::Ghost, true, closer)),
                b(button("ss-open", "Open Login Items", Weight::Solid, true, act(ServerSetup::open_login_items))),
            ],
        }
    }

    pub(super) fn draw(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        let (title, body) = self.body();
        let buttons = self.buttons(cx);
        let closable = !matches!(self.view, View::Running { .. });
        div()
            .id("server-setup")
            .key_context("ServerSetup")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &crate::app::Dismiss, _, cx| this.dismiss(cx)))
            .occlude()
            .w(px(460.))
            .flex()
            .flex_col()
            .gap(px(16.))
            .p(px(20.))
            .rounded(px(14.))
            .bg(t.box_bg)
            .border_1()
            .border_color(t.line)
            .shadow_lg()
            .text_color(t.text)
            .font_family(theme::SANS)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(ico("hard-drives", 18., t.text2))
                    .child(div().flex_1().text_size(px(16.)).font_weight(FontWeight::MEDIUM).child(title))
                    .when(closable, |d| {
                        d.child(
                            div()
                                .id("ss-x")
                                .size(px(26.))
                                .rounded(px(7.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(theme::calm().sunk))
                                .child(ico("x", 15., t.text3))
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.dismiss(cx))),
                        )
                    }),
            )
            .child(body)
            .when(!buttons.is_empty(), |d| d.child(div().flex().items_center().justify_end().gap(px(8.)).children(buttons)))
    }
}
