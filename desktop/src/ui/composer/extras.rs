// What the message box carries besides text: files staged to send (picked,
// pasted or dropped, uploaded at once so a refusal is said while you can still
// act on it), the context meter, and the bar of a running loop (the header
// menu starts one).

use super::{Composer, ComposerEvent, Menu};
use crate::api::wire::Attachment;
use crate::assets::icon;
use crate::model::LoopRun;
use crate::theme;
use gpui::{
    AnyElement, Context, ElementId, FontWeight, ImageSource, IntoElement, ParentElement, PathBuilder,
    PathPromptOptions, SharedString, Styled, anchored, canvas, deferred, div, img, point, prelude::*, px, svg,
};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// A file on its way into the next message.
pub struct Staged {
    token: u64,
    name: String,
    /// The uploaded file, once the server took it; None while uploading.
    pub attachment: Option<Attachment>,
    /// A thumbnail for a picture.
    thumb: Option<ImageSource>,
}

static TOKENS: AtomicU64 = AtomicU64::new(1);

/// The media type from a file's name: the server sniffs pictures itself, so
/// this only has to be good enough for everything else.
fn media_type(name: &str) -> &'static str {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "heic" => "image/heic",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "pdf" => "application/pdf",
        "json" => "application/json",
        "md" | "txt" | "log" | "go" | "rs" | "ts" | "js" | "py" | "csv" | "yaml" | "yml" | "toml" | "html" | "css" | "svelte" => "text/plain",
        _ => "application/octet-stream",
    }
}

fn is_picture(name: &str) -> bool {
    media_type(name).starts_with("image/")
}

impl Composer {
    /// The + button: the system's file picker.
    pub(super) fn pick_files(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: true, prompt: None });
        cx.spawn(async move |this, cx| {
            let res = rx.await;
            let _ = this.update(cx, |this, cx| match res {
                Ok(Ok(Some(paths))) => this.attach_paths(paths, cx),
                Ok(Ok(None)) => {}
                Ok(Err(e)) => cx.emit(ComposerEvent::Error("Could not open the file picker".into(), Some(format!("{e:#}. Drop files on the message box instead.")))),
                Err(_) => {}
            });
        })
        .detach();
    }

    /// Uploads files from disk, each as its own chip.
    pub fn attach_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        for path in paths {
            if path.is_dir() {
                continue;
            }
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "file".into());
            let thumb = is_picture(&name).then(|| ImageSource::from(path.clone()));
            self.upload(name, thumb, move || std::fs::read(&path).map_err(|e| e.to_string()), cx);
        }
    }

    /// Uploads a picture from the clipboard.
    pub fn attach_image(&mut self, image: gpui::Image, cx: &mut Context<Self>) {
        let ext = match image.format {
            gpui::ImageFormat::Jpeg => "jpg",
            gpui::ImageFormat::Gif => "gif",
            gpui::ImageFormat::Webp => "webp",
            gpui::ImageFormat::Bmp => "bmp",
            _ => "png",
        };
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let name = format!("pasted-{stamp}.{ext}");
        let image = Arc::new(image);
        let bytes = image.bytes.clone();
        self.upload(name, Some(ImageSource::from(image)), move || Ok(bytes), cx);
    }

    fn upload(
        &mut self,
        name: String,
        thumb: Option<ImageSource>,
        read: impl FnOnce() -> Result<Vec<u8>, String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(server) = self.server.clone() else { return };
        let token = TOKENS.fetch_add(1, Ordering::Relaxed);
        self.staged.push(Staged { token, name: name.clone(), attachment: None, thumb });
        cx.notify();
        cx.spawn(async move |this, cx| {
            let upload_name = name.clone();
            let res = cx
                .background_spawn(async move {
                    let bytes = read()?;
                    crate::api::Client::new(&server).upload(&upload_name, media_type(&upload_name), &bytes)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                match res {
                    Ok(att) => {
                        if let Some(s) = this.staged.iter_mut().find(|s| s.token == token) {
                            s.attachment = Some(att);
                        }
                    }
                    Err(e) => {
                        // Said, not swallowed: the server refuses what the model
                        // cannot read (a HEIC photo, something too large) with a
                        // sentence naming the format and what to do about it.
                        this.staged.retain(|s| s.token != token);
                        cx.emit(ComposerEvent::Error(format!("Could not attach {name}"), Some(e.to_string())));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn render_chips(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::calm();
        let row = div()
            .flex()
            .flex_wrap()
            .gap(px(8.))
            .px(px(14.))
            .pt(px(12.))
            .children(self.paste_chips(cx))
            .children(self.staged.iter().map(|s| {
                let token = s.token;
                let note = s.attachment.as_ref().map(|a| a.note.clone()).filter(|n| !n.is_empty());
                let uploading = s.attachment.is_none();
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(44.))
                    .pl(px(5.))
                    .pr(px(5.))
                    .max_w(px(300.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(t.line)
                    .bg(t.canvas)
                    .child(match &s.thumb {
                        Some(src) => div().flex_none().size(px(34.)).rounded(px(7.)).overflow_hidden().bg(t.sunk).child(img(src.clone()).size(px(34.))).into_any_element(),
                        None => div()
                            .flex_none()
                            .size(px(34.))
                            .rounded(px(7.))
                            .bg(t.sunk)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(svg().path(icon("file")).size(px(16.)).text_color(t.text3))
                            .into_any_element(),
                    })
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .font_family(theme::MONO)
                                    .text_size(px(12.5))
                                    .text_color(t.text)
                                    .child(SharedString::from(s.name.clone())),
                            )
                            .child(div().text_size(px(11.5)).text_color(t.text3).child(if uploading {
                                "Uploading\u{2026}".to_string()
                            } else {
                                note.unwrap_or_else(|| "Ready".into())
                            })),
                    )
                    .child(
                        div()
                            .id(ElementId::NamedInteger("unstage".into(), token))
                            .flex_none()
                            .size(px(22.))
                            .rounded(px(6.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|st| st.bg(theme::calm().sunk))
                            .child(svg().path(icon("x")).size(px(13.)).text_color(t.text2))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.staged.retain(|s| s.token != token);
                                cx.notify();
                            })),
                    )
            }));
        div().child(row).children(self.paste_view()).into_any_element()
    }

    /// The context meter (the web's Context): a ring that fills as the window
    /// does, opening to the numbers and Compact.
    pub(super) fn render_context(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::calm();
        let (used, window) = self.context;
        let frac = if window > 0 { (used as f32 / window as f32).clamp(0., 1.) } else { 0. };
        // A ring on its own read as a loading spinner; the number beside it
        // makes it a gauge. It warms as the window fills, when it matters.
        let fill = if frac >= 0.9 { t.ask } else if frac >= 0.75 { theme::pick(0xc98a4a, 0xd9974f) } else { t.text2 };
        let track = t.line_strong;
        let pct = (frac * 100.).round() as i64;
        let ring = canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let size = px(18.);
                let stroke = px(2.);
                let r = (size - stroke) / 2.;
                let c = point(bounds.origin.x + size / 2., bounds.origin.y + size / 2.);
                let at = |a: f32| point(c.x + r * a.cos(), c.y + r * a.sin());
                let radii = point(r, r);
                let tau = std::f32::consts::TAU;
                let mut full = PathBuilder::stroke(stroke);
                full.move_to(at(0.));
                full.arc_to(radii, px(0.), false, true, at(tau / 2.));
                full.arc_to(radii, px(0.), false, true, at(0.));
                if let Ok(p) = full.build() {
                    window.paint_path(p, track);
                }
                if frac > 0.002 {
                    let start = -tau / 4.;
                    let sweep = (frac * tau).min(tau - 0.001);
                    let mut arc = PathBuilder::stroke(stroke);
                    arc.move_to(at(start));
                    arc.arc_to(radii, px(0.), sweep > tau / 2., true, at(start + sweep));
                    if let Ok(p) = arc.build() {
                        window.paint_path(p, fill);
                    }
                }
            },
        )
        .size(px(18.));
        div()
            .id("context")
            .relative()
            .h(px(34.))
            .px(px(8.))
            .gap(px(6.))
            .rounded(px(10.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.bg(theme::calm().sunk))
            .child(ring)
            .child(div().font_family(theme::MONO).text_size(px(11.5)).text_color(if frac >= 0.75 { fill } else { t.text3 }).child(format!("{pct}%")))
            .on_click(cx.listener(|this, _, _, cx| this.toggle(Menu::Context, cx)))
            .when(self.menu == Some(Menu::Context), |d| d.child(self.render_menu(Menu::Context, cx)))
            .into_any_element()
    }

    pub(super) fn render_context_menu(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        let (used, window) = self.context;
        let pct = if window > 0 { (used as f64 / window as f64 * 100.).clamp(0., 100.) } else { 0. };
        let empty = used <= 0;
        let fmt = crate::api::chat::format_context;
        let row = |k: &'static str, v: String| {
            div().flex().justify_between().text_size(px(12.5)).text_color(t.text2).child(k).child(div().font_family(theme::MONO).child(v))
        };
        let panel = div()
            .w(px(250.))
            .p(px(12.))
            .rounded(px(12.))
            .bg(t.box_bg)
            .border_1()
            .border_color(t.line)
            .shadow_lg()
            .flex()
            .flex_col()
            .gap(px(8.))
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.menu = None;
                this.closed = Some((Menu::Context, std::time::Instant::now()));
                cx.notify();
            }))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(div().text_size(px(13.5)).font_weight(FontWeight::MEDIUM).text_color(t.text).child("Context"))
                    .child(div().font_family(theme::MONO).text_size(px(12.5)).text_color(t.text2).child(if empty {
                        "\u{2014}".to_string()
                    } else {
                        format!("{} / {}", fmt(used), fmt(window))
                    })),
            )
            .when(empty, |d| d.child(div().text_size(px(12.5)).text_color(t.text3).child("Send a message to load context usage.")))
            .when(!empty, |d| {
                d.child(
                    div()
                        .h(px(6.))
                        .rounded_full()
                        .bg(t.sunk)
                        .child(div().h_full().rounded_full().bg(t.text2).w(gpui::relative((pct as f32 / 100.).max(0.015)))),
                )
                .child(row("Free space", format!("{:.1}%", 100. - pct)))
                .child(row("In use", format!("{pct:.1}%")))
                .child(
                    div()
                        .id("compact")
                        .mt(px(4.))
                        .h(px(30.))
                        .rounded(px(9.))
                        .border_1()
                        .border_color(t.line_strong)
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.text)
                        .cursor_pointer()
                        .hover(|s| s.bg(theme::calm().sunk))
                        .child("Compact")
                        // Just /compact as a prompt: the CLI owns summarising, and
                        // the boundary comes back on the event stream.
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.menu = None;
                            cx.emit(ComposerEvent::Send("/compact".into()));
                            cx.notify();
                        })),
                )
            });
        div().absolute().top_0().right_0().child(
            deferred(anchored().anchor(gpui::Anchor::BottomRight).snap_to_window_with_margin(px(8.)).child(div().mb(px(6.)).child(panel)))
                .priority(2),
        )
    }

    /// The loop while it runs (the web's LoopBar): one meter, toward whichever
    /// limit ends it first, and Stop.
    pub(super) fn render_loop_bar(&self, l: &LoopRun, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::calm();
        let usd = crate::api::chat::usd;
        let num = |s: String, binds: bool| {
            div().font_family(theme::MONO).text_size(px(12.5)).text_color(if binds { t.text } else { t.text3 }).child(s)
        };
        div()
            .w_full()
            .max_w(px(720.))
            .mb(px(8.))
            .px(px(14.))
            .py(px(9.))
            .rounded(px(14.))
            .border_1()
            .border_color(t.line)
            .bg(t.box_bg)
            .flex()
            .flex_col()
            .gap(px(7.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .child(div().size(px(7.)).rounded_full().bg(if l.waiting { t.ask } else { t.run }))
                    .child(div().text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(t.text).child("Loop"))
                    .child(num(format!("#{}/{}", l.iteration, l.max_iters), !l.spend_binds))
                    .child(div().text_color(t.text3).child("\u{b7}"))
                    .child(num(format!("{}/{}", usd(l.spent_usd), usd(l.max_usd)), l.spend_binds))
                    .child(
                        div()
                            .id("stop-loop")
                            .ml_auto()
                            .h(px(26.))
                            .px(px(11.))
                            .rounded(px(8.))
                            .border_1()
                            .border_color(t.line_strong)
                            .flex()
                            .items_center()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.text)
                            .cursor_pointer()
                            .hover(|s| s.bg(theme::calm().sunk))
                            .child("Stop")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(ComposerEvent::StopLoop))),
                    ),
            )
            .child(div().h(px(4.)).rounded_full().bg(t.sunk).child(div().h_full().rounded_full().bg(t.run).w(gpui::relative(l.frac.max(0.015)))))
            .when(l.waiting, |d| {
                d.child(div().text_size(px(12.)).text_color(t.ask).child("Paused until you answer the request above. It carries on once you do."))
            })
            .when(!l.waiting && !l.note.is_empty(), |d| {
                d.child(div().font_family(theme::MONO).text_size(px(11.5)).text_color(t.text3).child(SharedString::from(l.note.clone())))
            })
            .into_any_element()
    }
}

impl Composer {
    /// Auto-failover's line above the box. A failover takes seconds (deciding
    /// where to go means reading each account's quota), and without a word for
    /// them the account button sat on the walled account saying nothing, which
    /// reads as a failover that never fired. Same words as the web's banner.
    /// Once it stops without moving the session, the line says why until it is
    /// dismissed or the next one starts.
    pub(super) fn render_failover(&self, deciding: bool, text: String, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !deciding && self.failover_dismissed.as_deref() == Some(text.as_str()) {
            return None;
        }
        let t = theme::calm();
        let dismiss = text.clone();
        Some(
            div()
                .w_full()
                .max_w(px(720.))
                .mb(px(8.))
                .px(px(14.))
                .py(px(8.))
                .rounded(px(14.))
                .border_1()
                .border_color(t.line)
                .bg(t.box_bg)
                .flex()
                .items_center()
                .gap(px(9.))
                .child(div().size(px(7.)).flex_none().rounded_full().bg(if deciding { t.ask } else { t.text3 }))
                .child(div().flex_1().min_w_0().text_size(px(13.)).text_color(t.text2).child(text))
                .when(!deciding, |d| {
                    d.child(
                        div()
                            .id("failover-dismiss")
                            .size(px(24.))
                            .rounded(px(7.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(theme::calm().sunk))
                            .child(svg().path(icon("x")).size(px(13.)).text_color(t.text3))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.failover_dismissed = Some(dismiss.clone());
                                cx.notify();
                            })),
                    )
                })
                .into_any_element(),
        )
    }
}
