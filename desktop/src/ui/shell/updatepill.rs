// "Update ready": a quiet card at the foot of the sidebar, above its hairline,
// once the app has installed a newer build of itself (src/update/). The
// running app is untouched until it restarts, so the card is the one thing
// that says an update is waiting, and its button is the restart. Nothing is
// shown while checking or downloading: that is the app's business, not the
// person's, until there is something to do.

use super::Shell;
use crate::theme;
use gpui::{AnyElement, ClickEvent, Context, FontWeight, IntoElement, div, prelude::*, px, relative};

/// The card's soft clay edge and its light warm fill.
fn edge() -> gpui::Rgba {
    theme::pick(0xe9b49c, 0x4a2414)
}
fn fill() -> gpui::Rgba {
    theme::pick(0xfbf3ee, 0x140904)
}

impl Shell {
    pub(super) fn update_pill(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !matches!(crate::update::state::get(cx).map(|u| &u.phase), Some(crate::update::Phase::Ready(_))) {
            return None;
        }
        let t = theme::calm();
        let restart = div()
            .id("update-restart")
            .flex_none()
            .mt(px(10.))
            .h(px(30.))
            .px(px(12.))
            .rounded(px(15.))
            .bg(t.text)
            .text_color(t.canvas)
            .text_size(px(12.5))
            .font_weight(FontWeight::MEDIUM)
            .flex()
            .items_center()
            .cursor_pointer()
            .hover(|s| s.bg(t.text2))
            .child("Restart")
            .on_click(cx.listener(|_, _: &ClickEvent, _, cx| crate::update::restart(cx)));
        Some(
            div()
                .id("update-ready")
                .flex_none()
                .mt(px(8.))
                .px(px(14.))
                .py(px(12.))
                .rounded(px(12.))
                .border_1()
                .border_color(edge())
                .bg(fill())
                .flex()
                .flex_col()
                .items_start()
                .child(div().text_size(px(13.5)).font_weight(FontWeight::MEDIUM).child("Update ready"))
                .child(
                    div()
                        .mt(px(4.))
                        .text_size(px(12.5))
                        .line_height(relative(1.45))
                        .text_color(t.text2)
                        .child("A new kunai is downloaded. Restart when you like; running work is never cut off."),
                )
                .child(restart)
                .into_any_element(),
        )
    }
}
