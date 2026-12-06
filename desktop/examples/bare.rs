// An empty window and nothing of kunai's: the floor every GPUI window pays,
// so a memory reading of the app can be split into what the framework and
// the graphics driver cost and what kunai adds on top.
//
//   cargo run --release --example bare            the same size as kunai's window
//   cargo run --release --example bare -- --text  plus one line of text, which
//                                                 brings in the glyph atlas
//
// Then, on a Mac: footprint -p bare | head -8

use gpui::{App, Bounds, Context, Window, WindowBounds, WindowOptions, div, prelude::*, px, rgb, size};

struct Bare {
    text: bool,
}

impl Render for Bare {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(rgb(0xf6f3ee))
            .when(self.text, |d| d.p_8().text_color(rgb(0x222222)).child("An empty window, for measuring."))
    }
}

fn main() {
    let text = std::env::args().any(|a| a == "--text");
    gpui_platform::application().run(move |cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1280.), px(820.)), cx);
        cx.open_window(WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() }, |_, cx| {
            cx.new(|_| Bare { text })
        })
        .expect("open a window");
        cx.activate(true);
    });
}
