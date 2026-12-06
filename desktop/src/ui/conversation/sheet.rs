// Pictures in the conversation, saving them, and the sheet that shows a
// picture or a whole file change over the conversation.

use super::*;

impl ConversationView {
    /// Copy buttons inside rendered markdown (code blocks).
    pub(super) fn copy_renderer(&self, cx: &mut Context<Self>) -> impl Fn(ElementId, String) -> AnyElement + 'static {
        let weak = cx.entity().downgrade();
        let copied = self.copied.clone();
        move |id: ElementId, text: String| {
            let key = format!("{id:?}");
            let done = copied.as_ref().is_some_and(|(c, at)| *c == key && at.elapsed() < Duration::from_millis(1200));
            let t = theme::calm();
            let weak = weak.clone();
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(5.))
                .h(px(24.))
                .px(px(8.))
                .rounded(px(7.))
                .text_size(px(12.))
                .text_color(if done { t.ok } else { t.text3 })
                .cursor_pointer()
                .hover(|s| s.bg(theme::calm().line).text_color(theme::calm().text))
                .child(parts::ic_answer(if done { "check" } else { "copy" }, 13., if done { t.ok } else { t.text3 }))
                .child(if done { "Copied" } else { "Copy" })
                .on_click(move |_, _, cx: &mut App| {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                    let key = key.clone();
                    let _ = weak.update(cx, |this, cx| this.mark_copied(key, cx));
                })
                .into_any_element()
        }
    }

    /// Pictures inside rendered markdown, loaded through the session.
    pub(super) fn pic_renderer(&mut self, blocks: &[MdBlock], window: &mut Window, cx: &mut Context<Self>) -> impl Fn(&str, &str) -> AnyElement + 'static {
        // The reply's pictures are drawn first (that needs the view); the
        // closure the markdown renderer calls only hands them over.
        let frames: Rc<RefCell<HashMap<String, AnyElement>>> = Rc::default();
        for (src, alt) in media::image_srcs(blocks) {
            let el = self.picture(&src, if alt.is_empty() { &src } else { &alt }, false, window, cx);
            frames.borrow_mut().insert(src, el);
        }
        move |src: &str, _alt: &str| frames.borrow_mut().remove(src).unwrap_or_else(|| div().into_any_element())
    }

    /// A picture in the conversation: loading, drawn (click for full size,
    /// with Save), or a frame that says why it could not be shown.
    pub(super) fn picture(&mut self, src: &str, caption: &str, tool: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (server, id) = (self.conversation.server.clone(), self.conversation.id.clone());
        let state = self.pics.get(src, server, id, cx);
        let t = theme::calm();
        let name = media::file_name(src);
        let open = cx.listener({
            let src = src.to_string();
            let name = name.clone();
            move |this, _, _, cx| {
                this.sheet = Some(Sheet::Image { src: src.clone(), name: name.clone() });
                cx.notify();
            }
        });
        media::frame(&state, src, caption, &name, tool, &t, window, cx, open)
    }

    pub(super) fn save_image(&mut self, src: String, name: String, cx: &mut Context<Self>) {
        let Some(bytes) = self.pics.bytes(&src) else { return };
        let dir = media::downloads_dir();
        let prompt = cx.prompt_for_new_path(&dir, Some(&name));
        cx.spawn(async move |this, cx| {
            let chosen = prompt.await;
            // No dialog on this system (a headless box, no portal): save to
            // Downloads rather than do nothing.
            let path = match chosen {
                Ok(Ok(Some(p))) => p,
                Ok(Ok(None)) => return,
                _ => media::free_path(&dir, &name),
            };
            let res = cx.background_spawn({
                let path = path.clone();
                async move { std::fs::create_dir_all(path.parent().unwrap_or(&dir)).and_then(|_| std::fs::write(&path, &bytes[..])) }
            })
            .await;
            let _ = this.update(cx, |_, cx| match res {
                Ok(()) => cx.emit(ConversationEvent::Notice("Saved".into(), Some(path.display().to_string()))),
                Err(e) => cx.emit(ConversationEvent::Error(format!("Could not save {name}"), Some(e.to_string()))),
            });
        })
        .detach();
    }

    pub(super) fn render_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = theme::calm();
        let sheet = self.sheet.as_ref()?;
        let close = |id: &'static str| {
            div()
                .id(id)
                .size(px(30.))
                .rounded(px(8.))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|s| s.bg(theme::calm().sunk))
                .child(ic("x", 16., theme::calm().text2))
        };
        let (title, body, extra): (AnyElement, AnyElement, Option<AnyElement>) = match sheet {
            Sheet::File(d) => {
                let d = d.clone();
                let lines = Arc::new(d.lines.clone());
                let copy_text: String = d
                    .lines
                    .iter()
                    .map(|l| {
                        let m = match l.kind {
                            crate::model::DiffKind::Added => '+',
                            crate::model::DiffKind::Removed => '-',
                            crate::model::DiffKind::Context => ' ',
                        };
                        format!("{m}{}\n", l.text)
                    })
                    .collect();
                let copied = self.just_copied("sheet-copy");
                let n = lines.len();
                let body = uniform_list("sheet-lines", n, move |range, _window, _cx| {
                    let t = theme::calm();
                    range.map(|i| tools::diff_rows(&lines[i..i + 1], 1, &t)).collect::<Vec<_>>()
                })
                .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
                .flex_1()
                .into_any_element();
                let copy = div()
                    .id("sheet-copy")
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .h(px(30.))
                    .px(px(10.))
                    .rounded(px(8.))
                    .text_size(px(13.))
                    .text_color(if copied { t.ok } else { t.text2 })
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::calm().sunk))
                    .child(parts::ic_answer(if copied { "check" } else { "copy" }, 15., if copied { t.ok } else { t.text2 }))
                    .child(if copied { "Copied" } else { "Copy diff" })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copy_text.clone()));
                        this.mark_copied("sheet-copy".into(), cx);
                    }))
                    .into_any_element();
                (
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .min_w_0()
                        .child(ic("pencil-simple-line", 16., t.text2))
                        .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().font_family(theme::MONO).text_size(px(13.)).text_color(t.text).child(SharedString::from(d.path.clone())))
                        .child(div().flex_none().text_size(px(12.5)).text_color(t.ok).font_weight(FontWeight::MEDIUM).child(format!("+{}", d.added)))
                        .child(div().flex_none().text_size(px(12.5)).text_color(t.del).child(format!("\u{2212}{}", d.removed)))
                        .into_any_element(),
                    body,
                    Some(copy),
                )
            }
            Sheet::Image { src, name } => {
                let (src, name) = (src.clone(), name.clone());
                let (server, id) = (self.conversation.server.clone(), self.conversation.id.clone());
                let state = self.pics.get(&src, server, id, cx);
                let body = media::full(&state, window, cx);
                let save = div()
                    .id("sheet-save")
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .h(px(30.))
                    .px(px(10.))
                    .rounded(px(8.))
                    .text_size(px(13.))
                    .text_color(t.text2)
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::calm().sunk))
                    .child(ic("download-simple", 15., t.text2))
                    .child("Save")
                    .on_click(cx.listener({
                        let (src, name) = (src.clone(), name.clone());
                        move |this, _, _, cx| this.save_image(src.clone(), name.clone(), cx)
                    }))
                    .into_any_element();
                (
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .min_w_0()
                        .child(ic("image", 16., t.text2))
                        .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().font_family(theme::MONO).text_size(px(13.)).text_color(t.text).child(SharedString::from(src)))
                        .into_any_element(),
                    body,
                    Some(save),
                )
            }
        };
        Some(
            div()
                .id("sheet")
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(gpui::hsla(40. / 360., 0.15, 0.12, 0.28))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.sheet = None;
                    cx.notify();
                }))
                .child(
                    div()
                        .id("sheet-panel")
                        .w(px(980.))
                        .max_w(gpui::relative(0.92))
                        .h(gpui::relative(0.88))
                        .flex()
                        .flex_col()
                        .rounded(px(14.))
                        .border_1()
                        .border_color(t.line)
                        .bg(t.box_bg)
                        .shadow_lg()
                        .overflow_hidden()
                        // A click inside the panel is not a click on the scrim.
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .h(px(48.))
                                .pl(px(16.))
                                .pr(px(8.))
                                .border_b_1()
                                .border_color(t.line)
                                .child(div().flex_1().min_w_0().child(title))
                                .children(extra)
                                .child(close("sheet-close").on_click(cx.listener(|this, _, _, cx| {
                                    this.sheet = None;
                                    cx.notify();
                                }))),
                        )
                        .child(div().flex_1().min_h_0().flex().flex_col().bg(t.canvas).child(body)),
                )
                .into_any_element(),
        )
    }
}
