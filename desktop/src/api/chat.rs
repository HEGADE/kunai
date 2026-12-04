// One session's live state, rebuilt from its event stream, and its mapping into
// the view model.
//
// `ChatState::apply` mirrors ChatConnection.apply in web/src/lib/chat.svelte.ts
// case by case, so the desktop app and the web app read the same stream the
// same way. `conversation()` turns it into a crate::model::Conversation; that
// is the only place wire shapes meet view shapes.

use super::wire::{AgentInfo, AppBlock, AppEvent, LoopStatus};
use crate::model::{
    AgentRun, Block, Conversation, DiffKind, DiffLine, FileDiff, Id, LiveActivity, PermissionAsk, Queued, Step, StepKind, Turn,
    UserMessage,
};
use serde_json::Value;
use std::collections::HashMap;
use std::time::Instant;

#[derive(Clone, Debug)]
enum Item {
    User { text: String, attachments: Vec<String> },
    Assistant { blocks: Vec<AppBlock>, duration_ms: Option<u64> },
}

#[derive(Clone, Debug)]
struct ToolResult {
    content: String,
    is_error: bool,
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

/// How long a finished agent stays in the card, as on the web (DONE_LINGER_MS).
const DONE_LINGER: std::time::Duration = std::time::Duration::from_secs(4);

#[derive(Debug)]
pub struct ChatState {
    pub id: String,
    epoch: String,
    items: Vec<Item>,
    streaming: String,
    tool_results: HashMap<String, ToolResult>,
    agents: Vec<BoardEntry>,
    queued: Vec<(String, String)>,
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
    pub title: String,
    pub context_tokens: i64,
    pub loop_status: Option<LoopStatus>,
    /// Tool calls waiting for an answer, oldest first.
    pending: Vec<PendingAsk>,
    pub error: Option<String>,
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
            streaming: String::new(),
            tool_results: HashMap::new(),
            agents: Vec::new(),
            queued: Vec::new(),
            state: "starting".into(),
            heard: false,
            turn_started_ms: None,
            cwd: String::new(),
            model: String::new(),
            effort: String::new(),
            mode: String::new(),
            title: String::new(),
            context_tokens: 0,
            loop_status: None,
            pending: Vec::new(),
            error: None,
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
        self.tool_results.clear();
        self.agents.clear();
        self.queued.clear();
        self.pending.clear();
        self.error = None;
        self.last_seq = 0;
        self.ready = false;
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
        self.queued.iter().find(|(id, _)| id == queue_id).map(|(_, text)| text.clone())
    }

    /// Optimistically drop a queued prompt, as the web does on cancel.
    pub fn remove_queued(&mut self, queue_id: &str) {
        self.queued.retain(|(id, _)| id != queue_id);
    }

    pub fn apply(&mut self, ev: AppEvent, now_ms: i64) {
        if ev.seq != 0 {
            self.last_seq = self.last_seq.max(ev.seq);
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
                    self.set_state(ev.state, now_ms);
                }
                if !ev.effort.is_empty() {
                    self.effort = ev.effort;
                }
                if !ev.mode.is_empty() {
                    self.mode = ev.mode;
                }
                if ev.context_tokens != 0 {
                    self.context_tokens = ev.context_tokens;
                }
                self.pending.clear();
                for p in ev.pending {
                    self.add_pending(p);
                }
                for q in ev.queued {
                    self.add_queued(&q.queue_id, q.text);
                }
                if ev.loop_.is_some() {
                    self.loop_status = ev.loop_;
                }
                self.set_board(ev.agents);
                self.high_seq = ev.high_seq;
                if self.high_seq == 0 || self.last_seq >= self.high_seq {
                    self.ready = true;
                }
            }
            "agents" => self.set_board(ev.agents),
            "user" => {
                self.items.push(Item::User {
                    text: ev.text,
                    attachments: ev.attachments.into_iter().map(|a| if a.name.is_empty() { a.id } else { a.name }).collect(),
                });
            }
            "delta" => {
                // A subagent's tokens belong to its card, not the main answer.
                if ev.parent_tool_use_id.is_empty() {
                    self.streaming.push_str(&ev.text);
                }
            }
            "assistant" => {
                if !ev.parent_tool_use_id.is_empty() {
                    return self.check_ready();
                }
                self.items.push(Item::Assistant { blocks: ev.blocks, duration_ms: None });
                if self.ready && ev.context_tokens != 0 {
                    self.context_tokens = ev.context_tokens;
                }
                self.streaming.clear();
            }
            "permission" => self.add_pending(ev),
            "permission_resolved" => self.resolve_pending(&ev.request_id),
            // A mode set anywhere (another device, a loop borrowing one) is broadcast.
            "mode" if !ev.mode.is_empty() => self.mode = ev.mode,
            "queued" => self.add_queued(&ev.queue_id, ev.text),
            "unqueued" => self.remove_queued(&ev.queue_id),
            "tool_result" => {
                if !ev.tool_use_id.is_empty() {
                    self.tool_results
                        .insert(ev.tool_use_id, ToolResult { content: ev.content, is_error: ev.is_error });
                }
            }
            "loop" => {
                if let Some(l) = ev.loop_
                    && l.state != "seam"
                {
                    self.loop_status = Some(l);
                }
            }
            "compact" => {
                if self.ready && ev.context_tokens != 0 {
                    self.context_tokens = ev.context_tokens;
                }
            }
            "result" => {
                self.streaming.clear();
                // Stamp the turn's last assistant message; a turn that ended
                // with no reply (its user message is last) has nothing to stamp.
                if ev.duration_ms > 0
                    && let Some(Item::Assistant { duration_ms, .. }) = self.items.last_mut()
                {
                    *duration_ms = Some(ev.duration_ms as u64);
                }
            }
            "state" => {
                if !ev.state.is_empty() {
                    self.set_state(ev.state, now_ms);
                }
            }
            "error" => self.error = Some(if ev.message.is_empty() { "error".into() } else { ev.message }),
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

    fn add_queued(&mut self, id: &str, text: String) {
        if id.is_empty() || self.queued.iter().any(|(q, _)| q == id) {
            return;
        }
        self.queued.push((id.to_string(), text));
    }

    /// The right-side note for this session's sidebar row, when there is one
    /// the list alone cannot know ("4 of 20" for a loop).
    pub fn note(&self) -> Option<String> {
        let l = self.loop_status.as_ref()?;
        (l.state == "running" && l.max_iters > 0).then(|| format!("{} of {}", l.iteration, l.max_iters))
    }

    /// The view model for this session.
    pub fn conversation(&self, now_ms: i64, versions: &HashMap<String, String>) -> Conversation {
        let running = self.running();
        let mut turns: Vec<Turn> = Vec::new();
        let mut edits: Vec<Vec<(String, Value)>> = Vec::new();
        for item in &self.items {
            match item {
                Item::User { text, attachments } => {
                    turns.push(Turn {
                        user: Some(UserMessage { text: text.clone(), attachments: attachments.clone() }),
                        blocks: Vec::new(),
                        duration_ms: None,
                    });
                    edits.push(Vec::new());
                }
                Item::Assistant { blocks, duration_ms } => {
                    if turns.is_empty() {
                        turns.push(Turn { user: None, blocks: Vec::new(), duration_ms: None });
                        edits.push(Vec::new());
                    }
                    let turn = turns.last_mut().unwrap();
                    let turn_edits = edits.last_mut().unwrap();
                    if duration_ms.is_some() {
                        turn.duration_ms = *duration_ms;
                    }
                    for b in blocks {
                        match b.kind.as_str() {
                            "text" if !b.text.trim().is_empty() => push_text(&mut turn.blocks, &b.text),
                            "tool_use" => {
                                let input = b.input.clone().unwrap_or(Value::Null);
                                let step = self.step(&b.name, &input, &b.id);
                                if matches!(b.name.as_str(), "Edit" | "MultiEdit" | "Write") {
                                    turn_edits.push((b.name.clone(), input));
                                }
                                match turn.blocks.last_mut() {
                                    Some(Block::Steps { steps, .. }) => steps.push(step),
                                    _ => turn.blocks.push(Block::Steps { summary: String::new(), steps: vec![step] }),
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
        if !self.streaming.is_empty() {
            if turns.is_empty() {
                turns.push(Turn { user: None, blocks: Vec::new(), duration_ms: None });
                edits.push(Vec::new());
            }
            push_text(&mut turns.last_mut().unwrap().blocks, &self.streaming);
        }

        let last = turns.len().saturating_sub(1);
        for (i, (turn, turn_edits)) in turns.iter_mut().zip(edits).enumerate() {
            let groups = turn.blocks.iter().filter(|b| matches!(b, Block::Steps { .. })).count();
            let in_flight = running && i == last;
            let n_blocks = turn.blocks.len();
            for (j, b) in turn.blocks.iter_mut().enumerate() {
                if let Block::Steps { summary, .. } = b {
                    *summary = if in_flight && j + 1 == n_blocks {
                        "Working".into()
                    } else if let (Some(d), 1) = (turn.duration_ms, groups) {
                        format!("Worked for {}", fmt_duration(d))
                    } else {
                        "Worked".into()
                    };
                }
            }
            // What this turn changed, after the reply: the web's TurnChanges card,
            // fed from the turn's own Edit/Write inputs.
            if !in_flight {
                turn.blocks.extend(file_diffs(&turn_edits).into_iter().map(Block::Diff));
            }
        }

        let started = self.turn_started_ms;
        let elapsed = |now: i64| started.map(|s| (now - s).max(0) as u64).unwrap_or(0);
        let live = running.then(|| LiveActivity { label: self.live_label(), elapsed_ms: elapsed(now_ms) });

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
            })
            .collect();

        Conversation {
            id: Some(self.id.as_str().into()),
            title: self.display_title(),
            project: project_name(&self.cwd),
            turns,
            live,
            agents,
            queued: self.queued.iter().map(|(id, text)| Queued { id: Id::from(id.as_str()), text: text.clone() }).collect(),
            pending: self
                .pending
                .iter()
                .map(|p| PermissionAsk {
                    id: Id::from(p.request_id.as_str()),
                    question: p.tool == "AskUserQuestion",
                    title: if p.title.is_empty() { format!("Claude wants to use {}", p.tool) } else { p.title.clone() },
                    tool: p.tool.clone(),
                    detail: p.detail.clone(),
                })
                .collect(),
            running,
            model_label: model_label(&self.model, versions),
            effort_label: effort_label(&self.effort),
            context: (self.context_tokens > 0)
                .then(|| (self.context_tokens as f32 / context_window(&self.model) as f32).clamp(0.0, 1.0)),
        }
    }

    /// The line under the reply while a turn runs: the call happening now.
    fn live_label(&self) -> String {
        if self.state == "awaiting_permission" {
            return "Waiting for your approval".into();
        }
        // The most recent tool call of the running turn, if it has not answered.
        for it in self.items.iter().rev() {
            match it {
                Item::User { .. } => break,
                Item::Assistant { blocks, .. } => {
                    if let Some(b) = blocks.iter().rev().find(|b| b.kind == "tool_use") {
                        if !self.tool_results.contains_key(&b.id) {
                            let input = b.input.clone().unwrap_or(Value::Null);
                            let s = describe(&b.name, &input);
                            return format!("{} {}", s.doing, s.target).trim().to_string();
                        }
                        break;
                    }
                }
            }
        }
        if self.streaming.is_empty() { "Thinking".into() } else { "Writing".into() }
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
                let n = r.content.lines().count();
                Some(if n == 1 { "1 line".into() } else { format!("{n} lines") })
            }
            _ => d.note,
        };
        Step {
            kind: d.kind,
            verb: d.verb.into(),
            target: d.target,
            note,
            ok: if matches!(d.kind, StepKind::Edit | StepKind::Check) { ok } else { ok.filter(|ok| !ok) },
        }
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
fn strip_cd(cmd: &str) -> String {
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

const MAX_DIFF_LINES: usize = 400;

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
        } else if j < m && (i == n || lcs[i][j + 1] >= lcs[i + 1][j]) {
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

/// The model's context window in tokens, per family (web/src/lib/context.ts).
fn context_window(model: &str) -> i64 {
    let m = model.to_lowercase();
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

    fn ev(json: &str) -> AppEvent {
        AppEvent::parse(json).unwrap()
    }

    // The card showed every finished agent forever, so its "1 agent working"
    // header sat over two rows. A finished agent lingers only briefly after
    // THIS device saw it finish, and one already done when the session was
    // opened is never shown, as on the web.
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
}
