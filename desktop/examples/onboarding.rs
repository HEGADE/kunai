// The welcome deck on its own, with a picture's facts (no server needed), so
// it can be developed and screenshot headless.
//
//   cargo run --example onboarding -- [flags]
//   scripts/preview.sh onboarding /tmp/o.png 4 -- --card 4 --granted
//
//   --card N        start at card N (1-based), the ones before it done
//   --granted       the microphone and Screen Recording already allowed
//   --no-screen     the deck as Linux and Windows have it (no Screen
//                   Recording card, five cards)
//   --server URL    read the real facts from this kunai server instead
//   --drive SCRIPT  after 3s, click and type through the window's own input
//                   dispatch (see src/drive.rs)
//
// KUNAI_REDUCE_MOTION=1 shows it with motion off.

use gpui::{App, Bounds, TitlebarOptions, WindowBounds, WindowOptions, prelude::*, px, size};
use kunai_desktop::assets::Assets;
use kunai_desktop::theme;
use kunai_desktop::ui::onboarding::{Onboarding, Options, facts::Facts};
use std::borrow::Cow;
use std::time::Duration;

fn main() {
    let mut card = 1usize;
    let mut granted = false;
    let mut with_screen = true;
    let mut server = None;
    let mut drive = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--card" => card = args.next().and_then(|n| n.parse().ok()).unwrap_or(1),
            "--granted" => granted = true,
            "--no-screen" => with_screen = false,
            "--server" => server = args.next(),
            "--drive" => drive = args.next(),
            other => {
                eprintln!("onboarding: unknown argument {other}");
                std::process::exit(2)
            }
        }
    }
    gpui_platform::application().with_assets(Assets).run(move |cx: &mut App| {
        let fonts: Vec<Cow<'static, [u8]>> = theme::FONT_FILES.iter().map(|b| Cow::Borrowed(*b)).collect();
        cx.text_system().add_fonts(fonts).ok();
        kunai_desktop::ui::motion::init(cx);
        let bounds = Bounds::centered(None, size(px(1100.), px(720.)), cx);
        let opts = Options {
            server: server.clone().unwrap_or_default(),
            start_at: card.saturating_sub(1),
            facts: server.is_none().then(|| Facts::fixture(granted)),
            with_screen,
        };
        let window = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions { title: Some("kunai".into()), appears_transparent: true, ..Default::default() }),
                    ..Default::default()
                },
                |_, cx| cx.new(|cx| Onboarding::new(opts, cx)),
            )
            .expect("open the window");
        if let Some(script) = drive {
            kunai_desktop::drive::drive(window.into(), script, Duration::from_secs(3), cx);
        }
        cx.activate(true);
    });
}
