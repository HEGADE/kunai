// The App tab: this computer's app rather than any one kunai machine, so it
// has no machine card. The quick panel's shortcut (set by pressing it rather
// than by spelling it, and switched off and on), the machines this app talks
// to (machines.rs), where kunai's background part runs from (with Undo once
// it has moved into the app), and About.
//
// The shortcut rows are drawn here for both of the app's shortcuts; Point at
// it's is shown on the Voice tab (voicetab.rs), with the rest of voice.

use super::rows;
use super::{SettingsView, Tab};
use super::keyrec::{self, Pressed};
use gpui::{AnyElement, Context, FocusHandle, KeyDownEvent, ModifiersChangedEvent, Window, div, prelude::*};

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
    /// A modifier pressed alone while recording.
    rec: crate::hotkey::spec::Recorder,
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
        self.stop_recording(cx);
    }

    /// Starts listening for a new shortcut for `which`.
    fn start_recording(&mut self, which: Which, cx: &mut Context<Self>) {
        self.close_flows(cx);
        self.app.recording = Some(which);
        self.app.error = None;
        self.app.rec.reset();
        keyrec::listening(true);
        cx.notify();
    }

    fn stop_recording(&mut self, cx: &mut Context<Self>) {
        self.app.recording = None;
        self.app.rec.reset();
        keyrec::listening(false);
        cx.notify();
    }

    /// One of the app's pages. "This app" itself is every one of them on one
    /// page, so nothing the app offers is ever more than one click away.
    pub(super) fn render_app_page(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        match tab {
            Tab::Appearance => vec![render_appearance()],
            Tab::Quick => vec![self.render_shortcut(Which::Quick, window, cx)],
            Tab::Voice => self.render_voice_tab(window, cx),
            Tab::Updates => vec![self.render_about(cx), self.render_fleet(window, cx)],
            _ => {
                let mut out = vec![render_appearance(), self.render_shortcut(Which::Quick, window, cx)];
                out.extend(self.render_voice_tab(window, cx));
                out.push(self.render_fleet(window, cx));
                out.push(self.render_server(window, cx));
                out.extend(render_background(cx));
                out.push(self.render_welcome(cx));
                out.push(self.render_about(cx));
                out
            }
        }
    }

    /// One of the app's own shortcuts: what it is (set by pressing it rather
    /// than by spelling it), and a switch to turn it off and on.
    pub(super) fn render_shortcut(&mut self, which: Which, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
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
            rows::link(id("shortcut-cancel"), "Cancel", cx.listener(|this, _, _, cx| this.stop_recording(cx)))
        } else {
            rows::link(id("shortcut-change"), "Change", cx.listener(move |this, _, _, cx| this.start_recording(which, cx)))
        };
        let shortcut_row = rows::irow(true, "line-kbd")
            .id(id("shortcut-row"))
            .track_focus(&focus)
            .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, _, cx| {
                if this.app.recording != Some(which) {
                    return;
                }
                cx.stop_propagation();
                if ev.keystroke.key == "escape" && !ev.keystroke.modifiers.modified() {
                    return this.stop_recording(cx);
                }
                match keyrec::from_key(ev) {
                    Pressed::Wait => {}
                    Pressed::Take(s) => this.take_shortcut(which, s, cx),
                    // Said in the row, and still listening for another.
                    Pressed::Refuse(why) => {
                        this.app.rec.key();
                        this.app.error = Some((which, why));
                        cx.notify();
                    }
                }
            }))
            .on_modifiers_changed(cx.listener(move |this, ev: &ModifiersChangedEvent, _, cx| {
                if this.app.recording != Some(which) {
                    return;
                }
                if let Some(s) = keyrec::from_modifiers(&mut this.app.rec, ev) {
                    this.take_shortcut(which, s, cx);
                }
            }))
            .child(rows::label("Shortcut"))
            // On the Voice tab every value starts on one x (voicetab.rs);
            // the App tab's rows keep the panel's right-aligned cluster.
            .child(rows::col().child(keycap).child(action));
        let default = which.default();
        let switch_label = match which {
            Which::Quick => "Open from anywhere",
            Which::Capture => "Point from anywhere",
        };
        let switch_row = rows::irow(false, "line-layers").child(rows::label(switch_label)).child(rows::switch_col(rows::switch(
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
                "Hold it and point at anything on screen. The picture and your words go to the session.",
            ),
        };
        let note = match error {
            Some(e) => rows::bad_note(e),
            None if recording => rows::note(keyrec::hint(which == Which::Capture), None),
            None => match keyrec::watch_problem(&current) {
                Some(n) => n,
                None => rows::note(about, None),
            },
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
    let first = rows::irow(true, "line-server").child(rows::label("Runs from")).child(rows::col().child(rows::status(dot, word)).children(action));
    let mut group = rows::group().child(first);
    // The way back is a row of its own, named for what it brings back, with a
    // short button: the sentence that explains it is the note's.
    if matches!(runs, RunsFrom::App { kept: Some(_) }) {
        group = group.child(
            rows::irow(false, "line-update")
                .child(rows::label("Terminal install"))
                .child(rows::col().child(rows::quiet("Kept")).child(rows::secondary("bg-move-back", "Move back", |_, _, cx| ss::confirm_back(cx)))),
        );
    }
    Some(rows::section("Background service", None, div().flex().flex_col().child(group).child(rows::note(note, None))).into_any_element())
}

/// Light, Dark, or whatever the computer is set to. The moon and sun in the
/// top bar choose Light or Dark too; this is where Match system lives.
fn render_appearance() -> AnyElement {
    use crate::ui::appearance::{self, Choice};
    let current = appearance::choice();
    // "System" rather than the choice's own "Match system": three words with
    // their icons have to share the column.
    let options = [
        (Choice::Light.as_str(), "Light", "line-sun"),
        (Choice::Dark.as_str(), "Dark", "line-moon"),
        (Choice::System.as_str(), "System", "line-monitor"),
    ];
    let control = rows::segmented_icons("appearance", &options, current.as_str(), |value, _, cx| {
        appearance::set_choice(Choice::parse(&value), cx);
    });
    let row = rows::irow(true, "line-theme").child(rows::label("Theme")).child(rows::col().child(control));
    rows::section("Appearance", None, rows::group().child(row)).into_any_element()
}
