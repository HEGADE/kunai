// One alert, drawn the same wherever kunai has something to tell you: the
// toasts in kunai's own window (ui/shell/toast.rs) and the note that floats
// over other apps after "Point at it" (ui/capture/notice.rs). Both used to
// draw their own card, and they had already drifted apart; this is the one
// copy, so they cannot again.
//
// What it is: a compact card, 44px for one line and never wider than 420,
// white on the canvas with a hairline edge and one soft shadow. A small icon
// in the colour of its kind leads (green done, red wrong, grey for news), and
// the icon's SHAPE differs too, so colour is never the only signal. The title
// is one line in ink and is cut with an ellipsis rather than wrapped; an
// optional detail line under it is quieter and may wrap a little. There is at
// most one action, a small text button on the right; when the text and the
// action will not share a line, the action moves under the text rather than
// squeezing the title into a column beside it. Only an alert that stays has a
// close button.
//
// The size is worked out before anything is drawn (`layout`), because the
// floating note needs a window exactly as big as its card: a window bigger
// than the card shows as a box around it wherever nothing composites.

use crate::assets::icon;
use crate::theme;
use gpui::{
    App, BoxShadow, Div, ElementId, FontWeight, IndentAdjustment, LineFragment, SharedString, Stateful, Window, div, hsla, point,
    prelude::*, px, svg,
};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Info,
    Success,
    Error,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Alert {
    pub kind: Kind,
    pub title: String,
    pub detail: Option<String>,
    /// The one action's label, if there is one.
    pub action: Option<String>,
    /// Whether it stays until closed, and so carries a close button.
    pub closable: bool,
}

/// Where the card is drawn: floating over something (rounded, with its
/// shadow), or as the whole of a window that cannot be see-through, where a
/// rounded corner or a shadow would only paint the window's own fill.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    Floating,
    Flush,
}

pub const MAX_W: f32 = 420.;
pub const MIN_W: f32 = 200.;
/// A wrapped detail stops here; past it the alert is the wrong place.
pub const DETAIL_LINES: usize = 3;

const PAD_X: f32 = 14.;
const PAD_Y: f32 = 12.;
const BORDER: f32 = 1.;
const ICON_BOX: f32 = 18.;
const ICON: f32 = 16.;
const GAP: f32 = 10.;
const TITLE_SIZE: f32 = 13.5;
const TITLE_LH: f32 = 18.;
const DETAIL_SIZE: f32 = 12.5;
const DETAIL_LH: f32 = 17.;
const DETAIL_GAP: f32 = 2.;
const ACTION_SIZE: f32 = 12.5;
const ACTION_PAD_X: f32 = 8.;
const ACTION_H: f32 = 26.;
const ACTION_GAP: f32 = 12.;
/// Above an action that moved under the text.
const ACTION_ROW_GAP: f32 = 6.;
const CLOSE: f32 = 22.;
const CLOSE_GAP: f32 = 8.;
pub const RADIUS: f32 = 12.;
/// Room around a floating card for its shadow, when it has a window of its own.
pub const SHADOW_ROOM: f32 = 18.;

/// How wide a piece of text is, and how many lines it takes at a width.
pub trait Measure {
    fn width(&self, text: &str, size: f32, medium: bool) -> f32;
    fn lines(&self, text: &str, size: f32, width: f32) -> usize;
}

/// The size an alert will be drawn at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub width: f32,
    pub height: f32,
    /// The action sits under the text rather than beside it.
    pub action_below: bool,
    pub detail_lines: usize,
}

pub fn layout(a: &Alert, m: &dyn Measure) -> Layout {
    layout_at_least(a, m, MIN_W)
}

/// `layout`, at least `min` wide: a stack of alerts shares one width, so
/// it reads as a column rather than a ragged pile.
pub fn layout_at_least(a: &Alert, m: &dyn Measure, min: f32) -> Layout {
    let close = if a.closable { CLOSE_GAP + CLOSE } else { 0. };
    let chrome = 2. * (PAD_X + BORDER) + ICON_BOX + GAP + close;
    let title_w = m.width(&a.title, TITLE_SIZE, true);
    let detail_w = a.detail.as_deref().map(|d| m.width(d, DETAIL_SIZE, false)).unwrap_or(0.);
    let action_w = a.action.as_deref().map(|l| m.width(l, ACTION_SIZE, true) + 2. * ACTION_PAD_X);
    let text_w = title_w.max(detail_w);
    let beside = action_w.map(|w| ACTION_GAP + w).unwrap_or(0.);
    // With no detail, the title gives way to the action (it is cut, never
    // wrapped); with one, the two lines and the action must all fit, or the
    // action goes underneath.
    let action_below = a.action.is_some() && a.detail.is_some() && chrome + text_w + beside > MAX_W;
    let natural = if action_below { text_w.max(action_w.unwrap_or(0.) - ACTION_PAD_X) } else { text_w + beside };
    let width = (chrome + natural).ceil().max(min.min(MAX_W)).clamp(MIN_W, MAX_W);
    let column = width - chrome - if action_below { 0. } else { beside };
    let detail_lines = a.detail.as_deref().map(|d| m.lines(d, DETAIL_SIZE, column).clamp(1, DETAIL_LINES)).unwrap_or(0);
    let mut height = 2. * (PAD_Y + BORDER) + TITLE_LH;
    if detail_lines > 0 {
        height += DETAIL_GAP + DETAIL_LH * detail_lines as f32;
    }
    if action_below {
        height += ACTION_ROW_GAP + ACTION_H;
    }
    Layout { width, height, action_below, detail_lines }
}

/// Measures with the app's own fonts, as the text will be drawn.
pub struct Fonts<'a>(pub &'a App);

impl Fonts<'_> {
    fn font(medium: bool) -> gpui::Font {
        let mut f = gpui::font(theme::SANS);
        f.weight = if medium { FontWeight::MEDIUM } else { FontWeight::NORMAL };
        f
    }
}

impl Measure for Fonts<'_> {
    fn width(&self, text: &str, size: f32, medium: bool) -> f32 {
        let ts = self.0.text_system();
        let id = ts.resolve_font(&Self::font(medium));
        // Advances summed without kerning: a touch wide, never narrow, so a
        // title measured to fit does fit.
        text.chars().map(|c| ts.advance(id, px(size), c).map(|s| f32::from(s.width)).unwrap_or(size * 0.55)).sum::<f32>() + 1.
    }

    fn lines(&self, text: &str, size: f32, width: f32) -> usize {
        let mut wrapper = self.0.text_system().line_wrapper(Self::font(false), px(size));
        let fragments = [LineFragment::text(text)];
        wrapper.wrap_line(&fragments, px(width.max(1.)), IndentAdjustment::NoIndent).count() + 1
    }
}

pub type Handler = Rc<dyn Fn(&mut Window, &mut App)>;

/// The card, at the size `layout` gave it. `id` keys its parts, so two on
/// screen at once need different ones. The caller may add children (a
/// toast's dwell hairline): the card is relative and clips.
pub fn card(a: &Alert, l: &Layout, id: impl Into<SharedString>, surface: Surface, on_action: Option<Handler>, on_close: Option<Handler>) -> Stateful<Div> {
    let t = theme::calm();
    let id: SharedString = id.into();
    let (glyph, color) = match a.kind {
        Kind::Success => ("check-circle", t.ok),
        Kind::Error => ("warning-circle", t.del),
        Kind::Info => ("info", t.text3),
    };
    let action = a.action.clone().map(|label| {
        let mut b = div()
            .id(ElementId::Name(format!("{id}-action").into()))
            .flex_none()
            .h(px(ACTION_H))
            .px(px(ACTION_PAD_X))
            .rounded(px(7.))
            .flex()
            .items_center()
            .cursor_pointer()
            .hover(|s| s.bg(t.sunk))
            .text_size(px(ACTION_SIZE))
            .font_weight(FontWeight::MEDIUM)
            .text_color(t.accent)
            .child(SharedString::from(label));
        if let Some(f) = on_action {
            b = b.on_click(move |_, window, cx| f(window, cx));
        }
        b
    });
    let title = div()
        .h(px(TITLE_LH))
        .truncate()
        .text_size(px(TITLE_SIZE))
        .line_height(px(TITLE_LH))
        .font_weight(FontWeight::MEDIUM)
        .text_color(t.text)
        .child(SharedString::from(a.title.clone()));
    let detail = a.detail.clone().filter(|_| l.detail_lines > 0).map(|d| {
        div()
            .mt(px(DETAIL_GAP))
            .text_size(px(DETAIL_SIZE))
            .line_height(px(DETAIL_LH))
            .line_clamp(DETAIL_LINES)
            .text_color(t.text2)
            .child(SharedString::from(d))
    });
    let mut text = div().flex_1().min_w_0().flex().flex_col().child(title).children(detail);
    let mut row = div()
        .flex()
        .items_start()
        .gap(px(GAP))
        .child(div().size(px(ICON_BOX)).flex_none().flex().items_center().justify_center().child(svg().path(icon(glyph)).size(px(ICON)).text_color(color)));
    match action {
        // Under the text, its label lined up with the title's first letter.
        Some(b) if l.action_below => {
            text = text.child(div().mt(px(ACTION_ROW_GAP)).ml(px(-ACTION_PAD_X)).flex().child(b));
            row = row.child(text);
        }
        // Beside, centred on the text, taking no more height than a line.
        Some(b) => row = row.child(text).child(b.self_center().my(px(-(ACTION_H - TITLE_LH) / 2.))),
        None => row = row.child(text),
    }
    if a.closable {
        let mut x = div()
            .id(ElementId::Name(format!("{id}-close").into()))
            .ml(px(CLOSE_GAP - GAP))
            .size(px(CLOSE))
            .my(px(-(CLOSE - TITLE_LH) / 2.))
            .flex_none()
            .rounded(px(6.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.bg(t.sunk))
            .child(svg().path(icon("x")).size(px(13.)).text_color(t.text3));
        if let Some(f) = on_close {
            x = x.on_click(move |_, window, cx| f(window, cx));
        }
        row = row.child(x);
    }
    let card = div()
        .id(ElementId::Name(id))
        .occlude()
        .relative()
        .overflow_hidden()
        .w(px(l.width))
        .h(px(l.height))
        .px(px(PAD_X))
        .py(px(PAD_Y))
        .bg(t.box_bg)
        .border_1()
        .border_color(t.line)
        .font_family(theme::SANS)
        .child(row);
    match surface {
        // Two close shadows rather than one wide one: a single soft shadow
        // big enough to lift the card read as a grey slab around it, wider
        // than the card and darker than anything else on the canvas. A tight
        // contact shadow gives the edge, a short faint one the lift.
        Surface::Floating => card.rounded(px(RADIUS)).shadow(vec![
            BoxShadow {
                color: hsla(30. / 360., 0.10, 0.10, 0.06),
                offset: point(px(0.), px(1.)),
                blur_radius: px(2.),
                spread_radius: px(0.),
                inset: false,
            },
            BoxShadow {
                color: hsla(30. / 360., 0.10, 0.10, 0.07),
                offset: point(px(0.), px(4.)),
                blur_radius: px(10.),
                spread_radius: px(-4.),
                inset: false,
            },
        ]),
        Surface::Flush => card,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every character the same width, a word-wrapping line count.
    pub(crate) struct Mono(pub f32);

    impl Measure for Mono {
        fn width(&self, text: &str, _: f32, _: bool) -> f32 {
            text.chars().count() as f32 * self.0
        }
        fn lines(&self, text: &str, _: f32, width: f32) -> usize {
            let per = (width / self.0).floor().max(1.) as usize;
            let (mut lines, mut used) = (1, 0);
            for w in text.split(' ') {
                let n = w.chars().count();
                if used > 0 && used + 1 + n > per {
                    lines += 1;
                    used = n;
                } else {
                    used += if used > 0 { 1 + n } else { n };
                }
            }
            lines
        }
    }

    fn alert(title: &str, detail: Option<&str>, action: Option<&str>) -> Alert {
        Alert { kind: Kind::Info, title: title.into(), detail: detail.map(Into::into), action: action.map(Into::into), closable: false }
    }

    #[test]
    fn one_line_is_44_tall_and_hugs_its_text() {
        let l = layout(&alert("Copied", None, None), &Mono(7.));
        assert_eq!(l.height, 44.);
        assert_eq!(l.width, MIN_W);
        let l = layout(&alert("Sent to a session with a name long enough to be cut short", None, Some("Open")), &Mono(7.));
        assert_eq!((l.height, l.width, l.action_below), (44., MAX_W, false));
    }

    #[test]
    fn an_action_that_cannot_share_the_line_moves_under_the_text() {
        let short = layout(&alert("Screen Recording is off", Some("Allow it, then reopen."), Some("Open Settings")), &Mono(6.));
        assert!(!short.action_below);
        assert_eq!(short.height, 44. + DETAIL_GAP + DETAIL_LH);
        let long = layout(&alert("Screen Recording is off for kunai", Some("Allow it, then reopen kunai."), Some("Open Settings")), &Mono(8.));
        assert!(long.action_below);
        assert_eq!(long.height, 44. + DETAIL_GAP + DETAIL_LH + ACTION_ROW_GAP + ACTION_H);
    }

    #[test]
    fn a_long_detail_wraps_but_only_so_far() {
        let words = "word ".repeat(400);
        let l = layout(&alert("Could not send", Some(&words), None), &Mono(7.));
        assert_eq!(l.width, MAX_W);
        assert_eq!(l.detail_lines, DETAIL_LINES);
        assert_eq!(l.height, 44. + DETAIL_GAP + DETAIL_LH * DETAIL_LINES as f32);
    }

    #[test]
    fn a_stack_shares_the_widest_width() {
        let wide = layout(&alert("A title long enough to set the width of the stack", None, None), &Mono(7.));
        let narrow = layout_at_least(&alert("Copied", None, None), &Mono(7.), wide.width);
        assert_eq!(narrow.width, wide.width);
        assert_eq!(layout_at_least(&alert("Copied", None, None), &Mono(7.), 9000.).width, MAX_W);
    }

    #[test]
    fn a_close_button_takes_room_from_the_text() {
        let mut a = alert("Could not move to work", None, None);
        let open = layout(&a, &Mono(7.));
        a.closable = true;
        let closable = layout(&a, &Mono(7.));
        assert_eq!(closable.width - open.width, CLOSE_GAP + CLOSE);
    }
}
