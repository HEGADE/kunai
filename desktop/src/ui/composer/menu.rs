// The bar's menus: the model (with effort), the permission mode and the
// account, each opening upward from its button since the box sits at the
// bottom of the window. Same words as the web's composer; the look is Calm.

use super::{AccountChoice, Composer, ComposerEvent, EFFORTS, MODES, Menu, YOLO};
use crate::assets::icon;
use crate::theme;
use crate::ui::brand;
use crate::ui::tip::tip;
use gpui::{Anchor, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString, Styled, anchored, deferred, div, prelude::*, px, svg};

/// The Yolo row's info, for the part its one line cannot carry. The web's
/// `more` (web/src/lib/permissions.ts), word for word.
const YOLO_TITLE: &str = "Yolo mode";
const YOLO_MORE: &str = "Every other mode stops somewhere. This one does not: deleting files, \
git push, installing packages and network calls all run with no prompt, \
and it is not limited to this folder. The composer turns yellow while it is on.";

impl Composer {
    /// A menu that opens upward from its button, as the box sits at the bottom.
    pub(super) fn render_menu(&self, which: Menu, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme::calm();
        let note = |s: &'static str| div().px(px(10.)).pt(px(8.)).pb(px(6.)).text_size(px(12.)).line_height(px(17.)).text_color(t.text3).child(s);
        // The New session sheet's menus are the design's popovers (sheet.rs):
        // headings 12/20 semibold, rows 34 high at 7 by 10, the checked one
        // on the hover overlay, a 16px check.
        let astra = self.embedded;
        let a = theme::astra();
        let heading = move |label: &'static str| {
            if astra {
                return div().px(px(9.)).py(px(5.)).text_size(px(12.)).line_height(px(20.)).font_weight(FontWeight::SEMIBOLD).text_color(a.muted).child(label);
            }
            div().px(px(10.)).pt(px(8.)).pb(px(4.)).text_size(px(11.5)).font_weight(FontWeight::MEDIUM).text_color(t.text3).child(label)
        };
        let row = |id: String, label: String, hint: &str, on: bool, ev: ComposerEvent, warn: bool| {
            div()
                .id(SharedString::from(id))
                .flex()
                .items_center()
                .gap(px(if astra { 10. } else { 8. }))
                .px(px(10.))
                .py(px(if astra { 7. } else { 6. }))
                .when(astra, |d| d.min_h(px(34.)))
                .rounded(px(if astra { 7. } else { 8. }))
                .cursor_pointer()
                .when(astra && on, move |d| d.bg(a.hover))
                .when(astra, move |d| d.hover(move |s| s.bg(a.hover)))
                .when(!astra, |d| d.hover(|s| s.bg(theme::calm().sunk)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(13.5))
                                .line_height(px(if astra && !hint.is_empty() { 19. } else { 20. }))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(if warn { theme::calm().yolo } else if astra { a.ink } else { t.text })
                                .child(label),
                        )
                        .when(!hint.is_empty(), |d| {
                            d.child(
                                div()
                                    .text_size(px(12.))
                                    .line_height(px(17.))
                                    .text_color(if astra { a.muted } else { t.text3 })
                                    .child(hint.to_string()),
                            )
                        }),
                )
                .when(warn, |d| {
                    d.child(
                        div()
                            .id("yolo-more")
                            .size(px(22.))
                            .rounded(px(6.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .hover(|s| s.bg(theme::calm().line))
                            .child(svg().path(icon("info")).size(px(15.)).text_color(t.text3))
                            .tooltip(|_, cx| tip(YOLO_TITLE, Some(YOLO_MORE.into()), cx)),
                    )
                })
                .child(div().w(px(16.)).flex_none().when(on, |d| {
                    d.child(svg().path(icon(if astra { "a-check-2" } else { "check" })).size(px(if astra { 16. } else { 15. })).text_color(if astra { a.ink } else { t.text }))
                }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.menu = None;
                    cx.emit(ev.clone());
                    cx.notify();
                }))
        };
        // Scrolls rather than running off the window once a provider serves a
        // long list of models.
        let mut list = div()
            .id("composer-menu")
            .max_h(px(560.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .when(!astra, |d| d.w(px(296.)).p(px(4.)).rounded(px(12.)).bg(t.box_bg).border_1().border_color(t.line).shadow_lg())
            .when(astra, |d| {
                d.w(px(if which == Menu::Model { 260. } else { 216. }))
                    .p(px(6.))
                    .rounded(px(15.))
                    .bg(a.surface)
                    .border_1()
                    .border_color(a.edge)
                    .shadow(theme::astra_float())
                    .text_color(a.ink)
            })
            .on_mouse_down_out(cx.listener(move |this, _, _, cx| {
                this.menu = None;
                this.closed = Some((which, std::time::Instant::now()));
                cx.notify();
            }));
        match which {
            Menu::Model => {
                // The shell sends only the session's own account, so this is
                // one group and reads as a plain list. Several would each be
                // headed by their mark.
                let single = self.choices.groups.len() <= 1;
                for (gi, g) in self.choices.groups.iter().enumerate() {
                    if gi > 0 {
                        list = list.child(div().my(px(4.)).mx(px(6.)).h(px(1.)).bg(t.line));
                    }
                    if single {
                        list = list.child(heading(if self.choices.provider { "Model served by this provider" } else { "Model" }));
                    } else {
                        list = list.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(7.))
                                .px(px(10.))
                                .pt(px(8.))
                                .pb(px(4.))
                                .child(brand::mark(g.brand, 14.))
                                .child(div().text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(t.text2).child(g.title.clone())),
                        );
                    }
                    for (id, label) in &g.models {
                        let on = g.current && self.choices.model == *id;
                        let ev = if g.current {
                            ComposerEvent::SetModel(id.clone())
                        } else {
                            ComposerEvent::SwitchModel { account: g.account.clone(), model: id.clone() }
                        };
                        list = list.child(row(format!("m-{gi}-{id}"), label.clone(), "", on, ev, false));
                    }
                    if g.models.is_empty() {
                        list = list.child(div().px(px(10.)).py(px(6.)).text_size(px(13.)).text_color(t.text3).child("Loading models\u{2026}"));
                    }
                }
                // Effort is a Claude setting; a provider's model never sees it.
                // On the New session sheet it has its own button (sheet.rs).
                if !self.choices.provider && !astra {
                    // One segmented row rather than five: effort is a dial, and
                    // a list of five made the menu taller than a window could
                    // show, cutting off its last choice.
                    let mut seg = div().mx(px(6.)).mb(px(4.)).p(px(3.)).rounded(px(9.)).bg(t.sunk).flex().gap(px(2.));
                    for (id, label, _) in EFFORTS {
                        let on = self.choices.effort == id;
                        let ev = ComposerEvent::SetEffort(id.into());
                        seg = seg.child(
                            div()
                                .id(SharedString::from(format!("e-{id}")))
                                .flex_1()
                                .h(px(26.))
                                .rounded(px(7.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .text_size(px(12.))
                                .font_weight(FontWeight::MEDIUM)
                                .when(on, |d| d.bg(theme::calm().box_bg).text_color(theme::calm().text).shadow_sm())
                                .when(!on, |d| d.text_color(theme::calm().text2).hover(|s| s.text_color(theme::calm().text)))
                                .child(label)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.menu = None;
                                    cx.emit(ev.clone());
                                    cx.notify();
                                })),
                        );
                    }
                    list = list.child(div().my(px(4.)).mx(px(6.)).h(px(1.)).bg(t.line)).child(heading("Effort"));
                    if !self.choices.new_session {
                        list = list.child(note("Restarts the session (resumes the conversation)."));
                    }
                    list = list.child(seg);
                }
            }
            Menu::Mode => {
                list = list.child(heading(if astra { "Permission mode" } else { "Permissions" }));
                // Nothing chosen on the New session sheet is the server's
                // default, Auto, and is checked as that.
                let mode = if astra && self.choices.mode.is_empty() { "auto" } else { self.choices.mode.as_str() };
                for (id, label, hint) in MODES {
                    let on = mode == id;
                    list = list.child(row(format!("p-{id}"), label.into(), hint, on, ComposerEvent::SetMode(id.into()), id == YOLO));
                }
            }
            Menu::Account => {
                // The web's words: what a pick does is the first thing said,
                // because it is not free (the new account re-reads everything).
                list = list.child(note(if self.choices.new_session {
                    "Which account or provider runs it"
                } else {
                    "Switches the account and resumes here. The new account re-reads the conversation once."
                }));
                for (i, a) in self.choices.accounts.iter().enumerate() {
                    let on = a.name.eq_ignore_ascii_case(&self.choices.account);
                    let ev = ComposerEvent::SetAccount(a.name.clone());
                    list = list.child(
                        div()
                            .id(SharedString::from(format!("a-{i}")))
                            .flex()
                            .items_center()
                            .gap(px(9.))
                            .px(px(10.))
                            .py(px(6.))
                            .rounded(px(8.))
                            .cursor_pointer()
                            .when(on, |d| d.bg(theme::calm().sunk))
                            .hover(|s| s.bg(theme::calm().sunk))
                            .child(brand::mark(a.brand, 15.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .text_size(px(13.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(if a.status.is_some() { t.text3 } else { t.text })
                                    .child(a.name.clone()),
                            )
                            .children(account_detail(a))
                            .child(div().w(px(16.)).flex_none().when(on, |d| d.child(svg().path(icon("check")).size(px(15.)).text_color(t.text))))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.menu = None;
                                // Picking where it already is would restart nothing.
                                if !on {
                                    cx.emit(ev.clone());
                                }
                                cx.notify();
                            })),
                    );
                }
            }
            Menu::Context => return self.render_context_menu(cx).into_any_element(),
            Menu::Effort => {
                list = list.child(heading("Effort"));
                for (id, label, hint) in EFFORTS {
                    let on = self.choices.effort == id;
                    list = list.child(row(format!("e-{id}"), label.into(), hint, on, ComposerEvent::SetEffort(id.into()), false));
                }
            }
        }
        // On the New session sheet every menu drops 16 below its button and
        // starts 4 left of it, inside the composer's column (the design).
        if astra {
            let corner = div().absolute().bottom_0().left(px(-4.));
            return corner
                .child(deferred(anchored().anchor(Anchor::TopLeft).snap_to_window_with_margin(px(8.)).child(div().mt(px(16.)).child(list))).priority(2))
                .into_any_element();
        }
        // The menus on the right of the bar open leftward, so they stay inside
        // the box's column rather than running off the window's edge.
        let right = matches!(which, Menu::Model | Menu::Account);
        let anchor = if right { Anchor::BottomRight } else { Anchor::BottomLeft };
        let corner = div().absolute().top_0();
        let corner = if right { corner.right_0() } else { corner.left_0() };
        corner.child(
            deferred(anchored().anchor(anchor).snap_to_window_with_margin(px(8.)).child(div().mb(px(6.)).child(list)))
                .priority(2),
        )
        .into_any_element()
    }
}

/// What a row says on its right: how full the account's quota is, as a short
/// bar and a number (read at a glance, where a sentence has to be read), or
/// the state of one with no quota to show ("Signed out"), so a login that
/// cannot take the session is visible before it is picked.
fn account_detail(a: &AccountChoice) -> Option<gpui::Div> {
    let t = theme::calm();
    if let Some(s) = &a.status {
        return Some(div().flex_none().text_size(px(12.)).text_color(t.text3).child(s.clone()));
    }
    let used = a.used?;
    let p = (used / 100.).clamp(0., 1.) as f32;
    // The bar warms as the window fills, as the sidebar's account card does.
    let fill = if p >= 0.9 { t.ask } else if p >= 0.75 { theme::pick(0xc98a4a, 0xd9974f) } else { t.text2 };
    Some(
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(7.))
            .child(div().w(px(36.)).h(px(4.)).rounded(px(2.)).bg(t.line).child(div().h_full().w(px(36. * p)).rounded(px(2.)).bg(fill)))
            .child(div().w(px(30.)).text_right().font_family(theme::MONO).text_size(px(11.5)).text_color(t.text3).child(crate::ui::usage::quota::pct_label(used))),
    )
}
