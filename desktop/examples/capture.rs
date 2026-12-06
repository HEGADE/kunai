// "Point at it" on its own: the overlay opened straight over a still, no
// shortcut, no server, no microphone, so it can be designed and screenshot
// on a box with no screen to capture. The still is the capture engine's
// stand-in (KUNAI_CAPTURE_FAKE=/path/to/still.png), with its three windows.
//
//   KUNAI_CAPTURE_FAKE=still.png cargo run --example capture [-- flags]
//
//   --at X,Y          the pointer (default the middle of the video)
//   --widen N         N notches of the wheel
//   --drag X,Y,W,H    an area dragged out instead
//   --hold            a click has held the selection
//   --words "..."     what was said; the last word stays unsettled
//   --secs N          the timer
//   --no-key          no voice key saved: the picture goes alone
//   --to "..."        the card's destination line
//   --notice sent|access   the note shown after, over the still
//   --drive SCRIPT    click, scroll and drag through the window (src/drive.rs)

use gpui::{App, Bounds, Window, div, point, prelude::*, px, size};
use kunai_desktop::assets::Assets;
use kunai_desktop::theme;
use kunai_desktop::ui::capture::card::{BARS, CardView};
use kunai_desktop::ui::capture::notice::{self, Note, Tone};
use kunai_desktop::ui::capture::{CaptureOverlay, window as capwin};
use std::borrow::Cow;
use std::time::Duration;

struct Shot {
    overlay: gpui::Entity<CaptureOverlay>,
    note: Option<Note>,
}

impl Render for Shot {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        let mut root = div().size_full().relative().child(self.overlay.clone());
        if let Some(n) = &self.note {
            // Where the note's own window would sit: top centre of the display.
            root = root.child(div().absolute().top(px(44.)).left_0().right_0().flex().justify_center().child(notice::render(n, |_, _| {})));
        }
        root
    }
}

fn nums(s: &str) -> Vec<f32> {
    s.split(',').filter_map(|v| v.trim().parse().ok()).collect()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let value = |f: &str| args.iter().position(|a| a == f).and_then(|i| args.get(i + 1)).cloned();
    let flag = |f: &str| args.iter().any(|a| a == f);
    let at = value("--at").map(|v| nums(&v)).filter(|v| v.len() == 2).map(|v| (v[0], v[1])).unwrap_or((420., 260.));
    let widen: i32 = value("--widen").and_then(|v| v.parse().ok()).unwrap_or(0);
    let drag = value("--drag").map(|v| nums(&v)).filter(|v| v.len() == 4);
    let hold = flag("--hold");
    let words = value("--words").unwrap_or_default();
    let secs: u64 = value("--secs").and_then(|v| v.parse().ok()).unwrap_or(4);
    let no_key = flag("--no-key");
    let to = value("--to").unwrap_or_else(|| "To Share gate drops the first dial".into());
    let note = value("--notice");
    let script = value("--drive");
    let key = if cfg!(target_os = "macos") { "alt+shift+space" } else { "alt+shift+space" };

    // The last word is the unsettled tail, as a recogniser leaves it mid-word.
    let (finals, interim) = match words.trim().rsplit_once(' ') {
        Some((f, i)) if !no_key => (f.to_string(), i.to_string()),
        _ if no_key => (String::new(), String::new()),
        _ => (String::new(), words.trim().to_string()),
    };
    let mut levels = [0f32; BARS];
    for (i, l) in levels.iter_mut().enumerate() {
        *l = if words.is_empty() { 0.05 } else { [0.15, 0.55, 0.85, 0.35, 0.1, 0.7, 0.95, 0.4, 0.2, 0.6, 0.3, 0.8, 0.5, 0.25][i % 14] };
    }
    let card = CardView {
        to,
        key: kunai_desktop::hotkey::display(key),
        has_key: !no_key,
        finals,
        interim,
        levels,
        secs,
        error: None,
        locked: false,
    };

    gpui_platform::application().with_assets(Assets).run(move |cx: &mut App| {
        let fonts: Vec<Cow<'static, [u8]>> = theme::FONT_FILES.iter().map(|b| Cow::Borrowed(*b)).collect();
        cx.text_system().add_fonts(fonts).expect("fonts");
        kunai_desktop::ui::motion::init(cx);
        kunai_desktop::ui::capture::bind_keys(cx);
        let snap = match kunai_capture::snapshot_at(at) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("capture: {e:#} (set KUNAI_CAPTURE_FAKE to a still)");
                return cx.quit();
            }
        };
        let points = snap.frame.size_points();
        let located = capwin::Located {
            display: None,
            bounds: Bounds::new(point(px(0.), px(0.)), size(px(points.0), px(points.1))),
            local: at,
            global: at,
        };
        let note = note.map(|n| match n.as_str() {
            "access" => Note {
                tone: Tone::Problem,
                title: "kunai needs Screen Recording access to see the screen".into(),
                detail: Some("Turn kunai on, then hold the keys again.".into()),
                action: Some(("Open Settings".into(), String::new())),
            },
            _ => Note { tone: Tone::Sent, title: "Sent to Share gate drops the first dial".into(), detail: None, action: None },
        });
        let card2 = card.clone();
        let opened = capwin::open(
            &located,
            points,
            move |_, cx| {
                let mut o = CaptureOverlay::new(snap, at, card2, cx);
                if widen != 0 {
                    o.widen(widen, cx);
                }
                if let Some(d) = &drag {
                    o.set_area(kunai_capture::Rect { x: d[0], y: d[1], w: d[2], h: d[3] }, cx);
                }
                if hold {
                    o.hold_current(cx);
                }
                o
            },
            cx,
        );
        let handle = match opened {
            Ok(h) => h,
            Err(e) => {
                eprintln!("capture: could not open the overlay: {e:#}");
                return cx.quit();
            }
        };
        let _ = handle.update(cx, |o, _, cx| {
            cx.subscribe_self(|_, ev: &kunai_desktop::ui::capture::CaptureEvent, _| match ev {
                kunai_desktop::ui::capture::CaptureEvent::Cancel => println!("cancel"),
                kunai_desktop::ui::capture::CaptureEvent::Release => println!("release"),
            })
            .detach();
            println!("selected: {}", o.selection().label);
        });
        if let Some(n) = note {
            // The note is drawn over the overlay here; in the app it is a
            // window of its own.
            let _ = handle.update(cx, |_, window, cx| {
                let overlay = cx.entity();
                window.replace_root(cx, |_, _| Shot { overlay, note: Some(n) });
            });
        }
        if let Some(script) = script.clone() {
            kunai_desktop::drive::drive(handle.into(), script, Duration::from_millis(800), cx);
        }
    });
}
