// A tooltip: a small white card with a name and, under it, a quieter line.
// One look for every tooltip in the app, so the top bar's actions and the
// agents pill read as the same kind of thing.

use crate::theme;
use gpui::{AnyView, App, Context, Div, IntoElement, Render, Rgba, SharedString, Window, div, prelude::*, px};

/// The card itself, for a tooltip view that decides its own words.
pub fn card(title: SharedString, title_color: Rgba, note: Option<SharedString>, mono_note: bool) -> Div {
    let t = theme::calm();
    div()
        .font_family(theme::SANS)
        .max_w(px(420.))
        .px(px(9.))
        .py(px(6.))
        .rounded(px(8.))
        .bg(t.box_bg)
        .border_1()
        .border_color(t.line)
        .shadow_md()
        .flex()
        .flex_col()
        .gap(px(1.))
        .child(div().text_size(px(12.5)).text_color(title_color).child(title))
        .children(note.map(|n| {
            div()
                .text_size(px(12.))
                .text_color(t.text3)
                .when(mono_note, |d| d.font_family(theme::MONO).text_size(px(11.5)))
                .child(n)
        }))
}

/// A tooltip whose words are fixed when it opens.
pub struct Tip {
    pub title: SharedString,
    pub note: Option<SharedString>,
    /// The note is code or a command, set in mono.
    pub mono: bool,
}

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        card(self.title.clone(), theme::calm().text, self.note.clone(), self.mono)
    }
}

/// A plain tooltip with a name and an optional quieter line, for the small
/// icon buttons that need nothing more.
pub fn tip(title: impl Into<SharedString>, note: Option<SharedString>, cx: &mut App) -> AnyView {
    let title = title.into();
    cx.new(move |_| Tip { title, note, mono: false }).into()
}
