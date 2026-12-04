// Renders a crate::model::Conversation in the Calm design: the user's bubble,
// markdown replies in Newsreader, folded tool steps, diff cards, the live
// activity line, running agents as a card in the chat, queued messages as
// dashed bubbles.
//
// The log is a GPUI `list`: rows are measured lazily and only the visible ones
// (plus overdraw) are rendered, so a long session costs what one screen costs.
// It is bottom-aligned, which pins it to the newest message while you are at
// the end and leaves it where it is once you scroll up.

pub mod markdown;
mod parts;
pub mod spinner;

use crate::model::{Block, Conversation, Id, PermissionAsk};
use crate::theme::{self, Theme};
use gpui::{
    AnyElement, ClipboardItem, Context, ElementId, EventEmitter, FontWeight, IntoElement, ListAlignment, ListState,
    Pixels, Render, SharedString, Window, div, list, prelude::*, px, rgb,
};
use markdown::MdBlock;
use parts::{GUTTER, ic};
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::time::Instant;

pub enum ConversationEvent {
    EditQueued(Id),
    RemoveQueued(Id),
    /// The open icon on a file card: the path as the diff names it.
    OpenFile(String),
    /// An answer to a permission ask; `always` allows that tool for the session.
    Answer { id: Id, allow: bool, always: bool },
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum RowKind {
    User(usize),
    Block { turn: usize, block: usize, first: bool },
    /// `avatar` when the running turn has no reply blocks yet.
    Live { avatar: bool },
    Agents,
    Queued(usize),
    /// The oldest ask waiting for you; the rest are counted on its card.
    Permission,
    End,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Row {
    kind: RowKind,
    /// A hash of everything that can change the row's height. Rows whose
    /// signature is unchanged keep their measurement across updates.
    sig: u64,
}

pub struct ConversationView {
    conversation: Conversation,
    rows: Vec<Row>,
    list: ListState,
    md: HashMap<u64, Arc<Vec<MdBlock>>>,
    /// Step groups the reader opened, by (turn, block).
    open_steps: HashSet<(usize, usize)>,
    all_steps_open: bool,
    /// When the current conversation arrived, so running clocks can tick
    /// between updates.
    received: Instant,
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
                (s.kind as u8, &s.verb, &s.target, &s.note, s.ok).hash(h);
            }
        }
        Block::Diff(d) => {
            2u8.hash(h);
            (&d.path, d.added, d.removed).hash(h);
            for l in &d.lines {
                (l.kind as u8, l.number, &l.text).hash(h);
            }
        }
    }
}

fn build_rows(c: &Conversation) -> Vec<Row> {
    let mut rows = Vec::new();
    let row = |kind: RowKind, f: &dyn Fn(&mut DefaultHasher)| Row {
        kind,
        sig: hash_of(|h| {
            kind.hash(h);
            f(h);
        }),
    };
    for (ti, turn) in c.turns.iter().enumerate() {
        if let Some(u) = &turn.user {
            rows.push(row(RowKind::User(ti), &|h| (&u.text, &u.attachments).hash(h)));
        }
        for (bi, b) in turn.blocks.iter().enumerate() {
            rows.push(row(RowKind::Block { turn: ti, block: bi, first: bi == 0 }, &|h| block_sig(b, h)));
        }
    }
    if let Some(live) = &c.live {
        let avatar = c.turns.last().is_none_or(|t| t.blocks.is_empty());
        rows.push(row(RowKind::Live { avatar }, &|h| live.label.hash(h)));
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
            received: Instant::now(),
        };
        this.refresh_markdown();
        this
    }

    pub fn set_conversation(&mut self, conversation: Conversation, cx: &mut Context<Self>) {
        let same_session = conversation.id == self.conversation.id;
        // A new turn is somebody pressing Send: show it, even if they had
        // scrolled up to read something older.
        let new_turn = conversation.turns.len() > self.conversation.turns.len();
        let rows = build_rows(&conversation);
        self.conversation = conversation;
        self.received = Instant::now();
        if !same_session {
            self.open_steps.clear();
            self.rows = rows;
            self.list.reset(self.rows.len());
        } else {
            // Splice only the rows that changed, so a streaming reply
            // remeasures one row and the reader's scroll position holds.
            let old = &self.rows;
            let prefix = old.iter().zip(&rows).take_while(|(a, b)| a == b).count();
            let max_suffix = old.len().min(rows.len()) - prefix;
            let suffix = old.iter().rev().zip(rows.iter().rev()).take(max_suffix).take_while(|(a, b)| a == b).count();
            if prefix != old.len() || prefix != rows.len() {
                self.list.splice(prefix..old.len() - suffix, rows.len() - suffix - prefix);
            }
            self.rows = rows;
            if new_turn {
                self.list.scroll_to_end();
            }
        }
        self.refresh_markdown();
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

    fn steps_open(&self, turn: usize, block: usize) -> bool {
        self.all_steps_open != self.open_steps.contains(&(turn, block))
    }

    fn toggle_steps(&mut self, row: usize, turn: usize, block: usize, cx: &mut Context<Self>) {
        if !self.open_steps.remove(&(turn, block)) {
            self.open_steps.insert((turn, block));
        }
        self.list.remeasure_items(row..row + 1);
        cx.notify();
    }

    fn running_extra_ms(&self) -> u64 {
        if self.conversation.running { self.received.elapsed().as_millis() as u64 } else { 0 }
    }

    fn top_gap(&self, ix: usize) -> f32 {
        if ix == 0 {
            return 18.;
        }
        match self.rows[ix].kind {
            RowKind::Block { first: false, .. } | RowKind::Live { avatar: false } => 14.,
            RowKind::End => 0.,
            _ => 20.,
        }
    }

    fn render_row(&mut self, ix: usize, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::calm();
        let Some(row) = self.rows.get(ix).copied() else {
            return div().into_any_element();
        };
        let body: AnyElement = match row.kind {
            RowKind::User(ti) => match self.conversation.turns.get(ti).and_then(|t| t.user.as_ref()) {
                Some(u) => parts::user_bubble(u, &t),
                None => div().into_any_element(),
            },
            RowKind::Block { turn, block, first } => {
                let el = self.render_block(ix, turn, block, &t, cx);
                with_gutter(first, el, &t)
            }
            RowKind::Live { avatar } => match &self.conversation.live {
                Some(live) => {
                    let ms = live.elapsed_ms + self.running_extra_ms();
                    with_gutter(avatar, parts::live_line(&live.label, ms, &t), &t)
                }
                None => div().into_any_element(),
            },
            RowKind::Agents => div()
                .pl(px(GUTTER))
                .child(parts::agents_card(&self.conversation.agents, self.running_extra_ms(), &t))
                .into_any_element(),
            RowKind::Queued(qi) => match self.conversation.queued.get(qi) {
                Some(q) => self.render_queued(qi, q.id.clone(), &q.text, &t, cx),
                None => div().into_any_element(),
            },
            RowKind::Permission => match self.conversation.pending.first() {
                Some(p) => {
                    let more = self.conversation.pending.len() - 1;
                    div().pl(px(GUTTER)).child(self.render_permission(p.clone(), more, &t, cx)).into_any_element()
                }
                None => div().into_any_element(),
            },
            RowKind::End => div().h(px(2.)).into_any_element(),
        };
        div()
            .id(ElementId::NamedInteger("row".into(), ix as u64))
            .w_full()
            .flex()
            .justify_center()
            .pt(px(self.top_gap(ix)))
            .child(div().w_full().max_w(px(760.)).px(px(28.)).child(body))
            .into_any_element()
    }

    fn render_block(&self, ix: usize, turn: usize, block: usize, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(b) = self.conversation.turns.get(turn).and_then(|tn| tn.blocks.get(block)) else {
            return div().into_any_element();
        };
        match b {
            Block::Text(s) => {
                let k = hash_of(|h| s.hash(h));
                match self.md.get(&k) {
                    Some(md) => markdown::render(md, ix),
                    None => markdown::render(&markdown::parse(s), ix),
                }
            }
            Block::Steps { summary, steps } => {
                let open = self.steps_open(turn, block);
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
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_steps(ix, turn, block, cx)))
                    .child(parts::icon_stack(steps, t))
                    .child(div().text_color(t.text).font_weight(FontWeight::MEDIUM).child(SharedString::from(summary.clone())))
                    .child(div().text_color(t.text3).child(count))
                    .child(ic(if open { "caret-down" } else { "caret-right" }, 14., t.text3));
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
                                .children(steps.iter().map(|s| parts::step_row(s, t))),
                        )
                    })
                    .into_any_element()
            }
            Block::Diff(d) => {
                let path = d.path.clone();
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
                let button = |id: &'static str, name: &'static str| {
                    div()
                        .id(id)
                        .size(px(28.))
                        .rounded(px(8.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(theme::calm().sunk))
                        .child(ic(name, 16., t.text2))
                };
                let header = parts::file_header(d, t)
                    .child(button("copy", "copy").on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copy_text.clone()));
                    }))
                    .child(button("open", "arrow-square-out").on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(ConversationEvent::OpenFile(path.clone()));
                    })));
                div()
                    .border_1()
                    .border_color(t.line)
                    .rounded(px(12.))
                    .overflow_hidden()
                    .bg(t.canvas)
                    .child(header)
                    .child(div().id("diff-body").overflow_x_scroll().child(parts::diff_body(d, t)))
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
}

impl ConversationView {
    /// The ask as a card in the chat, where the agent stopped: what it wants
    /// to do, and the three answers the web gives (deny, allow, always allow).
    /// A multiple-choice question has no allow/deny; until it can be answered
    /// here it says where to answer it, and can be skipped.
    fn render_permission(&self, p: PermissionAsk, more: usize, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let button = |id: &'static str, label: &'static str, primary: bool| {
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
                .when(!primary, |d| {
                    d.bg(t.box_bg).border_1().border_color(t.line_strong).text_color(t.text).hover(|s| s.bg(theme::calm().sunk))
                })
                .child(label)
        };
        let answer = |id: Id, allow: bool, always: bool| {
            cx.listener(move |_, _, _, cx| cx.emit(ConversationEvent::Answer { id: id.clone(), allow, always }))
        };
        let head = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(px(12.5))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(t.ask)
            .child(ic("shield-warning-fill", 15., t.ask))
            .child(if p.question { "Claude has a question" } else { "Needs you" })
            .when(!p.question, |d| {
                d.child(div().font_weight(FontWeight::NORMAL).text_color(t.text3).font_family(theme::MONO).child(SharedString::from(p.tool.clone())))
            })
            .when(more > 0, |d| d.child(div().ml_auto().font_weight(FontWeight::NORMAL).text_color(t.text3).child(SharedString::from(format!("+{more} more")))));
        let actions = if p.question {
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(div().flex_1().text_size(px(13.)).text_color(t.text2).child("Answer it in the kunai web app for now."))
                .child(button("perm-skip", "Skip", false).on_click(answer(p.id.clone(), false, false)))
        } else {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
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
                .child(button("perm-deny", "Deny", false).on_click(answer(p.id.clone(), false, false)))
                .child(button("perm-allow", "Allow", true).on_click(answer(p.id.clone(), true, false)))
        };
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .p(px(16.))
            .rounded(px(16.))
            .bg(rgb(ASK_BG))
            .border_1()
            .border_color(rgb(ASK_LINE))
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
}

/// The ask's warm amber wash and edge, quieter than the status colour itself.
const ASK_BG: u32 = 0xfdf3e6;
const ASK_LINE: u32 = 0xf1d6b0;

/// A reply row: the avatar column (or its empty space) and the content.
fn with_gutter(avatar: bool, el: AnyElement, t: &Theme) -> AnyElement {
    div()
        .flex()
        .gap(px(14.))
        .child(if avatar { parts::avatar(t) } else { div().flex_none().w(px(28.)).into_any_element() })
        .child(div().flex_1().min_w_0().child(el))
        .into_any_element()
}

impl Render for ConversationView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .text_color(t.text)
            .font_family(theme::SANS)
            .child(list(self.list.clone(), cx.processor(|this, ix, window, cx| this.render_row(ix, window, cx))).flex_1().w_full())
    }
}
