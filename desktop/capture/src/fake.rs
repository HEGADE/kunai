// The stand-in screen: KUNAI_CAPTURE_FAKE=/path/to/still.png. The picture at
// scale 1, with windows laid out as a desktop with a video player, an editor
// and a browser would have them, so the overlay can be built and screenshot
// where there is no screen to capture.

use super::{Frame, Rect, Snapshot, Target};
use anyhow::{Context, Result};

pub(crate) fn path() -> Option<String> {
    std::env::var("KUNAI_CAPTURE_FAKE").ok().filter(|p| !p.is_empty())
}

pub(crate) fn snapshot(path: &str) -> Result<Snapshot> {
    let img = image::open(path).with_context(|| format!("reading the stand-in screen {path}"))?.to_rgba8();
    let (w, h) = (img.width() as f32, img.height() as f32);
    let frame = Frame { width: img.width(), height: img.height(), scale: 1., rgba: img.into_raw() };
    let r = |x: f32, y: f32, ww: f32, hh: f32| Rect { x: x * w, y: y * h, w: ww * w, h: hh * h };
    let targets = vec![
        Target { id: 11, app: "Video".into(), title: "Ring buffers, explained".into(), rect: r(0.06, 0.10, 0.52, 0.46) },
        Target { id: 12, app: "Editor".into(), title: "ring.go".into(), rect: r(0.50, 0.30, 0.44, 0.58) },
        Target { id: 13, app: "Browser".into(), title: "Docs".into(), rect: r(0.02, 0.04, 0.96, 0.92) },
    ];
    Ok(Snapshot { frame, targets })
}
