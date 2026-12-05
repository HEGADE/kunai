// The quick panel's window without a window around it.
//
// GPUI opens a window with no title bar as a *titled* one with its content
// drawn under the bar, so on a Mac the system still gives it a frame: a
// rounded rim and a large drop shadow around the whole window. The panel's
// window is bigger than the panel (it has to leave room to grow when a
// session opens), so that frame showed as a ghost box hanging behind the
// panel. Nothing in GPUI's options turns it off, so the window is made
// borderless here. It is an ordinary (activating) floating panel now, so no
// other style bit is kept: the non-activating bit it once carried is what
// kept the keyboard and drags from reaching it on a Mac.

use gpui::Window;

#[cfg(target_os = "macos")]
pub fn strip(window: &Window) {
    use objc2::runtime::{AnyObject, Bool};
    use objc2::msg_send;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let Ok(handle) = HasWindowHandle::window_handle(window) else { return };
    let RawWindowHandle::AppKit(h) = handle.as_raw() else { return };
    let view = h.ns_view.as_ptr() as *mut AnyObject;
    // NSWindowStyleMaskBorderless.
    const BORDERLESS: usize = 0;
    unsafe {
        let win: *mut AnyObject = msg_send![view, window];
        if win.is_null() {
            return;
        }
        let was_key: Bool = msg_send![win, isKeyWindow];
        let _: () = msg_send![win, setStyleMask: BORDERLESS];
        let _: () = msg_send![win, setHasShadow: false];
        // The panel is dragged by its own header (start_window_move), which
        // AppKit refuses for a window that is not movable. GPUI sets this
        // from is_movable when it builds the window; it is said again here
        // so the panel's one way of moving never rests on what a style
        // change does or does not keep.
        let _: () = msg_send![win, setMovable: Bool::YES];
        // Taking the title bar away rebuilds the window's frame around the
        // content, and AppKit can leave the window itself as the first
        // responder when it does. Keys then stop at the window instead of
        // reaching GPUI's view: Escape, the arrows and Enter, which GPUI
        // routes through the view's text input, would do nothing. So the view
        // is handed the keyboard back, and the panel stays the key window it
        // was opened as.
        let _: Bool = msg_send![win, makeFirstResponder: view];
        if was_key.as_bool() {
            let _: () = msg_send![win, makeKeyWindow];
        }
    }
}

#[cfg(not(target_os = "macos"))]
pub fn strip(_window: &Window) {}
