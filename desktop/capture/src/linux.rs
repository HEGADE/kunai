// X11: the monitor under the pointer read straight off the root window, and
// the windows on it from the window manager's stacking list. Spoken over the
// wire protocol, so there is no C library to install or link.
//
// Wayland has no equivalent a client may use without the desktop's portal
// asking the person first, so it is not attempted: under XWayland the still
// would show only X windows, and with no DISPLAY at all this says so.

use super::geom::{self, PixelFormat};
use super::{Access, Frame, Rect, Snapshot, Target};
use anyhow::{Context, Result, anyhow, bail};
use x11rb::connection::Connection;
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::xproto::{
    AtomEnum, ConnectionExt as _, ImageFormat, ImageOrder, MapState, Screen, Window, WindowClass,
};
use x11rb::rust_connection::RustConnection;

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        _NET_CLIENT_LIST_STACKING,
        _NET_WM_NAME,
        _NET_WM_WINDOW_TYPE,
        _NET_WM_WINDOW_TYPE_DOCK,
        _NET_WM_WINDOW_TYPE_DESKTOP,
        _NET_WM_STATE,
        _NET_WM_STATE_HIDDEN,
        _NET_FRAME_EXTENTS,
        UTF8_STRING,
    }
}

/// X11 lets any client read the screen; there is nothing to grant.
pub fn access() -> Access {
    Access::Granted
}

pub fn request_access() -> Access {
    Access::Granted
}

pub fn snapshot_at(point: (f32, f32)) -> Result<Snapshot> {
    if std::env::var_os("DISPLAY").is_none() {
        bail!("screen capture needs an X11 display; this session has none (Wayland is not supported yet)");
    }
    let (conn, screen_num) = x11rb::connect(None).context("connecting to the X server")?;
    let screen = &conn.setup().roots[screen_num];
    let atoms = Atoms::new(&conn)?.reply()?;

    let monitors = monitors(&conn, screen);
    let scale = scale(&conn, screen, &monitors);
    let in_points: Vec<Rect> = monitors.iter().map(|m| geom::to_points(m.rect, scale)).collect();
    let i = geom::pick_display(point, &in_points).ok_or_else(|| anyhow!("no display found"))?;
    let (mon, display) = (monitors[i].rect, in_points[i]);

    let rgba = grab(&conn, screen, mon)?;
    let frame = Frame { width: mon.w as u32, height: mon.h as u32, scale, rgba };

    let targets = windows(&conn, screen.root, &atoms)
        .into_iter()
        .filter_map(|(id, app, title, px)| {
            let rect = geom::to_display(geom::to_points(px, scale), display)?;
            Some(Target { id: id as u64, app, title, rect })
        })
        .collect();
    Ok(Snapshot { frame, targets })
}

struct Monitor {
    rect: Rect, // root-window pixels
    mm: (u32, u32),
    primary: bool,
}

/// Monitors from RandR, or the whole root window when it has none to offer.
fn monitors(conn: &RustConnection, screen: &Screen) -> Vec<Monitor> {
    let found = conn
        .randr_get_monitors(screen.root, true)
        .ok()
        .and_then(|c| c.reply().ok())
        .map(|r| r.monitors)
        .unwrap_or_default();
    let list: Vec<Monitor> = found
        .into_iter()
        .filter(|m| m.width > 0 && m.height > 0)
        .map(|m| Monitor {
            rect: Rect { x: m.x as f32, y: m.y as f32, w: m.width as f32, h: m.height as f32 },
            mm: (m.width_in_millimeters, m.height_in_millimeters),
            primary: m.primary,
        })
        .collect();
    if !list.is_empty() {
        return list;
    }
    vec![Monitor {
        rect: Rect { x: 0., y: 0., w: screen.width_in_pixels as f32, h: screen.height_in_pixels as f32 },
        mm: (screen.width_in_millimeters as u32, screen.height_in_millimeters as u32),
        primary: true,
    }]
}

/// The scale the UI framework lays its windows out at on X11, decided the
/// same way (its override variable, then `Xft.dpi`, then the primary
/// monitor's physical size), so the overlay's points and these agree.
fn scale(conn: &RustConnection, screen: &Screen, monitors: &[Monitor]) -> f32 {
    if let Some(s) = std::env::var("GPUI_X11_SCALE_FACTOR").ok().and_then(|v| v.parse::<f32>().ok())
        && s.is_finite()
        && s > 0.
    {
        return s;
    }
    let resources = conn
        .get_property(false, screen.root, AtomEnum::RESOURCE_MANAGER, AtomEnum::STRING, 0, 1 << 16)
        .ok()
        .and_then(|c| c.reply().ok())
        .map(|r| String::from_utf8_lossy(&r.value).into_owned());
    if let Some(s) = resources.as_deref().and_then(geom::xft_scale) {
        return s;
    }
    let primary = monitors.iter().find(|m| m.primary).or(monitors.first());
    primary
        .and_then(|m| geom::physical_scale((m.rect.w as u32, m.rect.h as u32), m.mm))
        .unwrap_or(1.)
}

/// The pixels of `area` (root-window pixels) as RGBA8, read in bands so no
/// single reply has to carry a whole 5K screen.
fn grab(conn: &RustConnection, screen: &Screen, area: Rect) -> Result<Vec<u8>> {
    let setup = conn.setup();
    let visual = screen
        .allowed_depths
        .iter()
        .flat_map(|d| &d.visuals)
        .find(|v| v.visual_id == screen.root_visual)
        .ok_or_else(|| anyhow!("the root window's visual is not listed"))?;
    let format = setup
        .pixmap_formats
        .iter()
        .find(|f| f.depth == screen.root_depth)
        .ok_or_else(|| anyhow!("no pixel format for depth {}", screen.root_depth))?;
    let (w, h) = (area.w as usize, area.h as usize);
    let pad = format.scanline_pad as usize;
    let stride = (w * format.bits_per_pixel as usize).div_ceil(pad) * pad / 8;
    let pf = PixelFormat {
        bpp: format.bits_per_pixel,
        stride,
        masks: (visual.red_mask, visual.green_mask, visual.blue_mask),
        lsb_first: setup.image_byte_order == ImageOrder::LSB_FIRST,
    };
    let band = (8 << 20) / stride.max(1); // about 8 MB per request
    let mut out = Vec::with_capacity(w * h * 4);
    let mut y = 0;
    while y < h {
        let rows = band.clamp(1, h - y);
        let reply = conn
            .get_image(
                ImageFormat::Z_PIXMAP,
                screen.root,
                area.x as i16,
                (area.y as usize + y) as i16,
                w as u16,
                rows as u16,
                !0,
            )?
            .reply()
            .context("reading the screen")?;
        let rgba = geom::x_pixels_to_rgba(&reply.data, w, rows, &pf)
            .ok_or_else(|| anyhow!("unsupported pixel layout ({} bits per pixel)", pf.bpp))?;
        out.extend_from_slice(&rgba);
        y += rows;
    }
    Ok(out)
}

/// On-screen top-level windows, front to back: (id, app, title, rect in
/// root-window pixels including the frame the window manager draws).
fn windows(conn: &RustConnection, root: Window, atoms: &Atoms) -> Vec<(Window, String, String, Rect)> {
    // The window manager's stacking list is bottom to top and names client
    // windows. With no window manager (a bare X server) the root's children
    // are the top-levels, also bottom to top.
    let stacking = conn
        .get_property(false, root, atoms._NET_CLIENT_LIST_STACKING, AtomEnum::WINDOW, 0, 4096)
        .ok()
        .and_then(|c| c.reply().ok())
        .and_then(|r| r.value32().map(|v| v.collect::<Vec<_>>()))
        .filter(|v| !v.is_empty());
    let managed = stacking.is_some();
    let order = match stacking {
        Some(v) => v,
        None => conn.query_tree(root).ok().and_then(|c| c.reply().ok()).map(|r| r.children).unwrap_or_default(),
    };

    let mut out = Vec::new();
    for &win in order.iter().rev() {
        let Some(attrs) = conn.get_window_attributes(win).ok().and_then(|c| c.reply().ok()) else { continue };
        if attrs.map_state != MapState::VIEWABLE || attrs.class == WindowClass::INPUT_ONLY {
            continue;
        }
        if !managed && attrs.override_redirect {
            continue; // menus and tooltips, when nothing manages windows
        }
        let types = cardinals(conn, win, atoms._NET_WM_WINDOW_TYPE, AtomEnum::ATOM.into());
        if types.iter().any(|&t| t == atoms._NET_WM_WINDOW_TYPE_DOCK || t == atoms._NET_WM_WINDOW_TYPE_DESKTOP) {
            continue;
        }
        if cardinals(conn, win, atoms._NET_WM_STATE, AtomEnum::ATOM.into()).contains(&atoms._NET_WM_STATE_HIDDEN) {
            continue;
        }
        let Some(rect) = frame_rect(conn, root, win, atoms) else { continue };
        if rect.w <= 0. || rect.h <= 0. {
            continue;
        }
        out.push((win, app_of(conn, win), title_of(conn, win, atoms), rect));
    }
    out
}

fn frame_rect(conn: &RustConnection, root: Window, win: Window, atoms: &Atoms) -> Option<Rect> {
    let geo = conn.get_geometry(win).ok()?.reply().ok()?;
    let at = conn.translate_coordinates(win, root, 0, 0).ok()?.reply().ok()?;
    let (mut x, mut y) = (at.dst_x as f32, at.dst_y as f32);
    let (mut w, mut h) = (geo.width as f32, geo.height as f32);
    // Title bar and borders, when the window manager says how big they are.
    let ext = cardinals(conn, win, atoms._NET_FRAME_EXTENTS, AtomEnum::CARDINAL.into());
    if let [l, r, t, b] = ext[..] {
        x -= l as f32;
        y -= t as f32;
        w += (l + r) as f32;
        h += (t + b) as f32;
    }
    Some(Rect { x, y, w, h })
}

fn cardinals(conn: &RustConnection, win: Window, prop: u32, kind: u32) -> Vec<u32> {
    conn.get_property(false, win, prop, kind, 0, 64)
        .ok()
        .and_then(|c| c.reply().ok())
        .and_then(|r| r.value32().map(|v| v.collect()))
        .unwrap_or_default()
}

fn text(conn: &RustConnection, win: Window, prop: u32, kind: u32) -> Option<Vec<u8>> {
    let r = conn.get_property(false, win, prop, kind, 0, 1024).ok()?.reply().ok()?;
    (!r.value.is_empty()).then_some(r.value)
}

/// The class half of WM_CLASS ("XTerm"), or the instance when that is all.
fn app_of(conn: &RustConnection, win: Window) -> String {
    let Some(raw) = text(conn, win, AtomEnum::WM_CLASS.into(), AtomEnum::STRING.into()) else {
        return String::new();
    };
    let parts: Vec<&[u8]> = raw.split(|&b| b == 0).filter(|p| !p.is_empty()).collect();
    parts.get(1).or(parts.first()).map(|p| String::from_utf8_lossy(p).into_owned()).unwrap_or_default()
}

fn title_of(conn: &RustConnection, win: Window, atoms: &Atoms) -> String {
    text(conn, win, atoms._NET_WM_NAME, atoms.UTF8_STRING)
        .or_else(|| text(conn, win, AtomEnum::WM_NAME.into(), AtomEnum::ANY.into()))
        .map(|v| String::from_utf8_lossy(&v).into_owned())
        .unwrap_or_default()
}
