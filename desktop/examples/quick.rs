// The quick panel on its own, fed from sample data over a stand-in desktop
// (a warm wash with an app window on it, as the design was drawn over), so it
// can be designed and screenshot without a server or a global shortcut. The
// window is the design's own 1000x680, with the panel in the middle of it
// where the design puts it, so a screenshot lays over the design 1:1.
//
//   cargo run --example quick [-- flags]
//
//   --open ID       start with that session opened (s4 at rest with a long
//                   reply, as the design draws it; s3 and s1 working; s2
//                   needs you)
//   --one           only the first session
//   --no-recent     no past sessions
//   --many          a dozen past sessions, so the list reaches its cap
//   --drive SCRIPT  click and type through the window (see src/drive.rs);
//                   "down" moves the selection, "enter" opens a row
//
// The panel sits in a box the size of its window at its tallest, top edge
// fixed, and draws itself at its own height inside it, as its real window
// is sized to it.

use gpui::{
    App, Bounds, Context, Entity, Window, WindowBounds, WindowOptions, div, linear_color_stop, linear_gradient, prelude::*, px,
    rgb, rgba, size,
};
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
        // A light app window, a little see-through, with its sidebar.
        let app = div()
            .absolute()
            .left(px(70.))
            .top(px(60.))
            .w(px(860.))
            .h(px(560.))
            .rounded(px(12.))
            .bg(rgba(0xfaf9f6e6))
            .overflow_hidden()
            .child(div().absolute().left_0().top_0().bottom_0().w(px(230.)).bg(rgba(0xf3f0eae6)));
        div()
            .size_full()
            .relative()
            .bg(linear_gradient(115., linear_color_stop(rgb(0xe6bfa0), 0.), linear_color_stop(rgb(0xb4c1d8), 1.)))
            .child(app)
            .child(
                div()
                    .absolute()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(div().flex_none().w(px(WINDOW_W)).h(px(WINDOW_H)).child(self.panel.clone())),
            )
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

fn sessions() -> Vec<QuickSession> {
    // Running for this many seconds, so the clocks tick from there; resting
    // for that many minutes.
    let s = |id: &str, title: &str, project: &str, state, activity: &str, secs: Option<i64>, rested: Option<i64>| QuickSession {
        id: id.into(),
        title: title.into(),
        project: Some(project.into()),
        state,
        activity: Some(activity.into()),
        started_ms: secs.map(|s| now_ms() - s * 1000),
        last_ms: rested.map(|m| now_ms() - m * 60_000),
    };
    vec![
        s("s3", "Candidate table pagination", "hiring", SessionState::Running, "Running npm test -- table.spec.ts", Some(21), None),
        s("s1", "Ring buffer stops copying", "kunai", SessionState::Running, "Writing the wrap-around test", Some(105), None),
        s("s2", "Tailnet device sign-in", "kunai", SessionState::AwaitingPermission, "Wants to run git push origin refs/heads/nightly", None, None),
        s("s4", "kunai_development", "kunai", SessionState::Idle, "All three are merged into nightly; the app build is running.", None, Some(7)),
    ]
}

fn recent(many: bool) -> Vec<QuickRecent> {
    let r = |id: &str, title: &str, project: &str, days: i64| QuickRecent {
        id: id.into(),
        title: title.into(),
        project: Some(project.into()),
        at_ms: Some(now_ms() - days * 86_400_000),
        // The app has no words of a past session to show.
        said: None,
    };
    let mut out = vec![
        r("h1", "Review #7: resume parser", "kunai", 1),
        r("h2", "Guest uploads stay images", "kunai", 3),
        r("h3", "Interview loop scheduling", "hiring", 6),
    ];
    if many {
        out.extend((0..9).map(|i| r(&format!("m{i}"), &format!("Older session {}", i + 1), "kunai", 7 + i)));
    }
    out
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
        "s3" => QuickFocus {
            id: "s3".into(),
            title: "Candidate table pagination".into(),
            project: Some("hiring".into()),
            state: Some(SessionState::Running),
            started_ms: Some(now_ms() - 21_000),
            // A pasted terminal log, to prove it is clamped rather than
            // taking the panel over.
            asked: Some("The pagination test fails after the filter change, see below:\n\n$ npm test -- table.spec.ts\n> hiring@0.4.1 test\n> vitest run table.spec.ts\n FAIL  src/table/table.spec.ts > pagination > keeps the filters across pages\nAssertionError: expected 'page=2' to include 'status=open'\n    at src/table/table.spec.ts:88:31\n    at processTicksAndRejections (node:internal/process/task_queues:95:5)\n Test Files  1 failed (1)\n      Tests  1 failed | 23 passed (24)".into()),
            reply: "The filters were dropped because the page link was built from the **path** alone, so moving to page 2 lost `status=open`. The table now asks for one page at a time and keeps every filter in the address, so a reload lands on the same page with the same rows.\n\nI am running the table suite again before touching the export, which builds its links the same way.".into(),
            // A long command behind agent set-up, to prove the live line
            // keeps to one quiet line.
            live: Some("Running d=/home/ninja/.cargo/git/checkouts/zed-a70e2ad075855582/fff0cda/crates; grep -rn \"on_reopen\" $d/gpui/src/platform/mac/window.rs $d/gpui/src/app.rs".into()),
            ..Default::default()
        },
        "s4" => QuickFocus {
            id: "s4".into(),
            title: "kunai_development".into(),
            project: Some("kunai".into()),
            state: Some(SessionState::Idle),
            asked: Some("merge 54, 55 and 56".into()),
            reply: "All three are merged into nightly:\n\n- **#54:** the onboarding card asks for Screen Recording and Accessibility together.\n- **#55:** voice has its own Settings tab.\n- **#56:** one shared Accessibility check, and the onboarding text now points at Settings > Voice.\n\nCI is building the new nightly now. When it is out, your Mac app picks it up within about 15 minutes, and the update pill in the sidebar says so before it restarts.\n\nNothing else is waiting on you: the three branches are deleted and the board is clear.".into(),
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
    let no_recent = args.iter().any(|a| a == "--no-recent");
    let many = args.iter().any(|a| a == "--many");
    let script = value("--drive");
    gpui_platform::application().with_assets(Assets).run(move |cx: &mut App| {
        let fonts: Vec<Cow<'static, [u8]>> = theme::FONT_FILES.iter().map(|b| Cow::Borrowed(*b)).collect();
        kunai_desktop::ui::motion::init(cx);
        cx.text_system().add_fonts(fonts).expect("fonts");
        let bounds = Bounds::centered(None, size(px(1000.), px(680.)), cx);
        let window = cx
            .open_window(WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() }, |window, cx| {
                let panel = cx.new(|cx| QuickPanel::new(window, cx));
                panel.update(cx, |p, cx| {
                    let mut all = sessions();
                    if one {
                        all.truncate(1);
                    }
                    p.set_sessions(all, cx);
                    p.set_recent(if no_recent { Vec::new() } else { recent(many) }, cx);
                    let shortcut = kunai_desktop::config::default_shortcut();
                    p.set_shortcut(Some(kunai_desktop::hotkey::display(shortcut)));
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
