// The Settings tree, as data: "App" and its pages, then every machine
// with its own. Pure, so the fold rule and the order are tested without a
// window; treeview.rs draws what this returns.
//
// The fold rule is the owner's: the machine Settings is about (the one the
// window is pointed at, until another of its pages is picked) is open, and
// every other machine is folded to one row. A machine opened or closed by
// hand stays that way for the rest of the session, except that making a
// machine current opens it and folds the one it replaced, which is the
// whole point of the rule.

use super::Tab;
use crate::api::battery::Glyph;
use crate::api::reach::Reach;
use std::collections::HashMap;

/// One machine, as the tree needs it.
#[derive(Clone, Debug, Default)]
pub struct TreeMachine {
    pub id: String,
    pub label: String,
    /// What is known now: drawn.
    pub reach: Reach,
    /// What it sorts by: `reach`, or the remembered state while `reach` is
    /// unknown, so a machine that was offline last time does not start in
    /// the middle and then drop. Never drawn.
    pub order: Reach,
    pub laptop: bool,
    /// The machine the window's server runs on.
    pub is_self: bool,
    /// It has a battery (now, or when last seen): it gets a Power page.
    pub battery: bool,
    /// The small battery its heading carries while it runs on one.
    pub glyph: Option<Glyph>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Node {
    /// "App", always shown and always open.
    App,
    /// A machine's heading: open or folded.
    Machine { id: String, label: String, reach: Reach, laptop: bool, is_self: bool, open: bool, glyph: Option<Glyph> },
    /// A page: one of the app's, or one of a machine's.
    Page { machine: Option<String>, tab: Tab },
}

#[derive(Clone, Debug)]
pub struct Row {
    pub node: Node,
    pub depth: usize,
    /// As treeguide::draw reads it: whether each level's line runs on.
    pub rails: Vec<bool>,
    pub kids: bool,
}

/// What the reader opened or closed by hand, by machine id.
#[derive(Default, Clone, Debug)]
pub struct Folds {
    by_hand: HashMap<String, bool>,
}

impl Folds {
    /// Whether `id` is open when `current` is the machine Settings is about.
    pub fn is_open(&self, id: &str, current: &str) -> bool {
        self.by_hand.get(id).copied().unwrap_or(id == current)
    }

    /// The reader opened or closed `id` by hand.
    pub fn toggle(&mut self, id: &str, current: &str) {
        let open = self.is_open(id, current);
        self.by_hand.insert(id.to_string(), !open);
    }

    /// `to` became current, replacing `from`: it opens, and `from` folds,
    /// whatever either was set to by hand. Every other machine keeps the
    /// reader's choice.
    pub fn switch_current(&mut self, from: &str, to: &str) {
        if from == to {
            return;
        }
        self.by_hand.remove(from);
        self.by_hand.remove(to);
    }
}

/// What a machine is called in Settings, and the host name to show quietly
/// beside it. The machine the app runs on is "This Mac" ("This computer"
/// elsewhere): under "App", its host name read as a second, different
/// computer. Every other machine keeps its own name.
pub fn machine_name(label: &str, is_self: bool) -> (String, Option<String>) {
    if !is_self {
        return (label.to_string(), None);
    }
    let host = (!label.is_empty() && label != "This machine").then(|| label.to_string());
    (here_name().to_string(), host)
}

/// The computer the app runs on, by what it is. Add a machine's tile says
/// the same (addmachine/art.rs).
pub fn here_name() -> &'static str {
    if cfg!(target_os = "macos") { "This Mac" } else { "This computer" }
}

/// The app's pages, in the tree's order.
pub const APP_PAGES: [Tab; 4] = [Tab::Appearance, Tab::Voice, Tab::Quick, Tab::Updates];
/// Every machine's pages, in the tree's order.
pub const MACHINE_PAGES: [Tab; 6] = [Tab::Accounts, Tab::Network, Tab::Channels, Tab::Automation, Tab::GitHub, Tab::Xray];

/// One machine's pages: Power, after Automation, only for a machine with a
/// battery. A desktop or a server has no Power page at all.
pub fn machine_pages(battery: bool) -> Vec<Tab> {
    let mut out = MACHINE_PAGES.to_vec();
    if battery {
        let at = out.iter().position(|t| *t == Tab::Automation).map_or(out.len(), |i| i + 1);
        out.insert(at, Tab::Power);
    }
    out
}

fn kids(depth: usize, n: usize) -> impl Iterator<Item = (usize, Vec<bool>)> {
    (0..n).map(move |i| (depth + 1, vec![i + 1 < n]))
}

/// The whole tree, top to bottom.
pub fn rows(machines: &[TreeMachine], current: &str, folds: &Folds) -> Vec<Row> {
    let mut out = vec![Row { node: Node::App, depth: 0, rails: vec![], kids: true }];
    for ((depth, rails), tab) in kids(0, APP_PAGES.len()).zip(APP_PAGES) {
        out.push(Row { node: Node::Page { machine: None, tab }, depth, rails, kids: false });
    }
    // This machine, then the ones that answer, then the ones that do not:
    // the same order as the sidebar's.
    let mut machines: Vec<&TreeMachine> = machines.iter().collect();
    crate::api::sidebartree::in_machine_order(&mut machines, |m| (m.is_self, m.order));
    for m in machines {
        let open = folds.is_open(&m.id, current);
        out.push(Row {
            node: Node::Machine { id: m.id.clone(), label: m.label.clone(), reach: m.reach, laptop: m.laptop, is_self: m.is_self, open, glyph: m.glyph.clone() },
            depth: 0,
            rails: vec![],
            kids: open,
        });
        if open {
            let pages = machine_pages(m.battery);
            for ((depth, rails), tab) in kids(0, pages.len()).zip(pages) {
                out.push(Row { node: Node::Page { machine: Some(m.id.clone()), tab }, depth, rails, kids: false });
            }
        }
    }
    out
}

/// The pages a keyboard can move between, in the tree's order.
pub fn pages(rows: &[Row]) -> Vec<(Option<String>, Tab)> {
    rows.iter()
        .filter_map(|r| match &r.node {
            Node::App => Some((None, Tab::App)),
            Node::Page { machine, tab } => Some((machine.clone(), *tab)),
            Node::Machine { .. } => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fleet() -> Vec<TreeMachine> {
        let m = |id: &str, reach: Reach, is_self: bool| TreeMachine { id: id.into(), label: id.into(), reach, order: reach, laptop: is_self, is_self, ..Default::default() };
        vec![m("macbook", Reach::Online, true), m("linux", Reach::Online, false), m("ubuntu", Reach::Offline, false)]
    }

    fn open_machines(rows: &[Row]) -> Vec<String> {
        rows.iter()
            .filter_map(|r| match &r.node {
                Node::Machine { id, open: true, .. } => Some(id.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn only_the_current_machine_is_open() {
        let rows = rows(&fleet(), "macbook", &Folds::default());
        assert_eq!(open_machines(&rows), ["macbook"]);
        // App and its four pages, three machine headings, one machine's six pages.
        assert_eq!(rows.len(), 1 + 4 + 3 + 6);
        // The folded ones are a single row each.
        let after_linux: Vec<_> = rows.iter().skip_while(|r| !matches!(&r.node, Node::Machine { id, .. } if id == "linux")).collect();
        assert!(matches!(after_linux[1].node, Node::Machine { ref id, .. } if id == "ubuntu"));
        assert!(!after_linux[0].kids);
    }

    #[test]
    fn an_offline_machine_sorts_last() {
        let m = |id: &str, reach: Reach, is_self: bool| TreeMachine { id: id.into(), label: id.into(), reach, order: reach, laptop: false, is_self, ..Default::default() };
        let given = [m("ubuntu", Reach::Offline, false), m("linux", Reach::Online, false), m("macbook", Reach::Online, true)];
        let order: Vec<String> = rows(&given, "macbook", &Folds::default())
            .into_iter()
            .filter_map(|r| match r.node {
                Node::Machine { id, .. } => Some(id),
                _ => None,
            })
            .collect();
        assert_eq!(order, ["macbook", "linux", "ubuntu"]);
    }

    #[test]
    fn a_remembered_state_orders_but_is_not_drawn() {
        // After a restart: nothing has answered yet. ubuntu was offline last
        // time, so it sorts last at once, but it is drawn as unknown, and so
        // is linux, which was online last time.
        let m = |id: &str, order: Reach| TreeMachine { id: id.into(), label: id.into(), reach: Reach::Unknown, order, laptop: false, is_self: false, ..Default::default() };
        let given = [m("ubuntu", Reach::Offline), m("linux", Reach::Online)];
        let heads: Vec<(String, Reach)> = rows(&given, "", &Folds::default())
            .into_iter()
            .filter_map(|r| match r.node {
                Node::Machine { id, reach, .. } => Some((id, reach)),
                _ => None,
            })
            .collect();
        assert_eq!(heads, [("linux".to_string(), Reach::Unknown), ("ubuntu".to_string(), Reach::Unknown)]);
    }

    #[test]
    fn this_app_is_always_shown_with_its_pages() {
        let rows = rows(&[], "", &Folds::default());
        assert_eq!(rows[0].node, Node::App);
        let tabs: Vec<Tab> = pages(&rows).into_iter().map(|p| p.1).collect();
        assert_eq!(tabs, [Tab::App, Tab::Appearance, Tab::Voice, Tab::Quick, Tab::Updates]);
    }

    #[test]
    fn this_computer_is_named_as_this_computer() {
        let here = here_name();
        assert_eq!(machine_name("subrahmanyas-MacBook-Pro", true), (here.to_string(), Some("subrahmanyas-MacBook-Pro".to_string())));
        // No name yet: nothing to show on hover.
        assert_eq!(machine_name("This machine", true), (here.to_string(), None));
        // Every other machine keeps its own name.
        assert_eq!(machine_name("linux", false), ("linux".to_string(), None));
    }

    #[test]
    fn the_readers_toggles_win() {
        let mut f = Folds::default();
        f.toggle("linux", "macbook");
        f.toggle("macbook", "macbook");
        assert_eq!(open_machines(&rows(&fleet(), "macbook", &f)), ["linux"]);
        f.toggle("linux", "macbook");
        assert!(open_machines(&rows(&fleet(), "macbook", &f)).is_empty());
    }

    #[test]
    fn switching_the_current_machine_moves_the_open_node() {
        let mut f = Folds::default();
        // ubuntu was opened by hand and stays open through the switch.
        f.toggle("ubuntu", "macbook");
        // The reader opens linux to reach its pages, then picks one.
        f.toggle("linux", "macbook");
        f.switch_current("macbook", "linux");
        assert_eq!(open_machines(&rows(&fleet(), "linux", &f)), ["linux", "ubuntu"]);
        // And back: the MacBook opens, linux folds.
        f.switch_current("linux", "macbook");
        assert_eq!(open_machines(&rows(&fleet(), "macbook", &f)), ["macbook", "ubuntu"]);
    }

    #[test]
    fn guides_run_on_past_every_page_but_the_last() {
        let rows = rows(&fleet(), "macbook", &Folds::default());
        let mac: Vec<&Row> = rows.iter().filter(|r| matches!(&r.node, Node::Page { machine: Some(m), .. } if m == "macbook")).collect();
        assert_eq!(mac.len(), 6);
        assert!(mac[..5].iter().all(|r| r.rails == [true] && r.depth == 1));
        assert_eq!(mac[5].rails, [false]);
    }

    #[test]
    fn power_follows_automation_only_on_a_machine_with_a_battery() {
        assert!(!machine_pages(false).contains(&Tab::Power));
        let with = machine_pages(true);
        let at = with.iter().position(|t| *t == Tab::Automation).unwrap();
        assert_eq!(with[at + 1], Tab::Power);
        assert_eq!(with[at + 2], Tab::GitHub);
        let mut fleet = fleet();
        fleet[1].battery = true;
        let rows = rows(&fleet, "linux", &Folds::default());
        let tabs: Vec<Tab> = pages(&rows).into_iter().filter(|p| p.0.as_deref() == Some("linux")).map(|p| p.1).collect();
        assert!(tabs.contains(&Tab::Power));
    }
}
