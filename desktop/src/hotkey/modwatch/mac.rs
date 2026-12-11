// The modifier watcher on a Mac: NSEvent monitors on modifier changes and
// key presses. Listen-only: a monitor sees events and cannot change or
// swallow them, so nothing is taken from other apps.
//
// Two monitors, because neither sees everything. The GLOBAL one sees keys
// pressed in other apps, and only once the app has the Accessibility
// permission (Privacy & Security > Accessibility); macOS gives it nothing
// before then and says nothing either, so `problem` asks the system and
// Settings shows the row's reason with a button to the pane. The LOCAL one
// sees keys pressed in kunai's own windows, which the global one never does,
// and needs no permission. The global one is added once the permission is
// there (re-checked every couple of seconds until then), so granting it
// needs no restart.
//
// Everything here runs on the main thread: the monitors are added from the
// app's startup and its shortcut loop, and AppKit calls them there.

use crate::hotkey::spec::{ModKind, Modifier, Side};
use block2::RcBlock;
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::ptr::NonNull;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    /// Whether this app may watch input in other apps (Accessibility).
    fn AXIsProcessTrusted() -> u8;
    /// The same question, and with the prompt option set, the system's own
    /// prompt, which also puts kunai in the pane's list to be switched on.
    fn AXIsProcessTrustedWithOptions(options: *const c_void) -> u8;
    /// A CFStringRef, toll-free bridged to NSString.
    static kAXTrustedCheckOptionPrompt: *const AnyObject;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    /// The modifier flags held right now, with the device-dependent bits
    /// that say which side.
    fn CGEventSourceFlagsState(state_id: i32) -> u64;
    /// Whether a key (by virtual key code) is down right now.
    fn CGEventSourceKeyState(state_id: i32, key: u16) -> bool;
}

unsafe extern "C" {
    /// The system log: on current macOS it lands in the unified log, under
    /// the process's own name.
    #[link_name = "syslog"]
    fn c_syslog(priority: i32, format: *const std::ffi::c_char, ...);
}

/// LOG_NOTICE: kept by the unified log, unlike info and debug.
const LOG_NOTICE: i32 = 5;

/// kCGEventSourceStateHIDSystemState: the keyboard itself.
const HID_STATE: i32 = 1;

// NSEventType and NSEventMask values.
const KEY_DOWN: usize = 10;
const KEY_UP: usize = 11;
const FLAGS_CHANGED: usize = 12;
const MASK: u64 = (1 << KEY_DOWN) | (1 << KEY_UP) | (1 << FLAGS_CHANGED);

/// How often the permission is asked about while it is missing.
const RECHECK_MS: u64 = 2000;

thread_local! {
    static LOCAL: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
    static GLOBAL: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
    static CHECKED: Cell<u64> = const { Cell::new(0) };
}

/// A modifier key by its virtual key code, with the device-dependent flag
/// bit that is set while that very key is down (NX_DEVICE*KEYMASK).
fn modifier_of(code: u16) -> Option<(Modifier, u64)> {
    let (kind, side, bit) = match code {
        56 => (ModKind::Shift, Side::Left, 0x2),
        60 => (ModKind::Shift, Side::Right, 0x4),
        59 => (ModKind::Ctrl, Side::Left, 0x1),
        62 => (ModKind::Ctrl, Side::Right, 0x2000),
        58 => (ModKind::Alt, Side::Left, 0x20),
        61 => (ModKind::Alt, Side::Right, 0x40),
        55 => (ModKind::Cmd, Side::Left, 0x8),
        54 => (ModKind::Cmd, Side::Right, 0x10),
        // fn, and the globe key that replaced it (NSEventModifierFlagFunction).
        63 | 179 => (ModKind::Fn, Side::Either, 0x80_0000),
        _ => return None,
    };
    Some((Modifier::new(kind, side), bit))
}

fn handle(event: NonNull<AnyObject>) {
    // SAFETY: AppKit hands the monitor a valid NSEvent for the duration of
    // the call; these are plain property reads.
    let event = unsafe { event.as_ref() };
    let ty: usize = unsafe { msg_send![event, type] };
    let code: u16 = unsafe { msg_send![event, keyCode] };
    match ty {
        KEY_DOWN => super::key_down(code as u32, None),
        KEY_UP => super::key_up(code as u32, None),
        FLAGS_CHANGED => {
            let Some((m, bit)) = modifier_of(code) else { return };
            let flags: usize = unsafe { msg_send![event, modifierFlags] };
            let flags = flags as u64;
            if flags & bit != 0 {
                // The event's own flags say exactly which other modifiers
                // are down at this moment, so a modifier whose release was
                // lost is forgotten before it can make this press "not
                // alone". Other keys are asked of the system.
                super::sync(
                    |c| {
                        if c == code as u32 {
                            return None;
                        }
                        match modifier_of(c as u16) {
                            Some((_, b)) => Some(flags & b != 0),
                            None => held(c),
                        }
                    },
                    "modifier pressed",
                );
                super::key_down_fresh(code as u32, Some(m))
            } else {
                super::key_up(code as u32, Some(m))
            }
        }
        _ => {}
    }
}

/// Whether this app has the Accessibility permission. Safe off the main
/// thread.
pub fn trusted() -> bool {
    // SAFETY: a plain query with no arguments.
    unsafe { AXIsProcessTrusted() != 0 }
}

/// Asks for the Accessibility permission the way macOS wants it asked: its
/// prompt the first time, and kunai listed in Privacy & Security >
/// Accessibility either way, so the person only has to flip the switch.
/// Returns whether it is already granted.
pub fn ask_trust() -> bool {
    objc2::rc::autoreleasepool(|_| {
        let (Some(dict), Some(number)) = (AnyClass::get(c"NSDictionary"), AnyClass::get(c"NSNumber")) else { return trusted() };
        // SAFETY: documented class methods; `yes` and the key outlive the
        // dictionary's creation, which retains both.
        let yes: Option<Retained<AnyObject>> = unsafe { msg_send![number, numberWithBool: true] };
        let Some(yes) = yes else { return trusted() };
        let opts: Option<Retained<AnyObject>> = unsafe { msg_send![dict, dictionaryWithObject: &*yes, forKey: kAXTrustedCheckOptionPrompt] };
        let Some(opts) = opts else { return trusted() };
        // SAFETY: an NSDictionary is toll-free bridged to the CFDictionaryRef
        // the call takes, and it lives until the call returns.
        unsafe { AXIsProcessTrustedWithOptions(Retained::as_ptr(&opts).cast()) != 0 }
    })
}

fn add_global() {
    if GLOBAL.with(|g| g.borrow().is_some()) || !trusted() {
        return;
    }
    let Some(cls) = AnyClass::get(c"NSEvent") else { return };
    let block = RcBlock::new(|event: NonNull<AnyObject>| handle(event));
    // SAFETY: the documented class method; AppKit copies the block.
    let monitor: Option<Retained<AnyObject>> = unsafe { msg_send![cls, addGlobalMonitorForEventsMatchingMask: MASK, handler: &*block] };
    GLOBAL.with(|g| *g.borrow_mut() = monitor);
}

pub fn start() -> Result<(), String> {
    if LOCAL.with(|l| l.borrow().is_none()) {
        let cls = AnyClass::get(c"NSEvent").ok_or("AppKit is not loaded")?;
        // The local handler returns the event, so kunai's own windows still
        // receive it: this only listens.
        let block = RcBlock::new(|event: NonNull<AnyObject>| -> *mut AnyObject {
            handle(event);
            event.as_ptr()
        });
        // SAFETY: the documented class method; AppKit copies the block.
        let monitor: Option<Retained<AnyObject>> = unsafe { msg_send![cls, addLocalMonitorForEventsMatchingMask: MASK, handler: &*block] };
        if monitor.is_none() {
            return Err("macOS would not report key presses".into());
        }
        LOCAL.with(|l| *l.borrow_mut() = monitor);
    }
    add_global();
    Ok(())
}

/// Adds the global monitor once the permission arrives, and keeps checking
/// that it still has it. A monitor added under the permission stays dead
/// once the permission is switched off, and is not revived by switching it
/// back on (the "I allowed it and it still does not work" case), so a lost
/// permission drops the monitor, and the permission's return adds a new one.
pub fn poll() {
    if LOCAL.with(|l| l.borrow().is_none()) {
        return;
    }
    let now = super::now_ms();
    if now.saturating_sub(CHECKED.with(Cell::get)) < RECHECK_MS {
        return;
    }
    CHECKED.with(|c| c.set(now));
    let has = GLOBAL.with(|g| g.borrow().is_some());
    let ok = trusted();
    if has && !ok {
        super::note("the Accessibility permission went away; keys in other apps are not seen until it is back");
        remove_global();
    } else if !has && ok {
        add_global();
        if GLOBAL.with(|g| g.borrow().is_some()) {
            super::note("watching keys in other apps (Accessibility permission present)");
        } else {
            super::note("macOS would not add the monitor for keys in other apps");
        }
    }
}

fn remove_global() {
    let Some(monitor) = GLOBAL.with(|g| g.borrow_mut().take()) else { return };
    let Some(cls) = AnyClass::get(c"NSEvent") else { return };
    // SAFETY: the documented class method, given the monitor it returned.
    let _: () = unsafe { msg_send![cls, removeMonitor: &*monitor] };
}

/// Whether a key is held right now, as the keyboard itself reports it:
/// modifiers from the device flags (the same source `side_of` reads), other
/// keys by their key code. None for an ordinary key without the
/// Accessibility permission, where the answer cannot be relied on.
pub fn held(code: u32) -> Option<bool> {
    let code = u16::try_from(code).ok()?;
    if let Some((_, bit)) = modifier_of(code) {
        // SAFETY: a plain query.
        return Some(unsafe { CGEventSourceFlagsState(HID_STATE) } & bit != 0);
    }
    if !trusted() {
        return None;
    }
    // SAFETY: a plain query.
    Some(unsafe { CGEventSourceKeyState(HID_STATE, code) })
}

/// One line into the system log.
pub fn syslog(msg: &str) {
    let Ok(line) = std::ffi::CString::new(format!("kunai: key watcher: {msg}")) else { return };
    // SAFETY: a constant format taking exactly the one C string passed.
    unsafe { c_syslog(LOG_NOTICE, c"%s".as_ptr(), line.as_ptr()) };
}

pub fn problem() -> Option<super::Problem> {
    (!trusted()).then(|| super::Problem {
        text: "A key alone needs the Accessibility permission to be seen in other apps. Allow kunai in Privacy & Security > Accessibility; it works as soon as you do.".into(),
        open: Some(crate::privacy::Pane::Accessibility),
    })
}

/// Which key of `kind` is held now, from the keyboard's own flags.
pub fn side_of(kind: ModKind) -> Option<Side> {
    // SAFETY: a plain query.
    let flags = unsafe { CGEventSourceFlagsState(HID_STATE) };
    let (left, right) = match kind {
        ModKind::Shift => (0x2, 0x4),
        ModKind::Ctrl => (0x1, 0x2000),
        ModKind::Alt => (0x20, 0x40),
        ModKind::Cmd => (0x8, 0x10),
        ModKind::Fn => return Some(Side::Either),
    };
    match (flags & left != 0, flags & right != 0) {
        (true, false) => Some(Side::Left),
        (false, true) => Some(Side::Right),
        _ => None,
    }
}
