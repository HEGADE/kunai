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
        if !self.folded.remove(&key) {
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
    fn new_session_in(&mut self, machine: String, path: Option<String>, window: &mut gpui::Window, cx: &mut Context<Self>) {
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
                    list = list.child(self.session_row(row, on, cx));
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
            .pl(px(10.))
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
        div()
            .id(SharedString::from(format!("mh-{key}")))
            .group("mh")
            .flex_none()
            .mt(px(14.))
            .mb(px(2.))
            .h(px(30.))
            .px(px(8.))
            .rounded(px(8.))
            .flex()
            .items_center()
            .gap(px(8.))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(HOVER)))
            .child(ico(if folded { "caret-right" } else { "caret-down" }, 11., t.text3))
            .child(div().size(px(7.)).rounded_full().bg(if offline { t.line_strong } else { t.ok }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(if offline { t.text3 } else { t.text })
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(label.to_string()),
            )
            .children(summary.map(|(s, c)| div().flex_none().font_family(theme::MONO).text_size(px(11.)).text_color(c).child(s)))
            .child(
                super::no_drag(div().id(SharedString::from(format!("mh-new-{key}"))))
                    .size(px(22.))
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .invisible()
                    .group_hover("mh", |s| s.visible())
                    .hover(|s| s.bg(theme::calm().sunk))
                    .child(ico("plus", 13., t.text2))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        this.new_session_in(k1.clone(), None, window, cx);
                    })),
            )
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.toggle_collapsed(machine_key(&k2), cx)))
    }

    fn folder_header(&self, machine: &str, g: &Group, folded: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        let key = folder_key(machine, &g.label);
        let (m, path) = (machine.to_string(), (!g.path.is_empty()).then(|| g.path.clone()));
        let count = g.rows.len();
        div()
            .id(SharedString::from(format!("fh-{key}")))
            .group("fh")
            .relative()
            .flex_none()
            .mt(px(6.))
            .h(px(26.))
            .pl(px(8.))
            .pr(px(12.))
            .rounded(px(7.))
            .flex()
            .items_center()
            .gap(px(6.))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(HOVER)))
            .child(ico(if folded { "caret-right" } else { "caret-down" }, 10., t.text3))
            .child(if g.named { ico("stack", 12., t.text3).into_any_element() } else { ico("folder-simple", 12., t.text3).into_any_element() })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .font_family(theme::MONO)
                    .text_size(px(11.5))
                    .text_color(t.text2)
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(g.label.clone()),
            )
            // Folded, it says how much is inside, so nothing is out of mind.
            // The count lines up with the times on the rows below; the + takes
            // its place on hover rather than reserving a gap beside it.
            .when(folded, |d| {
                d.child(
                    div()
                        .flex_none()
                        .font_family(theme::MONO)
                        .text_size(px(11.))
                        .text_color(t.text3)
                        .group_hover("fh", |s| s.invisible())
                        .child(count.to_string()),
                )
            })
            .when_some(path, |d, path| {
                d.child(
                    super::no_drag(div().id(SharedString::from(format!("fh-new-{key}"))))
                        .absolute()
                        .right(px(4.))
                        .top(px(3.))
                        .size(px(20.))
                        .rounded(px(6.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .invisible()
                        .group_hover("fh", |s| s.visible())
                        .hover(|s| s.bg(theme::calm().sunk))
                        .child(ico("plus", 12., t.text2))
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            cx.stop_propagation();
                            this.new_session_in(m.clone(), Some(path.clone()), window, cx);
                        })),
                )
            })
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.toggle_collapsed(key.clone(), cx)))
    }
}
