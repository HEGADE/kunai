// The pieces of a subagent's summary panel (agenttrace.rs): a section with
// its heading, the file and command chips, the read images' thumbnails, and
// the step list.

use super::Shell;
use super::sidebar::ico;
use crate::api::chat::clock;
use crate::api::tracesum::{FileRef, Line};
use crate::theme;
use crate::ui::conversation::media::{self, Pic};
use crate::ui::conversation::spinner::Spinner;
use gpui::{AnyElement, Context, FontWeight, IntoElement, ObjectFit, StyledImage, div, img, prelude::*, px};

/// Thumbnails shown before the rest collapse into "+N".
const THUMBS: usize = 9;

/// A heading in small capitals with a quiet count on the right, over its body.
pub(super) fn section(title: &str, note: String, body: AnyElement) -> AnyElement {
    let t = theme::calm();
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(
            div()
                .flex()
                .items_center()
                .child(div().flex_1().text_size(px(11.5)).font_weight(FontWeight::MEDIUM).text_color(t.text3).child(title.to_string()))
                .child(div().text_size(px(12.)).text_color(t.text3).child(note)),
        )
        .child(body)
        .into_any_element()
}

/// A file: its name, and its folder dimmed. A changed file is tinted and
/// marked + (new) or ~ (edited).
pub(super) fn chip_file(f: &FileRef, changed: bool) -> AnyElement {
    let t = theme::calm();
    let mut chip = div()
        .flex()
        .items_center()
        .gap(px(6.))
        .px(px(9.))
        .py(px(4.))
        .rounded(px(7.))
        .bg(if changed { t.run_soft } else { t.sunk })
        .font_family(theme::MONO)
        .text_size(px(12.));
    if changed {
        chip = chip.child(div().text_color(t.run).child(if f.new { "+" } else { "~" }));
    }
    chip = chip.child(div().text_color(t.text).child(f.name.clone()));
    if changed && !f.dir.is_empty() {
        chip = chip.child(div().text_color(t.text3).child(f.dir.clone()));
    }
    chip.into_any_element()
}

/// A program and how many times it ran.
pub(super) fn chip_ran(program: &str, n: usize) -> AnyElement {
    let t = theme::calm();
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .px(px(9.))
        .py(px(4.))
        .rounded(px(7.))
        .bg(t.sunk)
        .font_family(theme::MONO)
        .text_size(px(12.))
        .child(div().text_color(t.text).child(program.to_string()))
        .child(div().text_color(t.text3).child(format!("\u{00d7}{n}")))
        .into_any_element()
}

/// The images it read, small. Each is fetched once through the session's
/// file route; one the route will not serve (outside the session's folders)
/// stays a plain image chip rather than a broken frame.
pub(super) fn thumbs(shell: &Shell, images: &[FileRef], cx: &mut Context<Shell>) -> AnyElement {
    let t = theme::calm();
    let mut row = div().flex().flex_wrap().items_center().gap(px(6.));
    for f in images.iter().take(THUMBS) {
        row = row.child(match shell.trace_pic(&f.path, cx) {
            Pic::Ready(image) => div()
                .w(px(52.))
                .h(px(36.))
                .rounded(px(6.))
                .overflow_hidden()
                .border_1()
                .border_color(t.line)
                .child(img(image).w(px(52.)).h(px(36.)).object_fit(ObjectFit::Cover))
                .into_any_element(),
            Pic::Loading => div().w(px(52.)).h(px(36.)).rounded(px(6.)).bg(t.sunk).into_any_element(),
            Pic::Failed(_) => div()
                .flex()
                .items_center()
                .gap(px(5.))
                .px(px(9.))
                .py(px(4.))
                .rounded(px(7.))
                .bg(t.sunk)
                .font_family(theme::MONO)
                .text_size(px(12.))
                .child(ico("image", 12., t.text3))
                .child(div().text_color(t.text).child(f.name.clone()))
                .into_any_element(),
        });
    }
    if images.len() > THUMBS {
        row = row.child(div().text_size(px(12.)).text_color(t.text3).child(format!("+{}", images.len() - THUMBS)));
    }
    row.into_any_element()
}

impl Shell {
    /// A read image's picture, starting its fetch the first time.
    fn trace_pic(&self, path: &str, cx: &mut Context<Shell>) -> Pic {
        if let Some(p) = self.trace_pics.borrow().get(path) {
            return p.clone();
        }
        self.trace_pics.borrow_mut().insert(path.to_string(), Pic::Loading);
        // The fixture is a picture of this machine, so it reads the file here.
        let local = self.fixture_rows.is_some();
        let (server, id) = match self.open.as_ref() {
            Some(o) => (self.session_client(&o.id).map(|c| c.base().to_string()), Some(crate::model::Id::from(o.id.as_str()))),
            None => (None, None),
        };
        let path = path.to_string();
        cx.spawn(async move |this, cx| {
            let key = path.clone();
            let pic = cx
                .background_spawn(async move {
                    if local {
                        match std::fs::read(&path) {
                            Ok(b) => media::picture_of(b),
                            Err(e) => Pic::Failed(e.to_string()),
                        }
                    } else {
                        media::fetch(&path, server, id)
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.trace_pics.borrow_mut().insert(key, pic);
                cx.notify();
            });
        })
        .detach();
        Pic::Loading
    }
}

/// The step list: time, what it did, and its kind on the right; the agent's
/// own words as quiet lines between. Only the running step and failures are
/// marked: a tick on every row says nothing.
pub(super) fn step_rows(lines: &[Line], streaming: &str, running: bool, id: &str) -> AnyElement {
    let t = theme::calm();
    let mut col = div().flex().flex_col().gap(px(2.));
    let mut prev_step = false;
    for (i, l) in lines.iter().enumerate() {
        match l {
            Line::Prose(text) => {
                // A hairline seam before a new chapter.
                if prev_step {
                    col = col.child(div().my(px(6.)).h(px(1.)).bg(t.line));
                }
                col = col.child(
                    div()
                        .pl(px(52.))
                        .py(px(2.))
                        .text_size(px(12.5))
                        .text_color(t.text3)
                        .child(text.clone()),
                );
                prev_step = false;
            }
            Line::Step { at_ms, text, kind, running, error } => {
                prev_step = true;
                let ink = if error.is_some() {
                    t.del
                } else {
                    t.text
                };
                let time_ink = if *running { t.run } else if error.is_some() { t.del } else { t.text3 };
                let mut words = div().flex_1().min_w_0().flex().flex_col();
                let mut main = div().flex().items_center().gap(px(5.)).min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis();
                if *running {
                    main = main.child(Spinner::new(gpui::SharedString::from(format!("step-{id}-{i}")), t.spin_track, t.run).sized(10.));
                }
                main = main.child(div().flex_none().text_color(ink).font_weight(if *running { FontWeight::MEDIUM } else { FontWeight::NORMAL }).child(text.lead.trim_end().to_string()));
                if !text.bold.is_empty() {
                    main = main.child(div().flex_none().text_color(ink).font_weight(FontWeight::SEMIBOLD).child(text.bold.clone()));
                }
                if !text.dim.is_empty() {
                    main = main.child(div().min_w_0().overflow_hidden().text_ellipsis().text_size(px(12.)).text_color(t.text3).child(text.dim.clone()));
                }
                words = words.child(main);
                if let Some(e) = error {
                    words = words.child(
                        div().font_family(theme::MONO).text_size(px(11.5)).text_color(t.del).overflow_hidden().whitespace_nowrap().text_ellipsis().child(e.clone()),
                    );
                }
                col = col.child(
                    div()
                        .flex()
                        .items_start()
                        .gap(px(12.))
                        .py(px(3.))
                        .text_size(px(13.5))
                        .child(
                            div()
                                .flex_none()
                                .w(px(40.))
                                .text_size(px(12.5))
                                .text_color(time_ink)
                                .child(at_ms.map(|ms| clock(ms as i64)).unwrap_or_default()),
                        )
                        .child(words)
                        .child(div().flex_none().font_family(theme::MONO).text_size(px(11.5)).text_color(if error.is_some() { t.del } else { t.text3 }).child(kind.clone())),
                );
            }
        }
    }
    if running && !streaming.trim().is_empty() {
        let last = streaming.trim().lines().last().unwrap_or("").to_string();
        col = col.child(div().pl(px(52.)).py(px(2.)).text_size(px(12.5)).text_color(t.text3).child(last));
    }
    if lines.is_empty() && streaming.trim().is_empty() {
        col = col.child(div().text_size(px(13.)).text_color(t.text3).child(if running {
            "Nothing yet: its first step will show here."
        } else {
            "Nothing it did was recorded here. A trace is kept while the session is open, not in the transcript."
        }));
    }
    col.into_any_element()
}
