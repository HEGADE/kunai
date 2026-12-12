// kunai's server on this Mac, set up by the app on launch (src/local/).
//
// Most launches show nothing: the app's own server is already here, or a
// first install registers it without asking. A sheet appears only when there
// is something to say or to decide:
//
//   Offer         an install.sh server is here; move it into the app? (and,
//                 when sessions are working, "wait, then move")
//   Waiting       moving by itself once those sessions are idle
//   Running       the handover's phases, then a look at the phone link
//   Done / Failed what happened; a failure says why behind Details and
//                 whether everything was put back
//   ClaudeMissing a first install on a Mac without Claude Code
//   NeedsApproval the person switched the server off in Login Items
//   ConfirmBack   moving back to the kept Terminal install (Settings > App,
//                 or Undo on Done), then Running again and MovedBack
//
// The sheet speaks to somebody who never ran install.sh by name: the server
// is "the background part of kunai", the install.sh copy is "the Terminal
// install", and no address or path is on its face. The detail is behind
// Details on a failure, and all of it is in `--server-check`.
//
// Like "Add a machine", it lives in a GPUI global the shell draws, so it
// floats over whatever screen is open. The drawing is view.rs and parts.rs;
// where kunai runs from, for Settings > App, is background.rs.

mod background;
mod parts;
mod view;

pub use background::{RunsFrom, confirm_back, offer_again, runs_from};

use crate::api::rest::Client;
use crate::local::handover::{self, Failure, Kept, Phase, Step};
use crate::local::legacy::Legacy;
use crate::local::state::{self, Situation};
use crate::local::{Paths, appservice, system};
use futures::StreamExt;
use gpui::{AnyElement, App, AppContext as _, AsyncApp, Context, Entity, FocusHandle, Global, IntoElement, Task, div, prelude::*, px};
use std::time::Duration;

/// How often "wait, then move" looks again.
const WAIT_POLL: Duration = Duration::from_secs(5);
/// How long the phone link has to answer once kunai is in the app.
const PHONE_SECS: u32 = 12;
/// Where the card sits: below the top bar, as in the design.
const CARD_TOP: f32 = 84.;

#[derive(Default)]
pub struct Sheet(Option<Entity<ServerSetup>>);

impl Global for Sheet {}

pub fn close(cx: &mut App) {
    cx.set_global(Sheet(None));
}

fn show(view: View, paths: Paths, loaded: bool, cx: &mut App) -> Entity<ServerSetup> {
    let e = cx.new(|cx| ServerSetup { focus: cx.focus_handle(), view, paths, loaded, working: None, details: false, _wait: None, _run: None });
    cx.set_global(Sheet(Some(e.clone())));
    e
}

/// The sheet, or nothing. It is centred on the page beside the sidebar
/// (`page_left` is where that page starts) and dims only the page, as the
/// design does, while a clear layer over the sidebar keeps it modal.
pub fn render(page_left: f32, cx: &App) -> Option<AnyElement> {
    let view = cx.try_global::<Sheet>()?.0.clone()?;
    Some(
        div()
            .id("server-setup-scrim")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .flex()
            .child(div().h_full().w(px(page_left)).flex_none())
            .child(
                div()
                    .h_full()
                    .flex_1()
                    .min_w_0()
                    .bg(crate::ui::shell::scrim_color())
                    .flex()
                    .justify_center()
                    .items_start()
                    .pt(px(CARD_TOP))
                    .child(view),
            )
            .into_any_element(),
    )
}

/// Which list of steps a failure came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fail {
    /// The first install.
    Fresh,
    /// Moving the Terminal install into the app.
    Move,
    /// Moving it back.
    Back,
}

#[derive(Clone, Debug)]
enum View {
    Offer(Legacy),
    Waiting(Legacy),
    /// `doing` is the step under way, in a sentence (Step::doing).
    Running { at: Phase, phases: Vec<Phase>, back: bool, doing: &'static str },
    /// What was looked at once it worked: whether the session list answers
    /// from the new server, and whether the phone link answered (None when
    /// there is no phone link to look at).
    Done { sessions: bool, phone: Option<bool> },
    /// `at` is the phase the failing step belonged to.
    Failed { kind: Fail, at: Phase, failure: Failure },
    ClaudeMissing,
    NeedsApproval,
    /// Opened from the disk image, or from the read-only copy macOS runs a
    /// downloaded app from: nothing is set up until it is in Applications.
    MoveToApplications { disk_image: bool },
    ConfirmBack(Kept),
    MovedBack,
}

pub struct ServerSetup {
    focus: FocusHandle,
    view: View,
    paths: Paths,
    /// The old service was loaded when the app looked.
    loaded: bool,
    /// Sessions working on the server; None until counted.
    working: Option<usize>,
    /// Details is open (a failure's precise error).
    details: bool,
    _wait: Option<Task<()>>,
    _run: Option<Task<()>>,
}

/// Runs blocking work on a thread of its own and waits for it.
async fn on_thread<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = futures::channel::oneshot::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.await.expect("the server setup thread ended without an answer")
}

/// Looks at this Mac once the window is up, and acts or asks. Does nothing at
/// all unless this is the app with its server inside (a development build is
/// left exactly as it was).
pub fn check_on_launch(cx: &mut App) {
    check(false, cx);
}

/// The launch check, or the same look asked for by a person (`asked`:
/// Settings > App > Move in, or Try again on a failure). Asked, it always
/// answers: a finding that needs nothing done is said in a toast rather than
/// silently, and a move that was left half done is finished on the sheet
/// where it can be watched, instead of quietly in the background.
pub(super) fn check(asked: bool, cx: &mut App) {
    if let Ok(kind) = std::env::var("KUNAI_DESKTOP_SERVER_SHEET") {
        return preview(&kind, cx);
    }
    let Some(paths) = crate::local::paths() else {
        if asked {
            crate::ui::shell::toast::error(cx, "kunai was not moved", Some("This app cannot tell where your home folder is.".into()));
        }
        return;
    };
    let Some(bin) = paths.server_bin.clone() else { return };
    if !crate::local::settled(&bin) {
        eprintln!("kunai: running from {}; the server is set up once the app is in Applications", bin.display());
        let disk_image = bin.to_string_lossy().starts_with("/Volumes/");
        show(View::MoveToApplications { disk_image }, paths, false, cx);
        return;
    }
    cx.spawn(async move |cx: &mut AsyncApp| {
        let p2 = paths.clone();
        let (probe, situation) = on_thread(move || {
            let probe = system::probe(&p2);
            let s = state::choose(&probe, &p2);
            (probe, s)
        })
        .await;
        eprintln!("kunai: server on this Mac: {situation:?}");
        match situation {
            // Asked for a move and found nothing to take over: what is left of
            // a move that stopped half way, the old service file already set
            // aside, with the app's server not registered or not answering.
            // Finished in the open: start it (again) and wait for it.
            Situation::Fresh | Situation::Ours { answering: false } if asked => {
                let steps = system::plan_for(&Situation::Fresh, &probe, &paths);
                let port = crate::local::options::port_of(system::existing_options(&paths).as_ref().and_then(|o| o.flag("addr")));
                cx.update(|cx| {
                    let e = show(View::Running { at: Phase::Start, phases: vec![Phase::Start], back: false, doing: "" }, paths, false, cx);
                    e.update(cx, |this, cx| this.run_steps(steps, Some(After { port, phone: None }), cx));
                });
            }
            Situation::Fresh => {
                let steps = system::plan_for(&Situation::Fresh, &probe, &paths);
                let p2 = paths.clone();
                let s2 = steps.clone();
                let res = on_thread(move || handover::run(&s2, &mut system::Mac { paths: p2 }, |_| {})).await;
                let p3 = paths.clone();
                let kept = on_thread(move || system::kept(&p3)).await;
                cx.update(|cx| match res {
                    Err(failure) => {
                        let at = steps[failure.step].phase();
                        show(View::Failed { kind: Fail::Fresh, at, failure }, paths, false, cx);
                    }
                    Ok(()) => {
                        background::set(Some(RunsFrom::App { kept }), cx);
                        if probe.claude.is_none() {
                            show(View::ClaudeMissing, paths, false, cx);
                        }
                    }
                });
            }
            Situation::NeedsApproval => {
                cx.update(|cx| {
                    background::set(Some(RunsFrom::Off), cx);
                    show(View::NeedsApproval, paths, false, cx);
                });
            }
            Situation::Handover(old) => {
                let port = old.port();
                let e = cx.update(|cx| {
                    background::set(Some(RunsFrom::Terminal), cx);
                    show(View::Offer(old), paths, probe.legacy_loaded, cx)
                });
                let n = on_thread(move || count_working(port)).await;
                let _ = e.update(cx, |this, cx| {
                    this.working = n;
                    cx.notify();
                });
            }
            Situation::Ours { answering } => {
                let kept = on_thread(move || system::kept(&paths)).await;
                cx.update(|cx| {
                    background::set(Some(RunsFrom::App { kept }), cx);
                    if asked {
                        let detail = (!answering).then(|| "It is starting, and answers in a moment.".to_string());
                        crate::ui::shell::toast::info(cx, "kunai already runs inside this app", detail);
                    }
                });
            }
            Situation::LeaveAlone(why) => {
                if asked {
                    cx.update(|cx| crate::ui::shell::toast::error(cx, "kunai was not moved", Some(why)));
                }
            }
        }
    })
    .detach();
}

/// Shows one state of the sheet with made-up values and changes nothing, so
/// it can be looked at (and screenshot) on any machine:
/// KUNAI_DESKTOP_SERVER_SHEET=offer|busy|waiting|running|done|done-quiet|done-local|
/// failed|stuck|fresh|claude|approval|move|move-download|back|moving-back|
/// moved-back|back-failed|none. Each also fills Settings > App's Background
/// service section (with a kept copy), and "none" shows that alone.
fn preview(kind: &str, cx: &mut App) {
    let paths = Paths { home: "/Users/me".into(), uid: 501, server_bin: None };
    let old = Legacy {
        label: crate::local::OLD_LABEL.into(),
        program: "/Users/me/.local/bin/kunai".into(),
        args: ["-addr", "100.89.93.86:8443", "-data", "/Users/me/.kunai"].map(String::from).to_vec(),
        env: Default::default(),
        log: "/Users/me/.kunai/kunai.log".into(),
    };
    let kept = Kept { old: old.clone(), plist: paths.old_dir().join("com.kunai.agent.plist"), bin: paths.old_dir().join("kunai") };
    background::set(Some(RunsFrom::App { kept: Some(kept.clone()) }), cx);
    let fail = |why: &str, undo: &[&str]| Failure { step: 0, why: why.into(), undo_failed: undo.iter().map(|s| s.to_string()).collect() };
    let late = "kunai did not start from the app within 30 seconds (its log is ~/.kunai/kunai.log)";
    let all = Phase::ALL.to_vec();
    let (view, working) = match kind {
        "none" => return,
        "busy" => (View::Offer(old), Some(2)),
        "waiting" => (View::Waiting(old), Some(2)),
        "running" => (View::Running { at: Phase::Start, phases: all, back: false, doing: "Waiting for kunai to answer. The first start can take up to a minute." }, None),
        "done" => (View::Done { sessions: true, phone: Some(true) }, None),
        "done-quiet" => (View::Done { sessions: true, phone: Some(false) }, None),
        "done-local" => (View::Done { sessions: false, phone: None }, None),
        "failed" => (View::Failed { kind: Fail::Move, at: Phase::Start, failure: fail(late, &[]) }, None),
        "stuck" => (
            View::Failed {
                kind: Fail::Move,
                at: Phase::Start,
                failure: fail(late, &["could not restart the old server (launchctl bootstrap gui/501 ~/Library/LaunchAgents/com.kunai.agent.plist): Bootstrap failed: 5: Input/output error"]),
            },
            None,
        ),
        "fresh" => (View::Failed { kind: Fail::Fresh, at: Phase::Start, failure: fail("the system refused (error 1)", &[]) }, None),
        "claude" => (View::ClaudeMissing, None),
        "approval" => (View::NeedsApproval, None),
        "move" => (View::MoveToApplications { disk_image: true }, None),
        "move-download" => (View::MoveToApplications { disk_image: false }, None),
        "back" => (View::ConfirmBack(kept), Some(0)),
        "moving-back" => (View::Running { at: Phase::Start, phases: vec![Phase::Stop, Phase::Start], back: true, doing: "Asking macOS to start the Terminal install." }, None),
        "moved-back" => (View::MovedBack, None),
        "back-failed" => (
            View::Failed {
                kind: Fail::Back,
                at: Phase::Start,
                failure: fail("the Terminal install did not answer within 30 seconds (its log is ~/.kunai/kunai.log)", &[]),
            },
            None,
        ),
        _ => (View::Offer(old), Some(0)),
    };
    let e = show(view, paths, true, cx);
    e.update(cx, |this, _| this.working = working);
}

/// Sessions mid-turn or waiting on a person, on the server at this port.
fn count_working(port: u16) -> Option<usize> {
    let metas = Client::new(&format!("http://127.0.0.1:{port}")).sessions().ok()?;
    Some(state::working(metas.iter().map(|m| m.state.as_str())))
}

/// What the thread working through the steps reports.
enum Msg {
    /// The phase under way, and the step within it in a sentence.
    At(Phase, &'static str),
    /// Whether the session list answered, and the phone link (View::Done).
    Done(bool, Option<bool>),
    Failed(Phase, Failure),
}

/// What a move in looks at once it has worked.
struct After {
    port: u16,
    /// The phone link's stats URL, when the old install had one.
    phone: Option<String>,
}

impl ServerSetup {
    fn dismiss(&mut self, cx: &mut Context<Self>) {
        if matches!(self.view, View::Running { .. }) {
            // Half a handover is not something to walk away from.
            return;
        }
        close(cx);
    }

    fn legacy(&self) -> Option<&Legacy> {
        match &self.view {
            View::Offer(l) | View::Waiting(l) => Some(l),
            _ => None,
        }
    }

    fn toggle_details(&mut self, cx: &mut Context<Self>) {
        self.details = !self.details;
        cx.notify();
    }

    /// Moves as soon as no session is working, looking every few seconds.
    fn switch_when_idle(&mut self, cx: &mut Context<Self>) {
        let Some(old) = self.legacy().cloned() else { return };
        let port = old.port();
        self.view = View::Waiting(old);
        self._wait = Some(cx.spawn(async move |this, cx| {
            loop {
                let n = on_thread(move || count_working(port)).await;
                let go = this
                    .update(cx, |this, cx| {
                        this.working = n;
                        cx.notify();
                        n == Some(0)
                    })
                    .unwrap_or(false);
                if go {
                    let _ = this.update(cx, |this, cx| this.switch(cx));
                    return;
                }
                cx.background_executor().timer(WAIT_POLL).await;
            }
        }));
        cx.notify();
    }

    fn cancel_wait(&mut self, cx: &mut Context<Self>) {
        self._wait = None;
        if let View::Waiting(l) = &self.view {
            self.view = View::Offer(l.clone());
        }
        cx.notify();
    }

    /// The handover, now; then a look at the phone link when there is one.
    fn switch(&mut self, cx: &mut Context<Self>) {
        let Some(old) = self.legacy().cloned() else { return };
        self._wait = None;
        let phone = old.carried(&self.paths).flag("public-url").map(|u| format!("{}/api/stats", u.trim_end_matches('/')));
        let after = After { port: old.port(), phone };
        if std::env::var_os("KUNAI_DESKTOP_SERVER_SHEET").is_some() {
            let steps = handover::handover_plan(&old, self.loaded, &self.paths);
            return self.run_steps(steps, Some(after), cx);
        }
        // Whether launchd has the old service is asked again now, not taken
        // from when the sheet opened: an offer can sit open for a while, and
        // a plan made for a service that has since come or gone either stops
        // nothing (and ours loses the port to it) or waits on nothing.
        let provisional = handover::handover_plan(&old, self.loaded, &self.paths);
        let mut phases: Vec<Phase> = provisional.iter().map(Step::phase).collect();
        phases.dedup();
        self.view = View::Running { at: phases[0], phases, back: false, doing: provisional[0].doing() };
        cx.notify();
        let target = self.paths.service_target(crate::local::OLD_LABEL);
        cx.spawn(async move |this, cx| {
            let loaded = on_thread(move || system::is_loaded(&target)).await;
            let _ = this.update(cx, |this, cx| {
                this.loaded = loaded;
                let steps = handover::handover_plan(&old, loaded, &this.paths);
                this.run_steps(steps, Some(after), cx);
            });
        })
        .detach();
    }

    /// Try again on a failure: the same look as the launch check, asked for,
    /// so it finishes whatever the failed attempt left.
    fn retry(&mut self, cx: &mut Context<Self>) {
        close(cx);
        check(true, cx);
    }

    /// Back to the kept Terminal install.
    fn move_back(&mut self, cx: &mut Context<Self>) {
        let View::ConfirmBack(kept) = &self.view else { return };
        let steps = handover::back_plan(kept, &self.paths);
        self.run_steps(steps, None, cx);
    }

    /// Undo on Done: back to the copy the handover just kept.
    fn undo(&mut self, cx: &mut Context<Self>) {
        let paths = self.paths.clone();
        cx.spawn(async move |this, cx| {
            let kept = on_thread(move || system::kept(&paths)).await;
            let _ = this.update(cx, |this, cx| match kept {
                Some(k) => {
                    this.view = View::ConfirmBack(k);
                    this.move_back(cx);
                }
                None => crate::ui::shell::toast::error(cx, "Nothing to move back to", Some("The Terminal install's kept copy is not there any more.".into())),
            });
        })
        .detach();
    }

    /// Works through `steps` on a thread of its own, showing each phase. A
    /// move in (`after` given) then looks at what the person relies on: the
    /// session list, and the phone link when there is one. Those looks change
    /// nothing, so they are never steps: one that does not answer is
    /// reported, not undone. No `after` is the move back.
    fn run_steps(&mut self, steps: Vec<Step>, after: Option<After>, cx: &mut Context<Self>) {
        if std::env::var_os("KUNAI_DESKTOP_SERVER_SHEET").is_some() {
            // A preview's values are made up: nothing is ever carried out.
            crate::ui::shell::toast::info(cx, "A preview changes nothing", None);
            return;
        }
        let back = after.is_none();
        let mut phases: Vec<Phase> = steps.iter().map(Step::phase).collect();
        phases.dedup();
        if after.as_ref().is_some_and(|a| a.phone.is_some()) {
            phases.push(Phase::Check);
        }
        self.details = false;
        self.view = View::Running { at: phases[0], phases, back, doing: steps.first().map(Step::doing).unwrap_or_default() };
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<Msg>();
        let paths = self.paths.clone();
        std::thread::spawn(move || {
            let res = handover::run(&steps, &mut system::Mac { paths }, |i| {
                let _ = tx.unbounded_send(Msg::At(steps[i].phase(), steps[i].doing()));
            });
            let msg = match (res, after) {
                (Ok(()), None) => Msg::Done(false, None),
                (Ok(()), Some(a)) => {
                    let sessions = count_working(a.port).is_some();
                    let phone = a.phone.map(|url| {
                        let _ = tx.unbounded_send(Msg::At(Phase::Check, "Checking that your phone link answers."));
                        system::answers_as_app(&url, PHONE_SECS)
                    });
                    Msg::Done(sessions, phone)
                }
                (Err(f), _) => Msg::Failed(steps[f.step].phase(), f),
            };
            let _ = tx.unbounded_send(msg);
        });
        let paths = self.paths.clone();
        self._run = Some(cx.spawn(async move |this, cx| {
            while let Some(msg) = rx.next().await {
                let finished = matches!(msg, Msg::Done(..));
                let _ = this.update(cx, |this, cx| {
                    match msg {
                        Msg::At(p, now) => {
                            if let View::Running { at, doing, .. } = &mut this.view {
                                *at = p;
                                *doing = now;
                            }
                        }
                        Msg::Done(sessions, phone) => this.view = if back { View::MovedBack } else { View::Done { sessions, phone } },
                        Msg::Failed(at, failure) => {
                            this.view = View::Failed { kind: if back { Fail::Back } else { Fail::Move }, at, failure };
                        }
                    }
                    cx.notify();
                });
                if finished {
                    if back {
                        let _ = cx.update(|cx| background::set(Some(RunsFrom::Terminal), cx));
                    } else {
                        let p = paths.clone();
                        let kept = on_thread(move || system::kept(&p)).await;
                        let _ = cx.update(|cx| background::set(Some(RunsFrom::App { kept }), cx));
                    }
                }
            }
        }));
        cx.notify();
    }

    fn open_login_items(&mut self, cx: &mut Context<Self>) {
        appservice::open_login_items();
        close(cx);
    }
}

impl gpui::Render for ServerSetup {
    fn render(&mut self, _window: &mut gpui::Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.draw(cx)
    }
}
