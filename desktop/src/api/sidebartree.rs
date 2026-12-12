// The sidebar's session list as a tree: machine > folder > session, flattened
// into rows the renderer draws top to bottom (ui/shell/sessions.rs), each
// carrying its depth and which guide lines run past it.
//
// Folding has defaults, because a fresh install used to open with every
// folder expanded: a folder with a session at work is always open (a session
// that needs you must never hide), any other folder is open only if something
// in it happened in the last week, and a machine is open. What the person
// opened or closed by hand wins over the default and is remembered (config).
//
// With one machine the machine level is skipped and folders are the roots.

use super::reach::Reach;
use super::sidebar::{Group, Sidebar};
use crate::model::{SessionState, SessionSummary};
use std::collections::HashSet;

/// Sessions a folder shows before "N more", live ones counted. A live
/// session always shows, even past this.
pub const FOLDER_SHOWS: usize = 3;
/// A folder untouched for longer than this starts closed.
pub const RECENT_MS: i64 = 7 * 86_400_000;

/// A folder's fold key: machine and folder, since two machines often hold
/// the same codebase.
pub fn folder_key(machine: &str, label: &str) -> String {
    format!("f:{machine}/{label}")
}

pub fn machine_key(machine: &str) -> String {
    format!("m:{machine}")
}

/// What the person opened or closed by hand.
#[derive(Default)]
pub struct Overrides {
    pub open: HashSet<String>,
    pub closed: HashSet<String>,
}

impl Overrides {
    fn get(&self, key: &str) -> Option<bool> {
        if self.open.contains(key) {
            Some(true)
        } else if self.closed.contains(key) {
            Some(false)
        } else {
            None
        }
    }

    /// Records a click: the opposite of what is showing, kept by hand.
    pub fn set(&mut self, key: &str, open: bool) {
        self.open.remove(key);
        self.closed.remove(key);
        if open {
            self.open.insert(key.to_string());
        } else {
            self.closed.insert(key.to_string());
        }
    }
}

/// Whether a folder shows its sessions.
pub fn folder_open(g: &Group, key: &str, o: &Overrides, now_ms: i64) -> bool {
    if g.working {
        return true;
    }
    o.get(key).unwrap_or(g.touched_ms > 0 && now_ms - g.touched_ms <= RECENT_MS)
}

pub fn machine_open(key: &str, o: &Overrides) -> bool {
    o.get(key).unwrap_or(true)
}

/// One machine's input to the tree.
pub struct MachineIn {
    pub key: String,
    pub label: String,
    /// Whether it answers; unknown until something in this run says.
    pub reach: Reach,
    /// A laptop rather than a server, for its icon.
    pub laptop: bool,
    pub sidebar: Sidebar,
}

#[derive(Clone, Debug)]
pub enum Node {
    Machine { key: String, label: String, reach: Reach, laptop: bool, open: bool, needs: usize, working: usize, empty: bool },
    Folder { key: String, label: String, path: String, count: usize, open: bool, other: bool },
    Session(SessionSummary),
    /// "N more" under a folder's newest, or "Show fewer" once it shows all.
    More { key: String, hidden: usize, all: bool },
}

#[derive(Clone, Debug)]
pub struct Row {
    pub node: Node,
    /// The machine this row is on (its key).
    pub machine: String,
    pub depth: usize,
    /// For each guide column 0..depth: whether its line runs on below this row.
    pub rails: Vec<bool>,
    /// Has children shown under it, so its guide starts beneath its icon.
    pub kids: bool,
}

struct T {
    node: Node,
    kids: Vec<T>,
}

fn folder_tree(machine: &str, g: &Group, o: &Overrides, show_all: &HashSet<String>, now_ms: i64) -> T {
    let key = folder_key(machine, &g.label);
    let open = folder_open(g, &key, o, now_ms);
    let mut kids = Vec::new();
    if open {
        let all = show_all.contains(&key);
        let mut hidden = 0;
        for (i, r) in g.rows.iter().enumerate() {
            let live = r.state != SessionState::Ended;
            if all || live || i < FOLDER_SHOWS {
                kids.push(T { node: Node::Session(r.clone()), kids: vec![] });
            } else {
                hidden += 1;
            }
        }
        if hidden > 0 || (all && g.rows.len() > FOLDER_SHOWS) {
            kids.push(T { node: Node::More { key: key.clone(), hidden, all }, kids: vec![] });
        }
    }
    let node = Node::Folder { key, label: g.label.clone(), path: g.path.clone(), count: g.rows.len(), open, other: g.other };
    T { node, kids }
}

fn machine_tree(m: &MachineIn, o: &Overrides, show_all: &HashSet<String>, now_ms: i64) -> T {
    let key = machine_key(&m.key);
    let open = machine_open(&key, o);
    let sb = &m.sidebar;
    let needs = sb.working.iter().filter(|r| r.state == SessionState::AwaitingPermission).count();
    let node = Node::Machine {
        key,
        label: m.label.clone(),
        reach: m.reach,
        laptop: m.laptop,
        open,
        needs,
        working: sb.working.len(),
        empty: sb.groups.is_empty(),
    };
    let kids = if open { sb.groups.iter().map(|g| folder_tree(&m.key, g, o, show_all, now_ms)).collect() } else { vec![] };
    T { node, kids }
}

fn flatten(t: T, machine: &str, depth: usize, rails: Vec<bool>, out: &mut Vec<Row>) {
    let n = t.kids.len();
    out.push(Row { node: t.node, machine: machine.to_string(), depth, rails: rails.clone(), kids: n > 0 });
    for (i, k) in t.kids.into_iter().enumerate() {
        let mut r = rails.clone();
        r.push(i + 1 < n);
        flatten(k, machine, depth + 1, r, out);
    }
}

/// Where a machine sorts: this machine, then the ones that answer, then the
/// ones still being asked, then the ones that do not. An offline machine has
/// nothing to open, so it must never sit between two that do.
pub fn machine_band(is_self: bool, reach: Reach) -> u8 {
    if is_self {
        return 0;
    }
    match reach {
        Reach::Online => 1,
        Reach::Unknown => 2,
        Reach::Offline => 3,
    }
}

/// Puts machines in the order every list of them shows: by `machine_band`,
/// and in the order they came within a band (the sort is stable).
/// `facts` answers (is this machine, its reach) for each. A caller with a
/// remembered state may pass it for ordering; it is never drawn as one.
pub fn in_machine_order<T>(items: &mut [T], facts: impl Fn(&T) -> (bool, Reach)) {
    items.sort_by_key(|m| {
        let (is_self, reach) = facts(m);
        machine_band(is_self, reach)
    });
}

/// The whole list. `show_all` holds the folders opened past their newest few.
pub fn tree(machines: &[MachineIn], o: &Overrides, show_all: &HashSet<String>, now_ms: i64) -> Vec<Row> {
    let mut out = Vec::new();
    if let [m] = machines {
        for g in &m.sidebar.groups {
            flatten(folder_tree(&m.key, g, o, show_all, now_ms), &m.key, 0, vec![], &mut out);
        }
        return out;
    }
    // The hub's key is empty: it is the machine this window's server runs on.
    let mut machines: Vec<&MachineIn> = machines.iter().collect();
    in_machine_order(&mut machines, |m| (m.key.is_empty(), m.reach));
    for m in machines {
        flatten(machine_tree(m, o, show_all, now_ms), &m.key, 0, vec![], &mut out);
    }
    out
}

/// Whether a machine's name reads as a laptop, for its icon.
pub fn looks_like_laptop(label: &str) -> bool {
    let l = label.to_lowercase();
    ["mac", "book", "laptop", "air", "thinkpad"].iter().any(|w| l.contains(w))
}

/// The approved board's sidebar, built through the real rules (`build`), for
/// `--fixture` screenshots: three machines (one offline and empty), a session
/// in a home folder (into Other) and one whose folder is gone (hidden).
pub fn fixture(now_ms: i64) -> Vec<MachineIn> {
    use super::sidebar::{LiveRow, build, live_row};
    use super::wire::{HistoryEntry, Meta};
    const DAY: i64 = 86_400_000;
    let at = |ago: i64| jiff::Timestamp::from_millisecond(now_ms - ago).map(|t| t.to_string()).unwrap_or_default();
    let past = |id: &str, title: &str, project: &str, ago: i64| HistoryEntry {
        id: id.into(),
        cwd: project.into(),
        project: project.into(),
        title: title.into(),
        mtime: at(ago),
        ..Default::default()
    };
    let mac_meta = vec![Meta {
        id: "m-kanji".into(),
        title: "Fix token refresh".into(),
        cwd: "/Users/me/code/kanji".into(),
        project: "/Users/me/code/kanji".into(),
        state: "awaiting_permission".into(),
        ..Default::default()
    }];
    let mut mac_hist = vec![
        past("k1", "Kana quiz streaks", "/Users/me/code/kanji", DAY),
        past("k2", "Stroke order animation", "/Users/me/code/kanji", 2 * DAY),
        past("k3", "Radical lookup", "/Users/me/code/kanji", 3 * DAY),
        past("k4", "Furigana spacing", "/Users/me/code/kanji", 4 * DAY),
    ];
    for i in 0..14 {
        mac_hist.push(past(&format!("ku{i}"), "Sidebar grouping", "/Users/me/code/kunai", (9 + i) * DAY));
    }
    mac_hist.push(past("pa1", "Booking flow copy", "/Users/me/code/pattaya", 12 * DAY));
    mac_hist.push(past("pa2", "Hotel page SEO", "/Users/me/code/pattaya", 13 * DAY));
    // Started in the home folder: into Other, never a folder called "me".
    mac_hist.push(HistoryEntry { project: String::new(), ..past("home", "Clean up dotfiles", "/Users/me", 10 * DAY) });
    for i in 0..5 {
        mac_hist.push(HistoryEntry { project: String::new(), ..past(&format!("o{i}"), "Scratch", "/tmp/scratch", (15 + i) * DAY) });
    }
    // A test probe whose temp folder is gone: not shown at all.
    mac_hist.push(HistoryEntry { cwd_gone: true, ..past("gone", "probe", "/Users/me/code/probe-123", DAY / 2) });
    mac_hist.sort_by(|a, b| b.mtime.cmp(&a.mtime));

    let linux_meta = vec![Meta {
        id: "s1".into(),
        title: "Port whisper to GPU".into(),
        cwd: "/home/me/whisper-master".into(),
        project: "/home/me/whisper-master".into(),
        state: "running".into(),
        turn_started_at: now_ms - 72_000,
        ..Default::default()
    }];
    let linux_hist = vec![
        past("w1", "Batch transcription", "/home/me/whisper-master", 2 * DAY),
        past("w2", "Diarization notes", "/home/me/whisper-master", 3 * DAY),
    ];
    let side = |metas: &[Meta], hist: &[HistoryEntry], name: &str| {
        let live: Vec<LiveRow> = metas.iter().map(|m| LiveRow { meta: m, row: live_row(m, name), looping: false }).collect();
        build(&live, hist, name, now_ms)
    };
    // In the order the hub lists them, offline one first: the tree must still
    // put it last. The long name is the one a hover + used to sit on.
    vec![
        MachineIn {
            key: "".into(),
            label: "subrahmanyas-MacBook-Pro".into(),
            reach: Reach::Online,
            laptop: true,
            sidebar: side(&mac_meta, &mac_hist, "MacBook"),
        },
        MachineIn { key: "ubuntu".into(), label: "ubuntu".into(), reach: Reach::Offline, laptop: false, sidebar: Sidebar::default() },
        MachineIn { key: "linux".into(), label: "linux".into(), reach: Reach::Online, laptop: false, sidebar: side(&linux_meta, &linux_hist, "linux") },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fixture_matches_the_board() {
        let now = 1_800_000_000_000;
        let t = tree(&fixture(now), &Overrides::default(), &HashSet::new(), now);
        assert_eq!(
            ids(&t),
            [
                "M:subrahmanyas-MacBook-Pro", "F:kanji", "m-kanji", "k1", "k2", "+2", "F:kunai", "F:pattaya", "F:Other",
                "M:linux", "F:whisper-master", "s1", "w1", "w2", "M:ubuntu"
            ]
        );
    }

    const DAY: i64 = 86_400_000;
    const NOW: i64 = 100 * DAY;

    fn row(id: &str, state: SessionState) -> SessionSummary {
        SessionSummary {
            id: id.into(),
            machine: "".into(),
            title: id.into(),
            project: None,
            state,
            turn_started_ms: None,
            note: None,
            account: String::new(),
        }
    }

    fn group(label: &str, rows: Vec<SessionSummary>, touched: i64) -> Group {
        let live = rows.iter().any(|r| r.state != SessionState::Ended);
        let working = rows.iter().any(|r| matches!(r.state, SessionState::Running | SessionState::AwaitingPermission));
        Group { label: label.into(), other: false, working, touched_ms: touched, path: String::new(), named: false, rows, live }
    }

    fn past(n: usize) -> Vec<SessionSummary> {
        (0..n).map(|i| row(&format!("p{i}"), SessionState::Ended)).collect()
    }

    fn machine(key: &str, groups: Vec<Group>) -> MachineIn {
        MachineIn { key: key.into(), label: key.into(), reach: Reach::Online, laptop: false, sidebar: Sidebar { groups, ..Default::default() } }
    }

    fn ids(rows: &[Row]) -> Vec<String> {
        rows.iter()
            .map(|r| match &r.node {
                Node::Machine { label, .. } => format!("M:{label}"),
                Node::Folder { label, .. } => format!("F:{label}"),
                Node::Session(s) => s.id.to_string(),
                Node::More { hidden, all, .. } => if *all { "fewer".into() } else { format!("+{hidden}") },
            })
            .collect()
    }

    #[test]
    fn this_machine_then_online_then_offline_whatever_order_they_came_in() {
        // (name, is self, reach), as a hub might list them.
        use Reach::{Offline, Online, Unknown};
        let mut v = vec![("ubuntu", false, Offline), ("pi", false, Offline), ("new", false, Unknown), ("linux", false, Online), ("mac", true, Online), ("nas", false, Online)];
        in_machine_order(&mut v, |m| (m.1, m.2));
        let names: Vec<&str> = v.iter().map(|m| m.0).collect();
        assert_eq!(names, ["mac", "linux", "nas", "new", "ubuntu", "pi"], "stable within a band");
        // This machine leads even when it is the one not answering.
        let mut v = vec![("linux", false, Online), ("mac", true, Offline)];
        in_machine_order(&mut v, |m| (m.1, m.2));
        assert_eq!(v[0].0, "mac");
        assert!(machine_band(true, Offline) < machine_band(false, Online));
        assert!(machine_band(false, Online) < machine_band(false, Unknown));
        assert!(machine_band(false, Unknown) < machine_band(false, Offline));
    }

    #[test]
    fn the_tree_puts_an_offline_machine_last() {
        let mut off = machine("ubuntu", vec![]);
        off.reach = Reach::Offline;
        let mut asking = machine("pi", vec![]);
        asking.reach = Reach::Unknown;
        let t = tree(
            &[machine("", vec![]), off, asking, machine("linux", vec![group("w", past(1), NOW)])],
            &Overrides::default(),
            &HashSet::new(),
            NOW,
        );
        assert_eq!(ids(&t), ["M:", "M:linux", "F:w", "p0", "M:pi", "M:ubuntu"]);
        // A machine nobody has heard from is drawn as unknown, never online.
        assert!(matches!(t[4].node, Node::Machine { reach: Reach::Unknown, .. }));
    }

    #[test]
    fn three_newest_then_more_and_live_always_shows() {
        let mut rows = vec![row("live", SessionState::Idle)];
        rows.extend(past(4));
        rows.push(row("late", SessionState::Running)); // older, but live
        let m = machine("a", vec![group("k", rows, NOW)]);
        let o = Overrides::default();
        let t = tree(&[m], &o, &HashSet::new(), NOW);
        assert_eq!(ids(&t), ["F:k", "live", "p0", "p1", "late", "+2"]);
        let all: HashSet<String> = [folder_key("a", "k")].into();
        let m = machine("a", vec![group("k", past(5), NOW)]);
        assert_eq!(ids(&tree(&[m], &o, &all, NOW)), ["F:k", "p0", "p1", "p2", "p3", "p4", "fewer"]);
    }

    #[test]
    fn fold_defaults_live_wins_then_a_week_then_what_you_chose() {
        let old = NOW - 8 * DAY;
        let fresh = NOW - 2 * DAY;
        let mut o = Overrides::default();
        let g = group("w", vec![row("r", SessionState::AwaitingPermission)], old);
        assert!(folder_open(&g, "f", &o, NOW));
        o.set("f", false);
        assert!(folder_open(&g, "f", &o, NOW), "a session that needs you never hides");
        let stale = group("s", past(1), old);
        let recent = group("r", past(1), fresh);
        let o = Overrides::default();
        assert!(!folder_open(&stale, "f", &o, NOW));
        assert!(folder_open(&recent, "f", &o, NOW));
        let mut o = Overrides::default();
        o.set("f", true);
        assert!(folder_open(&stale, "f", &o, NOW));
        o.set("f", false);
        assert!(!folder_open(&recent, "f", &o, NOW));
        assert!(machine_open("m:x", &Overrides::default()));
    }

    #[test]
    fn one_machine_drops_the_machine_level_and_guides_join_children() {
        let one = machine("a", vec![group("k", past(2), NOW), group("j", past(1), NOW)]);
        let t = tree(&[one], &Overrides::default(), &HashSet::new(), NOW);
        assert_eq!(ids(&t), ["F:k", "p0", "p1", "F:j", "p0"]);
        assert_eq!(t[0].depth, 0);
        assert!(t[0].kids);
        assert_eq!(t[1].rails, [true]);
        assert_eq!(t[2].rails, [false], "the guide stops at the last child");

        let a = machine("a", vec![group("k", past(1), NOW), group("j", past(1), NOW)]);
        let mut b = machine("b", vec![]);
        b.reach = Reach::Offline;
        let t = tree(&[a, b], &Overrides::default(), &HashSet::new(), NOW);
        assert_eq!(ids(&t), ["M:a", "F:k", "p0", "F:j", "p0", "M:b"]);
        assert_eq!(t[2].rails, [true, false], "the machine's guide runs past k's last child");
        assert_eq!(t[4].rails, [false, false]);
        assert!(matches!(t[5].node, Node::Machine { reach: Reach::Offline, empty: true, .. }));
        assert!(!t[5].kids);
    }
}
