// The sidebar's sessions as the approved "astra" tree
// (kunai-notes/designs/sidebar-astra): pins under a rule, then every machine
// with its folders and their sessions, joined by 1px guides with rounded
// elbows. What is a folder, what shows and what is open is
// api::sidebartree's to decide (pure, tested); this file only draws its rows.
//
// Sizes are the design's, measured from the left of the list (10 in from the
// sidebar): a level is 24 deeper, guides run at 18 + 24 per level, a machine
// row is 32 high, a folder 28, a session 29, "N more" 28. A row's trailing
// metadata gives way on hover to its own actions (+ and ...), 24px targets.

use super::astrapop::{glyph, reach_dot};
use super::{SessionSummary, Shell};
use crate::api::reach::Reach;
use crate::api::sidebar::Sidebar;
use crate::api::sidebartree::{self, Facts, MachineIn, Node, Opts, Rollup, Row, SessionNode};
use crate::model::SessionState;
use crate::theme::{self, Astra};
use crate::ui::conversation::spinner::Spinner;
use gpui::{
    AnyElement, ClickEvent, Context, Div, FontWeight, IntoElement, MouseButton, MouseDownEvent, SharedString, Stateful, div, point,
    prelude::*, px,
};
use std::collections::HashMap;

/// Each level's indent, and where its guide runs (under the parent's icon).
const STEP: f32 = 24.;
const GUIDE_X: f32 = 18.;

fn row_h(node: &Node) -> f32 {
    match node {
        Node::Machine { .. } => 32.,
        Node::Folder { .. } | Node::More { .. } => 28.,
        Node::Session(s) if s.branch.is_some() => 45.,
        Node::Session(_) => 29.,
    }
}

/// A row's guides: the lines of the levels above that run on past it, and
/// the elbow that joins it to its parent (from 3 above it for a first child),
/// 10 across at 14 down with a 6px corner.
fn guides(mut el: Div, r: &Row, h: f32, color: gpui::Rgba) -> Div {
    for (j, &goes_on) in r.rails.iter().enumerate() {
        let x = GUIDE_X + STEP * j as f32;
        if goes_on {
            el = el.child(div().absolute().left(px(x)).top_0().w(px(1.)).h(px(h)).bg(color));
        }
        if j + 1 == r.depth {
            let top = if r.first { -3. } else { 0. };
            el = el.child(
                div()
                    .absolute()
                    .left(px(x))
                    .top(px(top))
                    .w(px(10.))
                    .h(px(14. - top + 1.))
                    .border_l_1()
                    .border_b_1()
                    .border_color(color)
                    .rounded_bl(px(6.)),
            );
        }
    }
    el
}

/// The blue working ring: the running colour at 24% for the track, solid
/// for the arc, turning once a second.
pub(super) fn ring(id: &str, size: f32) -> AnyElement {
    let a = theme::astra();
    let track = gpui::Rgba { a: 0.24, ..a.blue };
    Spinner::new(SharedString::from(format!("ring-{id}")), track, a.blue).sized(size).into_any_element()
}

/// A session's mark: a peach bell while it waits, a blue ring while it
/// works, a solid blue dot for an unread result, nothing for history.
fn mark(id: &str, state: SessionState, unread: bool, side: f32, radius: f32, g: f32) -> Option<AnyElement> {
    let a = theme::astra();
    let tile = |fill: gpui::Rgba| div().flex_none().size(px(side)).rounded(px(radius)).bg(fill).flex().items_center().justify_center();
    match state {
        SessionState::AwaitingPermission => Some(tile(a.peach.0).child(glyph("a-bell-s", g, a.peach.1)).into_any_element()),
        SessionState::Running => Some(tile(a.azure.0).child(ring(id, 12.)).into_any_element()),
        _ if unread => Some(div().flex_none().w(px(side)).flex().justify_center().child(div().size(px(7.)).rounded_full().bg(a.blue)).into_any_element()),
        _ => None,
    }
}

/// What a closed machine or folder hides: the bell, the ring and the dot,
/// each with how many, only where there are any.
fn rollup(r: Rollup, gap: f32) -> Option<Div> {
    if !r.any() {
        return None;
    }
    let a = theme::astra();
    let mut out = div().flex().flex_none().items_center().gap(px(gap));
    for (state, n, unread) in [(SessionState::AwaitingPermission, r.ask, false), (SessionState::Running, r.run, false), (SessionState::Ended, r.unread, true)] {
        if n == 0 {
            continue;
        }
        let m = if unread {
            div().w(px(10.)).flex().justify_center().child(div().size(px(7.)).rounded_full().bg(a.blue)).into_any_element()
        } else {
            mark("rollup", state, false, 18., 5., 13.).unwrap_or_else(|| div().into_any_element())
        };
        out = out.child(
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(m)
                .child(div().font_family(theme::MONO).text_size(px(11.)).text_color(a.soft).child(n.to_string())),
        );
    }
    Some(out)
}

/// One of a row's 24px actions, shown on hover in place of its metadata.
fn tool(id: SharedString, name: &str, a: Astra) -> Stateful<Div> {
    super::no_drag(div().id(id))
        .size(px(24.))
        .flex_none()
        .rounded(px(6.))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(move |s| s.bg(a.hover))
        .child(glyph(name, 17., a.soft))
}

impl Shell {
    /// Opens or closes a machine or folder, and remembers that it was by hand.
    /// Folding while "View all" is on ends it, and leaves the rest open.
    fn toggle_open(&mut self, key: String, open_now: bool, cx: &mut Context<Self>) {
        if self.view_all && open_now {
            self.view_all = false;
            self.kept_open = self.open_keys.borrow().clone();
        }
        self.kept_open.remove(&key);
        self.folded.set(&key, !open_now);
        if !open_now {
            self.row_motion.borrow_mut().opened(&key, std::time::Instant::now());
        }
        let mut config = crate::config::load();
        config.collapsed = self.folded.closed.iter().cloned().collect();
        config.collapsed.sort();
        config.expanded = self.folded.open.iter().cloned().collect();
        config.expanded.sort();
        if let Err(e) = crate::config::save(&config) {
            eprintln!("kunai: could not save the sidebar's folded sections: {e}");
        }
        cx.notify();
    }

    /// "View all sessions" and "Show fewer": every group open with nothing
    /// held back, or the disclosure as it was.
    pub(super) fn toggle_view_all(&mut self, cx: &mut Context<Self>) {
        self.view_all = !self.view_all;
        self.kept_open.clear();
        cx.notify();
    }

    /// A new session in this folder, on this machine: the new-session screen,
    /// aimed there, ready to type into.
    pub(super) fn new_session_in(&mut self, machine: String, path: Option<String>, window: &mut gpui::Window, cx: &mut Context<Self>) {
        self.set_target(machine, cx);
        if let Some(p) = path {
            self.home.project = Some(p);
        }
        self.go_home(cx);
        self.home_composer.update(cx, |c, cx| c.focus(window, cx));
        cx.notify();
    }

    /// What the tree knows about each session beyond its row: who delegated
    /// it, its branch, and whether it finished unseen.
    fn session_facts(&self) -> HashMap<String, Facts> {
        let mut out: HashMap<String, Facts> = HashMap::new();
        let now = super::now_ms();
        for m in &self.live {
            let unread = self.unread.get(&m.id).map(|at| crate::api::sidebar::short_ago(now - at)).map(|s| if s.is_empty() { "now".into() } else { s });
            out.insert(m.id.clone(), Facts { parent: m.parent.clone(), branch: m.branch.clone(), unread });
        }
        for h in &self.history {
            out.entry(h.id.clone()).or_insert_with(|| Facts { parent: h.parent.clone(), branch: h.branch.clone(), unread: None });
        }
        out
    }

    /// The machines the tree is built from: one (filtered) or every machine
    /// in the fleet. Even one machine is a level of its own.
    fn tree_machines(&self) -> Vec<MachineIn> {
        let facts = self.session_facts();
        let one = |key: String, label: String, sidebar: Sidebar| MachineIn {
            // Unknown is never drawn green, this machine included (api/reach.rs).
            reach: self.machine_reach(&key),
            // A machine that reports a battery is a laptop, whatever it is called.
            laptop: sidebartree::looks_like_laptop(&label) || (key.is_empty() && cfg!(target_os = "macos")) || self.machine_has_battery(&key),
            key,
            label,
            sidebar,
            facts: facts.clone(),
        };
        if let Some(f) = &self.machine_filter {
            let label = self.machine_label(f);
            return vec![one(f.clone(), label, self.sidebar_for(Some(f.clone())))];
        }
        let machines = self.machine_labels();
        if machines.len() <= 1 {
            let (k, l) = machines.into_iter().next().unwrap_or_default();
            return vec![one(k, l, self.sidebar_for(None))];
        }
        machines.into_iter().map(|(k, l)| one(k.clone(), l, self.sidebar_for(Some(k)))).collect()
    }

    /// The sessions part of the open sidebar, appended to `list`.
    pub(super) fn render_sessions(&mut self, mut list: Stateful<Div>, sb: &Sidebar, cx: &mut Context<Self>) -> Stateful<Div> {
        // Pinned is a priority list across everything, under the nav's rule
        // (drawn full width by the sidebar, the same device as the foot's).
        let mut pins = div().flex().flex_col().flex_none();
        if sb.pinned.is_empty() {
            pins = pins.pb(px(9.));
        } else {
            pins = pins.pt(px(6.)).pb(px(7.));
            for row in sb.pinned.clone() {
                pins = pins.child(self.pin_row(row, cx));
            }
        }
        list = list.child(pins);
        let machines = self.tree_machines();
        let kept = self.kept_open.clone();
        let opts = Opts {
            overrides: Some(&self.folded),
            show_all: Some(&self.expanded),
            view_all: self.view_all,
            kept_open: Some(&kept),
            now_ms: super::now_ms(),
        };
        let rows = sidebartree::tree_with(&machines, &opts);
        // What is open now, so ending "View all" with a fold keeps the rest.
        *self.open_keys.borrow_mut() = rows
            .iter()
            .filter_map(|r| match &r.node {
                Node::Machine { key, open: true, .. } | Node::Folder { key, open: true, .. } => Some(key.clone()),
                _ => None,
            })
            .collect();
        if rows.is_empty() {
            return list;
        }
        // A row whose folder or machine was just opened comes in from it.
        let (mut machine_key, mut folder_key) = (String::new(), String::new());
        let now = std::time::Instant::now();
        for (i, r) in rows.into_iter().enumerate() {
            let gap = i > 0 && r.depth == 0;
            match &r.node {
                Node::Machine { key, .. } => machine_key = key.clone(),
                Node::Folder { key, .. } => folder_key = key.clone(),
                _ => {}
            }
            let opened = {
                let mut m = self.row_motion.borrow_mut();
                m.opened_at(&folder_key, now).or_else(|| m.opened_at(&machine_key, now))
            };
            list = list.child(self.tree_row(r, gap, opened, cx));
        }
        list
    }

    /// One row of the tree: its guides, then its content at its indent.
    fn tree_row(&mut self, r: Row, gap: bool, opened: Option<std::time::Instant>, cx: &mut Context<Self>) -> AnyElement {
        let a = theme::astra();
        let h = row_h(&r.node);
        let el = div().relative().flex_none().h(px(h)).flex().when(gap, |d| d.mt(px(6.)));
        let el = guides(el, &r, h, a.guide);
        let machine = r.machine.clone();
        let content = match r.node {
            Node::Machine { key, label, reach, laptop, open, rollup, is_self } => self.machine_row(machine, key, label, reach, laptop, open, rollup, is_self, cx),
            Node::Folder { key, label, path, count, open, other, rollup, branch } => {
                let online = !self.machine_reach(&machine).is_offline() && self.machine_reach(&machine) != Reach::Unknown || machine.is_empty();
                self.folder_row(machine, key, label, (!other && !path.is_empty() && online).then_some(path), count, open, rollup, branch, cx)
            }
            Node::Session(s) => self.tree_session(s, r.depth >= 3, opened, cx),
            Node::More { key, hidden, all } => self.more_row(key, hidden, all, cx),
        };
        el.child(div().flex_none().w(px(r.depth as f32 * STEP))).child(div().flex_1().min_w_0().child(content)).into_any_element()
    }

    /// A machine: its device with a reach dot, its name, and on the right
    /// what a closed one hides, "Checking" or "Offline", and its chevron.
    /// Offline is one muted line that does nothing.
    #[allow(clippy::too_many_arguments)]
    fn machine_row(
        &self,
        machine: String,
        key: String,
        label: String,
        reach: Reach,
        laptop: bool,
        open: bool,
        hidden: Rollup,
        is_self: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let a = theme::astra();
        let offline = reach.is_offline();
        let fixture = self.fixture_rows.is_some();
        let name = if is_self { super::home::this_machine_word(fixture).to_string() } else { label.clone() };
        let gid = SharedString::from(format!("mh-{key}"));
        let device = div()
            .relative()
            .flex_none()
            .size(px(18.))
            .child(glyph(if laptop { "a-laptop" } else { "a-server" }, 18., if offline { a.muted } else { a.soft }))
            .child(div().absolute().right(px(-3.5)).bottom(px(-1.5)).child(reach_dot(reach, 7., Some(a.side))));
        // On battery is an exception like "Offline", so it sits where that
        // word does; offline on battery replaces the word with the level it
        // was last seen at and when.
        let battery = self.machine_glyph(&machine);
        let status = match reach {
            _ if battery.is_some() => None,
            Reach::Online => None,
            Reach::Unknown => Some("Checking"),
            Reach::Offline => Some("Offline"),
        };
        let battery_tip = battery.as_ref().and_then(|g| g.tip.clone());
        let battery_el = battery.map(|g| {
            let ink = if g.warn { theme::pick(0xb8620e, 0xffab4d) } else { a.muted };
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(6.))
                .font_family(theme::MONO)
                .text_size(px(11.5))
                .font_weight(FontWeight::NORMAL)
                .text_color(ink)
                .child(crate::ui::settings::battery::small_battery(g.level, ink))
                .child(g.text)
        });
        let trailing = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(11.))
            .when(!open, |d| d.children(rollup(hidden, 11.)))
            .children(battery_el)
            .children(status.map(|s| div().text_size(px(12.)).font_weight(FontWeight::NORMAL).text_color(a.muted).child(s)))
            .when(!offline, |d| d.child(glyph(if open { "a-down-c" } else { "a-right-c" }, 14., a.muted)));
        let m = machine.clone();
        let plus = (reach == Reach::Online).then(|| {
            tool(SharedString::from(format!("mh-new-{key}")), "a-plus", a).on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                cx.stop_propagation();
                this.new_session_in(m.clone(), None, window, cx);
            }))
        });
        let has_tools = plus.is_some();
        div()
            .id(gid.clone())
            .group(gid.clone())
            .relative()
            .h(px(32.))
            .pl(px(10.))
            .pr(px(10.))
            .rounded(px(7.))
            .flex()
            .items_center()
            .gap(px(11.))
            .text_size(px(14.5))
            .font_weight(if offline { FontWeight::NORMAL } else { FontWeight::SEMIBOLD })
            .text_color(if offline { a.muted } else { a.ink })
            .when(!offline, move |d| d.cursor_pointer().hover(move |s| s.bg(a.hover)))
            .child(device)
            .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(name))
            .child(if has_tools { trailing.group_hover(gid.clone(), |s| s.invisible()) } else { trailing })
            .children(plus.map(|p| div().absolute().right(px(4.)).top(px(4.)).invisible().group_hover(gid.clone(), |s| s.visible()).child(p)))
            .tooltip(move |_, cx| {
                let word = match reach {
                    Reach::Online => "Online",
                    Reach::Unknown => "Checking",
                    Reach::Offline => "Offline",
                };
                let text = battery_tip.clone().unwrap_or_else(|| format!("{label} \u{b7} {word}"));
                crate::ui::tip::tip(text, None, cx)
            })
            .when(!offline, |d| d.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.toggle_open(key.clone(), open, cx))))
            .into_any_element()
    }

    /// A folder: an open or closed folder, its name, then a branch its work
    /// shares (or, closed, what it hides) and its count. On hover a + (a new
    /// session in it, on its machine) and its menu take the count's place.
    #[allow(clippy::too_many_arguments)]
    fn folder_row(
        &self,
        machine: String,
        key: String,
        label: String,
        path: Option<String>,
        count: usize,
        open: bool,
        hidden: Rollup,
        branch: Option<String>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let a = theme::astra();
        let gid = SharedString::from(format!("fh-{key}"));
        let summary = if open { None } else { rollup(hidden, 8.) };
        let branch_tag = match (&summary, branch) {
            (None, Some(b)) => Some(
                div()
                    .flex()
                    .min_w_0()
                    .max_w(relative_49())
                    .items_center()
                    .gap(px(4.))
                    .font_family(theme::MONO)
                    .text_size(px(11.5))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(a.muted)
                    .child(glyph("a-git", 13., a.muted))
                    .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(b)),
            ),
            _ => None,
        };
        let trailing = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(3.))
            .children(summary.map(|s| s.mr(px(5.))))
            .child(div().min_w(px(14.)).flex().justify_center().font_family(theme::MONO).text_size(px(11.5)).font_weight(FontWeight::NORMAL).text_color(a.muted).child(count.to_string()));
        let m = machine.clone();
        let plus = path.clone().map(|path| {
            tool(SharedString::from(format!("fh-new-{key}")), "a-plus", a).on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                cx.stop_propagation();
                this.new_session_in(m.clone(), Some(path.clone()), window, cx);
            }))
        });
        let k2 = key.clone();
        let more = tool(SharedString::from(format!("fh-more-{key}")), "a-more", a).on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
            cx.stop_propagation();
            let at = menu_point(ev.position().y);
            this.open_folder_menu(machine.clone(), k2.clone(), path.clone(), at, cx);
        }));
        div()
            .id(gid.clone())
            .group(gid.clone())
            .relative()
            .h(px(28.))
            .pl(px(10.))
            .pr(px(10.))
            .rounded(px(7.))
            .flex()
            .items_center()
            .gap(px(9.))
            .text_size(px(13.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(if open { a.ink } else { a.soft })
            .cursor_pointer()
            .hover(move |s| s.bg(a.hover))
            .child(glyph(if open { "a-browse" } else { "a-folder" }, 17., a.muted))
            .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(label))
            .children(branch_tag)
            .child(trailing.group_hover(gid.clone(), |s| s.invisible()))
            .child(div().absolute().right(px(4.)).top(px(2.)).flex().gap(px(1.)).invisible().group_hover(gid.clone(), |s| s.visible()).children(plus).child(more))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.toggle_open(key.clone(), open, cx)))
            .into_any_element()
    }

    /// A session in the tree: its mark (bell, ring, unread dot, or nothing
    /// for history), its title, the account on either side of a handoff, and
    /// "Needs you", a timer or an age. A child sits one step further in.
    fn tree_session(&mut self, s: SessionNode, _child: bool, opened: Option<std::time::Instant>, cx: &mut Context<Self>) -> AnyElement {
        let a = theme::astra();
        let row = s.row.clone();
        let on = self.selected.as_deref() == Some(&*row.id);
        let now = std::time::Instant::now();
        let change = self.row_motion.borrow_mut().observe(&row.id, row.state, now);
        // A turn that finished while somebody looked elsewhere is unread
        // until it is opened.
        if change.finished == Some(now) && !on {
            self.unread.insert(row.id.to_string(), super::now_ms());
        }
        let unread = s.unread.is_some();
        let live = matches!(row.state, SessionState::Running | SessionState::AwaitingPermission);
        let rid = row.id.to_string();
        let gid = SharedString::from(format!("sr-{}", row.id));
        let m = mark(&rid, row.state, unread, 21., 6., 14.);
        // The row whose menu is open keeps the hover ground while it is.
        let context = matches!(&self.overlay, Some(super::Overlay::Menu(menu)) if menu.id == rid);
        let has_mark = m.is_some();
        let tail: Option<AnyElement> = match row.state {
            SessionState::AwaitingPermission => {
                Some(div().text_size(px(11.5)).font_weight(FontWeight::MEDIUM).text_color(a.peach.1).child("Needs you").into_any_element())
            }
            SessionState::Running => {
                let text = match row.turn_started_ms {
                    Some(start) => crate::api::chat::clock(super::now_ms() - start),
                    None => row.note.clone().unwrap_or_default(),
                };
                Some(timer(text, s.provider.is_some()))
            }
            _ if unread => s.unread.clone().map(|age| timer(age, false)),
            // Agents still at work after the turn, a loop's count, "Woke".
            SessionState::Idle | SessionState::Starting => row
                .note
                .clone()
                .map(|n| div().text_size(px(12.)).font_weight(FontWeight::NORMAL).text_color(a.muted).child(n).into_any_element()),
            _ => None,
        };
        let provider = s.provider.clone().map(|p| div().flex_none().text_size(px(11.5)).font_weight(FontWeight::NORMAL).text_color(a.muted).child(p));
        // On hover the menu takes the time's place; the account names stay.
        let has_tail = tail.is_some();
        let trailing = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .children(provider)
            .child(div().flex().flex_none().when(!has_tail, |d| d.w(px(24.))).children(tail).group_hover(gid.clone(), |s| s.invisible()));
        let menu_id = rid.clone();
        let more = tool(SharedString::from(format!("sr-more-{}", row.id)), "a-more", a).on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
            cx.stop_propagation();
            let at = menu_point(ev.position().y);
            this.open_menu(&menu_id, at, window, cx);
        }));
        let title = div()
            .min_w_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .text_size(px(13.))
            .when(live || unread, |d| d.font_weight(FontWeight::MEDIUM).text_color(a.ink))
            .when(!(live || unread), |d| d.font_weight(FontWeight::NORMAL).text_color(a.soft))
            .child(row.title.clone());
        let title = match s.branch.clone() {
            Some(b) => div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(title)
                .child(div().flex().items_center().gap(px(4.)).font_family(theme::MONO).text_size(px(11.5)).text_color(a.muted).child(glyph("a-git", 13., a.muted)).child(b)),
            None => div().flex_1().min_w_0().flex().child(title),
        };
        let rid_menu = rid.clone();
        let el = div()
            .id(SharedString::from(format!("row-{}", row.id)))
            .group(gid.clone())
            .relative()
            .h(px(if s.branch.is_some() { 45. } else { 29. }))
            .pl(px(if has_mark { 8. } else { 12. }))
            .pr(px(10.))
            .rounded(px(7.))
            .flex()
            .items_center()
            .gap(px(8.))
            .cursor_pointer()
            .when(on, move |d| d.bg(a.sel).border_1().border_color(a.sel_edge))
            .when(!on && context, move |d| d.bg(a.hover))
            .when(!on, move |d| d.hover(move |s| s.bg(a.hover)))
            .children(m)
            .child(title)
            .child(trailing)
            .child(div().absolute().right(px(4.)).top(px(2.5)).invisible().group_hover(gid.clone(), |s| s.visible()).child(more))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.open_menu(&rid_menu, menu_point(ev.position.y), window, cx);
                }),
            )
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.select_row(&row, cx)));
        super::rowmotion::arrive(&rid, el, change, opened)
    }

    /// A pinned session: the pin, its workspace name or title, and its state
    /// on the right (a 20px tile while it works or waits).
    fn pin_row(&mut self, row: SessionSummary, cx: &mut Context<Self>) -> AnyElement {
        let a = theme::astra();
        let on = self.selected.as_deref() == Some(&*row.id);
        let rid = row.id.to_string();
        let workspace = self
            .live
            .iter()
            .find(|m| m.id == rid)
            .map(|m| m.workspace.clone())
            .or_else(|| self.history.iter().find(|h| h.id == rid).map(|h| h.workspace.clone()))
            .filter(|w| !w.trim().is_empty());
        let agents = self.live.iter().find(|m| m.id == rid).map(|m| m.running_agents).filter(|n| *n > 0);
        let gid = SharedString::from(format!("pin-{rid}"));
        let state_tile = mark(&rid, row.state, false, 20., 6., 14.);
        let note = agents.map(|n| if n == 1 { "1 agent".to_string() } else { format!("{n} agents") }).or_else(|| {
            matches!(row.state, SessionState::Ended | SessionState::Idle).then(|| row.note.clone()).flatten()
        });
        let menu_id = rid.clone();
        let more = tool(SharedString::from(format!("pin-more-{rid}")), "a-more", a).on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
            cx.stop_propagation();
            let at = menu_point(ev.position().y);
            this.open_menu(&menu_id, at, window, cx);
        }));
        let rid_menu = rid.clone();
        // A plain row in the nav's shape (sidebar.rs `bar`): 35 high, the
        // glyph centred in the nav tiles' 24 column at their 16.5, the label
        // at the nav's 14 medium, the note where the nav's shortcuts sit. No
        // card and no edge: it used to carry the selected look's border, so
        // it read as a text field sitting in the list. Selected, it fills
        // white like any other row; otherwise only hover grounds it.
        div()
            .id(gid.clone())
            .group(gid.clone())
            .relative()
            .flex_none()
            .h(px(35.))
            .pl(px(7.))
            .pr(px(10.))
            .rounded(px(7.))
            .flex()
            .items_center()
            .gap(px(11.))
            .text_size(px(14.))
            .line_height(px(18.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(a.ink)
            .cursor_pointer()
            .when(on, move |d| d.bg(a.sel))
            .when(!on, move |d| d.hover(move |s| s.bg(a.hover)))
            .child(div().flex_none().w(px(24.)).flex().justify_center().child(glyph("a-pin", 16.5, a.muted)))
            .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(workspace.unwrap_or_else(|| row.title.clone())))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(8.))
                    .children(state_tile)
                    .children(note.map(|n| div().text_size(px(12.5)).font_weight(FontWeight::MEDIUM).text_color(a.muted).child(n)))
                    .group_hover(gid.clone(), |s| s.invisible()),
            )
            .child(div().absolute().right(px(4.)).top(px(5.5)).invisible().group_hover(gid.clone(), |s| s.visible()).child(more))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.open_menu(&rid_menu, menu_point(ev.position.y), window, cx);
                }),
            )
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.select_row(&row, cx)))
            .into_any_element()
    }

    /// "2 more" under a folder's first sessions, or "Show fewer" once open.
    fn more_row(&self, key: String, hidden: usize, all: bool, cx: &mut Context<Self>) -> AnyElement {
        let a = theme::astra();
        let label = if all { "Show fewer".to_string() } else { format!("{hidden} more") };
        div()
            .id(SharedString::from(format!("more-{key}")))
            .h(px(28.))
            .px(px(10.))
            .rounded(px(7.))
            .flex()
            .items_center()
            .text_size(px(12.))
            .text_color(a.muted)
            .cursor_pointer()
            .hover(move |s| s.bg(a.hover).text_color(a.soft))
            .child(label)
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                if !this.expanded.remove(&key) {
                    this.expanded.insert(key.clone());
                }
                cx.notify();
            }))
            .into_any_element()
    }
}

impl Shell {
    pub(super) fn open_folder_menu(&mut self, machine: String, key: String, path: Option<String>, at: gpui::Point<gpui::Pixels>, cx: &mut Context<Self>) {
        self.set_overlay(super::Overlay::Folder { machine, key, path, at }, cx);
    }

    /// A folder's menu: New session here, and its sessions all at once (or
    /// back to the first few).
    pub(super) fn render_folder_menu(&self, machine: String, key: String, path: Option<String>, cx: &mut Context<Self>) -> Div {
        use super::astrapop::{pop, pop_row};
        let a = theme::astra();
        let all = self.expanded.contains(&key);
        let mut p = pop(232., 13.);
        if let Some(path) = path {
            p = p.child(
                pop_row("fm-new", Some(glyph("a-plus-b", 16., a.muted).into_any_element()), "New session here", None, None, false, false, 34.).on_click(
                    cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.close_overlay(window, cx);
                        this.new_session_in(machine.clone(), Some(path.clone()), window, cx);
                    }),
                ),
            );
        }
        p.child(
            pop_row(
                "fm-all",
                Some(glyph("a-history-b", 16., a.muted).into_any_element()),
                if all { "Show fewer" } else { "View all sessions" },
                None,
                None,
                false,
                false,
                34.,
            )
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.close_overlay(window, cx);
                if !this.expanded.remove(&key) {
                    this.expanded.insert(key.clone());
                    // Showing every session of a folder opens it.
                    if !this.folded.get(&key).unwrap_or(true) {
                        this.folded.set(&key, true);
                    }
                }
                cx.notify();
            })),
        )
    }
}

/// Where a row's menu opens: beside the sidebar (its width + 6), level with
/// the row (its top less 5), from a point on the row.
fn menu_point(y: gpui::Pixels) -> gpui::Point<gpui::Pixels> {
    point(px(super::sidebar::SIDEBAR_W + 6.), (y - px(19.)).max(px(12.)))
}

/// A timer or an age: JetBrains Mono 11.5, muted, right-aligned in at least
/// 32 when it follows a provider.
fn timer(text: String, after_provider: bool) -> AnyElement {
    let a = theme::astra();
    div()
        .flex_none()
        .when(after_provider, |d| d.min_w(px(32.)).flex().justify_end())
        .font_family(theme::MONO)
        .text_size(px(11.5))
        .font_weight(FontWeight::NORMAL)
        .text_color(a.muted)
        .child(text)
        .into_any_element()
}

/// The branch label's cap: 49% of the row.
fn relative_49() -> gpui::DefiniteLength {
    gpui::relative(0.49)
}
