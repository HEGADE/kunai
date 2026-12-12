// The content pane, beside the tree: one column, centred, top to bottom:
//
// - The breadcrumb: which machine (or "App") and which page, so a
//   switch is never mistaken for one on another machine.
// - The page's head: its tinted square, its name, one line on what it holds.
// - The page's sections (rows.rs), scrolling when taller than the window.
//
// And the whole of Settings as one element: the tree, then this pane.

use super::look::{self, look};
use super::rows::{self, ico};
use super::treeview::{self, machine_icon};
use super::{SettingsView, Tab};
use crate::theme;
use gpui::{AnyElement, Context, FontWeight, IntoElement, Render, Window, div, prelude::*, px};
use std::time::Instant;

/// The line under a page's name.
fn subtitle(tab: Tab) -> &'static str {
    match tab {
        Tab::Accounts => "Claude accounts and other models on this machine.",
        Tab::Network => "How your phone and other devices reach this machine.",
        Tab::Channels => "Ways to reach this machine that are not the app.",
        Tab::Automation => "Prompts that run on their own, and work left running.",
        Tab::Power => "The battery, and who hears about it when power changes.",
        Tab::GitHub => "The GitHub App reviews post as, and what they run on.",
        Tab::Xray => "Whether X-ray sends call metadata to your own PostHog, and exactly what.",
        Tab::App => "How kunai looks and listens on this computer.",
        Tab::Appearance => "Light, dark, or whatever this computer is set to.",
        Tab::Voice => "Talking to kunai, and pointing at things on screen.",
        Tab::Quick => "The panel that opens over anything.",
        Tab::Updates => "This app's version, and every machine's.",
    }
}

impl SettingsView {
    /// "This Mac > Accounts", "linux > Accounts", or "App" and where it applies.
    fn render_crumb(&self) -> AnyElement {
        let l = look();
        let row = div()
            .h(px(15.))
            .flex()
            .items_center()
            .gap(px(7.))
            .mb(px(14.))
            .text_size(px(look::LABEL))
            .line_height(px(15.))
            .text_color(l.text3)
            .whitespace_nowrap();
        let strong = |t: String| div().font_weight(FontWeight::MEDIUM).text_color(l.text2).child(t);
        if self.tab.is_app() {
            let row = row.child(ico("line-monitor", 14., l.text3)).child(strong(Tab::App.name().into()));
            return if self.tab == Tab::App {
                row.child("on this computer, for every machine").into_any_element()
            } else {
                row.child("\u{203a}").child(self.tab.name()).into_any_element()
            };
        }
        let (label, laptop, is_self) = self
            .sel()
            .map(|m| (m.info.label.clone(), self.tree_machines().iter().any(|t| t.id == m.info.id && t.laptop), m.info.is_self))
            .unwrap_or_else(|| ("This machine".into(), false, true));
        // This computer by what it is, as the tree names it, with its host
        // name after the page, quietly, so which computer it is stays visible.
        let (label, host) = super::tree::machine_name(&label, is_self);
        row.child(ico(machine_icon(laptop), 14., l.text3))
            .child(strong(label))
            .child("\u{203a}")
            .child(self.tab.name())
            .children(host.map(|h| div().min_w_0().overflow_hidden().text_ellipsis().child(format!("\u{b7} {h}"))))
            .into_any_element()
    }

    fn render_head(&self) -> AnyElement {
        let l = look();
        div()
            .flex()
            .items_center()
            .gap(px(14.))
            .child(treeview::square(self.tab, 36., 9., 19.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(div().text_size(px(22.)).line_height(px(26.)).font_weight(FontWeight::SEMIBOLD).text_color(l.text).child(self.tab.name()))
                    .child(div().mt(px(3.)).text_size(px(13.)).line_height(px(16.)).text_color(l.text2).child(subtitle(self.tab))),
            )
            .into_any_element()
    }

    /// The page's sections.
    fn render_body(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if self.tab.is_app() {
            return self.render_app_page(self.tab, window, cx);
        }
        let Some(m) = self.sel() else {
            let msg = if self.machines_loaded { "No machines yet." } else { "Reading the fleet\u{2026}" };
            return vec![rows::note(msg, None).pt(px(look::GAP)).into_any_element()];
        };
        if !m.reach.is_known() && m.last.is_offline() {
            // Offline last time; asked again just now.
            let msg = format!("{} was offline last time. Checking whether it is back\u{2026}", m.info.label);
            return vec![rows::note(msg, None).pt(px(look::GAP)).into_any_element()];
        }
        // A machine that went quiet on battery keeps its Power page: the
        // last reading, frozen, is the most useful thing to know about it.
        if m.reach.is_offline() && self.tab == Tab::Power {
            return self.render_power(window, cx);
        }
        if m.reach.is_offline() {
            let msg = format!("{} is offline. Nothing here can be changed until it is back.", m.info.label);
            return vec![rows::note(msg, None).pt(px(look::GAP)).into_any_element()];
        }
        match self.tab {
            Tab::Accounts => self.render_accounts_tab(window, cx),
            Tab::Network => self.render_network(window, cx),
            Tab::Channels => self.render_channels(window, cx),
            Tab::Automation => self.render_automation(window, cx),
            Tab::Power => self.render_power(window, cx),
            Tab::GitHub => self.render_reviews(window, cx),
            Tab::Xray => self.render_xray_export(window, cx),
            _ => Vec::new(),
        }
    }

    fn render_content(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let l = look();
        let crumb = self.render_crumb();
        let head = self.render_head();
        let body = self.render_body(window, cx);
        div()
            .id("settings-body")
            .track_scroll(&self.scroll)
            .overflow_y_scroll()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(l.bg)
            .px(px(look::PAD))
            .child(
                div()
                    .w_full()
                    .max_w(px(look::CONTENT_W))
                    .mx_auto()
                    .pt(px(look::CONTENT_TOP))
                    .pb(px(56.))
                    .flex()
                    .flex_col()
                    .child(crumb)
                    .child(head)
                    .children(body),
            )
            .into_any_element()
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.drawn = Instant::now();
        let l = look();
        if let Some(input) = self.focus_next.take() {
            Self::focus(&input, window, cx);
        }
        self.focus_drawn.set(false);
        let tree = self.render_tree(window, cx);
        let content = self.render_content(window, cx);
        // A field that had the keyboard can vanish under it (a flow moving to
        // its next row, or closing). It still holds the focus but is not on
        // screen, so Escape and every other key reach nobody. Settings
        // takes the keyboard in that case.
        if !self.focus_drawn.get() && self.field_focused(window, cx) {
            self.focus.focus(window, cx);
        }
        div()
            .id("settings")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, window, cx| this.tree_key(ev, window, cx)))
            .size_full()
            .flex()
            .bg(l.bg)
            .text_color(l.text)
            .font_family(theme::SANS)
            .child(tree)
            .child(content)
    }
}
