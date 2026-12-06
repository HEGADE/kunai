// The sidebar's sessions, arranged by where they live.
//
// With more than one machine, each machine is a section of its own and its
// sessions sit inside it, so a row never has to say which machine it is on
// and two machines' work is never shuffled into one list. Inside a machine
// (or on a single machine) the working sessions come first, then the
// sessions grouped by the codebase they belong to.
//
// Machines and folders fold away, and stay folded across launches, because a
// sidebar is read every few seconds and what you have put away should stay
// put. A folder offers "+" to start a new session in it, on its own machine.

use super::sidebar::{HOVER, group_label, ico};
use super::{Shell, SessionSummary};
use crate::api::sidebar::{Group, Sidebar};
use crate::theme;
use gpui::{ClickEvent, Context, Div, FontWeight, IntoElement, SharedString, Stateful, div, prelude::*, px, rgb};

/// A folder's key in the collapsed set: machine and folder, since two
/// machines often hold the same codebase.
fn folder_key(machine: &str, label: &str) -> String {
    format!("f:{machine}/{label}")
}

/// Past sessions a folder shows before "N more". Live ones always show.
const FOLDER_SHOWS: usize = 3;

fn machine_key(machine: &str) -> String {
    format!("m:{machine}")
}

impl Shell {
    /// Folds or unfolds a machine or folder, and remembers it.
    fn toggle_collapsed(&mut self, key: String, cx: &mut Context<Self>) {
        if self.folded.remove(&key) {
            self.row_motion.borrow_mut().opened(&key, std::time::Instant::now());
        } else {
            self.folded.insert(key);
        }
        let mut config = crate::config::load();
        config.collapsed = self.folded.iter().cloned().collect();
        config.collapsed.sort();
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

    /// The sessions part of the open sidebar, appended to `list`.
    pub(super) fn render_sessions(&mut self, mut list: Stateful<Div>, sb: &Sidebar, cx: &mut Context<Self>) -> Stateful<Div> {
        let selected = self.selected.clone();
        let machines = self.machine_labels();
        let fleet = machines.len() > 1 && self.fixture_rows.is_none();

        // Pinned is a priority list across everything, so it stays one list
        // above the machines; there each row does say where it is.
        if !sb.pinned.is_empty() {
            list = list.child(group_label("Pinned".into(), false));
            for row in sb.pinned.clone() {
                let on = selected.as_deref() == Some(&*row.id);
                list = list.child(self.session_row(row, on, cx));
            }
        }

        if !fleet {
            let machine = machines.first().map(|m| m.0.clone()).unwrap_or_default();
            return self.render_machine_body(list, &machine, sb, cx);
        }
        for (key, label) in machines {
            let msb = self.sidebar_for(Some(key.clone()));
            let folded = self.folded.contains(&machine_key(&key));
            list = list.child(self.machine_header(&key, &label, &msb, folded, cx));
            if !folded {
                list = self.render_machine_body(list, &key, &msb, cx);
            }
        }
        list
    }

    /// One machine's sessions: what is working, then the folders.
    fn render_machine_body(&mut self, mut list: Stateful<Div>, machine: &str, sb: &Sidebar, cx: &mut Context<Self>) -> Stateful<Div> {
        let selected = self.selected.clone();
        // Inside a machine's own section a row need not name its machine.
        let strip = |mut r: SessionSummary| {
            r.machine = "".into();
            r
        };
        if !sb.working.is_empty() {
            list = list.child(group_label("Working".into(), false));
            for row in sb.working.iter().cloned().map(strip) {
                let on = selected.as_deref() == Some(&*row.id);
                list = list.child(self.session_row(row, on, cx));
            }
        }
        if sb.groups.is_empty() && sb.working.is_empty() {
            let t = theme::calm();
            list = list.child(div().px(px(14.)).py(px(6.)).text_size(px(12.5)).text_color(t.text3).child("No sessions yet"));
            return list;
        }
        for g in &sb.groups {
            let folded = self.folded.contains(&folder_key(machine, &g.label));
            list = list.child(self.folder_header(machine, g, folded, cx));
            if !folded {
                // Live sessions always show; past ones up to FOLDER_SHOWS,
                // then one quiet row that opens the rest here, in place.
                let key = folder_key(machine, &g.label);
                let open = self.expanded.contains(&key);
                let now = std::time::Instant::now();
                let opened = {
                    let mut m = self.row_motion.borrow_mut();
                    m.opened_at(&key, now).or_else(|| m.opened_at(&machine_key(machine), now))
                };
                let mut past = 0;
                let mut hidden = 0;
                for row in g.rows.iter().cloned().map(strip) {
                    let live = row.state != crate::model::SessionState::Ended;
                    if !live {
                        past += 1;
                        if past > FOLDER_SHOWS && !open {
                            hidden += 1;
                            continue;
                        }
                    }
                    let on = selected.as_deref() == Some(&*row.id);
                    list = list.child(self.session_row_in(row, on, opened, cx));
                }
                if hidden > 0 || (open && past > FOLDER_SHOWS) {
                    list = list.child(self.more_row(key, hidden, open, cx));
                }
            }
        }
        list
    }

    /// "4 more" under a folder's newest sessions, or "Show fewer" once open.
    fn more_row(&self, key: String, hidden: usize, open: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        let label = if open { "Show fewer".to_string() } else { format!("{hidden} more") };
        div()
            .id(SharedString::from(format!("more-{key}")))
            .flex_none()
            .h(px(26.))
            .pl(px(8.))
            .rounded(px(7.))
            .flex()
            .items_center()
            .gap(px(6.))
            .text_size(px(12.5))
            .text_color(t.text3)
            .cursor_pointer()
            .hover(|s| s.bg(rgb(HOVER)).text_color(theme::calm().text2))
            .child(ico(if open { "caret-up" } else { "caret-down" }, 10., t.text3))
            .child(label)
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                if !this.expanded.remove(&key) {
                    this.expanded.insert(key.clone());
                }
                cx.notify();
            }))
    }

    /// A machine's section label: small, spaced capitals with a reachability
    /// dot, read as a section of the list rather than as one more row. How
    /// many sessions need you or are working sits at the right; the chevron
    /// and + appear only on hover, so a resting sidebar is just words.
    fn machine_header(&self, key: &str, label: &str, sb: &Sidebar, folded: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        let offline = self.machine_offline(key);
        let working = sb.working.len();
        let needs = sb.working.iter().filter(|r| r.state == crate::model::SessionState::AwaitingPermission).count();
        let summary = if needs > 0 {
            Some((format!("{needs} need{} you", if needs == 1 { "s" } else { "" }), t.ask))
        } else if working > 0 {
            Some((format!("{working} working"), t.run))
        } else if offline {
            Some(("offline".to_string(), t.text3))
        } else {
            None
        };
        let (k1, k2) = (key.to_string(), key.to_string());
        let caret_key = machine_key(key);
        div()
            .id(SharedString::from(format!("mh-{key}")))
            .group("mh")
            .relative()
            .flex_none()
            .mt(px(18.))
            .mb(px(2.))
            .h(px(24.))
            .pl(px(8.))
            .pr(px(10.))
            .rounded(px(7.))
            .flex()
            .items_center()
            .gap(px(7.))
            .cursor_pointer()
            .child(div().size(px(6.)).flex_none().rounded_full().bg(if offline { t.line_strong } else { t.ok }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text3)
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(label.to_uppercase()),
            )
            .children(summary.map(|(s, c)| {
                div().flex_none().text_size(px(11.)).text_color(c).group_hover("mh", |s| s.invisible()).child(s)
            }))
            .child(
                div()
                    .absolute()
                    .right(px(4.))
                    .top(px(2.))
                    .flex()
                    .gap(px(2.))
                    .invisible()
                    .group_hover("mh", |s| s.visible())
                    .child(
                        super::no_drag(div().id(SharedString::from(format!("mh-new-{key}"))))
                            .size(px(20.))
                            .rounded(px(6.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .hover(|s| s.bg(rgb(HOVER)))
                            .child(ico("plus", 12., t.text2))
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                cx.stop_propagation();
                                this.new_session_in(k1.clone(), None, window, cx);
                            })),
                    )
                    .child(div().size(px(20.)).flex().items_center().justify_center().child(super::rowmotion::caret(&caret_key, folded, t.text3))),
            )
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.toggle_collapsed(machine_key(&k2), cx)))
    }

    /// A folder's label: plain quiet words, no icon. Folded, it says how many
    /// sessions it holds; on hover the + (a new session in this folder, on
    /// this machine) and the chevron take that place.
    fn folder_header(&self, machine: &str, g: &Group, folded: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        let key = folder_key(machine, &g.label);
        let caret_key = key.clone();
        let (m, path) = (machine.to_string(), (!g.path.is_empty()).then(|| g.path.clone()));
        let count = g.rows.len();
        div()
            .id(SharedString::from(format!("fh-{key}")))
            .group("fh")
            .relative()
            .flex_none()
            .mt(px(10.))
            .h(px(24.))
            .pl(px(8.))
            .pr(px(10.))
            .rounded(px(7.))
            .flex()
            .items_center()
            .cursor_pointer()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.text3)
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(g.label.clone()),
            )
            .when(folded, |d| {
                d.child(div().flex_none().text_size(px(11.)).text_color(t.text3).group_hover("fh", |s| s.invisible()).child(count.to_string()))
            })
            .child(
                div()
                    .absolute()
                    .right(px(4.))
                    .top(px(2.))
                    .flex()
                    .gap(px(2.))
                    .invisible()
                    .group_hover("fh", |s| s.visible())
                    .when_some(path, |d, path| {
                        d.child(
                            super::no_drag(div().id(SharedString::from(format!("fh-new-{key}"))))
                                .size(px(20.))
                                .rounded(px(6.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .hover(|s| s.bg(rgb(HOVER)))
                                .child(ico("plus", 12., t.text2))
                                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                    cx.stop_propagation();
                                    this.new_session_in(m.clone(), Some(path.clone()), window, cx);
                                })),
                        )
                    })
                    .child(div().size(px(20.)).flex().items_center().justify_center().child(super::rowmotion::caret(&caret_key, folded, t.text3))),
            )
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.toggle_collapsed(key.clone(), cx)))
    }
}
