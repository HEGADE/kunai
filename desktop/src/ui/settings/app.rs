// "This app": settings about the desktop app on this computer, as opposed to
// the kunai machines it talks to. First of these is the quick panel's
// shortcut, set by pressing it rather than by spelling it.

use super::SettingsView;
use super::widgets::{self, Weight, button, row};
use crate::theme;
use gpui::{Context, FocusHandle, FontWeight, IntoElement, KeyDownEvent, SharedString, Window, div, prelude::*, px};

#[derive(Default)]
pub struct State {
    /// Waiting for the person to press the new shortcut.
    recording: bool,
    focus: Option<FocusHandle>,
    /// Why the last shortcut could not be taken.
    error: Option<String>,
}

/// A pressed key as the system hotkey service spells it ("ctrl+alt+k"), or
/// None when it is not a usable shortcut: it needs Ctrl, Alt or Cmd, since a
/// bare key or Shift+key would steal ordinary typing everywhere.
fn shortcut_from(ev: &KeyDownEvent) -> Option<String> {
    let ks = &ev.keystroke;
    let m = &ks.modifiers;
    if !(m.control || m.alt || m.platform) {
        return None;
    }
    let key = ks.key.to_lowercase();
    if key.is_empty() || matches!(key.as_str(), "control" | "alt" | "shift" | "platform" | "cmd" | "super" | "fn") {
        return None;
    }
    let mut parts = Vec::new();
    if m.platform {
        parts.push(if cfg!(target_os = "macos") { "cmd" } else { "super" });
    }
    if m.control {
        parts.push("ctrl");
    }
    if m.alt {
        parts.push("alt");
    }
    if m.shift {
        parts.push("shift");
    }
    let mut s = parts.join("+");
    s.push('+');
    s.push_str(&key);
    Some(s)
}

impl SettingsView {
    fn take_shortcut(&mut self, shortcut: String, cx: &mut Context<Self>) {
        match crate::hotkey::set(&shortcut) {
            Ok(()) => {
                let mut config = crate::config::load();
                config.quick_shortcut = shortcut.clone();
                if let Err(e) = crate::config::save(&config) {
                    self.app.error = Some(format!("It works now, but could not be saved for next time: {e}"));
                } else {
                    self.app.error = None;
                }
                crate::hotkey::set_error(None);
                // Our own windows answer it too (the panel holds the keyboard
                // while it is open), so bind it there as well.
                if let Some(ks) = crate::hotkey::as_keystroke(&shortcut) {
                    let ks: &'static str = Box::leak(ks.into_boxed_str());
                    cx.bind_keys([gpui::KeyBinding::new(ks, crate::app::ToggleQuick, None)]);
                }
                crate::ui::shell::toast::success(cx, "Shortcut changed", Some(crate::hotkey::display(&shortcut)));
            }
            Err(e) => {
                self.app.error = Some(format!("{} is not available: {e}. Another app may already use it.", crate::hotkey::display(&shortcut)));
            }
        }
        self.app.recording = false;
        cx.notify();
    }

    pub(super) fn render_app(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme::calm();
        let current = crate::config::load().quick_shortcut;
        let shown = if current.is_empty() { "Off".to_string() } else { crate::hotkey::display(&current) };
        let focus = self.app.focus.get_or_insert_with(|| cx.focus_handle()).clone();
        if self.app.recording {
            focus.focus(window, cx);
        }
        let recording = self.app.recording;
        let keycap = div()
            .px(px(10.))
            .h(px(28.))
            .rounded(px(8.))
            .flex()
            .items_center()
            .font_family(theme::MONO)
            .text_size(px(13.))
            .font_weight(FontWeight::MEDIUM)
            .when(recording, |d| d.border_1().border_color(t.accent).bg(t.box_bg).text_color(t.accent))
            .when(!recording, |d| d.bg(t.sunk).text_color(t.text))
            .child(SharedString::from(if recording { "Press keys\u{2026}".to_string() } else { shown }));
        let actions = if recording {
            button("shortcut-cancel", "Cancel", Weight::Ghost, true, cx.listener(|this, _, _, cx| {
                this.app.recording = false;
                cx.notify();
            }))
            .into_any_element()
        } else {
            let default = crate::config::default_shortcut();
            div()
                .flex()
                .gap(px(4.))
                .when(current != default, |d| {
                    d.child(button("shortcut-reset", "Reset", Weight::Ghost, true, cx.listener(move |this, _, _, cx| {
                        this.take_shortcut(default.to_string(), cx)
                    })))
                })
                .child(button("shortcut-change", "Change", Weight::Plain, true, cx.listener(|this, _, _, cx| {
                    this.app.recording = true;
                    this.app.error = None;
                    cx.notify();
                })))
                .into_any_element()
        };
        let error = self.app.error.clone().or_else(crate::hotkey::error);
        let shortcut_row = row(true)
            .id("shortcut-row")
            .track_focus(&focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| {
                if !this.app.recording {
                    return;
                }
                cx.stop_propagation();
                if ev.keystroke.key == "escape" && !ev.keystroke.modifiers.modified() {
                    this.app.recording = false;
                    return cx.notify();
                }
                if let Some(s) = shortcut_from(ev) {
                    this.take_shortcut(s, cx);
                }
            }))
            .child(widgets::label(
                "Quick panel",
                Some(SharedString::from(if recording {
                    "Hold Ctrl, Alt or Cmd and press a key. Escape cancels."
                } else {
                    "Opens the quick panel from anywhere, even over a full-screen app."
                })),
            ))
            .child(keycap)
            .child(actions);
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(widgets::list().child(shortcut_row))
            .children(error.map(|e| widgets::bad_text(e)))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Keystroke, Modifiers};

    fn ev(key: &str, m: Modifiers) -> KeyDownEvent {
        KeyDownEvent {
            keystroke: Keystroke { modifiers: m, key: key.into(), key_char: None },
            is_held: false,
            prefer_character_input: false,
        }
    }

    #[test]
    fn a_shortcut_needs_a_real_modifier_and_a_key() {
        let ctrl_alt = Modifiers { control: true, alt: true, ..Default::default() };
        assert_eq!(shortcut_from(&ev("k", ctrl_alt)).as_deref(), Some("ctrl+alt+k"));
        let shift = Modifiers { shift: true, ..Default::default() };
        assert_eq!(shortcut_from(&ev("k", shift)), None, "Shift alone would steal typing");
        assert_eq!(shortcut_from(&ev("control", Modifiers { control: true, ..Default::default() })), None);
        let ctrl_shift = Modifiers { control: true, shift: true, ..Default::default() };
        assert_eq!(shortcut_from(&ev("space", ctrl_shift)).as_deref(), Some("ctrl+shift+space"));
    }
}
