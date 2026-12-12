// The app's one one-line text field: the search palette, renaming a session, a
// guest's pairing code, a loop's task, and every field in Settings and the
// Add a machine sheet. Based on GPUI's examples/input.rs (EntityInputHandler,
// so IME composition works). The composer's many-line field is the
// conversation side's; this one is deliberately smaller.
//
// It reports what happened as events and decides nothing: Enter is Submit,
// Escape is Cancel, the arrow keys up and down are Up and Down (a list under
// the field moves its selection).
//
// A few fields need more than plain text, each switched on by a builder:
// - `secret` (a bot token, an API key) is drawn as dots and cannot be copied;
// - `digits` (a PIN, a port) keeps only digits, whatever is typed or pasted;
// - `keep_breaks` (a pasted private key) keeps its line breaks, which must
//   reach the server intact, and draws each as a space, byte for byte, so
//   every offset stays the same;
// - `framed` draws the field's own box, for forms that have no frame of their
//   own to put it in (Settings, the Add a machine sheet).
// A long value scrolls sideways so the cursor is always in view.
//
// line.rs is the drawing and the platform text input; this file is the text
// and the keys.

mod line;

use crate::theme;
use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, EventEmitter, FocusHandle, Focusable, KeyBinding, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, ShapedLine, SharedString, Window, actions, div,
    prelude::*, px,
};
use line::LineElement;
use std::ops::Range;
use std::sync::Once;
use unicode_segmentation::UnicodeSegmentation;

actions!(
    kunai_input,
    [
        Backspace, Delete, DeleteWordLeft, Left, Right, WordLeft, WordRight, SelectLeft, SelectRight, SelectAll, Home,
        End, SelectHome, SelectEnd, Paste, Cut, Copy, Submit, Cancel, Up, Down
    ]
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
        KeyBinding::new("escape", Cancel, c),
        KeyBinding::new("up", Up, c),
        KeyBinding::new("down", Down, c),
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

/// What may go into the value: digits only for a digits field, and line
/// breaks either kept or turned into spaces.
fn clean(text: &str, digits: bool, keep_breaks: bool) -> String {
    if digits {
        return text.chars().filter(|c| c.is_ascii_digit()).collect();
    }
    if keep_breaks { text.replace("\r\n", "\n").replace('\r', "\n") } else { text.replace("\r\n", " ").replace(['\n', '\r'], " ") }
}

/// The text as drawn: dots for a secret, spaces for kept line breaks (one
/// byte for one byte, so offsets carry over unchanged).
fn display(content: &str, secret: bool) -> String {
    if secret { "\u{2022}".repeat(content.chars().count()) } else { content.replace('\n', " ") }
}

/// A content offset as an offset into `display()`.
fn display_offset(content: &str, secret: bool, offset: usize) -> usize {
    let offset = offset.min(content.len());
    if secret { content[..offset].chars().count() * '\u{2022}'.len_utf8() } else { offset }
}

/// A `display()` offset back as a content offset.
fn content_offset(content: &str, secret: bool, offset: usize) -> usize {
    if !secret {
        return offset.min(content.len());
    }
    let n = offset / '\u{2022}'.len_utf8();
    content.char_indices().nth(n).map(|(i, _)| i).unwrap_or(content.len())
}

pub struct TextInput {
    focus: FocusHandle,
    pub content: String,
    placeholder: SharedString,
    /// The placeholder's colour, where the field sits on something other
    /// than the app's own canvas (the quick panel's glass).
    placeholder_color: Option<gpui::Rgba>,
    /// The caret's colour, where a surface asks for its own (the quick
    /// panel's clay caret).
    cursor_color: Option<gpui::Rgba>,
    mono: bool,
    secret: bool,
    digits: bool,
    keep_breaks: bool,
    framed: bool,
    disabled: bool,
    selected: Range<usize>,
    reversed: bool,
    marked: Option<Range<usize>>,
    /// The last line drawn (None while empty) and where, for mouse hits.
    layout: Option<ShapedLine>,
    bounds: Option<Bounds<Pixels>>,
    /// How far the line is scrolled left to keep the cursor in view.
    scroll_x: Pixels,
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
            placeholder_color: None,
            cursor_color: None,
            mono: false,
            secret: false,
            digits: false,
            keep_breaks: false,
            framed: false,
            disabled: false,
            selected: 0..0,
            reversed: false,
            marked: None,
            layout: None,
            bounds: None,
            scroll_x: px(0.),
            selecting: false,
        }
    }

    /// Draws the placeholder in `color` instead of the theme's third text.
    pub fn placeholder_color(mut self, color: gpui::Rgba) -> Self {
        self.placeholder_color = Some(color);
        self
    }

    /// Draws the caret in `color` instead of the text's colour.
    pub fn cursor_color(mut self, color: gpui::Rgba) -> Self {
        self.cursor_color = Some(color);
        self
    }

    /// Paths and codes read better in mono.
    pub fn mono(mut self) -> Self {
        self.mono = true;
        self
    }

    /// Whether it is set in mono, for a frame drawn around it from outside.
    pub fn is_mono(&self) -> bool {
        self.mono
    }

    /// Drawn as dots and never copied out.
    pub fn secret(mut self) -> Self {
        self.secret = true;
        self.mono = true;
        self
    }

    /// Kept to the digits, for a PIN or a number.
    pub fn digits(mut self) -> Self {
        self.digits = true;
        self.mono = true;
        self
    }

    /// Keeps pasted line breaks in the value (drawn as spaces).
    pub fn keep_breaks(mut self) -> Self {
        self.keep_breaks = true;
        self
    }

    /// Draws its own box, focus ring and disabled fill.
    pub fn framed(mut self) -> Self {
        self.framed = true;
        self
    }

    pub fn text(&self) -> &str {
        &self.content
    }

    /// Replaces the text and selects all of it, so typing replaces it.
    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.content = self.clean(text);
        self.selected = 0..self.content.len();
        self.reversed = false;
        self.marked = None;
        self.scroll_x = px(0.);
        cx.notify();
    }

    /// Replaces the text with the cursor after it, so typing carries on from
    /// it (a path being edited, a first character typed elsewhere).
    pub fn set_text_end(&mut self, text: &str, cx: &mut Context<Self>) {
        self.set_text(text, cx);
        self.move_to(self.content.len(), cx);
    }

    pub fn set_placeholder(&mut self, p: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.placeholder = p.into();
        cx.notify();
    }

    /// A disabled field shows its text but takes no edits.
    pub fn set_disabled(&mut self, disabled: bool, cx: &mut Context<Self>) {
        if self.disabled != disabled {
            self.disabled = disabled;
            cx.notify();
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.focus, cx);
    }

    fn clean(&self, text: &str) -> String {
        clean(text, self.digits, self.keep_breaks)
    }

    fn display(&self) -> String {
        display(&self.content, self.secret)
    }

    fn display_offset(&self, offset: usize) -> usize {
        display_offset(&self.content, self.secret, offset)
    }

    fn content_offset(&self, offset: usize) -> usize {
        content_offset(&self.content, self.secret, offset)
    }

    fn cursor(&self) -> usize {
        if self.reversed { self.selected.start } else { self.selected.end }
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

    fn prev(&self, offset: usize) -> usize {
        self.content.grapheme_indices(true).rev().find_map(|(i, _)| (i < offset).then_some(i)).unwrap_or(0)
    }

    fn next(&self, offset: usize) -> usize {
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

    /// Replaces `range` with `text` (cleaned for this field), unless disabled.
    fn replace(&mut self, range: Range<usize>, text: &str, cx: &mut Context<Self>) {
        if self.disabled {
            return;
        }
        let text = self.clean(text);
        let range = range.start.min(self.content.len())..range.end.min(self.content.len());
        self.content.replace_range(range.clone(), &text);
        let o = range.start + text.len();
        self.selected = o..o;
        self.reversed = false;
        self.marked = None;
        self.edited(cx);
    }

    fn erase_to(&mut self, to: usize, cx: &mut Context<Self>) {
        if self.selected.is_empty() {
            self.select_to(to, cx);
        }
        self.replace(self.selected.clone(), "", cx);
    }

    fn edited(&mut self, cx: &mut Context<Self>) {
        cx.emit(InputEvent::Changed);
        cx.notify();
    }

    fn index_for(&self, p: Point<Pixels>) -> usize {
        let (Some(b), Some(line)) = (self.bounds.as_ref(), self.layout.as_ref()) else { return self.content.len() };
        if self.content.is_empty() {
            return 0;
        }
        self.content_offset(line.closest_index_for_x(p.x - b.left() + self.scroll_x))
    }

    fn selected_text(&self) -> Option<String> {
        (!self.selected.is_empty() && !self.secret).then(|| self.content[self.selected.clone()].to_string())
    }

    fn select_all(&mut self, cx: &mut Context<Self>) {
        self.selected = 0..self.content.len();
        self.reversed = false;
        cx.notify();
    }

    fn paste(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
            self.replace(self.selected.clone(), &text, cx);
        }
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        if let Some(s) = self.selected_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(s));
        }
    }

    fn cut(&mut self, cx: &mut Context<Self>) {
        if let Some(s) = self.selected_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(s));
            self.replace(self.selected.clone(), "", cx);
        }
    }

    fn on_mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.selecting = true;
        let i = self.index_for(ev.position);
        if ev.modifiers.shift {
            self.select_to(i, cx)
        } else if ev.click_count >= 2 {
            self.move_to(0, cx);
            self.select_to(self.content.len(), cx);
        } else {
            self.move_to(i, cx)
        }
    }

    fn on_mouse_move(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.selecting {
            let i = self.index_for(ev.position);
            self.select_to(i, cx);
        }
    }
}

impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        let focused = self.focus.is_focused(window);
        div()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .cursor(CursorStyle::IBeam)
            .w_full()
            .overflow_hidden()
            .when(self.mono, |d| d.font_family(theme::MONO))
            .when(self.framed, |d| {
                d.h(px(34.))
                    .px(px(11.))
                    .flex()
                    .items_center()
                    .rounded(px(9.))
                    .border_1()
                    .border_color(if focused { t.text3 } else { t.line_strong })
                    .bg(if self.disabled { t.sunk } else { t.box_bg })
                    .text_size(px(13.5))
                    .text_color(if self.disabled { t.text3 } else { t.text })
            })
            .on_action(cx.listener(|this, _: &Backspace, _, cx| {
                let p = this.prev(this.cursor());
                this.erase_to(p, cx)
            }))
            .on_action(cx.listener(|this, _: &Delete, _, cx| {
                let n = this.next(this.cursor());
                this.erase_to(n, cx)
            }))
            .on_action(cx.listener(|this, _: &DeleteWordLeft, _, cx| {
                let p = this.prev_word(this.cursor());
                this.erase_to(p, cx)
            }))
            .on_action(cx.listener(|this, _: &Left, _, cx| {
                let to = if this.selected.is_empty() { this.prev(this.cursor()) } else { this.selected.start };
                this.move_to(to, cx)
            }))
            .on_action(cx.listener(|this, _: &Right, _, cx| {
                let to = if this.selected.is_empty() { this.next(this.cursor()) } else { this.selected.end };
                this.move_to(to, cx)
            }))
            .on_action(cx.listener(|this, _: &WordLeft, _, cx| this.move_to(this.prev_word(this.cursor()), cx)))
            .on_action(cx.listener(|this, _: &WordRight, _, cx| this.move_to(this.next_word(this.cursor()), cx)))
            .on_action(cx.listener(|this, _: &SelectLeft, _, cx| this.select_to(this.prev(this.cursor()), cx)))
            .on_action(cx.listener(|this, _: &SelectRight, _, cx| this.select_to(this.next(this.cursor()), cx)))
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| this.select_all(cx)))
            .on_action(cx.listener(|this, _: &Home, _, cx| this.move_to(0, cx)))
            .on_action(cx.listener(|this, _: &End, _, cx| this.move_to(this.content.len(), cx)))
            .on_action(cx.listener(|this, _: &SelectHome, _, cx| this.select_to(0, cx)))
            .on_action(cx.listener(|this, _: &SelectEnd, _, cx| this.select_to(this.content.len(), cx)))
            .on_action(cx.listener(|this, _: &Paste, _, cx| this.paste(cx)))
            .on_action(cx.listener(|this, _: &Copy, _, cx| this.copy(cx)))
            .on_action(cx.listener(|this, _: &Cut, _, cx| this.cut(cx)))
            // The menu bar's Edit items.
            .on_action(cx.listener(|this, _: &crate::menus::SelectAll, _, cx| this.select_all(cx)))
            .on_action(cx.listener(|this, _: &crate::menus::Paste, _, cx| this.paste(cx)))
            .on_action(cx.listener(|this, _: &crate::menus::Copy, _, cx| this.copy(cx)))
            .on_action(cx.listener(|this, _: &crate::menus::Cut, _, cx| this.cut(cx)))
            // Enter while an IME is composing confirms the composition.
            .on_action(cx.listener(|this, _: &Submit, _, cx| {
                if this.marked.is_none() {
                    cx.emit(InputEvent::Submit)
                }
            }))
            .on_action(cx.listener(|_, _: &Cancel, _, cx| cx.emit(InputEvent::Cancel)))
            .on_action(cx.listener(|_, _: &Up, _, cx| cx.emit(InputEvent::Up)))
            .on_action(cx.listener(|_, _: &Down, _, cx| cx.emit(InputEvent::Down)))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, _| this.selecting = false))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, _| this.selecting = false))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .child(LineElement { input: cx.entity() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digits_keep_only_digits() {
        assert_eq!(clean("12a 3-4", true, false), "1234");
    }

    #[test]
    fn breaks_are_kept_only_when_asked() {
        assert_eq!(clean("a\r\nb\nc", false, false), "a b c");
        assert_eq!(clean("a\r\nb\nc", false, true), "a\nb\nc");
        assert_eq!(display("a\nb\nc", false), "a b c");
    }

    #[test]
    fn a_secret_maps_offsets_through_its_dots() {
        let s = "k\u{e9}y";
        assert_eq!(display(s, true).chars().count(), 3);
        assert_eq!(content_offset(s, true, display_offset(s, true, s.len())), s.len());
        assert_eq!(content_offset(s, true, display_offset(s, true, 1)), 1);
        assert_eq!(content_offset(s, true, display_offset(s, true, 3)), 3);
    }
}

