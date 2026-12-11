// The text field's behaviour: editing keys, the clipboard, Enter to send,
// the pointer, and the platform input handler (IME). Split from mod.rs, which
// keeps the box's state and its look.

use super::*;
use super::field::EditKind;

impl Composer {
    pub(super) fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.notify_text_input_changed(&self.focus_handle(cx));
        cx.notify();
    }

    pub(super) fn selection_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.notify_text_selection_changed(&self.focus_handle(cx));
        cx.notify();
    }

    pub(super) fn move_to(&mut self, offset: usize, keep_goal: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.field.move_to(offset);
        if !keep_goal {
            self.field.goal_x = None;
        }
        self.selection_changed(window, cx);
    }

    pub(super) fn select_to(&mut self, offset: usize, keep_goal: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.field.select_to(offset);
        if !keep_goal {
            self.field.goal_x = None;
        }
        self.selection_changed(window, cx);
    }

    pub(super) fn insert(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let range = self.field.marked.clone().unwrap_or(self.field.selected.clone());
        self.field.edit(range, text, EditKind::Other);
        self.changed(window, cx);
    }

    /// Deletes `range`: one undo step, except that single characters taken
    /// one after another undo together.
    fn delete_range(&mut self, range: Range<usize>, single: bool, window: &mut Window, cx: &mut Context<Self>) {
        let kind = if single && self.field.selected.is_empty() { EditKind::Deleting } else { EditKind::Other };
        self.field.edit(range, "", kind);
        self.changed(window, cx);
    }

    pub(super) fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        let r = self.field.char_left_range();
        self.delete_range(r, true, window, cx);
    }

    pub(super) fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        let r = self.field.char_right_range();
        self.delete_range(r, true, window, cx);
    }

    pub(super) fn delete_word_left(&mut self, _: &DeleteWordLeft, window: &mut Window, cx: &mut Context<Self>) {
        let r = self.field.word_left_range();
        self.delete_range(r, false, window, cx);
    }

    pub(super) fn delete_word_right(&mut self, _: &DeleteWordRight, window: &mut Window, cx: &mut Context<Self>) {
        let r = self.field.word_right_range();
        self.delete_range(r, false, window, cx);
    }

    pub(super) fn delete_to_line_start(&mut self, _: &DeleteToLineStart, window: &mut Window, cx: &mut Context<Self>) {
        let r = self.field.to_line_start_range();
        self.delete_range(r, false, window, cx);
    }

    pub(super) fn delete_to_line_end(&mut self, _: &DeleteToLineEnd, window: &mut Window, cx: &mut Context<Self>) {
        let r = self.field.to_line_end_range();
        self.delete_range(r, false, window, cx);
    }

    pub(super) fn undo(&mut self, _: &Undo, window: &mut Window, cx: &mut Context<Self>) {
        if self.field.marked.is_none() && self.field.undo() {
            self.changed(window, cx);
        }
    }

    pub(super) fn redo(&mut self, _: &Redo, window: &mut Window, cx: &mut Context<Self>) {
        if self.field.marked.is_none() && self.field.redo() {
            self.changed(window, cx);
        }
    }

    pub(super) fn text_start(&mut self, _: &TextStart, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, false, window, cx);
    }

    pub(super) fn text_end(&mut self, _: &TextEnd, window: &mut Window, cx: &mut Context<Self>) {
        let end = self.field.content.len();
        self.move_to(end, false, window, cx);
    }

    pub(super) fn select_text_start(&mut self, _: &SelectTextStart, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(0, false, window, cx);
    }

    pub(super) fn select_text_end(&mut self, _: &SelectTextEnd, window: &mut Window, cx: &mut Context<Self>) {
        let end = self.field.content.len();
        self.select_to(end, false, window, cx);
    }

    pub(super) fn left(&mut self, _: &Left, window: &mut Window, cx: &mut Context<Self>) {
        let to = if self.field.selected.is_empty() { self.field.prev_boundary(self.field.cursor()) } else { self.field.selected.start };
        self.move_to(to, false, window, cx);
    }

    pub(super) fn right(&mut self, _: &Right, window: &mut Window, cx: &mut Context<Self>) {
        let to = if self.field.selected.is_empty() { self.field.next_boundary(self.field.cursor()) } else { self.field.selected.end };
        self.move_to(to, false, window, cx);
    }

    pub(super) fn up(&mut self, _: &Up, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.field.vertical(-1);
        self.move_to(to, true, window, cx);
    }

    pub(super) fn down(&mut self, _: &Down, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.field.vertical(1);
        self.move_to(to, true, window, cx);
    }

    pub(super) fn word_left(&mut self, _: &WordLeft, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.field.prev_word(self.field.cursor());
        self.move_to(to, false, window, cx);
    }

    pub(super) fn word_right(&mut self, _: &WordRight, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.field.next_word(self.field.cursor());
        self.move_to(to, false, window, cx);
    }

    pub(super) fn select_left(&mut self, _: &SelectLeft, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.field.prev_boundary(self.field.cursor());
        self.select_to(to, false, window, cx);
    }

    pub(super) fn select_right(&mut self, _: &SelectRight, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.field.next_boundary(self.field.cursor());
        self.select_to(to, false, window, cx);
    }

    pub(super) fn select_up(&mut self, _: &SelectUp, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.field.vertical(-1);
        self.select_to(to, true, window, cx);
    }

    pub(super) fn select_down(&mut self, _: &SelectDown, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.field.vertical(1);
        self.select_to(to, true, window, cx);
    }

    pub(super) fn select_word_left(&mut self, _: &SelectWordLeft, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.field.prev_word(self.field.cursor());
        self.select_to(to, false, window, cx);
    }

    pub(super) fn select_word_right(&mut self, _: &SelectWordRight, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.field.next_word(self.field.cursor());
        self.select_to(to, false, window, cx);
    }

    pub(super) fn select_all(&mut self, _: &SelectAll, window: &mut Window, cx: &mut Context<Self>) {
        self.field.move_to(0);
        self.select_to(self.field.content.len(), false, window, cx);
    }

    pub(super) fn home(&mut self, _: &Home, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.field.line_start(self.field.cursor());
        self.move_to(to, false, window, cx);
    }

    pub(super) fn end(&mut self, _: &End, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.field.line_end(self.field.cursor());
        self.move_to(to, false, window, cx);
    }

    pub(super) fn select_home(&mut self, _: &SelectHome, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.field.line_start(self.field.cursor());
        self.select_to(to, false, window, cx);
    }

    pub(super) fn select_end(&mut self, _: &SelectEnd, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.field.line_end(self.field.cursor());
        self.select_to(to, false, window, cx);
    }

    pub(super) fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = cx.read_from_clipboard() else { return };
        // A screenshot on the clipboard is attached, as the web does; text
        // pastes as text.
        if self.server.is_some() && self.bare.is_none() {
            let images: Vec<gpui::Image> = item
                .entries()
                .iter()
                .filter_map(|e| if let gpui::ClipboardEntry::Image(img) = e { Some(img.clone()) } else { None })
                .collect();
            let paths: Vec<std::path::PathBuf> = item
                .entries()
                .iter()
                .filter_map(|e| if let gpui::ClipboardEntry::ExternalPaths(p) = e { Some(p.paths().to_vec()) } else { None })
                .flatten()
                .collect();
            if !images.is_empty() || !paths.is_empty() {
                for img in images {
                    self.attach_image(img, cx);
                }
                self.attach_paths(paths, cx);
                return;
            }
        }
        if let Some(text) = item.text() {
            let text = text.replace("\r\n", "\n");
            // A long one is held as a chip, not poured into the box (paste.rs).
            if self.bare.is_none() && paste::is_long(&text) {
                self.paste_as_chip(text, window, cx);
            } else {
                self.insert(&text, window, cx);
            }
        }
    }

    pub(super) fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.field.selected.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(self.field.content[self.field.selected.clone()].to_string()));
        }
    }

    pub(super) fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.field.selected.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(self.field.content[self.field.selected.clone()].to_string()));
            self.insert("", window, cx);
        }
    }

    pub(super) fn newline(&mut self, _: &Newline, window: &mut Window, cx: &mut Context<Self>) {
        self.insert("\n", window, cx);
    }

    pub(super) fn submit(&mut self, _: &Submit, window: &mut Window, cx: &mut Context<Self>) {
        // Enter while composing confirms the composition, not the message.
        if self.field.marked.is_some() {
            return;
        }
        self.send(window, cx);
    }

    pub(super) fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.field.content.trim().to_string();
        // A bare line is a field in somebody else's form: Enter submits that
        // form, and what was typed stays until the form takes it.
        if self.bare.is_some() {
            cx.emit(ComposerEvent::Send(text));
            return;
        }
        // A file still uploading would be left behind; Send waits for it.
        if self.staged.iter().any(|s| s.attachment.is_none()) {
            return;
        }
        let attachments: Vec<Attachment> = self.staged.iter().filter_map(|s| s.attachment.clone()).collect();
        // Long pastes go after what was typed (paste.rs).
        let text = paste::assemble(&text, &self.field.pastes);
        if text.is_empty() && attachments.is_empty() {
            return;
        }
        self.field = Field::default();
        self.staged.clear();
        self.open_paste = None;
        self.changed(window, cx);
        if attachments.is_empty() {
            cx.emit(ComposerEvent::Send(text));
        } else {
            cx.emit(ComposerEvent::SendWith { text, attachments });
        }
    }

    pub(super) fn on_mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.field.selecting = true;
        window.focus(&self.focus_handle(cx), cx);
        let ix = self.field.index_for_screen(ev.position);
        if ev.modifiers.shift {
            self.select_to(ix, false, window, cx);
        } else if ev.click_count == 2 {
            let start = self.field.prev_word(self.field.next_boundary(ix).min(self.field.content.len()));
            let end = self.field.next_word(start);
            self.field.move_to(start);
            self.select_to(end, false, window, cx);
        } else if ev.click_count >= 3 {
            let start = self.field.line_start(ix);
            let end = self.field.line_end(ix);
            self.field.move_to(start);
            self.select_to(end, false, window, cx);
        } else {
            self.move_to(ix, false, window, cx);
        }
    }

    pub(super) fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.field.selecting = false;
    }

    pub(super) fn on_mouse_move(&mut self, ev: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.field.selecting {
            let ix = self.field.index_for_screen(ev.position);
            self.select_to(ix, false, window, cx);
        }
    }

    pub(super) fn on_scroll(&mut self, ev: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let dy = ev.delta.pixel_delta(px(FIELD_LINE)).y;
        self.field.scroll_y = (self.field.scroll_y - dy).max(px(0.));
        cx.notify();
    }
}

impl EntityInputHandler for Composer {
    fn text_for_range(&mut self, range_utf16: Range<usize>, actual: &mut Option<Range<usize>>, _: &mut Window, _: &mut Context<Self>) -> Option<String> {
        let range = self.field.range_from_utf16(&range_utf16);
        actual.replace(self.field.range_to_utf16(&range));
        Some(self.field.content[range].to_string())
    }

    fn selected_text_range(&mut self, _ignore_disabled: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: self.field.range_to_utf16(&self.field.selected), reversed: self.field.reversed })
    }

    fn set_selected_text_range(&mut self, range_utf16: Range<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.field.selected = self.field.range_from_utf16(&range_utf16);
        self.field.reversed = false;
        self.selection_changed(window, cx);
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.field.content.encode_utf16().count())
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.field.marked.as_ref().map(|r| self.field.range_to_utf16(r))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.field.marked = None;
        self.changed(window, cx);
    }

    fn replace_text_in_range(&mut self, range_utf16: Option<Range<usize>>, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let range = range_utf16
            .as_ref()
            .map(|r| self.field.range_from_utf16(r))
            .or(self.field.marked.clone())
            .unwrap_or(self.field.selected.clone());
        // The platform delivers Enter as text when no binding claims it; a
        // field whose Enter sends must never take it as a newline that way.
        if text == "\n" || text == "\r" {
            return;
        }
        // Typed over a selection is its own step; typing after it runs on.
        let kind = if self.field.selected.is_empty() || self.field.marked.is_some() { EditKind::Typing } else { EditKind::Other };
        self.field.edit(range, text, kind);
        self.changed(window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        text: &str,
        new_selected_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|r| self.field.range_from_utf16(r))
            .or(self.field.marked.clone())
            .unwrap_or(self.field.selected.clone());
        // A composition starting is where its undo step begins.
        if self.field.marked.is_none() {
            self.field.record(EditKind::Typing);
        }
        self.field.content.replace_range(range.clone(), text);
        self.field.marked = if text.is_empty() { None } else { Some(range.start..range.start + text.len()) };
        let start16 = self.field.offset_to_utf16(range.start);
        let len16 = text.encode_utf16().count();
        self.field.selected = new_selected_utf16
            .map(|s| self.field.range_from_utf16(&(start16 + s.start.min(len16)..start16 + s.end.min(len16))))
            .unwrap_or_else(|| range.start + text.len()..range.start + text.len());
        self.field.reversed = false;
        self.changed(window, cx);
    }

    fn bounds_for_range(&mut self, range_utf16: Range<usize>, _bounds: gpui::Bounds<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<gpui::Bounds<Pixels>> {
        let range = self.field.range_from_utf16(&range_utf16);
        self.field.screen_bounds(range)
    }

    fn character_index_for_point(&mut self, p: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        let ix = self.field.index_for_screen(p);
        Some(self.field.offset_to_utf16(ix))
    }
}
