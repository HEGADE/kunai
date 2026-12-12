// The fleet as Settings knows it, and how it fills in.
//
// Settings used to read the registry and then every machine's stats, and
// show nothing until the slowest machine had answered. An offline machine
// answers never, so the page sat on "Reading the fleet..." for the client's
// whole 15s timeout after every restart (measured: 15.02s with one offline
// peer), this machine's pages included, although this machine answers in
// milliseconds. Now each step lands on its own:
//
// - at once: the fleet as it was last seen (`fleet.json` beside the app's
//   settings), or this machine alone on a first run, so this machine's pages
//   render before any request is made;
// - the registry (one local request): the list, each machine keeping what was
//   already known about it, and the hub's own word on whether it answers;
// - each machine's stats, as each answers: an offline one turns offline when
//   its own request gives up, and holds nobody else up.
//
// What was remembered names and orders the machines; it never says one is
// online. Every machine starts this run unknown (api/reach.rs), and only the
// hub's fresh report or the machine's own answer moves it.
//
// Pure apart from the file, so the fill rules are tested without a window.

use super::Machine;
use crate::api::reach::Reach;
use crate::api::settings::{Api, MachineInfo, MachineStats};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// The id this machine goes by until the registry names it.
pub const SELF_ID: &str = "self";

/// One machine as remembered between runs: enough to draw the tree.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Remembered {
    id: String,
    label: String,
    url: String,
    is_self: bool,
    /// The last thing known about it: "online", "offline", "unknown".
    #[serde(default)]
    reach: String,
}

/// The file: which server the fleet was read from, and the fleet.
#[derive(Debug, Default, Serialize, Deserialize)]
struct File {
    hub: String,
    machines: Vec<Remembered>,
}

fn path() -> Option<PathBuf> {
    Some(crate::userdirs::config_dir()?.join("fleet.json"))
}

/// The server Settings reads the fleet from: always the one the app runs
/// beside, never the machine the window happens to be pointed at. A peer's
/// registry calls that peer `is_self`, and it was drawn as "This Mac" with
/// the real Mac missing. `view` stands in only where no app server is set
/// (the examples).
pub fn hub(app_server: Option<&str>, view: &str) -> String {
    app_server.unwrap_or(view).trim().trim_end_matches('/').to_string()
}

/// The machine Settings opens on: the peer the window is pointed at, found
/// by its address in the registry. None means this machine, which is also
/// the answer for a window on the app's own server and for an address the
/// registry does not name.
pub fn opened_on(machines: &[Machine], view: &str, hub: &str) -> Option<String> {
    let norm = |s: &str| s.trim().trim_end_matches('/').to_string();
    let view = norm(view);
    if view.is_empty() || view == norm(hub) {
        return None;
    }
    machines.iter().find(|m| !m.info.is_self && !m.info.url.is_empty() && norm(&m.info.url) == view).map(|m| m.info.id.clone())
}

/// The address a machine is reached at: this one at the address the app
/// talks to (the one proven reachable; the registry's URL for it is its
/// tailnet name), a peer at its own.
fn api_for(info: &MachineInfo, base: &str) -> Api {
    if info.is_self || info.url.is_empty() { Api::new(base) } else { Api::new(&info.url) }
}

fn machine(info: MachineInfo, base: &str, reach: Reach, last: Reach) -> Machine {
    let api = api_for(&info, base);
    Machine { info, api, reach, last, stats: None, answered: false }
}

/// What Settings shows before any request: the fleet last seen from this
/// hub, else this machine alone. This machine is always there. Nothing is
/// online yet, this machine included: what a file says about last time is
/// not an answer.
pub fn seed(base: &str) -> Vec<Machine> {
    let saved = path().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice::<File>(&b).ok());
    from_saved(saved, base)
}

fn from_saved(saved: Option<File>, base: &str) -> Vec<Machine> {
    let mut out: Vec<Machine> = saved
        .filter(|f| f.hub == base)
        .map(|f| {
            f.machines
                .into_iter()
                .map(|r| {
                    let last = Reach::from_wire(&r.reach);
                    machine(MachineInfo { id: r.id, label: r.label, url: r.url, is_self: r.is_self, reach: String::new() }, base, Reach::Unknown, last)
                })
                .collect()
        })
        .unwrap_or_default();
    if !out.iter().any(|m| m.info.is_self) {
        let info = MachineInfo { id: SELF_ID.into(), label: "This machine".into(), is_self: true, ..Default::default() };
        out.insert(0, machine(info, base, Reach::Unknown, Reach::Unknown));
    }
    out
}

/// Remembers the fleet for the next start. Best effort: a failed write costs
/// one slow start, never the page.
pub fn save(base: &str, machines: &[Machine]) {
    let Some(p) = path() else { return };
    let file = File {
        hub: base.to_string(),
        machines: machines
            .iter()
            .map(|m| Remembered {
                id: m.info.id.clone(),
                label: m.info.label.clone(),
                url: m.info.url.clone(),
                is_self: m.info.is_self,
                // Unknown now is not news: keep what was last known.
                reach: m.reach.or(m.last).as_wire().to_string(),
            })
            .collect(),
    };
    let Ok(body) = serde_json::to_vec_pretty(&file) else { return };
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = p.with_extension("json.tmp");
    if std::fs::write(&tmp, body).is_ok() {
        let _ = std::fs::rename(tmp, p);
    }
}

/// The registry answered: the list it names, with this machine always in
/// it, each machine keeping what is already known about it (its stats, its
/// last state) so nothing on screen blinks while it is asked again. A machine
/// that has not answered in this run takes the hub's word on whether it
/// answers, which is unknown unless the hub has current evidence. It used to
/// be assumed reachable, "a second at most": for an offline tailnet peer it
/// was the client's whole 15s timeout, green, after every restart.
pub fn with_registry(known: &[Machine], mut infos: Vec<MachineInfo>, base: &str) -> Vec<Machine> {
    if !infos.iter().any(|m| m.is_self) {
        infos.insert(0, MachineInfo { id: SELF_ID.into(), is_self: true, ..Default::default() });
    }
    infos
        .into_iter()
        .map(|mut info| {
            // The same machine: the same id, or this machine under the name
            // the registry has now given it.
            let prev = known.iter().find(|k| k.info.id == info.id || (k.info.is_self && info.is_self));
            if info.label.is_empty() {
                info.label = prev.map(|p| p.info.label.clone()).unwrap_or_default();
            }
            let hub = Reach::from_wire(&info.reach);
            let reach = match prev {
                Some(p) if p.answered => p.reach,
                _ => hub,
            };
            let last = prev.map(|p| p.last).unwrap_or_default();
            let mut m = machine(info, base, reach, last);
            if let Some(p) = prev {
                m.stats = p.stats.clone();
                m.answered = p.answered;
            }
            m.info.label = short_label(&m.info.label, m.stats.as_ref());
            m
        })
        .collect()
}

/// One machine's stats request finished.
pub fn with_stats(m: &mut Machine, stats: Result<MachineStats, ()>) {
    m.answered = true;
    m.reach = Reach::from_answer(stats.is_ok());
    match stats {
        Ok(s) => {
            if m.info.label.is_empty() || m.info.label == "This machine" {
                m.info.label = s.hostname.clone();
            }
            m.info.label = short_label(&m.info.label, Some(&s));
            m.stats = Some(s);
        }
        // Kept: what it ran last time is still the best description of it.
        Err(()) => {}
    }
}

/// A host name, not a domain: "MacBook-Pro.local" is "MacBook-Pro", the way
/// the sidebar names it. An address stays whole; nothing at all is "This
/// machine" until a name arrives.
fn short_label(label: &str, stats: Option<&MachineStats>) -> String {
    let mut l = label.trim().to_string();
    if l.is_empty() {
        l = stats.map(|s| s.hostname.clone()).unwrap_or_default();
    }
    if l.parse::<std::net::IpAddr>().is_err() {
        l = l.split('.').next().unwrap_or("").trim().to_string();
    }
    if l.is_empty() { "This machine".into() } else { l }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "http://127.0.0.1:8443";

    fn info(id: &str, label: &str, is_self: bool) -> MachineInfo {
        let url = if is_self { String::new() } else { format!("https://{id}.example.ts.net:8443") };
        MachineInfo { id: id.into(), label: label.into(), url, is_self, reach: String::new() }
    }

    /// The same, as a hub that knows something about it reports it.
    fn reported(id: &str, reach: &str) -> MachineInfo {
        MachineInfo { reach: reach.into(), ..info(id, id, false) }
    }

    fn remembered(id: &str, is_self: bool, reach: &str) -> Remembered {
        Remembered { id: id.into(), label: id.into(), url: format!("https://{id}.ts.net"), is_self, reach: reach.into() }
    }

    fn stats(host: &str) -> MachineStats {
        serde_json::from_value(serde_json::json!({"hostname": host, "os": "darwin"})).unwrap()
    }

    #[test]
    fn a_first_run_shows_this_machine_before_anything_answers() {
        let seed = from_saved(None, BASE);
        assert_eq!(seed.len(), 1);
        assert!(seed[0].info.is_self);
        assert_eq!(seed[0].reach, Reach::Unknown, "not online until it answers, even this one");
        assert_eq!(seed[0].api.base(), BASE);
    }

    #[test]
    fn the_last_fleet_is_shown_at_once_and_only_for_its_own_hub() {
        let file = || File {
            hub: BASE.into(),
            machines: vec![
                Remembered { id: "mac".into(), label: "MacBook-Pro".into(), url: "https://mac.ts.net:8443".into(), is_self: true, reach: "online".into() },
                remembered("ubuntu", false, "offline"),
            ],
        };
        let seed = from_saved(Some(file()), BASE);
        let ids: Vec<&str> = seed.iter().map(|m| m.info.id.as_str()).collect();
        assert_eq!(ids, ["mac", "ubuntu"]);
        // Never "This machine": the name it had.
        assert_eq!(seed[0].info.label, "MacBook-Pro");
        // This machine is the server beside the app, at the app's address.
        assert_eq!(seed[0].api.base(), BASE);
        // What was remembered is kept for ordering, and claims nothing now.
        assert!(seed.iter().all(|m| m.reach == Reach::Unknown), "a remembered state is not an answer");
        assert_eq!((seed[0].last, seed[1].last), (Reach::Online, Reach::Offline));
        assert!(seed.iter().all(|m| !m.answered));
        // Another server's fleet is not this one's.
        let other = from_saved(Some(file()), "http://127.0.0.1:9999");
        assert_eq!(other.len(), 1);
        assert_eq!(other[0].info.id, SELF_ID);
    }

    #[test]
    fn the_registry_keeps_what_is_known_and_names_this_machine() {
        let mut seed = from_saved(None, BASE);
        with_stats(&mut seed[0], Ok(stats("MacBook-Pro.local")));
        assert_eq!(seed[0].info.label, "MacBook-Pro");
        let list = with_registry(&seed, vec![info("mac", "", true), info("linux", "linux", false), info("ubuntu", "ubuntu", false)], BASE);
        assert_eq!(list[0].info.id, "mac");
        assert_eq!(list[0].info.label, "MacBook-Pro");
        assert!(list[0].stats.is_some(), "this machine's stats must not blink out");
        assert_eq!(list[0].reach, Reach::Online, "it answered");
        // linux is new and the hub said nothing: unknown, not online.
        assert!(list[1].reach == Reach::Unknown && list[1].stats.is_none() && !list[1].answered);
        assert_eq!(list[1].api.base(), "https://linux.example.ts.net:8443");
    }

    #[test]
    fn each_machine_fills_in_on_its_own() {
        let list = with_registry(&[], vec![info("mac", "mac", true), info("linux", "linux", false), info("ubuntu", "ubuntu", false)], BASE);
        let mut list = list;
        // linux answers; ubuntu has not yet: linux is complete, ubuntu still being asked.
        with_stats(&mut list[1], Ok(stats("linux-1")));
        assert!(list[1].reach == Reach::Online && list[1].answered && list[1].stats.is_some());
        assert!(!list[2].answered && list[2].reach == Reach::Unknown, "not answered yet is not online");
        // ubuntu's request gives up: offline, and only ubuntu.
        with_stats(&mut list[2], Err(()));
        assert!(list[2].reach == Reach::Offline && list[2].answered);
        assert_eq!(list[1].reach, Reach::Online);
        // The registry asked again keeps ubuntu offline until it answers,
        // even if the hub's word is that it is up: its own answer wins.
        let again = with_registry(&list, vec![info("mac", "mac", true), info("linux", "linux", false), reported("ubuntu", "online")], BASE);
        assert_eq!(again[2].reach, Reach::Offline);
        assert!(again[1].stats.is_some());
        // And it comes back the moment it answers.
        let mut again = again;
        with_stats(&mut again[2], Ok(stats("ubuntu")));
        assert_eq!(again[2].reach, Reach::Online);
    }

    #[test]
    fn the_hub_can_say_offline_before_the_request_times_out() {
        // The owner's case: ubuntu is down on the tailnet. The hub's scan
        // knows at once; the stats request would take 15s to fail.
        let list = with_registry(&[], vec![info("mac", "mac", true), reported("ubuntu", "offline"), reported("linux", "unknown")], BASE);
        assert_eq!(list[1].reach, Reach::Offline);
        assert_eq!(list[2].reach, Reach::Unknown);
    }

    #[test]
    fn a_restart_never_brings_back_a_remembered_online() {
        // Last run saw ubuntu answer; it has since gone down.
        let file = File { hub: BASE.into(), machines: vec![remembered("mac", true, "online"), remembered("ubuntu", false, "online")] };
        let seed = from_saved(Some(file), BASE);
        assert_eq!(seed[1].reach, Reach::Unknown, "fleet.json may order it, not light it");
        // The registry lands with nothing to say about it: still unknown.
        let list = with_registry(&seed, vec![info("mac", "mac", true), info("ubuntu", "ubuntu", false)], BASE);
        assert_eq!(list[1].reach, Reach::Unknown);
        assert_eq!(list[1].last, Reach::Online, "kept for ordering");
    }

    #[test]
    fn the_hub_is_the_apps_own_server_whichever_machine_the_window_is_on() {
        let peer = "https://linux.example.ts.net:8443";
        assert_eq!(hub(Some(BASE), peer), BASE);
        assert_eq!(hub(Some("http://127.0.0.1:8443/"), BASE), BASE);
        // Only with no app server at all (the examples) does the window's stand in.
        assert_eq!(hub(None, peer), peer);
    }

    #[test]
    fn settings_opens_on_the_machine_the_window_is_pointed_at() {
        let list = with_registry(&[], vec![info("mac", "mac", true), info("linux", "linux", false), info("ubuntu", "ubuntu", false)], BASE);
        // A peer, matched by its address, a trailing slash either side.
        assert_eq!(opened_on(&list, "https://linux.example.ts.net:8443", BASE).as_deref(), Some("linux"));
        assert_eq!(opened_on(&list, "https://ubuntu.example.ts.net:8443/", BASE).as_deref(), Some("ubuntu"));
        // The app's own server is this machine.
        assert_eq!(opened_on(&list, BASE, BASE), None);
        assert_eq!(opened_on(&list, "http://127.0.0.1:8443/", BASE), None);
        // An address the registry does not name falls back to this machine.
        assert_eq!(opened_on(&list, "https://elsewhere.example.ts.net:8443", BASE), None);
    }

    #[test]
    fn a_registry_without_this_machine_still_has_it() {
        let list = with_registry(&[], vec![info("linux", "linux", false)], BASE);
        assert!(list[0].info.is_self);
        assert_eq!(list[0].info.label, "This machine");
        assert_eq!(list[0].api.base(), BASE);
    }
}
