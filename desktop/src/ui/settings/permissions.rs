// The Voice tab's macOS permissions group: Microphone (talking), Screen
// Recording (pointing) and Accessibility (a shortcut that is one key alone,
// like Right Option, watched in other apps). Each row says On or Off, read
// from the system when the tab is shown and every couple of seconds while it
// is open (the panel's own beat, mod.rs `tick`), so granting one in System
// Settings turns its row On without touching the panel, and again the moment
// the window comes back to the front (the shell's activation hook), which is
// when somebody returns from System Settings. Off offers Allow: a permission
// the system has never asked about is asked for (its own prompt), and one it
// has refused opens its pane (src/privacy.rs), with a grey line under the
// row saying what to turn on there. A restricted microphone says so and
// offers nothing, since nobody at this Mac can change it.
//
// Only on a Mac; elsewhere the group is not drawn at all. For a screenshot on
// Linux, KUNAI_SETTINGS_PERMISSIONS=1 draws it with fixed answers (Microphone
// and Screen Recording on, Accessibility off).

use super::look;
use super::rows::{self, Dot};
use super::SettingsView;
use crate::ui::onboarding::facts::{self, Grant};
use gpui::{AnyElement, Context, div, prelude::*, px};

use crate::privacy::{self, Pane};

/// The three permissions as the system last answered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Perms {
    pub mic: Grant,
    pub screen: Grant,
    pub access: bool,
}

#[derive(Default)]
pub struct State {
    /// None until read, and always None where there is nothing to show.
    perms: Option<Perms>,
}

/// Whether this computer has the group at all.
fn shown() -> bool {
    cfg!(target_os = "macos") || std::env::var_os("KUNAI_SETTINGS_PERMISSIONS").is_some()
}

/// Asks the system. Cheap, main-thread queries: no prompt is ever raised.
fn read() -> Option<Perms> {
    if !shown() {
        return None;
    }
    if !cfg!(target_os = "macos") {
        return Some(Perms { mic: Grant::Granted, screen: Grant::Granted, access: false });
    }
    Some(Perms { mic: facts::mic_status(), screen: facts::screen_status().unwrap_or_default(), access: accessibility_trusted() })
}

/// Whether this app may watch keys pressed in other apps: the same check
/// the shortcut watcher and the welcome card make (hotkey/modwatch).
#[cfg(target_os = "macos")]
fn accessibility_trusted() -> bool {
    crate::hotkey::modwatch::trusted()
}

#[cfg(not(target_os = "macos"))]
fn accessibility_trusted() -> bool {
    false
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Which {
    Mic,
    Screen,
    Access,
}

impl Which {
    fn pane(self) -> Pane {
        match self {
            Which::Mic => Pane::Microphone,
            Which::Screen => Pane::ScreenRecording,
            Which::Access => Pane::Accessibility,
        }
    }
}

/// What a row says about one permission: its status word, whether Allow is
/// offered, and the grey line under its name (what to do in System
/// Settings), if any.
#[derive(Debug, PartialEq, Eq)]
struct Shown {
    on: bool,
    word: &'static str,
    allow: bool,
    line: Option<String>,
}

fn row_says(which: Which, p: Perms) -> Shown {
    let turn_on = |w: Which| Some(format!("Turn on kunai in {}", w.pane().path()));
    let grant = match which {
        Which::Mic => p.mic,
        Which::Screen => p.screen,
        Which::Access => {
            return if p.access {
                Shown { on: true, word: "On", allow: false, line: None }
            } else {
                Shown { on: false, word: "Off", allow: true, line: None }
            };
        }
    };
    match grant {
        Grant::Granted => Shown { on: true, word: "On", allow: false, line: None },
        Grant::Restricted => Shown {
            on: false,
            word: "Restricted",
            allow: false,
            line: Some("Blocked by a restriction on this Mac (Screen Time or a device profile)".into()),
        },
        // Asked before and refused (Screen Recording reads as Asking once
        // its prompt has been seen): only System Settings can change it.
        Grant::Denied | Grant::Asking => {
            let line = match which {
                Which::Screen => turn_on(which).map(|l| format!("{l}, then reopen kunai")),
                _ => turn_on(which),
            };
            Shown { on: false, word: "Off", allow: true, line }
        }
        Grant::NotYet => Shown { on: false, word: "Off", allow: true, line: None },
    }
}

impl SettingsView {
    /// The window came back to the front, most likely from System Settings:
    /// what was switched on there shows at once.
    pub fn window_activated(&mut self, cx: &mut Context<Self>) {
        if self.tab == super::Tab::Voice {
            self.drawn = std::time::Instant::now();
            self.read_permissions(cx);
        }
    }

    /// Re-reads the permissions; redraws only when one changed.
    pub(super) fn read_permissions(&mut self, cx: &mut Context<Self>) {
        let now = read();
        if now != self.perms.perms {
            self.perms.perms = now;
            cx.notify();
        }
    }

    /// Allow: a permission the system has never asked about is asked for
    /// (its prompt is what puts kunai in the list); one it has refused opens
    /// the System Settings pane where it is switched on.
    fn allow(&mut self, which: Which, cx: &mut Context<Self>) {
        let Some(p) = self.perms.perms else { return };
        let ask = cfg!(target_os = "macos")
            && match which {
                Which::Mic => p.mic == Grant::NotYet,
                Which::Screen => p.screen == Grant::NotYet,
                Which::Access => false,
            };
        if !ask {
            privacy::open(which.pane());
            return;
        }
        cx.spawn(async move |this, cx| {
            let got = cx
                .background_spawn(async move {
                    match which {
                        // A microphone that would not open is no answer from
                        // the system: read what it says now.
                        Which::Mic => facts::request_mic().unwrap_or_else(|_| facts::mic_status()),
                        _ => facts::request_screen(),
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                // Screen Recording is granted in the pane, not in a prompt.
                if got != Grant::Granted && which == Which::Screen {
                    privacy::open(Pane::ScreenRecording);
                }
                this.read_permissions(cx);
            });
        })
        .detach();
    }

    pub(super) fn render_permissions(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.perms.perms?;
        let mut group = rows::group();
        let items = [(Which::Mic, "Microphone", "line-mic"), (Which::Screen, "Screen Recording", "line-monitor"), (Which::Access, "Accessibility", "line-pointer")];
        for (i, (which, name, icon)) in items.into_iter().enumerate() {
            let s = row_says(which, p);
            let status = rows::status(if s.on { Dot::On } else { Dot::Warn }, s.word);
            let allow = s.allow.then(|| {
                let id = gpui::SharedString::from(format!("perm-allow-{i}"));
                rows::link(id, "Allow", cx.listener(move |this, _, _, cx| this.allow(which, cx)))
            });
            let mut row = rows::irow(i == 0, icon);
            let label = match s.line {
                // The name over its grey line: the row grows to hold both.
                Some(line) => {
                    row = row.h_auto().py(px(8.));
                    div()
                        .flex_auto()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(rows::label(name))
                        .child(
                            div()
                                .whitespace_normal()
                                .text_size(px(look::LABEL))
                                .line_height(px(16.))
                                .text_color(look::look().text3)
                                .child(gpui::SharedString::from(line)),
                        )
                }
                None => rows::label(name),
            };
            group = group.child(row.child(label).child(rows::col().child(status).children(allow)));
        }
        let note = rows::note("Only needed for a one-key shortcut, like Right \u{2325}.", None);
        Some(rows::section("macOS permissions", None, div().flex().flex_col().child(group).child(note)).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn perms(mic: Grant, screen: Grant) -> Perms {
        Perms { mic, screen, access: false }
    }

    #[test]
    fn a_refused_permission_says_where_to_turn_it_on() {
        let p = perms(Grant::Denied, Grant::Asking);
        let mic = row_says(Which::Mic, p);
        assert_eq!((mic.on, mic.word, mic.allow), (false, "Off", true));
        assert_eq!(mic.line.as_deref(), Some("Turn on kunai in System Settings > Privacy & Security > Microphone"));
        let screen = row_says(Which::Screen, p);
        assert!(screen.allow);
        assert_eq!(
            screen.line.as_deref(),
            Some("Turn on kunai in System Settings > Privacy & Security > Screen Recording, then reopen kunai")
        );
    }

    #[test]
    fn never_asked_offers_allow_without_a_line_and_granted_is_on() {
        let p = perms(Grant::NotYet, Grant::Granted);
        assert_eq!(row_says(Which::Mic, p), Shown { on: false, word: "Off", allow: true, line: None });
        assert_eq!(row_says(Which::Screen, p), Shown { on: true, word: "On", allow: false, line: None });
        assert_eq!(row_says(Which::Access, p), Shown { on: false, word: "Off", allow: true, line: None });
    }

    #[test]
    fn a_restricted_microphone_says_so_and_offers_nothing() {
        let s = row_says(Which::Mic, perms(Grant::Restricted, Grant::Granted));
        assert_eq!((s.on, s.word, s.allow), (false, "Restricted", false));
        assert!(s.line.unwrap().contains("restriction"));
    }
}
