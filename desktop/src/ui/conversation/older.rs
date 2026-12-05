// The "Earlier messages" row at the top of the log, which pages older turns in.

use super::{ConversationEvent, ConversationView, spinner};
use crate::theme;
use gpui::{AnyElement, Context, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, div, prelude::*, px};

impl ConversationView {
    /// The top of what is loaded when older turns are on disk. Reaching it
    /// pages them in by itself (as scrolling up does on the web); it is also a
    /// button, so it never depends on a scroll gesture.
    ///
    /// The list only draws rows in or near the viewport, so being drawn IS
    /// having been reached. Asking the list where it is scrolled would be
    /// wrong as well as redundant: this runs inside the list's own layout,
    /// which holds its state borrowed, and the query panics.
    pub(super) fn render_older(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::calm();
        let loading = self.conversation.loading_older || self.older_asked;
        if !loading {
            self.older_asked = true;
            cx.spawn(async move |this, cx| {
                let _ = this.update(cx, |_, cx| cx.emit(ConversationEvent::LoadOlder));
            })
            .detach();
        }
        div()
            .flex()
            .justify_center()
            .child(
                div()
                    .id("older")
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(30.))
                    .px(px(12.))
                    .rounded(px(8.))
                    .text_size(px(13.))
                    .text_color(t.text3)
                    .when(!loading, |d| d.cursor_pointer().hover(|s| s.bg(theme::calm().sunk).text_color(theme::calm().text2)))
                    .when(loading, |d| d.child(spinner::Spinner::new("older-spin", t.line, t.text3)))
                    .child(if loading { "Loading earlier messages\u{2026}" } else { "Earlier messages" })
                    .on_click(cx.listener(|this, _, _, cx| {
                        if !this.conversation.loading_older && !this.older_asked {
                            this.older_asked = true;
                            cx.emit(ConversationEvent::LoadOlder);
                            cx.notify();
                        }
                    })),
            )
            .into_any_element()
    }
}
