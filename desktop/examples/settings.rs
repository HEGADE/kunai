// Settings on its own, filling a window as it fills the app's, against a
// real server (or the reference fleet), so it can be developed and
// screenshot without the rest of the app.
//
//   cargo run --example settings -- --server http://127.0.0.1:8894 [flags]
//
//   --server URL      the kunai server (default http://127.0.0.1:8443)
//   --section NAME    open this page (accounts, network, channels,
//                     automation, github, app, appearance, voice, quick,
//                     updates)
//   --fixture         the reference fleet instead of a server
//   --machine ID      open the page on this machine of the fleet (a fixture's
//                     "linux", say)
//   --appearance X    light, dark or system
//   --drive SCRIPT    after 3s, click and type through the window's own input
//                     dispatch (see src/drive.rs)

use gpui::{App, Bounds, Context, Entity, Window, WindowBounds, WindowOptions, div, prelude::*, px, size};
use kunai_desktop::api::Client;
use kunai_desktop::assets::Assets;
use kunai_desktop::theme;
use kunai_desktop::ui::settings::{SettingsView, Tab};
use std::borrow::Cow;
use std::time::Duration;

struct Root {
    settings: Entity<SettingsView>,
}

impl Render for Root {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.settings.clone())
    }
}

fn section(name: &str) -> Option<Tab> {
    Tab::parse(name)
}

fn main() {
    let mut server = "http://127.0.0.1:8443".to_string();
    let mut open = None;
    let mut drive = None;
    let mut fixture = false;
    let mut machine: Option<String> = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--server" => server = args.next().unwrap_or(server),
            "--section" => open = args.next().as_deref().and_then(section),
            "--drive" => drive = args.next(),
            "--fixture" => fixture = true,
            "--machine" => machine = args.next(),
            "--appearance" => kunai_desktop::ui::appearance::force(kunai_desktop::ui::appearance::Choice::parse(&args.next().unwrap_or_default())),
            other => {
                eprintln!("settings: unknown argument {other}");
                std::process::exit(2)
            }
        }
    }
    gpui_platform::application().with_assets(Assets).run(move |cx: &mut App| {
        let fonts: Vec<Cow<'static, [u8]>> = theme::FONT_FILES.iter().map(|b| Cow::Borrowed(*b)).collect();
        cx.text_system().add_fonts(fonts).ok();
        kunai_desktop::ui::motion::init(cx);
        kunai_desktop::ui::appearance::init(cx);
        // KUNAI_DESKTOP_WINDOW=WxH, as the app reads it, so shot.sh can fill
        // a taller screen with the whole page.
        let (w, h) = std::env::var("KUNAI_DESKTOP_WINDOW")
            .ok()
            .and_then(|v| {
                let (w, h) = v.split_once('x')?;
                Some((w.parse::<f32>().ok()?, h.parse::<f32>().ok()?))
            })
            .unwrap_or((1280., 820.));
        let bounds = Bounds::centered(None, size(px(w), px(h)), cx);
        let client = Client::new(&server);
        let window = cx
            .open_window(WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() }, |_, cx| {
                let settings = cx.new(|cx| {
                    let mut v = SettingsView::new(client, cx);
                    if fixture {
                        v.use_fixture();
                    }
                    v.refresh(cx);
                    if let Some(s) = open {
                        match &machine {
                            Some(id) => v.show_on(id, s, cx),
                            None => v.show(s, cx),
                        }
                    }
                    v
                });
                cx.new(|_| Root { settings })
            })
            .expect("open the window");
        if let Some(script) = drive {
            kunai_desktop::drive::drive(window.into(), script, Duration::from_secs(3), cx);
        }
        // The shortcut service, so Change on a shortcut takes the new keys
        // here as it does in the app (nothing is bound to them).
        if let Err(e) = kunai_desktop::hotkey::start(cx) {
            eprintln!("settings example: no shortcut service: {e}");
        }
        cx.activate(true);
    });
}
