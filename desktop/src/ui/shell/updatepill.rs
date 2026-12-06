// "Update ready": a quiet card at the foot of the sidebar, above the account,
// once the app has installed a newer build of itself (src/update/). The
// running app is untouched until it restarts, so the card is the one thing
// that says an update is waiting, and its button is the restart. Nothing is
// shown while checking or downloading: that is the app's business, not the
// person's, until there is something to do.

use super::Shell;
use super::sidebar::CARD;
use super::tint::{Tint, square_at};
use crate::theme;
use gpui::{AnyElement, ClickEvent, Context, FontWeight, IntoElement, div, prelude::*, px, rgb};

impl Shell {
    pub(super) fn update_pill(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !matches!(crate::update::state::get(cx).map(|u| &u.phase), Some(crate::update::Phase::Ready(_))) {
            return None;
        }
        let t = theme::calm();
        let restart = div()
            .id("update-restart")
            .flex_none()
            .h(px(26.))
            .px(px(11.))
            .rounded(px(8.))
            .bg(t.text)
            .text_color(rgb(0xffffff))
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
                .px(px(8.))
                .py(px(7.))
                .rounded(px(12.))
                .bg(rgb(CARD))
                .flex()
                .items_center()
                .gap(px(10.))
                .child(square_at("arrows-clockwise", Tint::Green, 26., 8., 14.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .child(div().text_size(px(13.5)).font_weight(FontWeight::MEDIUM).child("Update ready"))
                        .child(div().text_size(px(12.)).text_color(t.text3).overflow_hidden().text_ellipsis().child("Restart to finish")),
                )
                .child(restart)
                .into_any_element(),
        )
    }
}
