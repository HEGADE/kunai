// One session's live state, rebuilt from its event stream, and its mapping into
// the view model.
//
// `ChatState::apply` mirrors ChatConnection.apply in web/src/lib/chat.svelte.ts
// case by case, so the desktop app and the web app read the same stream the
// same way. `conversation()` turns it into a crate::model::Conversation; that
// is the only place wire shapes meet view shapes.

use super::wire::{AgentInfo, AppBlock, AppEvent, Attachment, Elsewhere, LoopStatus, ProjectInfo};
use crate::model::{
    AgentRun, Block, Conversation, DiffKind, DiffLine, Divider, FileChip, FileDiff, Id, LiveActivity, LoopRun, PermissionAsk,
    Question, QuestionOption, Queued, Step, StepBody, StepKind, StepOutput, Todo, Turn, TurnFooter,
};
use serde_json::Value;
use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Instant;
use turns::{TurnCache, finish_turn};

mod turns;
pub mod delegate;

/// What a finished turn reported on its `result` frame. The cost is already
/// this turn's own (the server takes the difference of the running total).
#[derive(Clone, Debug, Default)]
struct TurnStats {
    duration_ms: Option<u64>,
    new_tokens: i64,
    cached_tokens: i64,
    output_tokens: i64,
    cost_usd: f64,
}

#[derive(Clone, Debug)]
enum Item {
    User { key: u64, text: String, attachments: Vec<Attachment>, seq: u64 },
    Assistant { key: u64, blocks: Vec<AppBlock>, stats: Option<TurnStats> },
    /// The conversation above was summarised.
    Compact { key: u64, pre: i64, post: i64, trigger: String },
    /// A moment in a loop's life: started, another lap, or the end.
    Loop { key: u64, status: LoopStatus },
    Project { key: u64, info: ProjectInfo },
}

#[derive(Clone, Debug)]
struct ToolResult {
    content: String,
    is_error: bool,
    truncated: bool,
}

#[derive(Clone, Debug)]
struct BoardEntry {
    info: AgentInfo,
    received: Instant,
    /// When this device saw it finish. An agent already finished when first
    /// seen gets none and is never shown, so reopening a session cannot flash
    /// work that ended long ago (the web's `doneAt = 0`).
    done_at: Option<Instant>,
}

#[derive(Debug)]
struct PendingAsk {
    request_id: String,
    tool: String,
    title: String,
    detail: Option<String>,
    questions: Vec<Question>,
}

/// The short thing to show under an ask: the command for a shell call, the
/// path for a file tool, else the first string field, cut to one screen line.
fn ask_detail(input: Option<&Value>) -> Option<String> {
    let obj = input?.as_object()?;
    let pick = ["command", "file_path", "path", "url", "pattern", "query"]
        .iter()
        .find_map(|k| obj.get(*k).and_then(Value::as_str))
        .or_else(|| obj.values().find_map(Value::as_str))?;
    let line = pick.trim();
    if line.is_empty() {
        return None;
    }
    Some(if line.chars().count() > 400 { format!("{}…", line.chars().take(400).collect::<String>()) } else { line.to_string() })
}

/// An AskUserQuestion's questions, as the web's QuestionForm reads them.
fn questions_of(input: Option<&Value>) -> Vec<Question> {
    let Some(qs) = input.and_then(|i| i.get("questions")).and_then(Value::as_array) else { return Vec::new() };
    qs.iter()
        .map(|q| Question {
            question: s(q, "question"),
            header: s(q, "header"),
            multi: q.get("multiSelect").and_then(Value::as_bool).unwrap_or(false),
            options: q
                .get("options")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|o| QuestionOption { label: s(o, "label"), description: s(o, "description") })
                .filter(|o| !o.label.is_empty())
                .collect(),
        })
        .filter(|q| !q.question.is_empty())
        .collect()
}

/// How long a finished agent stays in the card, as on the web (DONE_LINGER_MS).
const DONE_LINGER: std::time::Duration = std::time::Duration::from_secs(4);

/// Item keys: live items count up from here and paged-in older ones count
/// down from just below it, so a key never changes and never repeats.
const KEY_BASE: u64 = 1 << 40;

#[derive(Debug)]
pub struct ChatState {
    pub id: String,
    epoch: String,
    items: Vec<Item>,
    /// Counts changes to what the turns are built from (items, tool results),
    /// so the cache below knows when it is stale.
    version: u64,
    turn_cache: RefCell<Option<TurnCache>>,
    next_key: u64,
    older_key: u64,
    streaming: String,
    /// The model's reasoning for the reply in flight (the web's `thinking`).
    thinking: String,
    tool_results: HashMap<String, ToolResult>,
    agents: Vec<BoardEntry>,
    /// What each subagent did, by the Agent call that started it (its
    /// `parent_tool_use_id`): its own model calls, and the words it is writing.
    nested: HashMap<String, Vec<AppBlock>>,
    nested_stream: HashMap<String, String>,
    /// Each subagent's own context window at its newest model call.
    nested_ctx: HashMap<String, i64>,
    /// (queue id, text, files): a queued picture with no words is still a message.
    queued: Vec<(String, String, Vec<FileChip>)>,
    /// Queue ids handed to the running turn (Send now): the CLI holds them.
    steering: std::collections::HashSet<String>,
    pub state: String,
    /// Whether a state has actually been heard (hello or a state frame), as
    /// opposed to the seed.
    pub heard: bool,
    /// When the running turn began, unix ms. Seeded from the session list (the
    /// socket cannot know about a turn that began before it attached).
    pub turn_started_ms: Option<i64>,
    pub cwd: String,
    pub model: String,
    pub effort: String,
    /// The permission mode, as the server last reported it.
    pub mode: String,
    /// The account or provider the session runs on, as its own hello says. The
    /// session list says it too, but a cycle late: a poll fetched before an
    /// account switch and read after it put the old name back on the button.
    pub cli: String,
    /// Auto-failover is looking for an account with headroom.
    pub failover: bool,
    /// Why the last failover stopped without moving the session.
    pub failover_note: String,
    /// The account a switch waits to move the session to once its turn is
    /// over; empty when none waits. A move respawns the process, so a switch
    /// made mid-turn waits rather than cutting the work off.
    pub pending_cli: String,
    /// The conversation is also open in another `claude` process and the
    /// session is holding its prompts, with when that process was last active
    /// (unix ms, this device's clock; 0 when unknown). None when not held.
    pub elsewhere: Option<(Elsewhere, i64)>,
    pub title: String,
    pub context_tokens: i64,
    pub loop_status: Option<LoopStatus>,
    /// Tool calls waiting for an answer, oldest first.
    pending: Vec<PendingAsk>,
    pub error: Option<String>,
    /// Where the newest error's fix lives ("accounts"), or "".
    error_fix: String,
    /// Counts errors, so a view can tell a new one from one it already showed.
    error_seq: u64,
    /// The transcript offset older-than-loaded history begins before (hello's
    /// hist_before, then each page's `older`); 0 when the start is loaded.
    pub hist_before: i64,
    pub loading_older: bool,
    high_seq: u64,
    last_seq: u64,
    /// The backlog has fully arrived; until then the view is not repainted, so
    /// a long conversation appears in one paint instead of streaming in.
    pub ready: bool,
}

impl ChatState {
    pub fn new(id: &str) -> Self {
        ChatState {
            id: id.to_string(),
            epoch: String::new(),
            items: Vec::new(),
            version: 0,
            turn_cache: RefCell::new(None),
            next_key: KEY_BASE,
            older_key: KEY_BASE,
            streaming: String::new(),
            thinking: String::new(),
            tool_results: HashMap::new(),
            agents: Vec::new(),
            nested: HashMap::new(),
            nested_stream: HashMap::new(),
            nested_ctx: HashMap::new(),
            queued: Vec::new(),
            steering: Default::default(),
            state: "starting".into(),
            heard: false,
            turn_started_ms: None,
            cwd: String::new(),
            model: String::new(),
            effort: String::new(),
            mode: String::new(),
            cli: String::new(),
            failover: false,
            failover_note: String::new(),
            pending_cli: String::new(),
            elsewhere: None,
            title: String::new(),
            context_tokens: 0,
            loop_status: None,
            pending: Vec::new(),
            error: None,
            error_fix: String::new(),
            error_seq: 0,
            hist_before: 0,
            loading_older: false,
            high_seq: 0,
            last_seq: 0,
            ready: false,
        }
    }

    pub fn running(&self) -> bool {
        self.state == "running" || self.state == "awaiting_permission"
    }

    /// The server's title, else the first thing asked (a new session has no
    /// title until the CLI names it), else "New session".
    pub fn display_title(&self) -> String {
        if !self.title.trim().is_empty() {
            return self.title.trim().to_string();
        }
        let first = self.items.iter().find_map(|it| match it {
            Item::User { text, .. } => Some(text.lines().next().unwrap_or("").trim().to_string()),
            _ => None,
        });
        match first.filter(|f| !f.is_empty()) {
            Some(f) if f.chars().count() > 60 => f.chars().take(60).collect::<String>() + "\u{2026}",
            Some(f) => f,
            None => "New session".into(),
        }
    }

    /// Something on screen counts time: a running turn or a working agent.
    pub fn ticking(&self) -> bool {
        // A just-finished agent counts: something has to repaint to take it
        // out of the card once its linger is over, even with nothing running.
        self.running()
            || self.agents.iter().any(|a| a.info.running || a.done_at.is_some_and(|d| d.elapsed() < DONE_LINGER))
    }

    fn reset_for_new_process(&mut self) {
        self.items.clear();
        self.streaming.clear();
        self.thinking.clear();
        self.tool_results.clear();
        self.agents.clear();
        self.nested.clear();
        self.nested_stream.clear();
        self.nested_ctx.clear();
        self.queued.clear();
        self.steering.clear();
        self.pending.clear();
        self.error = None;
        self.last_seq = 0;
        self.ready = false;
    }

    fn key(&mut self) -> u64 {
        self.next_key += 1;
        self.next_key
    }

    fn add_pending(&mut self, ev: AppEvent) {
        if ev.request_id.is_empty() || self.pending.iter().any(|p| p.request_id == ev.request_id) {
            return;
        }
        // A question's title is the question; its options are not a command to show.
        let question = ev.input.as_ref().and_then(|i| i.pointer("/questions/0/question")).and_then(|q| q.as_str());
        let (title, detail) = match question {
            Some(q) => (q.trim().to_string(), None),
            None => (ev.perm_title, ask_detail(ev.input.as_ref())),
        };
        self.pending.push(PendingAsk {
            tool: if ev.tool_name.is_empty() { "tool".into() } else { ev.tool_name },
            questions: questions_of(ev.input.as_ref()),
            detail,
            title,
            request_id: ev.request_id,
        });
    }

    /// Clears an answered ask at once (the server confirms with permission_resolved).
    pub fn resolve_pending(&mut self, request_id: &str) {
        self.pending.retain(|p| p.request_id != request_id);
    }

    /// The text of a queued prompt, so it can be taken back for editing.
    pub fn queued_text(&self, queue_id: &str) -> Option<String> {
        self.queued.iter().find(|(id, _, _)| id == queue_id).map(|(_, text, _)| text.clone())
    }

    /// Optimistically drop a queued prompt, as the web does on cancel.
    pub fn remove_queued(&mut self, queue_id: &str) {
        self.queued.retain(|(id, _, _)| id != queue_id);
        self.steering.remove(queue_id);
    }

    fn set_tool_result(&mut self, ev: &AppEvent) {
        if !ev.tool_use_id.is_empty() {
            self.tool_results.insert(
                ev.tool_use_id.clone(),
                ToolResult { content: ev.content.clone(), is_error: ev.is_error, truncated: ev.truncated },
            );
        }
    }

    /// Puts a page of older turns (GET .../history?before=N) in front of what
    /// is loaded, the way the web's loadOlder does, and moves the cursor on.
    /// Returns how many items it added.
    pub fn prepend_older(&mut self, events: Vec<AppEvent>, older: i64) -> usize {
        let mut page: Vec<Item> = Vec::new();
        for ev in events {
            if ev.t == "tool_result" {
                self.set_tool_result(&ev);
                continue;
            }
            if let Some(it) = self.item_from(ev, 0) {
                page.push(it);
            }
        }
        // Keys count down, oldest lowest, so the page reads in order.
        let n = page.len() as u64;
        for (i, it) in page.iter_mut().enumerate() {
            let k = self.older_key - n + i as u64;
            match it {
                Item::User { key, .. }
                | Item::Assistant { key, .. }
                | Item::Compact { key, .. }
                | Item::Loop { key, .. }
                | Item::Project { key, .. } => *key = k,
            }
        }
        self.older_key -= n;
        self.version += 1;
        let added = page.len();
        page.append(&mut self.items);
        self.items = page;
        self.hist_before = older.max(0);
        self.loading_older = false;
        added
    }

    /// A seeded or paged history event as a log item; None for what is not one.
    fn item_from(&mut self, ev: AppEvent, key: u64) -> Option<Item> {
        Some(match ev.t.as_str() {
            "user" => Item::User { key, text: ev.text, attachments: ev.attachments, seq: ev.seq },
            "assistant" if ev.parent_tool_use_id.is_empty() => Item::Assistant { key, blocks: ev.blocks, stats: None },
            "compact" => Item::Compact {
                key,
                pre: ev.pre_tokens,
                post: if ev.post_tokens != 0 { ev.post_tokens } else { ev.context_tokens },
                trigger: if ev.trigger.is_empty() { "manual".into() } else { ev.trigger },
            },
            "loop" => Item::Loop { key, status: ev.loop_? },
            "project" => Item::Project { key, info: ev.project? },
            _ => return None,
        })
    }

    /// Records the hold. The server measured `ago_ms` when it sent the event,
    /// so the moment of activity is placed on this device's clock by
    /// subtracting it from the time of receipt: a wrong clock on either side
    /// cannot skew "active 12s ago".
    fn set_elsewhere(&mut self, e: Option<Elsewhere>, now_ms: i64) {
        self.elsewhere = e.map(|e| {
            let at = if e.ago_ms > 0 { now_ms - e.ago_ms } else { 0 };
            (e, at)
        });
    }

    pub fn apply(&mut self, ev: AppEvent, now_ms: i64) {
        if ev.seq != 0 {
            self.last_seq = self.last_seq.max(ev.seq);
        }
        // Only these leave the items and tool results alone, and they are the
        // frequent ones: a token, a thought, an agent's progress.
        if !matches!(ev.t.as_str(), "delta" | "thinking" | "agents") {
            self.version += 1;
        }
        match ev.t.as_str() {
            "hello" => {
                if !ev.epoch.is_empty() && !self.epoch.is_empty() && ev.epoch != self.epoch {
                    self.reset_for_new_process();
                }
                if !ev.epoch.is_empty() {
                    self.epoch = ev.epoch.clone();
                }
                if !ev.cwd.is_empty() {
                    self.cwd = ev.cwd;
                }
                if !ev.model.is_empty() {
                    self.model = ev.model;
                }
                if !ev.title.is_empty() {
                    self.title = ev.title;
                }
                if !ev.state.is_empty() {
                    // The hello is the whole truth about the turn now: its real
                    // start, not the moment this socket attached (which read
                    // "Working 0:00" on every open).
                    self.turn_started_ms = if ev.state == "idle" {
                        None
                    } else {
                        (ev.turn_started_at > 0).then_some(ev.turn_started_at).or(self.turn_started_ms).or(Some(now_ms))
                    };
                    self.state = ev.state;
                    self.heard = true;
                }
                if !ev.effort.is_empty() {
                    self.effort = ev.effort;
                }
                if !ev.mode.is_empty() {
                    self.mode = ev.mode;
                }
                if !ev.cli.is_empty() {
                    self.cli = ev.cli;
                }
                // Assigned, not guarded: an attach mid-decision has to light the
                // line, and an attach after one has to clear it.
                self.failover = ev.failover_state == "deciding";
                if self.failover {
                    self.failover_note.clear();
                }
                self.pending_cli = ev.pending_cli.clone();
                // Assigned like the failover line: a hello is the whole truth,
                // so an attach after the hold was released clears the banner.
                self.set_elsewhere(ev.elsewhere.clone(), now_ms);
                if ev.context_tokens != 0 {
                    self.context_tokens = ev.context_tokens;
                }
                self.pending.clear();
                for p in ev.pending {
                    self.add_pending(p);
                }
                for q in ev.queued {
                    let chips = chips_of(&q.attachments);
                    self.add_queued(&q.queue_id, q.text, chips, q.steer);
                }
                if ev.loop_.is_some() {
                    self.loop_status = ev.loop_;
                }
                self.set_board(ev.agents);
                // Only a fresh attach says where older history starts; a
                // reconnect's hello must not undo pages already loaded.
                if self.items.is_empty() || self.hist_before == 0 {
                    self.hist_before = ev.hist_before;
                }
                self.high_seq = ev.high_seq;
                if self.high_seq == 0 || self.last_seq >= self.high_seq {
                    self.ready = true;
                }
            }
            "agents" => self.set_board(ev.agents),
            "user" => {
                let key = self.key();
                self.items.push(Item::User { key, text: ev.text, attachments: ev.attachments, seq: ev.seq });
            }
            "delta" => {
                // A subagent's tokens belong to its card, not the main answer.
                if ev.parent_tool_use_id.is_empty() {
                    self.streaming.push_str(&ev.text);
                } else {
                    self.nested_stream.entry(ev.parent_tool_use_id).or_default().push_str(&ev.text);
                }
            }
            "thinking" => {
                if ev.parent_tool_use_id.is_empty() {
                    self.thinking.push_str(&ev.text);
                }
            }
            "assistant" => {
                if !ev.parent_tool_use_id.is_empty() {
                    // A nested frame is the subagent's own model call: filed
                    // under the Agent call that started it, for its trace.
                    self.nested_stream.remove(&ev.parent_tool_use_id);
                    if ev.context_tokens > 0 {
                        self.nested_ctx.insert(ev.parent_tool_use_id.clone(), ev.context_tokens);
                    }
                    let at = ev.at;
                    self.nested.entry(ev.parent_tool_use_id).or_default().extend(ev.blocks.into_iter().map(|mut b| {
                        b.at = at;
                        b
                    }));
                    return self.check_ready();
                }
                let key = self.key();
                self.items.push(Item::Assistant { key, blocks: ev.blocks, stats: None });
                if self.ready && ev.context_tokens != 0 {
                    self.context_tokens = ev.context_tokens;
                }
                self.streaming.clear();
                self.thinking.clear();
            }
            "permission" => self.add_pending(ev),
            "permission_resolved" => self.resolve_pending(&ev.request_id),
            // A mode set anywhere (another device, a loop borrowing one) is broadcast.
            "mode" if !ev.mode.is_empty() => self.mode = ev.mode,
            "queued" => {
                let chips = chips_of(&ev.attachments);
                self.add_queued(&ev.queue_id, ev.text, chips, ev.steer)
            }
            "unqueued" => self.remove_queued(&ev.queue_id),
            "tool_result" => self.set_tool_result(&ev),
            "project" => {
                if let Some(info) = ev.project {
                    let key = self.key();
                    self.items.push(Item::Project { key, info });
                }
            }
            "loop" => {
                if let Some(l) = ev.loop_ {
                    let key = self.key();
                    // A seam is a lap recovered from a transcript: it marks the
                    // log but never drives the bar.
                    if l.state != "seam" {
                        self.loop_status = Some(l.clone());
                    }
                    self.items.push(Item::Loop { key, status: l });
                }
            }
            "compact" => {
                // A replayed compaction is history; only a live one may move the
                // meter, since hello already carries the true current size.
                if self.ready && ev.context_tokens != 0 {
                    self.context_tokens = ev.context_tokens;
                }
                let key = self.key();
                if let Some(it) = self.item_from(ev, key) {
                    self.items.push(it);
                }
            }
            "result" => {
                self.streaming.clear();
                self.thinking.clear();
                // Stamp the turn's last assistant message with what the turn
                // took; stop at the user message that opened it (a turn with
                // no reply has nothing to stamp).
                let stats = TurnStats {
                    duration_ms: (ev.duration_ms > 0).then_some(ev.duration_ms as u64),
                    new_tokens: ev.new_tokens,
                    cached_tokens: ev.cached_tokens,
                    output_tokens: ev.output_tokens,
                    cost_usd: ev.cost_usd,
                };
                for it in self.items.iter_mut().rev() {
                    match it {
                        Item::User { .. } => break,
                        Item::Assistant { stats: s, .. } => {
                            *s = Some(stats);
                            break;
                        }
                        _ => {}
                    }
                }
            }
            // A replayed state is history: the hello already said what the
            // session is doing now, and applying the backlog's idle and running
            // in turn flipped the sidebar and restarted the clock on every open.
            "state" if ev.seq != 0 && ev.seq <= self.high_seq => {}
            "state" => {
                if !ev.state.is_empty() {
                    self.set_state(ev.state, now_ms);
                }
            }
            "account_pending" => self.pending_cli = ev.pending_cli,
            "elsewhere" => self.set_elsewhere(ev.elsewhere, now_ms),
            "failover" => {
                self.failover = ev.failover_state == "deciding";
                if self.failover {
                    self.failover_note.clear();
                } else if !ev.message.is_empty() {
                    // A stand-down (moved by hand) carries no message, and
                    // inventing one would explain a thing the person just did.
                    self.failover_note = ev.message;
                }
            }
            "error" => {
                self.error = Some(if ev.message.is_empty() { "error".into() } else { ev.message });
                self.error_fix = ev.fix;
                self.error_seq += 1;
            }
            _ => {}
        }
        self.check_ready();
    }

    fn check_ready(&mut self) {
        if !self.ready && self.high_seq > 0 && self.last_seq >= self.high_seq {
            self.ready = true;
        }
    }

    fn set_state(&mut self, state: String, now_ms: i64) {
        // The clock belongs to the turn: awaiting_permission is the same turn
        // paused, so only idle clears it.
        // A turn that began before this socket attached keeps the start the
        // session list seeded; one that begins while watching starts now.
        let begins = self.heard && !self.running();
        if state == "running" && (begins || self.turn_started_ms.is_none()) {
            self.turn_started_ms = Some(now_ms);
        } else if state == "idle" {
            self.turn_started_ms = None;
        }
        self.state = state;
        self.heard = true;
    }

    fn set_board(&mut self, agents: Vec<AgentInfo>) {
        let now = Instant::now();
        let before = std::mem::take(&mut self.agents);
        self.agents = agents
            .into_iter()
            .map(|info| {
                let was = before.iter().find(|b| b.info.id == info.id);
                let done_at = match (info.running, was) {
                    (true, _) => None,
                    (false, Some(w)) if w.info.running => Some(now),
                    (false, Some(w)) => w.done_at,
                    (false, None) => None,
                };
                BoardEntry { info, received: now, done_at }
            })
            .collect();
    }

    fn add_queued(&mut self, id: &str, text: String, attachments: Vec<FileChip>, steer: bool) {
        if id.is_empty() {
            return;
        }
        // A queue id announced again carries news about it: Send now.
        if steer {
            self.steering.insert(id.to_string());
        } else {
            self.steering.remove(id);
        }
        if self.queued.iter().any(|(q, _, _)| q == id) {
            return;
        }
        self.queued.push((id.to_string(), text, attachments));
    }

    /// The right-side note for this session's sidebar row, when there is one
    /// the list alone cannot know ("4 of 20" for a loop).
    pub fn note(&self) -> Option<String> {
        let l = self.loop_status.as_ref()?;
        (l.state == "running" && l.max_iters > 0).then(|| format!("{} of {}", l.iteration, l.max_iters))
    }

    /// A non-Claude model behind a proxy: the CLI prices its tokens at
    /// Claude's rates, so a cost would be fiction and is not shown.
    fn is_provider(&self) -> bool {
        !self.model.is_empty() && model_family(&self.model).is_empty()
    }

    /// The view model for this session.
    pub fn conversation(&self, now_ms: i64, versions: &HashMap<String, String>) -> Conversation {
        crate::perf::count(crate::perf::Counter::BuildConversation);
        let running = self.running();
        let provider = self.is_provider();
        let (mut turns, mut tail, open) = {
            let mut cache = self.turn_cache.borrow_mut();
            if cache.as_ref().is_none_or(|c| c.version != self.version || c.provider != provider) {
                *cache = Some(self.build_turns(provider));
            }
            let c = cache.as_ref().expect("just built");
            (c.done.clone(), c.last.clone().into_iter().collect::<Vec<_>>(), c.open)
        };
        if !self.streaming.is_empty() {
            if !open {
                tail.push((Turn { key: self.next_key + 1, ..Default::default() }, Vec::new(), None));
            }
            push_text(&mut tail.last_mut().expect("just pushed").0.blocks, &self.streaming);
        }
        let last = (turns.len() + tail.len()).saturating_sub(1);
        for (mut turn, turn_edits, st) in tail {
            let in_flight = running && turns.len() == last;
            finish_turn(&mut turn, turn_edits, st, in_flight, provider);
            turns.push(turn);
        }

        let started = self.turn_started_ms;
        let elapsed = |now: i64| started.map(|s| (now - s).max(0) as u64).unwrap_or(0);
        let live = running.then(|| {
            let (label, settled, done) = self.live_label();
            let waiting = self.state == "awaiting_permission";
            LiveActivity { label, elapsed_ms: elapsed(now_ms), settled, done, waiting }
        });

        let agents = self
            .agents
            .iter()
            .filter(|e| e.info.running || e.done_at.is_some_and(|d| d.elapsed() < DONE_LINGER))
            .map(|e| AgentRun {
                id: e.info.id.as_str().into(),
                title: e.info.title.clone(),
                activity: e.info.activity.clone(),
                elapsed_ms: e.info.elapsed_ms.max(0) as u64
                    + if e.info.running { e.received.elapsed().as_millis() as u64 } else { 0 },
                running: e.info.running,
                tool_use_id: e.info.tool_use_id.as_str().into(),
                command: e.info.kind.is_empty(),
            })
            .collect();

        let window = context_window(&self.model);
        Conversation {
            id: Some(self.id.as_str().into()),
            title: self.display_title(),
            project: project_name(&self.cwd),
            turns,
            live,
            agents,
            queued: self
                .queued
                .iter()
                .map(|(id, text, files)| Queued {
                    id: Id::from(id.as_str()),
                    text: text.clone(),
                    attachments: files.clone(),
                    steer: self.steering.contains(id),
                })
                .collect(),
            pending: self
                .pending
                .iter()
                .map(|p| PermissionAsk {
                    id: Id::from(p.request_id.as_str()),
                    question: p.tool == "AskUserQuestion",
                    title: if p.title.is_empty() { format!("Claude wants to use {}", p.tool) } else { p.title.clone() },
                    tool: p.tool.clone(),
                    detail: p.detail.clone(),
                    questions: p.questions.clone(),
                })
                .collect(),
            running,
            model_label: model_label(&self.model, versions),
            effort_label: effort_label(&self.effort),
            context: (self.context_tokens > 0).then(|| (self.context_tokens as f32 / window as f32).clamp(0.0, 1.0)),
            context_tokens: self.context_tokens,
            context_window: window,
            thinking: (!self.thinking.trim().is_empty()).then(|| self.thinking.trim().to_string()),
            more_history: self.hist_before > 0,
            loading_older: self.loading_older,
            loop_run: self.loop_run(),
            error: self.error.clone().map(|e| (self.error_seq, e, self.error_fix.clone())),
            cwd: self.cwd.clone(),
            server: None,
            // The shell knows the account's brand; it fills this in.
            brand: Default::default(),
            failover: if self.failover {
                Some((true, "Out of quota \u{b7} finding an account with headroom\u{2026}".into()))
            } else if !self.pending_cli.is_empty() {
                Some((true, format!("Moves to {} once it finishes what it is doing", self.pending_cli)))
            } else {
                (!self.failover_note.is_empty()).then(|| (false, self.failover_note.clone()))
            },
        }
    }

    /// The loop bar while a loop runs (web/src/lib/loop.ts loopProgress).
    fn loop_run(&self) -> Option<LoopRun> {
        let l = self.loop_status.as_ref().filter(|l| l.state == "running")?;
        let clamp = |f: f64| f.clamp(0.0, 1.0);
        let iters = if l.max_iters > 0 { clamp(l.iteration as f64 / l.max_iters as f64) } else { 0.0 };
        let spend = if l.max_usd > 0.0 { clamp(l.spent_usd / l.max_usd) } else { 0.0 };
        // Two turns is the least that can imply a rate.
        let rate = if l.iteration >= 2 && l.spent_usd > 0.0 { l.spent_usd / l.iteration as f64 } else { 0.0 };
        let ends_at = if rate > 0.0 && l.max_usd > 0.0 { (l.max_usd / rate).floor() as i64 } else { 0 };
        let note = if ends_at > 0 && ends_at < l.max_iters {
            format!("At this rate the budget stops this near #{ends_at}.")
        } else if rate > 0.0 {
            format!("The budget holds. This runs all {} iterations.", l.max_iters)
        } else {
            String::new()
        };
        Some(LoopRun {
            iteration: l.iteration,
            max_iters: l.max_iters,
            spent_usd: l.spent_usd,
            max_usd: l.max_usd,
            frac: iters.max(spend) as f32,
            spend_binds: spend > iters,
            note,
            waiting: self.state == "awaiting_permission",
        })
    }

    /// The line under the reply while a turn runs: the most recent call of the
    /// running turn, whether or not it has come back (a Read answers in a
    /// blink, and naming it only while unanswered left the line on "Thinking"
    /// for the whole turn), whether it has, and how many came before.
    fn live_label(&self) -> (String, bool, usize) {
        if self.state == "awaiting_permission" {
            return (waiting_label(self.pending.first().map(|p| p.tool.as_str())).into(), false, 0);
        }
        let mut calls: Vec<&AppBlock> = Vec::new();
        for it in self.items.iter().rev() {
            match it {
                Item::User { .. } => break,
                Item::Assistant { blocks, .. } => {
                    for b in blocks.iter().rev().filter(|b| b.kind == "tool_use") {
                        calls.push(b);
                    }
                }
                _ => {}
            }
        }
        if let Some(b) = calls.first() {
            let settled = self.tool_results.contains_key(&b.id);
            let done = if settled { calls.len() } else { calls.len() - 1 };
            let input = b.input.clone().unwrap_or(Value::Null);
            let s = describe(&b.name, &input);
            let doing = if settled { s.verb } else { s.doing };
            return (format!("{doing} {}", s.target).trim().to_string(), settled, done);
        }
        (if self.streaming.is_empty() { "Thinking" } else { "Writing" }.into(), false, 0)
    }

    /// What the subagent started by Agent call `tool_use_id` did, for its
    /// trace; None once the agent is not on the board any more and nothing
    /// was recorded for it.
    pub fn agent_trace(&self, tool_use_id: &str) -> Option<crate::model::AgentTrace> {
        use crate::model::{AgentTrace, TraceRow, TraceStep};
        let entry = self.agents.iter().find(|e| e.info.tool_use_id == tool_use_id);
        let blocks = self.nested.get(tool_use_id);
        if entry.is_none() && blocks.is_none() {
            return None;
        }
        // Step times are measured on the server's clock at both ends: from
        // when the board first heard of the agent, or failing that (it has
        // left the board) from its first model call.
        let origin = entry
            .map(|e| e.info.started_at)
            .filter(|t| *t > 0)
            .or_else(|| blocks.and_then(|bs| bs.iter().map(|b| b.at).find(|t| *t > 0)))
            .unwrap_or(0);
        let rows = blocks
            .into_iter()
            .flatten()
            .filter_map(|b| match b.kind.as_str() {
                "tool_use" => {
                    let input = b.input.as_ref().unwrap_or(&Value::Null);
                    Some(TraceRow::Step(TraceStep {
                        step: self.step(&b.name, input, &b.id),
                        at_ms: (b.at > 0 && origin > 0).then(|| (b.at - origin).max(0) as u64),
                        description: s(input, "description"),
                        command: if b.name == "Bash" { s(input, "command") } else { String::new() },
                        path: ["file_path", "notebook_path"].iter().map(|k| s(input, k)).find(|p| !p.is_empty()).unwrap_or_default(),
                    }))
                }
                "text" if !b.text.trim().is_empty() => Some(TraceRow::Text(b.text.clone())),
                _ => None,
            })
            .collect();
        Some(AgentTrace {
            title: entry.map(|e| e.info.title.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| "Agent".into()),
            kind: entry.map(|e| e.info.kind.clone()).unwrap_or_default(),
            running: entry.is_some_and(|e| e.info.running),
            elapsed_ms: entry
                .map(|e| e.info.elapsed_ms.max(0) as u64 + if e.info.running { e.received.elapsed().as_millis() as u64 } else { 0 })
                .unwrap_or(0),
            rows,
            streaming: self.nested_stream.get(tool_use_id).cloned().unwrap_or_default(),
            context_tokens: self.nested_ctx.get(tool_use_id).copied().unwrap_or(0),
            tools: entry.map(|e| e.info.tools.max(0) as usize).unwrap_or(0),
        })
    }

    /// kunai's own render_chart call, once it has come back as drawn: the
    /// chart. Before its answer arrives, or when the server refused the spec
    /// (the model reads why and tries again), it is a step like any other.
    fn chart(&self, name: &str, input: &Value, id: &str) -> Option<std::sync::Arc<crate::ui::chart::Chart>> {
        if name != crate::ui::chart::spec::TOOL || self.tool_results.get(id).is_none_or(|r| r.is_error) {
            return None;
        }
        crate::ui::chart::Chart::from_input(id, input).map(std::sync::Arc::new)
    }

    /// kunai's delegate call: a card in the reply, in every state, since it is
    /// the way into the session doing the work.
    fn delegate(&self, name: &str, input: &Value, id: &str) -> Option<std::sync::Arc<crate::model::DelegateCard>> {
        if name != delegate::TOOL {
            return None;
        }
        let result = self.tool_results.get(id).map(|r| (r.content.as_str(), r.is_error));
        Some(std::sync::Arc::new(delegate::card(id, input, result)))
    }

    fn step(&self, name: &str, input: &Value, id: &str) -> Step {
        let d = describe(name, input);
        let result = self.tool_results.get(id);
        let ok = result.map(|r| !r.is_error);
        let note = match (d.kind, result) {
            (_, Some(r)) if r.is_error => Some("failed".to_string()),
            (StepKind::Edit, _) => d.note,
            (StepKind::Check, Some(_)) => Some("passed".to_string()),
            (StepKind::Read, Some(r)) if name == "Read" => {
                let n = strip_line_numbers(&r.content).lines().count();
                Some(if n == 1 { "1 line".into() } else { format!("{n} lines") })
            }
            _ => d.note,
        };
        let path = ["file_path", "notebook_path", "path"].iter().map(|k| s(input, k)).find(|p| !p.is_empty()).unwrap_or_default();
        Step {
            kind: d.kind,
            verb: d.verb.into(),
            target: d.target,
            note,
            ok: if matches!(d.kind, StepKind::Edit | StepKind::Check) { ok } else { ok.filter(|ok| !ok) },
            tool: name.to_string(),
            body: step_body(name, input),
            output: result.map(|r| {
                let text = strip_line_numbers(r.content.trim_end_matches('\n'));
                StepOutput {
                    image: (!r.is_error).then(|| image_result_path(&text, &path)).flatten(),
                    text: text.into(),
                    is_error: r.is_error,
                    truncated: r.truncated,
                }
            }),
        }
    }
}

/// A loop snapshot as its mark in the log (the web's LoopCard): iteration 0
/// is the start, a running loop past that is another lap, anything else the end.
fn loop_divider(l: &LoopStatus) -> Divider {
    if l.state == "seam" || (l.state == "running" && l.iteration > 0) {
        return Divider::LoopLap(l.iteration);
    }
    if l.state == "running" {
        let promise = if l.promise.is_empty() { String::new() } else { format!(", or \"{}\"", l.promise) };
        return Divider::LoopStarted {
            prompt: l.prompt.clone(),
            facts: format!("stops after {} iterations, {}{promise}", l.max_iters, usd(l.max_usd)),
        };
    }
    let title = match l.state.as_str() {
        "done" => "Finished",
        "exhausted" => "Reached a limit",
        "failed" => "Stopped on an error",
        "stopped" => "Stopped",
        _ => "Running",
    };
    Divider::LoopEnded {
        title: title.into(),
        ran: format!("{} of {} \u{b7} {}", l.iteration, l.max_iters, usd(l.spent_usd)),
        reason: l.reason.clone(),
    }
}

/// Money as the rest of the chrome shows data: exact, never prettier than true.
pub fn usd(n: f64) -> String {
    if n > 0.0 && n < 0.01 { "<$0.01".into() } else { format!("${n:.2}") }
}

/// The footer under a finished reply (the web's TurnFooter): its numbers, and
/// the reply itself for Copy.
fn footer(blocks: &[Block], st: Option<&TurnStats>, provider: bool) -> Option<TurnFooter> {
    // The answer is the prose after the last tool call, which is what is on
    // screen when you reach for Copy; a turn that ended on tool activity falls
    // back to everything it said, never what it ran.
    let last_tool = blocks.iter().rposition(|b| matches!(b, Block::Steps { .. }));
    let text_of = |bs: &[Block]| {
        bs.iter()
            .filter_map(|b| if let Block::Text(t) = b { Some(t.trim()) } else { None })
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n")
    };
    let answer = text_of(last_tool.map(|i| &blocks[i + 1..]).unwrap_or(blocks));
    let reply = if answer.is_empty() { text_of(blocks) } else { answer };
    let mut f = TurnFooter { reply, ..Default::default() };
    if let Some(st) = st {
        let parts = [
            st.duration_ms.map(format_duration).unwrap_or_default(),
            if st.new_tokens > 0 { format!("{} new", format_tokens(st.new_tokens)) } else { String::new() },
            if st.cached_tokens > 0 { format!("{} cached", format_tokens(st.cached_tokens)) } else { String::new() },
            if st.cost_usd > 0.0 && !provider { format_cost(st.cost_usd) } else { String::new() },
        ];
        f.meta = parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" \u{b7} ");
        f.new_tokens = st.new_tokens;
        f.cached_tokens = st.cached_tokens;
        f.output_tokens = st.output_tokens;
    }
    (!f.meta.is_empty() || !f.reply.is_empty()).then_some(f)
}

/// The web's formatDuration: "1.4s", "12s", "6m 43s".
pub fn format_duration(ms: u64) -> String {
    if ms == 0 {
        return String::new();
    }
    let total = ms as f64 / 1000.0;
    if total < 10.0 {
        return format!("{total:.1}s");
    }
    if total < 60.0 {
        return format!("{}s", total.round() as u64);
    }
    let m = (total / 60.0).floor() as u64;
    let s = (total % 60.0).round() as u64;
    if s > 0 { format!("{m}m {s}s") } else { format!("{m}m") }
}

/// The web's formatTokens (lib/format.ts): 940, 3.2k, 14k, 1.4M.
pub fn format_tokens(n: i64) -> String {
    if n <= 0 {
        return String::new();
    }
    if n < 1000 {
        return n.to_string();
    }
    if n < 1_000_000 {
        let k = n as f64 / 1000.0;
        return if n < 10_000 { format!("{k:.1}k") } else { format!("{k:.0}k") };
    }
    format!("{:.1}M", n as f64 / 1_000_000.0)
}

/// The context meter's tokens (lib/context.ts): 512, 27.9k, 432k, 1.0M.
pub fn format_context(n: i64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 100_000 {
        format!("{}k", (n as f64 / 1000.0).round() as i64)
    } else if n >= 1000 {
        format!("{:.1}k", n as f64 / 1000.0)
    } else {
        n.max(0).to_string()
    }
}

/// The web's formatCost: three decimals under a cent.
pub fn format_cost(usd: f64) -> String {
    if usd <= 0.0 {
        String::new()
    } else if usd < 0.01 {
        format!("${usd:.3}")
    } else {
        format!("${usd:.2}")
    }
}

/// The Read tool prefixes every line with `   12→`; shown as output, the
/// numbers read as content.
fn strip_line_numbers(text: &str) -> String {
    let lines: Vec<&str> = text.split('\n').collect();
    if lines.len() < 2 {
        return text.to_string();
    }
    fn num(l: &str) -> Option<&str> {
        let t = l.trim_start();
        let digits = t.chars().take_while(char::is_ascii_digit).count();
        (digits > 0 && t[digits..].starts_with('\u{2192}')).then(|| &t[digits + '\u{2192}'.len_utf8()..])
    }
    let marked = lines.iter().filter(|l| num(l).is_some()).count();
    if (marked as f64) < lines.len() as f64 * 0.8 {
        return text.to_string();
    }
    lines.iter().map(|l| num(l).unwrap_or(l)).collect::<Vec<_>>().join("\n")
}

/// The marker the server leaves where a tool's picture was (it mirrors
/// claude.ImageResultMarker).
pub const IMAGE_RESULT_MARKER: &str = "[image]";

/// The picture a tool result stands for: the marker says there was one and the
/// tool's own input says which file. Only extensions the file route serves.
pub fn image_result_path(content: &str, path: &str) -> Option<String> {
    (is_servable_image(path) && content.contains(IMAGE_RESULT_MARKER)).then(|| path.to_string())
}

/// Mirrors imageTypes in internal/server/sessionfile.go.
pub fn is_servable_image(path: &str) -> bool {
    let ext = path.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp" | "avif" | "bmp" | "ico")
}

/// What an opened step shows of the request, per tool (the web's ToolBody).
fn step_body(name: &str, i: &Value) -> StepBody {
    let field = |label: &str, key: &str| {
        let v = match i.get(key) {
            Some(Value::String(v)) => v.clone(),
            Some(Value::Number(n)) => n.to_string(),
            _ => String::new(),
        };
        (!v.is_empty()).then(|| (label.to_string(), v))
    };
    let fields = |fs: Vec<Option<(String, String)>>, quote: String| StepBody::Fields { fields: fs.into_iter().flatten().collect(), quote };
    match name {
        "Edit" => StepBody::Diff { path: s(i, "file_path"), lines: line_diff(&s(i, "old_string"), &s(i, "new_string")) },
        "MultiEdit" => StepBody::Diff {
            path: s(i, "file_path"),
            lines: i
                .get("edits")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .flat_map(|e| line_diff(&s(e, "old_string"), &s(e, "new_string")))
                .collect(),
        },
        "Write" => StepBody::Code { path: s(i, "file_path"), text: s(i, "content") },
        "Bash" => StepBody::Command { description: s(i, "description"), command: s(i, "command") },
        "Read" => {
            let range = i.get("offset").and_then(Value::as_i64).map(|off| match i.get("limit").and_then(Value::as_i64) {
                Some(lim) => format!("lines {off}\u{2013}{}", off + lim),
                None => format!("lines {off}\u{2013}end"),
            });
            fields(vec![field("Path", "file_path"), range.map(|r| ("Range".to_string(), r))], String::new())
        }
        "Grep" => fields(vec![field("Pattern", "pattern"), field("Path", "path"), field("Glob", "glob"), field("Mode", "output_mode")], String::new()),
        "Glob" => fields(vec![field("Pattern", "pattern"), field("Path", "path")], String::new()),
        "TodoWrite" => StepBody::Todos(
            i.get("todos")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|t| Todo { text: s(t, "content"), status: s(t, "status") })
                .collect(),
        ),
        "WebFetch" => fields(vec![field("URL", "url")], s(i, "prompt")),
        "WebSearch" => fields(vec![field("Query", "query")], String::new()),
        "Agent" | "Task" => fields(vec![field("Agent", "subagent_type"), field("Task", "description")], s(i, "prompt")),
        "Skill" => fields(vec![field("Skill", "skill"), field("Args", "args")], String::new()),
        "ToolSearch" => fields(vec![field("Query", "query"), field("Max", "max_results")], String::new()),
        "ExitPlanMode" => fields(vec![], s(i, "plan")),
        "AskUserQuestion" => {
            let qs = questions_of(Some(i));
            let rows = qs
                .iter()
                .map(|q| {
                    let opts = q.options.iter().map(|o| o.label.as_str()).collect::<Vec<_>>().join(" \u{b7} ");
                    Some((if q.header.is_empty() { "Question".to_string() } else { q.header.clone() }, format!("{}  {opts}", q.question)))
                })
                .collect();
            fields(rows, String::new())
        }
        _ => StepBody::Json(serde_json::to_string_pretty(i).unwrap_or_default()),
    }
}

fn push_text(blocks: &mut Vec<Block>, text: &str) {
    if let Some(Block::Text(prev)) = blocks.last_mut() {
        prev.push_str("\n\n");
        prev.push_str(text);
    } else {
        blocks.push(Block::Text(text.to_string()));
    }
}

struct Described {
    kind: StepKind,
    verb: &'static str,
    /// Present participle for the live line: "Reading".
    doing: &'static str,
    target: String,
    note: Option<String>,
}

/// What the live line says while the turn is stopped on you, by what is
/// actually pending: a question is answered, not approved.
fn waiting_label(tool: Option<&str>) -> &'static str {
    match tool {
        Some("AskUserQuestion") => "Waiting for your answer",
        Some(_) => "Waiting for your approval",
        None => "Waiting for you",
    }
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}

/// A tool call in a few words: what kind of step it is, the verb, and the path
/// or command it acted on.
fn describe(name: &str, input: &Value) -> Described {
    let d = |kind, verb, doing, target: String| Described { kind, verb, doing, target, note: None };
    match name {
        "Read" => d(StepKind::Read, "Read", "Reading", s(input, "file_path")),
        "Grep" => d(StepKind::Read, "Searched", "Searching", s(input, "pattern")),
        "Glob" => d(StepKind::Read, "Listed", "Listing", s(input, "pattern")),
        "LS" => d(StepKind::Read, "Listed", "Listing", s(input, "path")),
        "Bash" => {
            let cmd = first_line(&strip_cd(&s(input, "command")));
            if is_test(&cmd) {
                d(StepKind::Check, "Tested", "Testing", cmd)
            } else {
                d(StepKind::Run, "Ran", "Running", cmd)
            }
        }
        "Edit" | "MultiEdit" | "Write" => {
            let path = s(input, "file_path");
            let (added, removed) = file_diffs(&[(name.to_string(), input.clone())])
                .first()
                .map(|f| (f.added, f.removed))
                .unwrap_or((0, 0));
            let verb = if name == "Write" { "Wrote" } else { "Edited" };
            Described {
                kind: StepKind::Edit,
                verb,
                doing: if name == "Write" { "Writing" } else { "Editing" },
                target: path,
                note: Some(format!("+{added} \u{2212}{removed}")),
            }
        }
        "Task" | "Agent" => d(StepKind::Other, "Agent", "Delegating", s(input, "description")),
        "WebFetch" => d(StepKind::Other, "Fetched", "Fetching", s(input, "url")),
        "WebSearch" => d(StepKind::Other, "Searched", "Searching", s(input, "query")),
        "TodoWrite" => d(StepKind::Other, "Planned", "Planning", "todo list".into()),
        crate::ui::chart::spec::TOOL => d(StepKind::Other, "Charted", "Charting", s(input, "title")),
        delegate::TOOL => d(StepKind::Other, "Delegated to", "Delegating to", s(input, "account")),
        _ => {
            let target = input
                .as_object()
                .and_then(|o| o.values().find_map(|v| v.as_str().map(first_line)))
                .unwrap_or_default();
            Described { kind: StepKind::Other, verb: "Used", doing: "Using", target: format!("{name} {target}").trim().to_string(), note: None }
        }
    }
}

fn first_line(s: &str) -> String {
    let line = s.lines().next().unwrap_or("").trim();
    if line.chars().count() > 160 { line.chars().take(160).collect::<String>() + "\u{2026}" } else { line.to_string() }
}

/// Drops the agent's `cd <dir> &&` boilerplate, as the web's Bash line does.
pub(crate) fn strip_cd(cmd: &str) -> String {
    let t = cmd.trim_start();
    if let Some(rest) = t.strip_prefix("cd ")
        && let Some((_, after)) = rest.split_once("&&")
    {
        return after.trim_start().to_string();
    }
    t.to_string()
}

fn is_test(cmd: &str) -> bool {
    let c = cmd.trim_start();
    ["go test", "cargo test", "npm test", "npm run test", "pytest", "npx vitest", "npm run check", "cargo clippy"]
        .iter()
        .any(|p| c.starts_with(p))
}

/// One diff card per file a turn changed, from the tool inputs alone.
fn file_diffs(edits: &[(String, Value)]) -> Vec<FileDiff> {
    let mut out: Vec<FileDiff> = Vec::new();
    for (name, input) in edits {
        let path = s(input, "file_path");
        if path.is_empty() {
            continue;
        }
        let mut lines = Vec::new();
        match name.as_str() {
            "Edit" => lines.extend(line_diff(&s(input, "old_string"), &s(input, "new_string"))),
            "MultiEdit" => {
                for e in input.get("edits").and_then(Value::as_array).into_iter().flatten() {
                    lines.extend(line_diff(&s(e, "old_string"), &s(e, "new_string")));
                }
            }
            "Write" => {
                let content = s(input, "content");
                lines.extend(content.lines().enumerate().map(|(i, l)| DiffLine {
                    kind: DiffKind::Added,
                    number: Some(i as u32 + 1),
                    text: l.to_string(),
                }));
            }
            _ => continue,
        }
        let added = lines.iter().filter(|l| l.kind == DiffKind::Added).count() as u32;
        let removed = lines.iter().filter(|l| l.kind == DiffKind::Removed).count() as u32;
        match out.iter_mut().find(|f| f.path == path) {
            Some(f) => {
                f.added += added;
                f.removed += removed;
                f.lines.extend(lines);
            }
            None => out.push(FileDiff { path, added, removed, lines }),
        }
    }
    for f in &mut out {
        f.lines.truncate(MAX_DIFF_LINES);
    }
    out
}

/// Lines a file card keeps: enough for the whole change in the file sheet, a
/// bound so a generated file cannot cost unbounded memory.
const MAX_DIFF_LINES: usize = 5000;

/// A line diff by longest common subsequence; above a size where that gets
/// expensive it degrades to "all removed, then all added", which is still true.
fn line_diff(old: &str, new: &str) -> Vec<DiffLine> {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    let line = |kind, text: &str| DiffLine { kind, number: None, text: text.to_string() };
    if a.len() * b.len() > 250_000 {
        return a.iter().map(|l| line(DiffKind::Removed, l)).chain(b.iter().map(|l| line(DiffKind::Added, l))).collect();
    }
    let (n, m) = (a.len(), b.len());
    let mut lcs = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            lcs[i][j] = if a[i] == b[j] { lcs[i + 1][j + 1] + 1 } else { lcs[i + 1][j].max(lcs[i][j + 1]) };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::new();
    while i < n || j < m {
        if i < n && j < m && a[i] == b[j] {
            out.push(line(DiffKind::Context, a[i]));
            i += 1;
            j += 1;
        } else if j < m && (i == n || lcs[i][j + 1] > lcs[i + 1][j]) {
            out.push(line(DiffKind::Added, b[j]));
            j += 1;
        } else {
            out.push(line(DiffKind::Removed, a[i]));
            i += 1;
        }
    }
    out
}

pub fn fmt_duration(ms: u64) -> String {
    let secs = ms / 1000;
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m {}s", secs / 60, secs % 60)
    } else {
        format!("{}h {}m", secs / 3600, (secs % 3600) / 60)
    }
}

/// "1:42", the sidebar's and the top bar's turn clock.
pub fn clock(ms: i64) -> String {
    let secs = (ms.max(0) / 1000) as u64;
    if secs >= 3600 {
        format!("{}:{:02}:{:02}", secs / 3600, (secs % 3600) / 60, secs % 60)
    } else {
        format!("{}:{:02}", secs / 60, secs % 60)
    }
}

pub fn display_title(title: &str) -> String {
    let t = title.trim();
    if t.is_empty() { "New session".into() } else { t.to_string() }
}

/// The last segment of a path: what a project is called.
pub fn project_name(path: &str) -> Option<String> {
    let name = path.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    (!name.is_empty()).then(|| name.to_string())
}

pub const FAMILIES: [&str; 4] = ["opus", "sonnet", "haiku", "fable"];

/// "claude-opus-4-8" or "opus" -> "opus"; "" when it is no Claude family.
pub fn model_family(model: &str) -> String {
    let m = model.to_lowercase();
    FAMILIES.iter().find(|f| m.contains(**f)).map(|f| f.to_string()).unwrap_or_default()
}

/// A message's attachments as the chips the conversation draws.
fn chips_of(attachments: &[super::wire::Attachment]) -> Vec<FileChip> {
    attachments
        .iter()
        .map(|a| FileChip { name: if a.name.is_empty() { a.id.clone() } else { a.name.clone() }, media_type: a.media_type.clone() })
        .collect()
}

/// "claude-opus-4-8" -> "Opus 4.8"; a bare alias takes the version the server
/// reports for its family (Stats.model_versions). Mirrors web modelLabel.
pub fn model_label(model: &str, versions: &HashMap<String, String>) -> String {
    let m = model.to_lowercase();
    let Some(family) = FAMILIES.iter().find(|f| m.contains(**f)) else {
        return if model.is_empty() { "Model".into() } else { model.to_string() };
    };
    let rest = &m[m.find(family).unwrap() + family.len()..];
    let rest = rest.strip_prefix(['-', '_']).unwrap_or(rest);
    let major: String = rest.chars().take_while(char::is_ascii_digit).collect();
    let mut version = major.clone();
    if !major.is_empty() {
        let after = &rest[major.len()..];
        if let Some(r) = after.strip_prefix(['-', '_']) {
            let minor: String = r.chars().take_while(char::is_ascii_digit).collect();
            if !minor.is_empty() && minor.len() <= 2 {
                version = format!("{major}.{minor}");
            }
        }
    }
    if version.is_empty() {
        version = versions.get(*family).cloned().unwrap_or_default();
    }
    let cap = family[..1].to_uppercase() + &family[1..];
    if version.is_empty() { cap } else { format!("{cap} {version}") }
}

pub fn effort_label(effort: &str) -> Option<String> {
    Some(
        match effort {
            "low" => "Low",
            "medium" => "Medium",
            "high" => "High",
            "xhigh" => "X-High",
            "max" => "Max",
            "" => return None,
            other => return Some(other.to_string()),
        }
        .to_string(),
    )
}

/// Prefer a matching server capacity. Older servers retain the local fallback.
pub fn context_window_reported(model: &str, reported: Option<&super::wire::ProviderContextWindow>) -> i64 {
    reported.filter(|w| w.model == model && w.window > 0)
        .map(|w| w.window).unwrap_or_else(|| context_window(model))
}

/// The model's context window in tokens, per family (web/src/lib/context.ts).
pub fn context_window(model: &str) -> i64 {
    let m = model.to_lowercase();
    // z.ai's `[1m]` suffix is what gives a GLM model its 1M window in the CLI;
    // a bare GLM id is compacted at the CLI's ordinary window.
    if m.ends_with("[1m]") {
        return 1_000_000;
    }
    for (family, window) in [
        ("opus", 1_000_000),
        ("sonnet", 1_000_000),
        ("fable", 1_000_000),
        ("haiku", 200_000),
        ("gpt", 272_000),
        ("codex", 272_000),
        ("grok", 256_000),
    ] {
        if m.contains(family) {
            return window;
        }
    }
    200_000
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_capacity_is_server_reported_and_model_scoped() {
        use super::super::wire::ProviderContextWindow;
        let mut reported = ProviderContextWindow { model: "gpt-large".into(), window: 1_000_000 };
        assert_eq!(context_window_reported("gpt-large", Some(&reported)), 1_000_000);
        assert_eq!(context_window_reported("gpt-small", Some(&reported)), 272_000);
        assert_eq!(context_window_reported("gpt-large", None), 272_000);
        reported.window = 0;
        assert_eq!(context_window_reported("gpt-large", Some(&reported)), 272_000);
        reported.window = -1;
        assert_eq!(context_window_reported("gpt-large", Some(&reported)), 272_000);
        reported.window = 200_000;
        assert_eq!(context_window_reported("gpt-large", Some(&reported)), 200_000);
        let old: super::super::wire::Stats = serde_json::from_str("{}").unwrap();
        assert!(old.provider_context_windows.is_empty());
    }

    // A GLM model has the 1M window only with z.ai's [1m] suffix.
    #[test]
    fn a_glm_window_follows_the_suffix() {
        assert_eq!(context_window("glm-5.4[1m]"), 1_000_000);
        assert_eq!(context_window("glm-5.4"), 200_000);
        assert_eq!(context_window("gpt-5.5"), 272_000);
    }

    pub(super) fn ev(json: &str) -> AppEvent {
        AppEvent::parse(json).unwrap()
    }

    // Opening a session mid-turn read "Working 0:00" (the clock started at the
    // attach) and flipped between running and idle while the backlog's old
    // state frames were applied. The hello is the truth about now.
    #[test]
    fn opening_a_running_session_keeps_its_real_clock_and_state() {
        let mut c = ChatState::new("s");
        c.apply(ev(r#"{"seq":0,"t":"hello","state":"running","high_seq":3,"turn_started_at":1000}"#), 50_000);
        assert_eq!(c.turn_started_ms, Some(1000), "the clock is the turn's, not the attach's");
        c.apply(ev(r#"{"seq":1,"t":"state","state":"running"}"#), 50_001);
        c.apply(ev(r#"{"seq":2,"t":"state","state":"idle"}"#), 50_002);
        assert_eq!(c.state, "running", "a replayed idle is history");
        assert_eq!(c.turn_started_ms, Some(1000));
        c.apply(ev(r#"{"seq":3,"t":"state","state":"running"}"#), 50_003);
        assert_eq!(c.turn_started_ms, Some(1000));
        // After the backlog, a live idle ends the turn as before.
        c.apply(ev(r#"{"seq":4,"t":"state","state":"idle"}"#), 60_000);
        assert_eq!(c.state, "idle");
        assert_eq!(c.turn_started_ms, None);
        // And a turn that begins while watching starts now.
        c.apply(ev(r#"{"seq":5,"t":"state","state":"running"}"#), 61_000);
        assert_eq!(c.turn_started_ms, Some(61_000));
    }

    // The card showed every finished agent forever, so its "1 agent working"
    // header sat over two rows. A finished agent lingers only briefly after
    // THIS device saw it finish, and one already done when the session was
    // opened is never shown, as on the web.
    #[test]
    fn a_subagents_frames_are_its_trace_not_the_reply() {
        let mut c = ChatState::new("s");
        c.apply(ev(r#"{"seq":1,"t":"hello","high_seq":0,"state":"running",
            "agents":[{"id":"a","tool_use_id":"tu1","title":"Find callers","running":true}]}"#), 0);
        c.apply(ev(r#"{"seq":2,"t":"delta","text":"Look","parent_tool_use_id":"tu1"}"#), 0);
        assert_eq!(c.agent_trace("tu1").unwrap().streaming, "Look");
        c.apply(ev(r#"{"seq":3,"t":"assistant","parent_tool_use_id":"tu1","blocks":[
            {"type":"text","text":"Looking."},{"type":"tool_use","id":"n1","name":"Grep","input":{"pattern":"since("}}]}"#), 0);
        let tr = c.agent_trace("tu1").unwrap();
        assert_eq!(tr.title, "Find callers");
        assert!(tr.running && tr.streaming.is_empty());
        assert!(matches!(&tr.rows[0], crate::model::TraceRow::Text(t) if t == "Looking."));
        assert!(matches!(&tr.rows[1], crate::model::TraceRow::Step(s) if s.step.tool == "Grep"));
        // None of it reached the main conversation.
        assert!(c.conversation(0, &HashMap::new()).turns.iter().all(|t| t.blocks.is_empty()));
        assert!(c.agent_trace("nobody").is_none());
    }

    #[test]
    fn finished_agents_linger_briefly_and_old_ones_never_show() {
        let shown = |c: &ChatState| c.conversation(0, &HashMap::new()).agents.iter().map(|a| a.id.to_string()).collect::<Vec<_>>();
        let mut c = ChatState::new("s1");
        c.apply(ev(r#"{"seq":0,"t":"hello","state":"running","high_seq":0,
            "agents":[{"id":"old","title":"done before we looked","running":false},{"id":"a","title":"reading","running":true}]}"#), 0);
        assert_eq!(shown(&c), vec!["a"], "an agent finished before the session was opened must not show");

        c.apply(ev(r#"{"t":"agents","agents":[{"id":"old","running":false},{"id":"a","title":"reading","running":false}]}"#), 0);
        assert_eq!(shown(&c), vec!["a"], "an agent that just finished lingers");

        for e in c.agents.iter_mut() {
            if let Some(d) = e.done_at.as_mut() {
                *d -= DONE_LINGER + std::time::Duration::from_millis(1);
            }
        }
        assert!(shown(&c).is_empty(), "and then leaves the card");
    }

    // A session opened while it waits on you must show the ask (hello carries
    // it), a replayed ask must not show twice, and an answer from anywhere,
    // this app or another device, takes the card away.
    #[test]
    fn permission_asks_come_from_hello_and_leave_when_answered() {
        let asks = |c: &ChatState| c.conversation(0, &HashMap::new()).pending;
        let mut c = ChatState::new("s1");
        c.apply(ev(r#"{"seq":0,"t":"hello","state":"awaiting_permission","high_seq":0,
            "pending":[{"t":"permission","request_id":"r1","tool_name":"Bash","perm_title":"Claude wants to run a command","input":{"command":"git push","description":"push"}}]}"#), 0);
        c.apply(ev(r#"{"seq":1,"t":"permission","request_id":"r1","tool_name":"Bash","input":{"command":"git push"}}"#), 0);
        c.apply(ev(r#"{"seq":2,"t":"permission","request_id":"r2","tool_name":"AskUserQuestion",
            "input":{"questions":[{"question":"Which branch?","options":[{"label":"main"}]}]}}"#), 0);
        let p = asks(&c);
        assert_eq!(p.len(), 2, "a replayed ask is not a second ask");
        assert_eq!(p[0].title, "Claude wants to run a command");
        assert_eq!(p[0].detail.as_deref(), Some("git push"));
        assert!(!p[0].question);
        assert_eq!(p[1].title, "Which branch?", "a question's title is the question");
        assert!(p[1].question && p[1].detail.is_none());

        c.apply(ev(r#"{"seq":3,"t":"permission_resolved","request_id":"r1"}"#), 0);
        assert_eq!(asks(&c).iter().map(|a| a.id.to_string()).collect::<Vec<_>>(), vec!["r2"]);
        c.resolve_pending("r2");
        assert!(asks(&c).is_empty());
    }

    // The live line under a stopped turn read "Waiting for your approval"
    // with the working spinner for a question too. It names what is pending
    // and says the turn is waiting rather than working.
    #[test]
    fn the_live_line_says_what_it_is_waiting_for() {
        let live = |c: &ChatState| c.conversation(0, &HashMap::new()).live.unwrap();
        let mut c = ChatState::new("s1");
        c.apply(ev(r#"{"seq":0,"t":"hello","state":"awaiting_permission","high_seq":0,
            "pending":[{"t":"permission","request_id":"r2","tool_name":"AskUserQuestion",
            "input":{"questions":[{"question":"Which branch?","options":[{"label":"main"}]}]}}]}"#), 0);
        assert_eq!(live(&c).label, "Waiting for your answer");
        assert!(live(&c).waiting);
        c.resolve_pending("r2");
        c.apply(ev(r#"{"seq":1,"t":"permission","request_id":"r1","tool_name":"Bash","input":{"command":"git push"}}"#), 0);
        assert_eq!(live(&c).label, "Waiting for your approval");
        c.apply(ev(r#"{"seq":2,"t":"state","state":"running"}"#), 0);
        assert!(!live(&c).waiting, "a working turn is not waiting");
    }

    #[test]
    fn builds_turns_steps_and_diffs() {
        let mut c = ChatState::new("s1");
        c.apply(ev(r#"{"seq":0,"t":"hello","state":"idle","model":"claude-opus-4-8","effort":"high","cwd":"/home/x/kunai","high_seq":5}"#), 0);
        assert!(!c.ready);
        c.apply(ev(r#"{"seq":1,"t":"user","text":"fix it"}"#), 0);
        c.apply(ev(r#"{"seq":2,"t":"assistant","blocks":[{"type":"tool_use","id":"t1","name":"Read","input":{"file_path":"a.go"}}]}"#), 0);
        c.apply(ev(r#"{"seq":3,"t":"tool_result","tool_use_id":"t1","content":"x\ny"}"#), 0);
        c.apply(ev(r#"{"seq":4,"t":"assistant","blocks":[{"type":"tool_use","id":"t2","name":"Edit","input":{"file_path":"a.go","old_string":"a\nb","new_string":"a\nc"}},{"type":"text","text":"Done."}]}"#), 0);
        c.apply(ev(r#"{"seq":5,"t":"result","duration_ms":102000}"#), 0);
        assert!(c.ready);
        let conv = c.conversation(0, &HashMap::new());
        assert_eq!(conv.model_label, "Opus 4.8");
        assert_eq!(conv.effort_label.as_deref(), Some("High"));
        assert_eq!(conv.project.as_deref(), Some("kunai"));
        assert_eq!(conv.turns.len(), 1);
        let t = &conv.turns[0];
        assert_eq!(t.user.as_ref().unwrap().text, "fix it");
        match &t.blocks[0] {
            Block::Steps { summary, steps } => {
                assert_eq!(summary, "Worked for 1m 42s");
                assert_eq!(steps.len(), 2);
                assert_eq!(steps[0].note.as_deref(), Some("2 lines"));
                assert_eq!(steps[1].note.as_deref(), Some("+1 \u{2212}1"));
            }
            b => panic!("{b:?}"),
        }
        assert!(matches!(&t.blocks[1], Block::Text(s) if s == "Done."));
        match &t.blocks[2] {
            Block::Diff(d) => assert_eq!((d.added, d.removed, d.lines.len()), (1, 1, 3)),
            b => panic!("{b:?}"),
        }
    }

    // The account comes from the session's own hello, which a respawn resends;
    // the polled list said it a cycle late and put the old name back.
    #[test]
    fn the_account_is_what_the_newest_hello_says() {
        let mut c = ChatState::new("s1");
        c.apply(ev(r#"{"t":"hello","epoch":"a","state":"idle","cli":"Claude"}"#), 0);
        assert_eq!(c.cli, "Claude");
        c.apply(ev(r#"{"t":"hello","epoch":"b","state":"starting","cli":"work","high_seq":0}"#), 0);
        assert_eq!(c.cli, "work");
    }

    // A failover says it is looking, then either moves the session (a new hello
    // clears the line) or says why it stayed; a stand-down says nothing.
    #[test]
    fn a_failover_is_said_while_it_decides_and_why_it_stayed() {
        let mut c = ChatState::new("s1");
        c.apply(ev(r#"{"t":"hello","state":"idle","failover_state":"deciding"}"#), 0);
        assert!(matches!(c.conversation(0, &HashMap::new()).failover, Some((true, _))));
        c.apply(ev(r#"{"t":"failover","message":"No other account has headroom, so this session stays put."}"#), 0);
        let f = c.conversation(0, &HashMap::new()).failover.unwrap();
        assert_eq!(f, (false, "No other account has headroom, so this session stays put.".to_string()));
        c.apply(ev(r#"{"t":"failover","failover_state":"deciding"}"#), 0);
        c.apply(ev(r#"{"t":"failover"}"#), 0);
        assert!(c.conversation(0, &HashMap::new()).failover.is_none());
    }

    // A switch made mid-turn waits for the turn, and the composer says where
    // the session is going; a hello carries it to a late attach, and the wait
    // ending (moved, or taken back) clears the line.
    #[test]
    fn a_waiting_switch_is_said_until_it_happens() {
        let mut c = ChatState::new("s1");
        c.apply(ev(r#"{"t":"hello","state":"running","pending_cli":"work"}"#), 0);
        let f = c.conversation(0, &HashMap::new()).failover.unwrap();
        assert!(f.0 && f.1.contains("Moves to work"), "{f:?}");
        c.apply(ev(r#"{"t":"account_pending"}"#), 0);
        assert!(c.conversation(0, &HashMap::new()).failover.is_none());
        c.apply(ev(r#"{"t":"account_pending","pending_cli":"personal"}"#), 0);
        assert!(c.conversation(0, &HashMap::new()).failover.unwrap().1.contains("personal"));
    }

    // The conversation opened in a terminal too: the hold arrives on its own
    // event or on a hello, and is released by an event with nothing in it or a
    // hello that no longer carries it.
    #[test]
    fn a_hold_for_a_conversation_open_elsewhere_is_tracked() {
        let mut c = ChatState::new("s1");
        c.apply(ev(r#"{"t":"hello","state":"idle"}"#), 1_000_000);
        assert!(c.elsewhere.is_none());
        c.apply(ev(r#"{"t":"elsewhere","elsewhere":{"terminal":true,"pid":42,"ago_ms":12000}}"#), 1_000_000);
        let (e, at) = c.elsewhere.clone().unwrap();
        assert!(e.terminal && e.pid == 42);
        assert_eq!(at, 1_000_000 - 12_000, "activity is placed on this device's clock");
        c.apply(ev(r#"{"t":"elsewhere"}"#), 1_000_500);
        assert!(c.elsewhere.is_none());
        c.apply(ev(r#"{"t":"hello","state":"idle","elsewhere":{"pid":7}}"#), 5);
        assert_eq!(c.elsewhere, Some((Elsewhere { terminal: false, pid: 7, ago_ms: 0 }, 0)));
        c.apply(ev(r#"{"t":"hello","state":"idle"}"#), 5);
        assert!(c.elsewhere.is_none());
    }

    // A picture queued with no words drew an empty dashed bubble: the queue
    // kept only the text and dropped the files the server sent with it.
    #[test]
    fn a_queued_picture_keeps_its_picture() {
        let mut c = ChatState::new("s1");
        c.apply(ev(r#"{"seq":0,"t":"hello","state":"running","high_seq":0}"#), 0);
        c.apply(ev(r#"{"seq":1,"t":"queued","queue_id":"q1","text":"","attachments":[{"id":"u1","name":"shot.png","media_type":"image/png"}]}"#), 0);
        let q = &c.conversation(0, &HashMap::new()).queued[0];
        assert_eq!(q.text, "");
        assert_eq!(q.attachments.len(), 1);
        assert_eq!(q.attachments[0].name, "shot.png");
    }

    // Send now re-announces a queue id with steer set: the bubble stays until
    // the agent reads it, but says it has gone and offers nothing to cancel.
    #[test]
    fn send_now_marks_the_queued_bubble_sent() {
        let mut c = ChatState::new("s1");
        c.apply(ev(r#"{"seq":0,"t":"hello","state":"running","high_seq":0}"#), 0);
        c.apply(ev(r#"{"seq":1,"t":"queued","queue_id":"q1","text":"also this"}"#), 0);
        assert!(!c.conversation(0, &HashMap::new()).queued[0].steer);
        c.apply(ev(r#"{"seq":2,"t":"queued","queue_id":"q1","text":"also this","steer":true}"#), 0);
        let conv = c.conversation(0, &HashMap::new());
        assert_eq!(conv.queued.len(), 1);
        assert!(conv.queued[0].steer);
        c.apply(ev(r#"{"seq":3,"t":"unqueued","queue_id":"q1"}"#), 0);
        assert!(c.conversation(0, &HashMap::new()).queued.is_empty());
    }

    #[test]
    fn streaming_queue_and_live_line() {
        let mut c = ChatState::new("s1");
        c.apply(ev(r#"{"seq":0,"t":"hello","state":"running","queued":[{"t":"queued","queue_id":"q1","text":"then push"}]}"#), 1_000);
        assert!(c.ready);
        c.apply(ev(r#"{"seq":1,"t":"assistant","blocks":[{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"cd /x && go test ./..."}}]}"#), 1_000);
        let conv = c.conversation(4_000, &HashMap::new());
        assert_eq!(conv.live.as_ref().unwrap().label, "Testing go test ./...");
        assert_eq!(conv.live.as_ref().unwrap().elapsed_ms, 3_000);
        assert_eq!(conv.queued[0].text, "then push");
        c.apply(ev(r#"{"seq":0,"t":"delta","text":"Hel"}"#), 1_000);
        c.apply(ev(r#"{"seq":2,"t":"unqueued","queue_id":"q1"}"#), 1_000);
        let conv = c.conversation(4_000, &HashMap::new());
        assert!(conv.queued.is_empty());
        assert!(matches!(conv.turns[0].blocks.last(), Some(Block::Text(s)) if s == "Hel"));
        c.apply(ev(r#"{"seq":3,"t":"state","state":"idle"}"#), 5_000);
        assert!(c.conversation(6_000, &HashMap::new()).live.is_none());
    }

    #[test]
    fn a_new_epoch_rebuilds() {
        let mut c = ChatState::new("s1");
        c.apply(ev(r#"{"t":"hello","epoch":"a","state":"idle"}"#), 0);
        c.apply(ev(r#"{"seq":1,"t":"user","text":"one"}"#), 0);
        c.apply(ev(r#"{"t":"hello","epoch":"b","state":"idle","high_seq":1}"#), 0);
        c.apply(ev(r#"{"seq":1,"t":"user","text":"one"}"#), 0);
        assert_eq!(c.conversation(0, &HashMap::new()).turns.len(), 1);
    }

    #[test]
    fn labels() {
        let v: HashMap<String, String> = [("opus".to_string(), "5".to_string())].into();
        assert_eq!(model_label("opus", &v), "Opus 5");
        assert_eq!(model_label("claude-haiku-4-5-20251001", &v), "Haiku 4.5");
        assert_eq!(clock(102_000), "1:42");
        assert_eq!(strip_cd("cd /a/b && ls -la"), "ls -la");
    }

    #[test]
    fn a_replaced_line_reads_removed_then_added() {
        let kinds: Vec<_> = line_diff("a\ntwo\nz", "a\nthree\nz").into_iter().map(|l| (l.kind, l.text)).collect();
        assert_eq!(
            kinds,
            vec![
                (DiffKind::Context, "a".into()),
                (DiffKind::Removed, "two".into()),
                (DiffKind::Added, "three".into()),
                (DiffKind::Context, "z".into()),
            ]
        );
    }

    // A chart is drawn in the reply where it was called, once it has come
    // back drawn. The same frames are what a resumed session seeds from the
    // transcript (an assistant tool_use, then its tool_result), so this is
    // also the proof that reopening a session draws its old charts.
    #[test]
    fn a_rendered_chart_is_a_block_in_the_reply_and_a_refused_one_a_step() {
        let mut c = ChatState::new("s1");
        let spec = r#"{"type":"bar","title":"Runs","x":{"field":"d"},"y":{"field":"n"},"rows":[{"d":"Mon","n":3},{"d":"Tue","n":5}]}"#;
        for json in [
            r#"{"seq":0,"t":"hello","state":"idle","model":"claude-opus-4-8","high_seq":0}"#.to_string(),
            r#"{"seq":1,"t":"user","text":"chart it"}"#.to_string(),
            r#"{"seq":2,"t":"assistant","blocks":[{"type":"text","text":"Here:"},{"type":"tool_use","id":"bad","name":"mcp__kunai__render_chart","input":{"type":"donut"}}]}"#.to_string(),
            r#"{"seq":3,"t":"tool_result","tool_use_id":"bad","content":"The chart was not drawn.","is_error":true}"#.to_string(),
            format!(r#"{{"seq":4,"t":"assistant","blocks":[{{"type":"tool_use","id":"ok","name":"mcp__kunai__render_chart","input":{spec}}}]}}"#),
        ] {
            c.apply(ev(&json), 0);
        }
        // In flight: a step, not yet a chart.
        let conv = c.conversation(0, &HashMap::new());
        let steps: usize = conv.turns[0].blocks.iter().map(|b| if let Block::Steps { steps, .. } = b { steps.len() } else { 0 }).sum();
        assert_eq!(steps, 2, "{:?}", conv.turns[0].blocks);

        c.apply(ev(r#"{"seq":5,"t":"tool_result","tool_use_id":"ok","content":"rendered: bar chart"}"#), 0);
        c.apply(ev(r#"{"seq":6,"t":"assistant","blocks":[{"type":"text","text":"Tuesday was busier."}]}"#), 0);
        let b = &c.conversation(0, &HashMap::new()).turns[0].blocks;
        assert!(matches!(&b[0], Block::Text(s) if s == "Here:"));
        assert!(matches!(&b[1], Block::Steps { steps, .. } if steps.len() == 1 && steps[0].verb == "Charted"), "the refused call stays a step: {b:?}");
        assert!(matches!(&b[2], Block::Chart(ch) if ch.spec.title == "Runs" && ch.data.categories == ["Mon", "Tue"]), "{b:?}");
        assert!(matches!(&b[3], Block::Text(s) if s == "Tuesday was busier."));
    }
}
