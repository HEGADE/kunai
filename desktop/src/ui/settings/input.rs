// A one-line text field for Settings: a name, an address, a pasted code, a
// token, a PIN. Built on GPUI's EntityInputHandler (so IME composition and the
// platform's text input work) the way GPUI's own examples/input.rs is, sized
// to one row that scrolls sideways under a long value.
//
// Two settings need more than plain text. A secret (a bot token) is drawn as
// dots. And a private key is pasted with its line breaks, which must reach the
// server intact; they are kept in the value and drawn as spaces (one byte for
// one byte, so every offset stays the same).

use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, ElementId, ElementInputHandler, Entity, EntityInputHandler,
    EventEmitter, FocusHandle, Focusable, GlobalElementId, KeyBinding, LayoutId, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, ShapedLine, SharedString, Style, TextRun, UTF16Selection,
    UnderlineStyle, Window, actions, div, fill, point, prelude::*, px, relative, rgb, size,
};
use std::ops::Range;
use std::sync::Once;
use unicode_segmentation::UnicodeSegmentation;

use crate::theme;

actions!(
    kunai_settings_input,
    [Backspace, Delete, DeleteWordLeft, Left, Right, WordLeft, WordRight, SelectLeft, SelectRight, SelectAll, Home, End, SelectHome, SelectEnd, Paste, Cut, Copy, Submit]
);

const CONTEXT: &str = "KunaiSettingsInput";
const HEIGHT: f32 = 34.;
const TEXT: f32 = 13.5;

/// Binds the field's keys. Called on first render; safe to call again.
pub fn bind_keys(cx: &mut App) {
    static ONCE: Once = Once::new();
    let mut first = false;
    ONCE.call_once(|| first = true);
    if !first {
        return;
    }
    let c = Some(CONTEXT);
    let mut keys = vec![
        KeyBinding::new("backspace", Backspace, c),
        KeyBinding::new("delete", Delete, c),
        KeyBinding::new("left", Left, c),
        KeyBinding::new("right", Right, c),
        KeyBinding::new("shift-left", SelectLeft, c),
        KeyBinding::new("shift-right", SelectRight, c),
        KeyBinding::new("home", Home, c),
        KeyBinding::new("end", End, c),
        KeyBinding::new("shift-home", SelectHome, c),
        KeyBinding::new("shift-end", SelectEnd, c),
        KeyBinding::new("enter", Submit, c),
    ];
    if cfg!(target_os = "macos") {
        keys.extend([
            KeyBinding::new("cmd-a", SelectAll, c),
            KeyBinding::new("cmd-c", Copy, c),
            KeyBinding::new("cmd-x", Cut, c),
            KeyBinding::new("cmd-v", Paste, c),
            KeyBinding::new("alt-left", WordLeft, c),
            KeyBinding::new("alt-right", WordRight, c),
            KeyBinding::new("alt-backspace", DeleteWordLeft, c),
            KeyBinding::new("cmd-left", Home, c),
            KeyBinding::new("cmd-right", End, c),
            KeyBinding::new("cmd-backspace", DeleteWordLeft, c),
        ]);
    } else {
        keys.extend([
            KeyBinding::new("ctrl-a", SelectAll, c),
            KeyBinding::new("ctrl-c", Copy, c),
            KeyBinding::new("ctrl-x", Cut, c),
            KeyBinding::new("ctrl-v", Paste, c),
            KeyBinding::new("ctrl-left", WordLeft, c),
            KeyBinding::new("ctrl-right", WordRight, c),
            KeyBinding::new("ctrl-backspace", DeleteWordLeft, c),
        ]);
    }
    cx.bind_keys(keys);
}

pub enum InputEvent {
    /// Enter was pressed.
    Submit,
    /// The text changed.
    Changed,
}

pub struct TextInput {
    content: String,
    selected: Range<usize>,
    reversed: bool,
    marked: Option<Range<usize>>,
    selecting: bool,
    placeholder: SharedString,
    secret: bool,
    mono: bool,
    disabled: bool,
    /// Kept to the digits, for a PIN or a number.
    digits: bool,
    focus: FocusHandle,
    last_line: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    scroll_x: Pixels,
}

impl EventEmitter<InputEvent> for TextInput {}

impl TextInput {
    pub fn new(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        TextInput {
            content: String::new(),
            selected: 0..0,
            reversed: false,
            marked: None,
            selecting: false,
            placeholder: placeholder.into(),
            secret: false,
            mono: false,
            disabled: false,
            digits: false,
            focus: cx.focus_handle(),
            last_line: None,
            last_bounds: None,
            scroll_x: px(0.),
        }
    }

    pub fn secret(mut self) -> Self {
        self.secret = true;
        self.mono = true;
        self
    }

    pub fn mono(mut self) -> Self {
        self.mono = true;
        self
    }

    pub fn digits(mut self) -> Self {
        self.digits = true;
        self.mono = true;
        self
    }

    pub fn text(&self) -> &str {
        &self.content
    }

    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.content = text.to_string();
        let end = self.content.len();
        self.selected = end..end;
        self.marked = None;
        self.scroll_x = px(0.);
        cx.notify();
    }

    pub fn set_placeholder(&mut self, p: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.placeholder = p.into();
        cx.notify();
    }

    pub fn set_disabled(&mut self, disabled: bool, cx: &mut Context<Self>) {
        if self.disabled != disabled {
            self.disabled = disabled;
            cx.notify();
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.focus, cx);
    }

    fn cursor(&self) -> usize {
        if self.reversed { self.selected.start } else { self.selected.end }
    }

    fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.notify_text_input_changed(&self.focus);
        cx.emit(InputEvent::Changed);
        cx.notify();
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        let o = offset.min(self.content.len());
        self.selected = o..o;
        self.reversed = false;
        cx.notify();
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        let o = offset.min(self.content.len());
        if self.reversed {
            self.selected.start = o
        } else {
            self.selected.end = o
        }
        if self.selected.end < self.selected.start {
            self.reversed = !self.reversed;
            self.selected = self.selected.end..self.selected.start;
        }
        cx.notify();
    }

    fn prev_boundary(&self, offset: usize) -> usize {
        self.content.grapheme_indices(true).rev().find_map(|(i, _)| (i < offset).then_some(i)).unwrap_or(0)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.content.grapheme_indices(true).find_map(|(i, _)| (i > offset).then_some(i)).unwrap_or(self.content.len())
    }

    fn prev_word(&self, offset: usize) -> usize {
        let mut last = 0;
        for (i, w) in self.content.split_word_bound_indices() {
            if i >= offset {
                break;
            }
            if !w.trim().is_empty() {
                last = i;
            }
        }
        last
    }

    fn next_word(&self, offset: usize) -> usize {
        for (i, w) in self.content.split_word_bound_indices() {
            let end = i + w.len();
            if end > offset && !w.trim().is_empty() {
                return end;
            }
        }
        self.content.len()
    }

    /// Replaces `range` with `text` (filtered for a digits field).
    fn replace(&mut self, range: Range<usize>, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.disabled {
            return;
        }
        let text: String = if self.digits { text.chars().filter(|c| c.is_ascii_digit()).collect() } else { text.to_string() };
        let range = range.start.min(self.content.len())..range.end.min(self.content.len());
        self.content.replace_range(range.clone(), &text);
        let o = range.start + text.len();
        self.selected = o..o;
        self.reversed = false;
        self.marked = None;
        self.changed(window, cx);
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_empty() {
            let c = self.cursor();
            self.select_to(self.prev_boundary(c), cx);
        }
        self.replace(self.selected.clone(), "", window, cx);
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_empty() {
            let c = self.cursor();
            self.select_to(self.next_boundary(c), cx);
        }
        self.replace(self.selected.clone(), "", window, cx);
    }

    fn delete_word_left(&mut self, _: &DeleteWordLeft, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_empty() {
            let c = self.cursor();
            self.select_to(self.prev_word(c), cx);
        }
        self.replace(self.selected.clone(), "", window, cx);
    }

    fn left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<Self>) {
        let to = if self.selected.is_empty() { self.prev_boundary(self.cursor()) } else { self.selected.start };
        self.move_to(to, cx);
    }

    fn right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<Self>) {
        let to = if self.selected.is_empty() { self.next_boundary(self.cursor()) } else { self.selected.end };
        self.move_to(to, cx);
    }

    fn word_left(&mut self, _: &WordLeft, _: &mut Window, cx: &mut Context<Self>) {
        let to = self.prev_word(self.cursor());
        self.move_to(to, cx);
    }

    fn word_right(&mut self, _: &WordRight, _: &mut Window, cx: &mut Context<Self>) {
        let to = self.next_word(self.cursor());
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
        self.move_to(0, cx);
        self.select_to(self.content.len(), cx);
    }

    fn home(&mut self, _: &Home, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, cx);
    }

    fn end(&mut self, _: &End, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.content.len(), cx);
    }

    fn select_home(&mut self, _: &SelectHome, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(0, cx);
    }

    fn select_end(&mut self, _: &SelectEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.content.len(), cx);
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.replace(self.selected.clone(), &text.replace("\r\n", "\n"), window, cx);
        }
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selected.is_empty() && !self.secret {
            cx.write_to_clipboard(ClipboardItem::new_string(self.content[self.selected.clone()].to_string()));
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selected.is_empty() && !self.secret {
            cx.write_to_clipboard(ClipboardItem::new_string(self.content[self.selected.clone()].to_string()));
            self.replace(self.selected.clone(), "", window, cx);
        }
    }

    fn submit(&mut self, _: &Submit, _: &mut Window, cx: &mut Context<Self>) {
        if self.marked.is_none() {
            cx.emit(InputEvent::Submit);
        }
    }

    /// The text as drawn: dots for a secret, spaces for line breaks.
    fn display(&self) -> String {
        if self.secret {
            "\u{2022}".repeat(self.content.chars().count())
        } else {
            self.content.replace('\n', " ")
        }
    }

    /// A content offset as an offset into `display()`.
    fn to_display(&self, offset: usize) -> usize {
        if self.secret { self.content[..offset.min(self.content.len())].chars().count() * '\u{2022}'.len_utf8() } else { offset }
    }

    fn from_display(&self, offset: usize) -> usize {
        if !self.secret {
            return offset.min(self.content.len());
        }
        let n = offset / '\u{2022}'.len_utf8();
        self.content.char_indices().nth(n).map(|(i, _)| i).unwrap_or(self.content.len())
    }

    fn index_for_point(&self, p: Point<Pixels>) -> usize {
        let (Some(line), Some(bounds)) = (self.last_line.as_ref(), self.last_bounds) else { return self.content.len() };
        let x = p.x - bounds.left() + self.scroll_x;
        self.from_display(line.closest_index_for_x(x))
    }

    fn on_mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.selecting = true;
        window.focus(&self.focus, cx);
        let ix = self.index_for_point(ev.position);
        if ev.modifiers.shift {
            self.select_to(ix, cx);
        } else if ev.click_count >= 2 {
            self.move_to(0, cx);
            self.select_to(self.content.len(), cx);
        } else {
            self.move_to(ix, cx);
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.selecting = false;
    }

    fn on_mouse_move(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.selecting {
            let ix = self.index_for_point(ev.position);
            self.select_to(ix, cx);
        }
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        let (mut utf8, mut utf16) = (0, 0);
        for ch in self.content.chars() {
            if utf16 >= offset {
                break;
            }
            utf16 += ch.len_utf16();
            utf8 += ch.len_utf8();
        }
        utf8
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        let (mut utf8, mut utf16) = (0, 0);
        for ch in self.content.chars() {
            if utf8 >= offset {
                break;
            }
            utf8 += ch.len_utf8();
            utf16 += ch.len_utf16();
        }
        utf16
    }

    fn range_to_utf16(&self, r: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(r.start)..self.offset_to_utf16(r.end)
    }

    fn range_from_utf16(&self, r: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(r.start)..self.offset_from_utf16(r.end)
    }
}

impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl EntityInputHandler for TextInput {
    fn text_for_range(&mut self, range_utf16: Range<usize>, actual: &mut Option<Range<usize>>, _: &mut Window, _: &mut Context<Self>) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual.replace(self.range_to_utf16(&range));
        Some(self.content[range].to_string())
    }

    fn selected_text_range(&mut self, _ignore_disabled: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: self.range_to_utf16(&self.selected), reversed: self.reversed })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|r| self.range_to_utf16(r))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify();
    }

    fn replace_text_in_range(&mut self, range_utf16: Option<Range<usize>>, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        // Enter arrives as text when no binding claims it; one line has no use for it.
        if text == "\n" || text == "\r" {
            return;
        }
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or(self.marked.clone())
            .unwrap_or(self.selected.clone());
        self.replace(range, text, window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        text: &str,
        new_selected_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.disabled {
            return;
        }
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or(self.marked.clone())
            .unwrap_or(self.selected.clone());
        self.content.replace_range(range.clone(), text);
        self.marked = if text.is_empty() { None } else { Some(range.start..range.start + text.len()) };
        let start16 = self.offset_to_utf16(range.start);
        let len16 = text.encode_utf16().count();
        self.selected = new_selected_utf16
            .map(|s| self.range_from_utf16(&(start16 + s.start.min(len16)..start16 + s.end.min(len16))))
            .unwrap_or_else(|| range.start + text.len()..range.start + text.len());
        self.reversed = false;
        self.changed(window, cx);
    }

    fn bounds_for_range(&mut self, range_utf16: Range<usize>, bounds: Bounds<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        let line = self.last_line.as_ref()?;
        let range = self.range_from_utf16(&range_utf16);
        let (a, b) = (self.to_display(range.start), self.to_display(range.end));
        Some(Bounds::from_corners(
            point(bounds.left() + line.x_for_index(a) - self.scroll_x, bounds.top()),
            point(bounds.left() + line.x_for_index(b) - self.scroll_x, bounds.bottom()),
        ))
    }

    fn character_index_for_point(&mut self, p: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        let ix = self.index_for_point(p);
        Some(self.offset_to_utf16(ix))
    }
}

struct LineElement {
    input: Entity<TextInput>,
}

struct LinePrepaint {
    line: Option<ShapedLine>,
    quads: Vec<PaintQuad>,
    cursor: Option<PaintQuad>,
    scroll: Pixels,
}

impl IntoElement for LineElement {
    type Element = Self;
    fn into_element(self) -> Self::Element {
        self
    }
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
        style.size.height = px(TEXT * 1.4).into();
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
        let t = theme::calm();
        let input = self.input.read(cx);
        let empty = input.content.is_empty();
        let (text, color) = if empty { (input.placeholder.to_string(), t.text3) } else { (input.display(), if input.disabled { t.text3 } else { t.text }) };
        let style = window.text_style();
        let mut font = style.font();
        if input.mono {
            font.family = theme::MONO.into();
        }
        let base = TextRun { len: text.len(), font, color: color.into(), background_color: None, underline: None, strikethrough: None };
        let runs = match input.marked.as_ref().filter(|_| !empty && !input.secret) {
            Some(m) => [
                TextRun { len: m.start, ..base.clone() },
                TextRun { len: m.end - m.start, underline: Some(UnderlineStyle { color: Some(color.into()), thickness: px(1.), wavy: false }), ..base.clone() },
                TextRun { len: text.len() - m.end, ..base },
            ]
            .into_iter()
            .filter(|r| r.len > 0)
            .collect(),
            None => vec![base],
        };
        let line = window.text_system().shape_line(text.into(), px(TEXT), &runs, None);

        // Keep the cursor inside the box.
        let cursor = if empty { 0 } else { input.to_display(input.cursor()) };
        let cx_ = line.x_for_index(cursor);
        let width = bounds.size.width;
        let mut scroll = input.scroll_x;
        if cx_ - scroll > width - px(2.) {
            scroll = cx_ - width + px(2.);
        }
        if cx_ < scroll {
            scroll = cx_;
        }
        scroll = scroll.max(px(0.)).min((line.width - width + px(2.)).max(px(0.)));

        let mut quads = Vec::new();
        let sel = input.selected.clone();
        if !empty && !sel.is_empty() {
            let (a, b) = (line.x_for_index(input.to_display(sel.start)), line.x_for_index(input.to_display(sel.end)));
            quads.push(fill(
                Bounds::from_corners(point(bounds.left() + a - scroll, bounds.top()), point(bounds.left() + b - scroll, bounds.bottom())),
                t.run_soft,
            ));
        }
        let cursor = sel
            .is_empty()
            .then(|| fill(Bounds::new(point(bounds.left() + cx_ - scroll, bounds.top() + px(1.)), size(px(1.5), bounds.size.height - px(2.))), t.text));
        LinePrepaint { line: Some(line), quads, cursor, scroll }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        prepaint: &mut LinePrepaint,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = self.input.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.input.clone()), cx);
        let scroll = prepaint.scroll;
        let line = prepaint.line.take().unwrap_or_default();
        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
            for q in prepaint.quads.drain(..) {
                window.paint_quad(q);
            }
            line.paint(point(bounds.left() - scroll, bounds.top()), bounds.size.height, gpui::TextAlign::Left, None, window, cx).ok();
            if focus.is_focused(window)
                && let Some(c) = prepaint.cursor.take()
            {
                window.paint_quad(c);
            }
        });
        self.input.update(cx, |input, _| {
            input.last_line = Some(line);
            input.last_bounds = Some(bounds);
            input.scroll_x = scroll;
        });
    }
}

impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        bind_keys(cx);
        let t = theme::calm();
        let focused = self.focus.is_focused(window);
        div()
            .id("settings-input")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::delete_word_left))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::word_left))
            .on_action(cx.listener(Self::word_right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::select_home))
            .on_action(cx.listener(Self::select_end))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::submit))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .w_full()
            .h(px(HEIGHT))
            .px(px(11.))
            .flex()
            .items_center()
            .rounded(px(9.))
            .border_1()
            .border_color(if focused { t.text3 } else { t.line_strong })
            .bg(if self.disabled { t.sunk } else { t.box_bg })
            .text_size(px(TEXT))
            .text_color(rgb(0x1f1e1c))
            .child(LineElement { input: cx.entity() })
    }
}

