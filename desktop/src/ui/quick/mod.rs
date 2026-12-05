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
mod marks;
mod list;
mod detail;
pub mod frameless;
use marks::*;

actions!(kunai_quick, [OpenInApp, Allow, Deny, StopTurn]);

const CONTEXT: &str = "KunaiQuick";

/// The panel's own width. The window around it is larger and transparent, so
/// the shadow has room and the panel can grow into it.
pub const PANEL_W: f32 = 640.;
pub const WINDOW_W: f32 = 720.;
pub const WINDOW_H: f32 = 620.;

const ROW_H: f32 = 58.;
/// Rows the list shows before it scrolls.
const MAX_ROWS: usize = 7;

/// One session as the list shows it.
#[derive(Clone, Debug)]
pub struct QuickSession {
    pub id: String,
    pub title: String,
    pub project: Option<String>,
    pub state: SessionState,
    /// What it is doing now, or the start of what it last said.
    pub activity: Option<String>,
    /// The turn clock while working ("1:42").
    pub clock: Option<String>,
}

/// The opened session.
#[derive(Clone, Debug, Default)]
pub struct QuickFocus {
    pub id: String,
    pub title: String,
    pub project: Option<String>,
    pub state: Option<SessionState>,
    pub clock: Option<String>,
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
    /// The panel should close (Escape from the list).
    Dismiss,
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
            focus_handle: cx.focus_handle(),
            _subs: subs,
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
        cx.notify();
    }

    pub fn set_focus(&mut self, focus: Option<QuickFocus>, cx: &mut Context<Self>) {
        self.focus = focus;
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
            InputEvent::Cancel => {
                if self.query_text.is_empty() {
                    cx.emit(QuickEvent::Dismiss);
                } else {
                    self.query_text.clear();
                    self.query.update(cx, |q, cx| q.set_text("", cx));
                }
            }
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
            InputEvent::Cancel => self.back(window, cx),
            InputEvent::Submit => {
                let text = self.reply.read(cx).text().trim().to_string();
                if !text.is_empty() {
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

// --- drawing ---

impl QuickPanel {

    fn render_footer(&self, t: &Theme) -> AnyElement {
        let p = primary();
        let hints: Vec<AnyElement> = match &self.mode {
            Mode::List => vec![
                hint("\u{2191}\u{2193}", "choose", t).into_any_element(),
                hint("\u{21b5}", "open", t).into_any_element(),
                hint(&format!("{p}\u{21b5}"), "open in kunai", t).into_any_element(),
                hint("esc", "close", t).into_any_element(),
            ],
            Mode::Detail(_) => {
                let mut v = vec![hint("\u{21b5}", "send", t).into_any_element()];
                if self.focus.as_ref().is_some_and(|f| f.ask.is_some()) {
                    v.push(hint(&format!("{p}Y"), "allow", t).into_any_element());
                }
                if self.focus.as_ref().is_some_and(|f| f.state == Some(SessionState::Running)) {
                    v.push(hint(&format!("{p}."), "stop", t).into_any_element());
                }
                v.push(hint(&format!("{p}\u{21b5}"), "open in kunai", t).into_any_element());
                v.push(hint("esc", "back", t).into_any_element());
                v
            }
        };
        div()
            .h(px(38.))
            .px(px(16.))
            .flex()
            .items_center()
            .gap(px(16.))
            .border_t_1()
            .border_color(t.line)
            .text_size(px(12.))
            .children(hints)
            .into_any_element()
    }
}

impl Render for QuickPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        let overall = self
            .sessions
            .iter()
            .map(|s| s.state)
            .min_by_key(|s| rank(*s))
            .filter(|s| rank(*s) < 2);
        let content = match self.mode.clone() {
            Mode::List => {
                let search = div()
                    .h(px(58.))
                    .px(px(18.))
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .border_b_1()
                    .border_color(t.line)
                    .child(horizon(overall, &t))
                    .child(div().flex_1().min_w_0().text_size(px(16.)).child(self.query.clone()))
                    .child(kbd("esc", &t));
                div().flex().flex_col().child(search).child(self.render_list(&t, cx)).into_any_element()
            }
            Mode::Detail(id) => self.render_detail(&id, &t, cx),
        };
        // Changing mode slides the new content in a few pixels as it fades.
        let since = self.mode_changed.elapsed().as_secs_f32() / motion::SETTLE.as_secs_f32();
        let p = if since < 1. { Some(motion::ease_out(since)) } else { None };
        if p.is_some() {
            _window.request_animation_frame();
        }
        let content = div()
            .when_some(p, |d, p| d.relative().top(px(motion::travel::RISE * (1. - p))).opacity(p))
            .child(content);

        let shadow = vec![
            BoxShadow { color: hsla(30. / 360., 0.25, 0.12, 0.10), offset: point(px(0.), px(2.)), blur_radius: px(6.), spread_radius: px(0.), inset: false },
            BoxShadow { color: hsla(30. / 360., 0.25, 0.12, 0.14), offset: point(px(0.), px(12.)), blur_radius: px(30.), spread_radius: px(-6.), inset: false },
        ];
        let panel = div()
            .id("quick-panel")
            // A click on the panel stays on the panel; one beside it closes it.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .key_context(CONTEXT)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &OpenInApp, _, cx| {
                if let Some(id) = this.selected_id() {
                    cx.emit(QuickEvent::OpenInApp(id));
                }
            }))
            // The shortcut that opened the panel closes it again.
            .on_action(cx.listener(|_, _: &crate::app::ToggleQuick, _, cx| cx.emit(QuickEvent::Dismiss)))
            .on_action(cx.listener(|this, _: &Allow, _, cx| this.answer(true, cx)))
            .on_action(cx.listener(|this, _: &Deny, _, cx| this.answer(false, cx)))
            .on_action(cx.listener(|this, _: &StopTurn, _, cx| {
                if let Mode::Detail(id) = &this.mode {
                    cx.emit(QuickEvent::Stop(id.clone()));
                }
            }))
            .w(px(PANEL_W))
            .bg(t.canvas)
            .rounded(px(18.))
            .border_1()
            .border_color(t.line_strong)
            .shadow(shadow)
            .overflow_hidden()
            .font_family(theme::SANS)
            .text_color(t.text)
            .flex()
            .flex_col()
            .child(content)
            .child(self.render_footer(&t))
            .with_animation(ElementId::NamedInteger("quick-in".into(), self.shown), motion::arrive(motion::SETTLE), |d, p| {
                d.opacity(p).relative().top(px(-motion::travel::DROP * 2. * (1. - p)))
            });
        // The panel hugs its content and hangs from the top, so opening a
        // session grows it downward rather than re-centring it.
        div()
            .size_full()
            .flex()
            .items_start()
            .justify_center()
            .pt(px(24.))
            // The window is larger than the panel, to leave it room to grow; the
            // empty part behaves as the screen beside it would.
            .on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| cx.emit(QuickEvent::Dismiss)))
            .child(panel)
    }
}
