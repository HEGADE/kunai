// The quick panel's window on a Mac: no frame, the system's blur cut to the
// panel's rounded corners, and the system's shadow.
//
// GPUI opens a window with no title bar as a *titled* one with its content
// drawn under the bar, so the system still gives it a frame: a rounded rim
// and a large drop shadow around the whole window. Nothing in GPUI's options
// turns that off, so the window is made borderless here.
//
// The glass. GPUI's `WindowBackgroundAppearance::Blurred` puts a visual
// effect view (the system's blur of whatever is behind the window, with the
// system's tint taken back out, so only the blur is left) under its own
// view, filling the window. It is the whole window's rectangle, square
// cornered, and the window used to be the panel plus a margin for a shadow
// GPUI drew itself, which is how a ghost box once hung around the panel. So:
//
//   1. The window is the panel exactly (ui/quick/mod.rs, PAD is 0 here).
//      Nothing is left around the card for a blur, a fill or a frame to show
//      in.
//   2. The blur is cut to the card's corners. Its view gets a mask image, a
//      stretchable rounded rectangle, which is the way AppKit documents for
//      shaping a visual effect view; its layer's corners are rounded to the
//      same radius as a second hold, so either one alone still leaves no
//      square corner showing.
//   3. The shadow is the system's, which it works out from the window's
//      shape: the masked blur and the rounded card GPUI draws over it. A
//      shadow drawn by GPUI would need a margin around the card to fall in,
//      and would darken the glass from underneath, since a drawn shadow is
//      not cut out where the card covers it.
//
// The other route, a visual effect view of our own, was not taken: it would
// mean choosing a material and stripping its tint ourselves, which GPUI's
// view already does and keeps up with (its material was changed once
// already, when an old one stopped blurring on a new macOS).
//
// If the blur view cannot be found (a GPUI that builds it differently), the
// panel is told so and draws its card near-opaque instead; the window is
// still exactly the card, so nothing square shows either way.
//
// It is an ordinary (activating) floating panel now, so no other style bit
// is kept: the non-activating bit it once carried is what kept the keyboard
// and drags from reaching it on a Mac.

use gpui::Window;

/// Strips the frame and sets up the glass. Whether the panel sits on the
/// system's blur, so its card may be thin.
#[cfg(target_os = "macos")]
pub fn strip(window: &Window) -> bool {
    use objc2::msg_send;
    use objc2::runtime::{AnyObject, Bool};

    let Some(view) = ns_view(window) else { return false };
    // NSWindowStyleMaskBorderless.
    const BORDERLESS: usize = 0;
    unsafe {
        let win: *mut AnyObject = msg_send![view, window];
        if win.is_null() {
            return false;
        }
        let was_key: Bool = msg_send![win, isKeyWindow];
        let _: () = msg_send![win, setStyleMask: BORDERLESS];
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
        let content: *mut AnyObject = msg_send![win, contentView];
        let glass = !content.is_null() && blur::round_blur(content, f64::from(super::RADIUS));
        let _: () = msg_send![win, setHasShadow: Bool::YES];
        let _: () = msg_send![win, invalidateShadow];
        glass
    }
}

#[cfg(not(target_os = "macos"))]
pub fn strip(_window: &Window) -> bool {
    false
}

/// Asks the system to work the shadow out again from what the window now
/// shows, once the panel has painted.
#[cfg(target_os = "macos")]
pub fn reshadow(window: &Window) {
    use objc2::msg_send;
    use objc2::runtime::AnyObject;

    let Some(view) = ns_view(window) else { return };
    unsafe {
        let win: *mut AnyObject = msg_send![view, window];
        if !win.is_null() {
            let _: () = msg_send![win, invalidateShadow];
        }
    }
}

#[cfg(not(target_os = "macos"))]
pub fn reshadow(_window: &Window) {}

/// Sizes the panel's window to `w` x `h`, keeping its top edge where it
/// is. GPUI's own resize keeps the BOTTOM edge on a Mac (AppKit measures a
/// window from its bottom-left corner), which would make the search field
/// jump up and down as the list grows and shrinks, so the Mac sets the frame
/// itself. It is done from a task, outside GPUI's update, for the same reason
/// GPUI's resize is: AppKit answers a frame change by calling back into the
/// window, which must not find the app already borrowed.
#[cfg(target_os = "macos")]
pub fn resize<T: 'static>(window: &Window, w: f32, h: f32, cx: &mut gpui::Context<T>) {
    let Some(view) = ns_view(window) else { return };
    let view = view as usize;
    cx.spawn(async move |this, _| {
        // The panel has gone, and its window with it.
        if this.upgrade().is_none() {
            return;
        }
        unsafe { frame::keep_top(view as *mut objc2::runtime::AnyObject, f64::from(w), f64::from(h)) };
    })
    .detach();
}

#[cfg(target_os = "macos")]
mod frame {
    use super::geom::{CGPoint, CGRect, CGSize};
    use objc2::msg_send;
    use objc2::runtime::{AnyObject, Bool};

    /// Gives the window holding `view` the size `w` x `h`, its top edge
    /// where it was.
    pub(super) unsafe fn keep_top(view: *mut AnyObject, w: f64, h: f64) {
        unsafe {
            let win: *mut AnyObject = msg_send![view, window];
            if win.is_null() {
                return;
            }
            let frame: CGRect = msg_send![win, frame];
            if (frame.size.width - w).abs() < 0.5 && (frame.size.height - h).abs() < 0.5 {
                return;
            }
            let top = frame.origin.y + frame.size.height;
            let to = CGRect { origin: CGPoint { x: frame.origin.x, y: top - h }, size: CGSize { width: w, height: h } };
            let _: () = msg_send![win, setFrame: to, display: Bool::YES];
            let _: () = msg_send![win, invalidateShadow];
        }
    }
}

/// Sizes the panel's window to `w` x `h`. Off a Mac, GPUI's resize keeps
/// the top-left corner, which is the edge that should hold still.
#[cfg(not(target_os = "macos"))]
pub fn resize<T: 'static>(window: &Window, w: f32, h: f32, cx: &mut gpui::Context<T>) {
    cx.defer_in(window, move |_, window, _| window.resize(gpui::size(gpui::px(w), gpui::px(h))));
}

#[cfg(target_os = "macos")]
fn ns_view(window: &Window) -> Option<*mut objc2::runtime::AnyObject> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = HasWindowHandle::window_handle(window).ok()?;
    let RawWindowHandle::AppKit(h) = handle.as_raw() else { return None };
    Some(h.ns_view.as_ptr() as *mut objc2::runtime::AnyObject)
}

#[cfg(target_os = "macos")]
mod geom {
    use objc2::encode::{Encode, Encoding};

    // The geometry AppKit takes by value, laid out as it expects. AppKit
    // fills in what is passed back, so not every field is read here.
    #[repr(C)]
    #[derive(Clone, Copy)]
    #[allow(dead_code)]
    pub(super) struct CGPoint {
        pub(super) x: f64,
        pub(super) y: f64,
    }
    unsafe impl Encode for CGPoint {
        const ENCODING: Encoding = Encoding::Struct("CGPoint", &[f64::ENCODING, f64::ENCODING]);
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    #[allow(dead_code)]
    pub(super) struct CGSize {
        pub(super) width: f64,
        pub(super) height: f64,
    }
    unsafe impl Encode for CGSize {
        const ENCODING: Encoding = Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]);
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    #[allow(dead_code)]
    pub(super) struct CGRect {
        pub(super) origin: CGPoint,
        pub(super) size: CGSize,
    }
    unsafe impl Encode for CGRect {
        const ENCODING: Encoding = Encoding::Struct("CGRect", &[CGPoint::ENCODING, CGSize::ENCODING]);
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    #[allow(dead_code)]
    pub(super) struct NSEdgeInsets {
        pub(super) top: f64,
        pub(super) left: f64,
        pub(super) bottom: f64,
        pub(super) right: f64,
    }
    unsafe impl Encode for NSEdgeInsets {
        const ENCODING: Encoding =
            Encoding::Struct("NSEdgeInsets", &[f64::ENCODING, f64::ENCODING, f64::ENCODING, f64::ENCODING]);
    }

}

#[cfg(target_os = "macos")]
mod blur {
    use super::geom::{CGRect, CGSize, NSEdgeInsets};
    use objc2::runtime::{AnyObject, Bool};
    use objc2::{class, msg_send};


    /// NSImageResizingModeStretch.
    const STRETCH: isize = 1;

    /// Finds the blur GPUI put under its view and cuts it to `radius`.
    /// Whether there was one.
    pub(super) unsafe fn round_blur(content: *mut AnyObject, radius: f64) -> bool {
        unsafe {
            let subviews: *mut AnyObject = msg_send![content, subviews];
            if subviews.is_null() {
                return false;
            }
            let n: usize = msg_send![subviews, count];
            for i in 0..n {
                let view: *mut AnyObject = msg_send![subviews, objectAtIndex: i];
                let blur: Bool = msg_send![view, isKindOfClass: class!(NSVisualEffectView)];
                if !blur.as_bool() {
                    continue;
                }
                let mask = rounded_mask(radius);
                if mask.is_null() {
                    // A blur that cannot be shaped is a square box behind
                    // the card: better none, and a near-opaque card.
                    let _: () = msg_send![view, removeFromSuperview];
                    return false;
                }
                let _: () = msg_send![view, setMaskImage: mask];
                // The blur is drawn in the light appearance whatever the
                // system's: under a dark one the backdrop comes up dimmed,
                // and the panel's warm tint over a dimmed blur is the muddy
                // grey the panel used to be.
                let aqua: *mut AnyObject =
                    msg_send![class!(NSString), stringWithUTF8String: c"NSAppearanceNameAqua".as_ptr()];
                if !aqua.is_null() {
                    let light: *mut AnyObject = msg_send![class!(NSAppearance), appearanceNamed: aqua];
                    if !light.is_null() {
                        let _: () = msg_send![view, setAppearance: light];
                    }
                }
                let _: () = msg_send![view, setWantsLayer: Bool::YES];
                let layer: *mut AnyObject = msg_send![view, layer];
                if !layer.is_null() {
                    let _: () = msg_send![layer, setCornerRadius: radius];
                    let _: () = msg_send![layer, setMasksToBounds: Bool::YES];
                }
                return true;
            }
            false
        }
    }

    /// A rounded rectangle that stretches to any size while keeping its
    /// corners: drawn once at the smallest size that holds them, with the
    /// corners marked as caps not to be stretched.
    unsafe fn rounded_mask(radius: f64) -> *mut AnyObject {
        let side = 2. * radius + 1.;
        let draw = block2::RcBlock::new(move |rect: CGRect| -> Bool {
            unsafe {
                let path: *mut AnyObject =
                    msg_send![class!(NSBezierPath), bezierPathWithRoundedRect: rect, xRadius: radius, yRadius: radius];
                let black: *mut AnyObject = msg_send![class!(NSColor), blackColor];
                let _: () = msg_send![black, set];
                let _: () = msg_send![path, fill];
            }
            Bool::YES
        });
        unsafe {
            let image: *mut AnyObject = msg_send![
                class!(NSImage),
                imageWithSize: CGSize { width: side, height: side },
                flipped: Bool::NO,
                drawingHandler: &*draw
            ];
            if image.is_null() {
                return image;
            }
            let _: () = msg_send![image, setCapInsets: NSEdgeInsets { top: radius, left: radius, bottom: radius, right: radius }];
            let _: () = msg_send![image, setResizingMode: STRETCH];
            image
        }
    }
}
