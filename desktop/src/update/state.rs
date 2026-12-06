// The updater inside the running app: when it asks, what it found, and what
// the window shows about it. A GPUI global, so the sidebar and Settings read
// the same answer.
//
// It asks a few seconds after the app opens, whenever the window comes to the
// front (at most once a minute), and every fifteen minutes, so a release
// reaches somebody within minutes rather than at the next launch. A newer
// build is downloaded, verified and swapped in at once; the running app is
// untouched until the person restarts it, which the sidebar offers.

use super::run::{self, Found, Target};
use gpui::{App, AsyncApp, Global};
use std::time::{Duration, Instant, SystemTime};

const FIRST: Duration = Duration::from_secs(5);
const EVERY: Duration = Duration::from_secs(15 * 60);
const ON_FOCUS_AT_MOST: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Checking,
    /// Downloading and verifying this build.
    Installing(String),
    /// This build is in place; restarting the app finishes the update.
    Ready(String),
}

pub struct Updater {
    pub phase: Phase,
    /// This copy, or why it must not update itself.
    pub target: Result<Target, String>,
    pub last_checked: Option<SystemTime>,
    /// Why the last check or install did not finish.
    pub error: Option<String>,
    last_ask: Option<Instant>,
    /// A check or an install is under way. Kept apart from the phase so an
    /// update already waiting for a restart stays on screen while it asks
    /// again.
    busy: bool,
}

impl Global for Updater {}

pub fn get(cx: &App) -> Option<&Updater> {
    cx.try_global::<Updater>()
}

/// Whether automatic updates are on (Settings > This app).
pub fn auto_on() -> bool {
    crate::config::load().auto_update
}

/// Starts the schedule. Called once, when the main window is up.
pub fn start(cx: &mut App) {
    let target = Target::current();
    match &target {
        Ok(t) => super::install::cleanup(&t.plan),
        Err(why) => eprintln!("kunai: this copy does not update itself: {why}"),
    }
    // KUNAI_DESKTOP_UPDATE_PREVIEW=<build> shows the "Update ready" state
    // without a release, for screenshots; nothing is checked or installed.
    if let Some(b) = std::env::var("KUNAI_DESKTOP_UPDATE_PREVIEW").ok().filter(|b| !b.is_empty()) {
        cx.set_global(Updater { phase: Phase::Ready(b), target, last_checked: Some(SystemTime::now()), error: None, last_ask: Some(Instant::now()), busy: false });
        return;
    }
    // The window comes to the front as it opens; the first check is the
    // scheduled one a few seconds later, not that.
    cx.set_global(Updater { phase: Phase::Idle, target, last_checked: None, error: None, last_ask: Some(Instant::now()), busy: false });
    cx.spawn(async move |cx: &mut AsyncApp| {
        cx.background_executor().timer(FIRST).await;
        loop {
            cx.update(|cx| check(false, cx));
            cx.background_executor().timer(EVERY).await;
        }
    })
    .detach();
}

/// The main window came to the front.
pub fn on_activate(cx: &mut App) {
    let recent = get(cx).and_then(|u| u.last_ask).is_some_and(|t| t.elapsed() < ON_FOCUS_AT_MOST);
    if !recent {
        check(false, cx);
    }
}

/// Settings' Check now: asks even with automatic updates off, and says what
/// it found either way.
pub fn check_now(cx: &mut App) {
    check(true, cx);
}

async fn on_thread<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = futures::channel::oneshot::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.await.expect("the update thread ended without an answer")
}

fn set(cx: &mut App, f: impl FnOnce(&mut Updater)) {
    if let Some(u) = cx.try_global::<Updater>().is_some().then(|| cx.global_mut::<Updater>()) {
        f(u);
    }
    cx.refresh_windows();
}

fn check(manual: bool, cx: &mut App) {
    use crate::ui::shell::toast;
    let Some(u) = get(cx) else { return };
    let target = match &u.target {
        Ok(t) => t.clone(),
        Err(why) => {
            if manual {
                toast::info(cx, "This copy does not update itself", Some(capital(why)));
            }
            return;
        }
    };
    if u.busy {
        return;
    }
    let ready = match &u.phase {
        Phase::Ready(b) => Some(b.clone()),
        _ => None,
    };
    if !manual && !auto_on() {
        return;
    }
    let before = u.phase.clone();
    set(cx, |u| {
        u.busy = true;
        if ready.is_none() {
            u.phase = Phase::Checking;
        }
        u.last_ask = Some(Instant::now());
    });
    cx.spawn(async move |cx: &mut AsyncApp| {
        let work = target.work.clone();
        let t2 = target.clone();
        let found = on_thread(move || {
            // A server the last update left on its old build moves forward
            // here, once nothing is working (macserver.rs).
            super::macserver::move_forward(&work);
            run::check(&t2)
        })
        .await;
        let latest = match found {
            Err(e) => {
                cx.update(|cx| {
                    set(cx, |u| {
                        u.busy = false;
                        u.phase = before.clone();
                        u.error = Some(e.to_string());
                    });
                    if manual {
                        toast::error(cx, "Could not check for updates", Some(capital(&e.to_string())));
                    }
                });
                return;
            }
            Ok(Found::Newer(l)) if ready.as_deref() != Some(l.build.as_str()) => l,
            Ok(found) => {
                cx.update(|cx| {
                    set(cx, |u| {
                        u.busy = false;
                        u.phase = before.clone();
                        u.error = None;
                        u.last_checked = Some(SystemTime::now());
                    });
                    if manual {
                        match (found, &before) {
                            (_, Phase::Ready(b)) => toast::info(cx, "Update ready", Some(format!("{b} is installed. Restart kunai to finish."))),
                            (Found::NotPublished, _) => toast::success(cx, "Up to date", Some("The newest release has no build for this computer yet.".into())),
                            _ => toast::success(cx, "Up to date", Some(super::version::VERSION.to_string())),
                        }
                    }
                });
                return;
            }
        };
        let build = latest.build.clone();
        cx.update(|cx| {
            set(cx, |u| {
                if !matches!(u.phase, Phase::Ready(_)) {
                    u.phase = Phase::Installing(build.clone());
                }
                u.last_checked = Some(SystemTime::now());
                u.error = None;
            })
        });
        let (t3, sha) = (target.clone(), latest.sha256.clone());
        let res = on_thread(move || run::install(&target, &latest)).await;
        // Said aloud only when it failed a CHECK (not the network), and not
        // when the release has since moved on: while a release is being
        // uploaded there is a moment when a file and its checksum disagree.
        let loud = match &res {
            Err(e) if e.downcast_ref::<super::verify::Refused>().is_some() => {
                on_thread(move || !matches!(run::check(&t3), Ok(Found::Newer(l)) if l.sha256 != sha)).await
            }
            _ => false,
        };
        cx.update(|cx| match res {
            Ok(()) => {
                eprintln!("kunai: installed {build}; restart to finish");
                set(cx, |u| {
                    u.busy = false;
                    u.phase = Phase::Ready(build.clone());
                });
                if manual {
                    toast::info(cx, "Update ready", Some(format!("{build} is installed. Restart kunai to finish.")));
                }
            }
            Err(e) => {
                eprintln!("kunai: update to {build} failed: {e:#}");
                set(cx, |u| {
                    u.busy = false;
                    u.phase = before.clone();
                    u.error = Some(e.to_string());
                });
                if manual || loud {
                    toast::error(cx, "Update not installed", Some(capital(&e.to_string())));
                }
            }
        });
    })
    .detach();
}

/// Restarts into the installed build.
pub fn restart(cx: &mut App) {
    let Some(Ok(t)) = get(cx).map(|u| u.target.as_ref()) else { return };
    let target = t.plan.target().to_path_buf();
    match super::relaunch::spawn(&target) {
        Ok(()) => cx.quit(),
        Err(e) => crate::ui::shell::toast::error(cx, "Could not restart kunai", Some(format!("Quit and open it again to finish the update. ({e})"))),
    }
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}
