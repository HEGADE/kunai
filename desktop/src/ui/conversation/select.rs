// Selecting text in the conversation, across paragraphs, and copying it.
//
// GPUI's text elements paint text and nothing else: there is no selection to
// borrow. So every piece of text the conversation draws (a paragraph, a code
// block, a bubble, a tool's output) is wrapped in `Selectable`, which registers
// its laid-out text under a key that sorts in document order, and paints the
// part of the selection that falls inside it. The view owns one `Selection`
// and drives it from the mouse: press starts it on whatever text is under the
// pointer, dragging extends it across as many pieces as it passes, and Copy
// joins the selected parts of each piece with blank lines between them.

use gpui::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, Hsla, InspectorElementId, LayoutId, Pixels,
    Point, SharedString, TextLayout, Window, fill, point, px,
};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

/// Where a piece of text sits in the conversation: its row, then its order
/// within the row. Sorting keys sorts the text the way it reads.
pub type SelKey = (usize, usize);

#[derive(Default)]
pub struct Selection {
    pub anchor: Option<(SelKey, usize)>,
    pub focus: Option<(SelKey, usize)>,
    pub dragging: bool,
    /// The text of every piece drawn so far, so a selection that runs past
    /// what is on screen can still be copied whole.
    texts: BTreeMap<SelKey, SharedString>,
    /// The pieces laid out in the current frame, for finding the pointer.
    visible: Vec<(SelKey, TextLayout)>,
}

pub type SelHandle = Rc<RefCell<Selection>>;

impl Selection {
    /// A new frame is being laid out: what was visible may not be any more.
    pub fn begin_frame(&mut self) {
        self.visible.clear();
    }

    /// Forgets everything (another session, or rows renumbered).
    pub fn reset(&mut self) {
        self.anchor = None;
        self.focus = None;
        self.dragging = false;
        self.texts.clear();
        self.visible.clear();
    }

    pub fn clear(&mut self) {
        self.anchor = None;
        self.focus = None;
    }

    pub fn is_empty(&self) -> bool {
        match (self.anchor, self.focus) {
            (Some(a), Some(f)) => a == f,
            _ => true,
        }
    }

    /// The selection in reading order.
    fn ordered(&self) -> Option<((SelKey, usize), (SelKey, usize))> {
        let (a, f) = (self.anchor?, self.focus?);
        Some(if a <= f { (a, f) } else { (f, a) })
    }

    /// The byte range of `key`'s text that is selected, if any.
    fn range_in(&self, key: SelKey, len: usize) -> Option<(usize, usize)> {
        let (start, end) = self.ordered()?;
        if key < start.0 || key > end.0 {
            return None;
        }
        let s = if key == start.0 { start.1 } else { 0 };
        let e = if key == end.0 { end.1 } else { len };
        (s < e).then_some((s.min(len), e.min(len)))
    }

    /// The piece of text under (or nearest above) a window position, and the
    /// byte offset in it. Past the end of a piece is its end; above the first
    /// visible piece is its start.
    pub fn hit(&self, p: Point<Pixels>) -> Option<(SelKey, usize)> {
        // Directly over a piece is that piece. Pieces side by side (a
        // table's cells) share a top, and the rule below would hand the
        // pointer to the rightmost of them wherever it was.
        if let Some(exact) = self.hit_exact(p) {
            return Some(exact);
        }
        let mut best: Option<(SelKey, usize)> = None;
        for (key, layout) in &self.visible {
            let b = layout.bounds();
            if p.y < b.top() {
                continue;
            }
            let ix = if p.y > b.bottom() {
                layout.len()
            } else if p.x < b.left() && p.y <= b.top() + layout.line_height() {
                0
            } else {
                match layout.index_for_position(p) {
                    Ok(i) | Err(i) => i,
                }
            };
            if best.is_none_or(|(k, _)| *key > k) {
                best = Some((*key, ix));
            }
        }
        best.or_else(|| self.visible.iter().map(|(k, _)| *k).min().map(|k| (k, 0)))
    }

    /// The piece directly under a position, for starting a selection: a press
    /// between paragraphs starts nothing.
    pub fn hit_exact(&self, p: Point<Pixels>) -> Option<(SelKey, usize)> {
        self.visible.iter().find(|(_, l)| l.bounds().contains(&p)).map(|(k, l)| {
            (*k, match l.index_for_position(p) {
                Ok(i) | Err(i) => i,
            })
        })
    }

    /// The word around an offset in a piece, for a double click.
    pub fn word_at(&self, key: SelKey, ix: usize) -> Option<(usize, usize)> {
        let text = self.texts.get(&key)?;
        let is_word = |c: char| c.is_alphanumeric() || c == '_';
        let ix = ix.min(text.len());
        let start = text[..ix].char_indices().rev().take_while(|(_, c)| is_word(*c)).last().map(|(i, _)| i).unwrap_or(ix);
        let end = text[ix..].char_indices().find(|(_, c)| !is_word(*c)).map(|(i, _)| ix + i).unwrap_or(text.len());
        Some((start, end))
    }

    pub fn len_of(&self, key: SelKey) -> usize {
        self.texts.get(&key).map(|t| t.len()).unwrap_or(0)
    }

    /// The selected text, pieces joined by blank lines.
    pub fn text(&self) -> Option<String> {
        let (start, end) = self.ordered()?;
        let mut parts = Vec::new();
        for (key, text) in self.texts.range(start.0..=end.0) {
            if let Some((s, e)) = self.range_in(*key, text.len())
                && text.is_char_boundary(s)
                && text.is_char_boundary(e)
            {
                parts.push(text[s..e].replace('\u{2009}', ""));
            }
        }
        let out = parts.join("\n\n");
        (!out.is_empty()).then_some(out)
    }
}

/// The colour of selected text's background.
pub fn highlight() -> Hsla {
    gpui::hsla(217. / 360., 0.7, 0.55, 0.22)
}

/// A text element that takes part in the conversation's selection.
pub struct Selectable {
    key: SelKey,
    text: SharedString,
    layout: TextLayout,
    inner: AnyElement,
    sel: SelHandle,
}

impl Selectable {
    /// `layout` must be the layout of the text element `inner` draws.
    pub fn new(sel: &SelHandle, key: SelKey, text: SharedString, layout: TextLayout, inner: AnyElement) -> Self {
        Selectable { key, text, layout, inner, sel: sel.clone() }
    }
}

impl Element for Selectable {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.inner.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.inner.prepaint(window, cx);
        let mut sel = self.sel.borrow_mut();
        sel.texts.insert(self.key, self.text.clone());
        sel.visible.push((self.key, self.layout.clone()));
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        // The text first, then the selection over it. The tint is translucent,
        // so the words show through, and drawn last it also covers what the
        // text paints for itself: an inline code span fills its own grey
        // background, which used to bury the tint, so selected code looked
        // unselected even though it was in the selection and in the copy.
        self.inner.paint(window, cx);
        let range = self.sel.borrow().range_in(self.key, self.text.len());
        if let Some((s, e)) = range
            && let (Some(a), Some(b)) = (self.layout.position_for_index(s), self.layout.position_for_index(e))
        {
            let lh = self.layout.line_height();
            let (left, right) = (bounds.left(), bounds.right());
            let rect = |x0: Pixels, x1: Pixels, y: Pixels| {
                fill(Bounds::from_corners(point(x0, y), point(x1.max(x0 + px(3.)), y + lh)), highlight())
            };
            if a.y == b.y {
                window.paint_quad(rect(a.x, b.x, a.y));
            } else {
                window.paint_quad(rect(a.x, right, a.y));
                let mut y = a.y + lh;
                while y + px(0.5) < b.y {
                    window.paint_quad(rect(left, right, y));
                    y += lh;
                }
                window.paint_quad(rect(left, b.x, b.y));
            }
        }
    }
}
