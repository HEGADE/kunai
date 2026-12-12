// The sidebar's session list as a tree: machine > folder > session, flattened
// into rows the renderer draws top to bottom (ui/shell/sessions.rs), each
// carrying its depth and which guide lines run past it. This is the approved
// "astra" sidebar (kunai-notes/designs/sidebar-astra).
//
// Every machine is a level of its own, even when there is only one ("This
// Mac"), this machine first, then those that answer, those being asked, and
// those that do not (`in_machine_order`). An offline machine is one line with
// nothing under it.
//
// Folding has defaults, and what the person opened or closed by hand wins and
// is remembered (config). A folder with a session at work or an unread result
// is open (a session that needs you never hides, even folded by hand), any
// other folder only if something in it happened in the last week; with three
// sessions or fewer on one machine everything is open. A machine is open when
// it is this one or holds live or unread work. A closed ancestor shows what
// it hides as totals: waiting, working, unread.
//
// Folders sort by the most urgent thing in them (waiting, working, unread,
// history), then by how recently they were touched, then by name, Other last.
// Inside a folder whole families do the same: a delegated child sits right
// under its parent, one step further in.

use super::reach::Reach;
use super::sidebar::{Group, Sidebar};
use crate::model::{SessionState, SessionSummary};
use std::collections::{HashMap, HashSet};

/// Sessions a folder shows before "N more". A live or unread session always
/// shows, even past this, with the parent its handoff needs.
pub const FOLDER_SHOWS: usize = 3;
/// A folder untouched for longer than this starts closed.
pub const RECENT_MS: i64 = 7 * 86_400_000;
/// At most this many sessions on a single machine opens every folder.
pub const SMALL: usize = 3;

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
    pub fn get(&self, key: &str) -> Option<bool> {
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

/// What the tree needs to know about a session beyond its row.
#[derive(Clone, Debug, Default)]
pub struct Facts {
    /// The session that delegated it ("" for none).
    pub parent: String,
    /// The branch its checkout is on.
    pub branch: String,
    /// Finished and not opened since: how long ago it finished ("5m").
    pub unread: Option<String>,
}

/// How urgent a session is: waiting on you, working, an unread result, or
/// history. Lower sorts first.
pub fn priority(row: &SessionSummary, unread: bool) -> u8 {
    match row.state {
        SessionState::AwaitingPermission => 0,
        SessionState::Running => 1,
        _ if unread => 2,
        _ => 3,
    }
}

/// The totals a closed ancestor shows for what it hides.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rollup {
    pub ask: usize,
    pub run: usize,
    pub unread: usize,
}

impl Rollup {
    fn add(&mut self, row: &SessionSummary, unread: bool) {
        match priority(row, unread) {
            0 => self.ask += 1,
            1 => self.run += 1,
            2 => self.unread += 1,
            _ => {}
        }
    }

    pub fn any(&self) -> bool {
        self.ask + self.run + self.unread > 0
    }

    fn sum(mut self, o: Rollup) -> Rollup {
        self.ask += o.ask;
        self.run += o.run;
        self.unread += o.unread;
        self
    }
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
    /// By session id.
    pub facts: HashMap<String, Facts>,
}

#[derive(Clone, Debug)]
pub enum Node {
    Machine { key: String, label: String, reach: Reach, laptop: bool, open: bool, rollup: Rollup, is_self: bool },
    Folder { key: String, label: String, path: String, count: usize, open: bool, other: bool, rollup: Rollup, branch: Option<String> },
    Session(SessionNode),
    /// "N more" under a folder's first few, or "Show fewer" once it shows all.
    More { key: String, hidden: usize, all: bool },
}

#[derive(Clone, Debug)]
pub struct SessionNode {
    pub row: SessionSummary,
    /// Finished and not yet opened: its age.
    pub unread: Option<String>,
    /// The account named beside a handoff's title ("Claude" on the parent,
    /// "Codex" on the child), only for handoffs.
    pub provider: Option<String>,
    /// Its branch, said under the title when one folder holds several
    /// worktrees.
    pub branch: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Row {
    pub node: Node,
    /// The machine this row is on (its key).
    pub machine: String,
    pub depth: usize,
    /// For each guide column 0..depth: whether its line runs on below this row.
    pub rails: Vec<bool>,
    /// Has children shown under it.
    pub kids: bool,
    /// The first child of its parent (its guide starts 3 above it).
    pub first: bool,
}

/// How the whole list is asked for.
#[derive(Default)]
pub struct Opts<'a> {
    pub overrides: Option<&'a Overrides>,
    /// Folders opened past their first few.
    pub show_all: Option<&'a HashSet<String>>,
    /// "View all sessions": every group open, nothing held back.
    pub view_all: bool,
    /// Groups left open by ending a "View all" with a fold (not remembered).
    pub kept_open: Option<&'a HashSet<String>>,
    pub now_ms: i64,
}

impl Opts<'_> {
    fn manual(&self, key: &str) -> Option<bool> {
        self.overrides.and_then(|o| o.get(key)).or_else(|| self.kept_open.and_then(|k| k.contains(key).then_some(true)))
    }
}

/// A branch a checkout sits on by default, never worth a label.
fn default_branch(b: &str) -> bool {
    matches!(b, "" | "main" | "master" | "trunk")
}

/// Whether a folder shows its sessions.
pub fn folder_open(g: &Group, key: &str, o: &Overrides, now_ms: i64) -> bool {
    folder_open_with(g, key, &Opts { overrides: Some(o), now_ms, ..Default::default() }, false, false)
}

fn folder_open_with(g: &Group, key: &str, opts: &Opts, unread: bool, small: bool) -> bool {
    // A session at work, above all one waiting on you, never hides.
    if g.working || opts.view_all {
        return true;
    }
    if let Some(v) = opts.manual(key) {
        return v;
    }
    unread || small || (g.touched_ms > 0 && opts.now_ms - g.touched_ms <= RECENT_MS)
}

/// Whether a machine shows its folders when nobody said: this one, or one
/// with live or unread work.
pub fn machine_open(key: &str, o: &Overrides, default: bool) -> bool {
    o.get(key).unwrap_or(default)
}

struct T {
    node: Node,
    kids: Vec<T>,
}

fn facts_of<'a>(m: &'a MachineIn, id: &str) -> Option<&'a Facts> {
    m.facts.get(id)
}

/// A folder's rows as families (a parent and the children it delegated),
/// most urgent family first, in the order they came within a priority.
fn families(m: &MachineIn, rows: &[SessionSummary]) -> Vec<Vec<SessionSummary>> {
    let present: HashSet<&str> = rows.iter().map(|r| &*r.id).collect();
    let parent_of = |id: &str| facts_of(m, id).map(|f| f.parent.as_str()).filter(|p| !p.is_empty() && present.contains(p));
    let mut fams: Vec<Vec<SessionSummary>> = Vec::new();
    for r in rows.iter().filter(|r| parent_of(&r.id).is_none()) {
        let mut fam = vec![r.clone()];
        fam.extend(rows.iter().filter(|c| parent_of(&c.id) == Some(&*r.id)).cloned());
        fams.push(fam);
    }
    let unread = |r: &SessionSummary| facts_of(m, &r.id).is_some_and(|f| f.unread.is_some());
    fams.sort_by_key(|f| f.iter().map(|r| priority(r, unread(r))).min().unwrap_or(3));
    fams
}

fn folder_tree(m: &MachineIn, g: &Group, opts: &Opts, small: bool) -> (T, u8) {
    let key = folder_key(&m.key, &g.label);
    let unread_of = |r: &SessionSummary| facts_of(m, &r.id).and_then(|f| f.unread.clone());
    let mut rollup = Rollup::default();
    for r in &g.rows {
        rollup.add(r, unread_of(r).is_some());
    }
    let urgency = g.rows.iter().map(|r| priority(r, unread_of(r).is_some())).min().unwrap_or(3);
    let open = folder_open_with(g, &key, opts, rollup.unread > 0, small);
    // One branch for all its live work is said on the folder; several are
    // said under each title.
    let live_branches: HashSet<&str> = g
        .rows
        .iter()
        .filter(|r| r.state != SessionState::Ended)
        .filter_map(|r| facts_of(m, &r.id).map(|f| f.branch.as_str()))
        .filter(|b| !default_branch(b))
        .collect();
    let folder_branch = (live_branches.len() == 1).then(|| live_branches.iter().next().unwrap().to_string());
    let multi = live_branches.len() > 1;
    let mut kids = Vec::new();
    if open {
        let all = opts.view_all || opts.show_all.is_some_and(|s| s.contains(&key));
        let fams = families(m, &g.rows);
        let flat: Vec<(usize, &SessionSummary)> = fams.iter().enumerate().flat_map(|(fi, f)| f.iter().map(move |r| (fi, r))).collect();
        // Which rows show: the first few, anything live or unread, and the
        // parent of any child that shows.
        let mut shown: Vec<bool> =
            flat.iter().enumerate().map(|(i, (_, r))| all || i < FOLDER_SHOWS || r.state != SessionState::Ended || unread_of(r).is_some()).collect();
        for i in 0..flat.len() {
            if shown[i]
                && let Some(p) = flat.iter().position(|(fi, _)| *fi == flat[i].0)
            {
                shown[p] = true;
            }
        }
        let hidden = shown.iter().filter(|s| !**s).count();
        for (fi, fam) in fams.iter().enumerate() {
            let base = flat.iter().position(|(f, _)| *f == fi).unwrap_or(0);
            let handoff = fam.len() > 1;
            let provider = |r: &SessionSummary| handoff.then(|| if r.account.is_empty() { "Claude".to_string() } else { r.account.clone() });
            let node = |r: &SessionSummary| SessionNode {
                row: r.clone(),
                unread: unread_of(r),
                provider: provider(r),
                branch: multi.then(|| facts_of(m, &r.id).map(|f| f.branch.clone()).filter(|b| !default_branch(b))).flatten(),
            };
            if !shown[base] {
                continue;
            }
            let children: Vec<T> = fam[1..]
                .iter()
                .enumerate()
                .filter(|(ci, _)| shown[base + 1 + ci])
                .map(|(_, c)| T { node: Node::Session(node(c)), kids: vec![] })
                .collect();
            kids.push(T { node: Node::Session(node(&fam[0])), kids: children });
        }
        if !opts.view_all && (hidden > 0 || (all && g.rows.len() > FOLDER_SHOWS)) {
            kids.push(T { node: Node::More { key: key.clone(), hidden, all: hidden == 0 }, kids: vec![] });
        }
    }
    let node = Node::Folder {
        key,
        label: g.label.clone(),
        path: g.path.clone(),
        count: g.rows.len(),
        open,
        other: g.other,
        rollup,
        branch: folder_branch,
    };
    (T { node, kids }, urgency)
}

fn machine_tree(m: &MachineIn, opts: &Opts, single: bool) -> T {
    let key = machine_key(&m.key);
    let is_self = m.key.is_empty();
    let offline = m.reach.is_offline();
    let total: usize = m.sidebar.groups.iter().map(|g| g.rows.len()).sum();
    let small = single && total <= SMALL;
    let mut folders: Vec<(T, u8, i64, String, bool)> = m
        .sidebar
        .groups
        .iter()
        .filter(|g| !g.rows.is_empty())
        .map(|g| {
            let (t, u) = folder_tree(m, g, opts, small);
            (t, u, g.touched_ms, g.label.to_lowercase(), g.other)
        })
        .collect();
    // Most urgent first, then most recently touched, then by name; Other last.
    folders.sort_by(|a, b| a.4.cmp(&b.4).then(a.1.cmp(&b.1)).then(b.2.cmp(&a.2)).then(a.3.cmp(&b.3)));
    let rollup = folders.iter().fold(Rollup::default(), |acc, f| match &f.0.node {
        Node::Folder { rollup, .. } => acc.sum(*rollup),
        _ => acc,
    });
    let open = !offline
        && (opts.view_all || opts.manual(&key).unwrap_or(is_self || rollup.any() || small));
    let node = Node::Machine { key, label: m.label.clone(), reach: m.reach, laptop: m.laptop, open, rollup, is_self };
    let kids = if open { folders.into_iter().map(|f| f.0).collect() } else { vec![] };
    T { node, kids }
}

fn flatten(t: T, machine: &str, depth: usize, rails: Vec<bool>, first: bool, out: &mut Vec<Row>) {
    let n = t.kids.len();
    out.push(Row { node: t.node, machine: machine.to_string(), depth, rails: rails.clone(), kids: n > 0, first });
    for (i, k) in t.kids.into_iter().enumerate() {
        let mut r = rails.clone();
        r.push(i + 1 < n);
        flatten(k, machine, depth + 1, r, i == 0, out);
    }
}

/// The whole list. `show_all` holds the folders opened past their first few.
pub fn tree(machines: &[MachineIn], o: &Overrides, show_all: &HashSet<String>, now_ms: i64) -> Vec<Row> {
    tree_with(machines, &Opts { overrides: Some(o), show_all: Some(show_all), now_ms, ..Default::default() })
}

pub fn tree_with(machines: &[MachineIn], opts: &Opts) -> Vec<Row> {
    let mut out = Vec::new();
    // The hub's key is empty: it is the machine this window's server runs on.
    let mut machines: Vec<&MachineIn> = machines.iter().collect();
    in_machine_order(&mut machines, |m| (m.key.is_empty(), m.reach));
    let single = machines.len() == 1;
    for m in machines {
        flatten(machine_tree(m, opts, single), &m.key, 0, vec![], false, &mut out);
    }
    out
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

/// Whether a machine's name reads as a laptop, for its icon.
pub fn looks_like_laptop(label: &str) -> bool {
    let l = label.to_lowercase();
    ["mac", "book", "laptop", "air", "thinkpad"].iter().any(|w| l.contains(w))
}

#[cfg(test)]
mod tests {
    use super::*;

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
        MachineIn {
            key: key.into(),
            label: key.into(),
            reach: Reach::Online,
            laptop: false,
            sidebar: Sidebar { groups, ..Default::default() },
            facts: HashMap::new(),
        }
    }

    fn ids(rows: &[Row]) -> Vec<String> {
        rows.iter()
            .map(|r| match &r.node {
                Node::Machine { label, .. } => format!("M:{label}"),
                Node::Folder { label, .. } => format!("F:{label}"),
                Node::Session(s) => s.row.id.to_string(),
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
    fn the_tree_puts_an_offline_machine_last_on_one_line() {
        let mut off = machine("ubuntu", vec![group("u", past(1), NOW)]);
        off.reach = Reach::Offline;
        let mut asking = machine("pi", vec![]);
        asking.reach = Reach::Unknown;
        let live = machine("linux", vec![group("w", vec![row("r", SessionState::Running)], NOW)]);
        let t = tree(&[machine("", vec![]), off, asking, live], &Overrides::default(), &HashSet::new(), NOW);
        assert_eq!(ids(&t), ["M:", "M:linux", "F:w", "r", "M:pi", "M:ubuntu"]);
        // A machine nobody has heard from is drawn as unknown, never online.
        assert!(matches!(t[4].node, Node::Machine { reach: Reach::Unknown, .. }));
        // Offline: one line, never opened, even when asked to.
        let mut o = Overrides::default();
        o.set("m:ubuntu", true);
        let mut off = machine("ubuntu", vec![group("u", past(1), NOW)]);
        off.reach = Reach::Offline;
        assert_eq!(ids(&tree(&[off], &o, &HashSet::new(), NOW)), ["M:ubuntu"]);
    }

    #[test]
    fn three_first_then_more_and_live_always_shows() {
        let mut rows = vec![row("live", SessionState::Idle)];
        rows.extend(past(4));
        rows.push(row("late", SessionState::Running)); // older, but live
        let mut o = Overrides::default();
        o.set("m:a", true);
        let m = machine("a", vec![group("k", rows, NOW)]);
        let t = tree(&[m], &o, &HashSet::new(), NOW);
        // The working one is the most urgent family, so it leads.
        assert_eq!(ids(&t), ["M:a", "F:k", "late", "live", "p0", "+3"]);
        let all: HashSet<String> = [folder_key("a", "k")].into();
        let m = machine("a", vec![group("k", past(5), NOW)]);
        assert_eq!(ids(&tree(&[m], &o, &all, NOW)), ["M:a", "F:k", "p0", "p1", "p2", "p3", "p4", "fewer"]);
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
        assert!(machine_open("m:x", &Overrides::default(), true));
        assert!(!machine_open("m:x", &Overrides::default(), false));
    }

    #[test]
    fn one_machine_keeps_its_level_and_guides_join_children() {
        let one = machine("a", vec![group("k", past(2), NOW), group("j", past(1), NOW)]);
        let mut o = Overrides::default();
        o.set("m:a", true);
        let t = tree(&[one], &o, &HashSet::new(), NOW);
        // Three sessions on one machine: everything open.
        assert_eq!(ids(&t), ["M:a", "F:j", "p0", "F:k", "p0", "p1"]);
        assert_eq!(t[0].depth, 0);
        assert!(t[1].kids && t[1].first);
        assert_eq!(t[2].rails, [true, false]);
        assert_eq!(t[5].rails, [false, false], "the guide stops at the last child");
    }

    #[test]
    fn a_closed_ancestor_says_what_it_hides() {
        let rows = vec![row("ask", SessionState::AwaitingPermission), row("run", SessionState::Running), row("old", SessionState::Ended)];
        let mut m = machine("b", vec![group("k", rows, NOW)]);
        m.facts.insert("old".into(), Facts { unread: Some("5m".into()), ..Default::default() });
        let mut o = Overrides::default();
        o.set("m:b", false);
        let t = tree(&[m], &o, &HashSet::new(), NOW);
        assert_eq!(ids(&t), ["M:b"]);
        assert!(matches!(t[0].node, Node::Machine { rollup: Rollup { ask: 1, run: 1, unread: 1 }, open: false, .. }));
    }

    #[test]
    fn folders_sort_by_urgency_and_children_nest_under_their_parent() {
        let quiet = group("quiet", past(1), NOW);
        let busy = group("busy", vec![row("kid", SessionState::Running), row("dad", SessionState::Running), row("x", SessionState::Idle)], NOW - DAY);
        let mut m = machine("", vec![quiet, busy]);
        m.facts.insert("kid".into(), Facts { parent: "dad".into(), branch: "feat/x".into(), ..Default::default() });
        m.facts.insert("dad".into(), Facts { branch: "feat/x".into(), ..Default::default() });
        let mut o = Overrides::default();
        o.set("f:/quiet", true);
        let t = tree(&[m], &o, &HashSet::new(), NOW);
        assert_eq!(ids(&t), ["M:", "F:busy", "dad", "kid", "x", "F:quiet", "p0"]);
        assert_eq!(t[3].depth, t[2].depth + 1, "the child sits one step in");
        assert!(matches!(&t[1].node, Node::Folder { branch: Some(b), .. } if b == "feat/x"), "one shared branch is said on the folder");
        let Node::Session(kid) = &t[3].node else { panic!() };
        assert_eq!(kid.provider.as_deref(), Some("Claude"));
    }

    #[test]
    fn view_all_opens_everything_and_holds_nothing_back() {
        let mut o = Overrides::default();
        o.set("m:a", false);
        let m = machine("a", vec![group("k", past(5), NOW - 30 * DAY)]);
        let t = tree_with(&[m], &Opts { overrides: Some(&o), view_all: true, now_ms: NOW, ..Default::default() });
        assert_eq!(ids(&t), ["M:a", "F:k", "p0", "p1", "p2", "p3", "p4"]);
    }
}
