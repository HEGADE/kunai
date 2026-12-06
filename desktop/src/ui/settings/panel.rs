// The frame the Settings panel is drawn in, top to bottom:
//
// - The header: "Settings" and the X, on the panel's two edges.
// - The tabs: seven round icon buttons spread across the full width. The one
//   up grows into a white pill with its name; switching tabs glides one pill
//   shut and the other open on a spring, so the row never jumps.
// - The machine card (every tab but Voice and App): which machine the switches below
//   change, and Switch to pick another or to manage the fleet.
// - The body: the tab's sections, scrolling when taller than the window.

use super::look::{self, look};
use super::rows::{self, Dot, Item, ico};
use super::{SettingsEvent, SettingsView, Tab};
use crate::theme;
use crate::ui::motion;
use gpui::{
    AnimationExt, AnyElement, BoxShadow, Context, FontWeight, IntoElement, Render, Rgba, SharedString, SpringAnimation, TextRun, Window,
    div, hsla, point, prelude::*, px,
};
use std::time::Instant;

/// The machine card's menu key.
const SWITCH_MENU: &str = "machine-switch";

/// Mixes two colours, `p` of the way from `a` to `b`.
fn mix(a: Rgba, b: Rgba, p: f32) -> Rgba {
    let m = |x: f32, y: f32| x + (y - x) * p;
    Rgba { r: m(a.r, b.r), g: m(a.g, b.g), b: m(a.b, b.b), a: m(a.a, b.a) }
}

impl SettingsView {
    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let l = look();
        div()
            .h(px(look::HEADER_H))
            // Windows' own buttons sit over the panel's top-right corner.
            .when(crate::ui::wincontrols::SHOWN, |d| d.pr(px(crate::ui::wincontrols::RESERVE - look::PAD + 8.)))
            .flex_none()
            .flex()
            .items_center()
            .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).child("Settings"))
            .child(
                // The glyph, not its hit box, ends on the panel's right edge.
                div()
                    .id("settings-close")
                    .ml_auto()
                    .mr(px(-8.))
                    .size(px(26.))
                    .rounded(px(7.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(look().tab_bg))
                    .tooltip(rows::tip("Close"))
                    .child(ico("x", 14., l.text2))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::Close))),
            )
    }

    /// The width a tab's pill needs to show its name: padding, icon, gap, the
    /// name as it will be shaped, padding.
    fn pill_width(name: &str, window: &Window) -> f32 {
        let mut font = gpui::font(theme::SANS);
        font.weight = FontWeight::MEDIUM;
        let run = TextRun { len: name.len(), font, color: hsla(0., 0., 0., 1.), background_color: None, underline: None, strikethrough: None };
        let w = window.text_system().shape_line(SharedString::from(name.to_string()), px(13.), &[run], None).width;
        12. + 18. + 7. + f32::from(w).ceil() + 16.
    }

    fn render_tabs(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let l = look();
        let waiting: usize = self.chan.channels.iter().map(|c| c.waiting.len()).sum();
        let mut row = div().h(px(look::TAB)).mt(px(2.)).flex_none().flex().items_center().justify_between();
        for tab in Tab::ALL {
            let on = self.tab == tab;
            let full = Self::pill_width(tab.name(), window);
            let target = if on { full } else { look::TAB };
            let (bg_off, bg_on, accent, idle) = (l.tab_bg, l.group, l.accent, l.text2);
            let mut el = div()
                .id(SharedString::from(format!("settings-tab-{}", tab.name().to_lowercase())))
                .relative()
                .flex_none()
                .h(px(look::TAB))
                .rounded(px(look::TAB / 2.))
                .overflow_hidden()
                .flex()
                .items_center()
                .gap(px(7.))
                .cursor_pointer()
                .child(ico(tab.icon(), 18., if on { accent } else { idle }))
                .child(
                    // The name rides its own spring with the pill's target, so it
                    // fades in and out in step with the room for it.
                    div().flex_none().whitespace_nowrap().text_size(px(13.)).font_weight(FontWeight::MEDIUM).child(tab.name()).with_spring(
                        SharedString::from(format!("settings-name-{}", tab.name().to_lowercase())),
                        SpringAnimation::new(motion::spring::TOGGLE).to(target),
                        move |d, w| d.opacity(((w - look::TAB) / (full - look::TAB)).clamp(0., 1.)),
                    ),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.go(tab, cx)));
            if !on {
                el = el.tooltip(rows::tip(tab.name()));
            }
            // Somebody waiting to be let in is the one thing here that blocks a
            // person on the other end, so the tab says so from anywhere.
            if tab == Tab::Channels && waiting > 0 && !on {
                el = el.child(div().absolute().top(px(6.)).right(px(6.)).size(px(7.)).rounded_full().bg(l.warn));
            }
            let id = SharedString::from(format!("settings-pill-{}", tab.name().to_lowercase()));
            let shaped = el.with_spring(id, SpringAnimation::new(motion::spring::TOGGLE).to(target), move |d, w| {
                // How open the pill is, 0 for a round button, 1 for the full
                // pill: it drives the padding, the fill and the shadow, so
                // the name fades in as the room for it appears.
                let p = ((w - look::TAB) / (full - look::TAB)).clamp(0., 1.);
                let d = d.w(px(w)).pl(px(9. + 3. * p)).bg(mix(bg_off, bg_on, p));
                if p > 0.05 {
                    d.shadow(vec![
                        BoxShadow { color: hsla(0., 0., 0., 0.13 * p), offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(0.5), inset: false },
                        BoxShadow { color: hsla(0., 0., 0., 0.13 * p), offset: point(px(0.), px(1.)), blur_radius: px(3.), spread_radius: px(0.), inset: false },
                    ])
                } else {
                    d
                }
            });
            row = row.child(shaped);
        }
        row
    }

    /// Which machine the tab changes, and Switch.
    fn render_machine_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let l = look();
        let mut card = div()
            .relative()
            .mt(px(16.))
            .h(px(40.))
            .flex_none()
            .px(px(look::INSET))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(px(look::RADIUS))
            .bg(l.group)
            .border(px(0.5))
            .border_color(l.group_border)
            .text_size(px(look::SMALL))
            .whitespace_nowrap();
        match self.sel() {
            Some(m) => {
                card = card
                    .child(rows::dot(if m.online { Dot::On } else { Dot::Off }))
                    .child(div().min_w_0().overflow_hidden().text_ellipsis().font_weight(FontWeight::MEDIUM).child(m.info.label.clone()))
                    .when(m.info.is_self, |d| d.child(div().flex_none().text_color(l.text3).child("this machine")));
            }
            None => {
                let msg = if self.machines_loaded { "No machines yet" } else { "Reading the fleet\u{2026}" };
                card = card.child(div().text_color(l.text3).child(msg));
            }
        }
        card = card.child(
            div().ml_auto().pl(px(8.)).child(
                rows::link("machine-switch", "Switch", cx.listener(|this, _, _, cx| this.toggle_menu(SWITCH_MENU, cx)))
                    .font_weight(FontWeight::NORMAL),
            ),
        );
        if self.menu.as_deref() == Some(SWITCH_MENU) {
            let sel = self.sel_id();
            let mut entries: Vec<Item> = self
                .machines
                .iter()
                .map(|m| Item::new(m.info.id.clone(), m.info.label.clone()).dot(if m.online { Dot::On } else { Dot::Off }))
                .collect();
            entries.push(Item::new("", "Manage machines\u{2026}").sep());
            let pick = self.pick(cx, |this, id, cx| {
                if id.is_empty() {
                    this.go(Tab::App, cx);
                } else {
                    this.pick_machine(id, cx);
                }
            });
            let close = self.close_menu(cx);
            card = card.child(rows::menu(SWITCH_MENU, entries, &sel, 44., true, pick, close));
        }
        card.into_any_element()
    }

    /// The open tab's sections.
    fn render_body(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        match self.tab {
            Tab::App => return self.render_app(window, cx),
            Tab::Voice => return self.render_voice_tab(window, cx),
            _ => {}
        }
        let mut out = vec![self.render_machine_card(cx)];
        let Some(m) = self.sel() else { return out };
        if !m.online {
            let msg = format!("{} is offline. Nothing here can be changed until it is back.", m.info.label);
            out.push(rows::note(msg, None).pt(px(12.)).into_any_element());
            return out;
        }
        out.extend(match self.tab {
            Tab::Accounts => self.render_accounts_tab(window, cx),
            Tab::Network => self.render_network(window, cx),
            Tab::Channels => self.render_channels(window, cx),
            Tab::Automation => self.render_automation(window, cx),
            Tab::GitHub => self.render_reviews(window, cx),
            Tab::Voice | Tab::App => Vec::new(),
        });
        out
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.drawn = Instant::now();
        let l = look();
        let header = self.render_header(cx).into_any_element();
        let tabs = self.render_tabs(window, cx).into_any_element();
        if let Some(input) = self.focus_next.take() {
            Self::focus(&input, window, cx);
        }
        self.focus_drawn.set(false);
        let body = self.render_body(window, cx);
        // A field that had the keyboard can vanish under it (a flow moving to
        // its next row, or closing). It still holds the focus but is not on
        // screen, so Escape and every other key reach nobody. The panel
        // takes the keyboard in that case.
        if !self.focus_drawn.get() && self.field_focused(window, cx) {
            self.focus.focus(window, cx);
        }
        div()
            .id("settings")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(l.bg)
            .text_color(l.text)
            .font_family(theme::SANS)
            .child(div().flex_none().px(px(look::PAD)).child(header).child(tabs))
            .child(
                div()
                    .id("settings-body")
                    .track_scroll(&self.scroll)
                    .overflow_y_scroll()
                    .flex_1()
                    .min_h_0()
                    .px(px(look::PAD))
                    .pb(px(28.))
                    .flex()
                    .flex_col()
                    .children(body),
            )
    }
}
