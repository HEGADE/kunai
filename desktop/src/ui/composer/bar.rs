// The row under the text and its three pills: the permission mode on the left,
// the account and the model (with its effort) on the right. Each opens its
// menu (menu.rs). While the mic is held the row becomes the voice bar.

use super::{Composer, Menu, YOLO, YOLO_INK, icon_button, mode_word};
use crate::assets::icon;
use crate::theme;
use crate::ui::brand;
use gpui::{AnyElement, Context, FontWeight, InteractiveElement, ParentElement, SharedString, Stateful, Styled, div, prelude::*, px, rgb, svg};

/// What the account pill says: the account, or while a move is under way the
/// one it is going to, with an ellipsis, so a pick that takes a second or two
/// reads as happening rather than as ignored.
pub(super) fn account_label(account: &str, moving: bool) -> String {
    if moving { format!("{account}\u{2026}") } else { account.to_string() }
}

impl Composer {
    /// The bar under the text. While the mic is held it BECOMES the voice bar
    /// (design VO1): how to stop on the left, the waveform, timer, mic and the
    /// dimmed Send on the right, and nothing else. Adding the voice pieces to
    /// the ordinary bar crammed the hint against the mode pill and the
    /// waveform against the model. The right side never shrinks, so on a
    /// narrow window the hint is what gives way; the mic and Send stay where
    /// they were, so the button being held does not move under the pointer.
    pub(super) fn render_bar(&self, action: Stateful<gpui::Div>, cx: &mut Context<Self>) -> AnyElement {
        let row = div().flex().items_center().gap(px(2.)).pt(px(6.)).px(px(10.)).pb(px(10.));
        // The hint is there exactly while the mic is held.
        if let Some(hint) = self.render_voice_hint() {
            let right = div().flex_none().ml_auto().flex().items_center().gap(px(6.)).child(self.render_mic(cx)).child(action);
            // The tallest pill is 36px, so the row keeps that height (52 with
            // its padding) and the box does not jump as a hold starts or ends.
            return row.min_h(px(52.)).gap(px(12.)).child(hint).child(right).into_any_element();
        }
        let context = (self.session.is_some() && self.context.1 > 0).then(|| self.render_context(cx));
        let has_model = !self.model_label.is_empty();
        row.when(self.server.is_some(), |d| {
            d.child(icon_button("attach", "plus", 18.).on_click(cx.listener(|this, _, _, cx| this.pick_files(cx))))
        })
        .child(self.mode_pill(cx))
        .child(
            div()
                .ml_auto()
                .flex()
                .items_center()
                .gap(px(6.))
                .children(context)
                .children(self.account_pill(cx))
                .when(has_model, |d| d.child(self.model_pill(cx)))
                .child(self.render_mic(cx))
                .child(action),
        )
        .into_any_element()
    }

    pub(super) fn model_pill(&self, cx: &mut Context<Self>) -> Stateful<gpui::Div> {
        let t = theme::calm();
        div()
            .id("model")
            .relative()
            .flex()
            .items_center()
            .gap(px(6.))
            .h(px(36.))
            .px(px(10.))
            .rounded(px(11.))
            .cursor_pointer()
            .hover(|s| s.bg(theme::calm().sunk))
            .text_size(px(14.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(t.text)
            .child(brand::mark(self.choices.brand, 15.))
            .child(SharedString::from(self.model_label.clone()))
            .when_some(self.effort_label.clone(), |d, e| {
                d.child(div().font_weight(FontWeight::NORMAL).text_color(t.text3).child(SharedString::from(e)))
            })
            .child(svg().path(icon("caret-down")).size(px(14.)).text_color(t.text3))
            .on_click(cx.listener(|this, _, _, cx| {
                let opening = this.menu != Some(Menu::Model);
                this.toggle(Menu::Model, cx);
                if opening && this.menu == Some(Menu::Model) {
                    cx.emit(super::ComposerEvent::ModelsOpened);
                }
            }))
            .when(self.menu == Some(Menu::Model), |d| d.child(self.render_menu(Menu::Model, cx)))
    }

    /// The mode button always names the mode, as the web's pill does: the mode
    /// decides whether the next thing sent stops to ask, which is not a thing
    /// to leave for a menu to say. Yolo is said in its own ink.
    pub(super) fn mode_pill(&self, cx: &mut Context<Self>) -> Stateful<gpui::Div> {
        let t = theme::calm();
        let mode = self.choices.mode.as_str();
        let ink = if mode == YOLO { rgb(YOLO_INK) } else { t.text2 };
        div()
            .id("settings")
            .relative()
            .h(px(34.))
            .min_w(px(34.))
            .px(px(8.))
            .rounded(px(10.))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .cursor_pointer()
            .hover(|s| s.bg(theme::calm().sunk))
            .child(svg().path(icon("sliders-horizontal")).size(px(18.)).text_color(ink))
            .when_some(mode_word(mode), |d, l| d.child(div().text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(ink).child(l)))
            .on_click(cx.listener(|this, _, _, cx| this.toggle(Menu::Mode, cx)))
            .when(self.menu == Some(Menu::Mode), |d| d.child(self.render_menu(Menu::Mode, cx)))
    }

    /// The account, beside the model it pays for. Shown only when the machine
    /// has more than one to choose from, as on the web. Opening it asks the
    /// shell for each account's quota, so the menu can say which have room.
    pub(super) fn account_pill(&self, cx: &mut Context<Self>) -> Option<Stateful<gpui::Div>> {
        if self.choices.accounts.len() < 2 || self.choices.account.is_empty() {
            return None;
        }
        let t = theme::calm();
        let moving = self.choices.moving;
        Some(
            div()
                .id("account")
                .relative()
                .flex()
                .items_center()
                .gap(px(5.))
                .h(px(34.))
                .max_w(px(170.))
                .px(px(8.))
                .rounded(px(10.))
                .cursor_pointer()
                .hover(|s| s.bg(theme::calm().sunk))
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if moving { t.text3 } else { t.text2 })
                .child(svg().path(icon("user-circle")).size(px(17.)).flex_none().text_color(t.text3))
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(SharedString::from(account_label(&self.choices.account, moving))),
                )
                .child(svg().path(icon("caret-down")).size(px(13.)).flex_none().text_color(t.text3))
                .on_click(cx.listener(|this, _, _, cx| {
                    let opening = this.menu != Some(Menu::Account);
                    this.toggle(Menu::Account, cx);
                    if opening && this.menu == Some(Menu::Account) {
                        cx.emit(super::ComposerEvent::AccountsOpened);
                    }
                }))
                .when(self.menu == Some(Menu::Account), |d| d.child(self.render_menu(Menu::Account, cx))),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::account_label;

    #[test]
    fn the_pill_names_where_a_move_is_going() {
        assert_eq!(account_label("work", false), "work");
        assert_eq!(account_label("Grok", true), "Grok\u{2026}");
    }
}
