// Drives a window the way a person would, for checking the app where nobody
// can click: the Linux box this is developed on has no input simulator, and
// the Mac it ships to is somebody else's. Input goes through the window's own
// dispatch, so a click lands exactly where a real one would, hit-testing and
// all, and a keystroke takes the real key-binding path.
//
// A script is whitespace-separated steps:
//   click:X,Y      a left click at that window position (logical pixels)
//   dbl:X,Y        a double click
//   move:X,Y       the pointer moves there (hover)
//   scroll:X,Y,DY  a wheel scroll at that position, DY pixels (negative is down)
//   wait:MS        pause
//   t:word         type each character of the word ("t:hi" types h, i)
//   anything else  a keystroke as GPUI spells it: "enter", "cmd-k", "escape"
// Every step is echoed to stderr as "drive: <step>", so a log shows where a
// run got to.

use gpui::{
    AnyWindowHandle, App, AppContext as _, AsyncApp, Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PlatformInput, ScrollDelta, ScrollEvent, point, px,
};
use std::time::Duration;

/// Runs `script` against `window`, starting after `delay` (the first frames
/// and the first server answers need time to land).
pub fn drive(window: AnyWindowHandle, script: String, delay: Duration, cx: &mut App) {
    cx.spawn(async move |cx: &mut AsyncApp| {
        cx.background_executor().timer(delay).await;
        for step in script.split_whitespace() {
            eprintln!("drive: {step}");
            run_step(window, step, cx).await;
        }
        eprintln!("drive: done");
    })
    .detach();
}

async fn run_step(window: AnyWindowHandle, step: &str, cx: &mut AsyncApp) {
    let pos = |s: &str| {
        let mut xy = s.split(',').filter_map(|v| v.parse::<f32>().ok());
        Some(point(px(xy.next()?), px(xy.next()?)))
    };
    if let Some(ms) = step.strip_prefix("wait:").and_then(|v| v.parse::<u64>().ok()) {
        cx.background_executor().timer(Duration::from_millis(ms)).await;
        return;
    }
    if let Some(p) = step.strip_prefix("move:").and_then(pos) {
        let _ = cx.update_window(window, |_, w, cx| {
            w.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: p, ..Default::default() }), cx);
        });
        cx.background_executor().timer(Duration::from_millis(80)).await;
        return;
    }
    if let Some(rest) = step.strip_prefix("scroll:") {
        let v: Vec<f32> = rest.split(',').filter_map(|v| v.parse().ok()).collect();
        if let [x, y, dy] = v[..] {
            let _ = cx.update_window(window, |_, w, cx| {
                let position = point(px(x), px(y));
                w.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position, ..Default::default() }), cx);
                let ev = ScrollEvent {
                    position,
                    delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
                    ..Default::default()
                };
                w.dispatch_event(PlatformInput::Scroll(ev), cx);
            });
            cx.background_executor().timer(Duration::from_millis(150)).await;
        }
        return;
    }
    let click = step.strip_prefix("click:").map(|s| (s, 1)).or_else(|| step.strip_prefix("dbl:").map(|s| (s, 2)));
    if let Some((at, count)) = click {
        let Some(position) = pos(at) else { return };
        let _ = cx.update_window(window, |_, w, cx| {
            w.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position, ..Default::default() }), cx);
            for n in 1..=count {
                let down = MouseDownEvent {
                    button: MouseButton::Left,
                    position,
                    click_count: n,
                    modifiers: Modifiers::default(),
                    first_mouse: false,
                };
                w.dispatch_event(PlatformInput::MouseDown(down), cx);
                let up = MouseUpEvent {
                    button: MouseButton::Left,
                    position,
                    click_count: n,
                    modifiers: Modifiers::default(),
                };
                w.dispatch_event(PlatformInput::MouseUp(up), cx);
            }
        });
        cx.background_executor().timer(Duration::from_millis(150)).await;
        return;
    }
    let strokes: Vec<String> = match step.strip_prefix("t:") {
        Some(text) => text.chars().map(|c| if c == '_' { "space".to_string() } else { c.to_string() }).collect(),
        None => vec![step.to_string()],
    };
    for s in strokes {
        let _ = cx.update_window(window, |_, w, cx| {
            if let Ok(ks) = Keystroke::parse_with_os(&s, cx.platform_info().os) {
                w.dispatch_keystroke(ks, cx);
            }
        });
        cx.background_executor().timer(Duration::from_millis(15)).await;
    }
}
