// kunai's server on this Mac, set up by the app on launch (src/local/).
//
// Most launches show nothing: the app's own server is already here, or a
// first install registers it without asking. A sheet appears only when there
// is something to say or to decide:
//
//   Offer         an install.sh server is here; take it over? (how many
//                 sessions are working, and "switch when they finish")
//   Waiting       switching by itself once those sessions are idle
//   Running       the handover's four phases
//   Done / Failed what happened; a failure says why and that the old server
//                 is back
//   ClaudeMissing a first install on a Mac without Claude Code
//   NeedsApproval the person switched the server off in Login Items
//
// Like "Add a machine", it lives in a GPUI global the shell draws, so it
// floats over whatever screen is open. The drawing is view.rs.

mod view;

use crate::api::rest::Client;
use crate::local::handover::{self, Failure, Phase, Step};
use crate::local::legacy::Legacy;
use crate::local::state::{self, Situation};
use crate::local::{Paths, appservice, system};
use futures::StreamExt;
use gpui::{AnyElement, App, AppContext as _, AsyncApp, Context, Entity, FocusHandle, Global, IntoElement, Task, div, prelude::*, px};
use std::time::Duration;

/// How often "switch when they finish" looks again.
const WAIT_POLL: Duration = Duration::from_secs(5);

#[derive(Default)]
pub struct Sheet(Option<Entity<ServerSetup>>);

impl Global for Sheet {}

pub fn close(cx: &mut App) {
    cx.set_global(Sheet(None));
}

fn show(view: View, paths: Paths, loaded: bool, cx: &mut App) -> Entity<ServerSetup> {
    let e = cx.new(|cx| ServerSetup { focus: cx.focus_handle(), view, paths, loaded, working: None, _wait: None, _run: None });
    cx.set_global(Sheet(Some(e.clone())));
    e
}

/// The sheet over a scrim, or nothing.
pub fn render(cx: &App) -> Option<AnyElement> {
    let view = cx.try_global::<Sheet>()?.0.clone()?;
    Some(
        div()
            .id("server-setup-scrim")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .bg(crate::ui::shell::scrim_color())
            .flex()
            .justify_center()
            .items_start()
            .pt(px(96.))
            .child(view)
            .into_any_element(),
    )
}

#[derive(Clone, Debug)]
enum View {
    Offer(Legacy),
    Waiting(Legacy),
    Running { at: Phase, phases: Vec<Phase> },
    Done,
    Failed { fresh: bool, failure: Failure },
    ClaudeMissing,
    NeedsApproval,
    /// Opened from the disk image (or a quarantined copy): nothing is set up
    /// until it is in Applications.
    MoveToApplications,
}

pub struct ServerSetup {
    focus: FocusHandle,
    view: View,
    paths: Paths,
    /// The old service was loaded when the app looked.
    loaded: bool,
    /// Sessions working on the old server; None until counted.
    working: Option<usize>,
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
    if let Ok(kind) = std::env::var("KUNAI_DESKTOP_SERVER_SHEET") {
        return preview(&kind, cx);
    }
    let Some(paths) = crate::local::paths() else { return };
    let Some(bin) = paths.server_bin.clone() else { return };
    if !crate::local::settled(&bin) {
        eprintln!("kunai: running from {}; the server is set up once the app is in Applications", bin.display());
        show(View::MoveToApplications, paths, false, cx);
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
            Situation::Fresh => {
                let steps = system::plan_for(&Situation::Fresh, &probe, &paths);
                let p2 = paths.clone();
                let res = on_thread(move || handover::run(&steps, &mut system::Mac { paths: p2 }, |_| {})).await;
                cx.update(|cx| match res {
                    Err(failure) => {
                        show(View::Failed { fresh: true, failure }, paths, false, cx);
                    }
                    Ok(()) if probe.claude.is_none() => {
                        show(View::ClaudeMissing, paths, false, cx);
                    }
                    Ok(()) => {}
                });
            }
            Situation::NeedsApproval => {
                cx.update(|cx| show(View::NeedsApproval, paths, false, cx));
            }
            Situation::Handover(old) => {
                let port = old.port();
                let e = cx.update(|cx| show(View::Offer(old), paths, probe.legacy_loaded, cx));
                let n = on_thread(move || count_working(port)).await;
                let _ = e.update(cx, |this, cx| {
                    this.working = n;
                    cx.notify();
                });
            }
            Situation::Ours { .. } | Situation::LeaveAlone(_) => {}
        }
    })
    .detach();
}

/// Shows one state of the sheet with made-up values and changes nothing, so
/// it can be looked at (and screenshot) on any machine:
/// KUNAI_DESKTOP_SERVER_SHEET=offer|busy|waiting|running|done|failed|stuck|fresh|claude|approval|move.
fn preview(kind: &str, cx: &mut App) {
    let paths = Paths { home: "/Users/me".into(), uid: 501, server_bin: None };
    let old = Legacy {
        label: crate::local::OLD_LABEL.into(),
        program: "/Users/me/.local/bin/kunai".into(),
        args: ["-addr", "100.89.93.86:8443", "-data", "/Users/me/.kunai"].map(String::from).to_vec(),
        env: Default::default(),
        log: "/Users/me/.kunai/kunai.log".into(),
    };
    let fail = |why: &str, undo: &[&str]| Failure { step: 0, why: why.into(), undo_failed: undo.iter().map(|s| s.to_string()).collect() };
    let (view, working) = match kind {
        "busy" => (View::Offer(old), Some(2)),
        "waiting" => (View::Waiting(old), Some(2)),
        "running" => (View::Running { at: Phase::Keep, phases: Phase::ALL.to_vec() }, None),
        "done" => (View::Done, None),
        "failed" => (View::Failed { fresh: false, failure: fail("kunai did not start from the app within 30 seconds (its log is ~/.kunai/kunai.log)", &[]) }, None),
        "stuck" => (
            View::Failed {
                fresh: false,
                failure: fail("kunai did not start from the app within 30 seconds (its log is ~/.kunai/kunai.log)", &["could not restart the old server: Bootstrap failed: 5: Input/output error"]),
            },
            None,
        ),
        "fresh" => (View::Failed { fresh: true, failure: fail("the system refused (error 1)", &[]) }, None),
        "claude" => (View::ClaudeMissing, None),
        "approval" => (View::NeedsApproval, None),
        "move" => (View::MoveToApplications, None),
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

    /// Switches as soon as no session is working, looking every few seconds.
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

    /// The handover, now.
    fn switch(&mut self, cx: &mut Context<Self>) {
        let Some(old) = self.legacy().cloned() else { return };
        self._wait = None;
        let steps: Vec<Step> = handover::handover_plan(&old, self.loaded, &self.paths);
        let mut phases: Vec<Phase> = steps.iter().map(Step::phase).collect();
        phases.dedup();
        self.view = View::Running { at: phases[0], phases };
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<Result<Phase, Result<(), Failure>>>();
        let paths = self.paths.clone();
        std::thread::spawn(move || {
            let tx2 = tx.clone();
            let res = handover::run(&steps, &mut system::Mac { paths }, |i| {
                let _ = tx2.unbounded_send(Ok(steps[i].phase()));
            });
            let _ = tx.unbounded_send(Err(res));
        });
        self._run = Some(cx.spawn(async move |this, cx| {
            while let Some(msg) = rx.next().await {
                let _ = this.update(cx, |this, cx| {
                    match msg {
                        Ok(p) => {
                            if let View::Running { at, .. } = &mut this.view {
                                *at = p;
                            }
                        }
                        Err(Ok(())) => this.view = View::Done,
                        Err(Err(failure)) => this.view = View::Failed { fresh: false, failure },
                    }
                    cx.notify();
                });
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
