// The quick panel on its own, fed from sample data over a dark backdrop that
// stands in for the video it floats above, so it can be designed and
// screenshot without a server or a global shortcut.
//
//   cargo run --example quick [-- flags]
//
//   --open ID       start with that session opened (s1 working, s2 needs you)
//   --drive SCRIPT  click and type through the window (see src/drive.rs)

use gpui::{App, Bounds, Context, Entity, Window, WindowBounds, WindowOptions, div, linear_color_stop, linear_gradient, prelude::*, px, rgb, size};
use kunai_desktop::assets::Assets;
use kunai_desktop::model::SessionState;
use kunai_desktop::theme;
use kunai_desktop::ui::quick::{QuickAsk, QuickEvent, QuickFocus, QuickPanel, QuickRecent, QuickSession, WINDOW_H, WINDOW_W};
use std::borrow::Cow;
use std::time::Duration;

struct Root {
    panel: Entity<QuickPanel>,
}

impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        // A dim, warm wash where a video would be.
        div()
            .size_full()
            .bg(linear_gradient(160., linear_color_stop(rgb(0x2a2622), 0.), linear_color_stop(rgb(0x0f0e0d), 1.)))
            .child(self.panel.clone())
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

fn sessions() -> Vec<QuickSession> {
    // Running for this many seconds, so the clocks tick from there.
    let s = |id: &str, title: &str, project: &str, state, activity: &str, secs: Option<i64>| QuickSession {
        id: id.into(),
        title: title.into(),
        project: Some(project.into()),
        state,
        activity: Some(activity.into()),
        started_ms: secs.map(|s| now_ms() - s * 1000),
    };
    vec![
        s("s3", "Candidate table pagination", "hiring", SessionState::Running, "Running npm test -- table.spec.ts", Some(18)),
        s("s1", "Ring buffer stops copying", "kunai", SessionState::Running, "Writing the wrap-around test", Some(102)),
        s("s2", "Tailnet device sign-in", "kunai", SessionState::AwaitingPermission, "Wants to run git push origin refs/heads/nightly", None),
        s("s4", "Flaky share-gate test", "kunai", SessionState::Idle, "Fixed: the gate now waits for the listener before dialing.", None),
        s("s5", "Usage page across machines", "kunai", SessionState::Idle, "The fleet total now names a machine that did not answer.", None),
    ]
}

fn recent() -> Vec<QuickRecent> {
    let r = |id: &str, title: &str, project: &str| QuickRecent { id: id.into(), title: title.into(), project: Some(project.into()) };
    vec![
        r("h1", "Review #7: resume parser", "kunai"),
        r("h2", "Guest uploads stay images", "kunai"),
        r("h3", "Interview loop scheduling", "hiring"),
    ]
}

fn focus(id: &str) -> QuickFocus {
    match id {
        "s2" => QuickFocus {
            id: "s2".into(),
            title: "Tailnet device sign-in".into(),
            project: Some("kunai".into()),
            state: Some(SessionState::AwaitingPermission),
            asked: Some("Push the fix to nightly once the tests pass.".into()),
            reply: "All 412 tests pass, including the two new ones for the device's first visit. The certificate is now fetched the moment the device has a name, so the phone's first visit no longer times out.".into(),
            ask: Some(QuickAsk {
                id: "r1".into(),
                tool: "Bash".into(),
                title: "Claude wants to run a command".into(),
                detail: Some("git push origin refs/heads/nightly".into()),
            }),
            ..Default::default()
        },
        _ => QuickFocus {
            id: id.into(),
            title: "Ring buffer stops copying".into(),
            project: Some("kunai".into()),
            state: Some(SessionState::Running),
            started_ms: Some(now_ms() - 102_000),
            asked: Some("Make the ring grow lazily and go circular.".into()),
            reply: "Each AppEvent is 744 bytes, so an empty session reserved 5.7 MB before it held anything. The ring now keeps a head index and grows as events arrive: adding to a full ring takes 78 ns instead of 0.49 ms.".into(),
            live: Some("Writing the wrap-around test".into()),
            ..Default::default()
        },
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let value = |f: &str| args.iter().position(|a| a == f).and_then(|i| args.get(i + 1)).cloned();
    let open = value("--open");
    let one = args.iter().any(|a| a == "--one");
    let script = value("--drive");
    gpui_platform::application().with_assets(Assets).run(move |cx: &mut App| {
        let fonts: Vec<Cow<'static, [u8]>> = theme::FONT_FILES.iter().map(|b| Cow::Borrowed(*b)).collect();
        cx.text_system().add_fonts(fonts).expect("fonts");
        let bounds = Bounds::centered(None, size(px(WINDOW_W + 200.), px(WINDOW_H + 60.)), cx);
        let window = cx
            .open_window(WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() }, |window, cx| {
                let panel = cx.new(|cx| QuickPanel::new(window, cx));
                panel.update(cx, |p, cx| {
                    let mut all = sessions();
                    if one {
                        all.truncate(1);
                    }
                    p.set_sessions(all, cx);
                    p.set_recent(recent(), cx);
                });
                // Answer the panel the way the app will: a focus for an opened
                // session, and a line on stdout for everything else.
                cx.subscribe(&panel, |panel, ev: &QuickEvent, cx| match ev {
                    QuickEvent::Focus(id) => {
                        println!("focus {id}");
                        let (panel, id) = (panel.clone(), id.clone());
                        cx.spawn(async move |cx| {
                            cx.background_executor().timer(Duration::from_millis(250)).await;
                            let _ = panel.update(cx, |p, cx| p.set_focus(Some(focus(&id)), cx));
                        })
                        .detach();
                    }
                    QuickEvent::Unfocus => println!("unfocus"),
                    QuickEvent::Send { id, text } => println!("send {id}: {text}"),
                    QuickEvent::Answer { id, request, allow } => println!("answer {id} {request} allow={allow}"),
                    QuickEvent::Stop(id) => println!("stop {id}"),
                    QuickEvent::OpenInApp(id) => println!("open in app {id}"),
                    QuickEvent::Resume(id) => println!("resume {id}"),
                    QuickEvent::Action(a) => println!("action {a:?}"),
                    QuickEvent::Dismiss(why) => println!("dismiss: {why}"),
                })
                .detach();
                if let Some(id) = open.clone() {
                    panel.update(cx, |p, cx| p.open(&id, window, cx));
                }
                cx.new(|_| Root { panel })
            })
            .expect("open window");
        if let Some(script) = script.clone() {
            kunai_desktop::drive::drive(window.into(), script, Duration::from_millis(1500), cx);
        }
        cx.activate(true);
    });
}
