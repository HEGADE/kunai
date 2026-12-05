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
    AnimationExt as _, AnyElement, App, BoxShadow, Context, ElementId, Entity, EventEmitter, FocusHandle, Focusable,
    FontWeight, IntoElement, KeyBinding, Render, Rgba, SharedString, Subscription, Window, actions, div, hsla, point,
    prelude::*, px, rgb, svg,
};
use std::time::Instant;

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

/// The panel's mark: half a sun on a hairline, a small Horizon. It glows clay
/// while anything works and amber when something needs you, so the state of
/// everything is readable before a word is.
fn horizon(state: Option<SessionState>, t: &Theme) -> AnyElement {
    let sun = match state {
        Some(SessionState::AwaitingPermission) => t.ask,
        Some(SessionState::Running) => t.accent,
        _ => t.text3,
    };
    let disc = div()
        .w(px(14.))
        .h(px(7.))
        .overflow_hidden()
        .child(div().size(px(14.)).rounded_full().bg(sun));
    let mark = div()
        .w(px(26.))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(2.))
        .child(disc)
        .child(div().w(px(26.)).h(px(1.5)).rounded(px(1.)).bg(t.text2));
    match state {
        Some(SessionState::Running) | Some(SessionState::AwaitingPermission) => mark
            .with_animation("horizon", motion::breathe(std::time::Duration::from_millis(2200)), |m, p| {
                m.opacity(motion::lerp(0.55, 1., (p * 2. - 1.).abs()))
            })
            .into_any_element(),
        _ => mark.into_any_element(),
    }
}

/// The dot a row leads with: what the session is doing, at a glance.
fn dot(state: SessionState, t: &Theme) -> AnyElement {
    let (fill, ring): (Rgba, Option<Rgba>) = match state {
        SessionState::AwaitingPermission => (t.ask, Some(rgb(0xf6e3cf))),
        SessionState::Running => (t.run, Some(t.run_soft)),
        SessionState::Ended => (t.line_strong, None),
        _ => (t.ok, None),
    };
    div()
        .size(px(14.))
        .flex_none()
        .rounded_full()
        .when_some(ring, |d, r| d.bg(r))
        .flex()
        .items_center()
        .justify_center()
        .child(div().size(px(7.)).rounded_full().bg(fill))
        .into_any_element()
}

fn kbd(label: &str, t: &Theme) -> impl IntoElement {
    div()
        .px(px(5.))
        .h(px(18.))
        .rounded(px(5.))
        .bg(t.sunk)
        .flex()
        .items_center()
        .font_family(theme::MONO)
        .text_size(px(11.))
        .text_color(t.text2)
        .child(label.to_string())
}

fn hint(keys: &str, what: &str, t: &Theme) -> impl IntoElement {
    div().flex().items_center().gap(px(6.)).child(kbd(keys, t)).child(div().text_color(t.text3).child(what.to_string()))
}

impl QuickPanel {
    fn render_list(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let vis: Vec<QuickSession> = self.visible().into_iter().cloned().collect();
        if vis.is_empty() {
            let msg = if self.sessions.is_empty() { "No sessions yet." } else { "Nothing matches." };
            return div().h(px(ROW_H * 2.)).flex().items_center().justify_center().text_size(px(14.)).text_color(t.text3).child(msg).into_any_element();
        }
        let sel = self.sel.min(vis.len() - 1);
        let mut list = div()
            .id("quick-list")
            .relative()
            .max_h(px(ROW_H * MAX_ROWS as f32 + 8.))
            .overflow_y_scroll()
            .px(px(8.))
            .py(px(4.));
        // The selection is one highlight that glides between rows on a
        // spring, rather than each row lighting up on its own.
        list = list.child(
            div()
                .absolute()
                .left(px(8.))
                .right(px(8.))
                .h(px(ROW_H))
                .rounded(px(12.))
                .bg(t.sunk)
                .with_spring(
                    "quick-sel",
                    gpui::SpringAnimation::new(motion::spring::TOGGLE).to(4. + sel as f32 * ROW_H),
                    |d, y| d.top(px(y)),
                ),
        );
        for (i, s) in vis.iter().enumerate() {
            let id = s.id.clone();
            let right: Option<(String, Rgba)> = match s.state {
                SessionState::AwaitingPermission => Some(("Needs you".into(), t.ask)),
                SessionState::Running => s.clock.clone().map(|c| (c, t.run)),
                _ => None,
            };
            list = list.child(
                div()
                    .id(ElementId::NamedInteger("quick-row".into(), i as u64))
                    .relative()
                    .h(px(ROW_H))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .cursor_pointer()
                    .on_mouse_move(cx.listener(move |this, _, _, cx| {
                        if this.sel != i {
                            this.sel = i;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| this.enter(id.clone(), window, cx)))
                    .child(dot(s.state, t))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .flex()
                                    .items_baseline()
                                    .gap(px(8.))
                                    .min_w_0()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .text_size(px(14.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(t.text)
                                            .whitespace_nowrap()
                                            .overflow_hidden()
                                            .text_ellipsis()
                                            .child(SharedString::from(s.title.clone())),
                                    )
                                    .when_some(s.project.clone(), |d, p| {
                                        d.child(div().flex_none().font_family(theme::MONO).text_size(px(11.5)).text_color(t.text3).child(p))
                                    }),
                            )
                            .when_some(s.activity.clone(), |d, a| {
                                d.child(
                                    div()
                                        .text_size(px(12.5))
                                        .text_color(t.text2)
                                        .whitespace_nowrap()
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .child(a),
                                )
                            }),
                    )
                    .when_some(right, |d, (label, color)| {
                        d.child(div().flex_none().font_family(theme::MONO).text_size(px(12.)).text_color(color).child(label))
                    })
                    .when(i == sel, |d| d.child(svg().path(icon("arrow-elbow-down-left")).size(px(14.)).flex_none().text_color(t.text3))),
            );
        }
        list.into_any_element()
    }

    fn render_detail(&mut self, id: &str, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let listed = self.sessions.iter().find(|s| s.id == id).cloned();
        let f = self.focus.clone().unwrap_or_else(|| QuickFocus {
            id: id.to_string(),
            title: listed.as_ref().map(|s| s.title.clone()).unwrap_or_default(),
            project: listed.as_ref().and_then(|s| s.project.clone()),
            state: listed.as_ref().map(|s| s.state),
            ..Default::default()
        });
        let loading = self.focus.is_none();
        let state = f.state.unwrap_or(SessionState::Idle);
        let status: Option<(String, Rgba)> = match state {
            SessionState::AwaitingPermission => Some(("Needs you".into(), t.ask)),
            SessionState::Running => Some((f.clock.clone().map(|c| format!("Working {c}")).unwrap_or("Working".into()), t.run)),
            _ => None,
        };
        let header = div()
            .h(px(52.))
            .px(px(12.))
            .flex()
            .items_center()
            .gap(px(10.))
            .border_b_1()
            .border_color(t.line)
            .child(
                div()
                    .id("quick-back")
                    .size(px(30.))
                    .rounded(px(9.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::calm().sunk))
                    .on_click(cx.listener(|this, _, window, cx| this.back(window, cx)))
                    .child(svg().path(icon("caret-left")).size(px(16.)).text_color(t.text2)),
            )
            .child(dot(state, t))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_baseline()
                    .gap(px(8.))
                    .child(
                        div()
                            .min_w_0()
                            .text_size(px(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(SharedString::from(f.title.clone())),
                    )
                    .when_some(f.project.clone(), |d, p| d.child(div().flex_none().font_family(theme::MONO).text_size(px(11.5)).text_color(t.text3).child(p))),
            )
            .when_some(status, |d, (label, color)| d.child(div().flex_none().font_family(theme::MONO).text_size(px(12.)).text_color(color).child(label)));

        let mut body = div().id("quick-body").flex().flex_col().gap(px(12.)).px(px(20.)).py(px(16.)).max_h(px(330.)).overflow_y_scroll();
        if loading {
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(13.))
                    .text_color(t.text3)
                    .child(crate::ui::conversation::spinner::Spinner::new("quick-load", t.line, t.text3))
                    .child("Opening\u{2026}"),
            );
        } else {
            if let Some(q) = f.asked.clone() {
                body = body.child(
                    div().flex().justify_end().child(
                        div()
                            .max_w(px(440.))
                            .px(px(12.))
                            .py(px(7.))
                            .rounded(px(14.))
                            .bg(t.me_bg)
                            .text_size(px(13.5))
                            .line_height(px(19.))
                            .text_color(t.text)
                            .child(q),
                    ),
                );
            }
            if !f.reply.is_empty() {
                body = body.child(
                    div()
                        .font_family(theme::SERIF)
                        .text_size(px(16.))
                        .line_height(px(24.))
                        .text_color(t.text)
                        .child(SharedString::from(f.reply.clone())),
                );
            } else if f.asked.is_none() {
                body = body.child(div().text_size(px(13.5)).text_color(t.text3).child("Nothing said yet."));
            }
            // While an ask is waiting, its card says everything the live line would.
            if let Some(live) = f.live.clone().filter(|_| f.ask.is_none()) {
                body = body.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_size(px(13.))
                        .text_color(t.text2)
                        .child(crate::ui::conversation::spinner::Spinner::new("quick-live", t.run_soft, t.run))
                        .child(live),
                );
            }
        }

        let ask = f.ask.clone().map(|a| self.render_ask(a, f.more_asks, t, cx));
        let sent = self.sent_at.is_some_and(|at| at.elapsed() < std::time::Duration::from_millis(1600));
        let composer = div()
            .m(px(12.))
            .mt(px(0.))
            .h(px(46.))
            .px(px(14.))
            .rounded(px(14.))
            .bg(t.box_bg)
            .border_1()
            .border_color(t.line_strong)
            .flex()
            .items_center()
            .gap(px(10.))
            .child(div().flex_1().min_w_0().text_size(px(14.)).child(self.reply.clone()))
            .child(if sent {
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .text_size(px(12.5))
                    .text_color(t.ok)
                    .child(
                        svg().path(icon("check")).size(px(14.)).text_color(t.ok).with_animation(
                            "quick-sent",
                            motion::arrive(motion::QUICK),
                            |svg, p| {
                                let s = motion::lerp(0.55, 1., p);
                                svg.with_transformation(gpui::Transformation::scale(gpui::size(s, s)))
                            },
                        ),
                    )
                    .child(if state == SessionState::Running { "Queued" } else { "Sent" })
                    .into_any_element()
            } else {
                kbd("\u{21b5}", t).into_any_element()
            });

        div()
            .flex()
            .flex_col()
            .child(header)
            .child(body)
            .children(ask)
            .child(composer)
            .into_any_element()
    }

    fn render_ask(&mut self, a: QuickAsk, more: usize, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let p = primary();
        let button = |id: &'static str, label: &'static str, keys: String, primary_btn: bool| {
            div()
                .id(id)
                .h(px(32.))
                .pl(px(12.))
                .pr(px(8.))
                .rounded(px(10.))
                .flex()
                .items_center()
                .gap(px(8.))
                .cursor_pointer()
                .text_size(px(13.5))
                .font_weight(FontWeight::MEDIUM)
                .when(primary_btn, |d| d.bg(theme::calm().accent).text_color(rgb(0xffffff)).hover(|s| s.opacity(0.9)))
                .when(!primary_btn, |d| {
                    d.bg(theme::calm().box_bg).border_1().border_color(theme::calm().line_strong).hover(|s| s.bg(theme::calm().sunk))
                })
                .child(label)
                .child(
                    div()
                        .font_family(theme::MONO)
                        .text_size(px(11.))
                        .when(primary_btn, |d| d.text_color(rgb(0xf7d9cd)))
                        .when(!primary_btn, |d| d.text_color(theme::calm().text3))
                        .child(keys),
                )
        };
        div()
            .mx(px(12.))
            .mb(px(10.))
            .p(px(14.))
            .rounded(px(14.))
            .bg(rgb(0xfdf3e6))
            .border_1()
            .border_color(rgb(0xf1d6b0))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.ask)
                    .child(svg().path(icon("shield-warning-fill")).size(px(15.)).text_color(t.ask))
                    .child("Needs you")
                    .child(div().font_weight(FontWeight::NORMAL).font_family(theme::MONO).text_color(t.text3).child(a.tool.clone()))
                    .when(more > 0, |d| d.child(div().ml_auto().font_weight(FontWeight::NORMAL).text_color(t.text3).child(format!("+{more} more")))),
            )
            .child(div().text_size(px(14.5)).text_color(t.text).child(a.title.clone()))
            .when_some(a.detail.clone(), |d, detail| {
                d.child(
                    div()
                        .px(px(10.))
                        .py(px(7.))
                        .rounded(px(9.))
                        .bg(t.box_bg)
                        .border_1()
                        .border_color(rgb(0xf1d6b0))
                        .font_family(theme::MONO)
                        .text_size(px(12.5))
                        .line_height(px(18.))
                        .child(detail),
                )
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(button("quick-deny", "Deny", format!("{p}N"), false).on_click(cx.listener(|this, _, _, cx| this.answer(false, cx))))
                    .child(button("quick-allow", "Allow", format!("{p}Y"), true).on_click(cx.listener(|this, _, _, cx| this.answer(true, cx)))),
            )
            .with_animation(ElementId::Name(format!("ask-{}", a.id).into()), motion::arrive(motion::SETTLE), |d, p| {
                d.opacity(p).relative().top(px(motion::travel::RISE * (1. - p)))
            })
            .into_any_element()
    }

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
            BoxShadow { color: hsla(30. / 360., 0.25, 0.12, 0.18), offset: point(px(0.), px(18.)), blur_radius: px(48.), spread_radius: px(-6.), inset: false },
        ];
        let panel = div()
            .id("quick-panel")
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
        div().size_full().flex().items_start().justify_center().pt(px(24.)).child(panel)
    }
}
