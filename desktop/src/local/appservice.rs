// Registering the server as the app's own background agent, the system's way
// (SMAppService, macOS 13 and later).
//
// Chosen over writing a plist into ~/Library/LaunchAgents ourselves because
// the system then knows the server belongs to the app: it runs from inside the
// bundle (so it is the signed, notarized binary and nothing else), it shows in
// System Settings > General > Login Items under the app's name and icon rather
// than as an unidentified program, the person can switch it off there, and it
// goes away with the app. The cost is that its definition is static, inside
// the signed app, which is why each person's options live in
// ~/.kunai/server.json instead (see mod.rs).
//
// Called through the Objective-C runtime directly (objc2 is already here for
// the window code), so no new dependency. Every call is wrapped in an
// autorelease pool because it may run on a thread of its own.

/// SMAppServiceStatus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    NotRegistered,
    Enabled,
    RequiresApproval,
    /// The system cannot find the definition in the app (or this is not a Mac).
    NotFound,
}

impl Status {
    pub fn from_raw(n: isize) -> Status {
        match n {
            1 => Status::Enabled,
            2 => Status::RequiresApproval,
            3 => Status::NotFound,
            _ => Status::NotRegistered,
        }
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::Status;
    use crate::local::PLIST_NAME;
    use objc2::msg_send;
    use objc2::rc::autoreleasepool;
    use objc2::runtime::{AnyClass, AnyObject, Bool};
    use std::ffi::{CStr, CString, c_char};
    use std::ptr::null_mut;

    #[link(name = "ServiceManagement", kind = "framework")]
    unsafe extern "C" {}

    /// An autoreleased NSString.
    unsafe fn ns_string(s: &str) -> *mut AnyObject {
        let c = CString::new(s).expect("no NUL in a plist name");
        let Some(cls) = AnyClass::get(c"NSString") else { return null_mut() };
        unsafe { msg_send![cls, stringWithUTF8String: c.as_ptr()] }
    }

    unsafe fn rust_string(ns: *mut AnyObject) -> String {
        if ns.is_null() {
            return String::new();
        }
        let p: *const c_char = unsafe { msg_send![ns, UTF8String] };
        if p.is_null() { String::new() } else { unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned() }
    }

    /// `[SMAppService agentServiceWithPlistName:]`, or null before macOS 13.
    unsafe fn service() -> *mut AnyObject {
        let Some(cls) = AnyClass::get(c"SMAppService") else { return null_mut() };
        let name = unsafe { ns_string(PLIST_NAME) };
        if name.is_null() {
            return null_mut();
        }
        unsafe { msg_send![cls, agentServiceWithPlistName: name] }
    }

    pub fn status() -> Status {
        autoreleasepool(|_| unsafe {
            let svc = service();
            if svc.is_null() {
                return Status::NotFound;
            }
            let raw: isize = msg_send![svc, status];
            Status::from_raw(raw)
        })
    }

    fn call(sel: &str) -> Result<(), String> {
        autoreleasepool(|_| unsafe {
            let svc = service();
            if svc.is_null() {
                return Err("this macOS cannot register an app's background agent".into());
            }
            let mut err: *mut AnyObject = null_mut();
            let ok: Bool = if sel == "register" {
                msg_send![svc, registerAndReturnError: &mut err as *mut *mut AnyObject]
            } else {
                msg_send![svc, unregisterAndReturnError: &mut err as *mut *mut AnyObject]
            };
            if ok.as_bool() {
                return Ok(());
            }
            let desc: *mut AnyObject = if err.is_null() { null_mut() } else { msg_send![err, localizedDescription] };
            let code: isize = if err.is_null() { 0 } else { msg_send![err, code] };
            let text = rust_string(desc);
            Err(if text.is_empty() { format!("the system refused (error {code})") } else { format!("{text} (error {code})") })
        })
    }

    pub fn register() -> Result<(), String> {
        call("register")
    }

    pub fn unregister() -> Result<(), String> {
        call("unregister")
    }

    /// Opens System Settings at Login Items, where a switched-off agent is
    /// switched back on.
    pub fn open_login_items() {
        autoreleasepool(|_| unsafe {
            if let Some(cls) = AnyClass::get(c"SMAppService") {
                let _: () = msg_send![cls, openSystemSettingsLoginItems];
            }
        })
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use super::Status;

    pub fn status() -> Status {
        Status::NotFound
    }

    pub fn register() -> Result<(), String> {
        Err("only a Mac registers the app's server".into())
    }

    pub fn unregister() -> Result<(), String> {
        Ok(())
    }

    pub fn open_login_items() {}
}

pub use imp::{open_login_items, register, status, unregister};
