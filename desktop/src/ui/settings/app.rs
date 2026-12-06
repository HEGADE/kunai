// The App tab: this computer's app rather than any one kunai machine, so it
// has no machine card. The quick panel's shortcut (set by pressing it rather
// than by spelling it, and switched off and on), the machines this app talks
// to (machines.rs), where kunai's background part runs from (with Undo once
// it has moved into the app), and About.

use super::rows;
use super::SettingsView;
use gpui::{AnyElement, Context, FocusHandle, KeyDownEvent, Window, div, prelude::*};

/// Which of the app's own shortcuts a row is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Which {
    /// Opens the quick panel.
    Quick,
    /// Held to point at something on screen and send it.
    Capture,
}

impl Which {
    fn slot(self) -> crate::hotkey::Slot {
        match self {
            Which::Quick => crate::hotkey::Slot::Quick,
            Which::Capture => crate::hotkey::Slot::Capture,
        }
    }

    fn saved(self) -> String {
        let c = crate::config::load();
        match self {
            Which::Quick => c.quick_shortcut,
            Which::Capture => c.capture_shortcut,
        }
    }

    fn default(self) -> &'static str {
        match self {
            Which::Quick => crate::config::default_shortcut(),
            Which::Capture => crate::config::default_capture_shortcut(),
        }
    }

    fn key(self, s: &'static str) -> String {
        match self {
            Which::Quick => s.to_string(),
            Which::Capture => format!("capture-{s}"),
        }
    }
}

#[derive(Default)]
pub struct State {
    /// Waiting for the person to press the new shortcut, and for which.
    recording: Option<Which>,
    focus: Option<FocusHandle>,
    capture_focus: Option<FocusHandle>,
    /// Why the last shortcut could not be taken, and for which.
    error: Option<(Which, String)>,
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
    fn take_shortcut(&mut self, which: Which, shortcut: String, cx: &mut Context<Self>) {
        match crate::hotkey::set_slot(which.slot(), &shortcut) {
            Ok(()) => {
                let mut config = crate::config::load();
                match which {
                    Which::Quick => config.quick_shortcut = shortcut.clone(),
                    Which::Capture => config.capture_shortcut = shortcut.clone(),
                }
                self.app.error = crate::config::save(&config)
                    .err()
                    .map(|e| (which, format!("It works now, but could not be saved for next time: {e}")));
                crate::hotkey::set_slot_error(which.slot(), None);
                // Our own windows answer the quick panel's keys too (the
                // panel holds the keyboard while it is open), so bind it there
                // as well. Pointing is only ever held, which the system
                // shortcut reports in full.
                if which == Which::Quick
                    && let Some(ks) = crate::hotkey::as_keystroke(&shortcut)
                {
                    let ks: &'static str = Box::leak(ks.into_boxed_str());
                    cx.bind_keys([gpui::KeyBinding::new(ks, crate::app::ToggleQuick, None)]);
                }
                let off = match which {
                    Which::Quick => "Quick panel shortcut off",
                    Which::Capture => "Point at it is off",
                };
                if shortcut.is_empty() {
                    crate::ui::shell::toast::success(cx, off, None);
                } else {
                    crate::ui::shell::toast::success(cx, "Shortcut changed", Some(crate::hotkey::display(&shortcut)));
                }
            }
            Err(e) => {
                self.app.error =
                    Some((which, format!("{} is not available: {e}. Another app may already use it.", crate::hotkey::display(&shortcut))));
            }
        }
        self.app.recording = None;
        cx.notify();
    }

    pub(super) fn render_app(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = vec![
            self.render_shortcut(Which::Quick, window, cx),
            self.render_shortcut(Which::Capture, window, cx),
            self.render_voice(window, cx),
            self.render_server(window, cx),
            self.render_fleet(window, cx),
        ];
        out.extend(render_background(cx));
        out.push(self.render_welcome(cx));
        out.push(self.render_about(cx));
        out
    }

    /// One of the app's own shortcuts: what it is (set by pressing it rather
    /// than by spelling it), and a switch to turn it off and on.
    fn render_shortcut(&mut self, which: Which, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let current = which.saved();
        let on = !current.is_empty();
        let slot = match which {
            Which::Quick => &mut self.app.focus,
            Which::Capture => &mut self.app.capture_focus,
        };
        let focus = slot.get_or_insert_with(|| cx.focus_handle()).clone();
        let recording = self.app.recording == Some(which);
        if recording {
            focus.focus(window, cx);
        }
        let shown = if recording {
            "Press keys\u{2026}".to_string()
        } else if on {
            crate::hotkey::display(&current)
        } else {
            "Off".to_string()
        };
        let keycap = rows::keycap(shown, recording);
        let id = |s: &'static str| gpui::SharedString::from(which.key(s));
        let action = if recording {
            rows::link(id("shortcut-cancel"), "Cancel", cx.listener(|this, _, _, cx| {
                this.app.recording = None;
                cx.notify();
            }))
        } else {
            rows::link(id("shortcut-change"), "Change", cx.listener(move |this, _, _, cx| {
                this.close_flows(cx);
                this.app.recording = Some(which);
                this.app.error = None;
                cx.notify();
            }))
        };
        let shortcut_row = rows::row(true)
            .id(id("shortcut-row"))
            .track_focus(&focus)
            .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, _, cx| {
                if this.app.recording != Some(which) {
                    return;
                }
                cx.stop_propagation();
                if ev.keystroke.key == "escape" && !ev.keystroke.modifiers.modified() {
                    this.app.recording = None;
                    return cx.notify();
                }
                if let Some(s) = shortcut_from(ev) {
                    this.take_shortcut(which, s, cx);
                }
            }))
            .child(rows::label("Shortcut"))
            .child(rows::col().child(keycap).child(action));
        let default = which.default();
        let switch_label = match which {
            Which::Quick => "Open from anywhere",
            Which::Capture => "Point from anywhere",
        };
        let switch_row = rows::row(false).child(rows::label(switch_label)).child(rows::switch_col(rows::switch(
            id("shortcut-on"),
            on,
            !recording,
            // Off unregisters it; on brings back the default.
            cx.listener(move |this, _, _, cx| this.take_shortcut(which, if on { String::new() } else { default.to_string() }, cx)),
        )));
        let error = self.app.error.clone().filter(|(w, _)| *w == which).map(|(_, e)| e).or_else(|| crate::hotkey::slot_error(which.slot()));
        let (title, about) = match which {
            Which::Quick => ("Quick panel", "Opens the quick panel over anything, full-screen apps too."),
            Which::Capture => (
                "Point at it",
                "Hold it and point at anything on screen, say what you want, and let go: the picture and your words go to the session open in kunai.",
            ),
        };
        let note = match error {
            Some(e) => rows::bad_note(e),
            None if recording && which == Which::Capture => {
                rows::note("Hold Ctrl, Alt or Cmd and press a key. It is held while you point. Escape cancels.", None)
            }
            None if recording => rows::note("Hold Ctrl, Alt or Cmd and press a key. Escape cancels.", None),
            None => rows::note(about, None),
        };
        rows::section(title, None, div().flex().flex_col().child(rows::group().child(shortcut_row).child(switch_row)).child(note))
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
                "The part of kunai that runs your sessions. The Terminal install was kept when it moved into the app, so Move back can put it back."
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
    let first = rows::row(true).child(rows::label("Runs from")).child(rows::col().child(rows::status(dot, word)).children(action));
    let mut group = rows::group().child(first);
    // The way back is a row of its own, named for what it brings back, with a
    // short button: the sentence that explains it is the note's.
    if matches!(runs, RunsFrom::App { kept: Some(_) }) {
        group = group.child(
            rows::row(false)
                .child(rows::label("Terminal install"))
                .child(rows::col().child(rows::quiet("Kept")).child(rows::secondary("bg-move-back", "Move back", |_, _, cx| ss::confirm_back(cx)))),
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
