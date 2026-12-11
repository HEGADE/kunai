// "Point at it", the shell's half: the held shortcut opens the overlay over
// a still of the screen and starts listening; letting go crops what is
// selected, waits a moment for the last words, and sends the picture and the
// words to a session; Escape throws it all away. The overlay itself
// (ui/capture) only knows the screen and the selection.
//
// The picture goes up through the same upload the composer uses for a
// pasted image, and the message is the same prompt-with-attachments, so a
// pointed-at picture arrives exactly as a pasted one would.

use super::{OpenSession, Shell, toast};
use crate::api::wire::{Command, CreateSession};
use crate::hotkey::{self, Slot};
use crate::ui::capture::card::CardView;
use crate::ui::capture::dest::{self, Dest};
use crate::ui::capture::listen::Listen;
use crate::ui::capture::notice::{self, Act, Note, Tone};
use crate::ui::capture::{CaptureEvent, CaptureOverlay, window as capwin};
use crate::ui::motion;
use gpui::{AnyWindowHandle, App, AppContext as _, Context, DisplayId, Subscription, Task, Window, WindowHandle};
use kunai_capture::Access;
use std::time::{Duration, Instant};

pub(super) struct CaptureHost {
    window: Option<WindowHandle<CaptureOverlay>>,
    display: Option<DisplayId>,
    /// kunai's own window, which the note's Open brings forward.
    main: AnyWindowHandle,
    listen: Listen,
    /// The card's fixed part: where it goes, the key, whether talking works.
    base: CardView,
    dest: Dest,
    /// The key came up: the overlay is gone and the send is on its way.
    finishing: bool,
    _tick: Task<()>,
    _sub: Option<Subscription>,
}

/// How long after the key comes up the last words may take, past the voice
/// session's own wait, before the picture goes without them.
const WORDS_GRACE: Duration = Duration::from_millis(600);

thread_local! {
    // Whether the system has been asked for screen access this run: asking
    // shows its prompt, and asking again on every press would nag.
    static ASKED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The capture shortcut as saved, else the default.
pub fn shortcut() -> String {
    crate::config::load().capture_shortcut
}

/// The keys that cancel: Escape, and Escape with the held keys' modifiers,
/// since those are still down when Escape is pressed.
fn cancel_keys(shortcut: &str) -> Vec<String> {
    let mut mods: Vec<&str> = shortcut.split('+').map(str::trim).collect();
    mods.pop();
    let mut keys = vec!["escape".to_string()];
    if !mods.is_empty() {
        keys.push(format!("{}+escape", mods.join("+")));
    }
    keys
}

impl Shell {
    /// Hold to talk as a modifier alone, from the key watcher: handed to
    /// whichever box has the keyboard (each checks for itself).
    pub fn voice_hold(&mut self, down: bool, window: &mut Window, cx: &mut Context<Self>) {
        // kunai is in front but no box has the keyboard (a session just
        // opened from the sidebar, a click in the conversation): the screen's
        // own box takes the hold, rather than the key silently doing nothing.
        // Never from a menu, Settings, or a field somewhere else.
        if down && window.is_window_active() && self.overlay.is_none() && !self.settings_open() {
            let boxes = [self.composer.clone(), self.home_composer.clone()];
            let any = boxes.iter().any(|c| c.read(cx).has_keyboard(window, cx));
            let idle = window.focused(cx).is_none_or(|f| f == self.focus);
            if !any && idle {
                match self.screen {
                    super::Screen::Session => self.composer.update(cx, |c, cx| c.focus(window, cx)),
                    super::Screen::Home => self.home_composer.update(cx, |c, cx| c.focus(window, cx)),
                    _ => {}
                }
            }
        }
        for c in [self.composer.clone(), self.home_composer.clone()] {
            c.update(cx, |c, cx| c.voice_hold_key(down, window, cx));
        }
    }

    /// The shortcut went down: take the still, open the overlay, listen.
    pub fn capture_press(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.capture.is_some() {
            return;
        }
        if !self.capture_allowed(cx) {
            return;
        }
        let at = capwin::locate(window, cx);
        let snap = match kunai_capture::snapshot_at(at.global) {
            Ok(s) => s,
            Err(e) => {
                let note = Note { tone: Tone::Problem, title: "Could not see the screen".into(), detail: Some(format!("{e:#}")), action: None };
                return notice::show(note, at.display, cx);
            }
        };
        let open = self.open.as_ref().map(|o| o.id.clone());
        let dest = dest::choose(open.as_deref(), &self.live, &self.target, self.home.project.as_deref());
        let key = shortcut();
        let base = CardView { to: dest.line(), key: hotkey::display(&key), has_key: crate::voice::has_key(), ..Default::default() };
        let points = snap.frame.size_points();
        let (card, local, release) = (base.clone(), at.local, key.clone());
        let opened = capwin::open(
            &at,
            points,
            move |_, cx| {
                let mut o = CaptureOverlay::new(snap, local, card, cx);
                o.set_release_key(&release);
                o
            },
            cx,
        );
        let handle = match opened {
            Ok(h) => h,
            Err(e) => return toast::error(cx, "Could not open the overlay", Some(format!("{e:#}"))),
        };
        let shell = cx.entity().downgrade();
        let sub = handle
            .update(cx, |_, _, cx| {
                let overlay = cx.entity();
                cx.subscribe(&overlay, move |_, _, ev: &CaptureEvent, cx| {
                    let ev = match ev {
                        CaptureEvent::Cancel => false,
                        CaptureEvent::Release => true,
                    };
                    let _ = shell.update(cx, |this, cx| if ev { this.capture_release(cx) } else { this.capture_cancel(cx) });
                })
            })
            .ok();
        // Escape from anywhere while the overlay is up: it may not have the
        // keyboard (a pop-up on a Mac, an override-redirect window on X11,
        // or the held keys grabbing it).
        let keys = cancel_keys(&key);
        let refs: Vec<&str> = keys.iter().map(String::as_str).collect();
        if let Err(e) = hotkey::set_keys(Slot::CaptureCancel, &refs) {
            eprintln!("kunai: capture: Escape is not available while pointing: {e}");
        }
        let mut listen = Listen::default();
        if base.has_key {
            let load = crate::voice::key::load(cx);
            cx.spawn(async move |this, cx| {
                let k = load.await;
                let _ = this.update(cx, |this, _| {
                    if let Some(h) = this.capture.as_mut() {
                        h.listen.start(k);
                    }
                });
            })
            .detach();
        } else {
            listen.start(None);
        }
        let tick = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(motion::capture::FRAME).await;
                match this.update(cx, |this, cx| this.capture_frame(cx)) {
                    Ok(true) => {}
                    _ => break,
                }
            }
        });
        self.capture = Some(CaptureHost {
            window: Some(handle),
            display: at.display,
            main: window.window_handle(),
            listen,
            base,
            dest,
            finishing: false,
            _tick: tick,
            _sub: sub,
        });
    }

    /// Whether the screen can be seen; if not, asks once and says how to fix it.
    fn capture_allowed(&mut self, cx: &mut Context<Self>) -> bool {
        let mut access = kunai_capture::access();
        if access != Access::Granted && !ASKED.with(|a| a.replace(true)) {
            access = kunai_capture::request_access();
        }
        if access == Access::Granted {
            return true;
        }
        let mac = cfg!(target_os = "macos");
        notice::show(
            Note {
                tone: Tone::Problem,
                title: if mac { "Screen Recording is off for kunai" } else { "kunai cannot see the screen" }.into(),
                detail: Some(if mac { "Allow it, then reopen kunai." } else { "This system would not share the screen." }.into()),
                action: mac.then(|| ("Open Settings".to_string(), Act::Pane(crate::privacy::Pane::ScreenRecording))),
            },
            None,
            cx,
        );
        false
    }

    /// One beat while pointing: words and level onto the card. False once
    /// the overlay is gone.
    fn capture_frame(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(h) = self.capture.as_mut() else { return false };
        if h.finishing {
            return false;
        }
        h.listen.pump();
        let view = h.listen.view(&h.base);
        let Some(w) = h.window else { return false };
        w.update(cx, |o, _, cx| o.set_card(view, cx)).is_ok()
    }

    /// The key came up: crop, close the overlay, then send once the last
    /// words are in.
    pub fn capture_release(&mut self, cx: &mut Context<Self>) {
        let Some(h) = self.capture.as_mut() else { return };
        if h.finishing {
            return;
        }
        h.finishing = true;
        h.listen.release();
        let Some(w) = h.window.take() else { return };
        let picked = w.update(cx, |o, _, _| (o.selection().rect, o.take_frame())).ok();
        let _ = hotkey::set_keys(Slot::CaptureCancel, &[]);
        cx.defer(move |cx| {
            let _ = w.update(cx, |_, window, _| window.remove_window());
        });
        let Some((rect, frame)) = picked else {
            self.capture = None;
            return;
        };
        let crop = cx.background_spawn(async move { kunai_capture::crop_png(&frame, rect) });
        cx.spawn(async move |this, cx| {
            let png = crop.await;
            // The last words come a moment after the key: wait for them, but
            // never for long, since the picture is the point.
            let until = Instant::now() + crate::voice::session::FINISH_WAIT + WORDS_GRACE;
            loop {
                let done = this
                    .update(cx, |this, _| {
                        let Some(h) = this.capture.as_mut() else { return true };
                        h.listen.pump();
                        h.listen.done()
                    })
                    .unwrap_or(true);
                if done || Instant::now() >= until {
                    break;
                }
                cx.background_executor().timer(motion::capture::FRAME).await;
            }
            let _ = this.update(cx, |this, cx| {
                let Some(mut h) = this.capture.take() else { return };
                let words = h.listen.words();
                h.listen.discard();
                match png {
                    Ok(png) => this.capture_send(h.dest.clone(), png, words, h.display, h.main, cx),
                    Err(e) => notice::show(
                        Note { tone: Tone::Problem, title: "Nothing was selected to send".into(), detail: Some(format!("{e:#}")), action: None },
                        h.display,
                        cx,
                    ),
                }
            });
        })
        .detach();
    }

    /// Escape: the overlay goes, the mic closes, nothing is sent.
    pub fn capture_cancel(&mut self, cx: &mut Context<Self>) {
        let Some(mut h) = self.capture.take() else { return };
        h.listen.discard();
        let _ = hotkey::set_keys(Slot::CaptureCancel, &[]);
        if let Some(w) = h.window.take() {
            cx.defer(move |cx| {
                let _ = w.update(cx, |_, window, _| window.remove_window());
            });
        }
    }

    /// Uploads the picture to the destination's machine and sends it with
    /// the words, then says where it went.
    fn capture_send(&mut self, dest: Dest, png: Vec<u8>, words: String, display: Option<DisplayId>, main: AnyWindowHandle, cx: &mut Context<Self>) {
        let machine = match &dest {
            Dest::Session { machine, .. } | Dest::New { machine, .. } => machine.clone(),
            Dest::Nowhere => {
                let note = Note {
                    tone: Tone::Problem,
                    title: "Nothing to send the picture to".into(),
                    detail: Some("Open kunai and choose a folder for new sessions.".into()),
                    action: None,
                };
                return notice::show(note, display, cx);
            }
        };
        let Some(client) = self.client_of(&machine) else {
            let note = Note { tone: Tone::Problem, title: "Not connected to a kunai server".into(), detail: None, action: None };
            return notice::show(note, display, cx);
        };
        let name = format!("screen-{}.png", super::now_ms());
        cx.spawn(async move |this, cx| {
            let up = cx.background_spawn(async move { client.upload(&name, "image/png", &png) }).await;
            let _ = this.update(cx, |this, cx| {
                let att = match up {
                    Ok(a) => a,
                    Err(e) => {
                        let note = Note { tone: Tone::Problem, title: "Could not send the picture".into(), detail: Some(e), action: None };
                        return notice::show(note, display, cx);
                    }
                };
                let cmd = Command::prompt_with(words.trim(), vec![att]);
                let (to, session) = match dest {
                    Dest::Session { id, title, .. } => {
                        this.send_quietly(&id, cmd, cx);
                        (title, Some(id))
                    }
                    Dest::New { machine, folder } => {
                        let body = CreateSession {
                            cwd: folder.clone(),
                            model: this.home.model.clone(),
                            effort: this.home.effort.clone(),
                            mode: this.home.mode.clone(),
                            cli: this.home.cli.clone(),
                            provider_model: this.home.provider_model.clone(),
                            ..Default::default()
                        };
                        this.create(machine, body, Some(cmd), None, cx);
                        let name = crate::api::chat::project_name(&folder).unwrap_or(folder);
                        // The new session opens in kunai by itself once it
                        // exists, so Open only has to bring kunai forward.
                        (format!("a new session in {name}"), None)
                    }
                    Dest::Nowhere => return,
                };
                // Open: kunai comes forward, on the session it went to.
                let shell = cx.entity().downgrade();
                let open = move |cx: &mut App| {
                    cx.activate(true);
                    let _ = main.update(cx, |_, window, _| window.activate_window());
                    if let Some(id) = &session {
                        let _ = shell.update(cx, |this, cx| this.open_any(id, cx));
                    }
                };
                notice::show(notice::sent(&to, Some(std::rc::Rc::new(open))), display, cx);
            });
        })
        .detach();
    }

    /// Sends to a session through its own connection: a tab's if it has
    /// one, else one opened for this message alone and closed once it has
    /// had time to go.
    fn send_quietly(&mut self, id: &str, cmd: Command, cx: &mut Context<Self>) {
        if let Some(o) = self.tab_session(id) {
            o.socket.send(cmd);
            return;
        }
        let Some(o) = self.connect_session(id, cx) else { return };
        o.socket.send(cmd);
        let id = id.to_string();
        self.parked.push(o);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(QUIET_FOR).await;
            let _ = this.update(cx, |this, _| {
                if !this.tabs.contains(&id) && this.open.as_ref().is_none_or(|o| o.id != id) {
                    this.parked.retain(|o: &OpenSession| o.id != id);
                }
            });
        })
        .detach();
    }
}

/// How long a connection opened only to deliver one message stays open: it
/// queues the message until it connects, so this is time to connect and send.
const QUIET_FOR: Duration = Duration::from_secs(20);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_cancels_with_or_without_the_held_keys() {
        assert_eq!(cancel_keys("alt+shift+space"), ["escape", "alt+shift+escape"]);
        assert_eq!(cancel_keys("f13"), ["escape"]);
        for k in cancel_keys("ctrl+alt+space") {
            assert!(k.parse::<global_hotkey::hotkey::HotKey>().is_ok(), "{k}");
        }
    }
}
