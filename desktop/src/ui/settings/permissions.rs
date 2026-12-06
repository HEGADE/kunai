// The Voice tab's macOS permissions group: Microphone (talking), Screen
// Recording (pointing) and Accessibility (a shortcut that is one key alone,
// like Right Option, watched in other apps). Each row says On or Off, read
// from the system when the tab is shown and every couple of seconds while it
// is open (the panel's own beat, mod.rs `tick`), so granting one in System
// Settings turns its row On without touching the panel. Off offers Allow.
//
// Only on a Mac; elsewhere the group is not drawn at all. For a screenshot on
// Linux, KUNAI_SETTINGS_PERMISSIONS=1 draws it with fixed answers (Microphone
// and Screen Recording on, Accessibility off).

use super::rows::{self, Dot};
use super::SettingsView;
use super::voicetab::value_col;
use crate::ui::onboarding::facts::{self, Grant};
use gpui::{AnyElement, Context, div, prelude::*};

const PANE_MIC: &str = "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone";
const PANE_SCREEN: &str = "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture";
const PANE_ACCESS: &str = "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility";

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

/// Whether this app may watch keys pressed in other apps.
#[cfg(target_os = "macos")]
pub fn accessibility_trusted() -> bool {
    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        fn AXIsProcessTrusted() -> u8;
    }
    // SAFETY: a plain query with no arguments.
    unsafe { AXIsProcessTrusted() != 0 }
}

#[cfg(not(target_os = "macos"))]
pub fn accessibility_trusted() -> bool {
    false
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Which {
    Mic,
    Screen,
    Access,
}

impl SettingsView {
    /// Re-reads the permissions; redraws only when one changed.
    pub(super) fn read_permissions(&mut self, cx: &mut Context<Self>) {
        let now = read();
        if now != self.perms.perms {
            self.perms.perms = now;
            cx.notify();
        }
    }

    /// Allow: a permission the system has never asked about is asked for
    /// (its prompt is what puts kunai in the list); anything else opens the
    /// System Settings pane where it is switched on.
    fn allow(&mut self, which: Which, cx: &mut Context<Self>) {
        let Some(p) = self.perms.perms else { return };
        let ask = cfg!(target_os = "macos")
            && match which {
                Which::Mic => p.mic == Grant::NotYet,
                Which::Screen => p.screen == Grant::NotYet,
                Which::Access => false,
            };
        let pane = match which {
            Which::Mic => PANE_MIC,
            Which::Screen => PANE_SCREEN,
            Which::Access => PANE_ACCESS,
        };
        if !ask {
            return cx.open_url(pane);
        }
        cx.spawn(async move |this, cx| {
            let got = cx
                .background_spawn(async move {
                    match which {
                        Which::Mic => facts::request_mic().unwrap_or(Grant::Denied),
                        _ => facts::request_screen(),
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                // Screen Recording is granted in the pane, not in a prompt.
                if got != Grant::Granted && which == Which::Screen {
                    cx.open_url(pane);
                }
                this.read_permissions(cx);
            });
        })
        .detach();
    }

    pub(super) fn render_permissions(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.perms.perms?;
        let mut group = rows::group();
        let items = [
            (Which::Mic, "Microphone", p.mic == Grant::Granted),
            (Which::Screen, "Screen Recording", p.screen == Grant::Granted),
            (Which::Access, "Accessibility", p.access),
        ];
        for (i, (which, name, on)) in items.into_iter().enumerate() {
            let status = if on { rows::status(Dot::On, "On") } else { rows::status(Dot::Warn, "Off") };
            let allow = (!on).then(|| {
                let id = gpui::SharedString::from(format!("perm-allow-{i}"));
                rows::link(id, "Allow", cx.listener(move |this, _, _, cx| this.allow(which, cx)))
            });
            group = group.child(rows::row(i == 0).child(rows::label(name)).child(value_col().child(status).children(allow)));
        }
        let note = rows::note("Only needed for a one-key shortcut, like Right \u{2325}.", None);
        Some(rows::section("macOS permissions", None, div().flex().flex_col().child(group).child(note)).into_any_element())
    }
}
