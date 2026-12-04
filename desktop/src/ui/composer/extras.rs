// What the message box carries besides text: files staged to send (picked,
// pasted or dropped, uploaded at once so a refusal is said while you can still
// act on it), the context meter, and the loop (its bar while one runs, and the
// sheet that starts one).

use super::{Composer, ComposerEvent, Menu};
use crate::api::wire::{Attachment, LoopConfig};
use crate::assets::icon;
use crate::model::LoopRun;
use crate::theme;
use gpui::{
    AnyElement, Context, ElementId, Entity, FontWeight, ImageSource, IntoElement, ParentElement, PathBuilder,
    PathPromptOptions, SharedString, Styled, Window, anchored, canvas, deferred, div, img, point, prelude::*, px, rgb, svg,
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

/// The loop sheet's own state (the web's LoopSheet): the task, the two hard
/// limits, and the phrase that ends it early.
pub struct LoopForm {
    task: Entity<Composer>,
    promise: Entity<Composer>,
    iters: i64,
    budget: f64,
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
                Ok(Err(e)) => cx.emit(ComposerEvent::Error(format!("Could not open the file picker: {e:#}. Drop files on the message box instead."))),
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
                        cx.emit(ComposerEvent::Error(format!("Could not attach {name}: {e}")));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn render_chips(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::calm();
        div()
            .flex()
            .flex_wrap()
            .gap(px(8.))
            .px(px(14.))
            .pt(px(12.))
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
            }))
            .into_any_element()
    }

    /// The context meter (the web's Context): a ring that fills as the window
    /// does, opening to the numbers and Compact.
    pub(super) fn render_context(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::calm();
        let (used, window) = self.context;
        let frac = if window > 0 { (used as f32 / window as f32).clamp(0., 1.) } else { 0. };
        let (track, fill) = (t.line_strong, t.text2);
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
            .size(px(34.))
            .rounded(px(10.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.bg(theme::calm().sunk))
            .child(ring)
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

    pub(super) fn open_loop_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let task = cx.new(|_| Composer::bare("Keep fixing the failing tests until the whole suite passes."));
        let promise = cx.new(|cx| {
            let mut c = Composer::bare("DONE");
            c.set_text("DONE", cx);
            c
        });
        // Whatever is in the box is likely the task.
        let typed = self.field.content.trim().to_string();
        if !typed.is_empty() {
            task.update(cx, |c, cx| c.set_text(&typed, cx));
        }
        task.update(cx, |c, cx| c.focus(window, cx));
        self.loop_form = Some(LoopForm { task, promise, iters: 10, budget: 2.0 });
        cx.notify();
    }

    fn start_loop(&mut self, cx: &mut Context<Self>) {
        let Some(f) = self.loop_form.as_ref() else { return };
        let prompt = f.task.read(cx).text().trim().to_string();
        if prompt.is_empty() {
            return;
        }
        let promise = f.promise.read(cx).text().trim().to_string();
        let cfg = LoopConfig { prompt, promise, max_iters: f.iters, max_usd: f.budget };
        self.loop_form = None;
        cx.emit(ComposerEvent::StartLoop(cfg));
        cx.notify();
    }

    pub(super) fn render_loop_form(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::calm();
        let Some(f) = self.loop_form.as_ref() else { return div().into_any_element() };
        let ready = !f.task.read(cx).text().trim().is_empty();
        let (iters, budget) = (f.iters, f.budget);
        let stepper = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .size(px(26.))
                .rounded(px(7.))
                .border_1()
                .border_color(t.line_strong)
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(15.))
                .text_color(t.text2)
                .cursor_pointer()
                .hover(|s| s.bg(theme::calm().sunk))
                .child(label)
        };
        let input = |el: Entity<Composer>, mono: bool| {
            div()
                .rounded(px(10.))
                .border_1()
                .border_color(t.line_strong)
                .bg(t.canvas)
                .px(px(12.))
                .py(px(6.))
                .when(mono, |d| d.font_family(theme::MONO))
                .child(el)
        };
        div()
            .w_full()
            .max_w(px(720.))
            .mb(px(8.))
            .p(px(16.))
            .rounded(px(16.))
            .border_1()
            .border_color(t.line)
            .bg(t.box_bg)
            .shadow_md()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(div().flex_1().text_size(px(15.)).font_weight(FontWeight::MEDIUM).text_color(t.text).child("Run in a loop"))
                    .child(
                        div()
                            .id("loop-close")
                            .size(px(26.))
                            .rounded(px(7.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(theme::calm().sunk))
                            .child(svg().path(icon("x")).size(px(14.)).text_color(t.text2))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.loop_form = None;
                                cx.notify();
                            })),
                    ),
            )
            .child(div().text_size(px(13.)).line_height(px(19.)).text_color(t.text2).child(
                "Claude reads this task again every time a turn ends, and keeps working without you. It carries on if you close the app, and accepts its own file edits while it runs so it never stalls waiting for a click.",
            ))
            .child(input(f.task.clone(), false))
            .child(div().text_size(px(11.5)).font_weight(FontWeight::MEDIUM).text_color(t.text3).child("STOPS AT WHICHEVER COMES FIRST"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(stepper("iters-down", "\u{2212}").on_click(cx.listener(|this, _, _, cx| {
                        if let Some(f) = this.loop_form.as_mut() {
                            f.iters = (f.iters - if f.iters > 20 { 5 } else { 1 }).max(1);
                        }
                        cx.notify();
                    })))
                    .child(div().w(px(40.)).flex().justify_center().font_family(theme::MONO).text_size(px(15.)).text_color(t.text).child(iters.to_string()))
                    .child(stepper("iters-up", "+").on_click(cx.listener(|this, _, _, cx| {
                        if let Some(f) = this.loop_form.as_mut() {
                            f.iters = (f.iters + if f.iters >= 20 { 5 } else { 1 }).min(200);
                        }
                        cx.notify();
                    })))
                    .child(div().text_size(px(13.)).text_color(t.text2).child("iterations"))
                    .child(div().w(px(1.)).h(px(22.)).mx(px(8.)).bg(t.line))
                    .child(stepper("usd-down", "\u{2212}").on_click(cx.listener(|this, _, _, cx| {
                        if let Some(f) = this.loop_form.as_mut() {
                            f.budget = (f.budget - 0.25).max(0.25);
                        }
                        cx.notify();
                    })))
                    .child(div().w(px(56.)).flex().justify_center().font_family(theme::MONO).text_size(px(15.)).text_color(t.text).child(crate::api::chat::usd(budget)))
                    .child(stepper("usd-up", "+").on_click(cx.listener(|this, _, _, cx| {
                        if let Some(f) = this.loop_form.as_mut() {
                            f.budget = (f.budget + 0.25).min(50.);
                        }
                        cx.notify();
                    })))
                    .child(div().text_size(px(13.)).text_color(t.text2).child("of spend")),
            )
            .child(div().text_size(px(12.)).text_color(t.text3).child(SharedString::from(format!(
                "Both are hard. The loop ends itself at the first one it reaches: {iters} turns or {}.",
                crate::api::chat::usd(budget)
            ))))
            .child(div().text_size(px(12.5)).text_color(t.text2).child("Or the moment Claude says"))
            .child(input(f.promise.clone(), true))
            .child(
                div().flex().justify_end().child(
                    div()
                        .id("start-loop")
                        .h(px(34.))
                        .px(px(16.))
                        .rounded(px(10.))
                        .bg(t.accent)
                        .flex()
                        .items_center()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(0xffffff))
                        .when(!ready, |d| d.opacity(0.45))
                        .when(ready, |d| d.cursor_pointer().hover(|s| s.opacity(0.9)))
                        .child("Start loop")
                        .on_click(cx.listener(|this, _, _, cx| this.start_loop(cx))),
                ),
            )
            .into_any_element()
    }
}
