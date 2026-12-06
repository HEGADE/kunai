// The overlay's window: over everything on the display under the pointer,
// full-screen apps included, the size of the display, with nothing of its
// own around it.
//
// It is a pop-up: on a Mac a non-activating panel at the pop-up level that
// joins every Space, so it covers a full-screen video where an ordinary
// floating window would send the person to another Space; on X11 an
// override-redirect window no window manager moves or decorates. Neither is
// promised the keyboard, which is why Escape is also a global shortcut while
// the overlay is up (ui/shell/capture.rs), and why the mouse is all the
// overlay itself relies on.

use super::CaptureOverlay;
use gpui::{
    App, AppContext as _, Bounds, DisplayId, Pixels, Window, WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowKind,
    WindowOptions, point, px, size,
};

/// Where the pointer is, and the display it is on.
#[derive(Clone, Debug)]
pub struct Located {
    pub display: Option<DisplayId>,
    /// The display's bounds, in the coordinates a window is opened with.
    pub bounds: Bounds<Pixels>,
    /// The pointer on that display, in its logical points.
    pub local: (f32, f32),
    /// The pointer as the capture engine takes it.
    pub global: (f32, f32),
}

/// Finds the pointer from one of our windows. GPUI asks the system for the
/// live position relative to that window (a query on X11, the mouse location
/// on a Mac), so it is right wherever the pointer is, over our window or not.
///
/// The limit: on a Mac a window's origin is measured from its own display, so
/// the display is taken to be the one that window is on. With one display,
/// or the pointer on the same display as kunai's window, that is exact.
pub fn locate(window: &Window, cx: &App) -> Located {
    let origin = window.bounds().origin;
    let m = window.mouse_position();
    let p = point(origin.x + m.x, origin.y + m.y);
    let own = window.display(cx);
    let hit = |b: &Bounds<Pixels>| b.contains(&p);
    let display = own
        .clone()
        .filter(|d| hit(&d.bounds()))
        .or_else(|| cx.displays().into_iter().find(|d| hit(&d.bounds())))
        .or(own)
        .or_else(|| cx.primary_display());
    let bounds = display.as_ref().map(|d| d.bounds()).unwrap_or_else(|| Bounds::new(point(px(0.), px(0.)), size(px(1280.), px(800.))));
    let local = (f32::from(p.x - bounds.origin.x), f32::from(p.y - bounds.origin.y));
    Located { display: display.map(|d| d.id()), bounds, local, global: (f32::from(p.x), f32::from(p.y)) }
}

/// Opens the overlay over `at`'s display, `points` in size (the still's).
pub fn open(
    at: &Located,
    points: (f32, f32),
    build: impl FnOnce(&mut Window, &mut gpui::Context<CaptureOverlay>) -> CaptureOverlay,
    cx: &mut App,
) -> anyhow::Result<WindowHandle<CaptureOverlay>> {
    let bounds = Bounds::new(at.bounds.origin, size(px(points.0), px(points.1)));
    let handle = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            display_id: at.display,
            titlebar: None,
            kind: WindowKind::PopUp,
            focus: true,
            show: true,
            is_movable: false,
            is_resizable: false,
            is_minimizable: false,
            window_background: WindowBackgroundAppearance::Opaque,
            ..Default::default()
        },
        |window, cx| {
            cover(window);
            cx.new(|cx| {
                let overlay = build(window, cx);
                window.focus(&overlay.focus, cx);
                overlay
            })
        },
    )?;
    Ok(handle)
}

/// On a Mac a window with no title bar is still a titled one, which the
/// system keeps below the menu bar and frames. The overlay must cover the
/// menu bar too (it is part of the still), so it is made borderless and set
/// to the screen's whole frame.
#[cfg(target_os = "macos")]
fn cover(window: &Window) {
    use objc2::encode::{Encode, Encoding};
    use objc2::msg_send;
    use objc2::runtime::{AnyObject, Bool};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    #[repr(C)]
    #[derive(Clone, Copy)]
    #[allow(dead_code)]
    struct CGPoint {
        x: f64,
        y: f64,
    }
    unsafe impl Encode for CGPoint {
        const ENCODING: Encoding = Encoding::Struct("CGPoint", &[f64::ENCODING, f64::ENCODING]);
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    #[allow(dead_code)]
    struct CGSize {
        width: f64,
        height: f64,
    }
    unsafe impl Encode for CGSize {
        const ENCODING: Encoding = Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]);
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    #[allow(dead_code)]
    struct CGRect {
        origin: CGPoint,
        size: CGSize,
    }
    unsafe impl Encode for CGRect {
        const ENCODING: Encoding = Encoding::Struct("CGRect", &[CGPoint::ENCODING, CGSize::ENCODING]);
    }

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
        let _: () = msg_send![win, setStyleMask: BORDERLESS];
        let _: () = msg_send![win, setHasShadow: Bool::NO];
        let screen: *mut AnyObject = msg_send![win, screen];
        if !screen.is_null() {
            let frame: CGRect = msg_send![screen, frame];
            let _: () = msg_send![win, setFrame: frame, display: Bool::YES];
        }
        // A style change can leave the window, not GPUI's view, answering
        // the keyboard; hand it back so Escape reaches the overlay.
        let _: Bool = msg_send![win, makeFirstResponder: view];
    }
}

#[cfg(not(target_os = "macos"))]
fn cover(_window: &Window) {}
