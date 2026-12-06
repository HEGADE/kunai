// The Usage and Reviews screens on their own, against a real server, so they
// can be developed, driven and screenshot without the shell:
//
//   cargo run --example screens -- --server URL --screen usage|reviews
//
//   --fixture       no server: every state of the quota card (usage only)
//   --review ID     open this review's workspace at start (reviews only)
//   --drive SCRIPT  after 3s, click and type through the window (src/drive.rs)
//
// What the Reviews screen asks the shell to do (open a session) is printed to
// stderr as "event: open-session ID", so a drive script can check it.

use gpui::{AnyView, App, Bounds, Context, Entity, Render, Window, WindowBounds, WindowOptions, div, prelude::*, px, size};
use kunai_desktop::api::Client;
use kunai_desktop::assets::Assets;
use kunai_desktop::theme;
use kunai_desktop::ui::reviews::{ReviewsEvent, ReviewsView};
use kunai_desktop::ui::usage::UsageView;
use std::borrow::Cow;

struct Root {
    view: AnyView,
}

impl Render for Root {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().bg(theme::calm().canvas).child(self.view.clone())
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let value = |f: &str| args.iter().position(|a| a == f).and_then(|i| args.get(i + 1)).cloned();
    let server = value("--server").unwrap_or_else(|| "http://127.0.0.1:8443".into());
    let screen = value("--screen").unwrap_or_else(|| "usage".into());
    let review = value("--review");
    let drive = value("--drive");
    let fixture = args.iter().any(|a| a == "--fixture");

    gpui_platform::application().with_assets(Assets).run(move |cx: &mut App| {
        let fonts: Vec<Cow<'static, [u8]>> = theme::FONT_FILES.iter().map(|b| Cow::Borrowed(*b)).collect();
        kunai_desktop::ui::motion::init(cx);
        if let Err(e) = cx.text_system().add_fonts(fonts) {
            eprintln!("fonts: {e:#}");
        }
        let client = Client::new(&server);
        let bounds = Bounds::centered(None, size(px(1280.), px(820.)), cx);
        let window = cx
            .open_window(WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() }, |window, cx| {
                let view: AnyView = if screen == "reviews" {
                    let v: Entity<ReviewsView> = cx.new(|cx| ReviewsView::new(client.clone(), cx));
                    cx.subscribe(&v, |_, ev: &ReviewsEvent, _| match ev {
                        ReviewsEvent::OpenSession(id) => eprintln!("event: open-session {id}"),
                    })
                    .detach();
                    v.update(cx, |v, cx| {
                        v.refresh(cx);
                        if let Some(id) = &review {
                            v.open(id.clone(), window, cx);
                        }
                    });
                    v.into()
                } else {
                    let v: Entity<UsageView> = cx.new(|cx| UsageView::new(client.clone(), cx));
                    v.update(cx, |v, cx| if fixture { v.show_fixture(cx) } else { v.refresh(cx) });
                    v.into()
                };
                cx.new(|_| Root { view })
            })
            .expect("open the window");
        if let Some(script) = drive.clone() {
            kunai_desktop::drive::drive(window.into(), script, std::time::Duration::from_secs(3), cx);
        }
        cx.activate(true);
    });
}
