// "Add a machine" on its own, in any of its states, with made-up facts and
// no SSH target, so every state can be developed and screenshot headless.
//
//   cargo run --example addmachine -- --state signin
//   scripts/preview.sh addmachine /tmp/am.png 4 -- --state claude-missing
//
//   --state NAME    where, options, nokey, connecting, hostkey, error,
//                   installing, claude-missing, claude-installing,
//                   claude-failed, signin, signin-paste, done-claude, done
//                   (default where)
//   --live          the real sheet instead, connecting for real (against a
//                   throwaway sshd you started; there is no hub, so it can
//                   reach a machine but never register one)
//   --drive SCRIPT  after 3s, click and type through the window's own input
//                   dispatch (see src/drive.rs)
//
// KUNAI_REDUCE_MOTION=1 holds the motion still: the dot rests halfway along
// the curve and a linked curve is drawn whole, as the mockups show them.

use gpui::{App, Bounds, Context, Render, Window, WindowBounds, WindowOptions, div, prelude::*, px, size};
use kunai_desktop::assets::Assets;
use kunai_desktop::theme;
use std::borrow::Cow;
use std::time::Duration;

struct Root;

impl Render for Root {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().relative().bg(theme::calm().canvas).children(kunai_desktop::ui::addmachine::render(cx))
    }
}

fn main() {
    let mut state = "where".to_string();
    let mut drive = None;
    let mut live = false;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--state" => state = args.next().unwrap_or(state),
            "--drive" => drive = args.next(),
            "--live" => live = true,
            other => {
                eprintln!("addmachine: unknown argument {other}");
                std::process::exit(2)
            }
        }
    }
    if !kunai_desktop::ui::addmachine::FIXTURE_STATES.contains(&state.as_str()) {
        eprintln!("addmachine: no state {state}; one of {}", kunai_desktop::ui::addmachine::FIXTURE_STATES.join(", "));
        std::process::exit(2)
    }
    gpui_platform::application().with_assets(Assets).run(move |cx: &mut App| {
        let fonts: Vec<Cow<'static, [u8]>> = theme::FONT_FILES.iter().map(|b| Cow::Borrowed(*b)).collect();
        cx.text_system().add_fonts(fonts).ok();
        kunai_desktop::ui::motion::init(cx);
        let bounds = Bounds::centered(None, size(px(1280.), px(820.)), cx);
        let window = cx
            .open_window(WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() }, |window, cx| {
                if live {
                    let hooks = kunai_desktop::ui::addmachine::Hooks {
                        added: std::rc::Rc::new(|_, _| {}),
                        start_session: std::rc::Rc::new(|_, _, _| {}),
                    };
                    kunai_desktop::ui::addmachine::open("http://127.0.0.1:9", hooks, window, cx);
                } else {
                    kunai_desktop::ui::addmachine::open_fixture(&state, window, cx);
                }
                cx.new(|cx| {
                    cx.observe_global::<kunai_desktop::ui::addmachine::Sheet>(|_, cx| cx.notify()).detach();
                    Root
                })
            })
            .expect("open the window");
        if let Some(script) = drive {
            kunai_desktop::drive::drive(window.into(), script, Duration::from_secs(3), cx);
        }
        cx.activate(true);
    });
}
