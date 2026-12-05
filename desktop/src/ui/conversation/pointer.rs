// Selecting text with the pointer and copying it.

use super::*;

impl ConversationView {
    pub(super) fn copy_selection(&mut self, _: &CopySelection, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self.sel.borrow().text() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    pub(super) fn on_mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let mut sel = self.sel.borrow_mut();
        match sel.hit_exact(ev.position) {
            Some((key, ix)) => {
                if ev.modifiers.shift && sel.anchor.is_some() {
                    sel.focus = Some((key, ix));
                } else if ev.click_count == 2 {
                    let (s, e) = sel.word_at(key, ix).unwrap_or((ix, ix));
                    sel.anchor = Some((key, s));
                    sel.focus = Some((key, e));
                } else if ev.click_count >= 3 {
                    let len = sel.len_of(key);
                    sel.anchor = Some((key, 0));
                    sel.focus = Some((key, len));
                } else {
                    sel.anchor = Some((key, ix));
                    sel.focus = Some((key, ix));
                }
                sel.dragging = ev.click_count == 1;
                drop(sel);
                window.focus(&self.focus_handle(cx), cx);
            }
            None => {
                if !sel.is_empty() {
                    sel.clear();
                }
            }
        }
        cx.notify();
    }

    pub(super) fn on_mouse_move(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let mut sel = self.sel.borrow_mut();
        if !sel.dragging || !ev.dragging() {
            sel.dragging = false;
            return;
        }
        if let Some(hit) = sel.hit(ev.position)
            && sel.focus != Some(hit)
        {
            sel.focus = Some(hit);
            drop(sel);
            cx.notify();
        }
    }

    pub(super) fn on_mouse_up(&mut self, _: &gpui::MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.sel.borrow_mut().dragging = false;
    }
}
