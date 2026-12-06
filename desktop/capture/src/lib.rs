//! What is on screen, for "point at it".
//!
//! Hold the capture key and point: the window under the pointer lights up,
//! and what is sent is a crop of a still taken the moment the key went down.
//! So the overlay needs exactly three things, and this crate is them:
//!
//! - `snapshot_at(point)`: a still of the display under the pointer, plus
//!   every window on it, front to back, with its rectangle (`Target`), so
//!   "the window under the cursor" is a lookup, not a guess.
//! - `crop_png(frame, rect)`: the part to send, as PNG bytes.
//! - `access()` / `request_access()`: whether the system lets us see the
//!   screen (macOS Screen Recording), so the overlay can say so instead of
//!   showing a black still.
//!
//! Coordinates: everything is in the display's LOGICAL points with (0, 0) at
//! its top-left, the same space the overlay window is laid out in. `Frame`
//! carries `scale` (pixels per point) so a crop lands on the right pixels on a
//! Retina display.
//!
//! The fake backend (`KUNAI_CAPTURE_FAKE=/path/to/still.png`) returns that
//! picture at scale 1 with a fixed set of windows, so the overlay can be built
//! and screenshot on a headless box with no screen to capture.

mod fake;
mod geom;
#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod platform;
#[cfg(target_os = "macos")]
#[path = "mac.rs"]
mod platform;
#[cfg(target_os = "windows")]
#[path = "windows.rs"]
mod platform;
#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
mod platform {
    use super::{Access, Snapshot};
    pub fn access() -> Access {
        Access::Denied
    }
    pub fn request_access() -> Access {
        Access::Denied
    }
    pub fn snapshot_at(_: (f32, f32)) -> anyhow::Result<Snapshot> {
        anyhow::bail!("screen capture is not built for this platform yet")
    }
}

use anyhow::Result;

/// A rectangle in logical points, display-relative.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
    pub fn area(&self) -> f32 {
        self.w.max(0.) * self.h.max(0.)
    }
}

/// A still of one display.
#[derive(Clone)]
pub struct Frame {
    /// Size in pixels.
    pub width: u32,
    pub height: u32,
    /// Pixels per logical point (2.0 on a Retina display).
    pub scale: f32,
    /// RGBA8, row-major, `width * height * 4` bytes.
    pub rgba: Vec<u8>,
}

impl Frame {
    /// Size in logical points.
    pub fn size_points(&self) -> (f32, f32) {
        (self.width as f32 / self.scale, self.height as f32 / self.scale)
    }
}

/// A window on the display, as something that can be pointed at.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    /// Stable for the life of the window, so a highlight can follow it.
    pub id: u64,
    /// The application that owns it ("Safari").
    pub app: String,
    /// Its title, often the page or document ("Ring buffer - YouTube").
    pub title: String,
    pub rect: Rect,
}

/// What is on screen at one moment.
#[derive(Clone)]
pub struct Snapshot {
    pub frame: Frame,
    /// Front to back: the first one containing a point is the one under it.
    pub targets: Vec<Target>,
}

impl Snapshot {
    /// The frontmost window under a point, if any.
    pub fn target_at(&self, x: f32, y: f32) -> Option<&Target> {
        self.targets.iter().find(|t| t.rect.contains(x, y))
    }
}

/// Whether the system lets this app see the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Access {
    Granted,
    /// Refused, or never asked and asking is not possible from here: the
    /// person has to grant it in System Settings.
    Denied,
    /// Not asked yet; `request_access` will show the system prompt.
    Undetermined,
}

/// Whether capture will work, without prompting.
pub fn access() -> Access {
    if fake::path().is_some() {
        return Access::Granted;
    }
    platform::access()
}

/// Asks the system for screen access (shows its prompt once). The answer may
/// only take effect after the app restarts, which is the system's rule.
pub fn request_access() -> Access {
    if fake::path().is_some() {
        return Access::Granted;
    }
    platform::request_access()
}

/// A still of the display under `point` (global logical points) and the
/// windows on it.
///
/// Global points are the desktop's own: on macOS (0, 0) is the main
/// display's top-left with y growing downward, the space window frames are
/// reported in; on X11 they are root-window pixels divided by the scale the
/// UI framework uses; on Windows, virtual-screen pixels divided by the scale
/// of the display they are on, which is how the UI framework places windows. A point on no display picks the nearest one.
/// Blocks for the capture (tens of milliseconds); call it off the UI thread.
pub fn snapshot_at(point: (f32, f32)) -> Result<Snapshot> {
    if let Some(path) = fake::path() {
        return fake::snapshot(&path);
    }
    platform::snapshot_at(point)
}

/// The part of a frame inside `rect` (logical points), as PNG. The rectangle
/// is clamped to the frame; an empty result is an error.
pub fn crop_png(frame: &Frame, rect: Rect) -> Result<Vec<u8>> {
    let s = frame.scale;
    let x0 = ((rect.x * s).floor().max(0.) as u32).min(frame.width);
    let y0 = ((rect.y * s).floor().max(0.) as u32).min(frame.height);
    let x1 = (((rect.x + rect.w) * s).ceil().max(0.) as u32).min(frame.width);
    let y1 = (((rect.y + rect.h) * s).ceil().max(0.) as u32).min(frame.height);
    anyhow::ensure!(x1 > x0 && y1 > y0, "the selection is empty");
    let (w, h) = (x1 - x0, y1 - y0);
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in y0..y1 {
        let start = ((y * frame.width + x0) * 4) as usize;
        out.extend_from_slice(&frame.rgba[start..start + (w * 4) as usize]);
    }
    let img = image::RgbaImage::from_raw(w, h, out).ok_or_else(|| anyhow::anyhow!("crop size mismatch"))?;
    let mut png = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)?;
    Ok(png)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(w: u32, h: u32, scale: f32) -> Frame {
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                rgba.extend_from_slice(&[x as u8, y as u8, 0, 255]);
            }
        }
        Frame { width: w, height: h, scale, rgba }
    }

    #[test]
    fn a_crop_lands_on_the_right_pixels_at_any_scale() {
        let f = frame(200, 100, 2.);
        let png = crop_png(&f, Rect { x: 10., y: 5., w: 20., h: 10. }).unwrap();
        let img = image::load_from_memory(&png).unwrap().to_rgba8();
        assert_eq!((img.width(), img.height()), (40, 20));
        assert_eq!(img.get_pixel(0, 0).0, [20, 10, 0, 255]);
    }

    #[test]
    fn a_crop_is_clamped_and_an_empty_one_refused() {
        let f = frame(50, 50, 1.);
        let png = crop_png(&f, Rect { x: 40., y: 40., w: 100., h: 100. }).unwrap();
        let img = image::load_from_memory(&png).unwrap();
        assert_eq!((img.width(), img.height()), (10, 10));
        assert!(crop_png(&f, Rect { x: 60., y: 0., w: 5., h: 5. }).is_err());
    }

    #[test]
    fn the_frontmost_window_under_a_point_wins() {
        let snap = Snapshot {
            frame: frame(10, 10, 1.),
            targets: vec![
                Target { id: 1, app: "front".into(), title: String::new(), rect: Rect { x: 0., y: 0., w: 5., h: 5. } },
                Target { id: 2, app: "back".into(), title: String::new(), rect: Rect { x: 0., y: 0., w: 10., h: 10. } },
            ],
        };
        assert_eq!(snap.target_at(2., 2.).unwrap().id, 1);
        assert_eq!(snap.target_at(8., 8.).unwrap().id, 2);
    }
}
