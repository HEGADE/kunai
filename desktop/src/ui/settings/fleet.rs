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
//   already known about it;
// - each machine's stats, as each answers: an offline one turns offline when
//   its own request gives up, and holds nobody else up.
//
// Pure apart from the file, so the fill rules are tested without a window.

use super::Machine;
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
    online: bool,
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

/// The address a machine is reached at: this one at the address the app
/// talks to (the one proven reachable; the registry's URL for it is its
/// tailnet name), a peer at its own.
fn api_for(info: &MachineInfo, base: &str) -> Api {
    if info.is_self || info.url.is_empty() { Api::new(base) } else { Api::new(&info.url) }
}

fn machine(info: MachineInfo, base: &str, online: bool) -> Machine {
    let api = api_for(&info, base);
    Machine { info, api, online, stats: None, answered: false }
}

/// What Settings shows before any request: the fleet last seen from this
/// hub, else this machine alone. This machine is always there and assumed
/// reachable (it is the server the app runs beside).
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
                    let online = r.online || r.is_self;
                    machine(MachineInfo { id: r.id, label: r.label, url: r.url, is_self: r.is_self }, base, online)
                })
                .collect()
        })
        .unwrap_or_default();
    if !out.iter().any(|m| m.info.is_self) {
        let info = MachineInfo { id: SELF_ID.into(), label: "This machine".into(), url: String::new(), is_self: true };
        out.insert(0, machine(info, base, true));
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
                online: m.online,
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
/// new to the list is assumed reachable until its own answer says otherwise,
/// which is the cheaper mistake: it is a second at most, never a page.
pub fn with_registry(known: &[Machine], mut infos: Vec<MachineInfo>, base: &str) -> Vec<Machine> {
    if !infos.iter().any(|m| m.is_self) {
        infos.insert(0, MachineInfo { id: SELF_ID.into(), label: String::new(), url: String::new(), is_self: true });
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
            let mut m = machine(info, base, prev.is_none_or(|p| p.online));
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
    match stats {
        Ok(s) => {
            m.online = true;
            if m.info.label.is_empty() || m.info.label == "This machine" {
                m.info.label = s.hostname.clone();
            }
            m.info.label = short_label(&m.info.label, Some(&s));
            m.stats = Some(s);
        }
        // Kept: what it ran last time is still the best description of it.
        Err(()) => m.online = false,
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
        MachineInfo { id: id.into(), label: label.into(), url, is_self }
    }

    fn stats(host: &str) -> MachineStats {
        serde_json::from_value(serde_json::json!({"hostname": host, "os": "darwin"})).unwrap()
    }

    #[test]
    fn a_first_run_shows_this_machine_before_anything_answers() {
        let seed = from_saved(None, BASE);
        assert_eq!(seed.len(), 1);
        assert!(seed[0].info.is_self && seed[0].online);
        assert_eq!(seed[0].api.base(), BASE);
    }

    #[test]
    fn the_last_fleet_is_shown_at_once_and_only_for_its_own_hub() {
        let file = || File {
            hub: BASE.into(),
            machines: vec![
                Remembered { id: "mac".into(), label: "MacBook-Pro".into(), url: "https://mac.ts.net:8443".into(), is_self: true, online: false },
                Remembered { id: "ubuntu".into(), label: "ubuntu".into(), url: "https://ubuntu.ts.net".into(), is_self: false, online: false },
            ],
        };
        let seed = from_saved(Some(file()), BASE);
        let ids: Vec<&str> = seed.iter().map(|m| m.info.id.as_str()).collect();
        assert_eq!(ids, ["mac", "ubuntu"]);
        // Never "This machine": the name it had.
        assert_eq!(seed[0].info.label, "MacBook-Pro");
        // This machine is the server beside the app: reachable, at the app's address.
        assert!(seed[0].online);
        assert_eq!(seed[0].api.base(), BASE);
        assert!(!seed[1].online);
        assert!(seed.iter().all(|m| !m.answered), "a remembered state is not an answer");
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
        assert!(list[1].online && list[1].stats.is_none() && !list[1].answered);
        assert_eq!(list[1].api.base(), "https://linux.example.ts.net:8443");
    }

    #[test]
    fn each_machine_fills_in_on_its_own() {
        let list = with_registry(&[], vec![info("mac", "mac", true), info("linux", "linux", false), info("ubuntu", "ubuntu", false)], BASE);
        let mut list = list;
        // linux answers; ubuntu has not yet: linux is complete, ubuntu untouched.
        with_stats(&mut list[1], Ok(stats("linux-1")));
        assert!(list[1].online && list[1].answered && list[1].stats.is_some());
        assert!(!list[2].answered && list[2].online);
        // ubuntu's request gives up: offline, and only ubuntu.
        with_stats(&mut list[2], Err(()));
        assert!(!list[2].online && list[2].answered);
        assert!(list[1].online);
        // The registry asked again keeps ubuntu offline until it answers.
        let again = with_registry(&list, vec![info("mac", "mac", true), info("linux", "linux", false), info("ubuntu", "ubuntu", false)], BASE);
        assert!(!again[2].online);
        assert!(again[1].stats.is_some());
    }

    #[test]
    fn a_registry_without_this_machine_still_has_it() {
        let list = with_registry(&[], vec![info("linux", "linux", false)], BASE);
        assert!(list[0].info.is_self);
        assert_eq!(list[0].info.label, "This machine");
        assert_eq!(list[0].api.base(), BASE);
    }
}
