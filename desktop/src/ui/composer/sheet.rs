// The New session sheet (design: kunai-notes/designs/new-session-astra): the
// white sheet of the composer, which the shell sets inside its own outer edge
// with the destination line under it (ui/shell/home.rs). Only the text and the
// toolbar are drawn here: + to attach, the permission mode, then on the right
// the model, its effort as four bars, the mic and Send. The account is not in
// this toolbar: on the New session screen it closes the destination line.

use super::{Composer, Menu, YOLO, mode_word};
use crate::assets::icon;
use crate::theme;
use crate::ui::brand;
use gpui::{AnyElement, Context, FontWeight, SharedString, Stateful, div, prelude::*, px, svg};

/// The draft: Inter 17/25.
pub(super) const DRAFT_SIZE: f32 = 17.;
pub(super) const DRAFT_LINE: f32 = 25.;

/// How many of the four bars an effort fills. Five levels share four bars:
/// X-High and Max both fill them all, and the menu names which.
pub fn effort_bars(id: &str) -> usize {
    match id {
        "low" => 1,
        "medium" => 2,
        "" | "high" => 3,
        _ => 4,
    }
}

/// A 34-high control of the toolbar: 9 across, 8 between, radius 7, the
/// hover overlay, and the same overlay while its menu is open.
pub(super) fn control(id: &'static str, open: bool) -> Stateful<gpui::Div> {
    let a = theme::astra();
    div()
        .id(id)
        .relative()
        .flex_none()
        .h(px(34.))
        .px(px(9.))
        .rounded(px(7.))
        .flex()
        .items_center()
        .gap(px(8.))
        .cursor_pointer()
        .when(open, |d| d.bg(a.hover))
        .hover(move |s| s.bg(a.hover))
}

/// The 14px chevron every picker ends with; it turns over while its menu is
/// open.
pub fn chevron(open: bool) -> gpui::Svg {
    svg().path(icon(if open { "a-up-c" } else { "a-down-c" })).size(px(14.)).flex_none().text_color(theme::astra().muted)
}

impl Composer {
    /// Whether one of the sheet's menus is open, so the screen under it can
    /// step back while it is.
    pub fn menu_open(&self) -> bool {
        self.menu.is_some()
    }
}

impl Composer {
    pub(super) fn render_sheet(
        &mut self,
        field: super::field::FieldElement,
        action: Stateful<gpui::Div>,
        chips: Option<AnyElement>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let a = theme::astra();
        let attach = self.server.is_some();
        let bar = if let Some(hint) = self.render_voice_hint() {
            // Held: the bar becomes the voice bar, as in the conversation.
            let right = div().flex_none().ml_auto().flex().items_center().gap(px(4.)).child(self.render_mic(cx)).child(action);
            div().flex().items_center().gap(px(12.)).h(px(49.)).px(px(13.)).pb(px(13.)).child(hint).child(right)
        } else {
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .h(px(49.))
                .px(px(13.))
                .pb(px(13.))
                .text_size(px(13.5))
                .text_color(a.soft)
                .when(attach, |d| {
                    d.child(
                        div()
                            .id("attach")
                            .flex_none()
                            .size(px(36.))
                            .rounded(px(11.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(move |s| s.bg(a.hover))
                            .child(svg().path(icon("a-plus")).size(px(21.)).text_color(a.soft))
                            .on_click(cx.listener(|this, _, _, cx| this.pick_files(cx))),
                    )
                })
                .child(self.sheet_mode(cx))
                .child(div().flex_1())
                .when(!self.model_label.is_empty(), |d| d.child(self.sheet_model(cx)))
                .when(!self.choices.provider, |d| d.child(self.sheet_effort(cx)))
                .child(self.render_mic(cx))
                .child(action)
        };
        div()
            .id("composer-box")
            .relative()
            .w_full()
            .bg(a.surface)
            .rounded_tl(px(21.))
            .rounded_tr(px(21.))
            .rounded_bl(px(16.))
            .rounded_br(px(16.))
            .border_b_1()
            .border_color(a.line)
            .when(attach, |d| {
                d.on_drop(cx.listener(|this, paths: &gpui::ExternalPaths, _, cx| this.attach_paths(paths.paths().to_vec(), cx)))
            })
            .children(chips)
            .child(
                self.field_area(cx)
                    .pt(px(20.))
                    .px(px(22.))
                    .pb(px(8.))
                    .min_h(px(107.))
                    .text_size(px(DRAFT_SIZE))
                    .line_height(px(DRAFT_LINE))
                    .child(field),
            )
            .child(bar)
            .into_any_element()
    }

    fn sheet_mode(&self, cx: &mut Context<Self>) -> Stateful<gpui::Div> {
        let a = theme::astra();
        // Nothing chosen is the server's default, which is Auto.
        let mode = if self.choices.mode.is_empty() { "auto" } else { self.choices.mode.as_str() };
        let ink = if mode == YOLO { theme::calm().yolo } else { a.soft };
        let open = self.menu == Some(Menu::Mode);
        control("settings", open)
            .child(svg().path(icon("a-auto")).size(px(18.)).text_color(ink))
            .when_some(mode_word(mode), |d, l| d.child(div().font_weight(FontWeight::MEDIUM).text_color(ink).child(l)))
            .child(chevron(open))
            .on_click(cx.listener(|this, _, _, cx| this.toggle(Menu::Mode, cx)))
            .when(open, |d| d.child(self.render_menu(Menu::Mode, cx)))
    }

    fn sheet_model(&self, cx: &mut Context<Self>) -> Stateful<gpui::Div> {
        let a = theme::astra();
        let open = self.menu == Some(Menu::Model);
        control("model", open)
            .text_size(px(14.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(a.ink)
            .child(brand::mark(self.choices.brand, 18.))
            .child(SharedString::from(self.model_label.clone()))
            .child(chevron(open))
            .on_click(cx.listener(|this, _, _, cx| {
                let opening = this.menu != Some(Menu::Model);
                this.toggle(Menu::Model, cx);
                if opening && this.menu == Some(Menu::Model) {
                    cx.emit(super::ComposerEvent::ModelsOpened);
                }
            }))
            .when(open, |d| d.child(self.render_menu(Menu::Model, cx)))
    }

    /// Four ascending bars, as many filled as the effort is high; the rest
    /// at 30%. Click for the levels by name.
    fn sheet_effort(&self, cx: &mut Context<Self>) -> Stateful<gpui::Div> {
        let a = theme::astra();
        let open = self.menu == Some(Menu::Effort);
        let filled = effort_bars(&self.choices.effort);
        // Each bar is a 2.5 stroke with round caps on a 16 grid: x 2, 6, 10,
        // 14, from y 13 up to 11, 8, 5, 2.
        let mut bars = div().relative().size(px(16.));
        for i in 0..4 {
            let top = 11. - 3. * i as f32 - 1.25;
            bars = bars.child(
                div()
                    .absolute()
                    .left(px(2. + 4. * i as f32 - 1.25))
                    .top(px(top))
                    .w(px(2.5))
                    .h(px(13. + 1.25 - top))
                    .rounded(px(1.25))
                    .bg(a.soft)
                    .when(i >= filled, |d| d.opacity(0.3)),
            );
        }
        let label = super::effort_label(&self.choices.effort).unwrap_or_else(|| "Default".into());
        control("effort", open)
            .px(px(6.))
            .ml(px(-5.))
            .child(bars)
            .tooltip(move |_, cx| crate::ui::tip::tip(format!("Effort \u{b7} {label}"), None, cx))
            .on_click(cx.listener(|this, _, _, cx| this.toggle(Menu::Effort, cx)))
            .when(open, |d| d.child(self.render_menu(Menu::Effort, cx)))
    }
}

#[cfg(test)]
mod tests {
    use super::effort_bars;

    #[test]
    fn effort_fills_the_bars_in_order() {
        assert_eq!(effort_bars("low"), 1);
        assert_eq!(effort_bars("medium"), 2);
        assert_eq!(effort_bars("high"), 3);
        assert_eq!(effort_bars(""), 3, "the server's default reads as high");
        assert_eq!(effort_bars("xhigh"), 4);
        assert_eq!(effort_bars("max"), 4);
    }
}
