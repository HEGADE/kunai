// Settings, docked on the right edge of the window the way the sidebar is
// docked on the left. Opening it slides it in and the main area narrows to
// make room; closing it slides it out and gives the room back. Nothing dims
// and nothing is covered: the conversation stays usable beside it, and the
// main area keeps whatever it was showing.
//
// The slide is the panel's width growing from nothing, with the panel's
// content pinned to its own left edge, so the content travels in from the
// right rather than being squeezed. It is a timed transition (motion::DOCK):
// it has a known start and end, and a toggle mid-way starts from where the
// panel is rather than jumping.

use super::Shell;
use crate::ui::motion;
use crate::ui::settings::{SettingsEvent, SettingsView};
use gpui::{AnyElement, Context, Entity, Window, div, prelude::*, px};
use std::time::Instant;

/// The panel's width when open (the panel's own look says the same).
const WIDTH: f32 = 400.;
/// The panel inside: the width less the hairline on its left edge.
const INNER: f32 = WIDTH - 1.;

#[derive(Default)]
pub(super) struct Dock {
    open: bool,
    /// When it last started moving, and how far open it was then (0..1).
    since: Option<(Instant, f32)>,
    /// Opening Settings folded the sidebar, so closing it unfolds it again.
    /// False when the sidebar was already folded, or once the reader folds or
    /// unfolds it by hand while Settings is open: then it is theirs to keep.
    folded_sidebar: bool,
}

impl Dock {
    /// How far open the panel is now, 0 shut to 1 open, and whether it is
    /// still moving.
    fn progress(&self, cx: &gpui::App) -> (f32, bool) {
        let to = if self.open { 1. } else { 0. };
        let Some((at, from)) = self.since else { return (to, false) };
        let ease = if self.open { motion::ease_out } else { motion::ease_in };
        match motion::progress(at, motion::DOCK, ease, cx) {
            Some(p) => (motion::lerp(from, to, p), true),
            None => (to, false),
        }
    }
}

impl Shell {
    pub(super) fn settings_open(&self) -> bool {
        self.dock.open
    }

    /// The Settings view, built the first time it is needed (and again after
    /// the machine new sessions start on changes, which drops it).
    fn settings(&mut self, cx: &mut Context<Self>) -> Entity<SettingsView> {
        if let Some(v) = &self.settings_view {
            return v.clone();
        }
        let client = self.view_client.clone();
        let v = cx.new(|cx| SettingsView::new(client, cx));
        self._subscriptions.push(cx.subscribe(&v, |this, _, ev: &SettingsEvent, cx| match ev {
            SettingsEvent::Close => this.close_settings(cx),
        }));
        if self.dock.open {
            v.update(cx, |v, cx| v.refresh(cx));
        }
        self.settings_view = Some(v.clone());
        v
    }

    fn move_dock(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.dock.open == open {
            return;
        }
        let (now, _) = self.dock.progress(cx);
        self.dock.open = open;
        self.dock.since = Some((Instant::now(), now));
        // Settings and the sidebar on screen together left the conversation a
        // strip between them, so opening Settings folds the sidebar to its
        // rail, and closing it gives the sidebar back.
        if open {
            self.dock.folded_sidebar = !self.collapsed;
            self.collapsed = true;
        } else if std::mem::take(&mut self.dock.folded_sidebar) {
            self.collapsed = false;
        }
        cx.notify();
    }

    /// The reader folded or unfolded the sidebar themselves: closing Settings
    /// leaves it as they set it.
    pub(super) fn sidebar_set_by_hand(&mut self) {
        self.dock.folded_sidebar = false;
    }

    /// Slides Settings in, and returns it so a caller can point it somewhere.
    pub(super) fn open_settings(&mut self, cx: &mut Context<Self>) -> Entity<SettingsView> {
        self.overlay = None;
        let v = self.settings(cx);
        if !self.dock.open {
            v.update(cx, |v, cx| v.refresh(cx));
        }
        self.move_dock(true, cx);
        v
    }

    pub(super) fn close_settings(&mut self, cx: &mut Context<Self>) {
        self.move_dock(false, cx);
    }

    /// kunai > About kunai: Settings, at the App tab, where the version and
    /// its updates already live.
    pub fn show_about(&mut self, cx: &mut Context<Self>) {
        let v = self.open_settings(cx);
        v.update(cx, |v, cx| v.open_about(cx));
    }

    /// The sidebar's Settings item and Cmd+, : the same button both ways.
    pub fn toggle_settings(&mut self, cx: &mut Context<Self>) {
        if self.dock.open {
            self.close_settings(cx);
        } else {
            self.open_settings(cx);
        }
    }

    /// Escape with nothing floating: a menu or a half-done flow in Settings
    /// goes first, then Settings itself. False when Settings is not open.
    pub(super) fn dismiss_settings(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.dock.open {
            return false;
        }
        let consumed = self.settings_view.clone().is_some_and(|v| v.update(cx, |v, cx| v.dismiss(cx)));
        if !consumed {
            self.close_settings(cx);
        }
        true
    }

    /// The docked panel, at its current width, or nothing while it is shut.
    pub(super) fn render_dock(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (p, moving) = self.dock.progress(cx);
        // Closing while the panel has the keyboard: hand it back to the
        // screen, or it stays with a panel that is about to leave the tree
        // and no key (Cmd+, to reopen included) reaches anything.
        if !self.dock.open && self.settings_view.as_ref().is_some_and(|v| v.read(cx).has_focus(window, cx)) {
            match self.screen {
                super::Screen::Session => self.composer.update(cx, |c, cx| c.focus(window, cx)),
                super::Screen::Home => self.home_composer.update(cx, |c, cx| c.focus(window, cx)),
                _ => window.focus(&self.focus, cx),
            }
        }
        if moving {
            window.request_animation_frame();
        } else {
            self.dock.since = None;
        }
        if p <= 0. {
            return None;
        }
        let view = self.settings(cx);
        Some(
            div()
                .id("settings-dock")
                .flex_none()
                .h_full()
                .w(px((WIDTH * p).round()))
                .overflow_hidden()
                .border_l_1()
                .border_color(crate::theme::calm().line)
                .child(div().w(px(INNER)).h_full().child(view))
                .into_any_element(),
        )
    }
}
