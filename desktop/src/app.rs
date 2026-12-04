// Starts the app: fonts, assets, the main window.

use crate::assets::Assets;
use crate::model;
use crate::theme;
use crate::ui::composer::Composer;
use crate::ui::conversation::ConversationView;
use gpui::{App, Bounds, Context, Entity, Window, WindowBounds, WindowOptions, div, prelude::*, px, size};
use std::borrow::Cow;

struct Root {
    conversation: Entity<ConversationView>,
    composer: Entity<Composer>,
}

impl Render for Root {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        div()
            .size_full()
            .flex()
            .bg(t.canvas)
            .text_color(t.text)
            .font_family(theme::SANS)
            .child(div().w(px(268.)).h_full().p_3().child(div().font_family(theme::SERIF).text_xl().child("kunai")))
            .child(div().flex_1().h_full().flex().flex_col().child(self.conversation.clone()).child(self.composer.clone()))
    }
}

fn load_fonts(cx: &App) -> anyhow::Result<()> {
    let fonts: Vec<Cow<'static, [u8]>> = theme::FONT_FILES.iter().map(|b| Cow::Borrowed(*b)).collect();
    cx.text_system().add_fonts(fonts)
}

pub fn run() {
    gpui_platform::application().with_assets(Assets).run(|cx: &mut App| {
        if let Err(e) = load_fonts(cx) {
            eprintln!("kunai: could not load the bundled fonts: {e:#}");
        }
        let bounds = Bounds::centered(None, size(px(1280.), px(820.)), cx);
        cx.open_window(
            WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() },
            |_, cx| {
                let conversation = cx.new(|_| ConversationView::new(model::fixture()));
                let composer = cx.new(|_| Composer::new());
                cx.new(|_| Root { conversation, composer })
            },
        )
        .expect("open the main window");
        cx.activate(true);
    });
}
