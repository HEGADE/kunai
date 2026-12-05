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
use crate::api::wire::Command;
use crate::model::{Block, SessionState};
use crate::ui::quick::{QuickAsk, QuickEvent, QuickFocus, QuickPanel, QuickSession, WINDOW_H, WINDOW_W};
use gpui::{
    AppContext as _, Bounds, Context, Entity, Subscription, WindowBackgroundAppearance, WindowBounds,
    WindowHandle, WindowKind, WindowOptions, point, px, size,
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
    // Keep the end, which is what was said last; a whole essay is the app's job.
    const KEEP: usize = 900;
    if out.chars().count() > KEEP {
        let tail: String = out.chars().rev().take(KEEP).collect::<Vec<_>>().into_iter().rev().collect();
        out = format!("\u{2026}{}", tail.trim_start());
    }
    out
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
            return self.close_quick(cx);
        }
        let bounds = {
            let b = Bounds::centered(None, size(px(WINDOW_W), px(WINDOW_H)), cx);
            // Hang it from the upper third rather than the middle, where the
            // eye already is when somebody reaches for a shortcut.
            Bounds::new(point(b.origin.x, (b.origin.y - px(120.)).max(px(40.))), b.size)
        };
        let shell = cx.entity().downgrade();
        let opened = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                // No title bar at all: on a Mac even a see-through one brings the
                // red, yellow and green buttons with it, which a launcher has no use for.
                titlebar: None,
                kind: WindowKind::PopUp,
                focus: true,
                show: true,
                is_movable: false,
                is_resizable: false,
                window_background: WindowBackgroundAppearance::Transparent,
                ..Default::default()
            },
            |window, cx| {
                let s = shell.clone();
                crate::ui::quick::frameless::strip(window);
                cx.new(|cx| {
                    // Clicking anywhere else puts it away, as a launcher does.
                    // Only once it has actually held focus: a shortcut's own
                    // key release moves focus about on some systems, and
                    // reading that as "clicked elsewhere" closed the panel
                    // the instant it opened.
                    let mut held = false;
                    cx.observe_window_activation(window, move |_, window, cx| {
                        if window.is_window_active() {
                            held = true;
                        } else if held {
                            let _ = s.update(cx, |this, cx| this.close_quick(cx));
                        }
                    })
                    .detach();
                    QuickPanel::new(window, cx)
                })
            },
        );
        let window = match opened {
            Ok(w) => w,
            Err(e) => {
                return super::toast::error(cx, "Could not open the quick panel", Some(format!("{e:#}")));
            }
        };
        let Ok(panel) = window.update(cx, |_, _, cx| cx.entity()) else { return };
        let sub = cx.subscribe(&panel, |this, _, ev: &QuickEvent, cx| this.on_quick(ev, cx));
        self.quick = Some(QuickHost { window, panel, focus: None, attached: Vec::new(), _subs: vec![sub] });
        self.push_quick(cx);
    }

    pub(super) fn close_quick(&mut self, cx: &mut Context<Self>) {
        let Some(host) = self.quick.take() else { return };
        if std::env::var_os("KUNAI_DESKTOP_DEBUG").is_some() {
            eprintln!("kunai: close quick");
        }
        // Connections opened only for the panel go with it.
        for id in host.attached {
            if !self.tabs.contains(&id) {
                self.parked.retain(|o| o.id != id);
            }
        }
        let _ = host.window.update(cx, |_, window, _| window.remove_window());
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
                self.close_quick(cx);
                self.open_any(&id, cx);
                cx.activate(true);
            }
            QuickEvent::Dismiss => self.close_quick(cx),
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
                let started = conn.and_then(|o| o.chat.turn_started_ms).or((m.turn_started_at > 0).then_some(m.turn_started_at));
                let clock = (state == SessionState::Running)
                    .then_some(started)
                    .flatten()
                    .map(|t| crate::api::chat::clock((now - t).max(0)));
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
                    crate::api::chat::display_title(&m.title)
                };
                QuickSession {
                    id: m.id.clone(),
                    title,
                    project: crate::api::chat::project_name(if m.repo.is_empty() { &m.cwd } else { &m.repo }),
                    state,
                    activity,
                    clock,
                }
            })
            .collect();
        let focus = focus_id.as_deref().and_then(|id| {
            let o = self.tab_session(id).filter(|o| o.chat.ready)?;
            let c = o.chat.conversation(now, &versions);
            let last = c.turns.last();
            let state = state_of(&o.chat.state);
            let clock = (state == SessionState::Running)
                .then_some(o.chat.turn_started_ms)
                .flatten()
                .map(|t| crate::api::chat::clock((now - t).max(0)));
            Some(QuickFocus {
                id: id.to_string(),
                title: if c.title.trim().is_empty() { c.project.clone().unwrap_or_default() } else { c.title.clone() },
                project: c.project.clone(),
                state: Some(state),
                clock,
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
        panel.update(cx, |p, cx| {
            p.set_sessions(sessions, cx);
            if focus_id.is_some() {
                p.set_focus(focus, cx);
            }
        });
    }
}
