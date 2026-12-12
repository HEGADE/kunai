// Taking over an install.sh server, and starting a first one: each a list of
// steps worked through in order, every step that changed something leaving a
// note of how to undo it, so a failure anywhere puts back exactly what was
// done, last first.
//
// The handover, in order:
//   1. write ~/.kunai/server.json with the old service's options carried over
//   2. launchctl bootout the old service: stops it AND unregisters it, which
//      KeepAlive needs (killing the process only gets it restarted), and
//      wait for launchd to take it off its list
//   3. wait for the old server to stop answering AND for its port to be
//      free, on every address it bound
//   4. move (never delete) its binary and its service file to
//      ~/.kunai/old-server/
//   5. register and start the app's server, with those options
//   6. wait up to 90s for it to answer /api/stats as the app's server,
//      starting it again ourselves if launchd has not
// and if anything fails: unregister ours, move the files back, bootstrap the
// old service (once ours has let go of the port), restore the options file,
// and say why.
//
// Every wait is on the thing itself, never on a command having returned.
// That is the lesson of a move that failed twice on a friend's Mac and then
// worked on the third try with nothing changed: `launchctl bootout` can
// return while launchd is still taking the service down, the old process can
// hold the port a moment after it stops answering, and a server started into
// a port still held exits and is only restarted by KeepAlive after launchd's
// ten-second throttle. Each of those is a race the first attempt can lose and
// a later one wins, so each is now waited out rather than raced. The first
// start of the server inside a freshly installed app (the system registering
// a new background item, checking a new binary) is also slower than every
// later one, which is why the start is given a minute and a half, not 30s.
//
// The steps are also safe to run again from any half-done state: a moved
// file is skipped, an unloaded service is not stopped, a loaded one is not
// started again, a port already held by the app's own server counts as
// free, and a move asked for again from Settings or Try again finishes one
// that stopped with the old service already set aside (ui/serversetup).
//
// Moving back afterwards (Settings > App, or Undo on the sheet) is the same
// kind of list the other way round (back_plan): unregister ours, wait for it
// to stop, return the kept files to where they came from, bootstrap the old
// service and wait for it to answer. It runs through the same runner, so a
// move back that fails puts the app's server back as it was.
//
// ~/.kunai and ~/.claude are otherwise untouched: the data stays where it is
// and the new server is pointed at the same place.

use super::legacy::Legacy;
use super::options::{ServerOptions, port_of};
use super::{OLD_LABEL, Paths, stats_url};
use std::path::{Path, PathBuf};

/// How long the new server has to answer, and the old one to stop. A first
/// start inside a newly installed app is the slow one, and a start that lost
/// the port to a server still on its way out waits launchd's throttle before
/// it is tried again, so this is generous: it only costs time when something
/// is wrong.
pub const READY_SECS: u32 = 90;
pub const STOP_SECS: u32 = 30;
/// How often a server that is not answering yet is started again by hand,
/// rather than left to KeepAlive's ten-second throttle.
pub const KICK_SECS: u32 = 10;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    WriteOptions { path: PathBuf, json: String },
    /// `free` is the addresses the old server bound, which a rollback waits
    /// to see let go of before starting it again.
    Bootout { domain: String, target: String, plist: PathBuf, free: Vec<String> },
    /// Nothing answering at `url`, and nothing listening on any of `free`.
    /// `app` says whose server is stopping: the app's own (moving back), or
    /// the old one, which an answer from the app's server already replaces.
    WaitStopped { url: String, secs: u32, free: Vec<String>, app: bool },
    Move { from: PathBuf, to: PathBuf },
    Register,
    /// `target` is the app's agent in launchd, started again while it is
    /// late; `log_path` is read for the failure's last line.
    WaitReady { url: String, secs: u32, log: String, log_path: PathBuf, target: String },
    // Moving back.
    Unregister,
    /// A kept file back where it came from; never over something there now.
    Return { from: PathBuf, to: PathBuf },
    Bootstrap { domain: String, target: String, plist: PathBuf, free: Vec<String> },
    /// The old server answering again (and not the app's).
    WaitOld { url: String, secs: u32, log: String },
}

/// The addresses a server bound with `-addr addr` listens on: this
/// computer's loopback always (every kunai serves it), and the address
/// itself when it names one in particular (a tailnet install's 100.x).
pub fn bound(addr: Option<&str>) -> Vec<String> {
    let port = port_of(addr);
    let mut out = vec![format!("127.0.0.1:{port}")];
    if let Some(a) = addr.and_then(|a| a.parse::<std::net::SocketAddr>().ok())
        && !a.ip().is_loopback()
        && !a.ip().is_unspecified()
    {
        out.push(a.to_string());
    }
    out
}

/// The things a person is shown happening. Check is not a step of its own:
/// it is the look at the phone link once the handover has worked, which
/// changes nothing and so is never undone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Phase {
    Carry,
    Stop,
    Start,
    Check,
}

impl Phase {
    pub const ALL: [Phase; 4] = [Phase::Carry, Phase::Stop, Phase::Start, Phase::Check];

    /// Its line on the sheet, still to come or under way, and once done.
    /// `back` is the move back to the Terminal install.
    pub fn label(self, done: bool, back: bool) -> &'static str {
        match (self, done, back) {
            (Phase::Carry, false, _) => "Saving your settings",
            (Phase::Carry, true, _) => "Saved your settings",
            (Phase::Stop, false, false) => "Stopping the old kunai",
            (Phase::Stop, true, false) => "Stopped the old kunai",
            (Phase::Start, false, false) => "Starting kunai inside the app",
            (Phase::Start, true, false) => "Started kunai inside the app",
            (Phase::Stop, false, true) => "Stopping kunai inside the app",
            (Phase::Stop, true, true) => "Stopped kunai inside the app",
            (Phase::Start, false, true) => "Starting the Terminal install",
            (Phase::Start, true, true) => "Started the Terminal install",
            (Phase::Check, false, _) => "Checking your phone link",
            (Phase::Check, true, _) => "Checked your phone link",
        }
    }
}

impl Step {
    pub fn phase(&self) -> Phase {
        match self {
            Step::WriteOptions { .. } => Phase::Carry,
            // Setting the old copy aside is part of stopping it.
            Step::Bootout { .. } | Step::WaitStopped { .. } | Step::Move { .. } => Phase::Stop,
            Step::Register | Step::WaitReady { .. } => Phase::Start,
            Step::Unregister | Step::Return { .. } => Phase::Stop,
            Step::Bootstrap { .. } | Step::WaitOld { .. } => Phase::Start,
        }
    }

    /// The step as a line a person can read or type (the dry run prints these).
    pub fn describe(&self) -> String {
        match self {
            Step::WriteOptions { path, .. } => format!("write {}", path.display()),
            Step::Bootout { target, .. } => format!("launchctl bootout {target}"),
            Step::WaitStopped { url, secs, free, .. } => format!("wait up to {secs}s for {url} to stop answering and {} to be free", free.join(", ")),
            Step::Move { from, to } => format!("mv {} {}", from.display(), to.display()),
            Step::Register => format!("register {} (the app's background agent) and start it", super::LABEL),
            Step::WaitReady { url, secs, .. } => format!("wait up to {secs}s for {url} to answer as the app's server"),
            Step::Unregister => format!("unregister {} (the app's background agent)", super::LABEL),
            Step::Return { from, to } => format!("mv {} {}", from.display(), to.display()),
            Step::Bootstrap { domain, plist, .. } => format!("launchctl bootstrap {domain} {}", plist.display()),
            Step::WaitOld { url, secs, .. } => format!("wait up to {secs}s for {url} to answer as the Terminal install"),
        }
    }

    /// What the sheet says is happening while this step runs, so a wait
    /// that takes a minute reads as a wait rather than as a hang.
    pub fn doing(&self) -> &'static str {
        match self {
            Step::WriteOptions { .. } => "Saving the settings the old kunai ran with.",
            Step::Bootout { .. } => "Asking macOS to stop the old kunai.",
            Step::WaitStopped { app: false, .. } => "Waiting for the old kunai to finish stopping.",
            Step::WaitStopped { app: true, .. } => "Waiting for kunai inside the app to finish stopping.",
            Step::Move { .. } => "Setting the old copy aside. Nothing is deleted.",
            Step::Register => "Asking macOS to start kunai inside the app.",
            Step::WaitReady { .. } => "Waiting for kunai to answer. The first start can take up to a minute.",
            Step::Unregister => "Stopping kunai inside the app.",
            Step::Return { .. } => "Putting the Terminal install back where it was.",
            Step::Bootstrap { .. } => "Asking macOS to start the Terminal install.",
            Step::WaitOld { .. } => "Waiting for the Terminal install to answer.",
        }
    }
}

/// The handover's steps. `loaded` is whether the old service is in launchd
/// right now; one that is not has nothing to stop or to start again.
pub fn handover_plan(old: &Legacy, loaded: bool, paths: &Paths) -> Vec<Step> {
    let opts = old.carried(paths);
    let port = port_of(opts.flag("addr"));
    let free = bound(opts.flag("addr"));
    let mut steps = vec![Step::WriteOptions { path: paths.options(), json: opts.to_json() }];
    if loaded {
        steps.push(Step::Bootout { domain: paths.domain(), target: paths.service_target(OLD_LABEL), plist: paths.old_plist(), free: free.clone() });
    }
    // Even when launchd had nothing loaded: a server it no longer knows about
    // can still be running and holding the port, and ours would only lose it.
    steps.push(Step::WaitStopped { url: stats_url(port), secs: STOP_SECS, free, app: false });
    let old_bin = PathBuf::from(&old.program);
    let name = old_bin.file_name().map(PathBuf::from).unwrap_or_else(|| PathBuf::from("kunai"));
    steps.push(Step::Move { from: old_bin, to: paths.old_dir().join(name) });
    steps.push(Step::Move { from: paths.old_plist(), to: paths.old_dir().join(format!("{OLD_LABEL}.plist")) });
    steps.push(Step::Register);
    steps.push(wait_ready(port, &opts.log, paths));
    steps
}

/// What a handover kept in ~/.kunai/old-server, which moving back returns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    /// The kept service file, read: where its program goes back to.
    pub old: Legacy,
    /// The kept service file and binary, in the old-server folder.
    pub plist: PathBuf,
    pub bin: PathBuf,
}

/// The newest of `base`, `base.1`, `base.2`... that exists: an earlier
/// handover's copy keeps the plain name and a later one takes a number.
pub fn newest(base: &Path, mut exists: impl FnMut(&Path) -> bool) -> Option<PathBuf> {
    std::iter::once(base.to_path_buf())
        .chain((1..100).map(|n| PathBuf::from(format!("{}.{n}", base.display()))))
        .filter(|p| exists(p))
        .last()
}

/// Moving back to the kept install.sh server: ours stopped and unregistered,
/// the kept files returned, the old service started and answering.
pub fn back_plan(k: &Kept, paths: &Paths) -> Vec<Step> {
    let port = k.old.port();
    let free = bound(k.old.flag("addr"));
    let log = k.old.carried(paths).log;
    vec![
        Step::Unregister,
        Step::WaitStopped { url: stats_url(port), secs: STOP_SECS, free: free.clone(), app: true },
        Step::Return { from: k.plist.clone(), to: paths.old_plist() },
        Step::Return { from: k.bin.clone(), to: PathBuf::from(&k.old.program) },
        Step::Bootstrap { domain: paths.domain(), target: paths.service_target(OLD_LABEL), plist: paths.old_plist(), free },
        Step::WaitOld { url: stats_url(port), secs: READY_SECS, log: paths.tilde(Path::new(&log)) },
    ]
}

/// The wait for the app's server to answer on `port`, logging to `log`.
fn wait_ready(port: u16, log: &str, paths: &Paths) -> Step {
    Step::WaitReady {
        url: stats_url(port),
        secs: READY_SECS,
        log: paths.tilde(Path::new(log)),
        log_path: PathBuf::from(log),
        target: paths.service_target(super::LABEL),
    }
}

/// A first install. An options file already there (an earlier copy of the
/// app, or one somebody edited) is kept rather than replaced.
pub fn fresh_plan(paths: &Paths, existing: Option<&ServerOptions>, new: &ServerOptions) -> Vec<Step> {
    let used = existing.unwrap_or(new);
    let port = port_of(used.flag("addr"));
    let mut steps = Vec::new();
    if existing.is_none() {
        steps.push(Step::WriteOptions { path: paths.options(), json: new.to_json() });
    }
    steps.push(Step::Register);
    steps.push(wait_ready(port, &used.log, paths));
    steps
}

/// What the steps are carried out against: the machine, or a test's record.
pub trait Sys {
    fn read(&mut self, p: &Path) -> Option<Vec<u8>>;
    fn write(&mut self, p: &Path, body: &[u8]) -> Result<(), String>;
    fn remove(&mut self, p: &Path) -> Result<(), String>;
    fn exists(&mut self, p: &Path) -> bool;
    /// Renames, making the destination's folder first.
    fn rename(&mut self, from: &Path, to: &Path) -> Result<(), String>;
    fn launchctl(&mut self, args: &[&str]) -> Result<(), String>;
    /// Whether a launchd target (gui/501/label) is loaded.
    fn loaded(&mut self, target: &str) -> bool;
    /// Registers the app's agent and (re)starts it.
    fn register(&mut self) -> Result<(), String>;
    fn unregister(&mut self) -> Result<(), String>;
    /// The body of a GET, or None when nothing answers.
    fn stats(&mut self, url: &str) -> Option<String>;
    /// Whether something accepts a connection on `addr` (host:port): a
    /// server can stop answering HTTP a moment before it lets go of its port.
    fn listening(&mut self, addr: &str) -> bool;
    /// Half a second.
    fn pause(&mut self);
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Undo {
    Restore { path: PathBuf, prior: Option<Vec<u8>> },
    MoveBack { now: PathBuf, was: PathBuf },
    /// Start the old service again, once `free` is free (ours may still be
    /// letting go of it), unless it is loaded already.
    Bootstrap { domain: String, target: String, plist: PathBuf, free: Vec<String> },
    Unregister,
    Register,
    Bootout { target: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    /// The step that failed.
    pub step: usize,
    pub why: String,
    /// What could not be put back, if anything; empty means all of it was.
    pub undo_failed: Vec<String>,
}

/// The app's server answering, as opposed to whatever else might.
pub fn is_app_answer(body: &str) -> bool {
    body.contains("\"updated_by\":\"app\"")
}

/// Works through the steps, calling `on_step` before each. On a failure
/// everything done so far is undone, last first, before it returns.
pub fn run(steps: &[Step], sys: &mut dyn Sys, mut on_step: impl FnMut(usize)) -> Result<(), Failure> {
    let mut undo: Vec<Undo> = Vec::new();
    for (i, step) in steps.iter().enumerate() {
        on_step(i);
        if let Err(why) = apply(step, sys, &mut undo) {
            let undo_failed = rollback(undo, sys);
            return Err(Failure { step: i, why, undo_failed });
        }
    }
    Ok(())
}

fn apply(step: &Step, sys: &mut dyn Sys, undo: &mut Vec<Undo>) -> Result<(), String> {
    match step {
        Step::WriteOptions { path, json } => {
            let prior = sys.read(path);
            sys.write(path, json.as_bytes()).map_err(|e| format!("could not write {}: {e}", path.display()))?;
            undo.push(Undo::Restore { path: path.clone(), prior });
        }
        Step::Bootout { domain, target, plist, free } => {
            // bootout can report an error and still have done it, and can
            // return while launchd is still taking the service down, so what
            // counts is whether the service is gone, waited for. And from the
            // moment it is asked, the old server may be on its way out even if
            // this step then fails, so the undo is noted first: a rollback
            // starts it again, and does nothing if it is still loaded.
            let res = sys.launchctl(&["bootout", target]);
            undo.push(Undo::Bootstrap { domain: domain.clone(), target: target.clone(), plist: plist.clone(), free: free.clone() });
            let mut polls = 0;
            let gone = wait(sys, STOP_SECS, |sys| {
                if !sys.loaded(target) {
                    return true;
                }
                polls += 1;
                if polls % (KICK_SECS * 2) == 0 {
                    let _ = sys.launchctl(&["bootout", target]);
                }
                false
            });
            if !gone {
                let why = res.err().unwrap_or_else(|| "macOS still lists it as running".into());
                return Err(format!("the old server would not stop within {STOP_SECS} seconds: {why}"));
            }
        }
        Step::WaitStopped { url, secs, free, app } => {
            let mut held = None;
            let mut answering = false;
            let stopped = wait(sys, *secs, |sys| match sys.stats(url) {
                // Moving in, the app's own server answering is the place
                // already taken by the right server (a half-done move).
                Some(b) if !*app && is_app_answer(&b) => true,
                Some(_) => {
                    answering = true;
                    false
                }
                None => {
                    answering = false;
                    held = free.iter().find(|a| sys.listening(a)).cloned();
                    held.is_none()
                }
            });
            if !stopped {
                let who = if *app { "kunai inside the app" } else { "the old server" };
                return Err(match held {
                    Some(addr) if !answering => format!("{addr} was still in use {secs} seconds after {who} stopped answering"),
                    _ => format!("{who} was still answering after {secs} seconds"),
                });
            }
        }
        Step::Move { from, to } => {
            if !sys.exists(from) {
                return Ok(());
            }
            let to = free_name(to, sys);
            sys.rename(from, &to).map_err(|e| format!("could not move {}: {e}", from.display()))?;
            undo.push(Undo::MoveBack { now: to, was: from.clone() });
        }
        Step::Register => {
            sys.register()?;
            undo.push(Undo::Unregister);
        }
        Step::WaitReady { url, secs, log, log_path, target } => {
            // A server that lost a race for the port exits, and KeepAlive only
            // starts it again after launchd's throttle; one the system has not
            // started at all is never started. Either way, asking launchd to
            // start it now costs nothing when it is already running.
            let mut last = None;
            let mut polls = 0;
            let ready = wait(sys, *secs, |sys| {
                last = sys.stats(url);
                if last.as_deref().is_some_and(is_app_answer) {
                    return true;
                }
                polls += 1;
                if last.is_none() && polls % (KICK_SECS * 2) == 0 {
                    let _ = sys.launchctl(&["kickstart", target]);
                }
                false
            });
            if !ready {
                return Err(not_ready(sys, *secs, log, log_path, target, last.is_some()));
            }
        }
        Step::Unregister => {
            sys.unregister().map_err(|e| format!("could not unregister the app's server: {e}"))?;
            undo.push(Undo::Register);
        }
        Step::Return { from, to } => {
            if sys.exists(to) {
                return Err(format!("{} is there again, so the kept copy was not put back over it", to.display()));
            }
            sys.rename(from, to).map_err(|e| format!("could not move {} back: {e}", from.display()))?;
            undo.push(Undo::MoveBack { now: to.clone(), was: from.clone() });
        }
        Step::Bootstrap { domain, target, plist, free } => {
            if sys.loaded(target) {
                // Already there (a half-done move back); WaitOld checks it answers.
                return Ok(());
            }
            if let Err(e) = bootstrap(sys, domain, target, plist, free) {
                return Err(format!("the Terminal install would not start: {e}"));
            }
            undo.push(Undo::Bootout { target: target.clone() });
        }
        Step::WaitOld { url, secs, log } => {
            if !wait(sys, *secs, |sys| sys.stats(url).is_some_and(|b| !is_app_answer(&b))) {
                return Err(format!("the Terminal install did not answer within {secs} seconds (its log is {log})"));
            }
        }
    }
    Ok(())
}

/// Polls every half second for up to `secs`.
fn wait(sys: &mut dyn Sys, secs: u32, mut done: impl FnMut(&mut dyn Sys) -> bool) -> bool {
    for _ in 0..=secs * 2 {
        if done(sys) {
            return true;
        }
        sys.pause();
    }
    false
}

/// Starts the old service from `plist`: once nothing holds its port (the
/// app's server may still be letting go of it, and the old one would exit on
/// a port in use), and again if launchd refuses the first time, which it does
/// with "Input/output error" while a service of the same name is still being
/// taken down.
fn bootstrap(sys: &mut dyn Sys, domain: &str, target: &str, plist: &Path, free: &[String]) -> Result<(), String> {
    wait(sys, STOP_SECS, |sys| free.iter().all(|a| !sys.listening(a)));
    let p = plist.display().to_string();
    let mut last = String::new();
    for _ in 0..3 {
        let res = sys.launchctl(&["bootstrap", domain, &p]);
        if sys.loaded(target) {
            return Ok(());
        }
        last = res.err().unwrap_or_else(|| "it is not loaded".into());
        sys.pause();
        sys.pause();
    }
    Err(last)
}

/// Why the app's server is not answering, as precisely as can be told.
fn not_ready(sys: &mut dyn Sys, secs: u32, log: &str, log_path: &Path, target: &str, something_answers: bool) -> String {
    if something_answers {
        return "another kunai is answering on kunai's port, so the one inside the app could not start there".into();
    }
    if !sys.loaded(target) {
        return "macOS did not start kunai inside the app (it is not among its background items yet). If kunai is switched off in System Settings > General > Login Items, switch it on".into();
    }
    let tail = sys.read(log_path).and_then(|b| {
        let s = String::from_utf8_lossy(&b[b.len().saturating_sub(4096)..]).into_owned();
        s.lines().rev().map(str::trim).find(|l| !l.is_empty()).map(str::to_string)
    });
    match tail {
        Some(line) => format!("kunai did not start from the app within {secs} seconds (its log is {log}, and ends: {line})"),
        None => format!("kunai did not start from the app within {secs} seconds (its log is {log})"),
    }
}

/// `to`, or `to.1`, `to.2`... when an earlier handover already left one.
fn free_name(to: &Path, sys: &mut dyn Sys) -> PathBuf {
    if !sys.exists(to) {
        return to.to_path_buf();
    }
    (1..).map(|n| PathBuf::from(format!("{}.{n}", to.display()))).find(|p| !sys.exists(p)).expect("an unbounded range ends somewhere free")
}

fn rollback(undo: Vec<Undo>, sys: &mut dyn Sys) -> Vec<String> {
    let mut failed = Vec::new();
    for u in undo.into_iter().rev() {
        let res = match &u {
            Undo::Unregister => sys.unregister().map_err(|e| format!("could not unregister the app's server: {e}")),
            Undo::Register => sys.register().map_err(|e| format!("could not start the app's server again: {e}")),
            Undo::Bootout { target } => {
                sys.launchctl(&["bootout", target]).map_err(|e| format!("could not stop the Terminal install (launchctl bootout {target}): {e}"))
            }
            Undo::MoveBack { now, was } => {
                sys.rename(now, was).map_err(|e| format!("could not move {} back to {}: {e}", now.display(), was.display()))
            }
            // Still loaded: it never stopped, so there is nothing to start.
            Undo::Bootstrap { target, .. } if sys.loaded(target) => Ok(()),
            Undo::Bootstrap { domain, target, plist, free } => bootstrap(sys, domain, target, plist, free)
                .map_err(|e| format!("could not restart the old server (launchctl bootstrap {domain} {}): {e}", plist.display())),
            Undo::Restore { path, prior: Some(b) } => sys.write(path, b).map_err(|e| format!("could not restore {}: {e}", path.display())),
            Undo::Restore { path, prior: None } => sys.remove(path).map_err(|e| format!("could not remove {}: {e}", path.display())),
        };
        if let Err(e) = res {
            failed.push(e);
        }
    }
    failed
}

#[cfg(all(test, unix))]
#[path = "handover_tests.rs"]
mod tests;
