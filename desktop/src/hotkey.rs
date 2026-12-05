// The quick panel's shortcut from anywhere on the computer, not just inside
// the app. GPUI only sees keys while one of its windows has focus, so this
// asks the operating system for the key instead: a registered hotkey on macOS
// (no Accessibility permission needed) and a key grab on Linux (X11).
//
// macOS requires the registration to happen on the main thread, where the
// app's event loop runs; `install` is called from the app's startup, which is
// that thread. Presses arrive on a channel the app polls.

use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use gpui::{App, AsyncApp};
use std::cell::RefCell;
use std::time::Duration;

thread_local! {
    // The manager and what it has registered. Main-thread only, like the
    // registration itself.
    static STATE: RefCell<Option<(GlobalHotKeyManager, Option<HotKey>)>> = const { RefCell::new(None) };
}

/// Starts listening for the shortcut and calls `on_press` on each press.
/// Returns why the shortcut could not be registered, if it could not (taken by
/// another app, or not a key the system accepts); the app still works.
pub fn install(shortcut: &str, on_press: impl Fn(&mut App) + 'static, cx: &mut App) -> Result<(), String> {
    let manager = GlobalHotKeyManager::new().map_err(|e| format!("{e}"))?;
    STATE.with(|s| *s.borrow_mut() = Some((manager, None)));
    let result = set(shortcut);
    cx.spawn(async move |cx: &mut AsyncApp| {
        let rx = GlobalHotKeyEvent::receiver();
        loop {
            cx.background_executor().timer(Duration::from_millis(40)).await;
            while let Ok(ev) = rx.try_recv() {
                if std::env::var_os("KUNAI_DESKTOP_DEBUG").is_some() {
                    eprintln!("kunai: hotkey event {:?} {:?}", ev.id(), ev.state());
                }
                if ev.state() == HotKeyState::Pressed && STATE.with(|s| s.borrow().as_ref().and_then(|x| x.1).is_some_and(|k| k.id() == ev.id())) {
                    cx.update(|cx| on_press(cx));
                }
            }
        }
    })
    .detach();
    result
}

thread_local! {
    // Why the shortcut is not registered, for Settings to say.
    static ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
}

pub fn set_error(e: Option<String>) {
    ERROR.with(|x| *x.borrow_mut() = e);
}

/// Why the shortcut is not working, if it is not.
pub fn error() -> Option<String> {
    ERROR.with(|x| x.borrow().clone())
}

/// Replaces the registered shortcut. An empty string turns it off. On
/// failure the previous shortcut stays registered, so a bad choice never
/// leaves the person with no way in.
pub fn set(shortcut: &str) -> Result<(), String> {
    let new = if shortcut.trim().is_empty() {
        None
    } else {
        Some(shortcut.parse::<HotKey>().map_err(|e| format!("{e}"))?)
    };
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let Some((manager, current)) = s.as_mut() else { return Err("the shortcut service is not running".to_string()) };
        if *current == new {
            return Ok(());
        }
        if let Some(k) = new {
            manager.register(k).map_err(|e| format!("{e}"))?;
        }
        if let Some(old) = current.take() {
            let _ = manager.unregister(old);
        }
        *current = new;
        Ok(())
    })
}

/// The same shortcut in GPUI's spelling ("cmd-shift-space"), for windows of
/// our own: while the quick panel has focus it holds the keyboard, so the
/// system never sees the press and the panel has to answer it itself.
pub fn as_keystroke(shortcut: &str) -> Option<String> {
    let parts: Vec<String> = shortcut
        .split('+')
        .map(|p| match p.trim().to_lowercase().as_str() {
            "command" | "cmd" | "meta" => if cfg!(target_os = "macos") { "cmd".into() } else { "super".into() },
            "super" => if cfg!(target_os = "macos") { "cmd".into() } else { "super".into() },
            "option" => "alt".into(),
            "control" => "ctrl".into(),
            k => k.strip_prefix("key").unwrap_or(k).to_string(),
        })
        .collect();
    (!parts.iter().any(|p| p.is_empty())).then(|| parts.join("-"))
}

/// "cmd+shift+space" as a person reads it on this system: "⌘⇧Space" on a
/// Mac, "Ctrl+Shift+Space" elsewhere.
pub fn display(shortcut: &str) -> String {
    let mac = cfg!(target_os = "macos");
    let parts: Vec<String> = shortcut
        .split('+')
        .map(|p| {
            let p = p.trim();
            match (p.to_lowercase().as_str(), mac) {
                ("cmd" | "command" | "super" | "meta", true) => "\u{2318}".into(),
                ("cmd" | "command" | "super" | "meta", false) => "Super".into(),
                ("shift", true) => "\u{21e7}".into(),
                ("alt" | "option", true) => "\u{2325}".into(),
                ("ctrl" | "control", true) => "\u{2303}".into(),
                ("ctrl" | "control", false) => "Ctrl".into(),
                ("alt" | "option", false) => "Alt".into(),
                ("shift", false) => "Shift".into(),
                ("space", _) => "Space".into(),
                (k, _) => {
                    let k = k.strip_prefix("key").unwrap_or(k);
                    let mut c = k.chars();
                    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
                }
            }
        })
        .collect();
    if mac { parts.join("") } else { parts.join("+") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_spell_the_same_for_our_own_windows() {
        assert_eq!(as_keystroke("ctrl+alt+k").as_deref(), Some("ctrl-alt-k"));
        assert_eq!(as_keystroke("shift+").as_deref(), None);
    }

    #[test]
    fn the_default_shortcuts_parse() {
        for s in ["cmd+shift+space", "ctrl+shift+space", "alt+space", "ctrl+alt+k"] {
            assert!(s.parse::<HotKey>().is_ok(), "{s} should parse");
        }
        assert!("shift+".parse::<HotKey>().is_err());
    }

    #[test]
    fn display_reads_like_the_system() {
        if cfg!(target_os = "macos") {
            assert_eq!(display("cmd+shift+space"), "\u{2318}\u{21e7}Space");
        } else {
            assert_eq!(display("ctrl+shift+space"), "Ctrl+Shift+Space");
            assert_eq!(display("ctrl+alt+k"), "Ctrl+Alt+K");
        }
    }
}
