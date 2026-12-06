// Taking over an install.sh server, and starting a first one: each a list of
// steps worked through in order, every step that changed something leaving a
// note of how to undo it, so a failure anywhere puts back exactly what was
// done, last first.
//
// The handover, in order:
//   1. write ~/.kunai/server.json with the old service's options carried over
//   2. launchctl bootout the old service: stops it AND unregisters it, which
//      KeepAlive needs (killing the process only gets it restarted)
//   3. wait for the old server to stop answering
//   4. move (never delete) its binary and its service file to
//      ~/.kunai/old-server/
//   5. register and start the app's server, with those options
//   6. wait up to 30s for it to answer /api/stats as the app's server
// and if anything fails: unregister ours, move the files back, bootstrap the
// old service, restore the options file, and say why.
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

/// How long the new server has to answer, and the old one to stop.
pub const READY_SECS: u32 = 30;
pub const STOP_SECS: u32 = 15;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    WriteOptions { path: PathBuf, json: String },
    Bootout { domain: String, target: String, plist: PathBuf },
    WaitStopped { url: String, secs: u32 },
    Move { from: PathBuf, to: PathBuf },
    Register,
    WaitReady { url: String, secs: u32, log: String },
    // Moving back.
    Unregister,
    /// A kept file back where it came from; never over something there now.
    Return { from: PathBuf, to: PathBuf },
    Bootstrap { domain: String, target: String, plist: PathBuf },
    /// The old server answering again (and not the app's).
    WaitOld { url: String, secs: u32, log: String },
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
            Step::WaitStopped { url, secs } => format!("wait up to {secs}s for {url} to stop answering"),
            Step::Move { from, to } => format!("mv {} {}", from.display(), to.display()),
            Step::Register => format!("register {} (the app's background agent) and start it", super::LABEL),
            Step::WaitReady { url, secs, .. } => format!("wait up to {secs}s for {url} to answer as the app's server"),
            Step::Unregister => format!("unregister {} (the app's background agent)", super::LABEL),
            Step::Return { from, to } => format!("mv {} {}", from.display(), to.display()),
            Step::Bootstrap { domain, plist, .. } => format!("launchctl bootstrap {domain} {}", plist.display()),
            Step::WaitOld { url, secs, .. } => format!("wait up to {secs}s for {url} to answer as the Terminal install"),
        }
    }
}

/// The handover's steps. `loaded` is whether the old service is in launchd
/// right now; one that is not has nothing to stop or to start again.
pub fn handover_plan(old: &Legacy, loaded: bool, paths: &Paths) -> Vec<Step> {
    let opts = old.carried(paths);
    let port = port_of(opts.flag("addr"));
    let mut steps = vec![Step::WriteOptions { path: paths.options(), json: opts.to_json() }];
    if loaded {
        steps.push(Step::Bootout { domain: paths.domain(), target: paths.service_target(OLD_LABEL), plist: paths.old_plist() });
        steps.push(Step::WaitStopped { url: stats_url(port), secs: STOP_SECS });
    }
    let old_bin = PathBuf::from(&old.program);
    let name = old_bin.file_name().map(PathBuf::from).unwrap_or_else(|| PathBuf::from("kunai"));
    steps.push(Step::Move { from: old_bin, to: paths.old_dir().join(name) });
    steps.push(Step::Move { from: paths.old_plist(), to: paths.old_dir().join(format!("{OLD_LABEL}.plist")) });
    steps.push(Step::Register);
    steps.push(Step::WaitReady { url: stats_url(port), secs: READY_SECS, log: paths.tilde(Path::new(&opts.log)) });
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
    let log = k.old.carried(paths).log;
    vec![
        Step::Unregister,
        Step::WaitStopped { url: stats_url(port), secs: STOP_SECS },
        Step::Return { from: k.plist.clone(), to: paths.old_plist() },
        Step::Return { from: k.bin.clone(), to: PathBuf::from(&k.old.program) },
        Step::Bootstrap { domain: paths.domain(), target: paths.service_target(OLD_LABEL), plist: paths.old_plist() },
        Step::WaitOld { url: stats_url(port), secs: READY_SECS, log: paths.tilde(Path::new(&log)) },
    ]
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
    steps.push(Step::WaitReady { url: stats_url(port), secs: READY_SECS, log: paths.tilde(Path::new(&used.log)) });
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
    /// Half a second.
    fn pause(&mut self);
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Undo {
    Restore { path: PathBuf, prior: Option<Vec<u8>> },
    MoveBack { now: PathBuf, was: PathBuf },
    Bootstrap { domain: String, plist: PathBuf },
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
        Step::Bootout { domain, target, plist } => {
            // bootout can report an error and still have done it, so what
            // counts is whether the service is gone afterwards.
            let res = sys.launchctl(&["bootout", target]);
            if sys.loaded(target) {
                return Err(format!("the old server would not stop: {}", res.err().unwrap_or_else(|| "it is still loaded".into())));
            }
            undo.push(Undo::Bootstrap { domain: domain.clone(), plist: plist.clone() });
        }
        Step::WaitStopped { url, secs } => {
            if !wait(sys, *secs, |sys| sys.stats(url).is_none()) {
                return Err(format!("the old server was still answering after {secs} seconds"));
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
        Step::WaitReady { url, secs, log } => {
            if !wait(sys, *secs, |sys| sys.stats(url).is_some_and(|b| is_app_answer(&b))) {
                return Err(format!("kunai did not start from the app within {secs} seconds (its log is {log})"));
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
        Step::Bootstrap { domain, target, plist } => {
            let p = plist.display().to_string();
            let res = sys.launchctl(&["bootstrap", domain, &p]);
            if !sys.loaded(target) {
                return Err(format!("the Terminal install would not start: {}", res.err().unwrap_or_else(|| "it is not loaded".into())));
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
            Undo::Bootstrap { domain, plist } => {
                let p = plist.display().to_string();
                sys.launchctl(&["bootstrap", domain, &p]).map_err(|e| format!("could not restart the old server (launchctl bootstrap {domain} {p}): {e}"))
            }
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
