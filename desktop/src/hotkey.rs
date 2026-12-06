// Shortcuts from anywhere on the computer, not just inside the app: the
// quick panel's, and the one held to point at something (ui/capture). GPUI only sees keys while one of its windows has focus, so this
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
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

/// What a shortcut is for. Each holds its own keys and its own handler, so
/// changing one never disturbs another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Slot {
    /// The quick panel: a press opens or closes it.
    Quick,
    /// "Point at it": held while pointing, released to send.
    Capture,
    /// Escape while pointing. Registered only while the overlay is up, since
    /// a global Escape would otherwise take the key from every other app.
    CaptureCancel,
}

/// Called with true on a press and false on the release.
type Handler = Rc<dyn Fn(bool, &mut App)>;

struct State {
    manager: GlobalHotKeyManager,
    keys: HashMap<Slot, Vec<HotKey>>,
    handlers: HashMap<Slot, Handler>,
}

thread_local! {
    // The manager, what it has registered, and who to tell. Main-thread
    // only, like the registration itself.
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    // Why a slot's shortcut is not registered, for Settings to say. Apart
    // from the state, so a service that never started can still say why.
    static ERRORS: RefCell<HashMap<Slot, String>> = RefCell::new(HashMap::new());
}

/// Starts the shortcut service (once) and listens for presses and releases.
pub fn start(cx: &mut App) -> Result<(), String> {
    if STATE.with(|s| s.borrow().is_some()) {
        return Ok(());
    }
    let manager = GlobalHotKeyManager::new().map_err(|e| format!("{e}"))?;
    STATE.with(|s| *s.borrow_mut() = Some(State { manager, keys: HashMap::new(), handlers: HashMap::new() }));
    cx.spawn(async move |cx: &mut AsyncApp| {
        let rx = GlobalHotKeyEvent::receiver();
        loop {
            cx.background_executor().timer(Duration::from_millis(40)).await;
            while let Ok(ev) = rx.try_recv() {
                if std::env::var_os("KUNAI_DESKTOP_DEBUG").is_some() {
                    eprintln!("kunai: hotkey event {:?} {:?}", ev.id(), ev.state());
                }
                let handler = STATE.with(|s| {
                    let s = s.borrow();
                    let s = s.as_ref()?;
                    let slot = s.keys.iter().find(|(_, ks)| ks.iter().any(|k| k.id() == ev.id())).map(|(slot, _)| *slot)?;
                    s.handlers.get(&slot).cloned()
                });
                if let Some(h) = handler {
                    let pressed = ev.state() == HotKeyState::Pressed;
                    cx.update(|cx| h(pressed, cx));
                }
            }
        }
    })
    .detach();
    Ok(())
}

/// Who to call when `slot`'s keys go down and come up.
pub fn on(slot: Slot, handler: impl Fn(bool, &mut App) + 'static) {
    STATE.with(|s| {
        if let Some(s) = s.borrow_mut().as_mut() {
            s.handlers.insert(slot, Rc::new(handler));
        }
    });
}

/// Starts listening for the quick panel's shortcut and calls `on_press` on
/// each press. Returns why the shortcut could not be registered, if it could
/// not (taken by another app, or not a key the system accepts); the app still
/// works.
pub fn install(shortcut: &str, on_press: impl Fn(&mut App) + 'static, cx: &mut App) -> Result<(), String> {
    start(cx)?;
    on(Slot::Quick, move |pressed, cx| {
        if pressed {
            on_press(cx)
        }
    });
    set(shortcut)
}

pub fn set_error(e: Option<String>) {
    set_slot_error(Slot::Quick, e)
}

/// Why the quick panel's shortcut is not working, if it is not.
pub fn error() -> Option<String> {
    slot_error(Slot::Quick)
}

pub fn set_slot_error(slot: Slot, e: Option<String>) {
    ERRORS.with(|x| {
        let mut x = x.borrow_mut();
        match e {
            Some(e) => x.insert(slot, e),
            None => x.remove(&slot),
        };
    });
}

pub fn slot_error(slot: Slot) -> Option<String> {
    ERRORS.with(|x| x.borrow().get(&slot).cloned())
}

/// Replaces the quick panel's shortcut. An empty string turns it off. On
/// failure the previous shortcut stays registered, so a bad choice never
/// leaves the person with no way in.
pub fn set(shortcut: &str) -> Result<(), String> {
    set_slot(Slot::Quick, shortcut)
}

/// Replaces one slot's shortcut, with the same rules as `set`.
pub fn set_slot(slot: Slot, shortcut: &str) -> Result<(), String> {
    let keys: Vec<&str> = if shortcut.trim().is_empty() { Vec::new() } else { vec![shortcut] };
    set_keys(slot, &keys)
}

/// Replaces every key a slot answers to. All or nothing: if one cannot be
/// registered, the slot keeps what it had.
pub fn set_keys(slot: Slot, shortcuts: &[&str]) -> Result<(), String> {
    let mut new = Vec::new();
    for s in shortcuts {
        new.push(s.parse::<HotKey>().map_err(|e| format!("{e}"))?);
    }
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let Some(s) = s.as_mut() else { return Err("the shortcut service is not running".to_string()) };
        let current = s.keys.get(&slot).cloned().unwrap_or_default();
        if current == new {
            return Ok(());
        }
        let mut added = Vec::new();
        for k in new.iter().filter(|k| !current.contains(k)) {
            if let Err(e) = s.manager.register(*k) {
                for a in added {
                    let _ = s.manager.unregister(a);
                }
                return Err(format!("{e}"));
            }
            added.push(*k);
        }
        for old in current.iter().filter(|k| !new.contains(k)) {
            let _ = s.manager.unregister(*old);
        }
        s.keys.insert(slot, new);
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
        for s in ["cmd+shift+space", "ctrl+shift+space", "alt+space", "ctrl+alt+k", "alt+shift+space", "alt+shift+escape", "escape"] {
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
