// Windows: the still is copied off the screen with GDI (a BitBlt from the
// screen's device context, which every session that can show a window can
// do, with nothing to grant), the windows come from the system's own
// top-level list, which it already hands back front to back, and their
// rectangles from the compositor, which knows where a window really is rather
// than where its invisible resize border is.
//
// Coordinates: the UI framework lays windows out in a monitor's pixels
// divided by that monitor's scale (its effective DPI over 96), so that is
// what a global point here is. Everything the system reports is in physical
// pixels once this process is per-monitor DPI aware, which the app's manifest
// makes it and `aware()` makes sure of for anything else (the snap example).

use super::geom::{self, PixelFormat};
use super::{Access, Frame, Rect, Snapshot, Target};
use anyhow::{Result, anyhow, bail};
use std::ffi::c_void;
use std::sync::Once;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleBitmap, CreateCompatibleDC, DIB_RGB_COLORS,
    DeleteDC, DeleteObject, EnumDisplayMonitors, GetDC, GetDIBits, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, ReleaseDC,
    SRCCOPY, SelectObject,
};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor, MDT_EFFECTIVE_DPI, SetProcessDpiAwarenessContext};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GWL_EXSTYLE, GetClassNameW, GetWindowLongW, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, PWSTR};

/// Windows lets any desktop program read the screen; there is nothing to
/// grant.
pub fn access() -> Access {
    Access::Granted
}

pub fn request_access() -> Access {
    Access::Granted
}

pub fn snapshot_at(point: (f32, f32)) -> Result<Snapshot> {
    aware();
    let displays = displays();
    if displays.is_empty() {
        bail!("no display found");
    }
    let in_points: Vec<Rect> = displays.iter().map(|d| geom::to_points(d.rect, d.scale)).collect();
    let i = geom::pick_display(point, &in_points).ok_or_else(|| anyhow!("no display found"))?;
    let (d, display) = (&displays[i], in_points[i]);

    let rgba = grab(d.rect)?;
    let frame = Frame { width: d.rect.w as u32, height: d.rect.h as u32, scale: d.scale, rgba };

    let targets = windows()
        .into_iter()
        .filter_map(|(id, app, title, px)| {
            let rect = geom::to_display(geom::to_points(px, d.scale), display)?;
            Some(Target { id, app, title, rect })
        })
        .collect();
    Ok(Snapshot { frame, targets })
}

/// Physical pixels from here on, whatever the program was started with.
/// Fails harmlessly when the manifest already set it, which is the app's case.
fn aware() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    });
}

struct Display {
    rect: Rect, // physical pixels, virtual-screen coordinates
    scale: f32,
}

fn displays() -> Vec<Display> {
    unsafe extern "system" fn each(monitor: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
        let out = unsafe { &mut *(data.0 as *mut Vec<Display>) };
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
            let r = info.rcMonitor;
            let (mut dx, mut dy) = (96u32, 96u32);
            let _ = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) };
            out.push(Display {
                rect: Rect { x: r.left as f32, y: r.top as f32, w: (r.right - r.left) as f32, h: (r.bottom - r.top) as f32 },
                scale: if dx > 0 { dx as f32 / 96. } else { 1. },
            });
        }
        true.into()
    }
    let mut out: Vec<Display> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut out as *mut Vec<Display> as isize));
    }
    out
}

/// The pixels of `area` (physical, virtual-screen coordinates) as RGBA8.
fn grab(area: Rect) -> Result<Vec<u8>> {
    let (x, y, w, h) = (area.x as i32, area.y as i32, area.w as i32, area.h as i32);
    if w <= 0 || h <= 0 {
        bail!("the display has no size");
    }
    unsafe {
        let screen = GetDC(None);
        if screen.is_invalid() {
            bail!("could not open the screen");
        }
        let mem = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(mem, bitmap.into());
        // CAPTUREBLT takes layered windows too, which is most of a modern
        // desktop's menus, tooltips and shadows.
        let copied = BitBlt(mem, 0, 0, w, h, Some(screen), x, y, SRCCOPY | CAPTUREBLT);
        SelectObject(mem, old);
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // negative: rows top to bottom
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bgra = vec![0u8; (w * h * 4) as usize];
        let rows = GetDIBits(mem, bitmap, 0, h as u32, Some(bgra.as_mut_ptr() as *mut c_void), &mut info, DIB_RGB_COLORS);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        copied.map_err(|e| anyhow!("reading the screen: {e}"))?;
        if rows != h {
            bail!("reading the screen returned {rows} of {h} rows");
        }
        // A 32-bit DIB is blue, green, red, unused, little-endian: the same
        // layout an X server sends, so the same conversion applies.
        let pf = PixelFormat { bpp: 32, stride: (w * 4) as usize, masks: (0xff0000, 0x00ff00, 0x0000ff), lsb_first: true };
        geom::x_pixels_to_rgba(&bgra, w as usize, h as usize, &pf).ok_or_else(|| anyhow!("the screen's pixels did not convert"))
    }
}

/// The desktop itself and the taskbar are not windows anyone points at.
const SHELL_CLASSES: [&str; 4] = ["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd"];

/// Top-level windows a person can see, front to back: (id, app, title, rect
/// in physical pixels).
fn windows() -> Vec<(u64, String, String, Rect)> {
    unsafe extern "system" fn each(hwnd: HWND, data: LPARAM) -> BOOL {
        let out = unsafe { &mut *(data.0 as *mut Vec<HWND>) };
        out.push(hwnd);
        true.into()
    }
    let mut order: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut order as *mut Vec<HWND> as isize));
    }
    order
        .into_iter()
        .filter(|&h| shown(h))
        .filter_map(|h| {
            let rect = frame(h)?;
            Some((h.0 as usize as u64, app_of(h), text(h, false), rect))
        })
        .collect()
}

/// Visible, not minimised, not a tool window, not hidden by the compositor
/// (a window on another virtual desktop, or a suspended store app, is
/// "visible" but cloaked), and not part of the shell.
fn shown(h: HWND) -> bool {
    unsafe {
        if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() {
            return false;
        }
        if GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0 {
            return false;
        }
        let mut cloaked: u32 = 0;
        let ok = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut c_void, size_of::<u32>() as u32);
        if ok.is_ok() && cloaked != 0 {
            return false;
        }
    }
    let class = text(h, true);
    !SHELL_CLASSES.contains(&class.as_str())
}

/// Where the window is drawn, without the invisible border it resizes by.
fn frame(h: HWND) -> Option<Rect> {
    let mut r = RECT::default();
    unsafe {
        DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut RECT as *mut c_void, size_of::<RECT>() as u32).ok()?;
    }
    let (w, h) = ((r.right - r.left) as f32, (r.bottom - r.top) as f32);
    (w > 0. && h > 0.).then_some(Rect { x: r.left as f32, y: r.top as f32, w, h })
}

/// The window's title, or with `class` its class name.
fn text(h: HWND, class: bool) -> String {
    let mut buf = [0u16; 512];
    let n = unsafe { if class { GetClassNameW(h, &mut buf) } else { GetWindowTextW(h, &mut buf) } };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

/// The owning program's name without its extension ("Code", "firefox").
fn app_of(h: HWND) -> String {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    if pid == 0 {
        return String::new();
    }
    let Ok(process) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else { return String::new() };
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    let got = unsafe { QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len) };
    let _ = unsafe { CloseHandle(process) };
    if got.is_err() {
        return String::new();
    }
    let path = String::from_utf16_lossy(&buf[..len as usize]);
    let name = path.rsplit(['\\', '/']).next().unwrap_or("");
    name.strip_suffix(".exe").or_else(|| name.strip_suffix(".EXE")).unwrap_or(name).to_string()
}
