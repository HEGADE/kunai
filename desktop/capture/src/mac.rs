// macOS: the still comes from ScreenCaptureKit's one-shot screenshot (macOS
// 14 and later; the older display-image call is kept only for macOS 12 and
// 13, where the new one does not exist), and the windows and display
// geometry from Core Graphics, whose window list is not deprecated and is
// already front to back.
//
// Both report in the same global space: points, (0, 0) at the main display's
// top-left, y growing downward. So a window rect becomes display-relative by
// subtracting the display's origin, and nothing has to be flipped.

use super::geom;
use super::{Access, Frame, Rect, Snapshot, Target};
use anyhow::{Context, Result, anyhow, bail};
use block2::RcBlock;
use objc2::AnyThread;
use objc2::rc::Retained;
use objc2::runtime::AnyClass;
use objc2_core_foundation::{CFArray, CFDictionary, CFNumber, CFRetained, CFString, CFType, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGColorSpace, CGContext, CGDirectDisplayID, CGDisplayBounds, CGDisplayCopyDisplayMode,
    CGDisplayMode, CGError, CGGetActiveDisplayList, CGImage, CGImageAlphaInfo, CGImageByteOrderInfo,
    CGPreflightScreenCaptureAccess, CGRectMakeWithDictionaryRepresentation,
    CGRequestScreenCaptureAccess, CGWindowListCopyWindowInfo, CGWindowListOption, kCGColorSpaceSRGB,
    kCGNullWindowID, kCGWindowAlpha, kCGWindowBounds, kCGWindowLayer, kCGWindowName, kCGWindowNumber,
    kCGWindowOwnerName,
};
use objc2_foundation::{NSArray, NSError};
use objc2_screen_capture_kit::{
    SCContentFilter, SCScreenshotManager, SCShareableContent, SCStreamConfiguration, SCWindow,
};
use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

/// The system offers no way to tell "never asked" from "refused" without
/// asking, so until this process has asked, a missing grant is Undetermined
/// (asking may show the prompt); once it has asked and been refused, Denied.
static ASKED: AtomicBool = AtomicBool::new(false);

pub fn access() -> Access {
    if CGPreflightScreenCaptureAccess() {
        Access::Granted
    } else if ASKED.load(Ordering::Relaxed) {
        Access::Denied
    } else {
        Access::Undetermined
    }
}

pub fn request_access() -> Access {
    if CGPreflightScreenCaptureAccess() {
        return Access::Granted;
    }
    let granted = CGRequestScreenCaptureAccess();
    ASKED.store(true, Ordering::Relaxed);
    if granted { Access::Granted } else { Access::Denied }
}

pub fn snapshot_at(point: (f32, f32)) -> Result<Snapshot> {
    let displays = displays()?;
    let rects: Vec<Rect> = displays.iter().map(|d| d.rect).collect();
    let i = geom::pick_display(point, &rects).ok_or_else(|| anyhow!("no display found"))?;
    let d = &displays[i];

    let image = capture(d)?;
    let (width, height, rgba) = rgba_of(&image)?;
    // The scale the picture actually came back at, which is the display's
    // own unless the system handed back another size.
    let scale = geom::scale_of(width as f64, d.rect.w as f64);
    let frame = Frame { width, height, scale, rgba };
    Ok(Snapshot { frame, targets: windows(d.rect) })
}

struct Display {
    id: CGDirectDisplayID,
    rect: Rect, // global points
    scale: f32,
}

fn displays() -> Result<Vec<Display>> {
    let mut ids = [0 as CGDirectDisplayID; 32];
    let mut count = 0u32;
    let err = unsafe { CGGetActiveDisplayList(ids.len() as u32, ids.as_mut_ptr(), &mut count) };
    if err != CGError::Success {
        bail!("listing displays failed ({err:?})");
    }
    let list = ids[..count as usize]
        .iter()
        .map(|&id| {
            let b = CGDisplayBounds(id);
            let mode = CGDisplayCopyDisplayMode(id);
            let px = CGDisplayMode::pixel_width(mode.as_deref());
            Display { id, rect: rect_of(b), scale: geom::scale_of(px as f64, b.size.width) }
        })
        .collect();
    Ok(list)
}

fn rect_of(r: CGRect) -> Rect {
    Rect { x: r.origin.x as f32, y: r.origin.y as f32, w: r.size.width as f32, h: r.size.height as f32 }
}

/// Everything here is reference counted by the system and safe to hand
/// between threads; the completion handlers run on a queue of their own.
struct Sent<T>(T);
unsafe impl<T> Send for Sent<T> {}

const WAIT: Duration = Duration::from_secs(5);

fn capture(d: &Display) -> Result<CFRetained<CGImage>> {
    if AnyClass::get(c"SCScreenshotManager").is_none() {
        return legacy_capture(d.id);
    }
    let content = shareable_content()?;
    let displays = unsafe { content.displays() };
    let display = displays
        .iter()
        .find(|s| unsafe { s.displayID() } == d.id)
        .ok_or_else(|| anyhow!("the display under the pointer is not one the system will capture"))?;

    let filter = unsafe {
        SCContentFilter::initWithDisplay_excludingWindows(SCContentFilter::alloc(), &display, &NSArray::<SCWindow>::new())
    };
    let config = unsafe { SCStreamConfiguration::new() };
    unsafe {
        config.setWidth((d.rect.w * d.scale).round() as usize);
        config.setHeight((d.rect.h * d.scale).round() as usize);
        config.setShowsCursor(false);
    }

    let (tx, rx) = mpsc::channel::<Sent<Result<CFRetained<CGImage>, String>>>();
    let done = RcBlock::new(move |image: *mut CGImage, error: *mut NSError| {
        let got = match NonNull::new(image) {
            Some(img) => Ok(unsafe { CFRetained::retain(img) }),
            None => Err(describe(error)),
        };
        let _ = tx.send(Sent(got));
    });
    unsafe { SCScreenshotManager::captureImageWithFilter_configuration_completionHandler(&filter, &config, Some(&done)) };
    let Sent(got) = rx.recv_timeout(WAIT).context("the screen capture did not answer")?;
    got.map_err(|e| anyhow!("capturing the screen: {e}"))
}

fn shareable_content() -> Result<Retained<SCShareableContent>> {
    let (tx, rx) = mpsc::channel::<Sent<Result<Retained<SCShareableContent>, String>>>();
    let done = RcBlock::new(move |content: *mut SCShareableContent, error: *mut NSError| {
        let got = unsafe { Retained::retain(content) }.ok_or_else(|| describe(error));
        let _ = tx.send(Sent(got));
    });
    unsafe { SCShareableContent::getShareableContentWithCompletionHandler(&done) };
    let Sent(got) = rx.recv_timeout(WAIT).context("the system did not list what can be captured")?;
    // Refused when Screen Recording has not been granted.
    got.map_err(|e| anyhow!("screen recording is not allowed for this app ({e})"))
}

fn describe(error: *mut NSError) -> String {
    match unsafe { error.as_ref() } {
        Some(e) => e.localizedDescription().to_string(),
        None => "no reason given".into(),
    }
}

/// macOS 12 and 13 only: the one-call display image, deprecated since and
/// never reached where the screenshot API exists.
#[allow(deprecated)]
fn legacy_capture(id: CGDirectDisplayID) -> Result<CFRetained<CGImage>> {
    objc2_core_graphics::CGDisplayCreateImage(id).ok_or_else(|| anyhow!("capturing the screen failed"))
}

unsafe extern "C-unwind" {
    // Not in the bindings at this version; the C signature is stable.
    fn CGBitmapContextCreate(
        data: *mut c_void,
        width: usize,
        height: usize,
        bits_per_component: usize,
        bytes_per_row: usize,
        space: Option<&CGColorSpace>,
        bitmap_info: u32,
    ) -> Option<NonNull<CGContext>>;
}

/// The image as sRGB RGBA8, whatever layout it arrived in (the screenshot
/// API hands back BGRA): drawn into a bitmap of our own, which also converts
/// from the display's colour space to the one a PNG is read as.
fn rgba_of(image: &CGImage) -> Result<(u32, u32, Vec<u8>)> {
    let (w, h) = (CGImage::width(Some(image)), CGImage::height(Some(image)));
    anyhow::ensure!(w > 0 && h > 0, "the capture came back empty");
    let mut buf = vec![0u8; w * h * 4];
    let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }))
        .ok_or_else(|| anyhow!("no sRGB colour space"))?;
    let info = CGImageAlphaInfo::PremultipliedLast.0 | CGImageByteOrderInfo::Order32Big.0;
    let ctx = unsafe { CGBitmapContextCreate(buf.as_mut_ptr().cast(), w, h, 8, w * 4, Some(&space), info) }
        .ok_or_else(|| anyhow!("could not make a bitmap for the capture"))?;
    let ctx = unsafe { CFRetained::from_raw(ctx) };
    let all = CGRect { origin: CGPoint { x: 0., y: 0. }, size: CGSize { width: w as f64, height: h as f64 } };
    CGContext::draw_image(Some(&ctx), all, Some(image));
    drop(ctx);
    // A screen is opaque; make sure nothing reads as see-through.
    buf.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p[3] = 255);
    Ok((w as u32, h as u32, buf))
}

/// Ordinary application windows on `display`, front to back, in its points.
/// Leaves out what is not a window you would point at: the menu bar, the
/// Dock, the desktop and anything else off the normal layer, and windows
/// that are invisible, empty, or on another display.
fn windows(display: Rect) -> Vec<Target> {
    let opts = CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements;
    let Some(list) = CGWindowListCopyWindowInfo(opts, kCGNullWindowID) else { return Vec::new() };
    let list: &CFArray = &list;
    let mut out = Vec::new();
    for i in 0..list.count() {
        let ptr = unsafe { list.value_at_index(i) } as *const CFDictionary;
        let Some(dict) = (unsafe { ptr.as_ref() }) else { continue };
        let num = |key: &CFString| value(dict, key).and_then(|v| v.downcast_ref::<CFNumber>()).and_then(|n| n.as_f64());
        let text = |key: &CFString| {
            value(dict, key).and_then(|v| v.downcast_ref::<CFString>()).map(|s| s.to_string()).unwrap_or_default()
        };
        if num(unsafe { kCGWindowLayer }) != Some(0.) {
            continue;
        }
        if num(unsafe { kCGWindowAlpha }).is_some_and(|a| a <= 0.) {
            continue;
        }
        let Some(bounds) = value(dict, unsafe { kCGWindowBounds }).and_then(|v| v.downcast_ref::<CFDictionary>())
        else {
            continue;
        };
        let mut r = CGRect::default();
        if !unsafe { CGRectMakeWithDictionaryRepresentation(Some(bounds), &mut r) } {
            continue;
        }
        let Some(rect) = geom::to_display(rect_of(r), display) else { continue };
        let Some(id) = num(unsafe { kCGWindowNumber }) else { continue };
        out.push(Target {
            id: id as u64,
            app: text(unsafe { kCGWindowOwnerName }),
            // Only readable with Screen Recording granted; empty otherwise.
            title: text(unsafe { kCGWindowName }),
            rect,
        });
    }
    out
}

fn value<'a>(dict: &'a CFDictionary, key: &CFString) -> Option<&'a CFType> {
    let key: *const CFString = key;
    let v = unsafe { dict.value(key.cast()) } as *const CFType;
    unsafe { v.as_ref() }
}
