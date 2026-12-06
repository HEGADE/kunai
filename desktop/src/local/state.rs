// What the app finds on launch, and what it does about it. The looking is
// system.rs; the deciding is here, from plain values, so every case is a test.

use super::Paths;
use super::legacy::Legacy;

/// The app's own agent, as the system reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ours {
    NotRegistered,
    /// Registered and allowed to run.
    Enabled,
    /// Registered, but switched off in System Settings > Login Items.
    RequiresApproval,
}

/// Everything looked at, once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Probe {
    /// Something answers on 127.0.0.1:8443.
    pub answers: bool,
    /// What answered says the app keeps it current: it is the app's server.
    pub answer_is_app: bool,
    pub ours: Ours,
    /// install.sh's stable service file: None when there is none, Err when
    /// there is one that cannot be read.
    pub legacy: Option<Result<Legacy, String>>,
    /// That service is loaded in launchd.
    pub legacy_loaded: bool,
    /// Where `claude` is, if anywhere.
    pub claude: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Situation {
    /// Nothing here: register the app's server and start it.
    Fresh,
    /// The app's server is registered (and answering, or on its way).
    Ours { answering: bool },
    /// Registered but switched off by the person; only they can turn it on.
    NeedsApproval,
    /// An install.sh server: offer to take it over.
    Handover(Legacy),
    /// Something the app does not manage, left exactly as it is.
    LeaveAlone(String),
}

pub fn choose(p: &Probe, paths: &Paths) -> Situation {
    let mut legacy_refusal = None;
    match &p.legacy {
        Some(Ok(l)) => match l.refusal(paths) {
            None => return Situation::Handover(l.clone()),
            Some(why) => legacy_refusal = Some(format!("the server in {} is not taken over: {why}", super::OLD_LABEL)),
        },
        Some(Err(e)) => legacy_refusal = Some(format!("{} could not be read: {e}", super::OLD_LABEL)),
        None => {}
    }
    match p.ours {
        Ours::Enabled => return Situation::Ours { answering: p.answers },
        Ours::RequiresApproval => return Situation::NeedsApproval,
        Ours::NotRegistered => {}
    }
    if let Some(why) = legacy_refusal {
        return Situation::LeaveAlone(why);
    }
    if p.answers {
        let who = if p.answer_is_app { "another copy of the app's server" } else { "a kunai this app did not start" };
        return Situation::LeaveAlone(format!("{who} already answers on port {}", super::PORT));
    }
    Situation::Fresh
}

/// How many sessions are mid-turn or waiting on a person, from their states.
pub fn working<'a>(states: impl IntoIterator<Item = &'a str>) -> usize {
    states.into_iter().filter(|s| matches!(*s, "running" | "awaiting_permission")).count()
}

// Written in a Mac's paths, which is the only place this runs.
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::local::legacy::tests::tailnet;
    use crate::local::test_paths;

    fn probe() -> Probe {
        Probe { answers: false, answer_is_app: false, ours: Ours::NotRegistered, legacy: None, legacy_loaded: false, claude: Some("/x/claude".into()) }
    }

    #[test]
    fn nothing_here_is_a_fresh_install() {
        assert_eq!(choose(&probe(), &test_paths()), Situation::Fresh);
    }

    #[test]
    fn the_apps_own_server_needs_nothing() {
        let p = Probe { ours: Ours::Enabled, answers: true, answer_is_app: true, ..probe() };
        assert_eq!(choose(&p, &test_paths()), Situation::Ours { answering: true });
        let p = Probe { ours: Ours::Enabled, ..probe() };
        assert_eq!(choose(&p, &test_paths()), Situation::Ours { answering: false });
    }

    #[test]
    fn switched_off_is_the_persons_to_turn_on() {
        let p = Probe { ours: Ours::RequiresApproval, ..probe() };
        assert_eq!(choose(&p, &test_paths()), Situation::NeedsApproval);
    }

    #[test]
    fn an_install_sh_server_is_offered_whether_or_not_it_runs() {
        for (answers, loaded) in [(true, true), (false, false), (false, true)] {
            let p = Probe { answers, legacy_loaded: loaded, legacy: Some(Ok(tailnet())), ..probe() };
            assert_eq!(choose(&p, &test_paths()), Situation::Handover(tailnet()));
        }
        // Even beside a registered agent of ours: the old one would fight it for the port.
        let p = Probe { ours: Ours::Enabled, legacy: Some(Ok(tailnet())), ..probe() };
        assert!(matches!(choose(&p, &test_paths()), Situation::Handover(_)));
    }

    #[test]
    fn something_else_on_the_port_is_left_alone() {
        let p = Probe { answers: true, ..probe() };
        assert!(matches!(choose(&p, &test_paths()), Situation::LeaveAlone(_)));
        let p = Probe { answers: true, answer_is_app: true, ..probe() };
        assert!(matches!(choose(&p, &test_paths()), Situation::LeaveAlone(_)));
    }

    #[test]
    fn a_service_file_it_cannot_take_is_left_alone() {
        let mut nightly = tailnet();
        nightly.program = "/Users/me/.local/bin/kunai-nightly".into();
        let p = Probe { legacy: Some(Ok(nightly)), ..probe() };
        assert!(matches!(choose(&p, &test_paths()), Situation::LeaveAlone(w) if w.contains("nightly")));
        let p = Probe { legacy: Some(Err("bad".into())), ..probe() };
        assert!(matches!(choose(&p, &test_paths()), Situation::LeaveAlone(_)));
        // Not registering a second server beside it either, even with nothing answering.
        let p = Probe { legacy: Some(Err("bad".into())), answers: false, ..probe() };
        assert_ne!(choose(&p, &test_paths()), Situation::Fresh);
    }

    #[test]
    fn counts_what_is_working() {
        assert_eq!(working(["idle", "running", "awaiting_permission", "starting", "running"]), 3);
        assert_eq!(working([]), 0);
    }
}
