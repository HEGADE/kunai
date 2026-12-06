// The App tab: this computer's app rather than any one kunai machine, so it
// has no machine card. The quick panel's shortcut (set by pressing it rather
// than by spelling it, and switched off and on), the machines this app talks
// to (machines.rs), where kunai's background part runs from (with Undo once
// it has moved into the app), and About.

use super::look::look;
use super::rows;
use super::SettingsView;
use crate::theme;
use gpui::{AnyElement, Context, FocusHandle, KeyDownEvent, SharedString, Window, div, prelude::*, px};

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
pub(super) fn shortcut_from(ev: &KeyDownEvent) -> Option<String> {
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
    /// Registers a new shortcut ("" turns it off) and keeps it for next time.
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
                if shortcut.is_empty() {
                    crate::ui::shell::toast::success(cx, "Quick panel shortcut off", None);
                } else {
                    crate::ui::shell::toast::success(cx, "Shortcut changed", Some(crate::hotkey::display(&shortcut)));
                }
            }
            Err(e) => {
                self.app.error = Some(format!("{} is not available: {e}. Another app may already use it.", crate::hotkey::display(&shortcut)));
            }
        }
        self.app.recording = false;
        cx.notify();
    }

    pub(super) fn render_app(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = vec![self.render_quick(window, cx), self.render_voice(window, cx), self.render_fleet(window, cx)];
        out.extend(render_background(cx));
        out.push(self.render_about(cx));
        out
    }

    fn render_quick(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let l = look();
        let current = crate::config::load().quick_shortcut;
        let on = !current.is_empty();
        let focus = self.app.focus.get_or_insert_with(|| cx.focus_handle()).clone();
        if self.app.recording {
            focus.focus(window, cx);
        }
        let recording = self.app.recording;
        let shown = if recording {
            "Press keys\u{2026}".to_string()
        } else if on {
            crate::hotkey::display(&current)
        } else {
            "Off".to_string()
        };
        // A key is set in mono, as keys are; spelled out in full ("Ctrl+Shift+
        // Space", where a Mac has symbols) mono would push Change out of the
        // column, so a long one is set in the UI face instead.
        let long = shown.chars().count() > 10;
        let keycap = div()
            .flex_none()
            .px(px(if long { 5. } else { 6. }))
            .py(px(2.))
            .rounded(px(5.))
            .border(px(0.5))
            .border_color(if recording { l.accent } else { l.control_border })
            .bg(if recording { l.group } else { l.tab_bg })
            .font_family(if long { theme::SANS } else { theme::MONO })
            .text_size(px(11.5))
            .text_color(if recording { l.accent } else { l.text })
            .child(SharedString::from(shown));
        let action = if recording {
            rows::link("shortcut-cancel", "Cancel", cx.listener(|this, _, _, cx| {
                this.app.recording = false;
                cx.notify();
            }))
        } else {
            rows::link("shortcut-change", "Change", cx.listener(|this, _, _, cx| {
                this.close_flows(cx);
                this.app.recording = true;
                this.app.error = None;
                cx.notify();
            }))
        };
        let shortcut_row = rows::row(true)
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
            .child(rows::label("Shortcut"))
            .child(rows::col().child(keycap).child(div().ml_auto().child(action)));
        let default = crate::config::default_shortcut();
        let switch_row = rows::row(false).child(rows::label("Open from anywhere")).child(rows::switch_col(rows::switch(
            "shortcut-on",
            on,
            !recording,
            // Off unregisters it; on brings back the default.
            cx.listener(move |this, _, _, cx| this.take_shortcut(if on { String::new() } else { default.to_string() }, cx)),
        )));
        let error = self.app.error.clone().or_else(crate::hotkey::error);
        let note = match error {
            Some(e) => rows::bad_note(e),
            None if recording => rows::note("Hold Ctrl, Alt or Cmd and press a key. Escape cancels.", None),
            None => rows::note("Opens the quick panel over anything, full-screen apps too.", None),
        };
        rows::section("Quick panel", None, div().flex().flex_col().child(rows::group().child(shortcut_row).child(switch_row)).child(note))
            .into_any_element()
    }
}

/// Background service: where the part of kunai that runs the sessions runs
/// from, and the way back or in. Only on a Mac where the app looks after it
/// (the launch check fills it in; a development build has none). Its Undo row
/// is what the server sheet's footer points at.
fn render_background(cx: &gpui::App) -> Option<AnyElement> {
    use crate::ui::serversetup::{self as ss, RunsFrom};
    let runs = ss::runs_from(cx)?;
    let (dot, word, action, note) = match &runs {
        RunsFrom::App { kept } => (
            rows::Dot::On,
            "This app",
            None,
            if kept.is_some() {
                "The part of kunai that runs your sessions. The Terminal install was kept when it moved in, so Undo can put it back."
            } else {
                "The part of kunai that runs your sessions. It updates whenever the app does."
            },
        ),
        RunsFrom::Terminal => (
            rows::Dot::Off,
            "The Terminal",
            Some(rows::link("bg-move-in", "Move in", |_, _, cx| ss::offer_again(cx)).into_any_element()),
            "The part of kunai that runs your sessions. Moved into this app, it updates whenever the app does.",
        ),
        RunsFrom::Off => (
            rows::Dot::Warn,
            "Switched off",
            Some(rows::link("bg-login-items", "Open", |_, _, _| crate::local::appservice::open_login_items()).into_any_element()),
            "It is off in System Settings > General > Login Items, so nothing runs your sessions.",
        ),
    };
    let [d, v] = rows::status(dot, word);
    let first = rows::row(true).child(rows::label("Runs from")).child(rows::col().child(d).child(v).children(action.map(|a| div().ml_auto().child(a))));
    let mut group = rows::group().child(first);
    if matches!(runs, RunsFrom::App { kept: Some(_) }) {
        group = group.child(
            rows::row(false)
                .child(rows::label("Undo"))
                .child(rows::link("bg-move-back", "Move back to the Terminal install", |_, _, cx| ss::confirm_back(cx))),
        );
    }
    Some(rows::section("Background service", None, div().flex().flex_col().child(group).child(rows::note(note, None))).into_any_element())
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
