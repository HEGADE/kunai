use super::*;
use crate::local::legacy::tests::tailnet;
use crate::local::test_paths;
use std::collections::{BTreeMap, BTreeSet};

/// A Mac in memory: files, launchd's loaded services, the two servers.
struct Fake {
    files: BTreeMap<PathBuf, Vec<u8>>,
    loaded: BTreeSet<String>,
    old_running: bool,
    ours: bool,
    /// Whether the app's server answers once registered.
    ours_answers: bool,
    register_fails: bool,
    /// bootout reports an error but does it anyway.
    bootout_noisy: bool,
    /// bootout does nothing at all.
    bootout_stuck: bool,
    /// bootstrap of the old service is refused.
    bootstrap_fails: bool,
    calls: Vec<String>,
    /// Half-seconds waited: the fake's clock.
    pauses: u32,
    // The lags a real Mac has, in half-seconds, all zero by default.
    /// launchd still lists the old service this long after bootout returns.
    unload_lag: u32,
    /// The old process holds its port this long after it stops answering.
    port_lag: u32,
    /// The app's server takes this long to answer after it starts.
    ours_slow: u32,
    /// The app's server crashes on its first start, whatever the port.
    ours_first_start_crashes: bool,
    /// The app's server holds the port this long after it is unregistered.
    ours_port_lag: u32,
    bootout_at: Option<u32>,
    unregistered_at: Option<u32>,
    /// When the app's server last started, and whether that start got the port.
    ours_started: Option<(u32, bool)>,
    ours_starts: u32,
    /// A bootstrap of the old service was attempted while a port was held.
    bootstrapped_while_held: bool,
}

const OLD: &str = "gui/501/com.kunai.agent";
const OURS: &str = "gui/501/dev.kunai.server";
/// launchd's throttle on restarting a service that exited, in half-seconds.
const THROTTLE: u32 = 20;

impl Fake {
    fn mac() -> Fake {
        let mut files = BTreeMap::new();
        files.insert(PathBuf::from("/Users/me/.local/bin/kunai"), b"old binary".to_vec());
        files.insert(PathBuf::from("/Users/me/Library/LaunchAgents/com.kunai.agent.plist"), b"old plist".to_vec());
        files.insert(PathBuf::from("/Users/me/.kunai/push/vapid.json"), b"keys".to_vec());
        Fake {
            files,
            loaded: [OLD.to_string()].into(),
            old_running: true,
            ours: false,
            ours_answers: true,
            register_fails: false,
            bootout_noisy: false,
            bootout_stuck: false,
            bootstrap_fails: false,
            calls: Vec::new(),
            pauses: 0,
            unload_lag: 0,
            port_lag: 0,
            ours_slow: 0,
            ours_first_start_crashes: false,
            ours_port_lag: 0,
            bootout_at: None,
            unregistered_at: None,
            ours_started: None,
            ours_starts: 0,
            bootstrapped_while_held: false,
        }
    }

    fn has(&self, p: &str) -> bool {
        self.files.contains_key(Path::new(p))
    }

    /// The old process holds the port: running, or still on its way out.
    fn old_holds_port(&self) -> bool {
        self.old_running || self.bootout_at.is_some_and(|t| self.pauses < t + self.port_lag)
    }

    fn ours_lingers(&self) -> bool {
        !self.ours && self.unregistered_at.is_some_and(|t| self.pauses < t + self.ours_port_lag)
    }

    /// Starts the app's server: it gets the port only if nothing holds it.
    fn start_ours(&mut self) {
        self.ours_starts += 1;
        let crashed = self.ours_first_start_crashes && self.ours_starts == 1;
        self.ours_started = Some((self.pauses, !self.old_holds_port() && !crashed));
    }

    /// launchd's KeepAlive: a start that failed is tried again after the throttle.
    fn keep_alive(&mut self) {
        if let (true, Some((at, false))) = (self.ours, self.ours_started)
            && self.pauses >= at + THROTTLE
        {
            self.start_ours();
        }
    }

    fn ours_answers_now(&mut self) -> bool {
        self.keep_alive();
        self.ours && self.ours_answers && self.ours_started.is_some_and(|(at, ok)| ok && self.pauses >= at + self.ours_slow)
    }
}

impl Sys for Fake {
    fn read(&mut self, p: &Path) -> Option<Vec<u8>> {
        self.files.get(p).cloned()
    }
    fn write(&mut self, p: &Path, body: &[u8]) -> Result<(), String> {
        self.calls.push(format!("write {}", p.display()));
        self.files.insert(p.to_path_buf(), body.to_vec());
        Ok(())
    }
    fn remove(&mut self, p: &Path) -> Result<(), String> {
        self.calls.push(format!("rm {}", p.display()));
        self.files.remove(p).map(|_| ()).ok_or_else(|| "no such file".into())
    }
    fn exists(&mut self, p: &Path) -> bool {
        self.files.contains_key(p)
    }
    fn rename(&mut self, from: &Path, to: &Path) -> Result<(), String> {
        self.calls.push(format!("mv {} {}", from.display(), to.display()));
        let b = self.files.remove(from).ok_or("no such file")?;
        self.files.insert(to.to_path_buf(), b);
        Ok(())
    }
    fn launchctl(&mut self, args: &[&str]) -> Result<(), String> {
        self.calls.push(format!("launchctl {}", args.join(" ")));
        match args {
            ["bootout", t] if *t == OLD => {
                if self.bootout_stuck {
                    return Err("Boot-out failed: 5: Input/output error".into());
                }
                if !self.loaded.contains(OLD) {
                    return Err("Boot-out failed: 3: No such process".into());
                }
                if self.bootout_at.is_none() {
                    self.bootout_at = Some(self.pauses);
                }
                if self.unload_lag == 0 {
                    self.loaded.remove(OLD);
                }
                self.old_running = false;
                if self.bootout_noisy { Err("Boot-out failed: 5: Input/output error".into()) } else { Ok(()) }
            }
            ["bootstrap", ..] if self.bootstrap_fails => Err("Bootstrap failed: 5: Input/output error".into()),
            ["bootstrap", "gui/501", p] if self.files.contains_key(Path::new(p)) && self.has("/Users/me/.local/bin/kunai") => {
                if self.ours_answers_now() || self.ours_lingers() {
                    self.bootstrapped_while_held = true;
                }
                self.loaded.insert(OLD.into());
                self.old_running = true;
                self.bootout_at = None;
                Ok(())
            }
            // Without -k, launchd starts a service that is not running and
            // leaves one that is alone.
            ["kickstart", t] if *t == OURS && self.ours => {
                if !self.ours_started.is_some_and(|(_, ok)| ok) {
                    self.start_ours();
                }
                Ok(())
            }
            _ => Err("not found".into()),
        }
    }
    fn loaded(&mut self, target: &str) -> bool {
        if target == OLD
            && let Some(t) = self.bootout_at
            && self.pauses >= t + self.unload_lag
        {
            self.loaded.remove(OLD);
        }
        if target == OURS {
            return self.ours;
        }
        self.loaded.contains(target)
    }
    fn register(&mut self) -> Result<(), String> {
        self.calls.push("register".into());
        if self.register_fails {
            return Err("the system refused".into());
        }
        self.ours = true;
        self.unregistered_at = None;
        self.start_ours();
        Ok(())
    }
    fn unregister(&mut self) -> Result<(), String> {
        self.calls.push("unregister".into());
        if self.ours {
            self.unregistered_at = Some(self.pauses);
        }
        self.ours = false;
        self.ours_started = None;
        Ok(())
    }
    fn stats(&mut self, _url: &str) -> Option<String> {
        if self.old_running {
            Some(r#"{"kunai_version":"v1"}"#.into())
        } else if self.ours_answers_now() {
            Some(r#"{"kunai_version":"v2","updated_by":"app"}"#.into())
        } else {
            None
        }
    }
    fn listening(&mut self, _addr: &str) -> bool {
        self.old_holds_port() || self.ours_answers_now() || self.ours_lingers()
    }
    fn pause(&mut self) {
        self.pauses += 1;
    }
}

fn plan() -> Vec<Step> {
    handover_plan(&tailnet(), true, &test_paths())
}

#[test]
fn the_plan_is_the_order_the_owner_decided() {
    let lines: Vec<String> = plan().iter().map(Step::describe).collect();
    assert_eq!(
        lines,
        [
            "write /Users/me/.kunai/server.json",
            "launchctl bootout gui/501/com.kunai.agent",
            "wait up to 30s for http://127.0.0.1:8443/api/stats to stop answering and 127.0.0.1:8443, 100.64.0.9:8443 to be free",
            "mv /Users/me/.local/bin/kunai /Users/me/.kunai/old-server/kunai",
            "mv /Users/me/Library/LaunchAgents/com.kunai.agent.plist /Users/me/.kunai/old-server/com.kunai.agent.plist",
            "register dev.kunai.server (the app's background agent) and start it",
            "wait up to 90s for http://127.0.0.1:8443/api/stats to answer as the app's server",
        ]
    );
    let phases: Vec<Phase> = plan().iter().map(Step::phase).collect();
    assert!(phases.windows(2).all(|w| w[0] <= w[1]), "phases only move forward");
}

#[test]
fn the_options_file_carries_the_old_service() {
    let Step::WriteOptions { json, .. } = &plan()[0] else { panic!() };
    let o: ServerOptions = serde_json::from_str(json).unwrap();
    assert_eq!(o, tailnet().carried(&test_paths()));
}

#[test]
fn a_service_that_is_not_loaded_is_not_stopped_or_restarted() {
    let steps = handover_plan(&tailnet(), false, &test_paths());
    assert!(!steps.iter().any(|s| matches!(s, Step::Bootout { .. })));
    // But its port is still looked at: launchd not knowing a server is not
    // the same as no server holding the port.
    assert!(steps.iter().any(|s| matches!(s, Step::WaitStopped { .. })));
    let mut m = Fake::mac();
    m.loaded.clear();
    m.old_running = false;
    run(&steps, &mut m, |_| {}).unwrap();
    assert!(m.ours);
    assert!(!m.calls.iter().any(|c| c.starts_with("launchctl bootout") || c.starts_with("launchctl bootstrap")));
}

// The races a real Mac has, each of which a first attempt can lose and a
// second win: what made a move fail twice and then work with nothing changed.

#[test]
fn a_bootout_launchd_is_slow_to_finish_is_waited_out_not_called_stuck() {
    let mut m = Fake::mac();
    m.unload_lag = 6;
    run(&plan(), &mut m, |_| {}).unwrap();
    assert!(m.ours && !m.loaded.contains(OLD));
}

#[test]
fn ours_starts_only_once_the_old_server_has_let_go_of_the_port() {
    let mut m = Fake::mac();
    // Stops answering at once, holds the port for four more seconds.
    m.port_lag = 8;
    run(&plan(), &mut m, |_| {}).unwrap();
    assert_eq!(m.ours_starts, 1, "started once, into a free port");
    assert!(m.ours_started.is_some_and(|(_, ok)| ok));
    assert!(m.pauses >= 8);
}

#[test]
fn a_first_start_that_crashed_is_started_again_not_left_to_the_throttle() {
    let mut m = Fake::mac();
    m.ours_first_start_crashes = true;
    m.ours_slow = 2;
    run(&plan(), &mut m, |_| {}).unwrap();
    assert!(m.calls.iter().any(|c| c == "launchctl kickstart gui/501/dev.kunai.server"), "{:?}", m.calls);
    assert!(m.ours_starts >= 2);
}

#[test]
fn a_slow_first_start_is_given_a_minute() {
    let mut m = Fake::mac();
    // Forty seconds: past the 30 the move used to allow.
    m.ours_slow = 80;
    run(&plan(), &mut m, |_| {}).unwrap();
    assert!(m.ours && !m.old_running);
}

#[test]
fn a_rollback_starts_the_old_server_only_once_ours_has_let_go() {
    let mut m = Fake::mac();
    m.ours_answers = false;
    m.ours_port_lag = 6;
    let err = run(&plan(), &mut m, |_| {}).unwrap_err();
    assert!(err.undo_failed.is_empty(), "{:?}", err.undo_failed);
    assert!(!m.bootstrapped_while_held, "the old server was started into a port still held");
    assert!(m.old_running && m.loaded.contains(OLD));
}

#[test]
fn a_bootout_that_reported_an_error_still_gets_the_old_server_back_on_a_rollback() {
    // launchd says no and takes the service down anyway: the rollback must
    // not leave kunai stopped behind a sheet that says it runs from the
    // Terminal as before.
    let mut m = Fake::mac();
    m.ours_answers = false;
    m.bootout_noisy = true;
    let err = run(&plan(), &mut m, |_| {}).unwrap_err();
    assert!(err.undo_failed.is_empty(), "{:?}", err.undo_failed);
    assert!(m.old_running && m.loaded.contains(OLD));
}

#[test]
fn a_rollback_never_starts_a_service_that_is_still_loaded() {
    let mut m = Fake::mac();
    m.bootout_stuck = true;
    let err = run(&plan(), &mut m, |_| {}).unwrap_err();
    assert!(err.undo_failed.is_empty(), "{:?}", err.undo_failed);
    assert!(!m.calls.iter().any(|c| c.starts_with("launchctl bootstrap")));
}

#[test]
fn the_move_can_be_run_again_after_any_failure() {
    let mut m = Fake::mac();
    m.ours_answers = false;
    run(&plan(), &mut m, |_| {}).unwrap_err();
    m.ours_answers = true;
    run(&plan(), &mut m, |_| {}).unwrap();
    assert!(m.ours && !m.old_running);
    assert!(m.has("/Users/me/.kunai/old-server/kunai") && !m.has("/Users/me/.kunai/old-server/kunai.1"), "one kept copy, not two");
}

#[test]
fn a_move_whose_rollback_could_not_restart_the_old_server_is_finished_by_running_it_again() {
    // The old service file is back but nothing is loaded: the launch check
    // offers the move again with nothing to stop.
    let mut m = Fake::mac();
    m.ours_answers = false;
    m.bootstrap_fails = true;
    let err = run(&plan(), &mut m, |_| {}).unwrap_err();
    assert!(!err.undo_failed.is_empty());
    assert!(!m.loaded.contains(OLD) && !m.old_running);
    m.ours_answers = true;
    m.bootstrap_fails = false;
    run(&handover_plan(&tailnet(), false, &test_paths()), &mut m, |_| {}).unwrap();
    assert!(m.ours);
}

#[test]
fn a_move_that_already_finished_is_not_undone_by_running_it_again() {
    // The app's server answering and the old service file back in place
    // (install.sh run again, say): ours answering is not waited out.
    let mut m = moved_in();
    m.files.insert(PathBuf::from("/Users/me/Library/LaunchAgents/com.kunai.agent.plist"), b"old plist".to_vec());
    m.files.insert(PathBuf::from("/Users/me/.local/bin/kunai"), b"old binary".to_vec());
    run(&handover_plan(&tailnet(), false, &test_paths()), &mut m, |_| {}).unwrap();
    assert!(m.ours && !m.old_running);
    assert!(m.pauses < 10, "waited {} half-seconds on its own server", m.pauses);
}

#[test]
fn a_server_that_never_starts_says_what_its_log_last_said() {
    let mut m = Fake::mac();
    m.ours_answers = false;
    m.files.insert(PathBuf::from("/Users/me/.kunai/kunai.log"), b"older\nserver: load TLS cert: open x.crt: no such file\n\n".to_vec());
    let err = run(&plan(), &mut m, |_| {}).unwrap_err();
    assert!(err.why.ends_with("ends: server: load TLS cert: open x.crt: no such file)"), "{}", err.why);
}

#[test]
fn every_kunai_address_is_waited_on() {
    assert_eq!(bound(Some("100.64.0.9:8443")), ["127.0.0.1:8443", "100.64.0.9:8443"]);
    assert_eq!(bound(Some("127.0.0.1:9443")), ["127.0.0.1:9443"]);
    assert_eq!(bound(Some("0.0.0.0:8443")), ["127.0.0.1:8443"]);
    assert_eq!(bound(None), ["127.0.0.1:8443"]);
}

#[test]
fn a_handover_that_works() {
    let mut m = Fake::mac();
    let mut seen = Vec::new();
    run(&plan(), &mut m, |i| seen.push(i)).unwrap();
    assert_eq!(seen, (0..plan().len()).collect::<Vec<_>>());
    assert!(m.ours && !m.old_running && !m.loaded.contains(OLD));
    // Kept, not deleted; the data untouched.
    assert!(m.has("/Users/me/.kunai/old-server/kunai"));
    assert!(m.has("/Users/me/.kunai/old-server/com.kunai.agent.plist"));
    assert!(!m.has("/Users/me/.local/bin/kunai"));
    assert!(!m.has("/Users/me/Library/LaunchAgents/com.kunai.agent.plist"));
    assert_eq!(m.files[Path::new("/Users/me/.kunai/push/vapid.json")], b"keys");
    assert!(m.has("/Users/me/.kunai/server.json"));
}

#[test]
fn a_new_server_that_never_answers_puts_everything_back() {
    let mut m = Fake::mac();
    m.ours_answers = false;
    let err = run(&plan(), &mut m, |_| {}).unwrap_err();
    assert_eq!(err.step, plan().len() - 1);
    assert!(err.why.contains("90 seconds") && err.why.contains("~/.kunai/kunai.log"), "{}", err.why);
    assert!(err.undo_failed.is_empty(), "{:?}", err.undo_failed);
    // Waited the whole 90 seconds, no longer.
    assert_eq!(m.pauses, READY_SECS * 2 + 1);
    // Undone last first: ours off, files back, the old service running, no options file.
    let tail: Vec<&str> = m.calls.iter().rev().take(5).rev().map(String::as_str).collect();
    assert_eq!(
        tail,
        [
            "unregister",
            "mv /Users/me/.kunai/old-server/com.kunai.agent.plist /Users/me/Library/LaunchAgents/com.kunai.agent.plist",
            "mv /Users/me/.kunai/old-server/kunai /Users/me/.local/bin/kunai",
            "launchctl bootstrap gui/501 /Users/me/Library/LaunchAgents/com.kunai.agent.plist",
            "rm /Users/me/.kunai/server.json",
        ]
    );
    assert!(!m.ours && m.old_running && m.loaded.contains(OLD));
    assert!(m.has("/Users/me/.local/bin/kunai") && m.has("/Users/me/Library/LaunchAgents/com.kunai.agent.plist"));
    assert!(!m.has("/Users/me/.kunai/server.json"));
}

#[test]
fn a_refused_registration_puts_everything_back() {
    let mut m = Fake::mac();
    m.register_fails = true;
    let err = run(&plan(), &mut m, |_| {}).unwrap_err();
    assert_eq!(plan()[err.step], Step::Register);
    assert_eq!(err.why, "the system refused");
    assert!(err.undo_failed.is_empty());
    assert!(!m.calls.contains(&"unregister".to_string()), "nothing to unregister");
    assert!(m.old_running && m.has("/Users/me/.local/bin/kunai"));
}

#[test]
fn an_options_file_already_there_is_restored_not_removed() {
    let mut m = Fake::mac();
    m.files.insert(PathBuf::from("/Users/me/.kunai/server.json"), b"{\"args\":[]}".to_vec());
    m.ours_answers = false;
    run(&plan(), &mut m, |_| {}).unwrap_err();
    assert_eq!(m.files[Path::new("/Users/me/.kunai/server.json")], b"{\"args\":[]}");
}

#[test]
fn a_noisy_bootout_that_worked_carries_on() {
    let mut m = Fake::mac();
    m.bootout_noisy = true;
    run(&plan(), &mut m, |_| {}).unwrap();
    assert!(m.ours);
}

#[test]
fn a_bootout_that_did_nothing_stops_before_touching_a_file() {
    let mut m = Fake::mac();
    m.bootout_stuck = true;
    let err = run(&plan(), &mut m, |_| {}).unwrap_err();
    assert_eq!(err.step, 1);
    assert!(err.why.contains("would not stop"), "{}", err.why);
    assert!(m.old_running && m.has("/Users/me/.local/bin/kunai"));
    assert!(!m.calls.iter().any(|c| c.starts_with("launchctl bootstrap")), "it never stopped, so it is not started again");
    assert!(!m.has("/Users/me/.kunai/server.json"));
}

#[test]
fn an_earlier_old_copy_is_kept_beside_the_new_one() {
    let mut m = Fake::mac();
    m.files.insert(PathBuf::from("/Users/me/.kunai/old-server/kunai"), b"older".to_vec());
    run(&plan(), &mut m, |_| {}).unwrap();
    assert_eq!(m.files[Path::new("/Users/me/.kunai/old-server/kunai")], b"older");
    assert_eq!(m.files[Path::new("/Users/me/.kunai/old-server/kunai.1")], b"old binary");
}

#[test]
fn a_missing_old_binary_is_not_an_error() {
    let mut m = Fake::mac();
    m.files.remove(Path::new("/Users/me/.local/bin/kunai"));
    run(&plan(), &mut m, |_| {}).unwrap();
    assert!(m.ours);
}

#[test]
fn a_first_install_writes_its_options_unless_there_are_some() {
    let p = test_paths();
    let new = crate::local::options::fresh(&p, None);
    let steps = fresh_plan(&p, None, &new);
    assert!(matches!(&steps[0], Step::WriteOptions { .. }));
    assert_eq!(steps[1], Step::Register);
    let mut kept = new.clone();
    kept.args = vec!["-addr".into(), "127.0.0.1:9443".into()];
    let steps = fresh_plan(&p, Some(&kept), &new);
    assert_eq!(steps[0], Step::Register);
    assert!(matches!(&steps[1], Step::WaitReady { url, .. } if url == "http://127.0.0.1:9443/api/stats"));
}

#[test]
fn a_first_install_that_fails_leaves_nothing_behind() {
    let p = test_paths();
    let mut m = Fake::mac();
    m.old_running = false;
    m.ours_answers = false;
    let new = crate::local::options::fresh(&p, None);
    run(&fresh_plan(&p, None, &new), &mut m, |_| {}).unwrap_err();
    assert!(!m.ours);
    assert!(!m.has("/Users/me/.kunai/server.json"));
}

#[test]
fn only_the_apps_server_counts_as_ready() {
    assert!(is_app_answer(r#"{"kunai_version":"x","updated_by":"app","kunai_uptime_sec":1}"#));
    assert!(!is_app_answer(r#"{"kunai_version":"x"}"#));
}

/// What a handover that worked left in the old-server folder.
fn kept() -> Kept {
    Kept {
        old: tailnet(),
        plist: PathBuf::from("/Users/me/.kunai/old-server/com.kunai.agent.plist"),
        bin: PathBuf::from("/Users/me/.kunai/old-server/kunai"),
    }
}

/// A Mac that has moved kunai into the app.
fn moved_in() -> Fake {
    let mut m = Fake::mac();
    run(&plan(), &mut m, |_| {}).unwrap();
    m.calls.clear();
    m
}

#[test]
fn the_move_back_plan_is_the_handover_reversed() {
    let lines: Vec<String> = back_plan(&kept(), &test_paths()).iter().map(Step::describe).collect();
    assert_eq!(
        lines,
        [
            "unregister dev.kunai.server (the app's background agent)",
            "wait up to 30s for http://127.0.0.1:8443/api/stats to stop answering and 127.0.0.1:8443, 100.64.0.9:8443 to be free",
            "mv /Users/me/.kunai/old-server/com.kunai.agent.plist /Users/me/Library/LaunchAgents/com.kunai.agent.plist",
            "mv /Users/me/.kunai/old-server/kunai /Users/me/.local/bin/kunai",
            "launchctl bootstrap gui/501 /Users/me/Library/LaunchAgents/com.kunai.agent.plist",
            "wait up to 90s for http://127.0.0.1:8443/api/stats to answer as the Terminal install",
        ]
    );
    let phases: Vec<Phase> = back_plan(&kept(), &test_paths()).iter().map(Step::phase).collect();
    assert!(phases.windows(2).all(|w| w[0] <= w[1]), "phases only move forward");
}

#[test]
fn moving_back_puts_the_terminal_install_back() {
    let mut m = moved_in();
    run(&back_plan(&kept(), &test_paths()), &mut m, |_| {}).unwrap();
    assert!(!m.ours && m.old_running && m.loaded.contains(OLD));
    assert!(m.has("/Users/me/.local/bin/kunai") && m.has("/Users/me/Library/LaunchAgents/com.kunai.agent.plist"));
    assert!(!m.has("/Users/me/.kunai/old-server/kunai") && !m.has("/Users/me/.kunai/old-server/com.kunai.agent.plist"));
    assert_eq!(m.files[Path::new("/Users/me/.kunai/push/vapid.json")], b"keys");
    // And it can move in again, the same way as the first time.
    run(&plan(), &mut m, |_| {}).unwrap();
    assert!(m.ours && !m.old_running);
}

#[test]
fn a_move_back_never_replaces_something_installed_since() {
    let mut m = moved_in();
    m.files.insert(PathBuf::from("/Users/me/Library/LaunchAgents/com.kunai.agent.plist"), b"a new install".to_vec());
    let err = run(&back_plan(&kept(), &test_paths()), &mut m, |_| {}).unwrap_err();
    assert!(err.why.contains("is there again"), "{}", err.why);
    assert!(err.undo_failed.is_empty(), "{:?}", err.undo_failed);
    // The app's server is back, nothing was moved, the new file is untouched.
    assert!(m.ours);
    assert_eq!(m.files[Path::new("/Users/me/Library/LaunchAgents/com.kunai.agent.plist")], b"a new install");
    assert!(m.has("/Users/me/.kunai/old-server/kunai"));
}

#[test]
fn a_move_back_the_system_refuses_puts_the_app_back() {
    let mut m = moved_in();
    m.bootstrap_fails = true;
    let err = run(&back_plan(&kept(), &test_paths()), &mut m, |_| {}).unwrap_err();
    assert!(err.why.contains("would not start"), "{}", err.why);
    assert!(err.undo_failed.is_empty(), "{:?}", err.undo_failed);
    assert!(m.ours && !m.old_running);
    assert!(m.has("/Users/me/.kunai/old-server/kunai") && m.has("/Users/me/.kunai/old-server/com.kunai.agent.plist"));
    assert!(!m.has("/Users/me/.local/bin/kunai"));
    assert_eq!(m.calls.last().map(String::as_str), Some("register"));
}

#[test]
fn the_newest_kept_copy_is_the_one_with_the_highest_number() {
    let have = ["/k/kunai", "/k/kunai.1", "/k/kunai.2"];
    let has = |p: &Path| have.iter().any(|h| Path::new(h) == p);
    assert_eq!(newest(Path::new("/k/kunai"), has), Some(PathBuf::from("/k/kunai.2")));
    assert_eq!(newest(Path::new("/k/other"), has), None);
    let only_numbered = |p: &Path| p == Path::new("/k/kunai.1");
    assert_eq!(newest(Path::new("/k/kunai"), only_numbered), Some(PathBuf::from("/k/kunai.1")));
}
