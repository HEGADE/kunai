// Starts the app: arguments, fonts, assets, key bindings, the main window.

use crate::assets::Assets;
use crate::theme;
use crate::ui::onboarding::{self, Main};
use crate::ui::shell::{Options, Shell};
use gpui::{App, Bounds, KeyBinding, TitlebarOptions, WindowBounds, WindowOptions, actions, point, prelude::*, px, size};
use std::borrow::Cow;

actions!(kunai, [ToggleSidebar, NewSession, Search, Quit, Dismiss, ToggleQuick, ToggleSettings, OpenAccounts]);

/// The server's plain-HTTP loopback listener: every install serves one.
const DEFAULT_SERVER: &str = "http://127.0.0.1:8443";

const USAGE: &str = "usage: kunai-desktop [--server URL] [--session ID] [--sidebar closed] [--fixture]

  --server URL      the kunai server (default $KUNAI_SERVER, else http://127.0.0.1:8443)
  --session ID      open this live session at start
  --sidebar closed  start with the sidebar closed
  --fixture         show the reference screen without a server
  --appearance X    light, dark or system for this run (not saved)
  --onboarding      show the welcome cards first, as a first run does
  --self-update     check this app's channel for a newer build of the app,
                    install it if there is one, and exit
  --version         print the app's version and channel, and exit
  --server-check    say what the app would do about kunai's server on this
                    computer (take over an earlier install, start its own),
                    and exit; changes nothing

  For checking the app without a keyboard:
  --cwd PATH        the folder a new session starts in
  --send TEXT       after 2s, send TEXT (to --session, else as a new session);
                    repeat to send more, a second apart
  --stop-after N    then press Stop N seconds later
  --drive SCRIPT    after 3s, click and type through the window's own input
                    dispatch (see src/drive.rs): \"click:40,115 wait:500 t:hello enter\"";

/// The window's size when the screen has room for it.
const DEFAULT_WINDOW: (f32, f32) = (1280., 820.);
/// The smallest the window may be made: the sidebar beside a conversation
/// whose composer still fits on one line.
const MIN_WINDOW: (f32, f32) = (900., 600.);
/// How much of the screen's usable area a first window takes.
const SCREEN_SHARE: f32 = 0.9;

/// The first window's size on a screen whose usable area (without the menu
/// bar, dock or taskbar) is `visible`: the default, unless that would not
/// leave a margin, in which case 90% of the area. Never below the minimum,
/// and never larger than the area itself.
fn default_window_size(visible: Option<(f32, f32)>) -> (f32, f32) {
    let Some((vw, vh)) = visible.filter(|(w, h)| *w > 0. && *h > 0.) else { return DEFAULT_WINDOW };
    let fit = |default: f32, min: f32, area: f32| (area * SCREEN_SHARE).min(default).max(min).min(area).round();
    (fit(DEFAULT_WINDOW.0, MIN_WINDOW.0, vw), fit(DEFAULT_WINDOW.1, MIN_WINDOW.1, vh))
}

/// KUNAI_DESKTOP_WINDOW=WxH: an exact first size, for screenshots on a
/// virtual display the window has to fill (scripts/shot.sh).
fn window_size_override() -> Option<(f32, f32)> {
    let v = std::env::var("KUNAI_DESKTOP_WINDOW").ok()?;
    let (w, h) = v.split_once('x')?;
    Some((w.trim().parse().ok()?, h.trim().parse().ok()?))
}

/// The --drive script, if any (kept out of Options: it is about the window,
/// not the shell).
static DRIVE: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// The server this run was started against, for Settings to show.
static SERVER: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// --onboarding: the welcome deck at start whether or not this is a first run.
static ONBOARDING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn server() -> Option<&'static str> {
    SERVER.get().map(String::as_str)
}

fn parse_args() -> Options {
    let mut opts = Options {
        server: std::env::var("KUNAI_SERVER")
            .ok()
            .filter(|s| !s.is_empty())
            .or_else(|| Some(crate::config::load().server).filter(|s| !s.is_empty()))
            .unwrap_or_else(|| DEFAULT_SERVER.into()),
        fixture: false,
        collapsed: false,
        session: None,
        cwd: None,
        send: Vec::new(),
        stop_after: None,
    };
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let (flag, inline) = match a.split_once('=') {
            Some((f, v)) => (f.to_string(), Some(v.to_string())),
            None => (a.clone(), None),
        };
        let mut value = |name: &str| {
            inline.clone().or_else(|| args.next()).unwrap_or_else(|| {
                eprintln!("kunai: {name} needs a value\n\n{USAGE}");
                std::process::exit(2)
            })
        };
        match flag.as_str() {
            "--server" => opts.server = value("--server"),
            "--drive" => {
                let _ = DRIVE.set(value("--drive"));
            }
            "--session" => opts.session = Some(value("--session")),
            "--sidebar" => opts.collapsed = value("--sidebar") == "closed",
            "--fixture" => opts.fixture = true,
            "--appearance" => crate::ui::appearance::force(crate::ui::appearance::Choice::parse(&value("--appearance"))),
            "--onboarding" => ONBOARDING.store(true, std::sync::atomic::Ordering::Relaxed),
            "--server-check" => {
                match crate::local::paths() {
                    Some(p) => print!("{}", crate::local::system::report(&p)),
                    None => eprintln!("kunai: no home folder"),
                }
                std::process::exit(0)
            }
            "--self-update" => std::process::exit(crate::update::cli()),
            "--version" => {
                println!("kunai desktop {} ({})", crate::update::VERSION, crate::update::CHANNEL);
                std::process::exit(0)
            }
            "--cwd" => opts.cwd = Some(value("--cwd")),
            "--send" => opts.send.push(value("--send")),
            "--stop-after" => {
                opts.stop_after = Some(value("--stop-after").parse().unwrap_or_else(|_| {
                    eprintln!("kunai: --stop-after takes whole seconds");
                    std::process::exit(2)
                }))
            }
            "-h" | "--help" => {
                println!("{USAGE}");
                std::process::exit(0)
            }
            other => {
                eprintln!("kunai: unknown argument {other}\n\n{USAGE}");
                std::process::exit(2)
            }
        }
    }
    opts
}

fn load_fonts(cx: &App) -> anyhow::Result<()> {
    let fonts: Vec<Cow<'static, [u8]>> = theme::FONT_FILES.iter().map(|b| Cow::Borrowed(*b)).collect();
    cx.text_system().add_fonts(fonts)
}

/// Where the Mac's window buttons sit: centred on the sidebar header row.
pub const TRAFFIC_X: f32 = 18.;
/// The buttons are 14pt tall, so 20 puts their centre at 27: the same line
/// as the top bar's title and the open sidebar's header.
pub const TRAFFIC_Y: f32 = 20.;

pub fn run() {
    let opts = parse_args();
    let _ = SERVER.set(opts.server.clone());
    crate::perf::start();
    let opts_fixture = opts.fixture;
    let server_is_default = opts.server == DEFAULT_SERVER;
    let app = gpui_platform::application().with_assets(Assets);
    // Clicking the Dock icon while kunai runs with no window on screen brings
    // the window back (see `keep_on_close`).
    app.on_reopen(|cx| show_main_window(cx));
    app.run(move |cx: &mut App| {
        if let Err(e) = load_fonts(cx) {
            eprintln!("kunai: could not load the bundled fonts: {e:#}");
        }
        crate::ui::motion::init(cx);
        crate::ui::appearance::init(cx);
        // Cmd on macOS, Ctrl elsewhere. (KeyBinding::new cannot resolve
        // "secondary" without an OS, so it is spelled out.)
        let keys: [&'static str; 4] = if cfg!(target_os = "macos") {
            ["cmd-\\", "cmd-n", "cmd-k", "cmd-q"]
        } else {
            ["ctrl-\\", "ctrl-n", "ctrl-k", "ctrl-q"]
        };
        cx.bind_keys([
            KeyBinding::new(keys[0], ToggleSidebar, None),
            KeyBinding::new(keys[1], NewSession, None),
            KeyBinding::new(keys[2], Search, None),
            KeyBinding::new(keys[3], Quit, None),
            // The quick panel from inside the app; from anywhere else, the
            // global shortcut (src/hotkey.rs) does the same.
            KeyBinding::new(if cfg!(target_os = "macos") { "cmd-shift-space" } else { "ctrl-shift-space" }, ToggleQuick, None),
            // Settings, docked on the right; the same keys close it.
            KeyBinding::new(if cfg!(target_os = "macos") { "cmd-," } else { "ctrl-," }, ToggleSettings, None),
            // Escape closes whatever menu or dialog is open; a text field that
            // is focused answers it first.
            KeyBinding::new("escape", Dismiss, Some("Shell")),
        ]);
        cx.on_action(|_: &Quit, cx: &mut App| cx.quit());
        let visible = cx.primary_display().map(|d| d.visible_bounds().size).map(|s| (f32::from(s.width), f32::from(s.height)));
        let (w, h) = window_size_override().unwrap_or_else(|| default_window_size(visible));
        let bounds = Bounds::centered(None, size(px(w), px(h)), cx);
        let deck = welcome_at_start(&opts);
        let window = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(MIN_WINDOW.0), px(MIN_WINDOW.1))),
                // The app draws its own top edge: on a Mac the system bar is
                // see-through and its three buttons sit in the sidebar header.
                titlebar: Some(TitlebarOptions {
                    title: Some("kunai".into()),
                    appears_transparent: true,
                    traffic_light_position: Some(point(px(TRAFFIC_X), px(TRAFFIC_Y))),
                }),
                ..Default::default()
            },
            |window, cx| {
                let shell = cx.new(|cx| Shell::new(opts, window, cx));
                cx.new(|cx| Main::new(shell, deck, window, cx))
            },
        )
        .expect("open the main window");
        // The quick panel's shortcut from anywhere on the computer. If the
        // system will not give it to us (another app holds it), the app still
        // opens; the panel is still on the in-app keys, and Settings says why.
        let shortcut = crate::config::load().quick_shortcut;
        if let Some(ks) = crate::hotkey::as_keystroke(&shortcut) {
            // Answered by our own windows too, the panel included (see as_keystroke).
            // Bound once at startup, so leaking the one string is the honest
            // way to give the binding the lifetime it asks for.
            let ks: &'static str = Box::leak(ks.into_boxed_str());
            cx.bind_keys([KeyBinding::new(ks, ToggleQuick, None)]);
        }
        keep_on_close(window, cx);
        // Match system: follow the computer when it turns dark at dusk.
        let _ = window.update(cx, |_, window, cx| {
            cx.observe_window_appearance(window, |_, window, cx| crate::ui::appearance::system_changed(window.appearance(), cx)).detach();
        });
        MAIN_WINDOW.with(|m| m.set(Some(window.into())));
        let main = window;
        let installed = crate::hotkey::install(
            &shortcut,
            move |cx| {
                let _ = main.update(cx, |root, _, cx| root.shell.update(cx, |shell, cx| shell.toggle_quick(cx)));
            },
            cx,
        );
        if let Err(e) = installed {
            eprintln!("kunai: the quick panel shortcut {shortcut} is not available: {e}");
            crate::hotkey::set_error(Some(e));
        }
        // "Point at it": held, not pressed, so the shell hears both halves.
        // Escape while pointing is a shortcut of its own, registered only
        // while the overlay is up.
        crate::ui::capture::bind_keys(cx);
        crate::hotkey::on(crate::hotkey::Slot::Capture, move |pressed, cx| {
            let _ = main.update(cx, |root, window, cx| {
                root.shell.update(cx, |shell, cx| {
                    if pressed {
                        shell.capture_press(window, cx)
                    } else {
                        shell.capture_release(cx)
                    }
                })
            });
        });
        crate::hotkey::on(crate::hotkey::Slot::CaptureCancel, move |pressed, cx| {
            if pressed {
                let _ = main.update(cx, |root, _, cx| root.shell.update(cx, |shell, cx| shell.capture_cancel(cx)));
            }
        });
        // Hold to talk, when it is a modifier alone: watched for like the
        // shortcuts above, and handed to the box that has the keyboard.
        crate::hotkey::on(crate::hotkey::Slot::Voice, move |pressed, cx| {
            let _ = main.update(cx, |root, window, cx| root.shell.update(cx, |shell, cx| shell.voice_hold(pressed, window, cx)));
        });
        if let Err(e) = crate::hotkey::set_voice(&crate::voice::hold_key()) {
            eprintln!("kunai: the hold-to-talk key is not available: {e}");
        }
        let capture = crate::config::load().capture_shortcut;
        if let Err(e) = crate::hotkey::set_slot(crate::hotkey::Slot::Capture, &capture) {
            eprintln!("kunai: the point-at-it shortcut {capture} is not available: {e}");
            crate::hotkey::set_slot_error(crate::hotkey::Slot::Capture, Some(e));
        }
        // kunai's own server on this Mac: start it, or offer to take over an
        // earlier install. Only from the app bundle, and only against the
        // default server (an explicit --server is somebody else's choice).
        // A preview of its sheet (KUNAI_DESKTOP_SERVER_SHEET) changes nothing,
        // so it shows over the fixture too.
        let preview = std::env::var_os("KUNAI_DESKTOP_SERVER_SHEET").is_some();
        if preview || (!opts_fixture && server_is_default) {
            crate::ui::serversetup::check_on_launch(cx);
        }
        // The app's own updates (src/update/): not over the fixture, which
        // is a picture of the app rather than the app.
        if !opts_fixture || std::env::var_os("KUNAI_DESKTOP_UPDATE_PREVIEW").is_some() {
            crate::update::start(cx);
        }
        // The anonymous install count (src/telemetry.rs), in the background.
        // Not over the fixture either: CI launches that to prove the app
        // opens, and a runner is not an install.
        if !opts_fixture {
            crate::telemetry::start();
        }
        // The menu bar, last: it reads each item's shortcut from the keymap,
        // so every key above has to be bound first.
        crate::menus::install(cx);
        if let Some(script) = DRIVE.get() {
            crate::drive::drive(window.into(), script.clone(), std::time::Duration::from_secs(3), cx);
        }
        cx.activate(true);
    });
}

/// On a Mac the red button closes the window but the app keeps running, so
/// the Dock icon keeps its dot. Closing kunai's only window used to destroy
/// it, and clicking the Dock icon then had no window to bring back: the app
/// looked alive and would not open. The Mac convention is that closing the
/// main window only puts it away, so the red button (and Cmd+W) now hides the
/// app instead, and the Dock icon or the quick panel brings the same window
/// back with everything it was showing. Quitting is still Cmd+Q. Elsewhere,
/// closing the window still quits, as people expect there.
fn keep_on_close<V: 'static>(window: gpui::WindowHandle<V>, cx: &mut App) {
    if !cfg!(target_os = "macos") {
        return;
    }
    let _ = window.update(cx, |_, window, cx| {
        window.on_window_should_close(cx, |_, cx| {
            cx.hide();
            false
        });
    });
}

/// The welcome deck to show at start, if any: a first run (not over the
/// fixture, which is a picture of the app), or --onboarding. A first run is
/// marked as started at once, so quitting halfway shows it again next time.
fn welcome_at_start(opts: &Options) -> Option<onboarding::Options> {
    let forced = ONBOARDING.load(std::sync::atomic::Ordering::Relaxed);
    let first = !opts.fixture && crate::config::needs_onboarding();
    if !forced && !first {
        return None;
    }
    let mut deck = onboarding::Options::new(&opts.server);
    if first {
        deck.start_at = crate::config::load().onboarding_card;
        crate::config::set_onboarded(false);
    }
    Some(deck)
}

/// Settings > This app > Show welcome again: the deck, in front of the shell.
///
/// Deferred: the button lives in the main window, so this runs while that
/// window is handling the click, and updating a window from inside its own
/// update fails. It failed silently, so the button did nothing at all.
pub fn show_welcome(cx: &mut App) {
    cx.defer(|cx| {
        let Some(w) = MAIN_WINDOW.with(|m| m.get()).and_then(|w| w.downcast::<Main>()) else { return };
        let server = server().unwrap_or(DEFAULT_SERVER).to_string();
        if let Err(e) = w.update(cx, |root, window, cx| root.show_deck(onboarding::Options::new(&server), window, cx)) {
            eprintln!("kunai: could not show the welcome cards: {e:#}");
        }
    });
}

thread_local! {
    /// The main window, so bringing kunai back shows it rather than whichever
    /// window happens to be first (the quick panel, say).
    static MAIN_WINDOW: std::cell::Cell<Option<gpui::AnyWindowHandle>> = const { std::cell::Cell::new(None) };
}

/// Brings kunai to the front with its main window showing.
pub fn show_main_window(cx: &mut App) {
    cx.activate(true);
    if let Some(w) = MAIN_WINDOW.with(|m| m.get()) {
        let _ = w.update(cx, |_, window, _| window.activate_window());
    }
}

/// Runs `f` on the main window's shell (the menu bar's way in). Not from
/// inside that window's own update: see `show_welcome`.
pub fn with_shell(cx: &mut App, f: impl FnOnce(&mut Shell, &mut gpui::Window, &mut gpui::Context<Shell>)) {
    let Some(w) = MAIN_WINDOW.with(|m| m.get()).and_then(|w| w.downcast::<Main>()) else { return };
    if let Err(e) = w.update(cx, |root, window, cx| root.shell.update(cx, |shell, cx| f(shell, window, cx))) {
        eprintln!("kunai: the menu could not reach the main window: {e:#}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_window_fits_the_screen() {
        // A big screen: the default, untouched.
        assert_eq!(default_window_size(Some((1920., 1055.))), (1280., 820.));
        // A 1280x800 laptop, menu bar and dock taken off: 90%, with a margin.
        assert_eq!(default_window_size(Some((1280., 775.))), (1152., 698.));
        // A tiny screen: the minimum where it fits, never past the screen.
        assert_eq!(default_window_size(Some((1000., 640.))), (900., 600.));
        assert_eq!(default_window_size(Some((800., 500.))), (800., 500.));
        // No display to ask: the default.
        assert_eq!(default_window_size(None), DEFAULT_WINDOW);
        assert_eq!(default_window_size(Some((0., 0.))), DEFAULT_WINDOW);
    }
}
