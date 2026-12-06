// The small note after pointing: "Sent to <session>", or what is missing
// (Screen Recording access) with the button that fixes it.
//
// It has a window of its own at the top of the display, because the person
// is in another app (that is the point of the feature) and kunai's own toasts
// live in kunai's window, which may be behind everything. It never takes the
// keyboard and goes by itself.

use crate::assets::icon;
use crate::theme;
use crate::ui::motion;
use gpui::{
    AnyElement, App, AppContext as _, Bounds, Context, FontWeight, IntoElement, Render, SharedString, Window,
    WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, div, point, prelude::*, px, size, svg,
};

#[derive(Clone, Debug, PartialEq)]
pub enum Tone {
    Sent,
    Problem,
}

#[derive(Clone, Debug)]
pub struct Note {
    pub tone: Tone,
    pub title: String,
    pub detail: Option<String>,
    /// A button: its label and the address it opens.
    pub action: Option<(String, String)>,
}

pub const WIDTH: f32 = 440.;

impl Note {
    /// The window's height: the title wraps rather than being cut, since a
    /// note that asks for something has to be read whole.
    fn height(&self) -> f32 {
        let per_line = if self.action.is_some() { 36 } else { 52 };
        let title = self.title.chars().count().div_ceil(per_line).max(1) as f32;
        let detail = self.detail.as_ref().map(|d| d.chars().count().div_ceil(per_line).max(1) as f32).unwrap_or(0.);
        26. + 18. * title + 18. * detail + 6.
    }
}

/// The note as a card, for its window or for a screenshot.
pub fn render(note: &Note, on_action: impl Fn(&mut Window, &mut App) + 'static) -> AnyElement {
    let t = theme::calm();
    let (glyph, color) = match note.tone {
        Tone::Sent => ("check-circle-fill", t.ok),
        Tone::Problem => ("shield-warning-fill", t.del),
    };
    let action = note.action.clone().map(|(label, _)| {
        div()
            .id("notice-action")
            .flex_none()
            .px(px(10.))
            .py(px(5.))
            .rounded(px(8.))
            .bg(t.sunk)
            .cursor_pointer()
            .hover(|s| s.bg(t.line))
            .text_size(px(12.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(t.text)
            .child(SharedString::from(label))
            .on_click(move |_, window, cx| on_action(window, cx))
    });
    div()
        .w(px(WIDTH))
        .px(px(14.))
        .py(px(12.))
        .rounded(px(12.))
        .bg(t.box_bg)
        .border_1()
        .border_color(t.line)
        .shadow_lg()
        .font_family(theme::SANS)
        .flex()
        .items_start()
        .gap(px(10.))
        .child(div().size(px(18.)).flex_none().flex().items_center().justify_center().child(svg().path(icon(glyph)).size(px(16.)).text_color(color)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(px(13.5))
                        .line_height(px(18.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.text)
                        .child(SharedString::from(note.title.clone())),
                )
                .children(note.detail.clone().map(|d| div().text_size(px(12.5)).text_color(t.text2).child(d))),
        )
        .children(action)
        .into_any_element()
}

struct NoteView {
    note: Note,
}

impl Render for NoteView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let url = self.note.action.as_ref().map(|a| a.1.clone()).unwrap_or_default();
        let card = render(&self.note, move |window, cx| {
            cx.open_url(&url);
            // Done with: the person is on their way to the fix.
            window.remove_window();
        });
        // Elsewhere than a Mac the window may have nothing behind it to see
        // through to (no compositor), so it is filled in the card's colour.
        div()
            .size_full()
            .when(!cfg!(target_os = "macos"), |d| d.bg(theme::calm().box_bg))
            .flex()
            .items_start()
            .justify_center()
            .child(card)
    }
}

/// Shows `note` at the top centre of the display `on` (the overlay's), for
/// as long as its tone says, then closes it.
pub fn show(note: Note, on: Option<gpui::DisplayId>, cx: &mut App) {
    let display = on.and_then(|id| cx.find_display(id)).or_else(|| cx.primary_display());
    let screen = display.as_ref().map(|d| d.bounds()).unwrap_or_else(|| Bounds::new(point(px(0.), px(0.)), size(px(1280.), px(800.))));
    let h = note.height();
    let at = point(screen.origin.x + (screen.size.width - px(WIDTH)) / 2., screen.origin.y + px(44.));
    let stay = if note.tone == Tone::Problem { motion::capture::ASK_FOR } else { motion::capture::SENT_FOR };
    let opened = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(at, size(px(WIDTH), px(h))))),
            display_id: display.map(|d| d.id()),
            titlebar: None,
            kind: WindowKind::PopUp,
            focus: false,
            show: true,
            is_movable: false,
            is_resizable: false,
            is_minimizable: false,
            window_background: if cfg!(target_os = "macos") {
                WindowBackgroundAppearance::Transparent
            } else {
                WindowBackgroundAppearance::Opaque
            },
            ..Default::default()
        },
        |_, cx| cx.new(|_| NoteView { note }),
    );
    let Ok(window) = opened else { return };
    cx.spawn(async move |cx| {
        cx.background_executor().timer(stay).await;
        let _ = window.update(cx, |_, w, _| w.remove_window());
    })
    .detach();
}
