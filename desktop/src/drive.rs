// Drives a window the way a person would, for checking the app where nobody
// can click: the Linux box this is developed on has no input simulator, and
// the Mac it ships to is somebody else's. Input goes through the window's own
// dispatch, so a click lands exactly where a real one would, hit-testing and
// all, and a keystroke takes the real key-binding path.
//
// A script is whitespace-separated steps:
//   click:X,Y      a left click at that window position (logical pixels)
//   dbl:X,Y        a double click
//   rclick:X,Y     a right click
//   shot:PATH      grab the screen into PATH (ffmpeg x11grab of $DISPLAY at
//                  the window's size; the virtual display scripts/shot.sh uses)
//   move:X,Y       the pointer moves there (hover)
//   held:X,Y       the pointer moves there with the left button held (a
//                  drag spread over frames: down:, held:..., up:)
//   wait:MS        pause
//   drag:X1,Y1,X2,Y2  press, move with the button held, release
//   down:X,Y / up:X,Y the left button pressed and left down, then released
//   wheel:X,Y,DY[,DX] the wheel turned there (positive DY scrolls up,
//                  positive DX scrolls left)
//   drop:X,Y,PATH  a file dragged in and dropped there
//   clip:PATH      a PNG put on the clipboard as an image
//   cliptext:PATH  a file's text put on the clipboard (then ctrl-v pastes it)
//   clipout:PATH   write the clipboard's text to PATH (what a copy produced)
//   t:word         type each character of the word ("t:hi" types h, i)
//   anything else  a keystroke as GPUI spells it: "enter", "cmd-k", "escape"
// Input goes to the newest open window (a panel the app opened, say), falling
// back to the window the script was started on. Newest rather than "active":
// a display with no window manager never moves focus between windows.
// Every step is echoed to stderr as "drive: <step>", so a log shows where a
// run got to.

use gpui::{
    AnyWindowHandle, App, AppContext as _, AsyncApp, Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PlatformInput, point, px,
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

async fn run_step(started_on: AnyWindowHandle, step: &str, cx: &mut AsyncApp) {
    let window = cx.update(|cx| cx.windows().last().copied()).unwrap_or(started_on);
    let pos = |s: &str| {
        let mut xy = s.split(',').filter_map(|v| v.parse::<f32>().ok());
        Some(point(px(xy.next()?), px(xy.next()?)))
    };
    if let Some(ms) = step.strip_prefix("wait:").and_then(|v| v.parse::<u64>().ok()) {
        cx.background_executor().timer(Duration::from_millis(ms)).await;
        return;
    }
    let held = step.strip_prefix("held:").and_then(pos);
    if let Some(p) = step.strip_prefix("move:").and_then(pos).or(held) {
        let pressed_button = held.map(|_| MouseButton::Left);
        let _ = cx.update_window(window, |_, w, cx| {
            w.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: p, pressed_button, ..Default::default() }), cx);
        });
        cx.background_executor().timer(Duration::from_millis(80)).await;
        return;
    }
    if let Some(path) = step.strip_prefix("shot:") {
        // A frame or two for the last input to paint.
        cx.background_executor().timer(Duration::from_millis(250)).await;
        let disp = std::env::var("DISPLAY").unwrap_or_else(|_| ":0".into());
        // The virtual display's size, as scripts/shot.sh started it.
        let screen = std::env::var("KUNAI_SHOT_SCREEN").unwrap_or_else(|_| "1280x820".into());
        let _ = std::process::Command::new("ffmpeg")
            .args(["-loglevel", "error", "-y", "-f", "x11grab", "-draw_mouse", "0", "-video_size", &screen, "-i"])
            .arg(&disp)
            .args(["-frames:v", "1", path])
            .status();
        return;
    }
    // drag:X1,Y1,X2,Y2 -- press at the first point, move with the button held,
    // release at the second (selecting text).
    if let Some(rest) = step.strip_prefix("drag:") {
        let v: Vec<f32> = rest.split(',').filter_map(|s| s.parse().ok()).collect();
        let [x1, y1, x2, y2] = v[..] else { return };
        let (from, to) = (point(px(x1), px(y1)), point(px(x2), px(y2)));
        let _ = cx.update_window(window, |_, w, cx| {
            w.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: from, ..Default::default() }), cx);
            let down = MouseDownEvent {
                button: MouseButton::Left,
                position: from,
                click_count: 1,
                modifiers: Modifiers::default(),
                first_mouse: false,
            };
            w.dispatch_event(PlatformInput::MouseDown(down), cx);
            for n in 1..=8 {
                let f = n as f32 / 8.;
                let position = point(px(x1 + (x2 - x1) * f), px(y1 + (y2 - y1) * f));
                let mv = MouseMoveEvent { position, pressed_button: Some(MouseButton::Left), ..Default::default() };
                w.dispatch_event(PlatformInput::MouseMove(mv), cx);
            }
            let up = MouseUpEvent { button: MouseButton::Left, position: to, click_count: 1, modifiers: Modifiers::default() };
            w.dispatch_event(PlatformInput::MouseUp(up), cx);
        });
        cx.background_executor().timer(Duration::from_millis(150)).await;
        return;
    }
    // down:X,Y / up:X,Y -- the left button pressed there and left down, then
    // released: a hold, for anything that acts while held (the mic).
    for (prefix, down) in [("down:", true), ("up:", false)] {
        let Some(rest) = step.strip_prefix(prefix) else { continue };
        let v: Vec<f32> = rest.split(',').filter_map(|s| s.parse().ok()).collect();
        let [x, y] = v[..] else { return };
        let position = point(px(x), px(y));
        let _ = cx.update_window(window, |_, w, cx| {
            let event = if down {
                w.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position, ..Default::default() }), cx);
                PlatformInput::MouseDown(MouseDownEvent {
                    button: MouseButton::Left,
                    position,
                    click_count: 1,
                    modifiers: Modifiers::default(),
                    first_mouse: false,
                })
            } else {
                PlatformInput::MouseUp(MouseUpEvent {
                    button: MouseButton::Left,
                    position,
                    click_count: 1,
                    modifiers: Modifiers::default(),
                })
            };
            w.dispatch_event(event, cx);
        });
        cx.background_executor().timer(Duration::from_millis(50)).await;
        return;
    }
    // wheel:X,Y,DY -- the wheel turned over that point; positive DY scrolls up.
    if let Some(rest) = step.strip_prefix("wheel:") {
        let v: Vec<f32> = rest.split(',').filter_map(|s| s.parse().ok()).collect();
        let (x, y, dy, dx) = match v[..] {
            [x, y, dy] => (x, y, dy, 0.),
            [x, y, dy, dx] => (x, y, dy, dx),
            _ => return,
        };
        let _ = cx.update_window(window, |_, w, cx| {
            let position = point(px(x), px(y));
            w.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position, ..Default::default() }), cx);
            w.dispatch_event(
                PlatformInput::Scroll(gpui::ScrollEvent {
                    position,
                    delta: gpui::ScrollDelta::Pixels(point(px(dx), px(dy))),
                    ..Default::default()
                }),
                cx,
            );
        });
        cx.background_executor().timer(Duration::from_millis(150)).await;
        return;
    }
    // drop:X,Y,PATH -- a file dragged in from outside and released there.
    if let Some(rest) = step.strip_prefix("drop:") {
        let mut parts = rest.splitn(3, ',');
        let (Some(x), Some(y), Some(path)) = (parts.next(), parts.next(), parts.next()) else { return };
        let Some(position) = pos(&format!("{x},{y}")) else { return };
        let paths = gpui::ExternalPaths(std::iter::once(std::path::PathBuf::from(path)).collect());
        let _ = cx.update_window(window, |_, w, cx| {
            w.dispatch_event(PlatformInput::FileDrop(gpui::FileDropEvent::Entered { position, paths }), cx);
            w.dispatch_event(PlatformInput::FileDrop(gpui::FileDropEvent::Pending { position }), cx);
            w.dispatch_event(PlatformInput::FileDrop(gpui::FileDropEvent::Submit { position }), cx);
        });
        cx.background_executor().timer(Duration::from_millis(150)).await;
        return;
    }
    // clip:PATH -- a PNG put on the clipboard as an image, for a paste to read.
    if let Some(path) = step.strip_prefix("clip:") {
        let Ok(bytes) = std::fs::read(path) else { return };
        let _ = cx.update(|cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_image(&gpui::Image::from_bytes(gpui::ImageFormat::Png, bytes)))
        });
        return;
    }
    // cliptext:PATH -- a file's text put on the clipboard, for a paste to read.
    if let Some(path) = step.strip_prefix("cliptext:") {
        let Ok(text) = std::fs::read_to_string(path) else { return };
        let _ = cx.update(|cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string(text)));
        return;
    }
    // clipout:PATH -- the clipboard's text written to a file, to check a copy.
    if let Some(path) = step.strip_prefix("clipout:") {
        let text = cx.update(|cx| cx.read_from_clipboard().and_then(|c| c.text())).unwrap_or_default();
        let _ = std::fs::write(path, text);
        return;
    }
    let button = if step.starts_with("rclick:") { MouseButton::Right } else { MouseButton::Left };
    let click = step
        .strip_prefix("click:")
        .map(|s| (s, 1))
        .or_else(|| step.strip_prefix("dbl:").map(|s| (s, 2)))
        .or_else(|| step.strip_prefix("rclick:").map(|s| (s, 1)));
    if let Some((at, count)) = click {
        let Some(position) = pos(at) else { return };
        let _ = cx.update_window(window, |_, w, cx| {
            w.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position, ..Default::default() }), cx);
            for n in 1..=count {
                let down = MouseDownEvent {
                    button,
                    position,
                    click_count: n,
                    modifiers: Modifiers::default(),
                    first_mouse: false,
                };
                w.dispatch_event(PlatformInput::MouseDown(down), cx);
                let up = MouseUpEvent {
                    button,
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
