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
    pauses: u32,
}

const OLD: &str = "gui/501/com.kunai.agent";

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
        }
    }

    fn has(&self, p: &str) -> bool {
        self.files.contains_key(Path::new(p))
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
                self.loaded.remove(OLD);
                self.old_running = false;
                if self.bootout_noisy { Err("Boot-out failed: 5: Input/output error".into()) } else { Ok(()) }
            }
            ["bootstrap", ..] if self.bootstrap_fails => Err("Bootstrap failed: 5: Input/output error".into()),
            ["bootstrap", "gui/501", p] if self.files.contains_key(Path::new(p)) && self.has("/Users/me/.local/bin/kunai") => {
                self.loaded.insert(OLD.into());
                self.old_running = true;
                Ok(())
            }
            _ => Err("not found".into()),
        }
    }
    fn loaded(&mut self, target: &str) -> bool {
        self.loaded.contains(target)
    }
    fn register(&mut self) -> Result<(), String> {
        self.calls.push("register".into());
        if self.register_fails {
            return Err("the system refused".into());
        }
        self.ours = true;
        Ok(())
    }
    fn unregister(&mut self) -> Result<(), String> {
        self.calls.push("unregister".into());
        self.ours = false;
        Ok(())
    }
    fn stats(&mut self, _url: &str) -> Option<String> {
        if self.old_running {
            Some(r#"{"kunai_version":"v1"}"#.into())
        } else if self.ours && self.ours_answers {
            Some(r#"{"kunai_version":"v2","updated_by":"app"}"#.into())
        } else {
            None
        }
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
            "wait up to 15s for http://127.0.0.1:8443/api/stats to stop answering",
            "mv /Users/me/.local/bin/kunai /Users/me/.kunai/old-server/kunai",
            "mv /Users/me/Library/LaunchAgents/com.kunai.agent.plist /Users/me/.kunai/old-server/com.kunai.agent.plist",
            "register dev.kunai.server (the app's background agent) and start it",
            "wait up to 30s for http://127.0.0.1:8443/api/stats to answer as the app's server",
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
    assert!(!steps.iter().any(|s| matches!(s, Step::Bootout { .. } | Step::WaitStopped { .. })));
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
    assert!(err.why.contains("30 seconds") && err.why.contains("~/.kunai/kunai.log"), "{}", err.why);
    assert!(err.undo_failed.is_empty(), "{:?}", err.undo_failed);
    // Waited the whole 30 seconds, no longer.
    assert_eq!(m.pauses, 61);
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
            "wait up to 15s for http://127.0.0.1:8443/api/stats to stop answering",
            "mv /Users/me/.kunai/old-server/com.kunai.agent.plist /Users/me/Library/LaunchAgents/com.kunai.agent.plist",
            "mv /Users/me/.kunai/old-server/kunai /Users/me/.local/bin/kunai",
            "launchctl bootstrap gui/501 /Users/me/Library/LaunchAgents/com.kunai.agent.plist",
            "wait up to 30s for http://127.0.0.1:8443/api/stats to answer as the Terminal install",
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
