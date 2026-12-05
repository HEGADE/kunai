// The quick panel: a shortcut away from anything, including a full-screen
// video, it shows what every session is doing and lets you answer one without
// switching to the app.
//
// Two modes in one floating panel. The LIST is every session ordered by how
// much it wants you (needs you, working, idle), each saying what it is doing
// now. Enter opens one into the DETAIL: its last reply, the live line, an ask
// to allow or deny, and a field to reply in. Escape steps back, then closes.
//
// The panel decides nothing about sessions: the app hands it a snapshot
// (QuickSession, QuickFocus) and it reports what the person did (QuickEvent).
// That keeps it drawable from fixtures alone (examples/quick.rs).

use crate::assets::icon;
use crate::model::SessionState;
use crate::theme::{self, Theme};
use crate::ui::motion;
use crate::ui::shell::input::{InputEvent, TextInput};
use gpui::{
    AnimationExt as _, MouseButton, AnyElement, App, BoxShadow, Context, ElementId, Entity, EventEmitter, FocusHandle, Focusable,
    FontWeight, IntoElement, KeyBinding, Render, Rgba, SharedString, Subscription, Window, actions, div, hsla, point,
    prelude::*, px, rgb, svg,
};
use std::time::Instant;
mod clock;
mod detail;
mod frame;
pub mod frameless;
mod list;
mod marks;
pub mod place;
use frame::{Drag, control};
use marks::*;

actions!(kunai_quick, [OpenInApp, Allow, Deny, StopTurn, Back]);

const CONTEXT: &str = "KunaiQuick";

/// The panel's width. Its height follows what it shows: the list is as tall
/// as its rows (up to MAX_ROWS, then it scrolls), and an opened session gets
/// DETAIL_H so its reply has room to be read.
pub const PANEL_W: f32 = 640.;
const DETAIL_H: f32 = 500.;
const MAX_ROWS: usize = 6;
/// The panel's top edge sits this far above the middle of the window (and the
/// window opens centred on the screen), so a short list sits just above the
/// middle where the eye already is, and the search field never moves as the
/// list grows or shrinks under it.
const LIFT: f32 = 150.;
/// The window is the tallest panel plus a transparent margin its shadow falls
/// into. Everything outside the panel is transparent, and a press there
/// closes it like a press on the screen beside it.
const PAD: f32 = 36.;
pub const WINDOW_W: f32 = PANEL_W + 2. * PAD;
pub const WINDOW_H: f32 = 2. * (DETAIL_H - LIFT + PAD);

const HEADER_H: f32 = 56.;
const FOOTER_H: f32 = 38.;
const ROW_H: f32 = 54.;
/// Space above the first row, which the selection's spring counts from.
const LIST_PAD: f32 = 6.;
/// The footer's band, a step under the canvas so the key hints read as the
/// panel's floor rather than one more row.
const FOOTER_BG: u32 = 0xf4f1eb;

/// One session as the list shows it.
#[derive(Clone, Debug)]
pub struct QuickSession {
    pub id: String,
    pub title: String,
    pub project: Option<String>,
    pub state: SessionState,
    /// What it is doing now, or the start of what it last said.
    pub activity: Option<String>,
    /// When the running turn started (epoch ms), so its clock can be shown live.
    pub started_ms: Option<i64>,
}

/// The opened session.
#[derive(Clone, Debug, Default)]
pub struct QuickFocus {
    pub id: String,
    pub title: String,
    pub project: Option<String>,
    pub state: Option<SessionState>,
    /// When the running turn started (epoch ms).
    pub started_ms: Option<i64>,
    /// What you last asked it.
    pub asked: Option<String>,
    /// Its last reply, as text.
    pub reply: String,
    /// The call it is making now.
    pub live: Option<String>,
    /// The oldest permission ask waiting.
    pub ask: Option<QuickAsk>,
    /// Asks behind the first one.
    pub more_asks: usize,
}

#[derive(Clone, Debug)]
pub struct QuickAsk {
    pub id: String,
    pub tool: String,
    pub title: String,
    pub detail: Option<String>,
}

pub enum QuickEvent {
    /// The person opened this session in the panel: the app should start
    /// sending its QuickFocus.
    Focus(String),
    /// Back to the list: the app can stop following the focused session.
    Unfocus,
    Send { id: String, text: String },
    Answer { id: String, request: String, allow: bool },
    Stop(String),
    /// Open the session in the main window and close the panel.
    OpenInApp(String),
    /// The panel should close, and why (Escape from the list, a press beside
    /// it, the shortcut again), for the log when somebody asks why it went.
    Dismiss(&'static str),
}

#[derive(Clone, PartialEq)]
enum Mode {
    List,
    Detail(String),
}

pub struct QuickPanel {
    sessions: Vec<QuickSession>,
    focus: Option<QuickFocus>,
    mode: Mode,
    query: Entity<TextInput>,
    query_text: String,
    reply: Entity<TextInput>,
    sel: usize,
    /// Counts showings, so each showing plays the entrance once.
    shown: u64,
    mode_changed: Instant,
    /// A sent reply, to say so for a moment.
    sent_at: Option<Instant>,
    /// Whether the one-second beat that moves running clocks is going.
    beating: bool,
    drag: Drag,
    /// Dragged since it opened, so its place is worth remembering.
    moved: bool,
    focus_handle: FocusHandle,
    _subs: Vec<Subscription>,
}

impl EventEmitter<QuickEvent> for QuickPanel {}

impl Focusable for QuickPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

pub fn bind_keys(cx: &mut App) {
    let c = Some(CONTEXT);
    let keys: [&str; 4] = if cfg!(target_os = "macos") {
        ["cmd-enter", "cmd-y", "cmd-n", "cmd-."]
    } else {
        ["ctrl-enter", "ctrl-y", "ctrl-n", "ctrl-."]
    };
    cx.bind_keys([
        KeyBinding::new(keys[0], OpenInApp, c),
        KeyBinding::new(keys[1], Allow, c),
        KeyBinding::new(keys[2], Deny, c),
        KeyBinding::new(keys[3], StopTurn, c),
        // Escape belongs to the panel, not only to whichever field has the
        // keyboard: a field answers it first while it is focused, and this
        // catches it wherever else focus may be.
        KeyBinding::new("escape", Back, c),
    ]);
}

/// The key a shortcut is written with on this system.
fn primary() -> &'static str {
    if cfg!(target_os = "macos") { "\u{2318}" } else { "Ctrl+" }
}

/// The order the list reads in: what wants you, then what is busy, then the rest.
fn rank(s: SessionState) -> u8 {
    match s {
        SessionState::AwaitingPermission => 0,
        SessionState::Running => 1,
        _ => 2,
    }
}

impl QuickPanel {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        crate::ui::shell::input::bind_keys(cx);
        bind_keys(cx);
        let query = cx.new(|cx| TextInput::new("Search sessions", cx));
        let reply = cx.new(|cx| TextInput::new("Reply", cx));
        let subs = vec![
            cx.subscribe_in(&query, window, |this, _, ev: &InputEvent, window, cx| this.on_query(ev, window, cx)),
            cx.subscribe_in(&reply, window, |this, _, ev: &InputEvent, window, cx| this.on_reply(ev, window, cx)),
        ];
        query.update(cx, |q, cx| q.focus(window, cx));
        Self {
            sessions: Vec::new(),
            focus: None,
            mode: Mode::List,
            query,
            query_text: String::new(),
            reply,
            sel: 0,
            shown: 0,
            mode_changed: Instant::now(),
            sent_at: None,
            beating: false,
            drag: Drag::Idle,
            moved: false,
            focus_handle: cx.focus_handle(),
            _subs: subs,
        }
    }

    /// Gives the keyboard to the field the current view types into.
    fn focus_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = if self.mode == Mode::List { &self.query } else { &self.reply };
        field.update(cx, |f, cx| f.focus(window, cx));
    }

    /// Escape: out of a session's detail to the list, then out of a search,
    /// then the panel closes.
    fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Mode::Detail(_) = self.mode {
            return self.back(window, cx);
        }
        if self.query_text.is_empty() {
            cx.emit(QuickEvent::Dismiss("escape"));
        } else {
            self.query_text.clear();
            self.query.update(cx, |q, cx| q.set_text("", cx));
            cx.notify();
        }
    }

    /// The panel is being shown again: back to a fresh list, focused on search.
    pub fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Mode::Detail(_) = self.mode {
            cx.emit(QuickEvent::Unfocus);
        }
        self.mode = Mode::List;
        self.focus = None;
        self.sel = 0;
        self.shown += 1;
        self.query_text.clear();
        self.query.update(cx, |q, cx| q.set_text("", cx));
        self.reply.update(cx, |r, cx| r.set_text("", cx));
        self.query.update(cx, |q, cx| q.focus(window, cx));
        cx.notify();
    }

    pub fn set_sessions(&mut self, mut sessions: Vec<QuickSession>, cx: &mut Context<Self>) {
        sessions.sort_by_key(|s| rank(s.state));
        // Keep the selection on the same session when the list reorders.
        let selected = self.visible().get(self.sel).map(|s| s.id.clone());
        self.sessions = sessions;
        let vis = self.visible();
        self.sel = selected.and_then(|id| vis.iter().position(|s| s.id == id)).unwrap_or(self.sel).min(vis.len().saturating_sub(1));
        self.keep_time(cx);
        cx.notify();
    }

    pub fn set_focus(&mut self, focus: Option<QuickFocus>, cx: &mut Context<Self>) {
        self.focus = focus;
        self.keep_time(cx);
        cx.notify();
    }

    /// Opens a session straight into its detail (a notification, a test).
    pub fn open(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.enter(id.to_string(), window, cx);
    }

    /// The sessions the search keeps, in list order.
    fn visible(&self) -> Vec<&QuickSession> {
        let q = self.query_text.to_lowercase();
        self.sessions
            .iter()
            .filter(|s| {
                q.is_empty()
                    || s.title.to_lowercase().contains(&q)
                    || s.project.as_deref().is_some_and(|p| p.to_lowercase().contains(&q))
            })
            .collect()
    }

    fn enter(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.mode = Mode::Detail(id.clone());
        self.mode_changed = Instant::now();
        self.focus = None;
        self.sent_at = None;
        self.reply.update(cx, |r, cx| r.set_text("", cx));
        self.reply.update(cx, |r, cx| r.focus(window, cx));
        cx.emit(QuickEvent::Focus(id));
        cx.notify();
    }

    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.mode = Mode::List;
        self.mode_changed = Instant::now();
        self.focus = None;
        cx.emit(QuickEvent::Unfocus);
        self.query.update(cx, |q, cx| q.focus(window, cx));
        cx.notify();
    }

    fn on_query(&mut self, ev: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        let n = self.visible().len();
        match ev {
            InputEvent::Changed => {
                self.query_text = self.query.read(cx).text().to_string();
                self.sel = 0;
            }
            InputEvent::Up => self.sel = self.sel.saturating_sub(1),
            InputEvent::Down => self.sel = (self.sel + 1).min(n.saturating_sub(1)),
            InputEvent::Cancel => return self.escape(window, cx),
            InputEvent::Submit => {
                if let Some(id) = self.visible().get(self.sel).map(|s| s.id.clone()) {
                    self.enter(id, window, cx);
                }
                return;
            }
        }
        cx.notify();
    }

    fn on_reply(&mut self, ev: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Mode::Detail(id) = self.mode.clone() else { return };
        match ev {
            InputEvent::Cancel => self.escape(window, cx),
            InputEvent::Submit => {
                let text = self.reply.read(cx).text().trim().to_string();
                // Until the session's connection has answered there is nothing
                // to send through; the text stays put rather than being shown
                // as sent and lost.
                if !text.is_empty() && self.focus.is_some() {
                    self.reply.update(cx, |r, cx| r.set_text("", cx));
                    self.sent_at = Some(Instant::now());
                    cx.emit(QuickEvent::Send { id, text });
                    // Take the "Sent" back down after a moment.
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(std::time::Duration::from_millis(1700)).await;
                        let _ = this.update(cx, |_, cx| cx.notify());
                    })
                    .detach();
                    cx.notify();
                }
            }
            _ => {}
        }
    }

    fn selected_id(&self) -> Option<String> {
        match &self.mode {
            Mode::Detail(id) => Some(id.clone()),
            Mode::List => self.visible().get(self.sel).map(|s| s.id.clone()),
        }
    }

    fn answer(&mut self, allow: bool, cx: &mut Context<Self>) {
        let (Mode::Detail(id), Some(ask)) = (&self.mode, self.focus.as_ref().and_then(|f| f.ask.clone())) else { return };
        cx.emit(QuickEvent::Answer { id: id.clone(), request: ask.id, allow });
        // The card goes at once; the next snapshot confirms it.
        if let Some(f) = self.focus.as_mut() {
            f.ask = None;
        }
        cx.notify();
    }
}
