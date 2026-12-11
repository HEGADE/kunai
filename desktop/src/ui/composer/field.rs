// The composer's text: a multi-line, wrapping, auto-growing field. Based on
// GPUI's examples/input.rs (EntityInputHandler, so IME composition works),
// extended to several lines, soft wrapping, and vertical cursor movement.
//
// The text state lives in `Field`, a plain struct the Composer owns, so the
// composer is the input handler and can emit its own events.

use super::Composer;
use gpui::{
    App, Bounds, ElementId, ElementInputHandler, Entity, Focusable, Font, GlobalElementId, Hsla, LayoutId, PaintQuad, Pixels,
    Point, SharedString, Size, Style, TextRun, UnderlineStyle, Window, WrappedLine, fill, point, prelude::*, px,
    relative, size,
};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

/// The share of the window the field may grow to before it scrolls instead:
/// enough to see a long message whole while writing it, never so much that
/// the conversation it answers is pushed out of sight.
pub const MAX_SHARE: f32 = 0.4;
/// Lines the field may always grow to, however small the window.
pub const MIN_MAX_LINES: usize = 3;

/// How many lines the field shows before it scrolls, in a window this tall.
pub fn max_lines(window_height: Pixels, line_height: Pixels) -> usize {
    ((window_height * MAX_SHARE / line_height).floor() as usize).max(MIN_MAX_LINES)
}

#[derive(Default)]
pub struct Field {
    pub content: String,
    pub selected: Range<usize>,
    pub reversed: bool,
    pub marked: Option<Range<usize>>,
    pub selecting: bool,
    pub layout: Option<FieldLayout>,
    /// Where the text box was last painted (content origin, unscrolled).
    pub bounds: Option<Bounds<Pixels>>,
    pub scroll_y: Pixels,
    /// x to aim for when moving up or down through lines of different length.
    pub goal_x: Option<Pixels>,
    /// Words still being recognised while the mic is held, drawn quieter.
    pub interim: Option<Range<usize>>,
    /// Long pastes held as chips beside the text (paste.rs). Part of the
    /// field so that Undo takes a paste back like any other edit.
    pub pastes: Vec<super::paste::Pasted>,
    /// Undo and redo.
    pub history: History,
}

/// What an edit was, so a run of typing (or of single-character deletes)
/// undoes as one step, the way a Mac text field does.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum EditKind {
    Typing,
    Deleting,
    #[default]
    Other,
}

/// The text and selection before an edit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    content: String,
    selected: Range<usize>,
    reversed: bool,
    pastes: Vec<super::paste::Pasted>,
}

/// Snapshots, not operations: a composer holds a few kilobytes at most, and
/// a whole copy cannot go out of step with the text the way an inverse edit can.
#[derive(Default)]
pub struct History {
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    /// The kind of the last recorded edit while it can still be continued;
    /// any cursor move ends the run.
    run: Option<EditKind>,
}

const UNDO_DEPTH: usize = 200;

pub struct FieldLayout {
    /// One per hard line: the shaped (wrapped) line and its byte offset.
    pub lines: Vec<(WrappedLine, usize)>,
    /// Visual row each hard line starts on.
    pub first_row: Vec<usize>,
    pub rows: usize,
    pub line_height: Pixels,
}

impl FieldLayout {
    fn line_of(&self, offset: usize) -> usize {
        match self.lines.binary_search_by(|(_, start)| start.cmp(&offset)) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        }
    }

    /// Position of a byte offset relative to the text origin (top of its row).
    pub fn position(&self, offset: usize) -> Point<Pixels> {
        let i = self.line_of(offset);
        let (line, start) = &self.lines[i];
        let local = offset.saturating_sub(*start).min(line.len());
        let p = line.position_for_index(local, self.line_height).unwrap_or_default();
        point(p.x, p.y + self.line_height * self.first_row[i] as f32)
    }

    /// The closest byte offset to a point relative to the text origin.
    pub fn index_for(&self, p: Point<Pixels>) -> usize {
        if p.y < px(0.) {
            return 0;
        }
        let row = (p.y / self.line_height).floor() as usize;
        let i = match self.first_row.binary_search(&row) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        };
        let Some((line, start)) = self.lines.get(i) else {
            return self.lines.last().map(|(l, s)| s + l.len()).unwrap_or(0);
        };
        let rows_in_line = self.first_row.get(i + 1).copied().unwrap_or(self.rows) - self.first_row[i];
        let local_row = (row - self.first_row[i]).min(rows_in_line.saturating_sub(1));
        let local = point(p.x.max(px(0.)), self.line_height * local_row as f32 + self.line_height / 2.);
        let ix = match line.closest_index_for_position(local, self.line_height) {
            Ok(ix) | Err(ix) => ix,
        };
        start + ix.min(line.len())
    }
}

/// Shapes `text` for the given width, one wrapped line per hard line.
pub fn shape(text: &str, runs_for: impl Fn(Range<usize>) -> Vec<TextRun>, font_size: Pixels, line_height: Pixels, width: Option<Pixels>, window: &Window) -> FieldLayout {
    let mut lines = Vec::new();
    let mut first_row = Vec::new();
    let mut rows = 0;
    let mut start = 0;
    for piece in text.split('\n') {
        let range = start..start + piece.len();
        let mut runs = runs_for(range.clone());
        if runs.is_empty() {
            runs = runs_for(range.start..range.start);
        }
        let shaped = window
            .text_system()
            .shape_text(SharedString::from(piece.to_string()), font_size, &runs, width, None)
            .ok()
            .and_then(|mut v| if v.is_empty() { None } else { Some(v.remove(0)) })
            .unwrap_or_default();
        first_row.push(rows);
        rows += shaped.wrap_boundaries().len() + 1;
        lines.push((shaped, start));
        start = range.end + 1;
    }
    FieldLayout { lines, first_row, rows, line_height }
}

impl Field {
    pub fn cursor(&self) -> usize {
        if self.reversed { self.selected.start } else { self.selected.end }
    }

    pub fn move_to(&mut self, offset: usize) {
        let o = offset.min(self.content.len());
        self.selected = o..o;
        self.reversed = false;
        self.history.run = None;
    }

    pub fn select_to(&mut self, offset: usize) {
        self.history.run = None;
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
    }

    pub fn prev_boundary(&self, offset: usize) -> usize {
        self.content.grapheme_indices(true).rev().find_map(|(i, _)| (i < offset).then_some(i)).unwrap_or(0)
    }

    pub fn next_boundary(&self, offset: usize) -> usize {
        self.content.grapheme_indices(true).find_map(|(i, _)| (i > offset).then_some(i)).unwrap_or(self.content.len())
    }

    pub fn prev_word(&self, offset: usize) -> usize {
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

    pub fn next_word(&self, offset: usize) -> usize {
        for (i, w) in self.content.split_word_bound_indices() {
            let end = i + w.len();
            if end > offset && !w.trim().is_empty() {
                return end;
            }
        }
        self.content.len()
    }

    pub fn line_start(&self, offset: usize) -> usize {
        self.content[..offset].rfind('\n').map(|i| i + 1).unwrap_or(0)
    }

    pub fn line_end(&self, offset: usize) -> usize {
        self.content[offset..].find('\n').map(|i| offset + i).unwrap_or(self.content.len())
    }

    /// The offset one visual row up (-1) or down (+1) from the cursor.
    pub fn vertical(&mut self, dir: i32) -> usize {
        let cursor = self.cursor();
        let Some(layout) = self.layout.as_ref() else {
            return cursor;
        };
        let p = layout.position(cursor);
        let x = *self.goal_x.get_or_insert(p.x);
        let row = (p.y / layout.line_height).round() as i64 + dir as i64;
        if row < 0 {
            return 0;
        }
        if row as usize >= layout.rows {
            return self.content.len();
        }
        layout.index_for(point(x, layout.line_height * row as f32)).min(self.content.len())
    }

    pub fn replace(&mut self, range: Range<usize>, text: &str) {
        self.content.replace_range(range.clone(), text);
        let o = range.start + text.len();
        self.selected = o..o;
        self.reversed = false;
        self.marked = None;
        self.goal_x = None;
        self.interim = None;
    }

    /// Replaces `range` with `text` as one undoable edit of `kind`.
    pub fn edit(&mut self, range: Range<usize>, text: &str, kind: EditKind) {
        if range.is_empty() && text.is_empty() {
            return;
        }
        self.record(kind);
        self.replace(range, text);
    }

    /// Remembers the text as it is now, before an edit of `kind`. A Typing
    /// or Deleting edit that continues a run of the same kind adds nothing,
    /// so the whole run undoes at once.
    pub fn record(&mut self, kind: EditKind) {
        let h = &mut self.history;
        if kind != EditKind::Other && h.run == Some(kind) {
            return;
        }
        // A step that would restore nothing (a dictation that heard nothing)
        // is not a step: Undo must always visibly do something.
        if h.undo.last().is_none_or(|s| s.content != self.content || s.pastes != self.pastes) {
            h.undo.push(Snapshot {
                content: self.content.clone(),
                selected: self.selected.clone(),
                reversed: self.reversed,
                pastes: self.pastes.clone(),
            });
        }
        if h.undo.len() > UNDO_DEPTH {
            h.undo.remove(0);
        }
        h.redo.clear();
        h.run = (kind != EditKind::Other).then_some(kind);
    }

    pub fn undo(&mut self) -> bool {
        let Some(prev) = self.history.undo.pop() else { return false };
        let now = self.restore(prev);
        self.history.redo.push(now);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(next) = self.history.redo.pop() else { return false };
        let now = self.restore(next);
        self.history.undo.push(now);
        true
    }

    fn restore(&mut self, s: Snapshot) -> Snapshot {
        let now = Snapshot {
            content: std::mem::replace(&mut self.content, s.content),
            selected: std::mem::replace(&mut self.selected, s.selected),
            reversed: std::mem::replace(&mut self.reversed, s.reversed),
            pastes: std::mem::replace(&mut self.pastes, s.pastes),
        };
        self.marked = None;
        self.interim = None;
        self.goal_x = None;
        self.history.run = None;
        now
    }

    /// What Cmd+Backspace deletes: the selection if there is one, else back
    /// to the start of the line, else (already there) the newline before it.
    pub fn to_line_start_range(&self) -> Range<usize> {
        if !self.selected.is_empty() {
            return self.selected.clone();
        }
        let c = self.cursor();
        let s = self.line_start(c);
        if s == c { self.prev_boundary(c)..c } else { s..c }
    }

    /// What Ctrl+K and Cmd+Delete delete: the selection, else to the end of
    /// the line, else (already there) the newline after it.
    pub fn to_line_end_range(&self) -> Range<usize> {
        if !self.selected.is_empty() {
            return self.selected.clone();
        }
        let c = self.cursor();
        let e = self.line_end(c);
        if e == c { c..self.next_boundary(c) } else { c..e }
    }

    /// The selection, else the word before the cursor (Option+Backspace).
    pub fn word_left_range(&self) -> Range<usize> {
        if !self.selected.is_empty() {
            return self.selected.clone();
        }
        let c = self.cursor();
        self.prev_word(c)..c
    }

    /// The selection, else the word after the cursor (Option+Delete).
    pub fn word_right_range(&self) -> Range<usize> {
        if !self.selected.is_empty() {
            return self.selected.clone();
        }
        let c = self.cursor();
        c..self.next_word(c)
    }

    /// The selection, else the character before the cursor (Backspace).
    pub fn char_left_range(&self) -> Range<usize> {
        if !self.selected.is_empty() {
            return self.selected.clone();
        }
        let c = self.cursor();
        self.prev_boundary(c)..c
    }

    /// The selection, else the character after the cursor (Delete).
    pub fn char_right_range(&self) -> Range<usize> {
        if !self.selected.is_empty() {
            return self.selected.clone();
        }
        let c = self.cursor();
        c..self.next_boundary(c)
    }

    pub fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut utf8 = 0;
        let mut utf16 = 0;
        for ch in self.content.chars() {
            if utf16 >= offset {
                break;
            }
            utf16 += ch.len_utf16();
            utf8 += ch.len_utf8();
        }
        utf8
    }

    pub fn offset_to_utf16(&self, offset: usize) -> usize {
        let mut utf16 = 0;
        let mut utf8 = 0;
        for ch in self.content.chars() {
            if utf8 >= offset {
                break;
            }
            utf8 += ch.len_utf8();
            utf16 += ch.len_utf16();
        }
        utf16
    }

    pub fn range_to_utf16(&self, r: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(r.start)..self.offset_to_utf16(r.end)
    }

    pub fn range_from_utf16(&self, r: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(r.start)..self.offset_from_utf16(r.end)
    }

    /// Bounds of a range on screen, on the row where it starts (for the IME).
    pub fn screen_bounds(&self, range: Range<usize>) -> Option<Bounds<Pixels>> {
        let layout = self.layout.as_ref()?;
        let origin = self.bounds?.origin - point(px(0.), self.scroll_y);
        let a = layout.position(range.start);
        let mut b = layout.position(range.end);
        if b.y != a.y {
            b = point(a.x + px(1.), a.y);
        }
        Some(Bounds::from_corners(origin + a, origin + point(b.x, b.y + layout.line_height)))
    }

    pub fn index_for_screen(&self, p: Point<Pixels>) -> usize {
        let (Some(layout), Some(bounds)) = (self.layout.as_ref(), self.bounds) else {
            return 0;
        };
        let local = p - bounds.origin + point(px(0.), self.scroll_y);
        layout.index_for(local).min(self.content.len())
    }
}

/// Paints the Composer's field and registers it as the window's text input.
pub struct FieldElement {
    pub composer: Entity<Composer>,
    pub font: Font,
    pub font_size: Pixels,
    pub line_height: Pixels,
    pub color: Hsla,
    pub placeholder: SharedString,
    pub placeholder_color: Hsla,
    pub cursor_color: Hsla,
    pub selection_color: Hsla,
    pub interim_color: Hsla,
}

pub struct FieldPrepaint {
    layout: FieldLayout,
    quads: Vec<PaintQuad>,
    cursor: Option<PaintQuad>,
}

fn text_runs(content: &str, marked: Option<Range<usize>>, interim: Option<(Range<usize>, Hsla)>, font: &Font, color: Hsla) -> impl Fn(Range<usize>) -> Vec<TextRun> {
    let len = content.len();
    let font = font.clone();
    move |r: Range<usize>| {
        let base = TextRun { len: 0, font: font.clone(), color, background_color: None, underline: None, strikethrough: None };
        let mut cuts = vec![r.start, r.end];
        for m in marked.iter().chain(interim.as_ref().map(|i| &i.0)) {
            cuts.push(m.start.clamp(r.start, r.end));
            cuts.push(m.end.clamp(r.start, r.end));
        }
        cuts.sort();
        cuts.dedup();
        let mut runs = Vec::new();
        for w in cuts.windows(2) {
            let (a, b) = (w[0], w[1]);
            if b <= a || b > len {
                continue;
            }
            let mut run = TextRun { len: b - a, ..base.clone() };
            if let Some((i, c)) = &interim
                && a >= i.start
                && b <= i.end
            {
                run.color = *c;
            }
            if marked.as_ref().is_some_and(|m| a >= m.start && b <= m.end) {
                run.underline = Some(UnderlineStyle { color: Some(color), thickness: px(1.), wavy: false });
            }
            runs.push(run);
        }
        if runs.is_empty() {
            runs.push(base);
        }
        runs
    }
}

impl Element for FieldElement {
    type RequestLayoutState = ();
    type PrepaintState = FieldPrepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let content = self.composer.read(cx).field.content.clone();
        let text = if content.is_empty() { self.placeholder.to_string() } else { content };
        let (font, font_size, line_height, color) = (self.font.clone(), self.font_size, self.line_height, self.color);
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        let id = window.request_measured_layout(style, move |known: Size<Option<Pixels>>, available, window, _cx| {
            let width = known.width.or(match available.width {
                gpui::AvailableSpace::Definite(w) => Some(w),
                _ => None,
            });
            let layout = shape(&text, text_runs(&text, None, None, &font, color), font_size, line_height, width, window);
            let rows = layout.rows.clamp(1, max_lines(window.viewport_size().height, line_height));
            size(width.unwrap_or(px(0.)), line_height * rows as f32)
        });
        (id, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> FieldPrepaint {
        let field = &self.composer.read(cx).field;
        let placeholder = field.content.is_empty();
        let (text, color) = if placeholder {
            (self.placeholder.to_string(), self.placeholder_color)
        } else {
            (field.content.clone(), self.color)
        };
        let marked = if placeholder { None } else { field.marked.clone() };
        let interim = if placeholder { None } else { field.interim.clone().filter(|r| r.end <= text.len()).map(|r| (r, self.interim_color)) };
        let layout = shape(&text, text_runs(&text, marked, interim, &self.font, color), self.font_size, self.line_height, Some(bounds.size.width), window);
        let lh = self.line_height;

        // Keep the cursor's row inside the visible rows.
        let cursor = if placeholder { 0 } else { field.cursor() };
        let cp = layout.position(cursor);
        let mut scroll = field.scroll_y;
        let visible = bounds.size.height;
        if cp.y < scroll {
            scroll = cp.y;
        } else if cp.y + lh > scroll + visible {
            scroll = cp.y + lh - visible;
        }
        let max_scroll = (lh * layout.rows as f32 - visible).max(px(0.));
        scroll = scroll.clamp(px(0.), max_scroll);
        let origin = bounds.origin - point(px(0.), scroll);

        let mut quads = Vec::new();
        let sel = field.selected.clone();
        if !placeholder && !sel.is_empty() {
            let a = layout.position(sel.start);
            let b = layout.position(sel.end);
            let right = bounds.size.width;
            let rect = |x0: Pixels, x1: Pixels, y: Pixels| {
                fill(Bounds::from_corners(origin + point(x0, y), origin + point(x1.max(x0 + px(4.)), y + lh)), self.selection_color)
            };
            if a.y == b.y {
                quads.push(rect(a.x, b.x, a.y));
            } else {
                quads.push(rect(a.x, right, a.y));
                let mut y = a.y + lh;
                while y < b.y {
                    quads.push(rect(px(0.), right, y));
                    y += lh;
                }
                quads.push(rect(px(0.), b.x, b.y));
            }
        }
        let cursor_quad = (sel.is_empty() || placeholder)
            .then(|| fill(Bounds::new(origin + point(cp.x, cp.y + px(3.)), size(px(1.5), lh - px(6.))), self.cursor_color));

        let composer = self.composer.clone();
        composer.update(cx, |c, _| c.field.scroll_y = scroll);
        FieldPrepaint { layout, quads, cursor: cursor_quad }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        prepaint: &mut FieldPrepaint,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = self.composer.read(cx).focus_handle(cx);
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.composer.clone()), cx);
        let scroll = self.composer.read(cx).field.scroll_y;
        let origin = bounds.origin - point(px(0.), scroll);
        let lh = self.line_height;
        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
            for q in prepaint.quads.drain(..) {
                window.paint_quad(q);
            }
            for (i, (line, _)) in prepaint.layout.lines.iter().enumerate() {
                let y = lh * prepaint.layout.first_row[i] as f32;
                line.paint(origin + point(px(0.), y), lh, gpui::TextAlign::Left, None, window, cx).ok();
            }
            if focus.is_focused(window)
                && let Some(c) = prepaint.cursor.take()
            {
                window.paint_quad(c);
            }
        });
        let layout = std::mem::replace(&mut prepaint.layout, FieldLayout { lines: Vec::new(), first_row: Vec::new(), rows: 0, line_height: lh });
        // With the placeholder shown, offset 0 still maps to the origin, which
        // is all the IME needs to place its window before the first character.
        self.composer.update(cx, |c, _| {
            c.field.layout = Some(layout);
            c.field.bounds = Some(bounds);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(s: &str) -> Field {
        Field { content: s.into(), ..Default::default() }
    }

    #[test]
    fn words_and_lines() {
        let f = field("let ring = new\nsecond line");
        assert_eq!(f.prev_word(9), 4);
        assert_eq!(f.prev_word(10), 9);
        assert_eq!(f.next_word(4), 8);
        assert_eq!(f.line_start(20), 15);
        assert_eq!(f.line_end(2), 14);
        assert_eq!(f.line_end(16), f.content.len());
    }

    #[test]
    fn utf16_offsets_round_trip() {
        let f = field("e\u{1F642}\u{6F22}x");
        assert_eq!(f.offset_to_utf16(f.content.len()), 5);
        assert_eq!(f.offset_from_utf16(3), 5);
        assert_eq!(f.range_from_utf16(&(1..4)), 1..8);
    }

    fn at(s: &str, cursor: usize) -> Field {
        let mut f = field(s);
        f.move_to(cursor);
        f
    }

    /// Deletes what `range` picks out, as the key's action does.
    fn apply(f: &mut Field, range: fn(&Field) -> Range<usize>) {
        let r = range(f);
        f.edit(r, "", EditKind::Other);
    }

    #[test]
    fn delete_to_line_start_on_one_line_takes_everything_before_the_cursor() {
        let mut f = at("hello world", 11);
        apply(&mut f, Field::to_line_start_range);
        assert_eq!(f.content, "");
        let mut f = at("hello world", 6);
        apply(&mut f, Field::to_line_start_range);
        assert_eq!(f.content, "world");
        assert_eq!(f.cursor(), 0);
    }

    #[test]
    fn delete_to_line_start_stops_at_the_line_then_takes_the_newline() {
        let mut f = at("first\nsecond line", 17);
        apply(&mut f, Field::to_line_start_range);
        assert_eq!(f.content, "first\n");
        assert_eq!(f.cursor(), 6);
        // At the start of the line: the newline before it goes, joining the lines.
        apply(&mut f, Field::to_line_start_range);
        assert_eq!(f.content, "first");
        assert_eq!(f.cursor(), 5);
        // And then the line above.
        apply(&mut f, Field::to_line_start_range);
        assert_eq!(f.content, "");
        // At the very start there is nothing to take.
        assert!(f.to_line_start_range().is_empty());
    }

    #[test]
    fn delete_to_line_start_takes_a_selection_instead() {
        let mut f = at("one two three", 4);
        f.select_to(7);
        apply(&mut f, Field::to_line_start_range);
        assert_eq!(f.content, "one  three");
    }

    #[test]
    fn delete_to_line_end_mirrors_it() {
        let mut f = at("first line\nsecond", 5);
        apply(&mut f, Field::to_line_end_range);
        assert_eq!(f.content, "first\nsecond");
        apply(&mut f, Field::to_line_end_range);
        assert_eq!(f.content, "firstsecond");
        assert_eq!(f.cursor(), 5);
    }

    #[test]
    fn word_deletes_either_side() {
        let mut f = at("fix the composer keys", 16);
        apply(&mut f, Field::word_left_range);
        assert_eq!(f.content, "fix the  keys");
        assert_eq!(f.cursor(), 8);
        // Forward skips the spaces and takes the next word.
        apply(&mut f, Field::word_right_range);
        assert_eq!(f.content, "fix the ");
        let mut f = at("alpha beta", 5);
        apply(&mut f, Field::word_right_range);
        assert_eq!(f.content, "alpha");
    }

    #[test]
    fn unicode_is_deleted_whole() {
        // A family emoji is one grapheme of several code points; an accented
        // letter written as e + combining acute is one grapheme of two.
        let fam = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
        let s = format!("caf\u{65}\u{301} {fam}");
        let mut f = at(&s, s.len());
        apply(&mut f, Field::char_left_range);
        assert_eq!(f.content, "caf\u{65}\u{301} ");
        apply(&mut f, Field::char_left_range);
        apply(&mut f, Field::char_left_range);
        assert_eq!(f.content, "caf");
        let mut f = at("\u{6F22}\u{5B57} \u{4ED6}\n\u{1F642}x", 0);
        let end = f.line_end(0);
        assert_eq!(&f.content[..end], "\u{6F22}\u{5B57} \u{4ED6}");
        f.move_to(f.content.len());
        assert_eq!(f.line_start(f.cursor()), end + 1);
        apply(&mut f, Field::to_line_start_range);
        assert_eq!(f.content, "\u{6F22}\u{5B57} \u{4ED6}\n");
    }

    #[test]
    fn typing_undoes_as_one_step_and_redoes() {
        let mut f = field("");
        for ch in ["h", "e", "y"] {
            let c = f.cursor();
            f.edit(c..c, ch, EditKind::Typing);
        }
        assert_eq!(f.content, "hey");
        // A cursor move ends the run; the next word is a new step.
        f.move_to(3);
        f.edit(3..3, " you", EditKind::Typing);
        apply(&mut f, Field::to_line_start_range);
        assert_eq!(f.content, "");
        assert!(f.undo());
        assert_eq!(f.content, "hey you");
        assert_eq!(f.cursor(), 7);
        assert!(f.undo());
        assert_eq!(f.content, "hey");
        assert!(f.undo());
        assert_eq!(f.content, "");
        assert!(!f.undo());
        assert!(f.redo());
        assert!(f.redo());
        assert_eq!(f.content, "hey you");
        // A new edit drops what could have been redone.
        f.edit(7..7, "!", EditKind::Typing);
        assert!(!f.redo());
        assert!(f.undo());
        assert_eq!(f.content, "hey you");
    }

    #[test]
    fn backspaces_in_a_row_undo_together() {
        let mut f = at("hello", 5);
        for _ in 0..3 {
            let r = f.char_left_range();
            f.edit(r, "", EditKind::Deleting);
        }
        assert_eq!(f.content, "he");
        assert!(f.undo());
        assert_eq!(f.content, "hello");
    }

    #[test]
    fn selection_flips_when_dragged_backwards() {
        let mut f = field("hello world");
        f.move_to(5);
        f.select_to(0);
        assert_eq!(f.selected, 0..5);
        assert!(f.reversed);
        assert_eq!(f.cursor(), 0);
        f.replace(f.selected.clone(), "bye");
        assert_eq!(f.content, "bye world");
        assert_eq!(f.cursor(), 3);
    }
}
