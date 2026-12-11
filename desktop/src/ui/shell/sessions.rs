// The sidebar's sessions, as a tree: machine > folder > session, with 1px
// guide lines and rounded elbows joining each child to its parent. With one
// machine the machine level is skipped and folders are the roots.
//
// What is a folder, what shows and what is open is api::sidebartree's to
// decide (pure, tested); this file only draws its rows. A folder's icon is
// its toggle (open or closed folder, no caret), and its count sits on the
// right. Live rows keep their tinted square and "Needs you" or a timer; past
// rows are a title alone, with their age on hover.

use super::sidebar::{hover, selected, group_label, ico, row_status};
use super::{SessionSummary, Shell};
use crate::api::sidebar::Sidebar;
use crate::api::sidebartree::{self, MachineIn, Node, Row};
use crate::model::SessionState;
use crate::theme;
use gpui::{
    AnyElement, ClickEvent, Context, Div, FontWeight, IntoElement, MouseButton, MouseDownEvent, SharedString, Stateful, div,
    prelude::*, px,
};

/// Each level's indent, and where its guide runs inside it (under the
/// parent's 16px icon, whose centre is 8 + 8 in).
const INDENT: f32 = 26.;
const GUIDE_X: f32 = 15.;
const ROW_H: f32 = 28.;

impl Shell {
    /// Opens or closes a machine or folder, and remembers that it was by hand.
    fn toggle_open(&mut self, key: String, open_now: bool, cx: &mut Context<Self>) {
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

    /// The machines the tree is built from: the fixture's, one (filtered or
    /// alone), or every machine in the fleet.
    fn tree_machines(&self, sb: &Sidebar) -> Vec<MachineIn> {
        if self.fixture_rows.is_some() {
            return sidebartree::fixture(super::now_ms());
        }
        let machines = self.machine_labels();
        let one = |key: String, label: String, sidebar: Sidebar| MachineIn {
            offline: self.machine_offline(&key),
            laptop: sidebartree::looks_like_laptop(&label),
            key,
            label,
            sidebar,
        };
        if let Some(f) = &self.machine_filter {
            let label = self.machine_label(f);
            return vec![one(f.clone(), label, self.sidebar_for(Some(f.clone())))];
        }
        if machines.len() <= 1 {
            let (k, l) = machines.into_iter().next().unwrap_or_default();
            return vec![one(k, l, self.sidebar_for(None))];
        }
        let _ = sb;
        machines.into_iter().map(|(k, l)| one(k.clone(), l, self.sidebar_for(Some(k)))).collect()
    }

    /// The sessions part of the open sidebar, appended to `list`.
    pub(super) fn render_sessions(&mut self, mut list: Stateful<Div>, sb: &Sidebar, cx: &mut Context<Self>) -> Stateful<Div> {
        let selected = self.selected.clone();
        // Pinned is a priority list across everything, so it stays one list
        // above the tree.
        if !sb.pinned.is_empty() {
            list = list.child(group_label("Pinned".into(), false));
            for row in sb.pinned.clone() {
                let on = selected.as_deref() == Some(&*row.id);
                list = list.child(self.session_row(row, on, cx));
            }
            list = list.child(div().flex_none().h(px(10.)));
        }
        let machines = self.tree_machines(sb);
        let rows = sidebartree::tree(&machines, &self.folded, &self.expanded, super::now_ms());
        if rows.is_empty() {
            // With nothing at all, the sidebar's own empty state below says
            // "No sessions yet" and where to start; saying it here as well
            // printed it twice, one above the other, on every first run.
            if self.live.is_empty() && self.history.is_empty() && self.fixture_rows.is_none() && self.offline.is_none() {
                return list;
            }
            let t = theme::calm();
            return list.child(div().px(px(10.)).py(px(6.)).text_size(px(12.5)).text_color(t.text3).child("No sessions yet"));
        }
        list = list.child(div().flex_none().h(px(8.)));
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
        let indent = r.depth as f32 * INDENT;
        let line = || div().absolute().w(px(1.)).bg(theme::calm().guide);
        let mut el = div().relative().flex_none().h(px(ROW_H)).flex().when(gap, |d| d.mt(px(3.)));
        for (j, &goes_on) in r.rails.iter().enumerate() {
            let x = j as f32 * INDENT + GUIDE_X;
            if goes_on {
                el = el.child(line().left(px(x)).top_0().h(px(ROW_H)));
            }
            if j + 1 == r.depth {
                // The elbow: down from the top, a rounded corner, across.
                el = el.child(
                    div()
                        .absolute()
                        .left(px(x))
                        .top_0()
                        .w(px(INDENT - GUIDE_X - 2.))
                        .h(px(15.))
                        .border_l_1()
                        .border_b_1()
                        .border_color(theme::calm().guide)
                        .rounded_bl(px(6.)),
                );
            }
        }
        if r.kids {
            // From under this row's icon down to its first child.
            el = el.child(line().left(px(indent + GUIDE_X)).top(px(21.)).h(px(ROW_H - 21.)));
        }
        let machine = r.machine.clone();
        let content = match r.node {
            Node::Machine { key, label, offline, laptop, open, needs, working, empty } => {
                self.machine_row(machine, key, label, offline, laptop, open, needs, working, empty, cx)
            }
            Node::Folder { key, label, path, count, open, other } => {
                self.folder_row(machine, key, label, (!other && !path.is_empty()).then_some(path), count, open, cx)
            }
            Node::Session(row) => self.tree_session(row, opened, cx),
            Node::More { key, hidden, all } => self.more_row(key, hidden, all, cx),
        };
        el.child(div().flex_none().w(px(indent))).child(div().flex_1().min_w_0().child(content)).into_any_element()
    }

    /// A machine: its icon, its name, a reachability dot. Offline says so on
    /// the right; folded, it says how many sessions need you or are working.
    #[allow(clippy::too_many_arguments)]
    fn machine_row(
        &self,
        machine: String,
        key: String,
        label: String,
        offline: bool,
        laptop: bool,
        open: bool,
        needs: usize,
        working: usize,
        empty: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = theme::calm();
        let right = if offline && (empty || !open) {
            Some(("offline".to_string(), t.text3))
        } else if !open && needs > 0 {
            Some((format!("{needs} need{} you", if needs == 1 { "s" } else { "" }), t.ask))
        } else if !open && working > 0 {
            Some((format!("{working} working"), t.run))
        } else {
            None
        };
        let dot = div().size(px(6.)).flex_none().rounded_full().ml(px(7.));
        let dot = if offline { dot.border(px(1.2)).border_color(theme::calm().faint) } else { dot.bg(theme::calm().ok) };
        let m = machine.clone();
        div()
            .id(SharedString::from(format!("mh-{key}")))
            .group("mh")
            .relative()
            .h(px(ROW_H))
            .px(px(8.))
            .rounded(px(7.))
            .flex()
            .items_center()
            .cursor_pointer()
            .hover(|s| s.bg(hover()))
            .child(ico(if laptop { "tree-laptop" } else { "tree-server" }, 16., t.text2))
            .child(
                div()
                    .ml(px(10.))
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(px(13.))
                    .font_weight(if offline { FontWeight::MEDIUM } else { FontWeight::SEMIBOLD })
                    .text_color(if offline { t.text3 } else { t.text2 })
                    .child(label),
            )
            .child(dot)
            .children(right.map(|(s, c)| {
                div().ml_auto().pl(px(8.)).flex_none().text_size(px(11.5)).text_color(c).group_hover("mh", |s| s.invisible()).child(s)
            }))
            .child(
                div().absolute().right(px(4.)).top(px(4.)).invisible().group_hover("mh", |s| s.visible()).child(
                    super::no_drag(div().id(SharedString::from(format!("mh-new-{key}"))))
                        .size(px(20.))
                        .rounded(px(6.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .hover(|s| s.bg(selected()))
                        .child(ico("plus", 12., t.text2))
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            cx.stop_propagation();
                            this.new_session_in(m.clone(), None, window, cx);
                        })),
                ),
            )
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.toggle_open(key.clone(), open, cx)))
            .into_any_element()
    }

    /// A folder: an open or closed folder icon that is its toggle, its name,
    /// and how many sessions it holds. On hover the + (a new session in it,
    /// on its machine) takes the count's place.
    #[allow(clippy::too_many_arguments)]
    fn folder_row(
        &self,
        machine: String,
        key: String,
        label: String,
        path: Option<String>,
        count: usize,
        open: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = theme::calm();
        let new_id = SharedString::from(format!("fh-new-{key}"));
        div()
            .id(SharedString::from(format!("fh-{key}")))
            .group("fh")
            .relative()
            .h(px(ROW_H))
            .px(px(8.))
            .rounded(px(7.))
            .flex()
            .items_center()
            .cursor_pointer()
            .hover(|s| s.bg(hover()))
            .child(ico(if open { "tree-folder-open" } else { "tree-folder" }, 16., t.text3))
            .child(
                div()
                    .ml(px(10.))
                    .min_w_0()
                    .flex_1()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if open { t.text } else { t.text2 })
                    .child(label),
            )
            .child(
                div()
                    .flex_none()
                    .pl(px(8.))
                    .text_size(px(11.5))
                    .text_color(t.text3)
                    .when(path.is_some(), |d| d.group_hover("fh", |s| s.invisible()))
                    .child(count.to_string()),
            )
            .when_some(path, |d, path| {
                d.child(
                    div().absolute().right(px(4.)).top(px(4.)).invisible().group_hover("fh", |s| s.visible()).child(
                        super::no_drag(div().id(new_id))
                            .size(px(20.))
                            .rounded(px(6.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .hover(|s| s.bg(selected()))
                            .child(ico("plus", 12., t.text2))
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                cx.stop_propagation();
                                this.new_session_in(machine.clone(), Some(path.clone()), window, cx);
                            })),
                    ),
                )
            })
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.toggle_open(key.clone(), open, cx)))
            .into_any_element()
    }

    /// A session in the tree. Live: its tinted square, and "Needs you" or a
    /// timer. Past: the title alone, its age only on hover.
    fn tree_session(&mut self, row: SessionSummary, opened: Option<std::time::Instant>, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::calm();
        let on = self.selected.as_deref() == Some(&*row.id);
        let now = std::time::Instant::now();
        let change = self.row_motion.borrow_mut().observe(&row.id, row.state, now);
        if change.finished == Some(now) {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(crate::ui::motion::NOTICE).await;
                let _ = this.update(cx, |_, cx| cx.notify());
            })
            .detach();
        }
        let ended = row.state == SessionState::Ended;
        let rid = row.id.to_string();
        let rid_anim = row.id.to_string();
        let gid = SharedString::from(format!("sr-{}", row.id));
        let status = row_status(&row, &t);
        let el = div()
            .id(SharedString::from(format!("row-{}", row.id)))
            .group(gid.clone())
            .h(px(ROW_H))
            .px(px(8.))
            .rounded(px(7.))
            .flex()
            .items_center()
            .text_size(px(13.))
            .cursor_pointer()
            .when(on, |d| d.bg(selected()).border_1().border_color(theme::calm().sel_line).when(!theme::is_dark(), |d| d.shadow_xs()))
            .when(!on, |d| d.hover(|s| s.bg(hover())))
            .when(!ended, |d| {
                d.child(div().flex_none().ml(px(-2.)).mr(px(10.)).child(super::rowmotion::status(&row.id, row.state, change, now)))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_color(if ended { t.text2 } else { t.text })
                    .when(ended, |d| d.group_hover(gid.clone(), |s| s.text_color(theme::calm().text)))
                    .child(row.title.clone()),
            )
            .children(status.map(|s| {
                let s = s.pl(px(8.));
                if ended { s.invisible().group_hover(gid.clone(), |s| s.visible()) } else { s }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.open_menu(&rid, ev.position, window, cx);
                }),
            )
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.select_row(&row, cx)));
        super::rowmotion::arrive(&rid_anim, el, change, opened)
    }

    /// "2 more" under a folder's newest sessions, or "Show fewer" once open.
    fn more_row(&self, key: String, hidden: usize, all: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::calm();
        let label = if all { "Show fewer".to_string() } else { format!("{hidden} more") };
        div()
            .id(SharedString::from(format!("more-{key}")))
            .h(px(ROW_H))
            .px(px(8.))
            .rounded(px(7.))
            .flex()
            .items_center()
            .text_size(px(12.5))
            .text_color(t.text3)
            .cursor_pointer()
            .hover(|s| s.bg(hover()).text_color(theme::calm().text2))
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
