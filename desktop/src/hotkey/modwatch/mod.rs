// Shortcuts that are a modifier on its own (Right Option, Left Control).
// No system hot-key service registers a bare modifier, so this watches the
// keyboard instead, listen-only, and decides with `machine` when a press
// counts. One watcher per platform:
//
// - Linux (X11): XInput2 raw key events on the root window, which any client
//   may select without root. Wayland does not let an app see keys pressed in
//   other apps at all, so there it says so instead of pretending.
// - Mac: an NSEvent monitor on modifier changes and key presses. Watching
//   keys in other apps needs the Accessibility permission; without it the
//   row in Settings says so and opens the pane.
// - Windows: a low-level keyboard hook on its own thread. No permission,
//   though it cannot see keys typed into an app running as administrator.
//
// Watchers feed key events (from any thread) into the hub below; the app's
// own shortcut loop (hotkey::start) drains what fired on the main thread, the
// same place registered hot keys arrive, and ticks the holds.

pub mod machine;

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod platform;
#[cfg(target_os = "macos")]
#[path = "mac.rs"]
mod platform;
#[cfg(target_os = "windows")]
#[path = "windows.rs"]
mod platform;
#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
mod platform {
    use crate::hotkey::spec::{ModKind, Side};
    pub fn start() -> Result<(), String> {
        Err("a key alone is not supported on this system".into())
    }
    pub fn problem() -> Option<super::Problem> {
        None
    }
    pub fn side_of(_: ModKind) -> Option<Side> {
        None
    }
    pub fn held(_: u32) -> Option<bool> {
        None
    }
    pub fn poll() {}
}

#[cfg(target_os = "macos")]
pub use platform::{ask_trust, trusted};

use super::Slot;
use super::spec::{ModKind, Modifier, Side};
use machine::{Key, Machine, Mode, Out};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, OnceLock};
use std::time::Instant;

/// Why a modifier-alone shortcut is not working, for Settings to show, and
/// the system page that fixes it when there is one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub text: String,
    pub open: Option<crate::privacy::Pane>,
}

#[derive(Default)]
struct Hub {
    machines: HashMap<Slot, Machine>,
    fired: Vec<(Slot, bool)>,
    /// While Settings records a new shortcut, a press is the recording, not
    /// the shortcut. Until this time, so a recording abandoned with its
    /// window closed cannot switch the shortcuts off for good.
    paused_until: Option<u64>,
}

static HUB: LazyLock<Mutex<Hub>> = LazyLock::new(|| Mutex::new(Hub::default()));

/// Milliseconds since the watcher's first use: the clock the machines run on.
pub fn now_ms() -> u64 {
    static BASE: OnceLock<Instant> = OnceLock::new();
    BASE.get_or_init(Instant::now).elapsed().as_millis() as u64
}

fn emit(hub: &mut Hub, slot: Slot, out: Out) {
    hub.fired.push((slot, out == Out::Press));
}

/// A key went down. Called by the platform watcher, on whatever thread it runs.
pub(crate) fn key_down(code: u32, modifier: Option<Modifier>) {
    let now = now_ms();
    let Ok(mut hub) = HUB.lock() else { return };
    if hub.paused_until.is_some_and(|t| now < t) {
        return;
    }
    let mut out = Vec::new();
    for (slot, m) in hub.machines.iter_mut() {
        if let Some(o) = m.down(Key { code, modifier }, now) {
            out.push((*slot, o));
        }
    }
    for (slot, o) in out {
        emit(&mut hub, slot, o);
    }
}

/// A key the system never repeats went down (a Mac modifier). If it is
/// already held, its release was lost: that is reported first, so the press
/// starts over instead of reading as a repeat of a press long gone.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn key_down_fresh(code: u32, modifier: Option<Modifier>) {
    let stuck = HUB.lock().is_ok_and(|hub| hub.machines.values().any(|m| m.holds(code)));
    if stuck {
        note(&format!("key {code} went down again with no release seen; starting over"));
        key_up(code, modifier);
    }
    key_down(code, modifier);
}

/// Checks every key the machines believe held against the system (`held`,
/// see `Machine::sync`) and forgets the ones whose release was lost.
pub(crate) fn sync(held: impl Fn(u32) -> Option<bool>, when: &str) {
    let Ok(mut hub) = HUB.lock() else { return };
    let mut out = Vec::new();
    let mut forgot = 0;
    for (slot, m) in hub.machines.iter_mut() {
        if !m.busy() {
            continue;
        }
        let s = m.sync(&held);
        forgot += s.forgot;
        if let Some(o) = s.out {
            out.push((*slot, o));
        }
    }
    for (slot, o) in out {
        emit(&mut hub, slot, o);
    }
    if forgot > 0 {
        note(&format!("forgot {forgot} key(s) whose release was never reported ({when})"));
    }
}

/// A line for the log. On a Mac an app opened from Finder has no stderr
/// anyone reads, so it also goes to the system log, where
/// `log show --predicate 'process == "kunai"'` finds it.
pub(crate) fn note(msg: &str) {
    eprintln!("kunai: key watcher: {msg}");
    #[cfg(target_os = "macos")]
    platform::syslog(msg);
}

/// A key came up.
pub(crate) fn key_up(code: u32, modifier: Option<Modifier>) {
    let now = now_ms();
    let Ok(mut hub) = HUB.lock() else { return };
    if hub.paused_until.is_some_and(|t| now < t) {
        return;
    }
    let mut out = Vec::new();
    for (slot, m) in hub.machines.iter_mut() {
        for o in m.up(Key { code, modifier }, now) {
            out.push((*slot, o));
        }
    }
    for (slot, o) in out {
        emit(&mut hub, slot, o);
    }
}

/// Watches for `slot`'s modifier, or stops watching for it (None). Starts the
/// platform watcher on first use; its failure (no X display, Wayland) is the
/// error. A missing permission is not an error here, since the shortcut is
/// kept and starts working once it is granted: `problem` reports it.
pub fn set(slot: Slot, target: Option<(Modifier, Mode)>) -> Result<(), String> {
    if let Some(t) = target {
        platform::start()?;
        let mut hub = HUB.lock().map_err(|_| "the key watcher stopped".to_string())?;
        if hub.machines.get(&slot).map(Machine::target) != Some(t) {
            hub.machines.insert(slot, Machine::new(t.0, t.1));
        }
    } else if let Ok(mut hub) = HUB.lock()
        && let Some(mut m) = hub.machines.remove(&slot)
        && let Some(o) = m.reset()
    {
        emit(&mut hub, slot, o);
    }
    Ok(())
}

/// What fired since the last call, after letting any waiting hold begin.
/// Called from the app's shortcut loop on the main thread.
pub fn drain() -> Vec<(Slot, bool)> {
    platform::poll();
    let now = now_ms();
    // The watchdog: while anything is held, check it is really held, so a
    // lost release can neither spoil every later press nor leave a hold
    // (the microphone) running after the key is let go.
    if now.saturating_sub(LAST_SYNC.load(Ordering::Relaxed)) >= SYNC_MS {
        LAST_SYNC.store(now, Ordering::Relaxed);
        sync(platform::held, "watchdog");
    }
    let Ok(mut hub) = HUB.lock() else { return Vec::new() };
    if hub.machines.is_empty() && hub.fired.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (slot, m) in hub.machines.iter_mut() {
        if let Some(o) = m.tick(now) {
            out.push((*slot, o));
        }
    }
    for (slot, o) in out {
        emit(&mut hub, slot, o);
    }
    std::mem::take(&mut hub.fired)
}

/// How often the watchdog checks held keys against the system.
const SYNC_MS: u64 = 250;
static LAST_SYNC: AtomicU64 = AtomicU64::new(0);

/// How long a recording may hold the shortcuts off.
const PAUSE_MS: u64 = 60_000;

/// Holds every modifier-alone shortcut while Settings records a new one.
pub fn pause(on: bool) {
    let now = now_ms();
    if let Ok(mut hub) = HUB.lock() {
        hub.paused_until = on.then_some(now + PAUSE_MS);
        let mut out = Vec::new();
        for (slot, m) in hub.machines.iter_mut() {
            if let Some(o) = m.reset() {
                out.push((*slot, o));
            }
        }
        for (slot, o) in out {
            emit(&mut hub, slot, o);
        }
    }
}

/// Why watching a modifier alone does not work here, if it does not.
pub fn problem() -> Option<Problem> {
    if let Err(e) = platform::start() {
        return Some(Problem { text: e, open: None });
    }
    platform::problem()
}

/// Which key of a modifier is held right now, when the system can say: for
/// recording "Right Option" rather than just "Option".
pub fn side_of(kind: ModKind) -> Option<Side> {
    platform::side_of(kind)
}
