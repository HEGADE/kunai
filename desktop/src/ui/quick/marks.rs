// The panel's small drawn parts: the horizon mark that says how everything
// is, and the key hints.

use super::*;

/// The panel's mark: half a sun on a hairline, a small Horizon. It glows clay
/// while anything works and amber when something needs you, so the state of
/// everything is readable before a word is.
pub(super) fn horizon(state: Option<SessionState>, t: &Theme) -> AnyElement {
    let sun = match state {
        Some(SessionState::AwaitingPermission) => t.ask,
        Some(SessionState::Running) => t.accent,
        _ => t.text3,
    };
    let disc = div()
        .w(px(14.))
        .h(px(7.))
        .overflow_hidden()
        .child(div().size(px(14.)).rounded_full().bg(sun));
    let mark = div()
        .w(px(26.))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(2.))
        .child(disc)
        .child(div().w(px(26.)).h(px(1.5)).rounded(px(1.)).bg(t.text2));
    match state {
        Some(SessionState::Running) | Some(SessionState::AwaitingPermission) => mark
            .with_animation("horizon", motion::breathe(std::time::Duration::from_millis(2200)), |m, p| {
                m.opacity(motion::lerp(0.55, 1., (p * 2. - 1.).abs()))
            })
            .into_any_element(),
        _ => mark.into_any_element(),
    }
}

pub(super) fn kbd(label: &str, t: &Theme) -> impl IntoElement {
    div()
        .px(px(5.))
        .h(px(18.))
        .rounded(px(5.))
        .bg(t.sunk)
        .flex()
        .items_center()
        .font_family(theme::MONO)
        .text_size(px(11.))
        .text_color(t.text2)
        .child(label.to_string())
}

pub(super) fn hint(keys: &str, what: &str, t: &Theme) -> impl IntoElement {
    div().flex().items_center().gap(px(6.)).child(kbd(keys, t)).child(div().text_color(t.text3).child(what.to_string()))
}
