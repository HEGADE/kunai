// The server sheet's words, state by state. Each state is the same card
// (parts.rs): the app's icon and a question, a few rows answering it, a
// hairline, and a footer. The words are for somebody who has never heard of
// install.sh: what moves is "the background part of kunai", the install.sh
// copy is "the Terminal install", and no address or path is on the face. A
// failure's precise error is behind Details.

use super::parts::{self, Kind, Mark, btn, footer, hairline, header, note, qa, step};
use super::{Fail, ServerSetup, View, close};
use crate::local::handover::{Failure, Phase};
use gpui::{AnyElement, ClickEvent, Context, Div, IntoElement, div, prelude::*, px};

/// Claude Code's own install guide, and the one line it boils down to.
const CLAUDE_GUIDE: &str = "https://docs.claude.com/en/docs/claude-code/setup";
const CLAUDE_LINE: &str = "curl -fsSL https://claude.ai/install.sh | bash";

// The three questions, asked of the move in and of the move back.
const SAME: &str = "Everything you see: your sessions, accounts, settings and the link on your phone.";
const MOVING_IN: &str = "The background part of kunai that runs your sessions, even when this window is closed. Right now it was started from the Terminal.";
const NOTICE_IN: &str = "A pause of a few seconds while it restarts. After that, kunai updates whenever the app does.";
const MOVING_BACK: &str = "The background part of kunai that runs your sessions goes back to the copy started from the Terminal, which was kept when it moved in.";
const NOTICE_BACK: &str = "A pause of a few seconds while it restarts. After that, kunai no longer updates with the app.";
const UNDO_NOTE: &str = "Changed your mind later? Settings > App > Undo.";
const AGAIN_NOTE: &str = "You can move it in again from Settings > App.";

/// "2 sessions are working right now", or None when none are.
fn busy_line(working: Option<usize>, tail: &str) -> Option<String> {
    match working? {
        0 => None,
        1 => Some(format!("1 session is {tail}")),
        n => Some(format!("{n} sessions are {tail}")),
    }
}

/// What went wrong, in a sentence, from the phase the failing step was in.
fn what_failed(kind: Fail, at: Phase) -> &'static str {
    match (kind, at) {
        (Fail::Back, Phase::Stop) => "kunai inside the app would not stop.",
        (Fail::Back, _) => "The Terminal install did not start.",
        (_, Phase::Carry) => "Your settings could not be saved.",
        (_, Phase::Stop) => "The old kunai would not stop.",
        (_, _) => "kunai did not start inside the app.",
    }
}

impl ServerSetup {
    /// A click that calls `f` on this sheet.
    fn act(&self, cx: &mut Context<Self>, f: fn(&mut ServerSetup, &mut Context<ServerSetup>)) -> impl Fn(&ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static {
        let me = cx.entity().downgrade();
        move |_, _, cx| {
            let _ = me.update(cx, |this, cx| f(this, cx));
        }
    }

    fn closer() -> impl Fn(&ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static {
        |_, _, cx| close(cx)
    }

    fn three(moving: &str, notice: &str) -> [Div; 3] {
        [
            qa("arrows-clockwise", "What is moving?", moving.to_string()),
            qa("check-circle", "What stays the same?", SAME),
            qa("clock-counter-clockwise", "What will I notice?", notice.to_string()),
        ]
    }

    fn offer(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out: Vec<AnyElement> = vec![header("Move kunai into this app?", None).into_any_element()];
        out.extend(Self::three(MOVING_IN, NOTICE_IN).map(IntoElement::into_any_element));
        match busy_line(self.working, "working right now") {
            Some(bold) => {
                out.push(parts::notice("busy", true, bold, "Moving restarts kunai for a few seconds, which would interrupt them.").into_any_element());
                out.push(hairline().into_any_element());
                out.push(
                    footer(
                        None,
                        vec![
                            btn("ss-later", "Not now", Kind::Ghost, Self::closer()),
                            btn("ss-now", "Move now anyway", Kind::Plain, self.act(cx, ServerSetup::switch)),
                            btn("ss-idle", "Wait, then move", Kind::Solid, self.act(cx, ServerSetup::switch_when_idle)),
                        ],
                    )
                    .into_any_element(),
                );
            }
            None => out.extend([hairline().into_any_element(),
                footer(
                    Some(note(UNDO_NOTE).into_any_element()),
                    vec![btn("ss-later", "Not now", Kind::Ghost, Self::closer()), btn("ss-go", "Move it", Kind::Solid, self.act(cx, ServerSetup::switch))],
                )
                .into_any_element(),
            ]),
        }
        out
    }

    fn waiting(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let (bold, body) = match busy_line(self.working, "still working") {
            Some(b) => (b, "kunai moves into this app the moment they finish. You can keep working."),
            None => ("Moving now".to_string(), "They have finished."),
        };
        vec![
            header("Moving when your sessions finish", Some("Nothing is interrupted.".into())).into_any_element(),
            parts::notice("wait", true, bold, body).into_any_element(),
            hairline().into_any_element(),
            footer(
                None,
                vec![
                    btn("ss-cancel", "Cancel", Kind::Ghost, self.act(cx, ServerSetup::cancel_wait)),
                    btn("ss-now", "Move now", Kind::Plain, self.act(cx, ServerSetup::switch)),
                ],
            )
            .into_any_element(),
        ]
    }

    fn running(at: Phase, phases: &[Phase], back: bool, doing: &'static str) -> Vec<AnyElement> {
        let title = if back { "Moving kunai back to the Terminal" } else { "Moving kunai into this app" };
        let mut list = div().flex().flex_col().gap(px(12.)).px(px(2.)).py(px(4.));
        for p in phases {
            let mark = if *p < at { Mark::Done } else if *p == at { Mark::Now } else { Mark::Later };
            list = list.child(step(&format!("phase-{p:?}"), mark, p.label(mark == Mark::Done, back)));
        }
        let mut out = vec![header(title, Some("Usually a few seconds. Keep this window open until it is done.".into())).into_any_element(), list.into_any_element()];
        // The step under way, so a wait that runs long reads as a wait.
        if !doing.is_empty() {
            out.push(hairline().into_any_element());
            out.push(footer(Some(note(doing).into_any_element()), Vec::new()).into_any_element());
        }
        out
    }

    fn done(&self, sessions: bool, phone: Option<bool>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        // Each line is something that was looked at after the move, never
        // assumed: the new server answered as the app's (the last step), the
        // session list answered from it, and the phone link answered.
        let mut list = div().flex().flex_col().gap(px(12.)).px(px(2.)).child(step("ok-app", Mark::Done, "kunai answered from inside the app"));
        if sessions {
            list = list.child(step("ok-sessions", Mark::Done, "Sessions reconnected"));
        }
        list = match phone {
            Some(true) => list.child(step("ok-phone", Mark::Done, "Your phone link answered")),
            Some(false) => list.child(step("ok-phone", Mark::Unsure, "Your phone link has not answered yet, which can take a minute")),
            None => list,
        };
        vec![
            header("kunai now runs inside this app", Some("It updates whenever the app does.".into())).into_any_element(),
            list.into_any_element(),
            hairline().into_any_element(),
            footer(
                Some(note("The Terminal install was kept, so this can be undone.").into_any_element()),
                vec![btn("ss-undo", "Undo", Kind::Ghost, self.act(cx, ServerSetup::undo)), btn("ss-done", "Done", Kind::Solid, Self::closer())],
            )
            .into_any_element(),
        ]
    }

    fn failed(&self, kind: Fail, at: Phase, failure: &Failure, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let put_back = failure.undo_failed.is_empty();
        let command = kind == Fail::Move && !put_back;
        let (title, now) = match (kind, put_back) {
            (Fail::Fresh, true) => ("kunai could not start", "Nothing was changed. The app tries again the next time it opens."),
            (Fail::Move, true) => (
                "kunai stayed where it was",
                "Everything was put back as it was, so kunai runs from the Terminal as before. Try again moves it, and is safe to press as often as you like.",
            ),
            (Fail::Back, true) => ("kunai stayed in this app", "Everything was put back as it was, so kunai runs inside this app as before."),
            (Fail::Move, false) => (
                "kunai may not be running",
                "Not everything could be put back, so kunai may not be running right now. Nothing was deleted. Try again finishes the move; Details has the line that starts the old one instead.",
            ),
            (_, false) => ("kunai may not be running", "Not everything could be put back, so kunai may not be running right now. Nothing was deleted, and Details says what is left."),
        };
        let happened = if kind == Fail::Fresh { "kunai's background part could not start inside the app." } else { what_failed(kind, at) };
        let mut out: Vec<AnyElement> = vec![
            header(title, None).into_any_element(),
            qa("warning-circle", "What happened?", happened).into_any_element(),
            qa(if put_back { "check-circle" } else { "info" }, "Is anything lost?", now).into_any_element(),
        ];
        if self.details {
            let mut lines = vec![failure.why.clone()];
            lines.extend(failure.undo_failed.iter().map(|e| format!("Not put back: {e}")));
            let command = command.then(|| {
                let plist = self.paths.tilde(&self.paths.old_plist());
                format!("launchctl bootstrap {} {plist}", self.paths.domain())
            });
            out.push(parts::details_box(lines, command).into_any_element());
        }
        out.push(hairline().into_any_element());
        // Moving in again is what fixed it on the Mac this was found on, so it
        // is a button here rather than a trip to Settings. Moving back is not
        // offered again from here: that sheet is one click away in Settings.
        let mut buttons = vec![btn("ss-close", "Close", Kind::Plain, Self::closer())];
        if kind != Fail::Back {
            buttons.push(btn("ss-retry", "Try again", Kind::Solid, self.act(cx, ServerSetup::retry)));
        }
        out.push(footer(Some(parts::details_toggle(self.details, self.act(cx, ServerSetup::toggle_details)).into_any_element()), buttons).into_any_element());
        out
    }

    fn claude_missing() -> Vec<AnyElement> {
        vec![
            header("Install Claude Code", None).into_any_element(),
            qa("terminal-window", "What is missing?", "Claude Code, which does the work in every session. This Mac does not have it yet.").into_any_element(),
            qa("download-simple", "How do I get it?", "Paste this into the Terminal, then start a session here.")
                .into_any_element(),
            div().pl(px(44.)).child(parts::command("claude", CLAUDE_LINE.into())).into_any_element(),
            hairline().into_any_element(),
            footer(
                Some(note("Everything else is ready.").into_any_element()),
                vec![
                    btn("ss-later", "Later", Kind::Ghost, Self::closer()),
                    btn("ss-guide", "Open the guide", Kind::Solid, |_, _, cx| {
                        cx.open_url(CLAUDE_GUIDE);
                        close(cx);
                    }),
                ],
            )
            .into_any_element(),
        ]
    }

    fn needs_approval(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        vec![
            header("Turn kunai on in Login Items?", None).into_any_element(),
            qa("power", "What happened?", "kunai's background part is switched off in System Settings, so nothing runs your sessions.").into_any_element(),
            qa("check-circle", "What do I do?", "Switch kunai on under Login Items. It starts by itself, and everything you had is still here.").into_any_element(),
            hairline().into_any_element(),
            footer(
                None,
                vec![
                    btn("ss-later", "Later", Kind::Ghost, Self::closer()),
                    btn("ss-open", "Open Login Items", Kind::Solid, self.act(cx, ServerSetup::open_login_items)),
                ],
            )
            .into_any_element(),
        ]
    }

    fn move_to_applications(disk_image: bool) -> Vec<AnyElement> {
        let (why, how) = if disk_image {
            (
                "kunai is running from the disk image it came on. Its background part can only be set up once it is in Applications.",
                "Quit kunai, drag it onto Applications in the disk image's window, and open it from there.",
            )
        } else {
            (
                "kunai is running from where it was downloaded. Its background part can only be set up once it is in Applications.",
                "Quit kunai, drag it into Applications in the Finder, and open it from there.",
            )
        };
        vec![
            header("Move kunai to Applications first", None).into_any_element(),
            qa("folder-simple", "Why does it need to move?", why).into_any_element(),
            qa("arrows-clockwise", "How do I move it?", how).into_any_element(),
            hairline().into_any_element(),
            footer(None, vec![btn("ss-ok", "OK", Kind::Solid, Self::closer())]).into_any_element(),
        ]
    }

    fn confirm_back(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out: Vec<AnyElement> = vec![header("Move kunai back to the Terminal?", None).into_any_element()];
        out.extend(Self::three(MOVING_BACK, NOTICE_BACK).map(IntoElement::into_any_element));
        let busy = busy_line(self.working, "working right now");
        let (left, go) = match busy {
            Some(bold) => {
                out.push(parts::notice("busy", true, bold, "Moving restarts kunai for a few seconds, which would interrupt them.").into_any_element());
                (None, "Move back anyway")
            }
            None => (Some(note(AGAIN_NOTE).into_any_element()), "Move it back"),
        };
        out.push(hairline().into_any_element());
        out.push(
            footer(left, vec![btn("ss-cancel", "Cancel", Kind::Ghost, Self::closer()), btn("ss-back", go, Kind::Solid, self.act(cx, ServerSetup::move_back))])
                .into_any_element(),
        );
        out
    }

    fn moved_back() -> Vec<AnyElement> {
        vec![
            header("kunai runs from the Terminal again", None).into_any_element(),
            div().px(px(2.)).child(step("ok-old", Mark::Done, "The Terminal install answered")).into_any_element(),
            hairline().into_any_element(),
            footer(Some(note(AGAIN_NOTE).into_any_element()), vec![btn("ss-done", "Done", Kind::Solid, Self::closer())]).into_any_element(),
        ]
    }

    pub(super) fn draw(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let view = self.view.clone();
        let parts: Vec<AnyElement> = match &view {
            View::Offer(_) => self.offer(cx),
            View::Waiting(_) => self.waiting(cx),
            View::Running { at, phases, back, doing } => Self::running(*at, phases, *back, *doing),
            View::Done { sessions, phone } => self.done(*sessions, *phone, cx),
            View::Failed { kind, at, failure } => self.failed(*kind, *at, failure, cx),
            View::ClaudeMissing => Self::claude_missing(),
            View::NeedsApproval => self.needs_approval(cx),
            View::MoveToApplications { disk_image } => Self::move_to_applications(*disk_image),
            View::ConfirmBack(_) => self.confirm_back(cx),
            View::MovedBack => Self::moved_back(),
        };
        parts::card()
            .id("server-setup")
            .key_context("ServerSetup")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &crate::app::Dismiss, _, cx| this.dismiss(cx)))
            .occlude()
            .children(parts)
    }
}
