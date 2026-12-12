// A long message you sent folds in the log. Pasting a log or a file into the
// box used to put all of it in the conversation, so getting past it meant
// scrolling for minutes through text you already know. Past FOLD_LINES it shows
// its first lines under a fade, with "Show all" saying how much is hidden; open,
// "Show less" sits at the end, where the reader is when they want it.
//
// It is the same for a live message and one seeded on reopen: both are a
// turn's user message, and the fold is decided from the text alone.

use super::parts::{self, BubbleFold, ic};
use super::{ConversationView, theme};
use crate::theme::Theme;
use gpui::{AnyElement, Context, ElementId, FontWeight, IntoElement, ListOffset, ParentElement, Styled, div, prelude::*, px};

/// A message longer than this many lines folds.
pub(super) const FOLD_LINES: usize = 12;
/// Or longer than this many characters (one enormous line folds too).
pub(super) const FOLD_CHARS: usize = 2000;
/// What a folded message shows.
const SHOW_LINES: usize = 10;
const SHOW_CHARS: usize = 900;

/// A folded message's preview and its size in lines, or None when it is short
/// enough to show whole.
pub(super) fn fold(text: &str) -> Option<(String, usize)> {
    let lines = text.lines().count();
    let chars = text.chars().count();
    if lines <= FOLD_LINES && chars <= FOLD_CHARS {
        return None;
    }
    let mut preview: String = text.lines().take(SHOW_LINES).collect::<Vec<_>>().join("\n");
    if let Some((cut, _)) = preview.char_indices().nth(SHOW_CHARS) {
        preview.truncate(cut);
        preview.push('\u{2026}');
    }
    Some((preview, lines))
}

/// "312 lines", or the characters for a message that is one long line.
pub(super) fn size_label(text: &str, lines: usize) -> String {
    if lines > 1 {
        format!("{lines} lines")
    } else {
        let n = text.chars().count();
        format!("{n} characters")
    }
}

impl ConversationView {
    pub(super) fn render_user(&mut self, ix: usize, ti: usize, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(turn) = self.conversation.turns.get(ti) else { return div().into_any_element() };
        let Some(u) = turn.user.as_ref() else { return div().into_any_element() };
        let key = turn.key;
        let Some((preview, lines)) = fold(&u.text) else { return parts::user_bubble(u, &self.sel, ix, t, None) };
        let open = self.user_open.contains(&key);
        let label = if open { "Show less".to_string() } else { format!("Show all \u{b7} {}", size_label(&u.text, lines)) };
        let control = div()
            .id(ElementId::NamedInteger("user-fold".into(), key))
            .mt(px(6.))
            .flex()
            .items_center()
            .gap(px(5.))
            .text_size(px(13.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(t.text2)
            .cursor_pointer()
            .hover(|s| s.text_color(theme::calm().text))
            .child(label)
            .child(ic(if open { "caret-up" } else { "caret-down" }, 12., t.text3))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_user(ix, key, cx)))
            .into_any_element();
        let fold = BubbleFold { text: if open { u.text.clone() } else { preview }, faded: !open, control };
        parts::user_bubble(u, &self.sel, ix, t, Some(fold))
    }

    /// Opens or folds a long message where the reader is. The log follows its
    /// end while pinned there, so a message opened in that state would grow
    /// UP and push its own first lines off the top: the place is held first,
    /// so it grows down from where it was read. Folding a message whose top
    /// has scrolled away puts its top back in view instead of leaving the
    /// reader in whatever now fills the space it gave up.
    fn toggle_user(&mut self, ix: usize, key: u64, cx: &mut Context<Self>) {
        self.scroll_by(px(0.), cx);
        let open = !self.user_open.remove(&key);
        if open {
            self.user_open.insert(key);
        }
        // Selection keys hold offsets into the text shown, which just changed.
        self.sel.borrow_mut().reset();
        self.list.remeasure_items(ix..ix + 1);
        if !open && self.list.logical_scroll_top().item_ix >= ix {
            self.list.scroll_to(ListOffset { item_ix: ix, offset_in_item: px(0.) });
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_messages_do_not_fold() {
        assert!(fold("hello").is_none());
        let twelve = vec!["line"; FOLD_LINES].join("\n");
        assert!(fold(&twelve).is_none());
    }

    #[test]
    fn long_messages_fold_to_their_first_lines() {
        let text: String = (1..=312).map(|n| format!("line {n}")).collect::<Vec<_>>().join("\n");
        let (preview, lines) = fold(&text).unwrap();
        assert_eq!(lines, 312);
        assert_eq!(preview.lines().count(), SHOW_LINES);
        assert!(preview.starts_with("line 1\n"));
        assert_eq!(size_label(&text, lines), "312 lines");
    }

    #[test]
    fn one_enormous_line_folds_by_characters() {
        let text = "x".repeat(FOLD_CHARS + 1);
        let (preview, lines) = fold(&text).unwrap();
        assert_eq!(lines, 1);
        assert_eq!(preview.chars().count(), SHOW_CHARS + 1);
        assert!(preview.ends_with('\u{2026}'));
        assert_eq!(size_label(&text, lines), format!("{} characters", FOLD_CHARS + 1));
    }
}
