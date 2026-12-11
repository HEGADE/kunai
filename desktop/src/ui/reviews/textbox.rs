// A small editable text box for the Reviews screen: the pull-request filter
// and rewriting a finding's title and body before it is posted. Built the way
// the composer's field is (GPUI's EntityInputHandler, so IME composition
// works), wrapping, one line or several. The composer keeps its field private
// and its own; this is the same technique for a different job, kept in this
// area so the two can change independently.

use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, ElementId, ElementInputHandler, Entity, EntityInputHandler,
    EventEmitter, FocusHandle, Focusable, Font, GlobalElementId, Hsla, IntoElement, KeyBinding, LayoutId, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, Render, SharedString, Size, Style, TextRun,
    UTF16Selection, Window, WrappedLine, actions, div, fill, font, hsla, point, prelude::*, px, relative, size,
};
use std::ops::Range;
use std::sync::Once;
use unicode_segmentation::UnicodeSegmentation;

actions!(
    kunai_textbox,
    [Backspace, Delete, Left, Right, Up, Down, SelectLeft, SelectRight, SelectAll, Home, End, Paste, Cut, Copy, Enter, Newline, Cancel]
);

const CONTEXT: &str = "KunaiTextBox";

pub fn bind_keys(cx: &mut App) {
    static ONCE: Once = Once::new();
    let mut first = false;
    ONCE.call_once(|| first = true);
    if !first {
        return;
    }
    let c = Some(CONTEXT);
    let mac = cfg!(target_os = "macos");
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, c),
        KeyBinding::new("delete", Delete, c),
        KeyBinding::new("left", Left, c),
        KeyBinding::new("right", Right, c),
        KeyBinding::new("up", Up, c),
        KeyBinding::new("down", Down, c),
        KeyBinding::new("shift-left", SelectLeft, c),
        KeyBinding::new("shift-right", SelectRight, c),
        KeyBinding::new("home", Home, c),
        KeyBinding::new("end", End, c),
        KeyBinding::new("enter", Enter, c),
        KeyBinding::new("shift-enter", Newline, c),
        KeyBinding::new("escape", Cancel, c),
        KeyBinding::new(if mac { "cmd-a" } else { "ctrl-a" }, SelectAll, c),
        KeyBinding::new(if mac { "cmd-c" } else { "ctrl-c" }, Copy, c),
        KeyBinding::new(if mac { "cmd-x" } else { "ctrl-x" }, Cut, c),
        KeyBinding::new(if mac { "cmd-v" } else { "ctrl-v" }, Paste, c),
    ]);
}

pub enum TextBoxEvent {
    Changed,
    /// Enter in a one-line box.
    Submit,
    Cancel,
}

pub struct TextBox {
    focus: FocusHandle,
    pub content: String,
    selected: Range<usize>,
    reversed: bool,
    marked: Option<Range<usize>>,
    selecting: bool,
    placeholder: SharedString,
    /// Several lines: Enter is a new line. One line: Enter submits.
    multiline: bool,
    size: f32,
    mono: bool,
    lines: Vec<(WrappedLine, usize)>,
    first_row: Vec<usize>,
    rows: usize,
    bounds: Option<Bounds<Pixels>>,
}

impl EventEmitter<TextBoxEvent> for TextBox {}

impl TextBox {
    pub fn new(placeholder: &'static str, multiline: bool, cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            content: String::new(),
            selected: 0..0,
            reversed: false,
            marked: None,
            selecting: false,
            placeholder: placeholder.into(),
            multiline,
            size: 13.5,
            mono: false,
            lines: Vec::new(),
            first_row: Vec::new(),
            rows: 0,
            bounds: None,
        }
    }

    pub fn with_size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.content = text.to_string();
        self.selected = self.content.len()..self.content.len();
        self.marked = None;
        cx.notify();
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.focus, cx);
    }

    pub fn is_focused(&self, window: &Window) -> bool {
        self.focus.is_focused(window)
    }

    fn line_height(&self) -> Pixels {
        px((self.size * 1.5).round())
    }

    fn cursor(&self) -> usize {
        if self.reversed { self.selected.start } else { self.selected.end }
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        cx.emit(TextBoxEvent::Changed);
        cx.notify();
    }

    fn move_to(&mut self, o: usize, cx: &mut Context<Self>) {
        let o = o.min(self.content.len());
        self.selected = o..o;
        self.reversed = false;
        cx.notify();
    }

    fn select_to(&mut self, o: usize, cx: &mut Context<Self>) {
        let o = o.min(self.content.len());
        if self.reversed { self.selected.start = o } else { self.selected.end = o }
        if self.selected.end < self.selected.start {
            self.reversed = !self.reversed;
            self.selected = self.selected.end..self.selected.start;
        }
        cx.notify();
    }

    fn prev_boundary(&self, o: usize) -> usize {
        self.content.grapheme_indices(true).rev().find_map(|(i, _)| (i < o).then_some(i)).unwrap_or(0)
    }

    fn next_boundary(&self, o: usize) -> usize {
        self.content.grapheme_indices(true).find_map(|(i, _)| (i > o).then_some(i)).unwrap_or(self.content.len())
    }

    fn insert(&mut self, text: &str, cx: &mut Context<Self>) {
        let range = self.marked.clone().unwrap_or(self.selected.clone());
        self.content.replace_range(range.clone(), text);
        let o = range.start + text.len();
        self.selected = o..o;
        self.reversed = false;
        self.marked = None;
        self.changed(cx);
    }

    fn backspace(&mut self, _: &Backspace, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_empty() {
            let p = self.prev_boundary(self.cursor());
            self.select_to(p, cx);
        }
        self.insert("", cx);
    }

    fn delete(&mut self, _: &Delete, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_empty() {
            let n = self.next_boundary(self.cursor());
            self.select_to(n, cx);
        }
        self.insert("", cx);
    }

    fn left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<Self>) {
        let to = if self.selected.is_empty() { self.prev_boundary(self.cursor()) } else { self.selected.start };
        self.move_to(to, cx);
    }

    fn right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<Self>) {
        let to = if self.selected.is_empty() { self.next_boundary(self.cursor()) } else { self.selected.end };
        self.move_to(to, cx);
    }

    fn vertical(&self, dir: i32) -> usize {
        let c = self.cursor();
        let lh = self.line_height();
        let p = self.position(c);
        let row = (p.y / lh).round() as i64 + dir as i64;
        if row < 0 {
            return 0;
        }
        if row as usize >= self.rows {
            return self.content.len();
        }
        self.index_for(point(p.x, lh * row as f32 + lh / 2.))
    }

    fn up(&mut self, _: &Up, _: &mut Window, cx: &mut Context<Self>) {
        let to = self.vertical(-1);
        self.move_to(to, cx);
    }

    fn down(&mut self, _: &Down, _: &mut Window, cx: &mut Context<Self>) {
        let to = self.vertical(1);
        self.move_to(to, cx);
    }

    fn select_left(&mut self, _: &SelectLeft, _: &mut Window, cx: &mut Context<Self>) {
        let to = self.prev_boundary(self.cursor());
        self.select_to(to, cx);
    }

    fn select_right(&mut self, _: &SelectRight, _: &mut Window, cx: &mut Context<Self>) {
        let to = self.next_boundary(self.cursor());
        self.select_to(to, cx);
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.selected = 0..self.content.len();
        self.reversed = false;
        cx.notify();
    }

    fn home(&mut self, _: &Home, _: &mut Window, cx: &mut Context<Self>) {
        let c = self.cursor();
        let to = self.content[..c].rfind('\n').map(|i| i + 1).unwrap_or(0);
        self.move_to(to, cx);
    }

    fn end(&mut self, _: &End, _: &mut Window, cx: &mut Context<Self>) {
        let c = self.cursor();
        let to = self.content[c..].find('\n').map(|i| c + i).unwrap_or(self.content.len());
        self.move_to(to, cx);
    }

    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
            let text = text.replace("\r\n", "\n");
            let text = if self.multiline { text } else { text.replace('\n', " ") };
            self.insert(&text, cx);
        }
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selected.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(self.content[self.selected.clone()].to_string()));
        }
    }

    fn cut(&mut self, _: &Cut, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selected.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(self.content[self.selected.clone()].to_string()));
            self.insert("", cx);
        }
    }

    fn enter(&mut self, _: &Enter, _: &mut Window, cx: &mut Context<Self>) {
        if self.marked.is_some() {
            return;
        }
        if self.multiline {
            self.insert("\n", cx);
        } else {
            cx.emit(TextBoxEvent::Submit);
        }
    }

    fn newline(&mut self, _: &Newline, _: &mut Window, cx: &mut Context<Self>) {
        if self.multiline {
            self.insert("\n", cx);
        }
    }

    fn cancel(&mut self, _: &Cancel, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(TextBoxEvent::Cancel);
    }

    fn position(&self, offset: usize) -> Point<Pixels> {
        let lh = self.line_height();
        let i = match self.lines.binary_search_by(|(_, s)| s.cmp(&offset)) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        };
        let Some((line, start)) = self.lines.get(i) else { return point(px(0.), px(0.)) };
        let local = offset.saturating_sub(*start).min(line.len());
        let p = line.position_for_index(local, lh).unwrap_or_default();
        point(p.x, p.y + lh * self.first_row[i] as f32)
    }

    fn index_for(&self, p: Point<Pixels>) -> usize {
        let lh = self.line_height();
        if p.y < px(0.) {
            return 0;
        }
        let row = (p.y / lh).floor() as usize;
        let i = match self.first_row.binary_search(&row) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        };
        let Some((line, start)) = self.lines.get(i) else { return self.content.len() };
        let rows_in = self.first_row.get(i + 1).copied().unwrap_or(self.rows) - self.first_row[i];
        let local_row = (row - self.first_row[i]).min(rows_in.saturating_sub(1));
        let local = point(p.x.max(px(0.)), lh * local_row as f32 + lh / 2.);
        let ix = match line.closest_index_for_position(local, lh) {
            Ok(ix) | Err(ix) => ix,
        };
        (start + ix.min(line.len())).min(self.content.len())
    }

    fn index_for_screen(&self, p: Point<Pixels>) -> usize {
        match self.bounds {
            Some(b) => self.index_for(p - b.origin),
            None => 0,
        }
    }

    fn on_mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.selecting = true;
        let ix = self.index_for_screen(ev.position);
        if ev.modifiers.shift { self.select_to(ix, cx) } else { self.move_to(ix, cx) }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.selecting = false;
    }

    fn on_mouse_move(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.selecting {
            let ix = self.index_for_screen(ev.position);
            self.select_to(ix, cx);
        }
    }

    fn utf8(&self, o16: usize) -> usize {
        let (mut u8, mut u16) = (0, 0);
        for ch in self.content.chars() {
            if u16 >= o16 {
                break;
            }
            u16 += ch.len_utf16();
            u8 += ch.len_utf8();
        }
        u8
    }

    fn utf16(&self, o8: usize) -> usize {
        let (mut u8, mut u16) = (0, 0);
        for ch in self.content.chars() {
            if u8 >= o8 {
                break;
            }
            u8 += ch.len_utf8();
            u16 += ch.len_utf16();
        }
        u16
    }

    fn range8(&self, r: &Range<usize>) -> Range<usize> {
        self.utf8(r.start)..self.utf8(r.end)
    }

    fn range16(&self, r: &Range<usize>) -> Range<usize> {
        self.utf16(r.start)..self.utf16(r.end)
    }
}

impl Focusable for TextBox {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl EntityInputHandler for TextBox {
    fn text_for_range(&mut self, r: Range<usize>, actual: &mut Option<Range<usize>>, _: &mut Window, _: &mut Context<Self>) -> Option<String> {
        let range = self.range8(&r);
        actual.replace(self.range16(&range));
        Some(self.content[range].to_string())
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: self.range16(&self.selected), reversed: self.reversed })
    }

    fn set_selected_text_range(&mut self, r: Range<usize>, _: &mut Window, cx: &mut Context<Self>) {
        self.selected = self.range8(&r);
        self.reversed = false;
        cx.notify();
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.content.encode_utf16().count())
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|r| self.range16(r))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify();
    }

    fn replace_text_in_range(&mut self, r: Option<Range<usize>>, text: &str, _: &mut Window, cx: &mut Context<Self>) {
        // Enter arrives as text when no binding claims it; the bindings
        // decide what Enter means here.
        if text == "\n" || text == "\r" {
            return;
        }
        let range = r.as_ref().map(|r| self.range8(r)).or(self.marked.clone()).unwrap_or(self.selected.clone());
        self.content.replace_range(range.clone(), text);
        let o = range.start + text.len();
        self.selected = o..o;
        self.reversed = false;
        self.marked = None;
        self.changed(cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        sel: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = r.as_ref().map(|r| self.range8(r)).or(self.marked.clone()).unwrap_or(self.selected.clone());
        self.content.replace_range(range.clone(), text);
        self.marked = if text.is_empty() { None } else { Some(range.start..range.start + text.len()) };
        let start16 = self.utf16(range.start);
        let len16 = text.encode_utf16().count();
        self.selected = sel
            .map(|s| self.range8(&(start16 + s.start.min(len16)..start16 + s.end.min(len16))))
            .unwrap_or_else(|| range.start + text.len()..range.start + text.len());
        self.reversed = false;
        self.changed(cx);
    }

    fn bounds_for_range(&mut self, r: Range<usize>, _: Bounds<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        let range = self.range8(&r);
        let origin = self.bounds?.origin;
        let a = self.position(range.start);
        Some(Bounds::new(origin + a, size(px(2.), self.line_height())))
    }

    fn character_index_for_point(&mut self, p: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.utf16(self.index_for_screen(p)))
    }
}

impl Render for TextBox {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        bind_keys(cx);
        let t = crate::theme::calm();
        div()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            // The menu bar's Edit items.
            .on_action(cx.listener(|this, _: &crate::menus::Cut, w, cx| this.cut(&Cut, w, cx)))
            .on_action(cx.listener(|this, _: &crate::menus::Copy, w, cx| this.copy(&Copy, w, cx)))
            .on_action(cx.listener(|this, _: &crate::menus::Paste, w, cx| this.paste(&Paste, w, cx)))
            .on_action(cx.listener(|this, _: &crate::menus::SelectAll, w, cx| this.select_all(&SelectAll, w, cx)))
            .on_action(cx.listener(Self::enter))
            .on_action(cx.listener(Self::newline))
            .on_action(cx.listener(Self::cancel))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .w_full()
            .px(px(10.))
            .py(px(6.))
            .rounded(px(9.))
            .border_1()
            .border_color(if self.focus.is_focused(_window) { t.line_strong } else { t.line })
            .bg(t.box_bg)
            .text_size(px(self.size))
            .child(TextElement { input: cx.entity() })
    }
}

struct TextElement {
    input: Entity<TextBox>,
}

fn shape_lines(text: &str, f: &Font, color: Hsla, size: Pixels, width: Option<Pixels>, window: &Window) -> (Vec<(WrappedLine, usize)>, Vec<usize>, usize) {
    let mut lines = Vec::new();
    let mut first = Vec::new();
    let mut rows = 0;
    let mut start = 0;
    for piece in text.split('\n') {
        let run = TextRun { len: piece.len(), font: f.clone(), color, background_color: None, underline: None, strikethrough: None };
        let shaped = window
            .text_system()
            .shape_text(SharedString::from(piece.to_string()), size, &[run], width, None)
            .ok()
            .and_then(|mut v| if v.is_empty() { None } else { Some(v.remove(0)) })
            .unwrap_or_default();
        first.push(rows);
        rows += shaped.wrap_boundaries().len() + 1;
        lines.push((shaped, start));
        start += piece.len() + 1;
    }
    (lines, first, rows)
}

pub struct TextPrepaint {
    lines: Vec<(WrappedLine, usize)>,
    first_row: Vec<usize>,
    rows: usize,
    quads: Vec<PaintQuad>,
    cursor: Option<PaintQuad>,
}

impl Element for TextElement {
    type RequestLayoutState = ();
    type PrepaintState = TextPrepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&gpui::InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        let b = self.input.read(cx);
        let text = if b.content.is_empty() { b.placeholder.to_string() } else { b.content.clone() };
        let (fs, lh, mono) = (px(b.size), b.line_height(), b.mono);
        let f = font(if mono { crate::theme::MONO } else { crate::theme::SANS });
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        let id = window.request_measured_layout(style, move |known: Size<Option<Pixels>>, avail, window, _| {
            let width = known.width.or(match avail.width {
                gpui::AvailableSpace::Definite(w) => Some(w),
                _ => None,
            });
            let (_, _, rows) = shape_lines(&text, &f, hsla(0., 0., 0., 1.), fs, width, window);
            size(width.unwrap_or(px(0.)), lh * rows.max(1) as f32)
        });
        (id, ())
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&gpui::InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) -> TextPrepaint {
        let t = crate::theme::calm();
        let b = self.input.read(cx);
        let empty = b.content.is_empty();
        let (text, color): (String, Hsla) = if empty { (b.placeholder.to_string(), t.text3.into()) } else { (b.content.clone(), t.text.into()) };
        let f = font(if b.mono { crate::theme::MONO } else { crate::theme::SANS });
        let lh = b.line_height();
        let (lines, first_row, rows) = shape_lines(&text, &f, color, px(b.size), Some(bounds.size.width), window);
        let pos = |o: usize| {
            let i = match lines.binary_search_by(|(_, s)| s.cmp(&o)) {
                Ok(i) => i,
                Err(i) => i.saturating_sub(1),
            };
            let (line, start) = &lines[i];
            let p = line.position_for_index(o.saturating_sub(*start).min(line.len()), lh).unwrap_or_default();
            point(p.x, p.y + lh * first_row[i] as f32)
        };
        let mut quads = Vec::new();
        let sel = b.selected.clone();
        let sel_color = hsla(217. / 360., 0.7, 0.55, 0.22);
        if !empty && !sel.is_empty() {
            let (a, z) = (pos(sel.start), pos(sel.end));
            let o = bounds.origin;
            let rect = |x0: Pixels, x1: Pixels, y: Pixels| fill(Bounds::from_corners(o + point(x0, y), o + point(x1.max(x0 + px(3.)), y + lh)), sel_color);
            if a.y == z.y {
                quads.push(rect(a.x, z.x, a.y));
            } else {
                quads.push(rect(a.x, bounds.size.width, a.y));
                let mut y = a.y + lh;
                while y < z.y {
                    quads.push(rect(px(0.), bounds.size.width, y));
                    y += lh;
                }
                quads.push(rect(px(0.), z.x, z.y));
            }
        }
        let c = if empty { point(px(0.), px(0.)) } else { pos(b.cursor()) };
        let cursor = (sel.is_empty() || empty).then(|| fill(Bounds::new(bounds.origin + point(c.x, c.y + px(3.)), size(px(1.5), lh - px(6.))), t.text));
        TextPrepaint { lines, first_row, rows, quads, cursor }
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&gpui::InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), p: &mut TextPrepaint, window: &mut Window, cx: &mut App) {
        let focus = self.input.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.input.clone()), cx);
        let lh = self.input.read(cx).line_height();
        for q in p.quads.drain(..) {
            window.paint_quad(q);
        }
        for (i, (line, _)) in p.lines.iter().enumerate() {
            line.paint(bounds.origin + point(px(0.), lh * p.first_row[i] as f32), lh, gpui::TextAlign::Left, None, window, cx).ok();
        }
        if focus.is_focused(window)
            && let Some(c) = p.cursor.take()
        {
            window.paint_quad(c);
        }
        let (lines, first_row, rows) = (std::mem::take(&mut p.lines), std::mem::take(&mut p.first_row), p.rows);
        self.input.update(cx, |b, _| {
            b.lines = lines;
            b.first_row = first_row;
            b.rows = rows;
            b.bounds = Some(bounds);
        });
    }
}
