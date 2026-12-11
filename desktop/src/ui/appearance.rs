// Light, dark, or whatever the computer is set to. The palette itself is
// theme.rs; this decides which one is drawn and repaints every window when
// that changes, the quick panel and Settings included, since they all read
// `theme::calm()` on their next frame.

use crate::theme;
use gpui::{App, WindowAppearance};
use std::sync::OnceLock;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Choice {
    Light,
    Dark,
    System,
}

impl Choice {
    pub fn parse(s: &str) -> Choice {
        match s {
            "light" => Choice::Light,
            "dark" => Choice::Dark,
            _ => Choice::System,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Choice::Light => "light",
            Choice::Dark => "dark",
            Choice::System => "system",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Choice::Light => "Light",
            Choice::Dark => "Dark",
            Choice::System => "Match system",
        }
    }
}

/// A `--appearance` given on the command line: wins for this run and is
/// never saved, so a screenshot run cannot change somebody's setting.
static FORCED: OnceLock<Choice> = OnceLock::new();

pub fn force(choice: Choice) {
    let _ = FORCED.set(choice);
}

/// The saved choice (or the one forced for this run).
pub fn choice() -> Choice {
    FORCED.get().copied().unwrap_or_else(|| Choice::parse(&crate::config::load().appearance))
}

fn system_is_dark(a: WindowAppearance) -> bool {
    matches!(a, WindowAppearance::Dark | WindowAppearance::VibrantDark)
}

fn resolve(choice: Choice, system: WindowAppearance) -> bool {
    match choice {
        Choice::Light => false,
        Choice::Dark => true,
        Choice::System => system_is_dark(system),
    }
}

/// At startup, before the first window draws.
pub fn init(cx: &mut App) {
    theme::set_dark(resolve(choice(), cx.window_appearance()));
}

/// Draw `dark` now, in every window. A no-op when it already is.
pub fn apply(dark: bool, cx: &mut App) {
    if theme::is_dark() != dark {
        theme::set_dark(dark);
        cx.refresh_windows();
    }
}

/// Called after every change of choice, from wherever it came (the menu bar,
/// the top bar's button, Settings): the menu bar's checkmark follows it.
static ON_CHANGE: OnceLock<fn(&mut App)> = OnceLock::new();

pub fn on_change(f: fn(&mut App)) {
    let _ = ON_CHANGE.set(f);
}

/// Settings > This app > Appearance, and View > Appearance.
pub fn set_choice(choice: Choice, cx: &mut App) {
    if FORCED.get().is_none() {
        let mut c = crate::config::load();
        c.appearance = choice.as_str().into();
        if let Err(e) = crate::config::save(&c) {
            eprintln!("kunai: could not save the app's settings: {e}");
        }
    }
    apply(resolve(choice, cx.window_appearance()), cx);
    if let Some(f) = ON_CHANGE.get() {
        f(cx);
    }
}

/// The top bar's moon and sun: the other one of the two, kept as an explicit
/// choice (pressing it means "this one", not "follow the computer").
/// Returns whether the app is now dark.
pub fn toggle(cx: &mut App) -> bool {
    let dark = !theme::is_dark();
    choose(dark, cx);
    dark
}

/// Light or Dark, chosen outright (the top bar's button, at the end of its sweep).
pub fn choose(dark: bool, cx: &mut App) {
    set_choice(if dark { Choice::Dark } else { Choice::Light }, cx);
}

/// The computer switched between light and dark: follow it if asked to.
pub fn system_changed(system: WindowAppearance, cx: &mut App) {
    if choice() == Choice::System {
        apply(system_is_dark(system), cx);
    }
}
