// The arithmetic every backend shares, kept apart from the platform calls so
// it can be tested with made-up numbers: which display a point is on, where a
// window lands in that display's own points, and how many pixels a point is.

use super::Rect;

/// The display a global point is on. A point that sits on no display (the
/// pointer parked on the last pixel's far edge, or a gap between two screens
/// of different heights) goes to the nearest one, so there is always an
/// answer while there is any display at all.
pub(crate) fn pick_display(point: (f32, f32), displays: &[Rect]) -> Option<usize> {
    if let Some(i) = displays.iter().position(|d| d.contains(point.0, point.1)) {
        return Some(i);
    }
    let dist = |d: &Rect| {
        let dx = (d.x - point.0).max(point.0 - (d.x + d.w)).max(0.);
        let dy = (d.y - point.1).max(point.1 - (d.y + d.h)).max(0.);
        dx * dx + dy * dy
    };
    (0..displays.len()).min_by(|&a, &b| dist(&displays[a]).total_cmp(&dist(&displays[b])))
}

/// A window's rectangle in global points, as the part of it on `display`,
/// relative to that display's top-left. `None` when none of it is there.
pub(crate) fn to_display(window: Rect, display: Rect) -> Option<Rect> {
    let x0 = window.x.max(display.x);
    let y0 = window.y.max(display.y);
    let x1 = (window.x + window.w).min(display.x + display.w);
    let y1 = (window.y + window.h).min(display.y + display.h);
    (x1 > x0 && y1 > y0).then_some(Rect { x: x0 - display.x, y: y0 - display.y, w: x1 - x0, h: y1 - y0 })
}

/// Pixels per point from a display's width both ways (2.0 on Retina). Falls
/// back to 1 when either number is missing rather than dividing by nothing.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn scale_of(pixel_width: f64, point_width: f64) -> f32 {
    if pixel_width > 0. && point_width > 0. {
        let s = pixel_width / point_width;
        // Snap the float noise off (2.0000000001), keep a real fraction.
        ((s * 1000.).round() / 1000.) as f32
    } else {
        1.
    }
}

/// A rectangle in device pixels, as points.
#[cfg_attr(not(any(target_os = "linux", target_os = "windows")), allow(dead_code))]
pub(crate) fn to_points(r: Rect, scale: f32) -> Rect {
    Rect { x: r.x / scale, y: r.y / scale, w: r.w / scale, h: r.h / scale }
}

/// `Xft.dpi` out of the X resource database string, as a scale (96 dpi = 1).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn xft_scale(resources: &str) -> Option<f32> {
    resources.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        if key.trim() != "Xft.dpi" {
            return None;
        }
        let dpi: f32 = value.trim().parse().ok()?;
        (dpi.is_finite() && dpi > 0.).then_some(dpi / 96.)
    })
}

/// Scale from a monitor's physical size, quantised to twelfths and never
/// below 1, the way the UI framework decides it on X11 when nothing else
/// says, so a crop and the overlay agree on what a point is.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn physical_scale(px: (u32, u32), mm: (u32, u32)) -> Option<f32> {
    if mm.0 == 0 || mm.1 == 0 || px.0 == 0 || px.1 == 0 {
        return None;
    }
    let ppmm = ((px.0 as f64 * px.1 as f64) / (mm.0 as f64 * mm.1 as f64)).sqrt();
    let s = ((ppmm * (12. * 25.4 / 96.)).round() / 12.).max(1.);
    Some(if s <= 20. { s as f32 } else { 1. })
}

/// X11 pixels into RGBA8. `data` is a Z-pixmap image as the server sends it:
/// `stride` bytes per row, `bpp` bits per pixel (24 or 32), channels located
/// by the visual's masks, multi-byte pixels in the server's byte order.
#[cfg_attr(not(any(target_os = "linux", target_os = "windows")), allow(dead_code))]
pub(crate) struct PixelFormat {
    pub bpp: u8,
    pub stride: usize,
    pub masks: (u32, u32, u32),
    pub lsb_first: bool,
}

#[cfg_attr(not(any(target_os = "linux", target_os = "windows")), allow(dead_code))]
pub(crate) fn x_pixels_to_rgba(data: &[u8], width: usize, height: usize, f: &PixelFormat) -> Option<Vec<u8>> {
    let bytes = match f.bpp {
        32 => 4,
        24 => 3,
        _ => return None,
    };
    if data.len() < f.stride * height.saturating_sub(1) + width * bytes {
        return None;
    }
    let channel = |px: u32, mask: u32| -> u8 {
        if mask == 0 {
            return 0;
        }
        let v = (px & mask) >> mask.trailing_zeros();
        let max = mask >> mask.trailing_zeros();
        if max == 255 { v as u8 } else { ((v * 255 + max / 2) / max) as u8 }
    };
    let mut out = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        let row = &data[y * f.stride..];
        for x in 0..width {
            let p = &row[x * bytes..x * bytes + bytes];
            let px = match (bytes, f.lsb_first) {
                (4, true) => u32::from_le_bytes([p[0], p[1], p[2], p[3]]),
                (4, false) => u32::from_be_bytes([p[0], p[1], p[2], p[3]]),
                (_, true) => u32::from_le_bytes([p[0], p[1], p[2], 0]),
                (_, false) => u32::from_be_bytes([0, p[0], p[1], p[2]]),
            };
            out.extend_from_slice(&[channel(px, f.masks.0), channel(px, f.masks.1), channel(px, f.masks.2), 255]);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    // A laptop at the origin and an external screen to its right, taller and
    // starting higher, the way a Mac arranges them (y grows downward from the
    // main display's top-left, so a screen above it has negative y).
    fn desk() -> Vec<Rect> {
        vec![r(0., 0., 1512., 982.), r(1512., -200., 2560., 1440.)]
    }

    #[test]
    fn a_point_picks_the_display_it_is_on() {
        assert_eq!(pick_display((100., 100.), &desk()), Some(0));
        assert_eq!(pick_display((2000., -100.), &desk()), Some(1));
        // The right edge of the laptop is the external screen's left edge.
        assert_eq!(pick_display((1512., 10.), &desk()), Some(1));
    }

    #[test]
    fn a_point_on_no_display_goes_to_the_nearest() {
        // Below the laptop's bottom edge but under the taller screen's span.
        assert_eq!(pick_display((1600., 1300.), &desk()), Some(1));
        // Off the left of everything.
        assert_eq!(pick_display((-50., 500.), &desk()), Some(0));
        assert_eq!(pick_display((0., 0.), &[]), None);
    }

    #[test]
    fn a_window_lands_in_its_displays_own_points() {
        let ext = desk()[1];
        // A window at global (1600, -100) is (88, 100) on the external screen.
        assert_eq!(to_display(r(1600., -100., 800., 600.), ext), Some(r(88., 100., 800., 600.)));
    }

    #[test]
    fn a_window_across_two_displays_is_cut_to_the_one_asked_about() {
        let [laptop, ext] = [desk()[0], desk()[1]];
        let w = r(1400., 100., 300., 200.);
        assert_eq!(to_display(w, laptop), Some(r(1400., 100., 112., 200.)));
        assert_eq!(to_display(w, ext), Some(r(0., 300., 188., 200.)));
        // Entirely elsewhere, or zero-sized: nothing.
        assert_eq!(to_display(r(3000., 0., 10., 10.), laptop), None);
        assert_eq!(to_display(r(10., 10., 0., 50.), laptop), None);
    }

    #[test]
    fn retina_is_two_pixels_a_point_and_a_scaled_mode_keeps_its_fraction() {
        assert_eq!(scale_of(3024., 1512.), 2.);
        assert_eq!(scale_of(1920., 1920.), 1.);
        // "Looks like 1800x1169" on a 3456-pixel panel scales the frame.
        assert_eq!(scale_of(3600., 1800.), 2.);
        assert_eq!(scale_of(2560., 1707.), 1.5);
        assert_eq!(scale_of(0., 1512.), 1.);
        assert_eq!(to_points(r(200., 100., 40., 20.), 2.), r(100., 50., 20., 10.));
    }

    #[test]
    fn x11_scale_comes_from_xft_dpi_or_the_monitors_size() {
        assert_eq!(xft_scale("Xft.antialias:\t1\nXft.dpi:\t192\n"), Some(2.));
        assert_eq!(xft_scale("Xft.dpi: 120"), Some(1.25));
        assert_eq!(xft_scale("Xcursor.size: 24"), None);
        // A 14-inch 2880x1800 panel (242 dpi) is 2.5; a 96 dpi one is 1.
        assert_eq!(physical_scale((2880, 1800), (302, 189)), Some(2.5));
        assert_eq!(physical_scale((1920, 1080), (508, 286)), Some(1.));
        assert_eq!(physical_scale((1920, 1080), (0, 0)), None);
    }

    #[test]
    fn x11_pixels_become_rgba_in_either_byte_order() {
        // Two pixels, red then teal, BGRX little-endian as an X server sends them.
        let masks = (0xff0000, 0x00ff00, 0x0000ff);
        let le = [0, 0, 255, 0, 200, 150, 0, 0];
        let f = PixelFormat { bpp: 32, stride: 8, masks, lsb_first: true };
        assert_eq!(x_pixels_to_rgba(&le, 2, 1, &f).unwrap(), vec![255, 0, 0, 255, 0, 150, 200, 255]);
        let be = [0, 255, 0, 0];
        let f = PixelFormat { bpp: 32, stride: 4, masks, lsb_first: false };
        assert_eq!(x_pixels_to_rgba(&be, 1, 1, &f).unwrap(), vec![255, 0, 0, 255]);
        // Rows padded past the pixels are skipped, and a short buffer refused.
        let padded = [1, 2, 3, 0, 9, 9, 9, 9, 4, 5, 6, 0, 9, 9, 9, 9];
        let f = PixelFormat { bpp: 32, stride: 8, masks, lsb_first: true };
        assert_eq!(x_pixels_to_rgba(&padded, 1, 2, &f).unwrap(), vec![3, 2, 1, 255, 6, 5, 4, 255]);
        assert!(x_pixels_to_rgba(&padded[..10], 1, 2, &f).is_none());
        // 16-bit 5-6-5 is stretched to the full 0..255 range.
        let f = PixelFormat { bpp: 32, stride: 4, masks: (0xf800, 0x07e0, 0x001f), lsb_first: true };
        assert_eq!(x_pixels_to_rgba(&[0xff, 0xff, 0, 0], 1, 1, &f).unwrap(), vec![255, 255, 255, 255]);
    }
}
