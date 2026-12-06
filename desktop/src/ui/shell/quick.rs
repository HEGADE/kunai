// The quick panel's host: the shell opens it in a floating window of its
// own, feeds it from the sessions it already knows, and carries out what the
// person does in it through the same session connections the main window uses.
//
// A session opened in the panel needs its live connection (for the reply, the
// live line and the ask). If it is already a tab, that tab's connection is
// used; otherwise one is opened quietly, without becoming a tab, and closed
// again when the panel closes, so glancing at sessions leaves nothing behind.

use super::{Shell, now_ms};
use crate::api::sidebar::state_of;
use crate::api::wire::{Command, Meta};
use crate::model::{Block, SessionState};
use crate::ui::quick::{QuickAction, QuickAsk, QuickEvent, QuickFocus, QuickPanel, QuickRecent, QuickSession, place};
use gpui::{
    AppContext as _, Context, Entity, Subscription, WindowBackgroundAppearance, WindowBounds, WindowDecorations,
    WindowHandle, WindowKind, WindowOptions,
};

pub(super) struct QuickHost {
    window: WindowHandle<QuickPanel>,
    panel: Entity<QuickPanel>,
    /// The session opened in the panel.
    focus: Option<String>,
    /// Connections opened for the panel alone (not tabs), closed with it.
    attached: Vec<String>,
    _subs: Vec<Subscription>,
}

/// How long the panel may be without focus before that counts as the person
/// having gone elsewhere: longer than a focus blip, shorter than anyone notices.
const FOCUS_GRACE: std::time::Duration = std::time::Duration::from_millis(200);
/// The longest a drag may keep the panel open without the keyboard.
const MOVE_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

/// Plain text of a reply, for a panel that shows words rather than cards.
fn reply_text(blocks: &[Block]) -> String {
    let mut out = String::new();
    for b in blocks {
        if let Block::Text(s) = b {
            if !out.is_empty() {
                out.push_str("\n\n");
            }
            out.push_str(s.trim());
        }
    }
    // Keep the BEGINNING: the panel reads a reply from its start and fades
    // it out where the room ends, so only what could ever be shown is kept.
    // It used to keep the end, which opened the reply mid-word ("...ttings
    // tab."). Cut at a word, never through one.
    const KEEP: usize = 1800;
    if let Some((cut, _)) = out.char_indices().nth(KEEP) {
        let head = &out[..cut];
        let end = head.rfind(char::is_whitespace).unwrap_or(cut);
        out = format!("{}\u{2026}", head[..end].trim_end());
    }
    out
}

/// When a session's running turn started: what its open connection heard
/// (the hello carries the real start, so attaching mid-turn knows it), else
/// the session list's. The same order the sidebar reads them in.
fn turn_start(conn: Option<&super::OpenSession>, m: &Meta) -> Option<i64> {
    conn.and_then(|o| o.chat.turn_started_ms).or((m.turn_started_at > 0).then_some(m.turn_started_at))
}

/// A title as one line. A title taken from a first prompt can carry line
/// breaks, and a row drawn with them grew taller than its slot and ran into
/// the rows below it.
fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn first_line(s: &str) -> String {
    s.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default().to_string()
}

impl Shell {
    /// The shortcut: open the panel, or close it if it is open.
    pub fn toggle_quick(&mut self, cx: &mut Context<Self>) {
        if std::env::var_os("KUNAI_DESKTOP_DEBUG").is_some() {
            eprintln!("kunai: toggle quick (open: {})", self.quick.is_some());
        }
        if self.quick.is_some() {
            return self.close_quick("the shortcut again", cx);
        }
        // Where it was last dragged to, else the upper third of the screen.
        let (bounds, display_id) = place::opening(cx);
        let shell = cx.entity().downgrade();
        let opened = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                display_id,
                // No title bar at all: on a Mac even a see-through one brings the
                // red, yellow and green buttons with it, which a launcher has no use for.
                titlebar: None,
                // A floating window on every system. On a Mac it used to be a
                // pop-up, a non-activating panel, so it could float over a
                // full-screen app without taking the app forward; but such a
                // panel did not reliably get the keyboard or the drag, and on
                // the owner's Mac Escape did nothing and it could not be moved.
                // A floating panel that activates the app is an ordinary key
                // window, the same as the main one, whose Escape and dragging
                // work. The cost: over a full-screen app it opens on the
                // app's own space rather than on top. On X11 a pop-up is an
                // override-redirect window no window manager moves or gives
                // the keyboard to, so this was already the choice there.
                kind: WindowKind::Floating,
                window_decorations: (!cfg!(target_os = "macos")).then_some(WindowDecorations::Client),
                focus: true,
                show: true,
                // The panel moves itself by its header and empty space
                // (start_window_move). On a Mac a window that is not movable
                // refuses even that, so this must stay on; a borderless
                // window has no title bar for the system to drag it by, so
                // it moves nowhere else.
                is_movable: true,
                is_resizable: false,
                // On a Mac the window is the panel exactly and the system
                // blurs what is behind it (frameless.rs cuts the blur to the
                // panel's corners). Elsewhere it is see-through around the
                // panel, which draws itself near-opaque.
                window_background: if cfg!(target_os = "macos") {
                    WindowBackgroundAppearance::Blurred
                } else {
                    WindowBackgroundAppearance::Transparent
                },
                ..Default::default()
            },
            |window, cx| {
                let s = shell.clone();
                let glass = crate::ui::quick::frameless::strip(window);
                cx.new(|cx| {
                    // Clicking anywhere else puts it away, as a launcher does.
                    // Only once it has actually held focus: a shortcut's own
                    // key release moves focus about on some systems, and
                    // reading that as "clicked elsewhere" closed the panel
                    // the instant it opened.
                    // Nor while the panel is being dragged: a window manager
                    // may take the keyboard for the length of a move, and
                    // that is not the person going elsewhere.
                    // And only if focus stays away: the shortcut that opened
                    // it holds the keyboard until its keys come up, which on
                    // X11 takes focus from the new panel and hands it straight
                    // back, and that blip closed the panel as it appeared.
                    let mut held = false;
                    cx.observe_window_activation(window, move |panel: &mut QuickPanel, window, cx| {
                        if window.is_window_active() {
                            held = true;
                            panel.settle();
                            return;
                        }
                        if !held {
                            return;
                        }
                        let s = s.clone();
                        let handle = window.window_handle();
                        cx.spawn(async move |this, cx| {
                            // Waits out a move: focus that left for the
                            // length of a drag is judged once the drag is
                            // over. A drag the panel never hears the end of
                            // (the pointer left it with the button already
                            // up) is given up on after MOVE_WAIT.
                            let mut waited = std::time::Duration::ZERO;
                            loop {
                                cx.background_executor().timer(FOCUS_GRACE).await;
                                waited += FOCUS_GRACE;
                                let back = cx.update_window(handle, |_, window, _| window.is_window_active()).unwrap_or(true);
                                if back {
                                    return;
                                }
                                let moving = this.read_with(cx, |p, _| p.is_moving()).unwrap_or(false);
                                if !moving || waited >= MOVE_WAIT {
                                    break;
                                }
                            }
                            let _ = s.update(cx, |this, cx| this.close_quick("focus went to another window", cx));
                        })
                        .detach();
                    })
                    .detach();
                    let mut panel = QuickPanel::new(window, cx);
                    panel.set_glass(glass);
                    panel.set_owns_window(true);
                    let shortcut = crate::config::load().quick_shortcut;
                    panel.set_shortcut((!shortcut.trim().is_empty()).then(|| crate::hotkey::display(&shortcut)));
                    panel
                })
            },
        );
        let window = match opened {
            Ok(w) => w,
            Err(e) => {
                return super::toast::error(cx, "Could not open the quick panel", Some(format!("{e:#}")));
            }
        };
        // The shortcut usually fires while another app is in front. The
        // panel is an ordinary window now, so kunai comes forward with it and
        // the panel is the key window: the keyboard (Escape included) and a
        // drag reach it as they reach the main window.
        cx.activate(true);
        let _ = window.update(cx, |_, window, _| window.activate_window());
        let Ok(panel) = window.update(cx, |_, _, cx| cx.entity()) else { return };
        // The system's shadow is worked out from what the window has drawn,
        // and at the moment it was shown nothing was: ask again once the
        // panel has painted, so the shadow takes the rounded card's shape.
        cx.spawn(async move |_, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(150)).await;
            let _ = window.update(cx, |_, window, _| crate::ui::quick::frameless::reshadow(window));
        })
        .detach();
        let sub = cx.subscribe(&panel, |this, _, ev: &QuickEvent, cx| this.on_quick(ev, cx));
        self.quick = Some(QuickHost { window, panel, focus: None, attached: Vec::new(), _subs: vec![sub] });
        self.push_quick(cx);
    }

    /// Closes the panel. `why` goes to the debug log, because a panel that
    /// vanishes on its own is otherwise impossible to tell from one that was
    /// closed on purpose.
    pub(super) fn close_quick(&mut self, why: &str, cx: &mut Context<Self>) {
        let Some(host) = self.quick.take() else { return };
        if std::env::var_os("KUNAI_DESKTOP_DEBUG").is_some() {
            eprintln!("kunai: quick panel closed: {why}");
        }
        // Connections opened only for the panel go with it.
        for id in host.attached {
            if !self.tabs.contains(&id) {
                self.parked.retain(|o| o.id != id);
            }
        }
        // The window goes once the current update is over. Closing is often
        // asked from inside the panel's own window (its focus moving
        // elsewhere), where that window cannot be updated a second time: the
        // removal used to fail there in silence, leaving the panel on screen
        // with nobody listening to it, so Escape, Enter and every button in
        // it did nothing and a session opened in it never finished opening.
        let window = host.window;
        cx.defer(move |cx| {
            let _ = window.update(cx, |panel, window, cx| {
                // Where it was dragged to is where it opens next time. A
                // panel nobody moved remembers nothing, so it keeps finding
                // the middle of whatever screen it opens on.
                if panel.was_moved() {
                    place::remember(window.bounds().origin, window.display(cx).map(|d| d.id()));
                }
                window.remove_window()
            });
        });
    }

    fn on_quick(&mut self, ev: &QuickEvent, cx: &mut Context<Self>) {
        match ev {
            QuickEvent::Focus(id) => {
                if self.tab_session(id).is_none() && self.attach_quiet(id, cx)
                    && let Some(h) = self.quick.as_mut()
                {
                    h.attached.push(id.clone());
                }
                if let Some(h) = self.quick.as_mut() {
                    h.focus = Some(id.clone());
                }
                self.push_quick(cx);
            }
            QuickEvent::Unfocus => {
                if let Some(h) = self.quick.as_mut() {
                    h.focus = None;
                }
            }
            QuickEvent::Send { id, text } => self.send_to(id, Command::prompt(text.clone())),
            QuickEvent::Answer { id, request, allow } => {
                self.send_to(id, Command::permission(request.clone(), *allow, false));
                if let Some(o) = self.tab_session_mut(id) {
                    o.chat.resolve_pending(request);
                }
                self.push_quick(cx);
            }
            QuickEvent::Stop(id) => self.send_to(id, Command::interrupt()),
            QuickEvent::OpenInApp(id) => {
                let id = id.clone();
                self.close_quick("opened in kunai", cx);
                self.open_any(&id, cx);
                cx.activate(true);
            }
            QuickEvent::Resume(id) => {
                let id = id.clone();
                self.close_quick("resumed in kunai", cx);
                self.resume(&id, cx);
                cx.activate(true);
            }
            QuickEvent::Action(a) => {
                self.close_quick("an action in kunai", cx);
                match a {
                    QuickAction::NewSession => self.go_home(cx),
                    QuickAction::OpenApp => {}
                    QuickAction::Reviews => self.show_screen(super::Screen::Reviews, cx),
                    QuickAction::Usage => self.show_screen(super::Screen::Usage, cx),
                    QuickAction::Settings => {
                        self.open_settings(cx);
                    }
                }
                cx.activate(true);
            }
            QuickEvent::Dismiss(why) => self.close_quick(why, cx),
        }
        cx.notify();
    }

    /// Sends to a session through its own connection, open, parked or quiet.
    fn send_to(&mut self, id: &str, cmd: Command) {
        if let Some(o) = self.tab_session(id) {
            o.socket.send(cmd);
        }
    }

    fn tab_session_mut(&mut self, id: &str) -> Option<&mut super::OpenSession> {
        self.open.as_mut().filter(|o| o.id == id).or_else(|| self.parked.iter_mut().find(|o| o.id == id))
    }

    /// Opens a session's connection without making it a tab or showing it.
    fn attach_quiet(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        match self.connect_session(id, cx) {
            Some(o) => {
                self.parked.push(o);
                true
            }
            None => false,
        }
    }

    /// Gives the panel the latest of everything it shows. Called whenever the
    /// session list or a session's connection changes while it is open.
    pub(super) fn push_quick(&mut self, cx: &mut Context<Self>) {
        let Some(host) = self.quick.as_ref() else { return };
        let panel = host.panel.clone();
        let focus_id = host.focus.clone();
        let now = now_ms();
        let versions = self.stats.model_versions.clone();
        let sessions: Vec<QuickSession> = self
            .live
            .iter()
            .map(|m| {
                let conn = self.tab_session(&m.id).filter(|o| o.chat.heard);
                let state = conn.map(|o| state_of(&o.chat.state)).unwrap_or_else(|| state_of(&m.state));
                // The start, not a clock string: the panel shows it ticking.
                let started_ms = (state == SessionState::Running).then(|| turn_start(conn, m)).flatten();
                // What it is doing, when its connection can say.
                let activity = conn.filter(|o| o.chat.ready).and_then(|o| {
                    let c = o.chat.conversation(now, &versions);
                    if let Some(p) = c.pending.first() {
                        return Some(match &p.detail {
                            Some(d) => format!("{}: {}", p.title, first_line(d)),
                            None => p.title.clone(),
                        });
                    }
                    if let Some(l) = c.live.as_ref() {
                        return Some(l.label.clone());
                    }
                    c.turns.last().map(|t| first_line(&reply_text(&t.blocks))).filter(|s| !s.is_empty())
                });
                let title = if m.title.trim().is_empty() {
                    crate::api::chat::project_name(&m.cwd).unwrap_or_else(|| "Session".into())
                } else {
                    one_line(&crate::api::chat::display_title(&m.title))
                };
                QuickSession {
                    id: m.id.clone(),
                    title,
                    project: crate::api::chat::project_name(if m.repo.is_empty() { &m.cwd } else { &m.repo }),
                    state,
                    activity,
                    started_ms,
                    // When it last finished a turn, else when its transcript was last written.
                    last_ms: (m.turn_ended_at > 0).then_some(m.turn_ended_at).or_else(|| {
                        self.history.iter().find(|h| h.id == m.id).and_then(|h| crate::api::sidebar::parse_time_ms(&h.mtime))
                    }),
                }
            })
            .collect();
        let focus = focus_id.as_deref().and_then(|id| {
            let o = self.tab_session(id).filter(|o| o.chat.ready)?;
            let c = o.chat.conversation(now, &versions);
            let last = c.turns.last();
            let state = state_of(&o.chat.state);
            let meta = self.live.iter().find(|m| m.id == id);
            let started_ms = (state == SessionState::Running)
                .then(|| o.chat.turn_started_ms.or(meta.and_then(|m| (m.turn_started_at > 0).then_some(m.turn_started_at))))
                .flatten();
            Some(QuickFocus {
                id: id.to_string(),
                title: if c.title.trim().is_empty() { c.project.clone().unwrap_or_default() } else { one_line(&c.title) },
                project: c.project.clone(),
                state: Some(state),
                started_ms,
                asked: last.and_then(|t| t.user.as_ref()).map(|u| u.text.clone()).filter(|s| !s.trim().is_empty()),
                reply: last.map(|t| reply_text(&t.blocks)).unwrap_or_default(),
                live: c.live.as_ref().map(|l| l.label.clone()),
                ask: c.pending.first().map(|p| QuickAsk {
                    id: p.id.to_string(),
                    tool: p.tool.clone(),
                    title: p.title.clone(),
                    detail: p.detail.clone(),
                }),
                more_asks: c.pending.len().saturating_sub(1),
            })
        });
        // A few past sessions to pick up again, newest first.
        let mut past: Vec<&crate::api::wire::HistoryEntry> =
            self.history.iter().filter(|h| !self.live.iter().any(|m| m.id == h.id)).collect();
        past.sort_by(|a, b| b.mtime.cmp(&a.mtime));
        let recent: Vec<QuickRecent> = past
            .into_iter()
            .take(4)
            .map(|h| QuickRecent {
                id: h.id.clone(),
                title: if h.title.trim().is_empty() {
                    crate::api::chat::project_name(&h.cwd).unwrap_or_else(|| "Session".into())
                } else {
                    one_line(&crate::api::chat::display_title(&h.title))
                },
                project: crate::api::chat::project_name(if h.repo.is_empty() { &h.cwd } else { &h.repo }),
                at_ms: crate::api::sidebar::parse_time_ms(&h.mtime),
                // A past session has no connection to ask, and the list it
                // comes from carries no words of it.
                said: None,
            })
            .collect();
        panel.update(cx, |p, cx| {
            p.set_sessions(sessions, cx);
            p.set_recent(recent, cx);
            if focus_id.is_some() {
                p.set_focus(focus, cx);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_is_kept_from_its_beginning_and_cut_at_a_word() {
        let long = "word ".repeat(1000);
        let text = reply_text(&[Block::Text(long)]);
        assert!(text.starts_with("word word"), "{}", &text[..20]);
        assert!(text.ends_with("word\u{2026}"), "{}", &text[text.len() - 20..]);
        assert!(text.chars().count() <= 1801);
        let short = reply_text(&[Block::Text("All merged.".into()), Block::Text("CI is building.".into())]);
        assert_eq!(short, "All merged.\n\nCI is building.");
    }
}
