// The fleet (the web's app.svelte.ts fan-out): every machine in the hub's
// registry is polled directly at its own address, its sessions tagged with the
// machine they are on, and the sidebar lists them all. Anything done to a
// session goes to that session's own machine, never to the one the app happens
// to be pointed at; a new session starts on the machine chosen for it (the
// "target"), which is also what Usage, Reviews and Settings read.
//
// Machines are keyed by a string: "" is the machine the app was started against
// (the hub), whether or not it knows its own name; a peer is keyed by its
// registry id. Session ids are unique only per machine; the merged lists keep
// the first copy of an id (the hub's), which only matters when two machines
// share their transcripts, and the per-machine tag is what routes everything.

use super::net::Machine;
use super::{Shell, toast};
use crate::api::Client;
use crate::api::poller::{self, ListUpdate};
use crate::api::reach::{self, Reach};
use crate::api::wire::{HistoryEntry, Meta, Stats, Usage};
use futures::StreamExt;
use gpui::{Context, Task};
use std::collections::HashMap;

/// What one machine last reported.
#[derive(Default)]
pub(super) struct MachineLists {
    pub live: Vec<Meta>,
    pub history: Vec<HistoryEntry>,
    pub stats: Option<Stats>,
    pub usage: Option<Usage>,
    /// Why it could not be reached, while it cannot.
    pub offline: Option<String>,
    /// Its poll has answered at least once in this run. Until a poll either
    /// answers or fails, the machine is unknown, never online.
    pub heard: bool,
    /// When it last answered, unix ms: the time an offline machine's row
    /// shows beside the battery it was last seen on.
    pub heard_at: i64,
}

impl MachineLists {
    /// What this run's own polling says: `None` until a poll has come back
    /// either way.
    pub fn own_answer(&self) -> Option<bool> {
        if self.offline.is_some() {
            Some(false)
        } else if self.heard {
            Some(true)
        } else {
            None
        }
    }
}

/// How often the hub's registry is read again (mod.rs), besides on start,
/// on coming back to the window and when Add a machine changes it.
pub(super) const REGISTRY_EVERY: std::time::Duration = std::time::Duration::from_secs(30);

/// A peer's poller.
pub(super) struct Peer {
    pub key: String,
    /// The address it is polled at: a machine that moved gets a new poller.
    url: String,
    pub client: Client,
    kick: std::sync::mpsc::Sender<()>,
    _task: Task<()>,
}

/// The key a machine is filed under: "" for the hub.
pub(super) fn key_of(m: &Machine) -> String {
    if m.is_self || m.url.is_empty() { String::new() } else { m.id.clone() }
}

/// What a fresh registry asks of the pollers already running, each known by
/// (key, url): which to stop and which to start, as (key, url). A peer that
/// left is stopped, a peer that is new or came back is started, and one whose
/// address changed is both, since its poller would go on asking the old one.
#[derive(Debug, Default, PartialEq)]
pub(super) struct FleetPlan {
    pub stop: Vec<String>,
    pub start: Vec<(String, String)>,
}

pub(super) fn plan_fleet(running: &[(String, String)], machines: &[Machine]) -> FleetPlan {
    let mut want: Vec<(String, String)> = Vec::new();
    for m in machines {
        let k = key_of(m);
        if !k.is_empty() && !want.iter().any(|(x, _)| *x == k) {
            want.push((k, m.url.clone()));
        }
    }
    let stop = running.iter().filter(|r| !want.contains(r)).map(|(k, _)| k.clone()).collect();
    let start = want.into_iter().filter(|w| !running.contains(w)).collect();
    FleetPlan { stop, start }
}

/// Every machine as the frame names them, the hub first: (key, label). Every
/// machine in the registry is here, whatever is known about whether it
/// answers: a machine that is down is drawn as offline, never left out.
pub(super) fn labels_of(hub_host: Option<String>, machines: &[Machine]) -> Vec<(String, String)> {
    let mut out = vec![(String::new(), hub_host.unwrap_or_else(|| "This machine".into()))];
    for m in machines {
        let k = key_of(m);
        if !k.is_empty() && !out.iter().any(|(x, _)| *x == k) {
            out.push((k, if m.label.is_empty() { m.id.clone() } else { m.label.clone() }));
        }
    }
    out
}

impl Shell {
    /// Starts the hub's poller.
    pub(super) fn poll_hub(&mut self, client: Client, cx: &mut Context<Self>) {
        let (rx, kick) = poller::start(client);
        self.kick = Some(kick);
        self.poll_task = Some(Self::drain(String::new(), rx, cx));
    }

    fn drain(key: String, mut rx: futures::channel::mpsc::UnboundedReceiver<ListUpdate>, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            while let Some(first) = rx.next().await {
                let mut batch = vec![first];
                while let Ok(u) = rx.try_recv() {
                    batch.push(u);
                }
                if this.update(cx, |this, cx| this.on_lists(&key, batch, cx)).is_err() {
                    break;
                }
            }
        })
    }

    /// The hub's registry arrived: poll every peer in it, stop polling any
    /// that left it. Read on a beat (REGISTRY_EVERY), so a machine the hub
    /// dropped while it was down is polled again once the hub names it.
    pub(super) fn set_machines(&mut self, machines: Vec<Machine>, cx: &mut Context<Self>) {
        let running: Vec<(String, String)> = self.fleet.iter().map(|p| (p.key.clone(), p.url.clone())).collect();
        let plan = plan_fleet(&running, &machines);
        let moved = !plan.stop.is_empty() || !plan.start.is_empty();
        if !plan.stop.is_empty() {
            self.fleet.retain(|p| !plan.stop.contains(&p.key));
            // What a stopped poller last said is not current any more.
            self.lists.retain(|k, _| !plan.stop.contains(k));
        }
        for (key, url) in plan.start {
            let client = Client::new(&url);
            let (rx, kick) = poller::start(client.clone());
            let task = Self::drain(key.clone(), rx, cx);
            self.fleet.push(Peer { key, url, client, kick, _task: task });
        }
        // Registry order, so a machine that came back keeps its place.
        let order: Vec<String> = machines.iter().map(key_of).collect();
        self.fleet.sort_by_key(|p| order.iter().position(|k| *k == p.key).unwrap_or(usize::MAX));
        let same = self.machines == machines;
        self.machines = machines;
        if !self.target.is_empty() && !self.fleet.iter().any(|p| p.key == self.target) {
            self.target.clear();
        }
        if same && !moved {
            // The usual beat: nothing moved, nothing to repaint.
            return;
        }
        self.merge_lists();
        cx.notify();
    }

    /// One machine's lists landed.
    pub(super) fn on_lists(&mut self, key: &str, batch: Vec<ListUpdate>, cx: &mut Context<Self>) {
        let target = key == self.target;
        // Most rounds bring back exactly what the last one did. Only a change
        // is worth merging and repainting the window for: doing both on
        // every two-second poll redrew an idle app for nothing.
        let mut changed = !self.lists.contains_key(key);
        for u in batch {
            if let ListUpdate::Sessions(s) = &u {
                self.notice_changes(key, s, cx);
            }
            let entry = self.lists.entry(key.to_string()).or_default();
            match u {
                ListUpdate::Sessions(mut s) => {
                    s.iter_mut().for_each(|m| m.machine = key.to_string());
                    changed |= entry.live != s || entry.offline.is_some() || !entry.heard;
                    entry.live = s;
                    entry.offline = None;
                    entry.heard = true;
                    entry.heard_at = super::now_ms();
                }
                ListUpdate::History(mut h) => {
                    h.iter_mut().for_each(|e| e.machine = key.to_string());
                    changed |= entry.history != h;
                    entry.history = h;
                }
                ListUpdate::Stats(s) => {
                    changed |= entry.stats.as_ref() != Some(&s);
                    entry.stats = Some(s);
                }
                ListUpdate::Usage(u) => {
                    changed |= entry.usage.as_ref() != Some(&u);
                    entry.usage = Some(u);
                }
                ListUpdate::Offline(why) => {
                    changed |= entry.offline.as_ref() != Some(&why);
                    entry.offline = Some(why);
                }
            }
        }
        if !changed {
            return;
        }
        self.merge_lists();
        if target {
            self.adopt_target(cx);
        }
        if self.home.project.is_none() {
            self.home.project = self.project_choices().into_iter().next();
            self.probe_repo(cx);
        }
        self.push_quick(cx);
        cx.notify();
    }

    /// The target machine's stats, quota and reachability are what the frame
    /// shows (the account footer, the model labels, the new-session box).
    pub(super) fn adopt_target(&mut self, cx: &mut Context<Self>) {
        let Some(l) = self.lists.get(&self.target) else { return };
        let stats_changed = l.stats.is_some();
        if let Some(s) = &l.stats {
            // The server knows which version an alias resolves to.
            self.stats = s.clone();
        }
        self.usage = l.usage.clone();
        self.offline = l.offline.clone();
        if stats_changed {
            self.refresh_home_composer(cx);
        }
    }

    /// The merged lists the sidebar and every lookup read: the hub's first,
    /// then each peer's in registry order; past sessions newest first.
    fn merge_lists(&mut self) {
        let mut order: Vec<String> = vec![String::new()];
        order.extend(self.fleet.iter().map(|p| p.key.clone()));
        let mut live: Vec<Meta> = Vec::new();
        let mut history: Vec<HistoryEntry> = Vec::new();
        for k in &order {
            let Some(l) = self.lists.get(k) else { continue };
            for m in &l.live {
                if !live.iter().any(|x| x.id == m.id) {
                    live.push(m.clone());
                }
            }
            for h in &l.history {
                if !history.iter().any(|x| x.id == h.id) {
                    history.push(h.clone());
                }
            }
        }
        let t = |h: &HistoryEntry| crate::api::sidebar::parse_time_ms(&h.mtime).unwrap_or(0);
        history.sort_by_key(|h| std::cmp::Reverse(t(h)));
        self.live = live;
        self.history = history;
    }

    /// The client for a machine key.
    pub(super) fn client_of(&self, key: &str) -> Option<Client> {
        if key.is_empty() {
            return self.client.clone();
        }
        self.fleet.iter().find(|p| p.key == key).map(|p| p.client.clone())
    }

    /// The machine a session is on ("" when it is unknown, which is the hub).
    pub(super) fn machine_of(&self, id: &str) -> String {
        self.live
            .iter()
            .find(|m| m.id == id)
            .map(|m| m.machine.clone())
            .or_else(|| self.history.iter().find(|h| h.id == id).map(|h| h.machine.clone()))
            .or_else(|| self.overlay_history().into_iter().find(|h| h.id == id).map(|h| h.machine))
            .unwrap_or_default()
    }

    /// What a machine last said about itself: its accounts, its providers and
    /// what they run. Anything about a SESSION reads its own machine's, never
    /// the target's: a session on Linux, opened while the window was pointed
    /// at the Mac, offered the Mac's three accounts and hid the two only Linux
    /// has. The target's own copy is `self.stats`, which also carries edits
    /// made before the next poll; a machine not heard from yet falls back to
    /// it rather than to an empty menu.
    pub(super) fn stats_on(&self, key: &str) -> &Stats {
        if key == self.target {
            return &self.stats;
        }
        self.lists.get(key).and_then(|l| l.stats.as_ref()).unwrap_or(&self.stats)
    }

    /// The machine the account and model menus are about: the open session's
    /// while one is on screen, else the machine new sessions start on.
    pub(super) fn menu_machine(&self) -> String {
        match &self.open {
            Some(o) if self.screen == super::Screen::Session => self.machine_of(&o.id),
            _ => self.target.clone(),
        }
    }

    /// The client that owns a session: every REST call and socket for a
    /// session goes to its own machine.
    pub(super) fn session_client(&self, id: &str) -> Option<Client> {
        self.client_of(&self.machine_of(id))
    }

    /// `call`, against the machine a session is on.
    pub(super) fn call_for<T: Send + 'static>(
        &mut self,
        id: &str,
        cx: &mut Context<Self>,
        work: impl FnOnce(&Client) -> anyhow::Result<T> + Send + 'static,
        done: impl FnOnce(&mut Self, anyhow::Result<T>, &mut Context<Self>) + 'static,
    ) {
        let client = self.session_client(id);
        self.call_on(client, cx, work, done);
    }

    /// Asks every machine for a fresh round (after starting or ending one).
    pub(super) fn kick_all(&self) {
        if let Some(k) = &self.kick {
            let _ = k.send(());
        }
        for p in &self.fleet {
            let _ = p.kick.send(());
        }
    }

    /// The machines as the frame names them, the hub first: (key, label).
    pub(super) fn machine_labels(&self) -> Vec<(String, String)> {
        let hub_host = self.lists.get("").and_then(|l| l.stats.as_ref()).map(|s| super::short_host(&s.hostname));
        labels_of(hub_host, &self.machines)
    }

    /// What a machine picker offers: (key, label, hint), the hub first.
    pub(super) fn machine_entries(&self) -> Vec<(String, String, String)> {
        if self.fixture_rows.is_some() {
            return self.machines.iter().map(|m| (key_of(m), m.label.clone(), if m.is_self { "this machine".into() } else { m.url.clone() })).collect();
        }
        self.machine_labels()
            .into_iter()
            .map(|(k, l)| {
                let hint = if k.is_empty() {
                    "this machine".to_string()
                } else {
                    let url = self.machines.iter().find(|m| m.id == k).map(|m| m.url.clone()).unwrap_or_default();
                    match self.machine_reach(&k) {
                        Reach::Offline => format!("{url} \u{b7} not answering"),
                        Reach::Unknown => format!("{url} \u{b7} checking"),
                        Reach::Online => url,
                    }
                };
                (k, l, hint)
            })
            .collect()
    }

    pub(super) fn machine_label(&self, key: &str) -> String {
        self.machine_entries().into_iter().find(|(k, _, _)| k == key).map(|(_, l, _)| l).unwrap_or_default()
    }

    /// Whether a machine answers: its own poll in this run once that has
    /// come back either way, until then what the hub's registry said, and
    /// otherwise unknown (api/reach.rs). A machine whose first poll is still
    /// out is NOT online: an offline tailnet peer swallows the connection,
    /// so that poll takes the client's whole timeout to fail.
    pub(super) fn machine_reach(&self, key: &str) -> Reach {
        let own = self.lists.get(key).and_then(MachineLists::own_answer);
        let hub = self.machines.iter().find(|m| key_of(m) == key).map(|m| Reach::from_wire(&m.reach)).unwrap_or_default();
        reach::resolve(own, hub)
    }

    /// Whether a machine is known not to answer.
    pub(super) fn machine_offline(&self, key: &str) -> bool {
        self.machine_reach(key).is_offline()
    }

    /// Makes `key` the machine new sessions start on and the screens read.
    pub(super) fn set_target(&mut self, key: String, cx: &mut Context<Self>) {
        if key == self.target {
            return;
        }
        let Some(client) = self.client_of(&key) else { return };
        let label = self.machine_label(&key);
        self.target = key;
        self.view_client = client;
        self.stats = Stats::default();
        self.usage = None;
        self.quotas.clear();
        self.usage_view = None;
        self.reviews_view = None;
        self.settings_view = None;
        self.home.project = None;
        self.home.cli.clear();
        self.home.provider_model.clear();
        self.home.is_repo.clear();
        self.home.branches = None;
        self.adopt_target(cx);
        self.home.project = self.project_choices().into_iter().next();
        self.probe_repo(cx);
        self.kick_all();
        self.go_home(cx);
        toast::info(cx, format!("New sessions start on {label}"), None);
    }
}

/// Peers keyed for lookups.
pub(super) type Lists = HashMap<String, MachineLists>;

#[cfg(test)]
mod tests {
    use super::*;

    fn peer(id: &str, url: &str) -> Machine {
        Machine { id: id.into(), label: id.into(), url: url.into(), ..Default::default() }
    }

    fn hub() -> Machine {
        Machine { id: "mac".into(), label: "mac".into(), url: "https://mac.example.ts.net:8443".into(), is_self: true, reach: "online".into() }
    }

    fn running(v: &[(&str, &str)]) -> Vec<(String, String)> {
        v.iter().map(|(k, u)| (k.to_string(), u.to_string())).collect()
    }

    const LINUX: &str = "https://linux-1.example.ts.net:8443";

    #[test]
    fn a_machine_that_comes_back_gets_its_poller_back() {
        // The reported case: linux lost power, the hub let it go, and the
        // read that happened then stopped its poller.
        let up = vec![hub(), peer("linux-1", LINUX)];
        let down = vec![hub()];
        let plan = plan_fleet(&running(&[("linux-1", LINUX)]), &down);
        assert_eq!(plan, FleetPlan { stop: vec!["linux-1".into()], start: vec![] });
        // The next read names it again, and it is polled again.
        let plan = plan_fleet(&[], &up);
        assert_eq!(plan, FleetPlan { stop: vec![], start: running(&[("linux-1", LINUX)]) });
    }

    #[test]
    fn the_usual_beat_changes_nothing() {
        let fleet = vec![hub(), peer("linux-1", LINUX), peer("ubuntu", "https://ubuntu.example.ts.net:8443")];
        let plan = plan_fleet(&running(&[("linux-1", LINUX), ("ubuntu", "https://ubuntu.example.ts.net:8443")]), &fleet);
        assert_eq!(plan, FleetPlan::default(), "an unchanged registry must not restart a poller");
    }

    #[test]
    fn a_machine_that_moved_is_polled_at_its_new_address() {
        let moved = "https://linux-1.example.ts.net:8444";
        let plan = plan_fleet(&running(&[("linux-1", LINUX)]), &[hub(), peer("linux-1", moved)]);
        assert_eq!(plan, FleetPlan { stop: vec!["linux-1".into()], start: running(&[("linux-1", moved)]) });
    }

    #[test]
    fn the_hub_and_a_machine_with_no_address_are_never_peers() {
        let plan = plan_fleet(&[], &[hub(), peer("ghost", ""), peer("linux-1", LINUX), peer("linux-1", LINUX)]);
        assert_eq!(plan.start, running(&[("linux-1", LINUX)]));
    }

    #[test]
    fn every_machine_in_the_registry_is_drawn_whatever_its_reach() {
        let mut down = peer("ubuntu", "https://ubuntu.example.ts.net");
        down.reach = "offline".into();
        let mut asking = peer("linux-1", LINUX);
        asking.reach = "unknown".into();
        asking.label = "linux".into();
        let labels = labels_of(Some("mac".into()), &[hub(), down, asking]);
        assert_eq!(
            labels,
            vec![("".into(), "mac".into()), ("ubuntu".into(), "ubuntu".into()), ("linux-1".into(), "linux".into())]
        );
    }

    #[test]
    fn a_hub_not_heard_from_is_still_drawn() {
        assert_eq!(labels_of(None, &[]), vec![(String::new(), "This machine".to_string())]);
    }
}
