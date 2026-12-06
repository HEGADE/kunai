// The text field's line: the platform's text input (EntityInputHandler, so IME
// composition and dictation reach the field) and the element that shapes and
// paints one scrolled line with its selection and cursor.

use super::TextInput;
use crate::theme;
use gpui::{
    App, Bounds, ContentMask, Context, ElementId, ElementInputHandler, Entity, EntityInputHandler, GlobalElementId,
    LayoutId, PaintQuad, Pixels, Point, ShapedLine, SharedString, Style, TextRun, UTF16Selection, UnderlineStyle,
    Window, fill, point, prelude::*, px, relative, size,
};
use std::ops::Range;

impl TextInput {
    fn utf16_to(&self, offset: usize) -> usize {
        let (mut u8o, mut u16o) = (0, 0);
        for ch in self.content.chars() {
            if u16o >= offset {
                break;
            }
            u16o += ch.len_utf16();
            u8o += ch.len_utf8();
        }
        u8o
    }

    fn to_utf16(&self, offset: usize) -> usize {
        let (mut u16o, mut u8o) = (0, 0);
        for ch in self.content.chars() {
            if u8o >= offset {
                break;
            }
            u8o += ch.len_utf8();
            u16o += ch.len_utf16();
        }
        u16o
    }

    fn range_to_utf16(&self, r: &Range<usize>) -> Range<usize> {
        self.to_utf16(r.start)..self.to_utf16(r.end)
    }

    fn range_from_utf16(&self, r: &Range<usize>) -> Range<usize> {
        self.utf16_to(r.start)..self.utf16_to(r.end)
    }
}

impl EntityInputHandler for TextInput {
    fn text_for_range(&mut self, r: Range<usize>, actual: &mut Option<Range<usize>>, _: &mut Window, _: &mut Context<Self>) -> Option<String> {
        let range = self.range_from_utf16(&r);
        actual.replace(self.range_to_utf16(&range));
        Some(self.content[range].to_string())
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: self.range_to_utf16(&self.selected), reversed: self.reversed })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|r| self.range_to_utf16(r))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify();
    }

    fn replace_text_in_range(&mut self, r: Option<Range<usize>>, text: &str, _: &mut Window, cx: &mut Context<Self>) {
        // Enter arrives as text when no binding claims it; one line has no use
        // for it, and a kept break only ever comes from a paste.
        if text == "\n" || text == "\r" {
            return;
        }
        let range = r.as_ref().map(|r| self.range_from_utf16(r)).or(self.marked.clone()).unwrap_or(self.selected.clone());
        self.replace(range, text, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        sel: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.disabled {
            return;
        }
        let range = r.as_ref().map(|r| self.range_from_utf16(r)).or(self.marked.clone()).unwrap_or(self.selected.clone());
        self.content = format!("{}{}{}", &self.content[..range.start], text, &self.content[range.end..]);
        self.marked = (!text.is_empty()).then(|| range.start..range.start + text.len());
        let start16 = self.to_utf16(range.start);
        let len16 = text.encode_utf16().count();
        self.selected = sel
            .map(|s| self.range_from_utf16(&(start16 + s.start.min(len16)..start16 + s.end.min(len16))))
            .unwrap_or(range.start + text.len()..range.start + text.len());
        self.reversed = false;
        self.edited(cx);
    }

    fn bounds_for_range(&mut self, r: Range<usize>, b: Bounds<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        let line = self.layout.as_ref()?;
        let range = self.range_from_utf16(&r);
        let (a, z) = (self.display_offset(range.start), self.display_offset(range.end));
        Some(Bounds::from_corners(
            point(b.left() + line.x_for_index(a) - self.scroll_x, b.top()),
            point(b.left() + line.x_for_index(z) - self.scroll_x, b.bottom()),
        ))
    }

    fn character_index_for_point(&mut self, p: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.to_utf16(self.index_for(p)))
    }
}

pub(super) struct LineElement {
    pub input: Entity<TextInput>,
}

pub(super) struct LinePrepaint {
    line: Option<ShapedLine>,
    cursor: Option<PaintQuad>,
    selection: Option<PaintQuad>,
    scroll: Pixels,
}

impl Element for LineElement {
    type RequestLayoutState = ();
    type PrepaintState = LinePrepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&gpui::InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> LinePrepaint {
        let input = self.input.read(cx);
        let style = window.text_style();
        let t = theme::calm();
        let empty = input.content.is_empty();
        let (text, color): (SharedString, gpui::Hsla) =
            if empty { (input.placeholder.clone(), input.placeholder_color.unwrap_or(t.text3).into()) } else { (input.display().into(), style.color) };
        let run = TextRun { len: text.len(), font: style.font(), color, background_color: None, underline: None, strikethrough: None };
        let runs = match input.marked.as_ref().filter(|_| !empty && !input.secret) {
            Some(m) => vec![
                TextRun { len: m.start, ..run.clone() },
                TextRun { len: m.end - m.start, underline: Some(UnderlineStyle { color: Some(color), thickness: px(1.), wavy: false }), ..run.clone() },
                TextRun { len: text.len() - m.end, ..run },
            ]
            .into_iter()
            .filter(|r| r.len > 0)
            .collect(),
            None => vec![run],
        };
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window.text_system().shape_line(text, font_size, &runs, None);

        // Scroll just enough to keep the cursor inside the field.
        let cursor_x = if empty { px(0.) } else { line.x_for_index(input.display_offset(input.cursor())) };
        let width = bounds.size.width;
        let mut scroll = input.scroll_x;
        if cursor_x - scroll > width - px(2.) {
            scroll = cursor_x - width + px(2.);
        }
        if cursor_x < scroll {
            scroll = cursor_x;
        }
        if empty {
            scroll = px(0.);
        }
        scroll = scroll.max(px(0.)).min((line.width - width + px(2.)).max(px(0.)));

        let (cursor, selection) = if empty || input.selected.is_empty() {
            (Some(fill(Bounds::new(point(bounds.left() + cursor_x - scroll, bounds.top()), size(px(1.5), bounds.size.height)), input.cursor_color.unwrap_or(t.text))), None)
        } else {
            let (a, z) = (line.x_for_index(input.display_offset(input.selected.start)), line.x_for_index(input.display_offset(input.selected.end)));
            let sel = Bounds::from_corners(point(bounds.left() + a - scroll, bounds.top()), point(bounds.left() + z - scroll, bounds.bottom()));
            (None, Some(fill(sel, t.run_soft)))
        };
        LinePrepaint { line: Some(line), cursor, selection, scroll }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        pre: &mut LinePrepaint,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = self.input.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.input.clone()), cx);
        let Some(line) = pre.line.take() else { return };
        let scroll = pre.scroll;
        // A field you are not in shows its text, not a selection left over
        // from set_text: a highlight there reads as something chosen.
        let focused = focus.is_focused(window);
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            if focused
                && let Some(sel) = pre.selection.take()
            {
                window.paint_quad(sel);
            }
            let _ = line.paint(point(bounds.left() - scroll, bounds.top()), window.line_height(), gpui::TextAlign::Left, None, window, cx);
            if focused
                && let Some(c) = pre.cursor.take()
            {
                window.paint_quad(c);
            }
        });
        let empty = self.input.read(cx).content.is_empty();
        self.input.update(cx, |input, _| {
            input.layout = (!empty).then_some(line);
            input.bounds = Some(bounds);
            input.scroll_x = scroll;
        });
    }
}
