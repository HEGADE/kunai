// The still as something GPUI can draw, without a round trip through PNG:
// encoding a Retina screen to decode it again would cost a visible moment
// between the key going down and the screen freezing.

use gpui::RenderImage;
use image::{Frame, RgbaImage};
use kunai_capture::Frame as Still;
use std::sync::Arc;

/// The still as an image. GPUI keeps image pixels in BGRA order, so the
/// red and blue of each pixel trade places on the way in.
pub fn render_image(still: &Still) -> Arc<RenderImage> {
    let mut px = still.rgba.clone();
    for p in px.chunks_exact_mut(4) {
        p.swap(0, 2);
    }
    let img = RgbaImage::from_raw(still.width, still.height, px).unwrap_or_else(|| RgbaImage::new(1, 1));
    Arc::new(RenderImage::new(vec![Frame::new(img)]))
}
