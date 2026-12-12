// Settings as a place of its own: opening it swaps the sidebar for the
// Settings tree and the screen beside it for the page picked there, and Back
// to sessions (or Escape) swaps them back. The screen that was up (a
// conversation, Home, Usage) is not touched, so going back lands where you
// were. The swap itself is the frame's (mod.rs render); this file holds when
// Settings is open and the keyboard's way in and out of it.

use super::Shell;
use crate::ui::settings::{SettingsEvent, SettingsView};
use gpui::{AnyElement, Context, Entity, Window, prelude::*};

#[derive(Default)]
pub(super) struct Dock {
    open: bool,
    /// Settings just opened: give it the keyboard at the next draw.
    pub(super) focus: bool,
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
        let fixture = self.fixture_rows.is_some();
        let v = cx.new(|cx| {
            let mut v = SettingsView::new(client, cx);
            if fixture {
                v.use_fixture();
            }
            v
        });
        self._subscriptions.push(cx.subscribe(&v, |this, _, ev: &SettingsEvent, cx| match ev {
            SettingsEvent::Close => this.close_settings(cx),
        }));
        if self.dock.open {
            v.update(cx, |v, cx| v.refresh(cx));
        }
        self.settings_view = Some(v.clone());
        v
    }

    /// Opens Settings, and returns it so a caller can point it somewhere.
    pub(super) fn open_settings(&mut self, cx: &mut Context<Self>) -> Entity<SettingsView> {
        self.overlay = None;
        let v = self.settings(cx);
        if !self.dock.open {
            v.update(cx, |v, cx| v.refresh(cx));
            self.dock.open = true;
            self.dock.focus = true;
            cx.notify();
        }
        v
    }

    pub(super) fn close_settings(&mut self, cx: &mut Context<Self>) {
        if self.dock.open {
            self.dock.open = false;
            cx.notify();
        }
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

    /// Settings, filling the window, or nothing while it is shut.
    pub(super) fn render_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.dock.open {
            // Closing while Settings has the keyboard: hand it back to the
            // screen, or it stays with a view that has left the tree and no
            // key (Cmd+, to reopen included) reaches anything.
            if self.settings_view.as_ref().is_some_and(|v| v.read(cx).has_focus(window, cx)) {
                match self.screen {
                    super::Screen::Session => self.composer.update(cx, |c, cx| c.focus(window, cx)),
                    super::Screen::Home => self.home_composer.update(cx, |c, cx| c.focus(window, cx)),
                    _ => window.focus(&self.focus, cx),
                }
            }
            return None;
        }
        let view = self.settings(cx);
        if std::mem::take(&mut self.dock.focus) {
            view.update(cx, |v, cx| v.take_keyboard(window, cx));
        }
        Some(view.into_any_element())
    }
}
