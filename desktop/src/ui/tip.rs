// A tooltip: a small white card with a name and, under it, a quieter line.
// One look for every tooltip in the app, so the top bar's actions and the
// agents pill read as the same kind of thing.

use crate::theme;
use crate::ui::motion;
use gpui::{AnyView, App, Context, Div, IntoElement, Render, Rgba, SharedString, Window, div, prelude::*, px};

/// The card itself, for a tooltip view that decides its own words.
pub fn card(title: SharedString, title_color: Rgba, note: Option<SharedString>, mono_note: bool) -> Div {
    let t = theme::calm();
    // A card sized to its content measures its height before a long line
    // wraps, so a note that wraps spilled out under the card. Text long
    // enough to wrap gets a fixed width instead, which measures true.
    let long = title.len() > 60 || note.as_ref().is_some_and(|n| n.len() > 60);
    div()
        .font_family(theme::SANS)
        .max_w(px(420.))
        .when(long, |d| d.w(px(340.)))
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
        // Fades in, after GPUI's own half-second delay: by the time it shows
        // the pointer has settled, so it should not then pop.
        motion::appear("tip-in", card(self.title.clone(), theme::calm().text, self.note.clone(), self.mono), 0., motion::QUICK)
    }
}

/// A plain tooltip with a name and an optional quieter line, for the small
/// icon buttons that need nothing more.
pub fn tip(title: impl Into<SharedString>, note: Option<SharedString>, cx: &mut App) -> AnyView {
    let title = title.into();
    cx.new(move |_| Tip { title, note, mono: false }).into()
}

/// One row of a list tooltip: its number, its name, whether the name is a
/// command (set in mono), and whether it is still running.
pub struct ListRow {
    pub n: usize,
    pub name: SharedString,
    pub command: bool,
    pub running: bool,
}

/// A tooltip listing several things, one line each. A list joined into one
/// note wrapped its long lines (a shell command runs to hundreds of
/// characters) past the card's measured height, so the text spilled out of
/// the card over whatever was beneath. Each row here is one line, cut with an
/// ellipsis, in a card of fixed width.
pub struct ListTip {
    pub title: SharedString,
    pub rows: Vec<ListRow>,
}

/// How many rows a list tooltip shows before it says how many more there are.
const LIST_MAX: usize = 12;

impl Render for ListTip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        let extra = self.rows.len().saturating_sub(LIST_MAX);
        let card = div()
            .font_family(theme::SANS)
            .w(px(340.))
            .px(px(10.))
            .py(px(8.))
            .rounded(px(10.))
            .bg(t.box_bg)
            .border_1()
            .border_color(t.line)
            .shadow_md()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(div().pb(px(2.)).text_size(px(12.5)).font_weight(gpui::FontWeight::MEDIUM).text_color(t.text).child(self.title.clone()))
            .children(self.rows.iter().take(LIST_MAX).map(|r| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(18.))
                    .child(
                        div()
                            .flex_none()
                            .w(px(18.))
                            .text_size(px(11.5))
                            .text_color(if r.running { t.accent } else { t.text3 })
                            // A command is not numbered (the agents pill's rule).
                            .when(r.command, |d| d.child(
                                gpui::svg().path(crate::assets::icon("terminal-window")).size(px(12.)).text_color(if r.running { t.accent } else { t.text3 }),
                            ))
                            .when(!r.command, |d| d.child(r.n.to_string())),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_color(if r.running { t.text2 } else { t.text3 })
                            .when(r.command, |d| d.font_family(theme::MONO).text_size(px(11.)))
                            .when(!r.command, |d| d.text_size(px(12.)))
                            .child(r.name.clone()),
                    )
            }))
            .when(extra > 0, |d| d.child(div().text_size(px(11.5)).text_color(t.text3).child(format!("and {extra} more"))));
        motion::appear("tip-in", card, 0., motion::QUICK)
    }
}
