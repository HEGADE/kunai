// Pictures in the conversation: an image a reply names (`![alt](path)`) and a
// tool result that was a picture. Neither crosses the socket. The file is on
// the session's machine, and the server serves it from
// GET /api/sessions/{id}/file?path=, confined to the session's folders, raster
// images only. So each picture is fetched once, kept, and drawn capped in
// height; a click shows it full size with Save. A picture the route refuses is
// drawn as a frame that says why, never as a blank (the web's broken frame).

use super::ConversationView;
use super::markdown::MdBlock;
use super::parts::ic;
use crate::model::Id;
use crate::theme::{self, Theme};
use gpui::{
    AnyElement, App, ClickEvent, Context, Image, ImageFormat, IntoElement, ParentElement, SharedString, Styled, Window, div,
    img, prelude::*, px,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Inline pictures are capped in height so one cannot push the reply off
/// screen (the web's 460px), and in width to the column.
const MAX_H: f32 = 460.;
const MAX_W: f32 = 640.;
/// A tool's picture sits inside an opened step, so it is smaller.
const TOOL_MAX_H: f32 = 300.;

#[derive(Clone)]
pub enum Pic {
    Loading,
    Ready(Arc<Image>),
    Failed(String),
}

#[derive(Default)]
pub struct Pics {
    by_src: HashMap<String, Pic>,
}

impl Pics {
    /// The picture's state, starting its fetch the first time it is asked for.
    pub fn get(&mut self, src: &str, server: Option<String>, id: Option<Id>, cx: &mut Context<ConversationView>) -> Pic {
        if let Some(p) = self.by_src.get(src) {
            return p.clone();
        }
        self.by_src.insert(src.to_string(), Pic::Loading);
        let src_owned = src.to_string();
        cx.spawn(async move |this, cx| {
            let key = src_owned.clone();
            let res = cx.background_spawn(async move { fetch(&src_owned, server, id) }).await;
            let _ = this.update(cx, |this, cx| {
                this.pics.by_src.insert(key, res);
                this.list.remeasure();
                cx.notify();
            });
        })
        .detach();
        Pic::Loading
    }

    pub fn bytes(&self, src: &str) -> Option<Arc<Vec<u8>>> {
        match self.by_src.get(src)? {
            Pic::Ready(img) => Some(Arc::new(img.bytes.clone())),
            _ => None,
        }
    }
}

pub(crate) fn fetch(src: &str, server: Option<String>, id: Option<Id>) -> Pic {
    let bytes = if src.starts_with("http://") || src.starts_with("https://") {
        match ureq::get(src).call() {
            Ok(mut r) => r.body_mut().with_config().limit(32 << 20).read_to_vec().map_err(|e| e.to_string()),
            Err(e) => Err(e.to_string()),
        }
    } else {
        match (server, id) {
            (Some(server), Some(id)) => {
                let path = src.strip_prefix("file://").unwrap_or(src);
                crate::api::Client::new(&server).session_file(&id, path)
            }
            _ => Err("not connected to the session's machine".into()),
        }
    };
    match bytes {
        Ok(b) => picture_of(b),
        Err(e) => Pic::Failed(e),
    }
}

/// Bytes as a picture, decoded by what they are rather than what they are called.
pub(crate) fn picture_of(b: Vec<u8>) -> Pic {
    match sniff(&b) {
        Some(format) => Pic::Ready(Arc::new(Image::from_bytes(format, b))),
        None => Pic::Failed("this kind of image cannot be shown here".into()),
    }
}

/// The format from the bytes, never the name: what the server sent is what
/// gets decoded.
pub fn sniff(b: &[u8]) -> Option<ImageFormat> {
    if b.starts_with(&[0x89, b'P', b'N', b'G']) {
        Some(ImageFormat::Png)
    } else if b.starts_with(&[0xff, 0xd8, 0xff]) {
        Some(ImageFormat::Jpeg)
    } else if b.starts_with(b"GIF8") {
        Some(ImageFormat::Gif)
    } else if b.len() > 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        Some(ImageFormat::Webp)
    } else if b.starts_with(b"BM") {
        Some(ImageFormat::Bmp)
    } else if b.starts_with(&[0, 0, 1, 0]) {
        Some(ImageFormat::Ico)
    } else {
        None
    }
}

/// Every picture a reply names, so they can be drawn before the reply is.
pub fn image_srcs(blocks: &[MdBlock]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    fn walk(bs: &[MdBlock], out: &mut Vec<(String, String)>) {
        for b in bs {
            match b {
                MdBlock::Image { src, alt } => out.push((src.clone(), alt.clone())),
                MdBlock::Quote(inner) => walk(inner, out),
                MdBlock::List { items, .. } => items.iter().for_each(|i| walk(i, out)),
                _ => {}
            }
        }
    }
    walk(blocks, &mut out);
    out
}

/// The name a picture is saved under: the last segment of its path.
pub fn file_name(src: &str) -> String {
    let path = src.split(['?', '#']).next().unwrap_or(src);
    let name = path.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    if name.is_empty() { "image.png".into() } else { name.to_string() }
}

pub fn downloads_dir() -> PathBuf {
    let home = crate::userdirs::home().unwrap_or_else(std::env::temp_dir);
    home.join("Downloads")
}

/// `dir/name`, or `dir/name (2)` and so on when that exists.
pub fn free_path(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) => (s.to_string(), format!(".{e}")),
        None => (name.to_string(), String::new()),
    };
    (2..1000).map(|n| dir.join(format!("{stem} ({n}){ext}"))).find(|p| !p.exists()).unwrap_or(first)
}

/// The size to draw a picture at: its own, scaled down to fit the caps.
fn fit(image: &Arc<Image>, max_w: f32, max_h: f32, window: &mut Window, cx: &mut App) -> Option<(f32, f32)> {
    let render = image.clone().use_render_image(window, cx)?;
    let size = render.size(0);
    let (w, h) = (size.width.0 as f32, size.height.0 as f32);
    if w <= 0. || h <= 0. {
        return None;
    }
    let scale = (max_w / w).min(max_h / h).min(1.);
    Some((w * scale, h * scale))
}

/// A picture inline in the conversation, with its caption.
#[allow(clippy::too_many_arguments)]
pub fn frame(
    pic: &Pic,
    src: &str,
    caption: &str,
    name: &str,
    tool: bool,
    t: &Theme,
    window: &mut Window,
    cx: &mut App,
    open: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let max_h = if tool { TOOL_MAX_H } else { MAX_H };
    let caption_el = div()
        .flex()
        .items_center()
        .gap(px(6.))
        .font_family(theme::SANS)
        .text_size(px(12.))
        .line_height(px(16.))
        .text_color(t.text3)
        .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(SharedString::from(caption.to_string())));
    let id = SharedString::from(format!("pic-{src}"));
    match pic {
        Pic::Ready(image) => match fit(image, MAX_W, max_h, window, cx) {
            Some((w, h)) => div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .id(id)
                        .w(px(w))
                        .h(px(h))
                        .rounded(px(10.))
                        .overflow_hidden()
                        .border_1()
                        .border_color(t.line)
                        .cursor_pointer()
                        .hover(|s| s.border_color(theme::calm().line_strong))
                        .on_click(open)
                        .child(img(image.clone()).w(px(w)).h(px(h))),
                )
                .child(caption_el)
                .into_any_element(),
            None => placeholder(t, max_h, "Loading image\u{2026}", None),
        },
        Pic::Loading => placeholder(t, max_h, "Loading image\u{2026}", None),
        Pic::Failed(why) => placeholder(t, max_h, &format!("Could not show {name}"), Some(why.clone())),
    }
}

fn placeholder(t: &Theme, max_h: f32, title: &str, why: Option<String>) -> AnyElement {
    let failed = why.is_some();
    div()
        .w(px(360.))
        .h(px((max_h / 3.).max(84.)))
        .rounded(px(10.))
        .border_1()
        .border_dashed()
        .border_color(t.line_strong)
        .bg(t.sunk)
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(4.))
        .px(px(16.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(px(13.))
                .text_color(if failed { t.text2 } else { t.text3 })
                .child(ic(if failed { "warning-circle" } else { "image" }, 15., t.text3))
                .child(SharedString::from(title.to_string())),
        )
        .when_some(why, |d, why| d.child(div().text_size(px(12.)).text_color(t.text3).child(SharedString::from(why))))
        .into_any_element()
}

/// The picture full size in the sheet, fitted to the space it has.
pub fn full(pic: &Pic, window: &mut Window, cx: &mut App) -> AnyElement {
    let t = theme::calm();
    let body = match pic {
        Pic::Ready(image) => {
            let vp = window.viewport_size();
            let (mw, mh) = (f32::from(vp.width) * 0.86, f32::from(vp.height) * 0.78);
            match fit(image, mw, mh, window, cx) {
                Some((w, h)) => img(image.clone()).w(px(w)).h(px(h)).into_any_element(),
                None => placeholder(&t, MAX_H, "Loading image\u{2026}", None),
            }
        }
        Pic::Loading => placeholder(&t, MAX_H, "Loading image\u{2026}", None),
        Pic::Failed(why) => placeholder(&t, MAX_H, "Could not show this image", Some(why.clone())),
    };
    div().flex_1().flex().items_center().justify_center().p(px(16.)).child(body).into_any_element()
}
