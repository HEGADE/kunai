// The welcome deck's pictures and small parts: the mark above the deck, each
// card's art panel, keycaps, the stamp, the dots, the buttons and the pill.
// Pure drawing: every function takes the numbers it animates by and returns
// an element, so mod.rs owns all the timing.
//
// GPUI can scale and rotate an SVG but not a box, so anything here that
// "grows" is drawn at its grown size (the stamp, a dot, the pill) and only
// the tick inside the stamp actually turns.

use super::facts::Check;
use crate::assets::icon;
use crate::theme;
use gpui::{
    AnyElement, BoxShadow, Div, FontWeight, Hsla, Rgba, SharedString, Transformation, div, hsla, linear_color_stop, linear_gradient,
    point, prelude::*, px, radians, rgb, svg,
};

/// The deck's own warm tones, from the approved board. The rest is the Calm
/// palette (theme.rs).
pub const SUN_TOP: u32 = 0xe0663f;
pub const SUN: u32 = 0xc0402a;
pub const ART_FROM: u32 = 0xf6f1e8;
pub const ART_TO: u32 = 0xefe6d8;
pub const SCREEN: u32 = 0x24252b;
pub const SCREEN_IN: u32 = 0x17181c;
pub const OK_SOFT: u32 = 0xe6f2ea;
pub const DOT: u32 = 0xdcd3c4;

/// The warm shadow every card casts.
pub fn card_shadow(strength: f32) -> Vec<BoxShadow> {
    let warm = |a: f32| -> Hsla { hsla(30. / 360., 0.38, 0.16, a * strength) };
    vec![
        BoxShadow { color: warm(0.12), offset: point(px(0.), px(14.)), blur_radius: px(40.), spread_radius: px(0.), inset: false },
        BoxShadow { color: warm(0.05), offset: point(px(0.), px(2.)), blur_radius: px(4.), spread_radius: px(0.), inset: false },
    ]
}

/// The kunai mark (a setting sun on its horizon, on a tile) and the wordmark.
pub fn brand() -> AnyElement {
    let t = theme::calm();
    let tile = div()
        .relative()
        .size(px(26.))
        .rounded(px(7.))
        .overflow_hidden()
        .bg(linear_gradient(180., linear_color_stop(rgb(0xfbf8f2), 0.), linear_color_stop(rgb(0xefe7da), 1.)))
        .shadow(vec![BoxShadow {
            color: hsla(30. / 360., 0.38, 0.16, 0.25),
            offset: point(px(0.), px(1.)),
            blur_radius: px(3.),
            spread_radius: px(0.),
            inset: false,
        }])
        .child(div().absolute().left(px(5.)).top(px(8.)).w(px(16.)).h(px(8.)).overflow_hidden().child(div().size(px(16.)).rounded_full().bg(rgb(0xc94a30))))
        .child(div().absolute().left(px(3.)).right(px(3.)).top(px(15.5)).h(px(1.5)).bg(rgb(SUN)));
    div()
        .flex()
        .items_center()
        .gap(px(10.))
        .child(tile)
        .child(div().font_family(theme::SERIF).font_weight(FontWeight::MEDIUM).text_size(px(20.)).text_color(t.text2).child("kunai"))
        .into_any_element()
}

/// The art panel every card opens with.
pub fn panel(dark: bool) -> Div {
    let p = div().relative().h(px(168.)).w_full().rounded(px(14.)).overflow_hidden().flex().items_center().justify_center();
    if dark { p.bg(rgb(SCREEN)) } else { p.bg(linear_gradient(160., linear_color_stop(rgb(ART_FROM), 0.), linear_color_stop(rgb(ART_TO), 1.))) }
}

/// Card 1: the half-sun on its horizon, the logo's own motif.
pub fn sun() -> AnyElement {
    div()
        .relative()
        .w(px(120.))
        .h(px(60.))
        .overflow_hidden()
        .child(
            div()
                .absolute()
                .left(px(10.))
                .top(px(0.))
                .size(px(100.))
                .rounded_full()
                .bg(linear_gradient(180., linear_color_stop(rgb(SUN_TOP), 0.), linear_color_stop(rgb(SUN), 0.6))),
        )
        .child(div().absolute().left_0().right_0().bottom_0().h(px(2.)).bg(rgb(SUN)))
        .into_any_element()
}

/// A green tick in a circle, `d` across.
pub fn tick(d: f32) -> Div {
    let t = theme::calm();
    div()
        .flex_none()
        .size(px(d))
        .rounded_full()
        .bg(t.ok)
        .flex()
        .items_center()
        .justify_center()
        .child(svg().path(icon("check")).size(px(d * 0.62)).text_color(rgb(0xffffff)))
}

/// Cards 2 and 3: what kunai checked, a tick per line, or a plain sentence
/// about what is missing. `None` while it is still being read.
pub fn checks(lines: Option<&[Check]>) -> AnyElement {
    let t = theme::calm();
    let Some(lines) = lines else {
        return div().font_family(theme::MONO).text_size(px(13.)).text_color(t.text3).child("checking\u{2026}").into_any_element();
    };
    // A sentence about something missing wraps inside the panel; ticks stay
    // one short line each, centred.
    let wide = lines.iter().any(|c| !c.ok);
    let mut col = div().flex().flex_col().gap(px(7.));
    if wide {
        col = col.w(px(330.));
    }
    for c in lines {
        let mark = if c.ok {
            tick(18.)
        } else {
            div()
                .flex_none()
                .size(px(18.))
                .rounded_full()
                .bg(t.ask)
                .flex()
                .items_center()
                .justify_center()
                .text_color(rgb(0xffffff))
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .child("!")
        };
        let text = if c.ok {
            div().font_family(theme::MONO).font_weight(FontWeight::MEDIUM).text_size(px(13.)).text_color(t.text2)
        } else {
            div().font_family(theme::SANS).text_size(px(12.5)).line_height(px(18.)).text_color(t.text)
        };
        col = col.child(div().w_full().flex().items_start().gap(px(8.)).child(mark).child(text.flex_1().min_w_0().child(SharedString::from(c.text.clone()))));
    }
    col.into_any_element()
}

/// Card 4: the clay waveform, at `secs` into its loop. Fourteen bars that
/// rise and fall one after another.
pub fn wave(secs: f32) -> AnyElement {
    let t = theme::calm();
    let mut row = div().flex().items_center().gap(px(4.)).h(px(60.));
    for i in 0..14 {
        let h = 10. + 42. * bar(secs - i as f32 * 0.07);
        row = row.child(div().w(px(5.)).h(px(h)).rounded(px(3.)).bg(t.accent));
    }
    row.into_any_element()
}

/// One bar's height through its breath: 0 at rest, 1 at the top, eased both
/// ways like the design's keyframes.
fn bar(secs: f32) -> f32 {
    let period = crate::ui::motion::deck::WAVE.as_secs_f32();
    let u = (secs / period).rem_euclid(1.);
    let half = if u < 0.5 { u * 2. } else { (1. - u) * 2. };
    gpui::ease_in_out(half)
}

/// Card 5: a dark screen, the window being pointed at outlined in clay, and
/// the pill at the bottom that says where it is going. Drawn for the card's
/// shorter, 150px panel.
pub fn screen() -> AnyElement {
    let t = theme::calm();
    div()
        .size_full()
        .relative()
        .child(div().absolute().left(px(43.)).top(px(17.)).w(px(226.)).h(px(102.)).rounded(px(11.)).border_2().border_color(t.accent))
        .child(div().absolute().left(px(48.)).top(px(22.)).w(px(216.)).h(px(92.)).rounded(px(7.)).bg(rgb(SCREEN_IN)))
        .child(
            div().absolute().left_0().right_0().bottom(px(12.)).flex().justify_center().child(
                div()
                    .rounded_full()
                    .bg(t.canvas)
                    .px(px(10.))
                    .py(px(4.))
                    .text_size(px(10.))
                    .text_color(t.text2)
                    .child("0:03 \u{b7} to your session"),
            ),
        )
        .into_any_element()
}

/// A key as a keycap. `big` for the art panel, small to sit in a sentence.
pub fn keycap(key: &str, big: bool) -> AnyElement {
    let t = theme::calm();
    let (h, pad, text) = if big { (28., 8., 13.) } else { (21., 6., 11.5) };
    div()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .min_w(px(h))
        .h(px(h))
        .px(px(pad))
        .rounded(px(if big { 7. } else { 5. }))
        .bg(t.box_bg)
        .border_1()
        .border_b_2()
        .border_color(t.line_strong)
        .font_family(theme::MONO)
        .text_size(px(text))
        .text_color(t.text)
        .child(SharedString::from(key.to_string()))
        .into_any_element()
}

/// The keys of a shortcut, each as a person reads it ("⌥", "⇧", "Space").
pub fn keys_of(shortcut: &str) -> Vec<String> {
    shortcut.split('+').filter(|p| !p.trim().is_empty()).map(crate::hotkey::display).collect()
}

/// Card 6: the quick panel's keys.
pub fn keys_art(shortcut: &str) -> AnyElement {
    div().flex().gap(px(6.)).children(keys_of(shortcut).iter().map(|k| keycap(k, true))).into_any_element()
}

/// The stamp a finished card gets at its corner: `p` is its spring, 0
/// (absent) to 1 (landed), passing a little over 1 on the way. Drawn at its
/// size around a fixed centre; the tick inside turns into place.
pub fn stamp(p: f32) -> Option<AnyElement> {
    if p <= 0.001 {
        return None;
    }
    let t = theme::calm();
    let d = 40. * p;
    let centre = (16. + 20., 16. + 20.);
    let tick = svg()
        .path(icon("check"))
        .size(px(22. * p.max(0.)))
        .text_color(rgb(0xffffff))
        .with_transformation(Transformation::rotate(radians((-30. * (1. - p.min(1.))).to_radians())));
    Some(
        div()
            .absolute()
            .top(px(centre.1 - d / 2.))
            .right(px(centre.0 - d / 2.))
            .size(px(d))
            .rounded_full()
            .bg(t.ok)
            .flex()
            .items_center()
            .justify_center()
            .child(tick)
            .into_any_element(),
    )
}

/// One of the dots under the deck: done turns it green and pops it to a
/// little over its size (`pop` 0..1, overshooting).
pub fn dot(done: bool, pop: f32) -> AnyElement {
    let t = theme::calm();
    let d = if done { 8. * (1. + 0.15 * pop) } else { 8. };
    div().size(px(d)).rounded_full().bg(if done { t.ok } else { rgb(DOT) }).into_any_element()
}

/// The dark pill-shaped button a card is finished with.
pub fn primary(label: impl Into<SharedString>) -> gpui::Stateful<Div> {
    let t = theme::calm();
    let label: SharedString = label.into();
    div()
        .id(SharedString::from(format!("onb-{label}")))
        .flex()
        .items_center()
        .h(px(40.))
        .px(px(18.))
        .rounded_full()
        .bg(t.text)
        .text_color(rgb(0xffffff))
        .text_size(px(14.))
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

/// A quiet text button beside it ("Later").
pub fn ghost(label: impl Into<SharedString>) -> gpui::Stateful<Div> {
    ghost_base(label).px(px(14.)).hover(|s| s.bg(rgb(0xf3f0ea)))
}

/// The same with no padding, its words on the card's edge: on a card where
/// it stands alone under rows that start there. Hover darkens the words,
/// since a fill would hang off the edge.
pub fn ghost_flush(label: impl Into<SharedString>) -> gpui::Stateful<Div> {
    let t = theme::calm();
    ghost_base(label).hover(move |s| s.text_color(t.text))
}

fn ghost_base(label: impl Into<SharedString>) -> gpui::Stateful<Div> {
    let t = theme::calm();
    let label: SharedString = label.into();
    div()
        .id(SharedString::from(format!("onb-ghost-{label}")))
        .flex()
        .items_center()
        .h(px(40.))
        .rounded_full()
        .text_color(t.text2)
        .text_size(px(14.))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .active(|s| s.opacity(crate::ui::motion::press::DIM))
        .child(label)
}

/// The green pill a granted permission's button becomes. `p` is the morph,
/// 0 to 1 with a little overshoot: the pill pops from a smaller size while
/// its words fade in.
pub fn pill(label: impl Into<SharedString>, p: f32) -> AnyElement {
    let t = theme::calm();
    let k = 0.8 + 0.2 * p;
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .h(px(40. * k))
        .px(px(16. * k))
        .rounded_full()
        .bg(rgb(OK_SOFT))
        .text_color(t.ok)
        .text_size(px(14.))
        .font_weight(FontWeight::MEDIUM)
        .opacity((p * 1.6).clamp(0., 1.))
        .child(svg().path(icon("check")).size(px(14.)).text_color(t.ok))
        .child(label.into())
        .into_any_element()
}

/// A sentence that may hold keycaps: words wrap as a paragraph would, with a
/// keycap wherever a `{key}` placeholder stands.
pub fn sentence(words: &str, keys: &[String], color: Rgba) -> Div {
    let mut row = div().flex().flex_wrap().items_center().gap_x(px(4.)).gap_y(px(2.)).text_size(px(14.5)).line_height(px(23.)).text_color(color);
    for w in words.split(' ') {
        if let Some(rest) = w.strip_prefix("{keys}") {
            for k in keys {
                row = row.child(keycap(k, false));
            }
            if !rest.is_empty() {
                // Punctuation straight after the keys, tucked against them.
                row = row.child(div().ml(px(-3.)).child(SharedString::from(rest.to_string())));
            }
        } else if !w.is_empty() {
            row = row.child(SharedString::from(w.to_string()));
        }
    }
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wave_bar_rests_low_and_peaks_halfway() {
        assert!(bar(0.).abs() < 1e-4);
        assert!((bar(0.5) - 1.).abs() < 1e-4);
        assert!(bar(1.).abs() < 1e-4);
    }

    #[test]
    fn a_shortcut_splits_into_its_keys() {
        let k = keys_of("alt+shift+space");
        assert_eq!(k.len(), 3);
        assert_eq!(k[2], "Space");
    }
}
