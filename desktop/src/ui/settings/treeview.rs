// The Settings tree, where the app's sidebar was: "Back to sessions" at the
// top, then "App" and its pages, then every machine. What shows and
// what is open is tree.rs's to decide; this file draws it with the same
// curved guides as the session sidebar (ui/treeguide.rs).
//
// A machine's heading is its icon, its name and a reachability dot, with
// "offline" or "checking" on the right; the machine the app runs on is
// "This Mac" (or "This computer"), its host name a hover away. Pressing a
// heading opens or folds it. A
// page is a tinted square and its name; the one on screen is a white card.

use super::look::{self, Look, look};
use super::rows::{ico, tip};
use super::tree::{self, Node, TreeMachine};
use crate::api::reach::Reach;
use super::{SettingsEvent, SettingsView, Tab};
use crate::ui::treeguide::{self, Guides};
use gpui::{
    AnyElement, BoxShadow, Context, FontWeight, MouseButton, MouseDownEvent, Rgba, SharedString, Stateful, Window, div, hsla, point,
    prelude::*, px,
};

/// A heading's height and a page row's.
const HEAD_H: f32 = 32.;
const PAGE_H: f32 = 34.;
/// Each level's indent, and where its guide runs (under the heading's icon).
const INDENT: f32 = 26.;
const GUIDE_X: f32 = 15.;

/// A page's square: its tint and its icon.
pub(super) fn tint(tab: Tab, l: &Look) -> (Rgba, Rgba) {
    match tab {
        Tab::Accounts | Tab::Quick => l.tint_blue,
        Tab::Network | Tab::Updates | Tab::Power => l.tint_green,
        Tab::Channels | Tab::Voice => l.tint_purple,
        Tab::Automation | Tab::Xray => l.tint_peach,
        Tab::GitHub | Tab::App | Tab::Appearance => l.tint_grey,
    }
}

/// A page's icon, the bold cut its square carries.
pub(super) fn icon(tab: Tab) -> &'static str {
    match tab {
        Tab::Accounts => "line-user-b",
        Tab::Network => "line-globe-b",
        Tab::Channels => "line-chat-b",
        Tab::Automation => "line-clock-b",
        Tab::GitHub => "line-branch-b",
        Tab::Xray => "line-pulse-b",
        Tab::Power => "line-bolt-b",
        Tab::App => "line-monitor-b",
        Tab::Appearance => "line-theme-b",
        Tab::Voice => "line-mic-b",
        Tab::Quick => "line-kbd-b",
        Tab::Updates => "line-update-b",
    }
}

/// A tinted square with a page's icon in it.
pub(super) fn square(tab: Tab, size: f32, radius: f32, glyph: f32) -> gpui::Div {
    let l = look();
    let (fill, ink) = tint(tab, &l);
    div()
        .flex_none()
        .size(px(size))
        .rounded(px(radius))
        .bg(fill)
        .when(crate::theme::is_dark(), |d| d.border_1().border_color(l.square_line))
        .flex()
        .items_center()
        .justify_center()
        .child(ico(icon(tab), glyph, ink))
}

/// A machine's icon: a laptop for a name that reads as one, else a server.
pub(super) fn machine_icon(laptop: bool) -> &'static str {
    if laptop { "line-laptop" } else { "line-server" }
}

/// Whether a machine reads as a laptop: by its name, or it is this Mac.
pub(super) fn is_laptop(label: &str, is_self: bool) -> bool {
    crate::api::sidebartree::looks_like_laptop(label) || (is_self && cfg!(target_os = "macos"))
}

/// The white card the row on screen sits in.
fn selected(d: Stateful<gpui::Div>, l: &Look) -> Stateful<gpui::Div> {
    let shadow = if crate::theme::is_dark() {
        vec![BoxShadow { color: l.sel_ring.into(), offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(1.), inset: false }]
    } else {
        vec![
            BoxShadow { color: hsla(0., 0., 0., 0.08), offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(0.5), inset: false },
            BoxShadow { color: hsla(0., 0., 0., 0.07), offset: point(px(0.), px(1.)), blur_radius: px(3.), spread_radius: px(0.), inset: false },
        ]
    };
    d.bg(l.sel).shadow(shadow)
}

impl SettingsView {
    /// The fleet as the tree needs it.
    pub(super) fn tree_machines(&self) -> Vec<TreeMachine> {
        self.machines
            .iter()
            .map(|m| {
                let (battery, glyph) = self.machine_battery(m);
                TreeMachine {
                    id: m.info.id.clone(),
                    label: m.info.label.clone(),
                    reach: m.reach,
                    order: m.reach.or(m.last),
                    // A machine that reports a battery is a laptop, whatever
                    // it is called.
                    laptop: battery || is_laptop(&m.info.label, m.info.is_self),
                    is_self: m.info.is_self,
                    battery,
                    glyph,
                }
            })
            .collect()
    }

    /// The rows the tree shows now.
    pub(super) fn tree_rows(&self) -> Vec<tree::Row> {
        tree::rows(&self.tree_machines(), &self.sel_id(), &self.folds)
    }

    /// Opens a page: one of a machine's (picking that machine) or the app's.
    pub(super) fn open_page(&mut self, machine: Option<String>, tab: Tab, cx: &mut Context<Self>) {
        if let Some(id) = machine {
            self.pick_machine(id, cx);
        }
        self.go(tab, cx);
    }

    /// Up and down in the tree move between pages, while no field has the
    /// keyboard (a shortcut being recorded answers its keys itself).
    pub(super) fn tree_key(&mut self, ev: &gpui::KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.field_focused(window, cx) || ev.keystroke.modifiers.modified() {
            return;
        }
        let step: isize = match ev.keystroke.key.as_str() {
            "up" => -1,
            "down" => 1,
            _ => return,
        };
        let pages = tree::pages(&self.tree_rows());
        if pages.is_empty() {
            return;
        }
        let sel = self.sel_id();
        let at = pages.iter().position(|(m, t)| *t == self.tab && (self.tab.is_app() || m.as_deref() == Some(sel.as_str())));
        let next = match at {
            Some(i) => (i as isize + step).clamp(0, pages.len() as isize - 1) as usize,
            None => 0,
        };
        let (machine, tab) = pages[next].clone();
        cx.stop_propagation();
        self.open_page(machine, tab, cx);
    }

    /// Gives Settings the keyboard, so arrows and Escape reach it at once.
    pub fn take_keyboard(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
    }

    fn toggle_machine(&mut self, id: &str, cx: &mut Context<Self>) {
        let current = self.sel_id();
        self.folds.toggle(id, &current);
        cx.notify();
    }

    /// Lets an empty stretch at the top drag the window, as a title bar.
    fn drag(&self, el: Stateful<gpui::Div>, cx: &mut Context<Self>) -> Stateful<gpui::Div> {
        el.on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, ev: &MouseDownEvent, window, _| {
                if ev.click_count == 2 {
                    window.titlebar_double_click();
                } else {
                    this.dragging = true;
                }
            }),
        )
        .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, _| this.dragging = false))
        .on_mouse_move(cx.listener(|this, _, window, _| {
            if this.dragging {
                this.dragging = false;
                window.start_window_move();
            }
        }))
    }

    pub(super) fn render_tree(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let l = look();
        let back = div()
            .id("settings-back")
            .h(px(38.))
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(11.))
            .rounded(px(8.))
            .text_size(px(look::TEXT))
            .text_color(l.text2)
            .cursor_pointer()
            .hover(|s| s.bg(look().nav_hover))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .tooltip(tip("Esc"))
            .child(div().size(px(26.)).flex().items_center().justify_center().child(ico("line-back-b", 16., l.text2)))
            .child("Back to sessions")
            .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::Close)));
        // On a Mac the window's buttons sit in this corner.
        let inset = crate::ui::shell::lights_inset(window);
        let top = self
            .drag(div().id("settings-top"), cx)
            .flex_none()
            .when(inset > 0., |d| d.pt(px(30.)))
            .child(back)
            .child(div().h(px(1.)).bg(l.nav_line).mx(px(8.)).mt(px(10.)).mb(px(14.)))
            .child(
                div()
                    .px(px(8.))
                    .mb(px(8.))
                    .text_size(px(18.))
                    .line_height(px(22.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(l.text)
                    .child("Settings"),
            );

        let mut list = div().id("settings-tree").flex_1().min_h_0().overflow_y_scroll().flex().flex_col();
        for (i, r) in self.tree_rows().into_iter().enumerate() {
            let gap = i > 0 && r.depth == 0;
            list = list.child(self.tree_row(r, gap, cx));
        }
        div()
            .flex_none()
            .w(px(look::TREE_W))
            .h_full()
            .p(px(look::TREE_PAD))
            .bg(l.nav)
            .border_r_1()
            .border_color(l.nav_line)
            .flex()
            .flex_col()
            .child(top)
            .child(list)
            .into_any_element()
    }

    fn tree_row(&mut self, r: tree::Row, gap: bool, cx: &mut Context<Self>) -> AnyElement {
        let l = look();
        let head = !matches!(r.node, Node::Page { .. });
        let h = if head { HEAD_H } else { PAGE_H };
        let el = div().relative().flex_none().h(px(h)).flex().when(gap, |d| d.mt(px(10.)));
        let guides = Guides { indent: INDENT, x: GUIDE_X, row_h: h, kid_from: 26., color: l.guide };
        let el = treeguide::draw(el, &r.rails, r.depth, r.kids, guides);
        let content = match r.node {
            Node::App => self.app_head(cx),
            Node::Machine { id, label, reach, laptop, is_self, open: _, glyph } => self.machine_head(id, label, reach, laptop, is_self, glyph, cx),
            Node::Page { machine, tab } => self.page_row(machine, tab, cx),
        };
        el.child(div().flex_none().w(px(r.depth as f32 * INDENT))).child(div().flex_1().min_w_0().child(content)).into_any_element()
    }

    fn app_head(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let l = look();
        let on = self.tab == Tab::App;
        let d = div()
            .id("tree-app")
            .h(px(HEAD_H))
            .px(px(8.))
            .flex()
            .items_center()
            .rounded(px(8.))
            .text_size(px(13.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(if on { l.text } else { l.text2 })
            .cursor_pointer()
            .child(div().mr(px(10.)).flex().child(ico("line-monitor", 16., l.text2)))
            .child(Tab::App.name())
            .on_click(cx.listener(|this, _, _, cx| this.open_page(None, Tab::App, cx)));
        if on { selected(d, &l) } else { d.hover(|s| s.bg(look().nav_hover)) }.into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn machine_head(&mut self, id: String, label: String, reach: Reach, laptop: bool, is_self: bool, glyph: Option<crate::api::battery::Glyph>, cx: &mut Context<Self>) -> AnyElement {
        let l = look();
        // Only offline dims the name: one still being asked may well answer.
        let online = !reach.is_offline();
        let ink = if online { l.text2 } else { l.text3 };
        // Green only for an answer in this run; a neutral dot while asking;
        // an empty ring for no answer.
        let dot = div().flex_none().ml(px(7.)).size(px(6.)).rounded_full();
        let dot = match reach {
            Reach::Online => dot.bg(l.ok),
            Reach::Unknown => dot.bg(l.off),
            Reach::Offline => dot.border(px(1.2)).border_color(l.text3),
        };
        let note = match reach {
            Reach::Offline => Some("offline"),
            Reach::Unknown => Some("checking"),
            Reach::Online => None,
        };
        // Running on battery is an exception like "offline", so it sits where
        // that word does; offline on battery replaces the word with the last
        // level and when it was heard from.
        let side = match &glyph {
            Some(g) => Some(super::battery::tree_glyph(g, 11.5).ml_auto().pl(px(8.)).into_any_element()),
            None => note.map(|n| div().ml_auto().pl(px(8.)).flex_none().text_size(px(11.5)).font_weight(FontWeight::NORMAL).text_color(l.text3).child(n).into_any_element()),
        };
        let tip_text = glyph.as_ref().and_then(|g| g.tip.clone());
        // A long host name was cut off too; it is one hover away now.
        let (label, host) = tree::machine_name(&label, is_self);
        let host = tip_text.or(host);
        let key = id.clone();
        div()
            .id(SharedString::from(format!("tree-machine-{id}")))
            .h(px(HEAD_H))
            .px(px(8.))
            .flex()
            .items_center()
            .rounded(px(8.))
            .text_size(px(13.))
            .font_weight(if online { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
            .text_color(ink)
            .whitespace_nowrap()
            .cursor_pointer()
            .hover(|s| s.bg(look().nav_hover))
            .child(div().mr(px(10.)).flex().child(ico(machine_icon(laptop), 16., ink)))
            .child(div().min_w_0().overflow_hidden().text_ellipsis().child(label))
            .child(dot)
            .children(side)
            .when_some(host, |d, h| d.tooltip(tip(&h)))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_machine(&key, cx)))
            .into_any_element()
    }

    fn page_row(&mut self, machine: Option<String>, tab: Tab, cx: &mut Context<Self>) -> AnyElement {
        let l = look();
        let on = self.tab == tab && (machine.is_none() || machine.as_deref() == Some(self.sel_id().as_str()));
        // Somebody waiting to be let in blocks a person on the other end, so
        // the current machine's Channels says so from anywhere in the tree.
        let waiting: usize = if tab == Tab::Channels && machine.as_deref() == Some(self.sel_id().as_str()) {
            self.chan.channels.iter().map(|c| c.waiting.len()).sum()
        } else {
            0
        };
        let id = format!("tree-{}-{}", machine.as_deref().unwrap_or("app"), tab.name().to_lowercase().replace(' ', "-"));
        let d = div()
            .id(SharedString::from(id))
            .h(px(PAGE_H))
            .px(px(8.))
            .flex()
            .items_center()
            .rounded(px(8.))
            .text_size(px(look::TEXT))
            .text_color(l.text)
            .when(on, |d| d.font_weight(FontWeight::MEDIUM))
            .whitespace_nowrap()
            .cursor_pointer()
            .child(square(tab, 22., 6., 12.).mr(px(10.)))
            .child(tab.name())
            .when(waiting > 0, |d| {
                d.child(div().ml_auto().pl(px(8.)).text_size(px(11.5)).font_weight(FontWeight::MEDIUM).text_color(l.tint_peach.1).child(format!("{waiting} waiting")))
            })
            .on_click(cx.listener(move |this, _, _, cx| this.open_page(machine.clone(), tab, cx)));
        if on { selected(d, &l) } else { d.hover(|s| s.bg(look().nav_hover)) }.into_any_element()
    }
}
