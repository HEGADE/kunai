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
use crate::theme;
use crate::ui::motion;
use crate::ui::shell::input::{InputEvent, TextInput};
use gpui::{
    AnimationExt as _, MouseButton, AnyElement, App, Context, ElementId, Entity, EventEmitter, FocusHandle, Focusable,
    FontWeight, IntoElement, KeyBinding, Render, Rgba, SharedString, Subscription, Window, actions, div,
    prelude::*, px, rgb, rgba, svg,
};
use std::time::Instant;
mod ask;
mod brief;
mod clock;
mod detail;
mod frame;
pub mod frameless;
mod glass;
mod list;
pub mod place;
mod reading;
mod rows;
mod sizing;
use frame::{Drag, control};

actions!(kunai_quick, [OpenInApp, Allow, Deny, StopTurn, Back]);

const CONTEXT: &str = "KunaiQuick";

/// The panel's width. Its height follows what it holds (sizing.rs): the
/// list is as tall as its rows up to `MAX_H`, then scrolls, and a session's
/// view is as tall as its parts.
pub const PANEL_W: f32 = 640.;
/// The tallest the panel grows. The window opens this tall, centred, and
/// shrinks to its content keeping its top edge where it is, so the search
/// field never moves under your eyes as the list fills or a search narrows it.
pub const MAX_H: f32 = 600.;
/// The margin around the panel inside its window. On a Mac the window is the
/// panel exactly: the system draws the shadow and the blur, and a window any
/// larger is what showed as a ghost box around it (see frameless.rs).
/// Elsewhere the window is the panel plus a transparent margin that the
/// panel's own shadow falls into.
pub const PAD: f32 = if cfg!(target_os = "macos") { 0. } else { 36. };
pub const WINDOW_W: f32 = PANEL_W + 2. * PAD;
/// The window at its tallest, which is what it opens at.
pub const WINDOW_H: f32 = MAX_H + 2. * PAD;
/// The card's corner, which the Mac's blur is cut to as well.
pub const RADIUS: f32 = 20.;

/// How many recent sessions the list shows before anything is typed.
const RECENT_SHOWN: usize = 4;
/// The search row and the session view's header.
const SEARCH_H: f32 = 54.;
const HEAD_H: f32 = 52.;
/// The one line of keys at the foot.
const FOOTER_H: f32 = 40.;
/// A session row (two lines) and an action row (one).
const ROW2_H: f32 = 52.;
const ROW1_H: f32 = 44.;
/// A section's name: 10 above, a 14px line, 4 below.
const SECTION_H: f32 = 28.;
/// The list's inset: left and right, above the first row, under the last.
const LIST_X: f32 = 8.;
const LIST_TOP: f32 = 6.;
const LIST_BOTTOM: f32 = 4.;
/// A row's own inset, so its status slot starts 20px in from the card's
/// edge, on the same line as the magnifier, the section names and the footer.
const ROW_X: f32 = 12.;
/// The one left edge everything in the panel starts on.
const EDGE: f32 = LIST_X + ROW_X;
/// The status slot every row leads with, and the gap after it.
const SLOT: f32 = 18.;
const SLOT_GAP: f32 = 12.;

/// A past session the panel offers to pick up again in kunai.
#[derive(Clone, Debug)]
pub struct QuickRecent {
    pub id: String,
    pub title: String,
    pub project: Option<String>,
    /// When it was last written to (epoch ms), shown as an age.
    pub at_ms: Option<i64>,
    /// The first words of its last reply, when the app knows them.
    pub said: Option<String>,
}

/// What the panel can start, besides sessions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum QuickAction {
    NewSession,
    OpenApp,
    Reviews,
    Usage,
    Settings,
}

impl QuickAction {
    /// The Actions section, in the order it lists them: what is reached for
    /// most first.
    pub const ALL: [QuickAction; 3] = [Self::NewSession, Self::Usage, Self::Settings];
    /// Reached by searching for them only, so the list stays short.
    pub const SEARCHED: [QuickAction; 2] = [Self::Reviews, Self::OpenApp];
}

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
    /// When it last finished a turn (epoch ms), so a resting session can say
    /// how long it has rested.
    pub last_ms: Option<i64>,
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
    /// Pick a past session up again in kunai.
    Resume(String),
    /// Run one of the panel's actions in kunai.
    Action(QuickAction),
    /// The panel should close, and why (Escape from the list, a press beside
    /// it, the shortcut again), for the log when somebody asks why it went.
    Dismiss(&'static str),
}

#[derive(Clone, PartialEq)]
enum Mode {
    List,
    Detail(String),
}

/// One row of the list, whichever section it is in.
#[derive(Clone)]
enum Item {
    Session(QuickSession),
    Recent(QuickRecent),
    Action(QuickAction),
}

impl Item {
    fn key(&self) -> String {
        match self {
            Item::Session(s) => format!("s:{}", s.id),
            Item::Recent(r) => format!("r:{}", r.id),
            Item::Action(a) => format!("a:{a:?}"),
        }
    }
}

pub struct QuickPanel {
    sessions: Vec<QuickSession>,
    recent: Vec<QuickRecent>,
    /// Scrolls the list to keep the keyboard's selection in view.
    scroll: gpui::ScrollHandle,
    /// The list child each row was drawn as, for scrolling to it.
    row_child: Vec<usize>,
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
    /// Drawn on the system's blur (a Mac), so the card can be thin glass.
    glass: bool,
    /// The shortcut that opens the panel, as a person reads it, for the
    /// chip at the end of the search field. None when it is turned off.
    shortcut: Option<String>,
    /// The panel has a window of its own to size to its content (not when
    /// it is drawn inside another window, as the example does).
    owns_window: bool,
    /// The window height last asked for, so it is asked again only on a change.
    sized_to: Option<f32>,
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

/// An action's name, which is also what a search matches.
fn action_label(a: QuickAction) -> &'static str {
    match a {
        QuickAction::NewSession => "New session",
        QuickAction::OpenApp => "Open kunai",
        QuickAction::Reviews => "Reviews",
        QuickAction::Usage => "Usage",
        QuickAction::Settings => "Settings",
    }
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
        let query = cx.new(|cx| TextInput::new("Search sessions and actions", cx).placeholder_color(glass::ph()).cursor_color(glass::clay()));
        let reply = cx.new(|cx| TextInput::new("Reply", cx).placeholder_color(glass::ph()).cursor_color(glass::clay()));
        let subs = vec![
            cx.subscribe_in(&query, window, |this, _, ev: &InputEvent, window, cx| this.on_query(ev, window, cx)),
            cx.subscribe_in(&reply, window, |this, _, ev: &InputEvent, window, cx| this.on_reply(ev, window, cx)),
        ];
        query.update(cx, |q, cx| q.focus(window, cx));
        Self {
            sessions: Vec::new(),
            recent: Vec::new(),
            scroll: gpui::ScrollHandle::new(),
            row_child: Vec::new(),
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
            glass: false,
            shortcut: None,
            owns_window: false,
            sized_to: None,
            focus_handle: cx.focus_handle(),
            _subs: subs,
        }
    }

    /// The window behind the panel blurs what is behind it, so the card can
    /// be drawn as thin glass rather than near-opaque.
    pub fn set_glass(&mut self, on: bool) {
        self.glass = on;
    }

    /// The shortcut that opens the panel, as a person reads it ("⌘⇧Space").
    pub fn set_shortcut(&mut self, shortcut: Option<String>) {
        self.shortcut = shortcut.filter(|s| !s.trim().is_empty());
    }

    /// The panel is its window's whole content, so it sizes the window.
    pub fn set_owns_window(&mut self, on: bool) {
        self.owns_window = on;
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
        let selected = self.selected_key();
        self.sessions = sessions;
        self.keep_selection(selected);
        self.keep_time(cx);
        cx.notify();
    }

    /// Past sessions to offer, newest first.
    pub fn set_recent(&mut self, recent: Vec<QuickRecent>, cx: &mut Context<Self>) {
        let selected = self.selected_key();
        self.recent = recent;
        self.keep_selection(selected);
        cx.notify();
    }

    fn selected_key(&self) -> Option<String> {
        self.items().get(self.sel).map(|i| i.key())
    }

    /// Keeps the selection on the same row when the list reorders. The top
    /// row stays selected while nobody has moved off it, since it is the one
    /// that wants attention most (and while the list is filling, the "same
    /// row" would be an action that happened to be first a moment ago).
    fn keep_selection(&mut self, key: Option<String>) {
        if self.sel == 0 {
            return;
        }
        let items = self.items();
        self.sel = key.and_then(|k| items.iter().position(|i| i.key() == k)).unwrap_or(self.sel).min(items.len().saturating_sub(1));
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

    /// Every row the search keeps, in list order: what is live now (needs
    /// you, then working), then what ran recently (sessions at rest and past
    /// ones, newest first), then actions.
    fn items(&self) -> Vec<Item> {
        let q = self.query_text.trim().to_lowercase();
        let hit = |s: &str| q.is_empty() || s.to_lowercase().contains(&q);
        let now = self
            .sessions
            .iter()
            .filter(|s| rank(s.state) < 2)
            .filter(|s| hit(&s.title) || s.project.as_deref().is_some_and(hit))
            .cloned()
            .map(Item::Session);
        // At rest and past sessions share Recent, by when each last moved.
        let mut recent: Vec<(i64, Item)> = self
            .sessions
            .iter()
            .filter(|s| rank(s.state) == 2)
            .filter(|s| hit(&s.title) || s.project.as_deref().is_some_and(hit))
            .map(|s| (s.last_ms.unwrap_or(0), Item::Session(s.clone())))
            .chain(
                self.recent
                    .iter()
                    .filter(|r| hit(&r.title) || r.project.as_deref().is_some_and(hit))
                    .map(|r| (r.at_ms.unwrap_or(0), Item::Recent(r.clone()))),
            )
            .collect();
        recent.sort_by_key(|(t, _)| std::cmp::Reverse(*t));
        // A few, so Actions stays in view; a search looks through them all.
        if q.is_empty() {
            recent.truncate(RECENT_SHOWN);
        }
        let searched = if q.is_empty() { &[][..] } else { &QuickAction::SEARCHED[..] };
        let actions = QuickAction::ALL.iter().chain(searched).copied().filter(|a| hit(action_label(*a))).map(Item::Action);
        now.chain(recent.into_iter().map(|(_, i)| i)).chain(actions).collect()
    }

    /// Runs the selected row: a session opens here, anything else in kunai.
    fn activate(&mut self, in_app: bool, window: &mut Window, cx: &mut Context<Self>) {
        match self.items().get(self.sel).cloned() {
            Some(Item::Session(s)) if in_app => cx.emit(QuickEvent::OpenInApp(s.id)),
            Some(Item::Session(s)) => self.enter(s.id, window, cx),
            Some(Item::Recent(r)) => cx.emit(QuickEvent::Resume(r.id)),
            Some(Item::Action(a)) => cx.emit(QuickEvent::Action(a)),
            None => {}
        }
    }

    fn select(&mut self, sel: usize) {
        self.sel = sel;
        if let Some(&child) = self.row_child.get(sel) {
            self.scroll.scroll_to_item(child);
        }
    }

    fn enter(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.mode = Mode::Detail(id.clone());
        self.mode_changed = Instant::now();
        self.focus = None;
        self.sent_at = None;
        let to = self.sessions.iter().find(|s| s.id == id).map(|s| s.title.clone()).filter(|t| !t.trim().is_empty());
        let placeholder = to.map(|t| format!("Reply to {t}")).unwrap_or_else(|| "Reply".into());
        self.reply.update(cx, |r, cx| {
            r.set_text("", cx);
            r.set_placeholder(placeholder, cx);
        });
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
        let n = self.items().len();
        match ev {
            InputEvent::Changed => {
                self.query_text = self.query.read(cx).text().to_string();
                self.select(0);
            }
            InputEvent::Up => self.select(self.sel.saturating_sub(1)),
            InputEvent::Down => self.select((self.sel + 1).min(n.saturating_sub(1))),
            InputEvent::Cancel => return self.escape(window, cx),
            InputEvent::Submit => return self.activate(false, window, cx),
        }
        cx.notify();
    }

    /// Sends what is in the reply field to the opened session.
    fn send_reply(&mut self, cx: &mut Context<Self>) {
        let Mode::Detail(id) = self.mode.clone() else { return };
        let text = self.reply.read(cx).text().trim().to_string();
        // Until the session's connection has answered there is nothing
        // to send through; the text stays put rather than being shown
        // as sent and lost.
        if text.is_empty() || self.focus.is_none() {
            return;
        }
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

    fn on_reply(&mut self, ev: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.mode, Mode::Detail(_)) {
            return;
        }
        match ev {
            InputEvent::Cancel => self.escape(window, cx),
            InputEvent::Submit => self.send_reply(cx),
            _ => {}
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
