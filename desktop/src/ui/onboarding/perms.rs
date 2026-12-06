// Card 5's switches on a Mac: Screen Recording, so a capture can see what
// is pointed at, and Accessibility, so a key alone (Right Option) is seen
// while another app is in front. One row each on a shared grid: an icon, a
// title over one grey line, and the row's action at the right, a small
// "Allow" that pops into a green "On" once the system says yes. Neither is
// required; the card's footer says "Later" until both are on.
//
// Screen Recording takes a restart to take effect when it is granted while
// kunai runs, so its row offers one. Accessibility does not: the key
// watcher picks the permission up by itself (hotkey/modwatch/mac.rs).

use super::cards::morph;
use super::facts::{self, Grant};
use super::Onboarding;
use crate::assets::icon;
use crate::theme;
use crate::ui::onboarding::art::OK_SOFT;
use gpui::{AnyElement, BoxShadow, Context, Div, FontWeight, SharedString, div, hsla, point, prelude::*, px, rgb, svg};
use std::time::Instant;

const PRIVACY_SCREEN: &str = "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture";
/// The hairline above and between the rows.
const HAIR: u32 = 0xf0ede7;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Perm {
    Screen,
    Access,
}

impl Onboarding {
    /// How many switches apply on this computer (none off a Mac).
    pub(super) fn perm_count(&self) -> usize {
        self.facts.screen.is_some() as usize + self.facts.access.is_some() as usize
    }

    /// Whether every switch that applies is on.
    pub(super) fn perms_done(&self) -> bool {
        let on = |g: Option<Grant>| g.is_none_or(|g| g == Grant::Granted);
        on(self.facts.screen) && on(self.facts.access)
    }

    /// The rows that apply here, with a hairline above and between them.
    pub(super) fn perm_rows(&self, cx: &mut Context<Self>) -> Div {
        let mut list = div().mt(px(18.)).flex().flex_col().border_t_1().border_color(rgb(HAIR));
        if self.facts.screen.is_some() {
            list = list.child(self.perm_row(Perm::Screen, cx));
        }
        if self.facts.access.is_some() {
            list = list.child(self.perm_row(Perm::Access, cx));
        }
        list
    }

    fn grant(&self, p: Perm) -> Grant {
        match p {
            Perm::Screen => self.facts.screen,
            Perm::Access => self.facts.access,
        }
        .unwrap_or_default()
    }

    fn perm_row(&self, p: Perm, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::calm();
        let waiting = match p {
            Perm::Screen => self.screen_waiting,
            Perm::Access => self.access_waiting,
        } && self.grant(p) != Grant::Granted;
        let (glyph, title, line) = match p {
            Perm::Screen if waiting => ("desktop", "Screen Recording", "Turn on kunai in Privacy & Security > Screen Recording"),
            Perm::Screen if self.screen_restart => ("desktop", "Screen Recording", "It takes effect once kunai restarts"),
            Perm::Screen => ("desktop", "Screen Recording", "To see what you point at, only while you hold the keys"),
            Perm::Access if waiting => ("keyboard", "Accessibility", "Turn on kunai in Privacy & Security > Accessibility"),
            Perm::Access => ("keyboard", "Accessibility", "So one key, like Right \u{2325}, works from any app"),
        };
        div()
            .flex()
            .items_center()
            .gap(px(12.))
            .min_h(px(56.))
            .py(px(8.))
            .border_b_1()
            .border_color(rgb(HAIR))
            .child(div().flex_none().size(px(20.)).flex().items_center().justify_center().child(svg().path(icon(glyph)).size(px(18.)).text_color(t.text3)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(div().text_size(px(14.)).line_height(px(18.)).font_weight(FontWeight::MEDIUM).text_color(t.text).child(title))
                    .child(div().text_size(px(12.)).line_height(px(17.)).text_color(t.text3).child(line)),
            )
            .child(div().flex_none().child(self.perm_action(p, waiting, cx)))
            .into_any_element()
    }

    fn perm_action(&self, p: Perm, waiting: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::calm();
        match (p, self.grant(p)) {
            (Perm::Screen, Grant::Granted) if self.screen_restart => {
                small("Restart", "onb-restart").on_click(cx.listener(|this, _, _, cx| this.restart(cx))).into_any_element()
            }
            (Perm::Screen, Grant::Granted) => on_pill(morph(self.screen_morph, cx)),
            (Perm::Access, Grant::Granted) => on_pill(morph(self.access_morph, cx)),
            _ if waiting => div().text_size(px(12.5)).text_color(t.text3).child("Waiting\u{2026}").into_any_element(),
            (Perm::Screen, _) => small("Allow", "onb-allow-screen").on_click(cx.listener(|this, _, _, cx| this.ask_screen(cx))).into_any_element(),
            (Perm::Access, _) => small("Allow", "onb-allow-access").on_click(cx.listener(|this, _, _, cx| this.ask_access(cx))).into_any_element(),
        }
    }

    /// Asks for Screen Recording, then watches System Settings for the switch.
    fn ask_screen(&mut self, cx: &mut Context<Self>) {
        self.screen_waiting = true;
        cx.notify();
        self._tasks.push(cx.spawn(async move |this, cx| {
            let got = cx.background_spawn(async { facts::request_screen() }).await;
            let _ = this.update(cx, |this, cx| {
                if got == Grant::Granted {
                    this.granted_screen(false);
                } else {
                    this.facts.screen = Some(Grant::Asking);
                    cx.open_url(PRIVACY_SCREEN);
                    this.poll(
                        cx,
                        || facts::screen_status().unwrap_or_default(),
                        |this, g| {
                            let yes = g == Grant::Granted;
                            if yes {
                                this.granted_screen(true);
                            }
                            yes
                        },
                        |this| this.screen_waiting = false,
                    );
                }
                cx.notify();
            });
        }));
    }

    fn granted_screen(&mut self, restart: bool) {
        self.facts.screen = Some(Grant::Granted);
        self.screen_morph = Some(Instant::now());
        self.screen_restart = restart;
        self.screen_waiting = false;
    }

    /// Asks for Accessibility (the system's prompt, which also lists kunai in
    /// the pane), opens the pane, and watches for the switch. It works as
    /// soon as it is on: no restart.
    fn ask_access(&mut self, cx: &mut Context<Self>) {
        self.access_waiting = true;
        cx.notify();
        self._tasks.push(cx.spawn(async move |this, cx| {
            let got = cx.background_spawn(async { facts::request_access() }).await;
            let _ = this.update(cx, |this, cx| {
                if got == Grant::Granted {
                    this.granted_access();
                } else {
                    this.facts.access = Some(Grant::Asking);
                    cx.open_url(crate::hotkey::modwatch::ACCESSIBILITY_PANE);
                    this.poll(
                        cx,
                        || facts::access_status().unwrap_or_default(),
                        |this, g| {
                            let yes = g == Grant::Granted;
                            if yes {
                                this.granted_access();
                            }
                            yes
                        },
                        |this| this.access_waiting = false,
                    );
                }
                cx.notify();
            });
        }));
    }

    fn granted_access(&mut self) {
        self.facts.access = Some(Grant::Granted);
        self.access_morph = Some(Instant::now());
        self.access_waiting = false;
    }

    fn restart(&mut self, cx: &mut Context<Self>) {
        // Come back to the card after this one.
        let mut c = crate::config::load();
        c.onboarded = false;
        c.onboarding_card = self.front + 1;
        let _ = crate::config::save(&c);
        facts::restart(cx);
    }
}

/// A row's small dark button.
fn small(label: &'static str, id: &'static str) -> gpui::Stateful<Div> {
    let t = theme::calm();
    div()
        .id(id)
        .flex()
        .items_center()
        .h(px(30.))
        .px(px(14.))
        .rounded_full()
        .bg(t.text)
        .text_color(rgb(0xffffff))
        .text_size(px(12.5))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .shadow(vec![BoxShadow {
            color: hsla(0., 0., 0., 0.2),
            offset: point(px(0.), px(1.)),
            blur_radius: px(2.),
            spread_radius: px(0.),
            inset: false,
        }])
        .hover(|s| s.bg(rgb(0x34322f)))
        .active(|s| s.opacity(crate::ui::motion::press::DIM))
        .child(label)
}

/// The green "On" a granted row's button becomes. `p` is the morph, 0 to 1
/// with a little overshoot: it pops from a smaller size while its words
/// fade in, the same spring as the deck's other pills.
fn on_pill(p: f32) -> AnyElement {
    let t = theme::calm();
    let k = 0.8 + 0.2 * p;
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .h(px(28. * k))
        .px(px(12. * k))
        .rounded_full()
        .bg(rgb(OK_SOFT))
        .text_color(t.ok)
        .text_size(px(12.5))
        .font_weight(FontWeight::MEDIUM)
        .opacity((p * 1.6).clamp(0., 1.))
        .child(svg().path(icon("check")).size(px(12.)).text_color(t.ok))
        .child(SharedString::from("On"))
        .into_any_element()
}
