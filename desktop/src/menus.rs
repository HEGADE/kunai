// The menu bar. A Mac app with nothing under its name looks broken (and was:
// the bar said "kunai" and clicking it did nothing), so the standard menus
// are here, each item wired to the action the app already answers, so the
// shortcut a menu shows is the one that works.
//
// What the items do lives elsewhere: the shell answers New Session, Search,
// Settings and the sidebar; a text box answers the Edit items for itself.
// This file only adds what had no action before (the system's Hide, Minimize
// and friends, the links) and a fallback for the shell's items, so they work
// with the quick panel in front or nothing focused rather than greying out.
//
// On Linux and Windows `set_menus` draws nothing; the bindings and handlers
// here are harmless there, and the Mac-only keys are only bound on a Mac.

use crate::app::{NewSession, Quit, Search, ToggleQuick, ToggleSettings, ToggleSidebar};
use crate::ui::appearance::{self, Choice};
use gpui::{App, KeyBinding, Menu, MenuItem, OsAction, SystemMenuType, actions};

actions!(
    kunai_menu,
    [
        About,
        CheckForUpdates,
        Hide,
        HideOthers,
        ShowAll,
        CloseWindow,
        Undo,
        Redo,
        Cut,
        Copy,
        Paste,
        SelectAll,
        ToggleFullScreen,
        AppearanceLight,
        AppearanceDark,
        AppearanceSystem,
        Minimize,
        Zoom,
        BringAllToFront,
        OpenGitHub,
        ReportProblem,
    ]
);

pub const REPO_URL: &str = "https://github.com/HEGADE/kunai";
pub const ISSUES_URL: &str = "https://github.com/HEGADE/kunai/issues";

/// The menu bar, in the order a Mac reader expects, with the saved
/// appearance checked.
pub fn menus() -> Vec<Menu> {
    menus_for(appearance::choice())
}

/// The menu bar with `current` checked under View > Appearance.
pub fn menus_for(current: Choice) -> Vec<Menu> {
    vec![
        Menu::new("kunai").items([
            MenuItem::action("About kunai", About),
            MenuItem::action("Check for Updates…", CheckForUpdates),
            MenuItem::separator(),
            MenuItem::action("Settings…", ToggleSettings),
            MenuItem::separator(),
            MenuItem::os_submenu("Services", SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action("Hide kunai", Hide),
            MenuItem::action("Hide Others", HideOthers),
            MenuItem::action("Show All", ShowAll),
            MenuItem::separator(),
            MenuItem::action("Quit kunai", Quit),
        ]),
        Menu::new("File").items([
            MenuItem::action("New Session", NewSession),
            MenuItem::separator(),
            MenuItem::action("Close Window", CloseWindow),
        ]),
        Menu::new("Edit").items([
            MenuItem::os_action("Undo", Undo, OsAction::Undo),
            MenuItem::os_action("Redo", Redo, OsAction::Redo),
            MenuItem::separator(),
            MenuItem::os_action("Cut", Cut, OsAction::Cut),
            MenuItem::os_action("Copy", Copy, OsAction::Copy),
            MenuItem::os_action("Paste", Paste, OsAction::Paste),
            MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
            MenuItem::separator(),
            MenuItem::action("Search Sessions…", Search),
        ]),
        Menu::new("View").items([
            MenuItem::action("Toggle Sidebar", ToggleSidebar),
            MenuItem::separator(),
            MenuItem::submenu(Menu::new("Appearance").items([
                MenuItem::action("Light", AppearanceLight).checked(current == Choice::Light),
                MenuItem::action("Dark", AppearanceDark).checked(current == Choice::Dark),
                MenuItem::action("Match System", AppearanceSystem).checked(current == Choice::System),
            ])),
            MenuItem::separator(),
            MenuItem::action("Enter Full Screen", ToggleFullScreen),
        ]),
        // Named "Window", the Mac lists the open windows under it by itself.
        Menu::new("Window").items([
            MenuItem::action("Minimize", Minimize),
            MenuItem::action("Zoom", Zoom),
            MenuItem::separator(),
            MenuItem::action("Quick Panel", ToggleQuick),
            MenuItem::separator(),
            MenuItem::action("Bring All to Front", BringAllToFront),
        ]),
        Menu::new("Help").items([
            MenuItem::action("kunai on GitHub", OpenGitHub),
            MenuItem::action("Report a Problem…", ReportProblem),
        ]),
    ]
}

/// The keys the menus add. The Edit keys are bound with no context, so a text
/// box's own binding for the same key (deeper in the tree) still wins and
/// these only show in the menu and answer where no box is focused. The
/// window keys are a Mac's; elsewhere they would take keys people use.
pub fn bindings(mac: bool) -> Vec<KeyBinding> {
    let [z, sz, x, c, v, a] = if mac {
        ["cmd-z", "cmd-shift-z", "cmd-x", "cmd-c", "cmd-v", "cmd-a"]
    } else {
        ["ctrl-z", "ctrl-shift-z", "ctrl-x", "ctrl-c", "ctrl-v", "ctrl-a"]
    };
    let mut b = vec![
        KeyBinding::new(z, Undo, None),
        KeyBinding::new(sz, Redo, None),
        KeyBinding::new(x, Cut, None),
        KeyBinding::new(c, Copy, None),
        KeyBinding::new(v, Paste, None),
        KeyBinding::new(a, SelectAll, None),
    ];
    if mac {
        b.extend([
            KeyBinding::new("cmd-h", Hide, None),
            KeyBinding::new("alt-cmd-h", HideOthers, None),
            KeyBinding::new("cmd-w", CloseWindow, None),
            KeyBinding::new("cmd-m", Minimize, None),
            KeyBinding::new("ctrl-cmd-f", ToggleFullScreen, None),
        ]);
    }
    b
}

/// Binds the keys, answers the actions, and sets the menu bar. Called once
/// every other key is bound: the menu reads its shortcuts from the keymap.
pub fn install(cx: &mut App) {
    cx.bind_keys(bindings(cfg!(target_os = "macos")));
    handle(cx);
    cx.set_menus(menus());
    // However the appearance changed (these items, the top bar's moon and
    // sun, Settings), rebuild the bar so its checkmark says which one is on.
    appearance::on_change(|cx| cx.set_menus(menus()));
}

fn handle(cx: &mut App) {
    cx.on_action(|_: &About, cx| on_shell(cx, |shell, _, cx| shell.show_about(cx)));
    cx.on_action(|_: &CheckForUpdates, cx| {
        crate::app::show_main_window(cx);
        crate::update::check_now(cx)
    });
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    // The red button's own behaviour (see app::keep_on_close): on a Mac the
    // window is put away and the Dock icon brings it back; elsewhere closing
    // the window ends the app, as it does there.
    cx.on_action(|_: &CloseWindow, cx| {
        if cfg!(target_os = "macos") {
            cx.hide()
        } else {
            on_active_window(cx, |window, _| window.remove_window())
        }
    });
    cx.on_action(|_: &Minimize, cx| on_active_window(cx, |window, _| window.minimize_window()));
    cx.on_action(|_: &Zoom, cx| on_active_window(cx, |window, _| window.zoom_window()));
    cx.on_action(|_: &ToggleFullScreen, cx| on_active_window(cx, |window, _| window.toggle_fullscreen()));
    cx.on_action(|_: &BringAllToFront, cx| crate::app::show_main_window(cx));
    // Deferred like the shell's items: set_choice repaints every window, and
    // a menu item is dispatched inside the active window's update.
    cx.on_action(|_: &AppearanceLight, cx| cx.defer(|cx| appearance::set_choice(Choice::Light, cx)));
    cx.on_action(|_: &AppearanceDark, cx| cx.defer(|cx| appearance::set_choice(Choice::Dark, cx)));
    cx.on_action(|_: &AppearanceSystem, cx| cx.defer(|cx| appearance::set_choice(Choice::System, cx)));
    cx.on_action(|_: &OpenGitHub, cx| cx.open_url(REPO_URL));
    cx.on_action(|_: &ReportProblem, cx| cx.open_url(ISSUES_URL));
    // The shell answers these whenever it is on the focus path. These run
    // only when it is not (the quick panel in front, or nothing focused), and
    // bring the main window forward to do it.
    cx.on_action(|_: &NewSession, cx| on_shell(cx, |shell, window, cx| shell.new_session(window, cx)));
    cx.on_action(|_: &Search, cx| on_shell(cx, |shell, window, cx| shell.toggle_search(window, cx)));
    cx.on_action(|_: &ToggleSidebar, cx| on_shell(cx, |shell, _, cx| shell.toggle_sidebar(cx)));
    cx.on_action(|_: &ToggleSettings, cx| on_shell(cx, |shell, _, cx| shell.toggle_settings(cx)));
    cx.on_action(|_: &ToggleQuick, cx| on_shell(cx, |shell, _, cx| shell.toggle_quick(cx)));
}

/// Runs `f` on the main window's shell, with that window in front. Deferred:
/// a menu item is dispatched inside the active window's update, and updating
/// a window from inside its own update fails without a word.
fn on_shell(
    cx: &mut App,
    f: impl FnOnce(&mut crate::ui::shell::Shell, &mut gpui::Window, &mut gpui::Context<crate::ui::shell::Shell>) + 'static,
) {
    cx.defer(move |cx| {
        crate::app::show_main_window(cx);
        crate::app::with_shell(cx, f);
    });
}

/// Runs `f` on whichever window is in front, deferred for the same reason.
fn on_active_window(cx: &mut App, f: impl FnOnce(&mut gpui::Window, &mut App) + 'static) {
    cx.defer(move |cx| {
        if let Some(w) = cx.active_window() {
            let _ = w.update(cx, |_, window, cx| f(window, cx));
        }
    });
}

/// The actions `handle` (and app.rs, for Quit) answers from anywhere: kept
/// beside `handle` so the test can say every menu item does something.
#[cfg(test)]
const HANDLED: &[&dyn gpui::Action] = &[
    &About, &CheckForUpdates, &Hide, &HideOthers, &ShowAll, &CloseWindow, &Minimize, &Zoom, &ToggleFullScreen,
    &BringAllToFront, &AppearanceLight, &AppearanceDark, &AppearanceSystem, &OpenGitHub, &ReportProblem, &NewSession,
    &Search, &ToggleSidebar, &ToggleSettings, &ToggleQuick, &Quit,
];

/// Every action the menu bar can send, with its item's title (for tests).
#[cfg(test)]
pub fn menu_items(menus: &[Menu]) -> Vec<(String, Box<dyn gpui::Action>)> {
    fn walk(items: &[MenuItem], out: &mut Vec<(String, Box<dyn gpui::Action>)>) {
        for item in items {
            match item {
                MenuItem::Action { name, action, .. } => out.push((name.to_string(), action.boxed_clone())),
                MenuItem::Submenu(m) => walk(&m.items, out),
                MenuItem::Separator | MenuItem::SystemMenu(_) => {}
            }
        }
    }
    let mut out = Vec::new();
    for m in menus {
        walk(&m.items, &mut out);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Action, Keymap};

    /// The whole keymap a Mac build ends up with: the app's own keys, then
    /// the menus'. Enough to say which shortcut each item shows.
    fn mac_keymap() -> Keymap {
        let mut b = vec![
            KeyBinding::new("cmd-\\", ToggleSidebar, None),
            KeyBinding::new("cmd-n", NewSession, None),
            KeyBinding::new("cmd-k", Search, None),
            KeyBinding::new("cmd-q", Quit, None),
            KeyBinding::new("cmd-shift-space", ToggleQuick, None),
            KeyBinding::new("cmd-,", ToggleSettings, None),
        ];
        b.extend(bindings(true));
        Keymap::new(b)
    }

    fn shown(keymap: &Keymap, action: &dyn Action) -> Option<String> {
        keymap.bindings_for_action(action).next().map(|b| {
            b.keystrokes().iter().map(|k| k.unparse(gpui::OperatingSystem::Mac)).collect::<Vec<_>>().join(" ")
        })
    }

    #[test]
    fn the_menus_are_the_standard_six() {
        let names: Vec<String> = menus_for(Choice::System).iter().map(|m| m.name.to_string()).collect();
        assert_eq!(names, ["kunai", "File", "Edit", "View", "Window", "Help"]);
    }

    #[test]
    fn every_item_shows_the_key_the_app_answers() {
        let keymap = mac_keymap();
        let want = [
            ("Settings…", Some("cmd-,")),
            ("Hide kunai", Some("cmd-h")),
            ("Hide Others", Some("alt-cmd-h")),
            ("Quit kunai", Some("cmd-q")),
            ("New Session", Some("cmd-n")),
            ("Close Window", Some("cmd-w")),
            ("Undo", Some("cmd-z")),
            ("Redo", Some("shift-cmd-z")),
            ("Cut", Some("cmd-x")),
            ("Copy", Some("cmd-c")),
            ("Paste", Some("cmd-v")),
            ("Select All", Some("cmd-a")),
            ("Search Sessions…", Some("cmd-k")),
            ("Toggle Sidebar", Some("cmd-\\")),
            ("Enter Full Screen", Some("ctrl-cmd-f")),
            ("Minimize", Some("cmd-m")),
            ("Quick Panel", Some("shift-cmd-space")),
            ("About kunai", None),
            ("Check for Updates…", None),
            ("Show All", None),
            ("Zoom", None),
            ("Bring All to Front", None),
            ("Light", None),
            ("Dark", None),
            ("Match System", None),
            ("kunai on GitHub", None),
            ("Report a Problem…", None),
        ];
        let items = menu_items(&menus_for(Choice::System));
        assert_eq!(items.len(), want.len(), "an item was added or dropped without its shortcut being checked");
        for (title, key) in want {
            let (_, action) = items.iter().find(|(t, _)| t == title).unwrap_or_else(|| panic!("no item {title}"));
            let got = shown(&keymap, action.as_ref());
            // Keystroke order is the parser's, so compare as sets of parts.
            let norm = |s: &str| {
                let mut p: Vec<String> = s.split('-').map(str::to_string).collect();
                p.sort();
                p
            };
            assert_eq!(got.as_deref().map(norm), key.map(norm), "{title}");
        }
    }

    /// Every item does something: the app answers it from anywhere (a
    /// global handler in `handle`, listed in `HANDLED`), or it is an Edit item
    /// a focused text box answers, which is exactly the case where it must be
    /// bound so its key works too.
    #[test]
    fn every_item_is_answered() {
        let edit = ["Undo", "Redo", "Cut", "Copy", "Paste", "Select All"];
        let keymap = mac_keymap();
        let handled: Vec<&str> = HANDLED.iter().map(|a| a.name()).collect();
        for (title, action) in menu_items(&menus_for(Choice::System)) {
            if edit.contains(&title.as_str()) {
                assert!(shown(&keymap, action.as_ref()).is_some(), "{title} is answered by a text box but not bound");
            } else {
                assert!(handled.contains(&action.name()), "{title} ({}) has no handler", action.name());
            }
        }
    }

    /// View > Appearance checks the current choice and only that one.
    #[test]
    fn the_current_appearance_is_checked() {
        fn checked(menus: &[Menu]) -> Vec<String> {
            let view = menus.iter().find(|m| m.name == "View").expect("a View menu");
            let look = view
                .items
                .iter()
                .find_map(|i| match i {
                    MenuItem::Submenu(m) if m.name == "Appearance" => Some(m),
                    _ => None,
                })
                .expect("View > Appearance");
            look.items
                .iter()
                .filter_map(|i| match i {
                    MenuItem::Action { name, checked: true, .. } => Some(name.to_string()),
                    _ => None,
                })
                .collect()
        }
        assert_eq!(checked(&menus_for(Choice::Light)), ["Light"]);
        assert_eq!(checked(&menus_for(Choice::Dark)), ["Dark"]);
        assert_eq!(checked(&menus_for(Choice::System)), ["Match System"]);
    }
}
