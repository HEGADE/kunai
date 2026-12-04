// A one-line text field for the frame's own small forms: the search palette,
// renaming a session, a guest's pairing code, a loop's task. Based on GPUI's
// examples/input.rs (EntityInputHandler, so IME composition works). The
// composer's many-line field is the conversation side's; this one is
// deliberately smaller.
//
// It reports what happened as events and decides nothing: Enter is Submit,
// Escape is Cancel, the arrow keys up and down are Up and Down (a list under
// the field moves its selection).

use crate::theme;
use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, ElementId, ElementInputHandler, Entity, EntityInputHandler,
    EventEmitter, FocusHandle, Focusable, GlobalElementId, KeyBinding, LayoutId, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, ShapedLine, SharedString, Style, TextRun, UTF16Selection,
    Window, actions, div, fill, point, prelude::*, px, relative, rgba, size,
};
use std::ops::Range;
use std::sync::Once;
use unicode_segmentation::UnicodeSegmentation;

actions!(
    kunai_input,
    [Backspace, Delete, Left, Right, SelectLeft, SelectRight, SelectAll, Home, End, Paste, Cut, Copy, Submit, Cancel, Up, Down]
);

const CONTEXT: &str = "KunaiInput";

pub enum InputEvent {
    Changed,
    Submit,
    Cancel,
    Up,
    Down,
}

pub fn bind_keys(cx: &mut App) {
    static ONCE: Once = Once::new();
    let mut first = false;
    ONCE.call_once(|| first = true);
    if !first {
        return;
    }
    let c = Some(CONTEXT);
    let m = if cfg!(target_os = "macos") { "cmd" } else { "ctrl" };
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, c),
        KeyBinding::new("delete", Delete, c),
        KeyBinding::new("left", Left, c),
        KeyBinding::new("right", Right, c),
        KeyBinding::new("shift-left", SelectLeft, c),
        KeyBinding::new("shift-right", SelectRight, c),
        KeyBinding::new("home", Home, c),
        KeyBinding::new("end", End, c),
        KeyBinding::new("enter", Submit, c),
        KeyBinding::new("escape", Cancel, c),
        KeyBinding::new("up", Up, c),
        KeyBinding::new("down", Down, c),
        KeyBinding::new(&format!("{m}-a"), SelectAll, c),
        KeyBinding::new(&format!("{m}-v"), Paste, c),
        KeyBinding::new(&format!("{m}-c"), Copy, c),
        KeyBinding::new(&format!("{m}-x"), Cut, c),
    ]);
}

pub struct TextInput {
    focus: FocusHandle,
    pub content: String,
    placeholder: SharedString,
    mono: bool,
    selected: Range<usize>,
    reversed: bool,
    marked: Option<Range<usize>>,
    layout: Option<ShapedLine>,
    bounds: Option<Bounds<Pixels>>,
    selecting: bool,
}

impl EventEmitter<InputEvent> for TextInput {}

impl TextInput {
    pub fn new(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        bind_keys(cx);
        TextInput {
            focus: cx.focus_handle(),
            content: String::new(),
            placeholder: placeholder.into(),
            mono: false,
            selected: 0..0,
            reversed: false,
            marked: None,
            layout: None,
            bounds: None,
            selecting: false,
        }
    }

    /// Paths and codes read better in mono.
    pub fn mono(mut self) -> Self {
        self.mono = true;
        self
    }

    pub fn text(&self) -> &str {
        &self.content
    }

    /// Replaces the text and selects all of it, so typing replaces it.
    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.content = text.replace(['\n', '\r'], " ");
        self.selected = 0..self.content.len();
        self.reversed = false;
        self.marked = None;
        cx.notify();
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.focus, cx);
    }

    fn cursor(&self) -> usize {
        if self.reversed { self.selected.start } else { self.selected.end }
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.selected = offset..offset;
        self.reversed = false;
        cx.notify();
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        if self.reversed {
            self.selected.start = offset
        } else {
            self.selected.end = offset
        }
        if self.selected.end < self.selected.start {
            self.reversed = !self.reversed;
            self.selected = self.selected.end..self.selected.start;
        }
        cx.notify();
    }

    fn prev(&self, offset: usize) -> usize {
        self.content.grapheme_indices(true).rev().find_map(|(i, _)| (i < offset).then_some(i)).unwrap_or(0)
    }

    fn next(&self, offset: usize) -> usize {
        self.content.grapheme_indices(true).find_map(|(i, _)| (i > offset).then_some(i)).unwrap_or(self.content.len())
    }

    fn edited(&mut self, cx: &mut Context<Self>) {
        cx.emit(InputEvent::Changed);
        cx.notify();
    }

    fn index_for(&self, p: Point<Pixels>) -> usize {
        let (Some(b), Some(line)) = (self.bounds.as_ref(), self.layout.as_ref()) else { return 0 };
        if self.content.is_empty() {
            return 0;
        }
        line.closest_index_for_x(p.x - b.left()).min(self.content.len())
    }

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

impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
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

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.marked = None;
    }

    fn replace_text_in_range(&mut self, r: Option<Range<usize>>, text: &str, _: &mut Window, cx: &mut Context<Self>) {
        let range = r.as_ref().map(|r| self.range_from_utf16(r)).or(self.marked.clone()).unwrap_or(self.selected.clone());
        let text = text.replace(['\n', '\r'], " ");
        self.content = format!("{}{}{}", &self.content[..range.start], text, &self.content[range.end..]);
        self.selected = range.start + text.len()..range.start + text.len();
        self.reversed = false;
        self.marked = None;
        self.edited(cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        sel: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
        Some(Bounds::from_corners(
            point(b.left() + line.x_for_index(range.start), b.top()),
            point(b.left() + line.x_for_index(range.end), b.bottom()),
        ))
    }

    fn character_index_for_point(&mut self, p: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        let local = self.bounds?.localize(&p)?;
        let line = self.layout.as_ref()?;
        Some(self.to_utf16(line.closest_index_for_x(local.x)))
    }
}

struct LineElement {
    input: Entity<TextInput>,
}

struct LinePrepaint {
    line: Option<ShapedLine>,
    cursor: Option<PaintQuad>,
    selection: Option<PaintQuad>,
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
        let (text, color): (SharedString, gpui::Hsla) = if input.content.is_empty() {
            (input.placeholder.clone(), t.text3.into())
        } else {
            (input.content.clone().into(), style.color)
        };
        let run = TextRun { len: text.len(), font: style.font(), color, background_color: None, underline: None, strikethrough: None };
        let runs = match input.marked.as_ref().filter(|_| !input.content.is_empty()) {
            Some(m) => vec![
                TextRun { len: m.start, ..run.clone() },
                TextRun {
                    len: m.end - m.start,
                    underline: Some(gpui::UnderlineStyle { color: Some(color), thickness: px(1.), wavy: false }),
                    ..run.clone()
                },
                TextRun { len: text.len() - m.end, ..run },
            ]
            .into_iter()
            .filter(|r| r.len > 0)
            .collect(),
            None => vec![run],
        };
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window.text_system().shape_line(text, font_size, &runs, None);
        let (cursor, selection) = if input.content.is_empty() || input.selected.is_empty() {
            let x = if input.content.is_empty() { px(0.) } else { line.x_for_index(input.cursor()) };
            (Some(fill(Bounds::new(point(bounds.left() + x, bounds.top()), size(px(1.5), bounds.size.height)), t.text)), None)
        } else {
            let sel = Bounds::from_corners(
                point(bounds.left() + line.x_for_index(input.selected.start), bounds.top()),
                point(bounds.left() + line.x_for_index(input.selected.end), bounds.bottom()),
            );
            (None, Some(fill(sel, rgba(0x2f6fdb33))))
        };
        LinePrepaint { line: Some(line), cursor, selection }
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
        if let Some(sel) = pre.selection.take() {
            window.paint_quad(sel);
        }
        let Some(line) = pre.line.take() else { return };
        let _ = line.paint(bounds.origin, window.line_height(), gpui::TextAlign::Left, None, window, cx);
        if focus.is_focused(window)
            && let Some(c) = pre.cursor.take()
        {
            window.paint_quad(c);
        }
        let empty = self.input.read(cx).content.is_empty();
        self.input.update(cx, |input, _| {
            input.layout = (!empty).then_some(line);
            input.bounds = Some(bounds);
        });
    }
}

impl Render for TextInput {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .cursor(CursorStyle::IBeam)
            .w_full()
            .overflow_hidden()
            .when(self.mono, |d| d.font_family(theme::MONO))
            .on_action(cx.listener(|this, _: &Backspace, _, cx| {
                if this.selected.is_empty() {
                    let p = this.prev(this.cursor());
                    this.select_to(p, cx);
                }
                let r = this.selected.clone();
                this.content.replace_range(r.clone(), "");
                this.move_to(r.start, cx);
                this.edited(cx);
            }))
            .on_action(cx.listener(|this, _: &Delete, _, cx| {
                if this.selected.is_empty() {
                    let n = this.next(this.cursor());
                    this.select_to(n, cx);
                }
                let r = this.selected.clone();
                this.content.replace_range(r.clone(), "");
                this.move_to(r.start, cx);
                this.edited(cx);
            }))
            .on_action(cx.listener(|this, _: &Left, _, cx| {
                let to = if this.selected.is_empty() { this.prev(this.cursor()) } else { this.selected.start };
                this.move_to(to, cx)
            }))
            .on_action(cx.listener(|this, _: &Right, _, cx| {
                let to = if this.selected.is_empty() { this.next(this.cursor()) } else { this.selected.end };
                this.move_to(to, cx)
            }))
            .on_action(cx.listener(|this, _: &SelectLeft, _, cx| this.select_to(this.prev(this.cursor()), cx)))
            .on_action(cx.listener(|this, _: &SelectRight, _, cx| this.select_to(this.next(this.cursor()), cx)))
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| {
                this.selected = 0..this.content.len();
                this.reversed = false;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &Home, _, cx| this.move_to(0, cx)))
            .on_action(cx.listener(|this, _: &End, _, cx| this.move_to(this.content.len(), cx)))
            .on_action(cx.listener(|this, _: &Paste, window, cx| {
                if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
                    this.replace_text_in_range(None, &text, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Copy, _, cx| {
                if !this.selected.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(this.content[this.selected.clone()].to_string()));
                }
            }))
            .on_action(cx.listener(|this, _: &Cut, window, cx| {
                if !this.selected.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(this.content[this.selected.clone()].to_string()));
                    this.replace_text_in_range(None, "", window, cx);
                }
            }))
            .on_action(cx.listener(|_, _: &Submit, _, cx| cx.emit(InputEvent::Submit)))
            .on_action(cx.listener(|_, _: &Cancel, _, cx| cx.emit(InputEvent::Cancel)))
            .on_action(cx.listener(|_, _: &Up, _, cx| cx.emit(InputEvent::Up)))
            .on_action(cx.listener(|_, _: &Down, _, cx| cx.emit(InputEvent::Down)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    this.selecting = true;
                    let i = this.index_for(ev.position);
                    if ev.modifiers.shift { this.select_to(i, cx) } else { this.move_to(i, cx) }
                }),
            )
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, _| this.selecting = false))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, _| this.selecting = false))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
                if this.selecting {
                    let i = this.index_for(ev.position);
                    this.select_to(i, cx);
                }
            }))
            .child(LineElement { input: cx.entity() })
    }
}
