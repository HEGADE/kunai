// The modifier watcher on Linux: XInput2 raw key events on the root window.
// Raw events are reported to any client that selects them, whatever window
// has focus and with no grab, so nothing is taken from other apps and no root
// is needed. The thread blocks on the X connection; it costs nothing while no
// key is pressed.

use crate::hotkey::spec::{ModKind, Modifier, Side};
use std::collections::HashMap;
use std::sync::OnceLock;
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xinput::{ConnectionExt as _, EventMask, XIEventMask};
use x11rb::protocol::xproto::ConnectionExt as _;

/// XIAllMasterDevices: the keyboard as the session sees it.
const ALL_MASTERS: u16 = 1;

const WAYLAND: &str = "This is a Wayland session, which does not let an app see keys pressed in other apps, so a key alone cannot work here. Pick a combination, or log in to an X11 session.";

static STARTED: OnceLock<Result<(), String>> = OnceLock::new();

fn wayland() -> bool {
    std::env::var("XDG_SESSION_TYPE").is_ok_and(|v| v.eq_ignore_ascii_case("wayland"))
        || (std::env::var_os("WAYLAND_DISPLAY").is_some() && std::env::var_os("DISPLAY").is_none())
}

/// The modifier a keysym names, with its side.
fn modifier_of(keysym: u32) -> Option<Modifier> {
    let (kind, side) = match keysym {
        0xffe1 => (ModKind::Shift, Side::Left),
        0xffe2 => (ModKind::Shift, Side::Right),
        0xffe3 => (ModKind::Ctrl, Side::Left),
        0xffe4 => (ModKind::Ctrl, Side::Right),
        0xffe7 | 0xffe9 => (ModKind::Alt, Side::Left),
        // Right Alt is AltGr (ISO_Level3_Shift) on many layouts.
        0xffe8 | 0xffea | 0xfe03 => (ModKind::Alt, Side::Right),
        0xffeb => (ModKind::Cmd, Side::Left),
        0xffec => (ModKind::Cmd, Side::Right),
        _ => return None,
    };
    Some(Modifier::new(kind, side))
}

/// Keycode -> the modifier it is, from the server's keyboard mapping.
fn modifier_keys(conn: &impl Connection) -> Result<HashMap<u32, Modifier>, String> {
    let setup = conn.setup();
    let (min, max) = (setup.min_keycode, setup.max_keycode);
    let reply = conn
        .get_keyboard_mapping(min, max - min + 1)
        .map_err(|e| e.to_string())?
        .reply()
        .map_err(|e| e.to_string())?;
    let per = reply.keysyms_per_keycode.max(1) as usize;
    let mut out = HashMap::new();
    for (i, syms) in reply.keysyms.chunks(per).enumerate() {
        // The unshifted and shifted levels: Meta_L sits on Alt_L's shift.
        if let Some(m) = syms.iter().take(2).find_map(|s| modifier_of(*s)) {
            out.insert(min as u32 + i as u32, m);
        }
    }
    Ok(out)
}

pub fn start() -> Result<(), String> {
    STARTED.get_or_init(spawn).clone()
}

fn spawn() -> Result<(), String> {
    if wayland() {
        return Err(WAYLAND.into());
    }
    let (conn, screen) = x11rb::connect(None).map_err(|e| format!("A key alone needs an X display, and none answered ({e})."))?;
    // 2.2, not 2.0: a 2.0 client is sent no raw events while another client
    // holds a grab, and a registered hot key IS a grab, so the release of the
    // quick panel's own F9 would be missed and every press after it would
    // look like a modifier used with a key still held.
    let ok = conn
        .xinput_xi_query_version(2, 2)
        .ok()
        .and_then(|c| c.reply().ok())
        .is_some_and(|v| (v.major_version, v.minor_version) >= (2, 1));
    if !ok {
        return Err("The X server has no XInput 2.1, which watching a key alone needs.".into());
    }
    let root = conn.setup().roots[screen].root;
    let keys = modifier_keys(&conn)?;
    let mask = EventMask { deviceid: ALL_MASTERS, mask: vec![XIEventMask::RAW_KEY_PRESS | XIEventMask::RAW_KEY_RELEASE] };
    conn.xinput_xi_select_events(root, &[mask])
        .map_err(|e| e.to_string())?
        .check()
        .map_err(|e| format!("The X server refused to report keys ({e})."))?;
    std::thread::Builder::new()
        .name("kunai-modwatch".into())
        .spawn(move || {
            loop {
                match conn.wait_for_event() {
                    Ok(Event::XinputRawKeyPress(e)) => super::key_down(e.detail, keys.get(&e.detail).copied()),
                    Ok(Event::XinputRawKeyRelease(e)) => super::key_up(e.detail, keys.get(&e.detail).copied()),
                    Ok(_) => {}
                    Err(e) => {
                        eprintln!("kunai: the key watcher lost the X display: {e}");
                        return;
                    }
                }
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn problem() -> Option<super::Problem> {
    None
}

pub fn poll() {}

/// Raw XInput 2 events are not lost the way a Mac monitor's can be, so the
/// watchdog has nothing to check against here.
pub fn held(_: u32) -> Option<bool> {
    None
}

/// Which key of `kind` is held now, asked of the X server directly.
pub fn side_of(kind: ModKind) -> Option<Side> {
    if wayland() {
        return None;
    }
    let (conn, _) = x11rb::connect(None).ok()?;
    let keys = modifier_keys(&conn).ok()?;
    let map = conn.query_keymap().ok()?.reply().ok()?.keys;
    let mut sides = keys
        .iter()
        .filter(|(code, m)| m.kind == kind && map.get(**code as usize / 8).is_some_and(|b| b & (1 << (**code % 8)) != 0))
        .map(|(_, m)| m.side);
    let first = sides.next()?;
    sides.all(|s| s == first).then_some(first)
}
