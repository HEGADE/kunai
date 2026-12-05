// Renders a crate::model::Conversation in the Calm design: the user's bubble,
// markdown replies in Newsreader, folded tool steps that open to what each call
// asked and what came back, diff cards that open to the whole change, the live
// activity line, running agents as a card in the chat, queued messages as
// dashed bubbles, the turn's footer, and the boundaries between turns.
//
// The log is a GPUI `list`: rows are measured lazily and only the visible ones
// (plus overdraw) are rendered, so a long session costs what one screen costs.
// It is bottom-aligned, which pins it to the newest message while you are at
// the end and leaves it where it is once you scroll up.

pub mod markdown;
mod media;
mod parts;
mod question;
pub mod select;
pub mod spinner;
mod tools;

use crate::api::wire::RevertPreview;
use crate::model::{Block, Conversation, Divider, FileDiff, Id, PermissionAsk, Step, StepOutput, TurnFooter};
use crate::theme::{self, Theme};
use crate::ui::motion;
use gpui::{
    AnyElement, App, ClipboardItem, Context, ElementId, EventEmitter, FocusHandle, Focusable, FontWeight,
    IntoElement, KeyBinding, ListAlignment, ListHorizontalSizingBehavior, ListState, MouseButton, MouseDownEvent,
    MouseMoveEvent, Pixels, Render, SharedString, Window, actions, div, list, prelude::*, px, rgb, uniform_list,
};
use markdown::{MdBlock, MdCx};
use media::Pics;
use parts::{GUTTER, ic};
use select::{SelHandle, Selection};
use std::cell::{OnceCell, RefCell};
use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::{Arc, Once};
use std::time::{Duration, Instant};

pub enum ConversationEvent {
    EditQueued(Id),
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
    /// Something that went right and is worth a line ("Saved", the path).
    Notice(String, Option<String>),
    /// A subagent on the agents card was clicked: show what it did (its
    /// trace), by the Agent call that started it.
    OpenAgent(Id),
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

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum RowKind {
    /// Older turns are on disk: loads them, by itself at the top or on a click.
    Older,
    /// A session with nothing in it yet.
    Empty,
    Divider(usize),
    User(usize),
    Block { turn: usize, block: usize, first: bool },
    Footer(usize),
    /// The model's reasoning while it streams.
    Thinking,
    /// `avatar` when the running turn has no reply blocks yet.
    Live { avatar: bool },
    Agents,
    Queued(usize),
    /// The oldest ask waiting for you; the rest are counted on its card.
    Permission,
    End,
}

#[derive(Clone, Copy, Debug)]
struct Row {
    kind: RowKind,
    /// A hash of the content that sets the row's height, without its position,
    /// so rows that only moved (older turns paged in above) keep their
    /// measurement.
    sig: u64,
}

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
    /// Outputs shown in full rather than clamped.
    full_output: HashSet<(u64, usize, usize)>,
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
    /// Rows that arrived while the session was open, by identity, with when:
    /// they ease into place. Rows already there when it opened, and older
    /// turns paged in above, never animate (nothing arrived; it was loaded).
    born: HashMap<u64, Instant>,
}

/// Who a row is, as opposed to what it shows: the same reply stays the same
/// row while its text streams in, so it eases in once rather than on every
/// token. None for rows that should never animate.
fn row_identity(c: &Conversation, kind: RowKind) -> Option<u64> {
    let turn_key = |i: usize| c.turns.get(i).map(|t| t.key);
    let id = match kind {
        RowKind::Older | RowKind::Empty | RowKind::End => return None,
        RowKind::Divider(i) => hash_of(|h| (1u8, turn_key(i)).hash(h)),
        RowKind::User(i) => hash_of(|h| (2u8, turn_key(i)).hash(h)),
        RowKind::Block { turn, block, .. } => hash_of(|h| (3u8, turn_key(turn), block).hash(h)),
        RowKind::Footer(i) => hash_of(|h| (4u8, turn_key(i)).hash(h)),
        RowKind::Thinking => hash_of(|h| 5u8.hash(h)),
        RowKind::Live { .. } => hash_of(|h| 6u8.hash(h)),
        RowKind::Agents => hash_of(|h| 7u8.hash(h)),
        RowKind::Queued(i) => hash_of(|h| (8u8, c.queued.get(i).map(|q| q.id.clone())).hash(h)),
        RowKind::Permission => hash_of(|h| (9u8, c.pending.first().map(|p| p.id.clone())).hash(h)),
    };
    Some(id)
}

impl EventEmitter<ConversationEvent> for ConversationView {}

fn hash_of(f: impl FnOnce(&mut DefaultHasher)) -> u64 {
    let mut h = DefaultHasher::new();
    f(&mut h);
    h.finish()
}

fn block_sig(b: &Block, h: &mut DefaultHasher) {
    match b {
        Block::Text(s) => {
            0u8.hash(h);
            s.hash(h);
        }
        Block::Steps { summary, steps } => {
            1u8.hash(h);
            summary.hash(h);
            for s in steps {
                (s.kind, &s.verb, &s.target, &s.note, s.ok, &s.output).hash(h);
            }
        }
        Block::Diff(d) => {
            2u8.hash(h);
            (&d.path, d.added, d.removed, d.lines.len()).hash(h);
            for l in d.lines.iter().take(INLINE_DIFF) {
                l.hash(h);
            }
        }
        Block::Thinking(s) => {
            3u8.hash(h);
            s.hash(h);
        }
    }
}

/// The variant of a row kind, without the indices that locate it.
fn kind_tag(k: &RowKind) -> u8 {
    match k {
        RowKind::Older => 0,
        RowKind::Empty => 1,
        RowKind::Divider(_) => 2,
        RowKind::User(_) => 3,
        RowKind::Block { first: true, .. } => 4,
        RowKind::Block { first: false, .. } => 5,
        RowKind::Footer(_) => 6,
        RowKind::Thinking => 7,
        RowKind::Live { avatar: true } => 8,
        RowKind::Live { avatar: false } => 9,
        RowKind::Agents => 10,
        RowKind::Queued(_) => 11,
        RowKind::Permission => 12,
        RowKind::End => 13,
    }
}

fn build_rows(c: &Conversation) -> Vec<Row> {
    let mut rows = Vec::new();
    let row = |kind: RowKind, f: &dyn Fn(&mut DefaultHasher)| Row {
        kind,
        sig: hash_of(|h| {
            kind_tag(&kind).hash(h);
            f(h);
        }),
    };
    if c.more_history {
        rows.push(row(RowKind::Older, &|h| c.loading_older.hash(h)));
    }
    // A session that has nothing in it says where it is; only once the socket
    // has spoken (the cwd arrives with it), or a session still loading would
    // claim to be empty.
    if c.turns.is_empty() && !c.running && !c.cwd.is_empty() && c.pending.is_empty() {
        rows.push(row(RowKind::Empty, &|h| c.cwd.hash(h)));
    }
    for (ti, turn) in c.turns.iter().enumerate() {
        if let Some(d) = &turn.divider {
            rows.push(row(RowKind::Divider(ti), &|h| d.hash(h)));
        }
        if let Some(u) = &turn.user {
            rows.push(row(RowKind::User(ti), &|h| (&u.text, &u.attachments).hash(h)));
        }
        for (bi, b) in turn.blocks.iter().enumerate() {
            rows.push(row(RowKind::Block { turn: ti, block: bi, first: bi == 0 }, &|h| {
                turn.key.hash(h);
                block_sig(b, h)
            }));
        }
        if let Some(f) = &turn.footer {
            rows.push(row(RowKind::Footer(ti), &|h| (turn.key, f, turn.seq).hash(h)));
        }
    }
    if let Some(th) = &c.thinking {
        rows.push(row(RowKind::Thinking, &|h| th.hash(h)));
    }
    if let Some(live) = &c.live {
        let avatar = c.turns.last().is_none_or(|t| t.blocks.is_empty());
        rows.push(row(RowKind::Live { avatar }, &|h| (&live.label, live.settled, live.done).hash(h)));
    }
    if !c.agents.is_empty() {
        rows.push(row(RowKind::Agents, &|h| {
            for a in &c.agents {
                (&a.title, &a.activity, a.running).hash(h);
            }
        }));
    }
    for (qi, q) in c.queued.iter().enumerate() {
        rows.push(row(RowKind::Queued(qi), &|h| q.text.hash(h)));
    }
    if let Some(p) = c.pending.first() {
        rows.push(row(RowKind::Permission, &|h| (&p.id, &p.title, &p.detail, c.pending.len()).hash(h)));
    }
    rows.push(row(RowKind::End, &|_| {}));
    rows
}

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
            full_output: HashSet::new(),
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
            born: HashMap::new(),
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
        if let Some((n, msg)) = &conversation.error
            && *n > self.error_seen
        {
            self.error_seen = *n;
            let msg = msg.clone();
            // Emitted after this update, not inside it: the shell is mid-update
            // of this view when it hands the conversation over.
            cx.spawn(async move |this, cx| {
                let _ = this.update(cx, |_, cx| cx.emit(ConversationEvent::Error(msg, None)));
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
            self.open_steps.clear();
            self.open_step.clear();
            self.full_output.clear();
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
            if prefix != old.len() || prefix != rows.len() {
                self.list.splice(prefix..old.len() - suffix, rows.len() - suffix - prefix);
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
            self.question = None;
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
            RowKind::Block { first: false, .. } | RowKind::Live { avatar: false } | RowKind::Thinking => 14.,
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
        let t = theme::calm();
        let Some(row) = self.rows.get(ix).copied() else {
            return div().into_any_element();
        };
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
            RowKind::User(ti) => match self.conversation.turns.get(ti).and_then(|t| t.user.as_ref()) {
                Some(u) => parts::user_bubble(u, &self.sel, ix, &t),
                None => div().into_any_element(),
            },
            RowKind::Block { turn, block, first } => {
                let el = self.render_block(ix, turn, block, &t, window, cx);
                with_gutter(first, el, &t)
            }
            RowKind::Footer(ti) => {
                let el = self.render_footer(ix, ti, &t, cx);
                with_gutter(false, el, &t)
            }
            RowKind::Thinking => match &self.conversation.thinking {
                Some(th) => with_gutter(
                    self.conversation.turns.last().is_none_or(|t| t.blocks.is_empty()),
                    thinking(th, &self.sel, ix, &t),
                    &t,
                ),
                None => div().into_any_element(),
            },
            RowKind::Live { avatar } => match &self.conversation.live {
                Some(live) => {
                    let ms = live.elapsed_ms + self.running_extra_ms();
                    with_gutter(avatar && self.conversation.thinking.is_none(), parts::live_line(live, ms, &t), &t)
                }
                None => div().into_any_element(),
            },
            RowKind::Agents => div()
                .pl(px(GUTTER))
                .child(parts::agents_card(&self.conversation.agents, self.running_extra_ms(), &t, |id| {
                    Box::new(cx.listener(move |_, _: &gpui::ClickEvent, _, cx| cx.emit(ConversationEvent::OpenAgent(id.clone()))))
                }))
                .into_any_element(),
            RowKind::Queued(qi) => match self.conversation.queued.get(qi) {
                Some(q) => self.render_queued(qi, q.id.clone(), &q.text, &t, cx),
                None => div().into_any_element(),
            },
            RowKind::Permission => match self.conversation.pending.first() {
                Some(p) => {
                    let more = self.conversation.pending.len() - 1;
                    let card = if p.question && !p.questions.is_empty() {
                        self.render_question(ix, p.clone(), more, &t, window, cx)
                    } else {
                        self.render_permission(p.clone(), more, &t, cx)
                    };
                    div().pl(px(GUTTER)).child(card).into_any_element()
                }
                None => div().into_any_element(),
            },
            RowKind::End => div().h(px(2.)).into_any_element(),
        };
        // A row that just arrived rises a few pixels into place as it fades in.
        let arriving = row_identity(&self.conversation, row.kind)
            .and_then(|id| self.born.get(&id))
            .map(|at| at.elapsed().as_secs_f32() / motion::SETTLE.as_secs_f32())
            .filter(|p| *p < 1.)
            .map(motion::ease_out);
        if arriving.is_some() {
            window.request_animation_frame();
        }
        div()
            .id(ElementId::NamedInteger("row".into(), ix as u64))
            .w_full()
            .flex()
            .justify_center()
            .pt(px(self.top_gap(ix)))
            .child(
                div()
                    .w_full()
                    .max_w(px(760.))
                    .px(px(28.))
                    .when_some(arriving, |d, p| {
                        d.relative().top(px(motion::travel::RISE * (1. - p))).opacity(p)
                    })
                    .child(body),
            )
            .into_any_element()
    }

    /// The top of what is loaded when older turns are on disk. Reaching it
    /// pages them in by itself (as scrolling up does on the web); it is also a
    /// button, so it never depends on a scroll gesture.
    ///
    /// The list only draws rows in or near the viewport, so being drawn IS
    /// having been reached. Asking the list where it is scrolled would be
    /// wrong as well as redundant: this runs inside the list's own layout,
    /// which holds its state borrowed, and the query panics.
    fn render_older(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::calm();
        let loading = self.conversation.loading_older || self.older_asked;
        if !loading {
            self.older_asked = true;
            cx.spawn(async move |this, cx| {
                let _ = this.update(cx, |_, cx| cx.emit(ConversationEvent::LoadOlder));
            })
            .detach();
        }
        div()
            .flex()
            .justify_center()
            .child(
                div()
                    .id("older")
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(30.))
                    .px(px(12.))
                    .rounded(px(8.))
                    .text_size(px(13.))
                    .text_color(t.text3)
                    .when(!loading, |d| d.cursor_pointer().hover(|s| s.bg(theme::calm().sunk).text_color(theme::calm().text2)))
                    .when(loading, |d| d.child(spinner::Spinner::new("older-spin", t.line, t.text3)))
                    .child(if loading { "Loading earlier messages\u{2026}" } else { "Earlier messages" })
                    .on_click(cx.listener(|this, _, _, cx| {
                        if !this.conversation.loading_older && !this.older_asked {
                            this.older_asked = true;
                            cx.emit(ConversationEvent::LoadOlder);
                            cx.notify();
                        }
                    })),
            )
            .into_any_element()
    }

    fn render_block(&mut self, ix: usize, turn: usize, block: usize, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(tn) = self.conversation.turns.get(turn) else {
            return div().into_any_element();
        };
        let tkey = tn.key;
        let Some(b) = tn.blocks.get(block).cloned() else {
            return div().into_any_element();
        };
        match &b {
            Block::Text(s) => {
                let k = hash_of(|h| s.hash(h));
                let md = self.md.get(&k).cloned().unwrap_or_else(|| Arc::new(markdown::parse(s)));
                let pics = self.pic_renderer(&md, window, cx);
                let copy = self.copy_renderer(cx);
                let mcx = MdCx { scope: ix, sel: &self.sel, image: &pics, copy: &copy };
                markdown::render(&md, &mcx)
            }
            Block::Thinking(s) => thinking(s, &self.sel, ix, t),
            Block::Steps { summary, steps } => self.render_steps(ix, tkey, block, summary, steps, t, window, cx),
            Block::Diff(d) => self.render_diff(ix, d, t, cx),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_steps(
        &mut self,
        ix: usize,
        tkey: u64,
        block: usize,
        summary: &str,
        steps: &[Step],
        t: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let open = self.steps_open(tkey, block);
        let count = match steps.len() {
            1 => "1 step".to_string(),
            n => format!("{n} steps"),
        };
        let header = div()
            .id("steps-head")
            .flex()
            .items_center()
            .gap(px(8.))
            .h(px(30.))
            .pl(px(8.))
            .pr(px(10.))
            .ml(px(-8.))
            .rounded(px(8.))
            .text_size(px(13.5))
            .text_color(t.text2)
            .cursor_pointer()
            .hover(|s| s.bg(theme::calm().sunk))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_steps(ix, tkey, block, cx)))
            .child(parts::icon_stack(steps, t))
            .child(div().text_color(t.text).font_weight(FontWeight::MEDIUM).child(SharedString::from(summary.to_string())))
            .child(div().text_color(t.text3).child(count))
            .child(ic(if open { "caret-down" } else { "caret-right" }, 14., t.text3));
        let mut rows: Vec<AnyElement> = Vec::new();
        if open {
            for (si, s) in steps.iter().enumerate() {
                let k = (tkey, block, si);
                let step_open = self.open_step.contains(&k);
                rows.push(
                    parts::step_row(s, step_open, t)
                        .id(ElementId::NamedInteger("step".into(), si as u64))
                        .px(px(6.))
                        .ml(px(-6.))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .hover(|st| st.bg(theme::calm().sunk))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            Self::toggle_in(&mut this.open_step, k);
                            this.list.remeasure_items(ix..ix + 1);
                            cx.notify();
                        }))
                        .into_any_element(),
                );
                if step_open {
                    rows.push(self.render_step_detail(ix, k, si, s, t, window, cx));
                }
            }
        }
        div()
            .flex()
            .flex_col()
            .items_start()
            .child(header)
            .when(open, |d| {
                d.child(
                    div()
                        .w_full()
                        .mt(px(6.))
                        .ml(px(3.))
                        .pl(px(17.))
                        .border_l_2()
                        .border_color(t.line)
                        .flex()
                        .flex_col()
                        .children(rows),
                )
            })
            .into_any_element()
    }

    /// An opened step: what it asked for, then what came back.
    #[allow(clippy::too_many_arguments)]
    fn render_step_detail(
        &mut self,
        ix: usize,
        k: (u64, usize, usize),
        si: usize,
        s: &Step,
        t: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let base = 1000 + si * 10;
        let body = tools::body(&s.body, &self.sel, (ix, base), t);
        let output: AnyElement = match &s.output {
            Some(out) => self.render_output(ix, k, base + 5, out, t, window, cx),
            None if self.conversation.running => div()
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(12.5))
                .text_color(t.text3)
                .child(spinner::Spinner::new(ElementId::NamedInteger("step-spin".into(), si as u64), t.run_soft, t.run))
                .child(if s.tool == "Agent" || s.tool == "Task" {
                    "Working in the background \u{2014} this can finish after the turn ends."
                } else {
                    "Running\u{2026}"
                })
                .into_any_element(),
            None => div().text_size(px(12.5)).text_color(t.text3).child("No output was recorded.").into_any_element(),
        };
        div()
            .w_full()
            .pt(px(4.))
            .pb(px(12.))
            .pl(px(25.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .children(body)
            .child(output)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_output(
        &mut self,
        ix: usize,
        k: (u64, usize, usize),
        key: usize,
        out: &StepOutput,
        t: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let lines: Vec<&str> = if out.text.is_empty() { Vec::new() } else { out.text.split('\n').collect() };
        let full = self.full_output.contains(&k);
        let clamped = !full && lines.len() > tools::OUTPUT_LINES;
        let shown = if clamped { lines[..tools::OUTPUT_LINES].join("\n") } else { out.text.clone() };
        let mut col = div().w_full().flex().flex_col().gap(px(6.)).child(tools::output_bar(out, lines.len(), t));
        if let Some(path) = &out.image {
            col = col.child(self.picture(path, path, true, window, cx));
        } else if out.text.trim().is_empty() {
            col = col.child(div().font_family(theme::MONO).text_size(px(12.)).text_color(t.text3).child("(no output)"));
        } else {
            col = col.child(if out.is_error {
                div()
                    .w_full()
                    .rounded(px(8.))
                    .bg(rgb(parts::DEL_BG))
                    .px(px(12.))
                    .py(px(8.))
                    .font_family(theme::MONO)
                    .text_size(px(12.5))
                    .line_height(px(19.))
                    .text_color(rgb(parts::DEL_T))
                    .child(markdown::selectable_text(&self.sel, (ix, key), shown, None))
                    .into_any_element()
            } else {
                tools::mono_box(&self.sel, (ix, key), None, &shown, t)
            });
            if lines.len() > tools::OUTPUT_LINES {
                let label = if clamped { format!("Show {} more lines", lines.len() - tools::OUTPUT_LINES) } else { "Collapse".into() };
                col = col.child(
                    div()
                        .id(ElementId::NamedInteger("more".into(), key as u64))
                        .text_size(px(12.5))
                        .text_color(t.run)
                        .cursor_pointer()
                        .hover(|s| s.opacity(0.8))
                        .child(label)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            Self::toggle_in(&mut this.full_output, k);
                            this.list.remeasure_items(ix..ix + 1);
                            cx.notify();
                        })),
                );
            }
        }
        if out.truncated {
            col = col.child(div().text_size(px(12.)).text_color(t.text3).child("output truncated"));
        }
        col.into_any_element()
    }

    fn render_diff(&mut self, ix: usize, d: &FileDiff, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let copy_text: String = d
            .lines
            .iter()
            .map(|l| {
                let m = match l.kind {
                    crate::model::DiffKind::Added => '+',
                    crate::model::DiffKind::Removed => '-',
                    crate::model::DiffKind::Context => ' ',
                };
                format!("{m}{}\n", l.text)
            })
            .collect();
        let copy_id = format!("diff-copy-{ix}");
        let copied = self.just_copied(&copy_id);
        let button = |id: &'static str, name: &'static str, tip_color: gpui::Rgba| {
            div()
                .id(id)
                .size(px(28.))
                .rounded(px(8.))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|s| s.bg(theme::calm().sunk))
                .child(parts::ic_answer(name, 16., tip_color))
        };
        let diff = Arc::new(d.clone());
        let open_diff = diff.clone();
        let header = parts::file_header(d, t)
            .child(button("copy", if copied { "check" } else { "copy" }, if copied { t.ok } else { t.text2 }).on_click(cx.listener(
                move |this, _, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copy_text.clone()));
                    this.mark_copied(copy_id.clone(), cx);
                },
            )))
            .child(button("open", "arrows-out", t.text2).on_click(cx.listener(move |this, _, _, cx| {
                this.sheet = Some(Sheet::File(open_diff.clone()));
                cx.notify();
            })));
        let more = d.lines.len().saturating_sub(INLINE_DIFF);
        div()
            .border_1()
            .border_color(t.line)
            .rounded(px(12.))
            .overflow_hidden()
            .bg(t.canvas)
            .child(header)
            .child(div().id("diff-body").overflow_x_scroll().child(tools::diff_lines(&d.lines, INLINE_DIFF, t)))
            .when(more > 0, |el| {
                el.child(
                    div()
                        .id("diff-more")
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .h(px(34.))
                        .px(px(14.))
                        .border_t_1()
                        .border_color(t.line)
                        .bg(t.box_bg)
                        .text_size(px(12.5))
                        .text_color(t.text2)
                        .cursor_pointer()
                        .hover(|s| s.text_color(theme::calm().text))
                        .child(format!("{more} more line{} \u{b7} Open the whole change", if more == 1 { "" } else { "s" }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.sheet = Some(Sheet::File(diff.clone()));
                            cx.notify();
                        })),
                )
            })
            .into_any_element()
    }

    /// The footer under a finished reply (the web's TurnFooter): its numbers,
    /// Copy, Revert (or Undo revert), and what the token numbers mean.
    fn render_footer(&mut self, ix: usize, ti: usize, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(turn) = self.conversation.turns.get(ti) else { return div().into_any_element() };
        let Some(f) = turn.footer.clone() else { return div().into_any_element() };
        let (tkey, seq) = (turn.key, turn.seq);
        let copy_id = format!("reply-{tkey}");
        let copied = self.just_copied(&copy_id);
        let small = |id: SharedString, icon: &'static str, label: String, color: gpui::Rgba| {
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(5.))
                .h(px(26.))
                .px(px(7.))
                .rounded(px(7.))
                .text_size(px(12.5))
                .text_color(color)
                .cursor_pointer()
                .hover(|s| s.bg(theme::calm().sunk).text_color(theme::calm().text))
                .child(parts::ic_answer(icon, 13., color))
                .child(label)
        };
        let mut row = div().flex().items_center().gap(px(4.)).ml(px(-7.));
        if !f.meta.is_empty() {
            row = row.child(
                div().px(px(7.)).font_family(theme::MONO).text_size(px(12.)).text_color(t.text3).child(SharedString::from(f.meta.clone())),
            );
        }
        if !f.reply.is_empty() {
            let reply = f.reply.clone();
            row = row.child(
                small(
                    format!("fcopy-{tkey}").into(),
                    if copied { "check" } else { "copy" },
                    if copied { "Copied".into() } else { "Copy".into() },
                    if copied { t.ok } else { t.text3 },
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(reply.clone()));
                    this.mark_copied(copy_id.clone(), cx);
                })),
            );
        }
        let mut panel: Option<AnyElement> = None;
        if let Some(seq) = seq {
            if let Some(safety) = self.reverted.get(&seq).cloned() {
                let busy = self.revert.as_ref().is_some_and(|r| r.seq == seq && r.busy);
                row = row.child(
                    small(format!("undo-{tkey}").into(), "arrow-counter-clockwise", if busy { "Undoing\u{2026}".into() } else { "Undo revert".into() }, t.text3)
                        .on_click(cx.listener(move |this, _, _, cx| this.undo_revert(seq, safety.clone(), cx))),
                );
            } else if self.checkpoints.contains(&seq) {
                let done = self.revert_done.is_some_and(|(s, at)| s == seq && at.elapsed() < Duration::from_millis(2400));
                row = row.child(
                    small(
                        format!("revert-{tkey}").into(),
                        if done { "check" } else { "arrow-counter-clockwise" },
                        if done { "Reverted".into() } else { "Revert".into() },
                        if done { t.ok } else { t.text3 },
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.ask_revert(ix, seq, cx))),
                );
                if self.revert.as_ref().is_some_and(|r| r.seq == seq) {
                    panel = Some(self.render_revert(ix, t, cx));
                }
            }
        }
        if f.new_tokens > 0 || f.cached_tokens > 0 || f.output_tokens > 0 {
            row = row.child(
                div()
                    .id(SharedString::from(format!("explain-{tkey}")))
                    .size(px(24.))
                    .rounded(px(7.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::calm().sunk))
                    .child(ic("info", 14., t.text3))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.explain = if this.explain == Some(tkey) { None } else { Some(tkey) };
                        this.list.remeasure_items(ix..ix + 1);
                        cx.notify();
                    })),
            );
            if self.explain == Some(tkey) && panel.is_none() {
                panel = Some(explain_panel(&f, t));
            }
        }
        div().flex().flex_col().gap(px(8.)).child(row).children(panel).into_any_element()
    }

    fn ask_revert(&mut self, ix: usize, seq: u64, cx: &mut Context<Self>) {
        if self.revert.as_ref().is_some_and(|r| r.seq == seq) {
            self.revert = None;
            self.list.remeasure_items(ix..ix + 1);
            cx.notify();
            return;
        }
        let (Some(server), Some(id)) = (self.conversation.server.clone(), self.conversation.id.clone()) else { return };
        self.revert = Some(RevertAsk { seq, preview: None, busy: false });
        self.remeasure_kind(|k| matches!(k, RowKind::Footer(_)));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { crate::api::Client::new(&server).revert_preview(&id, seq) }).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(r) = this.revert.as_mut().filter(|r| r.seq == seq) {
                    r.preview = Some(res);
                }
                this.remeasure_kind(|k| matches!(k, RowKind::Footer(_)));
                cx.notify();
            });
        })
        .detach();
    }

    fn confirm_revert(&mut self, cx: &mut Context<Self>) {
        let (Some(server), Some(id)) = (self.conversation.server.clone(), self.conversation.id.clone()) else { return };
        let Some(r) = self.revert.as_mut().filter(|r| !r.busy) else { return };
        r.busy = true;
        let seq = r.seq;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { crate::api::Client::new(&server).revert(&id, seq, None) }).await;
            let _ = this.update(cx, |this, cx| {
                match res {
                    Ok(done) => {
                        this.revert = None;
                        this.reverted.insert(seq, done.safety_ref);
                        this.revert_done = Some((seq, Instant::now()));
                    }
                    Err(e) => {
                        if let Some(r) = this.revert.as_mut() {
                            r.busy = false;
                            r.preview = Some(Err(e));
                        }
                    }
                }
                this.remeasure_kind(|k| matches!(k, RowKind::Footer(_)));
                cx.notify();
            });
        })
        .detach();
    }

    fn undo_revert(&mut self, seq: u64, safety: String, cx: &mut Context<Self>) {
        let (Some(server), Some(id)) = (self.conversation.server.clone(), self.conversation.id.clone()) else { return };
        self.revert = Some(RevertAsk { seq, preview: None, busy: true });
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { crate::api::Client::new(&server).revert(&id, seq, Some(&safety)) }).await;
            let _ = this.update(cx, |this, cx| {
                this.revert = None;
                match res {
                    Ok(_) => {
                        this.reverted.remove(&seq);
                    }
                    Err(e) => cx.emit(ConversationEvent::Error("Could not undo the revert".into(), Some(e.to_string()))),
                }
                this.remeasure_kind(|k| matches!(k, RowKind::Footer(_)));
                cx.notify();
            });
        })
        .detach();
    }

    /// The question a revert asks before it acts, answered by git: a revert
    /// resets the whole repository, so the turn's own file list understates it.
    fn render_revert(&mut self, ix: usize, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(r) = self.revert.as_ref() else { return div().into_any_element() };
        let panel = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(14.))
            .max_w(px(560.))
            .rounded(px(12.))
            .border_1()
            .border_color(t.line)
            .bg(t.box_bg)
            .text_size(px(13.))
            .line_height(px(19.))
            .text_color(t.text2);
        let button = |id: &'static str, label: &'static str, primary: bool| {
            div()
                .id(id)
                .h(px(30.))
                .px(px(13.))
                .rounded(px(9.))
                .flex()
                .items_center()
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .cursor_pointer()
                .when(primary, |d| d.bg(t.del).text_color(rgb(0xffffff)).hover(|s| s.opacity(0.9)))
                .when(!primary, |d| d.border_1().border_color(t.line_strong).text_color(t.text).hover(|s| s.bg(theme::calm().sunk)))
                .child(label)
        };
        match &r.preview {
            None => panel
                .child(div().flex().items_center().gap(px(8.)).child(spinner::Spinner::new("rv-spin", t.line, t.text3)).child("Asking git what this would change\u{2026}"))
                .into_any_element(),
            Some(Err(e)) => panel
                .child(div().text_color(t.del).child(SharedString::from(e.clone())))
                .child(div().flex().child(button("rv-close", "Close", false).on_click(cx.listener(move |this, _, _, cx| {
                    this.revert = None;
                    this.list.remeasure_items(ix..ix + 1);
                    cx.notify();
                }))))
                .into_any_element(),
            Some(Ok(p)) if p.changed.is_empty() && p.removed.is_empty() => panel
                .child("Nothing to undo: the repository already matches how it was before this turn.")
                .child(div().flex().child(button("rv-close", "Close", false).on_click(cx.listener(move |this, _, _, cx| {
                    this.revert = None;
                    this.list.remeasure_items(ix..ix + 1);
                    cx.notify();
                }))))
                .into_any_element(),
            Some(Ok(p)) => {
                let busy = r.busy;
                let rows = p.changed.iter().take(12).map(|c| {
                    div()
                        .flex()
                        .gap(px(8.))
                        .font_family(theme::MONO)
                        .text_size(px(12.))
                        .child(
                            div()
                                .w(px(14.))
                                .text_color(match c.status.as_str() {
                                    "A" => t.del,
                                    "D" => t.ok,
                                    _ => t.ask,
                                })
                                .child(SharedString::from(c.status.clone())),
                        )
                        .child(div().text_color(t.text).child(SharedString::from(c.path.clone())))
                });
                panel
                    .child(div().text_size(px(14.)).font_weight(FontWeight::MEDIUM).text_color(t.text).child("Restore the repository to before this turn?"))
                    .children(rows)
                    .when(p.changed.len() > 12, |d| {
                        d.child(div().font_family(theme::MONO).text_size(px(12.)).child(format!("+{} more", p.changed.len() - 12)))
                    })
                    .when(!p.removed.is_empty(), |d| {
                        let n = p.removed.len();
                        let names = p.removed.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
                        let extra = if n > 3 { format!(", +{} more", n - 3) } else { String::new() };
                        d.child(div().text_color(t.ask).child(SharedString::from(format!(
                            "{n} untracked {} will be deleted: {names}{extra}",
                            if n == 1 { "file" } else { "files" }
                        ))))
                    })
                    .child("This resets the whole repository, so anything changed after this turn goes too, including edits you made yourself. The conversation is untouched.")
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.))
                            .child(button("rv-cancel", "Cancel", false).on_click(cx.listener(move |this, _, _, cx| {
                                this.revert = None;
                                this.list.remeasure_items(ix..ix + 1);
                                cx.notify();
                            })))
                            .child(
                                button("rv-go", if busy { "Reverting\u{2026}" } else { "Revert" }, true)
                                    .on_click(cx.listener(|this, _, _, cx| this.confirm_revert(cx))),
                            ),
                    )
                    .into_any_element()
            }
        }
    }

    fn render_queued(&self, qi: usize, id: Id, text: &str, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let edit_id = id.clone();
        let action = |eid: ElementId, name: &'static str| {
            div()
                .id(eid)
                .size(px(22.))
                .rounded(px(6.))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|s| s.bg(theme::calm().sunk))
                .child(ic(name, 16., t.text2))
        };
        div()
            .flex()
            .flex_col()
            .items_end()
            .gap(px(6.))
            .child(
                div()
                    .max_w(px(560.))
                    .border(px(1.5))
                    .border_dashed()
                    .border_color(rgb(parts::QUEUED_LINE))
                    .rounded(px(16.))
                    .px(px(16.))
                    .py(px(10.))
                    .text_size(px(15.))
                    .line_height(px(24.))
                    .text_color(t.text2)
                    .child(SharedString::from(text.to_string())),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(12.5))
                    .text_color(t.text3)
                    .child(ic("hourglass-medium", 14., t.text3))
                    .child("Queued \u{b7} sends when this turn ends")
                    .child(
                        div()
                            .flex()
                            .gap(px(2.))
                            .ml(px(4.))
                            .child(action(ElementId::NamedInteger("q-edit".into(), qi as u64), "pencil-simple").on_click(
                                cx.listener(move |_, _, _, cx| cx.emit(ConversationEvent::EditQueued(edit_id.clone()))),
                            ))
                            .child(
                                action(ElementId::NamedInteger("q-remove".into(), qi as u64), "x")
                                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(ConversationEvent::RemoveQueued(id.clone())))),
                            ),
                    ),
            )
            .into_any_element()
    }

    /// The ask as a card in the chat, where the agent stopped: what it wants
    /// to do, and the three answers the web gives (deny, allow, always allow).
    fn render_permission(&self, p: PermissionAsk, more: usize, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let answer = |id: Id, allow: bool, always: bool| {
            cx.listener(move |_, _, _, cx| cx.emit(ConversationEvent::Answer { id: id.clone(), allow, always }))
        };
        let head = ask_head(if p.question { "Claude has a question" } else { "Needs you" }, (!p.question).then(|| p.tool.clone()), more, t);
        let actions = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .when(!p.question, |d| {
                d.child(
                    div()
                        .id("perm-always")
                        .flex_1()
                        .cursor_pointer()
                        .text_size(px(13.))
                        .text_color(t.text2)
                        .hover(|s| s.text_color(theme::calm().text))
                        .child(SharedString::from(format!("Always allow {} this session", p.tool)))
                        .on_click(answer(p.id.clone(), true, true)),
                )
            })
            .when(p.question, |d| d.child(div().flex_1()))
            .child(ask_button("perm-deny", "Deny", false, t).on_click(answer(p.id.clone(), false, false)))
            .child(ask_button("perm-allow", "Allow", true, t).on_click(answer(p.id.clone(), true, false)));
        ask_card()
            .child(head)
            .child(div().text_size(px(15.)).line_height(px(22.)).text_color(t.text).child(SharedString::from(p.title.clone())))
            .when_some(p.detail.clone(), |d, detail| {
                d.child(
                    div()
                        .px(px(12.))
                        .py(px(9.))
                        .rounded(px(10.))
                        .bg(t.box_bg)
                        .border_1()
                        .border_color(rgb(ASK_LINE))
                        .font_family(theme::MONO)
                        .text_size(px(12.5))
                        .line_height(px(19.))
                        .text_color(t.text)
                        .child(SharedString::from(detail)),
                )
            })
            .child(actions)
            .into_any_element()
    }

    /// Copy buttons inside rendered markdown (code blocks).
    fn copy_renderer(&self, cx: &mut Context<Self>) -> impl Fn(ElementId, String) -> AnyElement + 'static {
        let weak = cx.entity().downgrade();
        let copied = self.copied.clone();
        move |id: ElementId, text: String| {
            let key = format!("{id:?}");
            let done = copied.as_ref().is_some_and(|(c, at)| *c == key && at.elapsed() < Duration::from_millis(1200));
            let t = theme::calm();
            let weak = weak.clone();
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(5.))
                .h(px(24.))
                .px(px(8.))
                .rounded(px(7.))
                .text_size(px(12.))
                .text_color(if done { t.ok } else { t.text3 })
                .cursor_pointer()
                .hover(|s| s.bg(theme::calm().line).text_color(theme::calm().text))
                .child(parts::ic_answer(if done { "check" } else { "copy" }, 13., if done { t.ok } else { t.text3 }))
                .child(if done { "Copied" } else { "Copy" })
                .on_click(move |_, _, cx: &mut App| {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                    let key = key.clone();
                    let _ = weak.update(cx, |this, cx| this.mark_copied(key, cx));
                })
                .into_any_element()
        }
    }

    /// Pictures inside rendered markdown, loaded through the session.
    fn pic_renderer(&mut self, blocks: &[MdBlock], window: &mut Window, cx: &mut Context<Self>) -> impl Fn(&str, &str) -> AnyElement + 'static {
        // The reply's pictures are drawn first (that needs the view); the
        // closure the markdown renderer calls only hands them over.
        let frames: Rc<RefCell<HashMap<String, AnyElement>>> = Rc::default();
        for (src, alt) in media::image_srcs(blocks) {
            let el = self.picture(&src, if alt.is_empty() { &src } else { &alt }, false, window, cx);
            frames.borrow_mut().insert(src, el);
        }
        move |src: &str, _alt: &str| frames.borrow_mut().remove(src).unwrap_or_else(|| div().into_any_element())
    }

    /// A picture in the conversation: loading, drawn (click for full size,
    /// with Save), or a frame that says why it could not be shown.
    fn picture(&mut self, src: &str, caption: &str, tool: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (server, id) = (self.conversation.server.clone(), self.conversation.id.clone());
        let state = self.pics.get(src, server, id, cx);
        let t = theme::calm();
        let name = media::file_name(src);
        let open = cx.listener({
            let src = src.to_string();
            let name = name.clone();
            move |this, _, _, cx| {
                this.sheet = Some(Sheet::Image { src: src.clone(), name: name.clone() });
                cx.notify();
            }
        });
        media::frame(&state, src, caption, &name, tool, &t, window, cx, open)
    }

    fn save_image(&mut self, src: String, name: String, cx: &mut Context<Self>) {
        let Some(bytes) = self.pics.bytes(&src) else { return };
        let dir = media::downloads_dir();
        let prompt = cx.prompt_for_new_path(&dir, Some(&name));
        cx.spawn(async move |this, cx| {
            let chosen = prompt.await;
            // No dialog on this system (a headless box, no portal): save to
            // Downloads rather than do nothing.
            let path = match chosen {
                Ok(Ok(Some(p))) => p,
                Ok(Ok(None)) => return,
                _ => media::free_path(&dir, &name),
            };
            let res = cx.background_spawn({
                let path = path.clone();
                async move { std::fs::create_dir_all(path.parent().unwrap_or(&dir)).and_then(|_| std::fs::write(&path, &bytes[..])) }
            })
            .await;
            let _ = this.update(cx, |_, cx| match res {
                Ok(()) => cx.emit(ConversationEvent::Notice("Saved".into(), Some(path.display().to_string()))),
                Err(e) => cx.emit(ConversationEvent::Error(format!("Could not save {name}"), Some(e.to_string()))),
            });
        })
        .detach();
    }

    fn copy_selection(&mut self, _: &CopySelection, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self.sel.borrow().text() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn on_mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let mut sel = self.sel.borrow_mut();
        match sel.hit_exact(ev.position) {
            Some((key, ix)) => {
                if ev.modifiers.shift && sel.anchor.is_some() {
                    sel.focus = Some((key, ix));
                } else if ev.click_count == 2 {
                    let (s, e) = sel.word_at(key, ix).unwrap_or((ix, ix));
                    sel.anchor = Some((key, s));
                    sel.focus = Some((key, e));
                } else if ev.click_count >= 3 {
                    let len = sel.len_of(key);
                    sel.anchor = Some((key, 0));
                    sel.focus = Some((key, len));
                } else {
                    sel.anchor = Some((key, ix));
                    sel.focus = Some((key, ix));
                }
                sel.dragging = ev.click_count == 1;
                drop(sel);
                window.focus(&self.focus_handle(cx), cx);
            }
            None => {
                if !sel.is_empty() {
                    sel.clear();
                }
            }
        }
        cx.notify();
    }

    fn on_mouse_move(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let mut sel = self.sel.borrow_mut();
        if !sel.dragging || !ev.dragging() {
            sel.dragging = false;
            return;
        }
        if let Some(hit) = sel.hit(ev.position)
            && sel.focus != Some(hit)
        {
            sel.focus = Some(hit);
            drop(sel);
            cx.notify();
        }
    }

    fn on_mouse_up(&mut self, _: &gpui::MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.sel.borrow_mut().dragging = false;
    }

    fn render_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = theme::calm();
        let sheet = self.sheet.as_ref()?;
        let close = |id: &'static str| {
            div()
                .id(id)
                .size(px(30.))
                .rounded(px(8.))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|s| s.bg(theme::calm().sunk))
                .child(ic("x", 16., theme::calm().text2))
        };
        let (title, body, extra): (AnyElement, AnyElement, Option<AnyElement>) = match sheet {
            Sheet::File(d) => {
                let d = d.clone();
                let lines = Arc::new(d.lines.clone());
                let copy_text: String = d
                    .lines
                    .iter()
                    .map(|l| {
                        let m = match l.kind {
                            crate::model::DiffKind::Added => '+',
                            crate::model::DiffKind::Removed => '-',
                            crate::model::DiffKind::Context => ' ',
                        };
                        format!("{m}{}\n", l.text)
                    })
                    .collect();
                let copied = self.just_copied("sheet-copy");
                let n = lines.len();
                let body = uniform_list("sheet-lines", n, move |range, _window, _cx| {
                    let t = theme::calm();
                    range.map(|i| tools::diff_rows(&lines[i..i + 1], 1, &t)).collect::<Vec<_>>()
                })
                .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
                .flex_1()
                .into_any_element();
                let copy = div()
                    .id("sheet-copy")
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .h(px(30.))
                    .px(px(10.))
                    .rounded(px(8.))
                    .text_size(px(13.))
                    .text_color(if copied { t.ok } else { t.text2 })
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::calm().sunk))
                    .child(ic(if copied { "check" } else { "copy" }, 15., if copied { t.ok } else { t.text2 }))
                    .child(if copied { "Copied" } else { "Copy diff" })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copy_text.clone()));
                        this.mark_copied("sheet-copy".into(), cx);
                    }))
                    .into_any_element();
                (
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .min_w_0()
                        .child(ic("pencil-simple-line", 16., t.text2))
                        .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().font_family(theme::MONO).text_size(px(13.)).text_color(t.text).child(SharedString::from(d.path.clone())))
                        .child(div().flex_none().text_size(px(12.5)).text_color(t.ok).font_weight(FontWeight::MEDIUM).child(format!("+{}", d.added)))
                        .child(div().flex_none().text_size(px(12.5)).text_color(t.del).child(format!("\u{2212}{}", d.removed)))
                        .into_any_element(),
                    body,
                    Some(copy),
                )
            }
            Sheet::Image { src, name } => {
                let (src, name) = (src.clone(), name.clone());
                let (server, id) = (self.conversation.server.clone(), self.conversation.id.clone());
                let state = self.pics.get(&src, server, id, cx);
                let body = media::full(&state, window, cx);
                let save = div()
                    .id("sheet-save")
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .h(px(30.))
                    .px(px(10.))
                    .rounded(px(8.))
                    .text_size(px(13.))
                    .text_color(t.text2)
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::calm().sunk))
                    .child(ic("download-simple", 15., t.text2))
                    .child("Save")
                    .on_click(cx.listener({
                        let (src, name) = (src.clone(), name.clone());
                        move |this, _, _, cx| this.save_image(src.clone(), name.clone(), cx)
                    }))
                    .into_any_element();
                (
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .min_w_0()
                        .child(ic("image", 16., t.text2))
                        .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().font_family(theme::MONO).text_size(px(13.)).text_color(t.text).child(SharedString::from(src)))
                        .into_any_element(),
                    body,
                    Some(save),
                )
            }
        };
        Some(
            div()
                .id("sheet")
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(gpui::hsla(40. / 360., 0.15, 0.12, 0.28))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.sheet = None;
                    cx.notify();
                }))
                .child(
                    div()
                        .id("sheet-panel")
                        .w(px(980.))
                        .max_w(gpui::relative(0.92))
                        .h(gpui::relative(0.88))
                        .flex()
                        .flex_col()
                        .rounded(px(14.))
                        .border_1()
                        .border_color(t.line)
                        .bg(t.box_bg)
                        .shadow_lg()
                        .overflow_hidden()
                        // A click inside the panel is not a click on the scrim.
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .h(px(48.))
                                .pl(px(16.))
                                .pr(px(8.))
                                .border_b_1()
                                .border_color(t.line)
                                .child(div().flex_1().min_w_0().child(title))
                                .children(extra)
                                .child(close("sheet-close").on_click(cx.listener(|this, _, _, cx| {
                                    this.sheet = None;
                                    cx.notify();
                                }))),
                        )
                        .child(div().flex_1().min_h_0().flex().flex_col().bg(t.canvas).child(body)),
                )
                .into_any_element(),
        )
    }
}

/// The ask's warm amber wash and edge, quieter than the status colour itself.
const ASK_BG: u32 = 0xfdf3e6;
const ASK_LINE: u32 = 0xf1d6b0;

fn ask_card() -> gpui::Div {
    div().flex().flex_col().gap(px(10.)).p(px(16.)).rounded(px(16.)).bg(rgb(ASK_BG)).border_1().border_color(rgb(ASK_LINE))
}

fn ask_head(label: &'static str, tool: Option<String>, more: usize, t: &Theme) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .text_size(px(12.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(t.ask)
        .child(ic("shield-warning-fill", 15., t.ask))
        .child(label)
        .when_some(tool, |d, tool| {
            d.child(div().font_weight(FontWeight::NORMAL).text_color(t.text3).font_family(theme::MONO).child(SharedString::from(tool)))
        })
        .when(more > 0, |d| {
            d.child(div().ml_auto().font_weight(FontWeight::NORMAL).text_color(t.text3).child(SharedString::from(format!("+{more} more"))))
        })
}

fn ask_button(id: impl Into<ElementId>, label: impl Into<SharedString>, primary: bool, t: &Theme) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .h(px(32.))
        .px(px(14.))
        .rounded(px(10.))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .text_size(px(13.5))
        .font_weight(FontWeight::MEDIUM)
        .when(primary, |d| d.bg(t.accent).text_color(rgb(0xffffff)).hover(|s| s.opacity(0.9)))
        .when(!primary, |d| d.bg(t.box_bg).border_1().border_color(t.line_strong).text_color(t.text).hover(|s| s.bg(theme::calm().sunk)))
        .child(label.into())
}

/// What the token numbers mean (the web footer's info popover).
fn explain_panel(f: &TurnFooter, t: &Theme) -> AnyElement {
    let row = |k: &'static str, v: i64| {
        div()
            .flex()
            .justify_between()
            .child(div().child(k))
            .child(div().font_family(theme::MONO).child(crate::api::chat::format_tokens(v)))
    };
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .p(px(12.))
        .max_w(px(360.))
        .rounded(px(10.))
        .border_1()
        .border_color(t.line)
        .bg(t.box_bg)
        .text_size(px(12.5))
        .line_height(px(18.))
        .text_color(t.text2)
        .child(row("New", f.new_tokens))
        .child(row("Cached", f.cached_tokens))
        .child(row("Output", f.output_tokens))
        .child(div().pt(px(4.)).text_color(t.text3).child(
            "Claude re-sends the whole conversation on every tool call, so a long turn reads the same context many times over. Those re-reads are cached and cost a fraction of new input, which is why the cached number runs far ahead of the price.",
        ))
        .into_any_element()
}

/// The model's reasoning: quiet mono, beneath what it says.
fn thinking(text: &str, sel: &SelHandle, row: usize, t: &Theme) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .pl(px(12.))
        .border_l_2()
        .border_color(t.line)
        .child(div().flex().items_center().gap(px(6.)).text_size(px(12.)).text_color(t.text3).child(ic("brain", 13., t.text3)).child("Thinking"))
        .child(
            div()
                .font_family(theme::MONO)
                .text_size(px(12.5))
                .line_height(px(19.))
                .text_color(t.text3)
                .child(markdown::selectable_text(sel, (row, 900), text.to_string(), None)),
        )
        .into_any_element()
}

/// A reply row: the avatar column (or its empty space) and the content.
fn with_gutter(avatar: bool, el: AnyElement, t: &Theme) -> AnyElement {
    div()
        .flex()
        .gap(px(14.))
        .child(if avatar { parts::avatar(t) } else { div().flex_none().w(px(28.)).into_any_element() })
        .child(div().flex_1().min_w_0().child(el))
        .into_any_element()
}

impl Focusable for ConversationView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.focus.get_or_init(|| cx.focus_handle()).clone()
    }
}

impl Render for ConversationView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        bind_keys(cx);
        let t = theme::calm();
        self.sel.borrow_mut().begin_frame();
        // The pill appears once the reader has scrolled away from the newest.
        let away = self.list.is_scrolled_to_end() == Some(false);
        let sheet = self.render_sheet(window, cx);
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .text_color(t.text)
            .font_family(theme::SANS)
            .key_context(CONTEXT)
            .track_focus(&self.focus_handle(cx))
            .on_action(cx.listener(Self::copy_selection))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .child(list(self.list.clone(), cx.processor(|this, ix, window, cx| this.render_row(ix, window, cx))).flex_1().w_full())
            .when(away, |d| {
                d.child(
                    div().absolute().bottom(px(14.)).left_0().right_0().flex().justify_center().child(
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
