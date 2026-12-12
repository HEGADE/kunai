// The modifier watcher on Windows: a low-level keyboard hook on a thread of
// its own, which only listens (every event is passed on unchanged). It needs
// no permission. The one thing it cannot see is a key typed into an app
// running as administrator, which Windows keeps from ordinary apps.

use crate::hotkey::spec::{ModKind, Modifier, Side};
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, KBDLLHOOKSTRUCT, MSG, SetWindowsHookExW, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

static STARTED: OnceLock<Result<(), String>> = OnceLock::new();

/// The Control a keyboard sends ahead of AltGr (Right Alt on many layouts)
/// carries this scan code; it is not a key anybody pressed.
const ALTGR_CONTROL: u32 = 0x21d;

/// A modifier by its side-specific virtual key code, which is what a
/// low-level hook reports.
fn modifier_of(vk: u32) -> Option<Modifier> {
    let (kind, side) = match vk {
        0xa0 => (ModKind::Shift, Side::Left),
        0xa1 => (ModKind::Shift, Side::Right),
        0xa2 => (ModKind::Ctrl, Side::Left),
        0xa3 => (ModKind::Ctrl, Side::Right),
        0xa4 => (ModKind::Alt, Side::Left),
        0xa5 => (ModKind::Alt, Side::Right),
        0x5b => (ModKind::Cmd, Side::Left),
        0x5c => (ModKind::Cmd, Side::Right),
        _ => return None,
    };
    Some(Modifier::new(kind, side))
}

unsafe extern "system" fn hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && lparam != 0 {
        // SAFETY: for WH_KEYBOARD_LL, lparam points at a KBDLLHOOKSTRUCT for
        // the duration of the call.
        let k = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
        if k.scanCode != ALTGR_CONTROL {
            let m = modifier_of(k.vkCode);
            match wparam as u32 {
                WM_KEYDOWN | WM_SYSKEYDOWN => super::key_down(k.vkCode, m),
                WM_KEYUP | WM_SYSKEYUP => super::key_up(k.vkCode, m),
                _ => {}
            }
        }
    }
    // SAFETY: passing the event on, as every hook must.
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

pub fn start() -> Result<(), String> {
    STARTED.get_or_init(spawn).clone()
}

fn spawn() -> Result<(), String> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("kunai-modwatch".into())
        .spawn(move || {
            // SAFETY: a hook on this thread, kept for the life of the app;
            // the message loop below is what Windows calls it from.
            let hooked = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), GetModuleHandleW(std::ptr::null()), 0) };
            if hooked.is_null() {
                let _ = tx.send(Err("Windows would not let kunai watch the keyboard".to_string()));
                return;
            }
            let _ = tx.send(Ok(()));
            // SAFETY: a plain message loop on the hook's own thread.
            unsafe {
                let mut msg: MSG = std::mem::zeroed();
                while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {}
            }
        })
        .map_err(|e| e.to_string())?;
    rx.recv().unwrap_or_else(|_| Err("the key watcher did not start".into()))
}

pub fn problem() -> Option<super::Problem> {
    None
}

pub fn poll() {}

/// Whether a key (by virtual key code) is held right now, for the watchdog.
pub fn held(vk: u32) -> Option<bool> {
    let vk = i32::try_from(vk).ok()?;
    // SAFETY: a plain query.
    Some(unsafe { GetAsyncKeyState(vk) } as u16 & 0x8000 != 0)
}

/// Which key of `kind` is held now.
pub fn side_of(kind: ModKind) -> Option<Side> {
    let (left, right) = match kind {
        ModKind::Shift => (0xa0, 0xa1),
        ModKind::Ctrl => (0xa2, 0xa3),
        ModKind::Alt => (0xa4, 0xa5),
        ModKind::Cmd => (0x5b, 0x5c),
        ModKind::Fn => return None,
    };
    // SAFETY: a plain query.
    let down = |vk: i32| unsafe { GetAsyncKeyState(vk) } as u16 & 0x8000 != 0;
    match (down(left), down(right)) {
        (true, false) => Some(Side::Left),
        (false, true) => Some(Side::Right),
        _ => None,
    }
}
