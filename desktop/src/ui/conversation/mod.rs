// Renders a crate::model::Conversation in the Calm design: the user's bubble,
// markdown replies in Newsreader, folded tool steps that open to what each call
// asked and what came back, diff cards that fold open (diffcard.rs), the live
// activity line, queued messages as dashed bubbles, running agents as a pill
// under the log (agentpill.rs), the turn's footer, and the boundaries between turns.
//
// The log is a GPUI `list`: rows are measured lazily and only the visible ones
// (plus overdraw) are rendered, so a long session costs what one screen costs.
// It is bottom-aligned, which pins it to the newest message while you are at
// the end and leaves it where it is once you scroll up.

pub mod markdown;
mod mdrender;
mod links;
pub(crate) mod media;
mod older;
mod agentpill;
mod parts;
mod question;
pub mod select;
pub mod spinner;
mod tools;
mod scrollbox;
use scrollbox::scroll_box;
mod rows;
mod steps;
mod diffcard;
mod changes;
mod footer;
mod cards;
mod sheet;
mod pointer;
mod userfold;
mod chart;
mod delegate;
use rows::*;
use cards::*;

use crate::api::wire::RevertPreview;
use crate::model::{Block, Conversation, Divider, FileDiff, Id, PermissionAsk, Step, StepOutput, TurnFooter};
use crate::theme::{self, Theme};
use crate::ui::motion;
use gpui::{
    AnimationExt as _, AnyElement, App, ClipboardItem, Context, ElementId, EventEmitter, FocusHandle, Focusable, FontWeight,
    IntoElement, KeyBinding, ListAlignment, ListHorizontalSizingBehavior, ListState, MouseButton, MouseDownEvent,
    MouseMoveEvent, Pixels, Render, SharedString, Window, actions, div, list, prelude::*, px, uniform_list,
};
use markdown::{MdBlock, MdCx};
use media::Pics;
use parts::{GUTTER, ic};
use select::{SelHandle, Selection};
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::{Arc, Once};
use std::time::{Duration, Instant};

pub enum ConversationEvent {
    EditQueued(Id),
    /// Hand a queued prompt to the running turn now.
    SendNowQueued(Id),
    RemoveQueued(Id),
    /// An answer to a permission ask; `always` allows that tool for the session.
    Answer { id: Id, allow: bool, always: bool },
    /// An AskUserQuestion answered: question text -> the chosen answer
    /// (several comma-joined), sent as an allow carrying `answers`.
    Answers { id: Id, answers: BTreeMap<String, String> },
    /// The reader reached the top of what is loaded and older turns are on
    /// disk: page them in (GET /api/sessions/{id}/history?before=N).
    LoadOlder,
    /// Something to tell the person that is not a message: an error the
    /// server sent, a save that failed. The shell shows it as a toast.
    /// A title and an optional quieter detail line.
    Error(String, Option<String>),
    /// The session's account has no login (the server's sentence): an
    /// error whose fix is in Settings > Accounts, one click away.
    SignedOut(String),
    /// Something that went right and is worth a line ("Saved", the path).
    Notice(String, Option<String>),
    /// A subagent on the agents card was clicked: show what it did (its
    /// trace), by the Agent call that started it.
    OpenAgent(Id),
    /// A delegate card's Open: show the session doing the delegated work.
    OpenSession(Id),
    /// A question card has just appeared. The shell answers with
    /// `focus_question` when nothing is being typed in the composer, so the
    /// number keys pick at once without taking a half-written message.
    QuestionShown,
}

actions!(kunai_conversation, [CopySelection]);

const CONTEXT: &str = "KunaiConversation";

/// Binds Copy for a selection in the conversation. Safe to call again.
pub fn bind_keys(cx: &mut App) {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let key = if cfg!(target_os = "macos") { "cmd-c" } else { "ctrl-c" };
        cx.bind_keys([KeyBinding::new(key, CopySelection, Some(CONTEXT))]);
    });
}

/// Diff lines a card shows inline; the rest are one click away in the sheet.
const INLINE_DIFF: usize = 30;

/// What the file sheet shows over the conversation.
enum Sheet {
    File(Arc<FileDiff>),
    Image { src: String, name: String },
}

/// Reverting a turn: asked first, with git's own answer about what it would do.
struct RevertAsk {
    seq: u64,
    preview: Option<Result<RevertPreview, String>>,
    busy: bool,
}

pub struct ConversationView {
    conversation: Conversation,
    rows: Vec<Row>,
    list: ListState,
    md: HashMap<u64, Arc<Vec<MdBlock>>>,
    /// Step groups the reader opened, by (turn key, block).
    open_steps: HashSet<(u64, usize)>,
    all_steps_open: bool,
    /// Single steps opened to their detail, by (turn key, block, step).
    open_step: HashSet<(u64, usize, usize)>,
    /// Changed-file cards the reader folded or opened, by (turn key, path).
    diff_open: HashMap<(u64, u64), diffcard::Fold>,
    /// Turns whose changed-files list shows every file, by turn key.
    changes_all: HashSet<u64>,
    /// Long messages the reader opened in full, by turn key (userfold.rs).
    user_open: HashSet<u64>,
    /// The changed-file row under the pointer, which shows its actions.
    file_hover: Option<(u64, u64)>,
    /// The chart under the pointer and its hover slot, by tool call id.
    chart_hover: Option<(String, usize)>,
    /// Charts whose spec the reader opened, by tool call id.
    chart_spec_open: HashSet<String>,
    /// Delegate cards whose task or reply the reader opened, by tool call id.
    delegate_open: HashMap<String, bool>,
    /// When the current conversation arrived, so running clocks can tick
    /// between updates.
    received: Instant,
    sel: SelHandle,
    focus: OnceCell<FocusHandle>,
    pics: Pics,
    sheet: Option<Sheet>,
    /// The error last raised, so each is raised once.
    error_seen: u64,
    /// Older history was asked for and has not arrived yet.
    older_asked: bool,
    /// The turns that have a pre-turn snapshot (their user message's seq).
    checkpoints: HashSet<u64>,
    /// (session, finished turns) the checkpoint list was last fetched for.
    checkpoints_for: Option<(Option<Id>, usize)>,
    /// Turns reverted here -> the safety ref that undoes the revert.
    reverted: HashMap<u64, String>,
    revert: Option<RevertAsk>,
    /// A turn that just reverted, to say so for a moment.
    revert_done: Option<(u64, Instant)>,
    /// The footer whose token explanation is open, by turn key.
    explain: Option<u64>,
    /// The copy button that just copied, to say so for a moment.
    copied: Option<(String, Instant)>,
    question: Option<question::QuestionForm>,
    /// Where the keyboard goes once a question card it was on has gone.
    focus_back: Option<FocusHandle>,
    /// Rows that arrived while the session was open, by identity, with when:
    /// they ease into place. Rows already there when it opened, and older
    /// turns paged in above, never animate (nothing arrived; it was loaded).
    born: HashMap<u64, Instant>,
    /// The pointer is over the agents pill, which spreads it.
    agents_spread: bool,
    /// The width of the agents pill's row as last laid out: the room it may
    /// spread into, read a frame late since the pill is built before layout.
    pill_room: Rc<Cell<f32>>,
    /// Counts the sessions shown here, so switching to another one (or
    /// opening the first) fades the log in rather than cutting to it.
    shown: u64,
}

impl EventEmitter<ConversationEvent> for ConversationView {}

impl ConversationView {
    pub fn new(conversation: Conversation) -> Self {
        let rows = build_rows(&conversation);
        let list = ListState::new(rows.len(), ListAlignment::Bottom, px(1200.));
        let mut this = Self {
            conversation,
            rows,
            list,
            md: HashMap::new(),
            open_steps: HashSet::new(),
            all_steps_open: false,
            open_step: HashSet::new(),
            diff_open: HashMap::new(),
            changes_all: HashSet::new(),
            user_open: HashSet::new(),
            file_hover: None,
            chart_hover: None,
            chart_spec_open: HashSet::new(),
            delegate_open: HashMap::new(),
            received: Instant::now(),
            sel: Rc::new(RefCell::new(Selection::default())),
            focus: OnceCell::new(),
            pics: Pics::default(),
            sheet: None,
            error_seen: 0,
            older_asked: false,
            checkpoints: HashSet::new(),
            checkpoints_for: None,
            reverted: HashMap::new(),
            revert: None,
            revert_done: None,
            explain: None,
            copied: None,
            question: None,
            focus_back: None,
            born: HashMap::new(),
            agents_spread: false,
            pill_room: Rc::new(Cell::new(704.)),
            shown: 0,
        };
        this.refresh_markdown();
        this
    }

    pub fn set_conversation(&mut self, conversation: Conversation, cx: &mut Context<Self>) {
        let same_session = conversation.id == self.conversation.id;
        // A new turn is somebody pressing Send: show it, even if they had
        // scrolled up to read something older. (Older turns paged in above
        // also add turns, but never at the end.)
        let new_turn = conversation.turns.len() > self.conversation.turns.len()
            && conversation.turns.last().map(|t| t.key) != self.conversation.turns.last().map(|t| t.key);
        let rows = build_rows(&conversation);
        // An error the server sent is raised once, as an event the shell shows.
        if let Some((n, msg, fix)) = &conversation.error
            && *n > self.error_seen
        {
            self.error_seen = *n;
            let ev = match fix.as_str() {
                "accounts" => ConversationEvent::SignedOut(msg.clone()),
                _ => ConversationEvent::Error(msg.clone(), None),
            };
            // Emitted after this update, not inside it: the shell is mid-update
            // of this view when it hands the conversation over.
            cx.spawn(async move |this, cx| {
                let _ = this.update(cx, |_, cx| cx.emit(ev));
            })
            .detach();
        }
        if !conversation.loading_older {
            self.older_asked = false;
        }
        let prepended = same_session
            && self.conversation.turns.first().map(|t| t.key) != conversation.turns.first().map(|t| t.key)
            && !self.conversation.turns.is_empty();
        let old_ids: Vec<u64> =
            self.rows.iter().filter_map(|r| row_identity(&self.conversation, r.kind)).collect();
        self.conversation = conversation;
        self.received = Instant::now();
        if !same_session {
            self.shown += 1;
            self.open_steps.clear();
            self.open_step.clear();
            self.diff_open.clear();
            self.changes_all.clear();
            self.user_open.clear();
            self.file_hover = None;
            self.checkpoints.clear();
            self.checkpoints_for = None;
            self.reverted.clear();
            self.revert = None;
            self.explain = None;
            self.sheet = None;
            self.question = None;
            self.error_seen = self.conversation.error.as_ref().map(|e| e.0).unwrap_or(0);
            self.sel.borrow_mut().reset();
            self.born.clear();
            self.rows = rows;
            self.list.reset(self.rows.len());
        } else {
            if prepended {
                // Selection keys are row positions, which just moved.
                self.sel.borrow_mut().reset();
            }
            // Splice only the rows that changed, so a streaming reply
            // remeasures one row and the reader's scroll position holds; rows
            // compare by content, so turns paged in above are an insert at the
            // top and what the reader is looking at stays put.
            let old = &self.rows;
            let prefix = old.iter().zip(&rows).take_while(|(a, b)| a.sig == b.sig).count();
            let max_suffix = old.len().min(rows.len()) - prefix;
            let suffix =
                old.iter().rev().zip(rows.iter().rev()).take(max_suffix).take_while(|(a, b)| a.sig == b.sig).count();
            // Rows that are still there but read differently (a reply growing
            // token by token) are REMEASURED, not replaced: replacing a row
            // the reader has scrolled into resets their place to the top of
            // that row on every token, which made scrolling up through a
            // streaming reply impossible. Remeasuring keeps the offset inside
            // the row. Only a real change in the number of rows is a splice,
            // and it starts after the rows that were remeasured.
            let old_mid = old.len() - suffix - prefix;
            let new_mid = rows.len() - suffix - prefix;
            let common = old_mid.min(new_mid);
            if common > 0 {
                self.list.remeasure_items(prefix..prefix + common);
            }
            if old_mid != new_mid {
                self.list.splice(prefix + common..prefix + old_mid, new_mid - common);
            }
            // What is new at the END arrived just now; what is new at the top
            // was paged in from disk and must not animate.
            if !prepended {
                let before: HashSet<u64> = old_ids.into_iter().collect();
                let now = Instant::now();
                for r in &rows {
                    if let Some(id) = row_identity(&self.conversation, r.kind)
                        && !before.contains(&id)
                    {
                        self.born.entry(id).or_insert(now);
                    }
                }
            }
            self.born.retain(|_, at| at.elapsed() < motion::SETTLE);
            self.rows = rows;
            if new_turn {
                self.list.scroll_to_end();
            }
        }
        if self.conversation.pending.first().is_none_or(|p| self.question.as_ref().is_none_or(|q| q.id != p.id)) {
            // Answered somewhere else (another device): the keyboard goes back
            // where it was at the next draw, if the card had it.
            if let Some(q) = self.question.take() {
                self.focus_back = q.restore;
            }
        }
        self.refresh_markdown();
        self.refresh_checkpoints(cx);
        cx.notify();
    }

    /// Opens or folds every step group (the reference screen shows them open).
    pub fn set_all_steps_open(&mut self, open: bool, cx: &mut Context<Self>) {
        self.all_steps_open = open;
        self.open_steps.clear();
        self.list.remeasure();
        cx.notify();
    }

    /// Scrolls the log by `distance` (negative is up, towards older turns).
    pub fn scroll_by(&mut self, distance: Pixels, cx: &mut Context<Self>) {
        // Clamped here: a bottom-aligned list scrolled past its top snaps
        // back to the end instead of stopping at the first row. And while it
        // is pinned to the end, ListState::scroll_by measures from the bottom
        // of the content rather than the top of the viewport.
        let top = -self.list.scroll_px_offset_for_scrollbar().y;
        let max = self.list.max_offset_for_scrollbar().y;
        let to = (top + distance).clamp(px(0.), max);
        let pinned = self.list.logical_scroll_top().item_ix >= self.list.item_count();
        let from_bottom = if pinned { self.list.viewport_bounds().size.height } else { px(0.) };
        self.list.scroll_by(to - top - from_bottom);
        cx.notify();
    }

    pub fn scroll_to_end(&mut self, cx: &mut Context<Self>) {
        self.list.scroll_to_end();
        cx.notify();
    }

    /// Opens a changed file's whole diff, as the open icon on its card does.
    pub fn open_file(&mut self, path: &str, cx: &mut Context<Self>) {
        let found = self.conversation.turns.iter().rev().flat_map(|t| t.blocks.iter()).find_map(|b| match b {
            Block::Diff(d) if d.path == path => Some(d.clone()),
            _ => None,
        });
        if let Some(d) = found {
            self.sheet = Some(Sheet::File(Arc::new(d)));
            cx.notify();
        }
    }

    fn refresh_markdown(&mut self) {
        let mut next = HashMap::new();
        for turn in &self.conversation.turns {
            for b in &turn.blocks {
                if let Block::Text(s) = b {
                    let k = hash_of(|h| s.hash(h));
                    let parsed = self.md.remove(&k).or_else(|| next.get(&k).cloned()).unwrap_or_else(|| Arc::new(markdown::parse(s)));
                    next.insert(k, parsed);
                }
            }
        }
        self.md = next;
    }

    /// The checkpoint list follows the finished turns: a new one is taken at
    /// each turn's start and becomes revertable when the turn ends.
    fn refresh_checkpoints(&mut self, cx: &mut Context<Self>) {
        let (Some(server), Some(id)) = (self.conversation.server.clone(), self.conversation.id.clone()) else { return };
        let finished = self.conversation.turns.iter().filter(|t| t.footer.is_some()).count();
        let key = (Some(id.clone()), finished);
        if self.checkpoints_for.as_ref() == Some(&key) {
            return;
        }
        self.checkpoints_for = Some(key);
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { crate::api::Client::new(&server).checkpoints(&id) }).await;
            // Best effort: a session outside git has none, and Revert stays off.
            if let Ok(list) = res {
                let _ = this.update(cx, |this, cx| {
                    this.checkpoints = list.into_iter().map(|c| c.seq).collect();
                    this.remeasure_kind(|k| matches!(k, RowKind::Footer(_)));
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn steps_open(&self, key: u64, block: usize) -> bool {
        self.all_steps_open != self.open_steps.contains(&(key, block))
    }

    fn toggle_steps(&mut self, row: usize, key: u64, block: usize, cx: &mut Context<Self>) {
        if !self.open_steps.remove(&(key, block)) {
            self.open_steps.insert((key, block));
        }
        self.list.remeasure_items(row..row + 1);
        cx.notify();
    }

    fn toggle_in(set: &mut HashSet<(u64, usize, usize)>, k: (u64, usize, usize)) {
        if !set.remove(&k) {
            set.insert(k);
        }
    }

    /// Remeasures every row of a kind (their height depends on view state).
    fn remeasure_kind(&self, f: impl Fn(&RowKind) -> bool) {
        for (i, r) in self.rows.iter().enumerate() {
            if f(&r.kind) {
                self.list.remeasure_items(i..i + 1);
            }
        }
    }

    fn running_extra_ms(&self) -> u64 {
        if self.conversation.running { self.received.elapsed().as_millis() as u64 } else { 0 }
    }

    fn top_gap(&self, ix: usize) -> f32 {
        if ix == 0 {
            return 18.;
        }
        match self.rows[ix].kind {
            RowKind::Block { first: false, .. } | RowKind::Changes { first: false, .. } | RowKind::Live { avatar: false } | RowKind::Thinking => 14.,
            RowKind::Footer(_) => 8.,
            RowKind::End => 0.,
            _ => 20.,
        }
    }

    /// Marks a copy button as having copied, for a moment.
    fn mark_copied(&mut self, id: String, cx: &mut Context<Self>) {
        self.copied = Some((id, Instant::now()));
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(1300)).await;
            let _ = this.update(cx, |this, cx| {
                if this.copied.as_ref().is_some_and(|(_, at)| at.elapsed() >= Duration::from_millis(1200)) {
                    this.copied = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn just_copied(&self, id: &str) -> bool {
        self.copied.as_ref().is_some_and(|(c, at)| c == id && at.elapsed() < Duration::from_millis(1200))
    }

    fn render_row(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        crate::perf::count(crate::perf::Counter::RowRender);
        let t = theme::calm();
        let Some(row) = self.rows.get(ix).copied() else {
            return div().into_any_element();
        };
        let brand = self.conversation.brand;
        let body: AnyElement = match row.kind {
            RowKind::Older => self.render_older(cx),
            RowKind::Empty => {
                let name = crate::api::chat::project_name(&self.conversation.cwd).unwrap_or_else(|| "session".into());
                div()
                    .pt(px(80.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(6.))
                    .child(div().font_family(theme::SERIF).text_size(px(24.)).text_color(t.text).child(SharedString::from(name)))
                    .child(div().font_family(theme::MONO).text_size(px(12.5)).text_color(t.text3).child(SharedString::from(self.conversation.cwd.clone())))
                    .child(div().pt(px(6.)).text_size(px(14.)).text_color(t.text2).child("Send a message to start."))
                    .into_any_element()
            }
            RowKind::Divider(ti) => match self.conversation.turns.get(ti).and_then(|t| t.divider.as_ref()) {
                Some(d) => match d {
                    Divider::Compact { .. } | Divider::LoopLap(_) => parts::divider(d, &t),
                    _ => div().pl(px(GUTTER)).child(parts::divider(d, &t)).into_any_element(),
                },
                None => div().into_any_element(),
            },
            RowKind::User(ti) => self.render_user(ix, ti, &t, cx),
            RowKind::Block { turn, block, first } => {
                let el = self.render_block(ix, turn, block, &t, window, cx);
                with_gutter(first.then_some(brand), el, &t)
            }
            RowKind::Changes { turn, from, to, first } => {
                let el = self.render_changes(ix, turn, from..to, &t, window, cx);
                with_gutter(first.then_some(brand), el, &t)
            }
            RowKind::Footer(ti) => {
                let el = self.render_footer(ix, ti, &t, cx);
                with_gutter(None, el, &t)
            }
            RowKind::Thinking => match &self.conversation.thinking {
                Some(th) => with_gutter(
                    self.conversation.turns.last().is_none_or(|t| t.blocks.is_empty()).then_some(brand),
                    thinking(th, &self.sel, ix, &t),
                    &t,
                ),
                None => div().into_any_element(),
            },
            RowKind::Live { avatar } => match &self.conversation.live {
                Some(live) => {
                    let ms = live.elapsed_ms + self.running_extra_ms();
                    with_gutter((avatar && self.conversation.thinking.is_none()).then_some(brand), parts::live_line(live, ms, &t), &t)
                }
                None => div().into_any_element(),
            },
            RowKind::Queued(qi) => match self.conversation.queued.get(qi) {
                Some(q) => self.render_queued(qi, q.clone(), &t, cx),
                None => div().into_any_element(),
            },
            RowKind::Permission => match self.conversation.pending.first() {
                Some(p) => {
                    let more = self.conversation.pending.len() - 1;
                    if p.question && !p.questions.is_empty() {
                        // Edge to edge with the composer (see `aligned`).
                        self.render_question(ix, p.clone(), more, &t, window, cx)
                    } else {
                        div().pl(px(GUTTER)).child(self.render_permission(p.clone(), more, &t, cx)).into_any_element()
                    }
                }
                None => div().into_any_element(),
            },
            RowKind::End => div().h(px(2.)).into_any_element(),
        };
        // A row that just arrived rises a few pixels into place as it fades in.
        // The message you sent rises further, from the composer it left.
        let arriving = row_identity(&self.conversation, row.kind)
            .and_then(|id| self.born.get(&id))
            .and_then(|at| motion::progress(*at, motion::SETTLE, motion::ease_out, cx));
        if arriving.is_some() {
            window.request_animation_frame();
        }
        let rise = if matches!(row.kind, RowKind::User(_)) { motion::travel::LIFT } else { motion::travel::RISE };
        // A question card lines up with the composer box beneath it, edge to
        // edge, as the agents pill does. The composer sits inside the shell's
        // own 28px margin AND its own 28px padding, while a row has only the
        // second: the same at any width the 760px cap binds, but a row grew
        // 28px wider each side once the window was narrower than that.
        let aligned = matches!(row.kind, RowKind::Permission)
            && self.conversation.pending.first().is_some_and(|p| p.question && !p.questions.is_empty());
        div()
            .id(ElementId::NamedInteger("row".into(), ix as u64))
            .w_full()
            .flex()
            .justify_center()
            .when(aligned, |d| d.px(px(28.)))
            .pt(px(self.top_gap(ix)))
            .child(
                div()
                    .w_full()
                    .max_w(px(760.))
                    .px(px(28.))
                    .when_some(arriving, |d, p| {
                        d.relative().top(px(rise * (1. - p))).opacity(p)
                    })
                    .child(body),
            )
            .into_any_element()
    }
}

impl Focusable for ConversationView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.focus.get_or_init(|| cx.focus_handle()).clone()
    }
}

impl Render for ConversationView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::perf::count(crate::perf::Counter::ConversationRender);
        bind_keys(cx);
        let t = theme::calm();
        if let Some(back) = self.focus_back.take()
            && window.focused(cx).is_none()
        {
            window.focus(&back, cx);
        }
        self.sel.borrow_mut().begin_frame();
        // The pill appears once the reader has scrolled away from the newest.
        let away = self.list.is_scrolled_to_end() == Some(false);
        let sheet = self.render_sheet(window, cx);
        let agents = self.render_agents(window, cx);
        // "Latest" floats over the log, so it rises above the agents pill.
        let latest_at = if agents.is_some() { 14. + 8. + agentpill::ROW } else { 14. };
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .text_color(t.text)
            .font_family(theme::SANS)
            .font_features(theme::no_ligatures())
            .key_context(CONTEXT)
            .track_focus(&self.focus_handle(cx))
            .on_action(cx.listener(Self::copy_selection))
            .on_action(cx.listener(|this, _: &crate::menus::Copy, w, cx| this.copy_selection(&CopySelection, w, cx)))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .child(
                // Another session, or the first: the log fades in rather
                // than cutting, so a switch reads as one place giving way
                // to another. Opacity only, so nothing is remeasured.
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_col()
                    .child(list(self.list.clone(), cx.processor(|this, ix, window, cx| this.render_row(ix, window, cx))).flex_1().w_full())
                    .with_animation(ElementId::NamedInteger("log-in".into(), self.shown), motion::arrive(motion::QUICK), |d, p| d.opacity(p)),
            )
            .children(agents)
            .when(away, |d| {
                d.child(
                    div().absolute().bottom(px(latest_at)).left_0().right_0().flex().justify_center().child(
                        div()
                            .id("to-latest")
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .h(px(32.))
                            .pl(px(10.))
                            .pr(px(13.))
                            .rounded_full()
                            .bg(t.box_bg)
                            .border_1()
                            .border_color(t.line_strong)
                            .shadow_md()
                            .text_size(px(13.))
                            .text_color(t.text2)
                            .cursor_pointer()
                            .hover(|s| s.text_color(theme::calm().text))
                            .child(ic("arrow-down", 15., t.text2))
                            .child("Latest")
                            .on_click(cx.listener(|this, _, _, cx| this.scroll_to_end(cx))),
                    ),
                )
            })
            .children(sheet)
    }
}
