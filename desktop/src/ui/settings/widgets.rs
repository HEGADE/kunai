// The Calm pieces the Add a machine sheet is made of (ui/addmachine): a card,
// buttons in four weights, a segmented control, a field's caption and an
// error line. The Settings panel itself has its own neutral look (look.rs,
// rows.rs); these stay in the app's Calm look because the sheet floats over
// the whole app rather than sitting in the panel.

use crate::assets::icon;
use crate::theme;
use gpui::{App, ClickEvent, Div, ElementId, FontWeight, IntoElement, Rgba, SharedString, Stateful, Window, div, prelude::*, px, rgb, svg};

pub fn ico(name: &str, size: f32, color: Rgba) -> impl IntoElement {
    svg().path(icon(name)).size(px(size)).flex_none().text_color(color)
}

/// A bordered box of rows, for a sheet floating over the app.
pub fn card() -> Div {
    let t = theme::calm();
    div().flex().flex_col().rounded(px(12.)).border_1().border_color(t.line).bg(t.box_bg).overflow_hidden()
}


pub fn bad_text(s: impl Into<SharedString>) -> Div {
    let t = theme::calm();
    div().text_size(px(12.5)).line_height(px(18.)).text_color(t.del).child(s.into())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Weight {
    /// The one action a row or form exists for.
    Solid,
    /// An ordinary action.
    Plain,
    /// A quiet one beside others.
    Ghost,
    /// Removing something.
    Danger,
}

/// A button. `enabled` false greys it and drops the click.
pub fn button(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    weight: Weight,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let t = theme::calm();
    let (bg, fg, border): (Option<Rgba>, Rgba, Option<Rgba>) = match weight {
        // Clay, as the main action is everywhere else in the app.
        Weight::Solid => (Some(t.accent), rgb(0xffffff), None),
        Weight::Plain => (Some(t.box_bg), t.text, Some(t.line_strong)),
        Weight::Ghost => (None, t.text2, None),
        Weight::Danger => (None, t.del, None),
    };
    let mut b = div()
        .id(id.into())
        .flex_none()
        .h(px(30.))
        .px(px(12.))
        .rounded(px(8.))
        .flex()
        .items_center()
        .justify_center()
        .whitespace_nowrap()
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .when_some(bg, |d, c| d.bg(c))
        .when_some(border, |d, c| d.border_1().border_color(c))
        .child(text.into());
    if enabled {
        b = b
            .cursor_pointer()
            .hover(move |s| match weight {
                Weight::Solid => s.opacity(0.86),
                Weight::Plain => s.bg(theme::calm().canvas),
                Weight::Ghost | Weight::Danger => s.bg(theme::calm().sunk),
            })
            .on_click(on_click);
    } else if weight == Weight::Solid {
        // A main action that cannot be pressed yet is a quiet key, not the
        // accent faded: a washed-out clay reads as a blur.
        b = b.bg(t.sunk).text_color(t.text3);
    } else {
        b = b.opacity(0.45);
    }
    b
}


/// A segmented control: one of a few, all visible.
pub fn segmented(
    id: &str,
    options: &[(&str, &str)],
    current: &str,
    pick: impl Fn(String, &mut Window, &mut App) + Clone + 'static,
) -> Div {
    let t = theme::calm();
    let mut bar = div().flex().p(px(3.)).gap(px(2.)).rounded(px(10.)).bg(t.sunk).w_full();
    for (value, text) in options {
        let on = *value == current;
        let value = value.to_string();
        let pick = pick.clone();
        bar = bar.child(
            div()
                .id(SharedString::from(format!("{id}-{value}")))
                .flex_1()
                .h(px(28.))
                .rounded(px(8.))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if on { t.text } else { t.text2 })
                .when(on, |d| d.bg(t.box_bg).shadow_sm())
                .cursor_pointer()
                .child(text.to_string())
                .on_click(move |_, w, cx| pick(value.clone(), w, cx)),
        );
    }
    bar
}

/// A field's caption above it.
pub fn field_label(s: impl Into<SharedString>) -> Div {
    let t = theme::calm();
    div().mb(px(6.)).text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(t.text2).child(s.into())
}

