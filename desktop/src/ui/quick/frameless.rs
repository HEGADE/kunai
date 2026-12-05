// The quick panel's window without a window around it.
//
// GPUI opens a window with no title bar as a *titled* one with its content
// drawn under the bar, so on a Mac the system still gives it a frame: a
// rounded rim and a large drop shadow around the whole window. The panel's
// window is bigger than the panel (it has to leave room to grow when a
// session opens), so that frame showed as a ghost box hanging behind the
// panel. Nothing in GPUI's options turns it off, so the window is made
// borderless here, keeping the non-activating panel bit so it can still take
// the keyboard over a full-screen app.

use gpui::Window;

#[cfg(target_os = "macos")]
pub fn strip(window: &Window) {
    use objc2::runtime::AnyObject;
    use objc2::msg_send;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let Ok(handle) = HasWindowHandle::window_handle(window) else { return };
    let RawWindowHandle::AppKit(h) = handle.as_raw() else { return };
    let view = h.ns_view.as_ptr() as *mut AnyObject;
    // NSWindowStyleMaskBorderless is 0; NSWindowStyleMaskNonactivatingPanel 1 << 7.
    const NONACTIVATING: usize = 1 << 7;
    unsafe {
        let win: *mut AnyObject = msg_send![view, window];
        if win.is_null() {
            return;
        }
        let _: () = msg_send![win, setStyleMask: NONACTIVATING];
        let _: () = msg_send![win, setHasShadow: false];
    }
}

#[cfg(not(target_os = "macos"))]
pub fn strip(_window: &Window) {}
