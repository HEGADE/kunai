// The view model: what the screen shows, independent of how it arrived.
//
// This is the contract between the two halves of the app. The data side
// (src/api, src/app.rs) turns the server's wire events into these types; the
// UI side (src/ui/conversation, src/ui/composer) renders them and never sees a
// wire event. Change a type here only with both halves in mind.
//
// The server decides, the client draws: anything that needs judgement (a
// title, whether a session needs you, a step's summary) should arrive already
// decided, so the desktop app and the web app cannot disagree about it.

use std::sync::Arc;

pub type Id = Arc<str>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionState {
    Starting,
    Idle,
    Running,
    /// The session is stopped on a permission ask: the one state that needs you.
    AwaitingPermission,
    /// A past session from Recent (a transcript, no live process).
    Ended,
}

/// One row in the sidebar.
#[derive(Clone, Debug)]
pub struct SessionSummary {
    pub id: Id,
    pub machine: Id,
    pub title: String,
    pub project: Option<String>,
    pub state: SessionState,
    /// When the current turn started (unix ms), for the "1:42" clock.
    pub turn_started_ms: Option<i64>,
    /// Short label for a row's right side when not a clock: "4 of 20", "Tue".
    pub note: Option<String>,
    /// The account or provider it runs on ("" is the machine's default), for
    /// the brand mark beside the title.
    pub account: String,
}

/// One open conversation.
#[derive(Clone, Debug, Default)]
pub struct Conversation {
    pub id: Option<Id>,
    pub title: String,
    pub project: Option<String>,
    pub turns: Vec<Turn>,
    /// What the agent is doing this instant, under the last reply.
    pub live: Option<LiveActivity>,
    /// Subagents running for this session: rendered as a card IN the chat.
    pub agents: Vec<AgentRun>,
    /// Messages sent while a turn runs: dashed bubbles IN the chat.
    pub queued: Vec<Queued>,
    /// Tool calls waiting for your answer, oldest first. The first is shown as
    /// a card at the end of the chat; the rest are counted on it.
    pub pending: Vec<PermissionAsk>,
    pub running: bool,
    pub model_label: String,
    pub effort_label: Option<String>,
    /// 0.0..=1.0 of the context window in use.
    pub context: Option<f32>,
    /// Tokens in the context window and the window itself, for the meter's
    /// "27.9k / 1.0M" (0 until the first turn reports usage).
    pub context_tokens: i64,
    pub context_window: i64,
    /// What the model is thinking right now, streamed (shown until the reply
    /// lands, as the web does).
    pub thinking: Option<String>,
    /// Older turns are on disk above what is loaded; scrolling to the top pages
    /// them in.
    pub more_history: bool,
    pub loading_older: bool,
    /// The session's self-prompting run while it runs (the loop bar).
    pub loop_run: Option<LoopRun>,
    /// The newest error the server sent, numbered so a view can tell a new one
    /// from the one it already showed, and where its fix lives ("accounts",
    /// or "").
    pub error: Option<(u64, String, String)>,
    /// The folder the session runs in, for the empty state.
    pub cwd: String,
    /// The server this session lives on (its origin), for the requests a view
    /// makes beside the socket: images, checkpoints, reverts.
    pub server: Option<String>,
    /// Auto-failover's word on this session: under way (true, the line says it
    /// is looking), or why it stopped without moving it (false).
    pub failover: Option<(bool, String)>,
    /// The brand of the account the session runs on now, worn by the mark
    /// beside each reply.
    pub brand: crate::ui::brand::Brand,
}

/// A loop while it runs: the web's LoopBar.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LoopRun {
    pub iteration: i64,
    pub max_iters: i64,
    pub spent_usd: f64,
    pub max_usd: f64,
    /// 0..1 toward whichever limit ends it first.
    pub frac: f32,
    /// Which limit binds: true for spend, false for iterations.
    pub spend_binds: bool,
    /// The forecast line, or empty when it is too early to say.
    pub note: String,
    /// Stopped on a permission ask: it carries on once answered.
    pub waiting: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Turn {
    pub user: Option<UserMessage>,
    /// The agent's reply in order: prose, groups of tool steps, file diffs.
    pub blocks: Vec<Block>,
    pub duration_ms: Option<u64>,
    /// A stable identity for the turn, so state a reader set on it (an opened
    /// step) survives older turns being paged in above it.
    pub key: u64,
    /// A boundary between turns rather than a message: a compaction, a loop
    /// starting, going round or ending, a project joining.
    pub divider: Option<Divider>,
    /// The turn's numbers and actions, once it has finished.
    pub footer: Option<TurnFooter>,
    /// The user message's sequence number, which keys its pre-turn checkpoint.
    pub seq: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Hash)]
pub enum Divider {
    /// The conversation above was summarised: (pre, post) tokens, and whether
    /// it was automatic.
    Compact { pre: i64, post: i64, auto: bool },
    /// One more lap of a loop: a hairline with its number.
    LoopLap(i64),
    /// A loop starting: its task and limits.
    LoopStarted { prompt: String, facts: String },
    /// A loop ending: how, and what it ran.
    LoopEnded { title: String, ran: String, reason: String },
    /// A codebase joining the session.
    Project { name: String, path: String },
}

/// What the web's TurnFooter shows under a finished reply.
#[derive(Clone, Debug, Default, PartialEq, Hash)]
pub struct TurnFooter {
    /// "12s · 3.2k new · 140k cached · $0.04", already joined.
    pub meta: String,
    pub new_tokens: i64,
    pub cached_tokens: i64,
    pub output_tokens: i64,
    /// The reply as markdown, for Copy; empty when the turn said nothing.
    pub reply: String,
}

#[derive(Clone, Debug, Default)]
pub struct UserMessage {
    pub text: String,
    pub attachments: Vec<FileChip>,
}

/// A file that rode along with a message. Metadata only: the bytes went to
/// the model and are never served back.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct FileChip {
    pub name: String,
    pub media_type: String,
}

impl FileChip {
    pub fn is_image(&self) -> bool {
        self.media_type.starts_with("image/")
    }

    /// A short kind badge, the real extension before the media subtype:
    /// "shot.png" -> PNG, "application/pdf" -> PDF.
    pub fn kind(&self) -> String {
        let sub = self.media_type.split('/').nth(1).unwrap_or("").split('+').next().unwrap_or("");
        let ext = self.name.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
        let k = if ext.is_empty() { sub } else { ext };
        k.to_uppercase().chars().take(4).collect()
    }
}

#[derive(Clone, Debug)]
pub enum Block {
    /// Markdown from the model.
    Text(String),
    /// A run of tool calls, shown folded as "Worked for 1m 42s · 4 steps".
    Steps { summary: String, steps: Vec<Step> },
    Diff(FileDiff),
    /// The model's visible reasoning, in mono.
    Thinking(String),
    /// A chart the agent drew with kunai's render_chart tool: drawn in the
    /// reply where it was called, never folded into a step group, since a
    /// chart behind a click is a chart nobody sees.
    Chart(Arc<crate::ui::chart::Chart>),
    /// A task this session handed to another account or provider with
    /// kunai's delegate tool: drawn in the reply, never folded into a step
    /// group, because it can run for minutes and opens the session doing it.
    Delegate(Arc<DelegateCard>),
}

/// How a delegation is going, as the card says it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DelegatePhase {
    #[default]
    Starting,
    Working,
    Answered,
    Failed,
    /// Refused before anything started (signed out, out of quota, a shared
    /// session): the reason is the whole story.
    Refused,
    /// The call returned before the answer (it did not wait, or the wait ran
    /// out) and nothing says how the child is doing now.
    Detached,
}

/// A delegate tool call, read from the call's input and its result; the
/// shell fills in the child session from the live list.
#[derive(Clone, Debug, Default, PartialEq, Hash)]
pub struct DelegateCard {
    pub tool_id: String,
    pub account: String,
    pub model: String,
    pub task: String,
    pub edit: bool,
    pub phase: DelegatePhase,
    /// "Answered in 13s", "Working", "Not sent".
    pub status: String,
    pub cost: Option<String>,
    pub reply: String,
    pub reason: String,
    /// The child session and when its running turn started (unix ms), once
    /// the shell has found it.
    pub child: Option<Id>,
    pub since_ms: Option<i64>,
    pub branch: String,
}

#[derive(Clone, Debug, Default)]
pub struct Step {
    pub kind: StepKind,
    /// "Read", "Ran", "Edited", "Tested".
    pub verb: String,
    /// A path or a command, shown in mono.
    pub target: String,
    /// Right-hand note: "52 lines", "+71 −20", "passed".
    pub note: Option<String>,
    pub ok: Option<bool>,
    /// The tool's name ("Bash").
    pub tool: String,
    /// What the call asked for, shown when the step is opened.
    pub body: StepBody,
    /// What came back, once it has.
    pub output: Option<StepOutput>,
}

/// The request half of an opened step, per tool (the web's ToolBody).
#[derive(Clone, Debug, Default, PartialEq, Hash)]
pub enum StepBody {
    #[default]
    None,
    /// A shell call: its description and the whole command.
    Command { description: String, command: String },
    /// Edit and MultiEdit: the change as a line diff.
    Diff { path: String, lines: Vec<DiffLine> },
    /// Write: the content written.
    Code { path: String, text: String },
    /// Read, Grep, Glob and the like: labelled fields, and a quoted prompt.
    Fields { fields: Vec<(String, String)>, quote: String },
    /// TodoWrite: the checklist.
    Todos(Vec<Todo>),
    /// Anything else: the input as JSON.
    Json(String),
}

#[derive(Clone, Debug, PartialEq, Hash)]
pub struct Todo {
    pub text: String,
    /// "pending", "in_progress" or "completed".
    pub status: String,
}

/// A tool's output (the web's ResultView). Capped at 24 KB by the server.
#[derive(Clone, Debug, Default, PartialEq, Hash)]
pub struct StepOutput {
    /// Shared rather than owned: a long session holds thousands of these, and
    /// the finished turns are cloned into every view model (see chat/turns.rs).
    pub text: Arc<str>,
    pub is_error: bool,
    pub truncated: bool,
    /// The tool returned a picture: the file it read, served by the session's
    /// file route.
    pub image: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum StepKind {
    Read,
    Run,
    Edit,
    Check,
    #[default]
    Other,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileDiff {
    pub path: String,
    pub added: u32,
    pub removed: u32,
    pub lines: Vec<DiffLine>,
}

#[derive(Clone, Debug, PartialEq, Hash)]
pub struct DiffLine {
    pub kind: DiffKind,
    pub number: Option<u32>,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DiffKind {
    Context,
    Added,
    Removed,
}

#[derive(Clone, Debug)]
pub struct LiveActivity {
    pub label: String,
    pub elapsed_ms: u64,
    /// The named call has already come back: the line reads as "did this, now
    /// thinking about it" rather than as a call in flight.
    pub settled: bool,
    /// Calls this turn that have finished, as a number rather than a column.
    pub done: usize,
    /// The turn is stopped on you (a permission ask or a question), not
    /// working: the line says so in the ask colour, with no spinner.
    pub waiting: bool,
}

#[derive(Clone, Debug)]
pub struct AgentRun {
    pub id: Id,
    pub title: String,
    pub activity: String,
    pub elapsed_ms: u64,
    pub running: bool,
    /// The Agent call that started it, which is what its trace is filed under.
    pub tool_use_id: Id,
    /// A background shell command rather than a subagent: the CLI reports
    /// both as tasks, and calling a command an agent overstated the work.
    pub command: bool,
}

/// What a subagent did (the web's AgentTrace): its tool calls and what it
/// said, in order, built from the frames the CLI tags with the Agent call.
#[derive(Clone, Debug, Default)]
pub struct AgentTrace {
    pub title: String,
    /// The subagent's type ("general-purpose", "Explore"); empty if unknown.
    pub kind: String,
    pub running: bool,
    pub elapsed_ms: u64,
    pub rows: Vec<TraceRow>,
    /// The words it is writing right now.
    pub streaming: String,
    /// Its own context window at its newest model call; 0 when none has
    /// reported usage.
    pub context_tokens: i64,
    /// The tool calls the CLI counted for it (task_progress), which can run
    /// ahead of the calls this device has seen.
    pub tools: usize,
}

#[derive(Clone, Debug)]
pub enum TraceRow {
    /// A tool call; `ok` is None while it runs.
    Step(TraceStep),
    Text(String),
}

/// One of a subagent's tool calls, with what the summary needs from its input.
#[derive(Clone, Debug, Default)]
pub struct TraceStep {
    pub step: Step,
    /// When it was asked for, measured from the agent's start; None when the
    /// server did not say (an older server).
    pub at_ms: Option<u64>,
    /// Bash's own words for the command ("Find claudeVersion cache vars").
    pub description: String,
    /// The whole command, for a Bash call.
    pub command: String,
    /// The file it read or changed, for a file tool.
    pub path: String,
}

#[derive(Clone, Debug)]
pub struct Queued {
    pub id: Id,
    pub text: String,
    /// The files it carries: a picture sent on its own has no text at all.
    pub attachments: Vec<FileChip>,
    /// Handed to the running turn (Send now): it reads this at its next step.
    pub steer: bool,
}

/// The agent asking before it acts.
#[derive(Clone, Debug)]
pub struct PermissionAsk {
    pub id: Id,
    pub tool: String,
    /// What it wants to do, in words: the server's own title when it has one.
    pub title: String,
    /// The command or the file, shown in mono; None when there is nothing short to show.
    pub detail: Option<String>,
    /// AskUserQuestion: the answer is a choice, not an allow/deny.
    pub question: bool,
    /// The questions an AskUserQuestion asks, one step each.
    pub questions: Vec<Question>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Question {
    pub question: String,
    pub header: String,
    pub options: Vec<QuestionOption>,
    pub multi: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct QuestionOption {
    pub label: String,
    pub description: String,
}

/// The reference screen's conversation (the approved Calm mockup), so either
/// half can be built and screenshot without a server.
pub fn fixture() -> Conversation {
    // KUNAI_FIXTURE=charts swaps in a conversation of agent-drawn charts, so
    // the chart renderer can be screenshot the same way.
    if std::env::var("KUNAI_FIXTURE").as_deref() == Ok("charts") {
        return fixture_charts();
    }
    let step = |kind, verb: &str, target: &str, note: &str, ok| Step {
        kind,
        verb: verb.into(),
        target: target.into(),
        note: Some(note.into()),
        ok,
        ..Default::default()
    };
    let out = |text: &str| Some(StepOutput { text: text.into(), ..Default::default() });
    let ring_diff = vec![
        DiffLine { kind: DiffKind::Removed, number: Some(36), text: "\t\tcopy(r.buf, r.buf[1:])".into() },
        DiffLine { kind: DiffKind::Removed, number: Some(37), text: "\t\tr.buf[len(r.buf)-1] = ev".into() },
        DiffLine { kind: DiffKind::Added, number: Some(36), text: "\t\tr.buf[r.head] = ev".into() },
        DiffLine { kind: DiffKind::Added, number: Some(37), text: "\t\tr.head = (r.head + 1) % len(r.buf)".into() },
    ];
    let steps = vec![
        Step {
            tool: "Read".into(),
            body: StepBody::Fields { fields: vec![("Path".into(), "internal/session/ring.go".into())], quote: String::new() },
            output: out("package session\n\n// ring keeps the newest events of a session.\ntype ring struct {\n\tbuf  []AppEvent\n\thead int\n}"),
            ..step(StepKind::Read, "Read", "internal/session/ring.go", "52 lines", None)
        },
        Step {
            tool: "Bash".into(),
            body: StepBody::Command {
                description: "Benchmark adding to a full ring".into(),
                command: "go test -bench RingAdd ./internal/session".into(),
            },
            output: out("goos: linux\ngoarch: amd64\nBenchmarkRingAdd-8   \t    2448\t    490112 ns/op\nPASS\nok  \tkunai/internal/session\t1.402s"),
            ..step(StepKind::Run, "Ran", "go test -bench RingAdd ./internal/session", "0.49 ms per add", None)
        },
        Step {
            tool: "Edit".into(),
            body: StepBody::Diff { path: "internal/session/ring.go".into(), lines: ring_diff.clone() },
            output: out("The file internal/session/ring.go has been updated."),
            ..step(StepKind::Edit, "Edited", "internal/session/ring.go", "+71 \u{2212}20", Some(true))
        },
        Step {
            tool: "Bash".into(),
            body: StepBody::Command { description: String::new(), command: "go test -v -run TestRing ./internal/session".into() },
            // Long enough to need scrolling, with one line wider than the box.
            output: out(&fixture_test_log()),
            ..step(StepKind::Check, "Tested", "go test -v -run TestRing ./internal/session", "passed", Some(true))
        },
    ];
    Conversation {
        id: Some("fixture".into()),
        title: "Ring buffer stops copying".into(),
        project: Some("kunai".into()),
        running: true,
        model_label: "Opus 5.5".into(),
        effort_label: Some("High".into()),
        context: Some(0.62),
        context_tokens: 620_000,
        context_window: 1_000_000,
        turns: vec![
        // A long pasted message, which the log folds.
        Turn {
            user: Some(UserMessage { text: fixture_long_message(), attachments: vec![] }),
            blocks: vec![Block::Text("Almost all of that time is `ring.add` moving the slice once the ring is full. I will make it grow lazily and wrap around.".into())],
            key: 0,
            ..Default::default()
        },
        Turn {
            user: Some(UserMessage {
                text: "The session ring preallocates 8000 slots and shifts the whole slice on every add once it's full. Make it grow lazily and go circular.".into(),
                attachments: vec![],
            }),
            blocks: vec![
                Block::Steps { summary: "Worked for 1m 42s".into(), steps },
                Block::Text("Each `AppEvent` is 744 bytes, so an empty session reserved 5.7 MB before it held anything, and a full one moved all of it on every new event.\n\nThe ring now keeps a head index and grows as events arrive. Adding to a full ring takes **78 ns instead of 0.49 ms**, and an idle session costs about 48 KB.".into()),
                Block::Diff(FileDiff { path: "internal/session/ring.go".into(), added: 71, removed: 20, lines: ring_diff }),
            ],
            key: 1,
            seq: Some(1),
            ..Default::default()
        }],
        live: Some(LiveActivity { label: "Writing the wrap-around test".into(), elapsed_ms: 24_000, settled: false, done: 4, waiting: false }),
        agents: vec![
            AgentRun { id: "a1".into(), title: "Every caller of ring.since".into(), activity: "grep \"since(\" internal/".into(), elapsed_ms: 41_000, running: true, tool_use_id: "t-a1".into(), command: false },
            AgentRun { id: "a2".into(), title: "Benchmark the new add".into(), activity: "go test -bench .".into(), elapsed_ms: 12_000, running: false, tool_use_id: "t-a2".into(), command: false },
            AgentRun { id: "a3".into(), title: "go test ./internal/session/ -run TestRing -count 20".into(), activity: "ok  internal/session 4.112s".into(), elapsed_ms: 9_000, running: true, tool_use_id: "t-a3".into(), command: true },
        ],
        queued: vec![Queued { id: "q1".into(), text: "Then push it to nightly".into(), attachments: vec![], steer: false }],
        ..Default::default()
    }
}

/// A message with a profile pasted into it, long enough that the log folds it.
fn fixture_long_message() -> String {
    let mut s = String::from("Opening a long session is slow. Here is the profile:\n\n");
    for n in 0..40 {
        s.push_str(&format!("{:>6.2}%  {:>5} ms  session.(*ring).add+0x{:x}  internal/session/ring.go:{}\n", 61.3 - n as f32 * 1.4, 4900 - n * 110, 0x40 + n * 8, 40 + n));
    }
    s.push_str("\nWhat is it doing?");
    s
}

/// A `go test -v` log for the fixture: long enough that its output box has to
/// scroll, with one line wider than the box.
fn fixture_test_log() -> String {
    let mut log = String::new();
    for (i, name) in ["Empty", "Grow", "Wrap", "Since", "SinceGap", "Full", "Evict", "Replay"].iter().enumerate() {
        for n in 0..4 {
            log.push_str(&format!("=== RUN   TestRing{name}/case_{n}\n--- PASS: TestRing{name}/case_{n} (0.0{i}s)\n"));
        }
    }
    log.push_str("    ring_test.go:142: wrapped at head=7999 with 8000 slots; oldest seq 12 evicted, newest seq 8011 kept, since(11) replayed 7999 events in order\n");
    log.push_str("PASS\nok  \tkunai/internal/session\t0.214s");
    log
}

/// The reference screen's sidebar.
pub fn fixture_sessions() -> Vec<SessionSummary> {
    let s = |id: &str, title: &str, state, note: Option<&str>| SessionSummary {
        id: id.into(),
        machine: "linux".into(),
        title: title.into(),
        project: Some("kunai".into()),
        state,
        turn_started_ms: None,
        note: note.map(Into::into),
        account: String::new(),
    };
    vec![
        s("s1", "Ring buffer stops copying", SessionState::Running, Some("1:42")),
        s("s2", "Tailnet device sign-in", SessionState::AwaitingPermission, Some("Needs you")),
        s("s3", "Candidate table pagination", SessionState::Running, Some("0:18")),
        s("s4", "Flaky share-gate test", SessionState::Idle, Some("4 of 20")),
        s("s5", "Review #7 · resume parser", SessionState::Ended, None),
        s("s6", "Subagent strip on composer", SessionState::Ended, None),
        s("s7", "Usage page across machines", SessionState::Ended, None),
        s("s8", "Telegram drafts stream", SessionState::Ended, None),
    ]
}

/// A conversation whose replies are charts the agent drew: one of each kind,
/// with the shapes that are hardest to draw (grouped, stacked, two series on
/// time, negative values).
pub fn fixture_charts() -> Conversation {
    use serde_json::json;
    let chart = |id: &str, v: serde_json::Value| Block::Chart(Arc::new(crate::ui::chart::Chart::from_input(id, &v).expect("fixture chart")));
    let turn = |key: u64, ask: &str, blocks: Vec<Block>| Turn {
        user: Some(UserMessage { text: ask.into(), attachments: vec![] }),
        blocks,
        key,
        ..Default::default()
    };
    let lat = json!({"type": "line", "title": "p95 latency", "x": {"field": "date"}, "y": {"field": "p95", "label": "Latency", "unit": "ms"}, "series": {"field": "service"},
        "rows": [{"date": "2026-11-01", "service": "api", "p95": 212}, {"date": "2026-11-02", "service": "api", "p95": 198}, {"date": "2026-11-03", "service": "api", "p95": 240}, {"date": "2026-11-04", "service": "api", "p95": 251}, {"date": "2026-11-05", "service": "api", "p95": 233}, {"date": "2026-11-06", "service": "api", "p95": 219}, {"date": "2026-11-07", "service": "api", "p95": 205},
                 {"date": "2026-11-01", "service": "web", "p95": 120}, {"date": "2026-11-02", "service": "web", "p95": 131}, {"date": "2026-11-03", "service": "web", "p95": 128}, {"date": "2026-11-04", "service": "web", "p95": 109}, {"date": "2026-11-05", "service": "web", "p95": 117}, {"date": "2026-11-06", "service": "web", "p95": 124}, {"date": "2026-11-07", "service": "web", "p95": 112}]});
    let rev = json!({"type": "bar", "title": "Revenue by quarter", "x": {"field": "quarter"}, "y": {"field": "revenue", "label": "Revenue", "unit": "$"}, "series": {"field": "region"},
        "rows": [{"quarter": "Q1", "region": "EU", "revenue": 120}, {"quarter": "Q1", "region": "US", "revenue": 180}, {"quarter": "Q1", "region": "APAC", "revenue": 64}, {"quarter": "Q2", "region": "EU", "revenue": 140}, {"quarter": "Q2", "region": "US", "revenue": 165}, {"quarter": "Q2", "region": "APAC", "revenue": 81}, {"quarter": "Q3", "region": "EU", "revenue": 152.5}, {"quarter": "Q3", "region": "US", "revenue": 201}, {"quarter": "Q3", "region": "APAC", "revenue": 95}, {"quarter": "Q4", "region": "EU", "revenue": 171}, {"quarter": "Q4", "region": "US", "revenue": 214}, {"quarter": "Q4", "region": "APAC", "revenue": 112}]});
    let tokens = json!({"type": "area", "title": "Tokens by model", "x": {"field": "month"}, "y": {"field": "tokens", "label": "Tokens"}, "series": {"field": "model"}, "stack": true,
        "rows": [{"month": "2026-07", "model": "opus", "tokens": 900000}, {"month": "2026-07", "model": "sonnet", "tokens": 600000}, {"month": "2026-08", "model": "opus", "tokens": 1100000}, {"month": "2026-08", "model": "sonnet", "tokens": 700000}, {"month": "2026-09", "model": "opus", "tokens": 1200000}, {"month": "2026-09", "model": "sonnet", "tokens": 800000}, {"month": "2026-10", "model": "opus", "tokens": 1500000}, {"month": "2026-10", "model": "sonnet", "tokens": 950000}, {"month": "2026-11", "model": "opus", "tokens": 2100000}, {"month": "2026-11", "model": "sonnet", "tokens": 700000}]});
    let build = json!({"type": "scatter", "title": "Build time against bundle size", "x": {"field": "kb", "label": "Bundle", "unit": "KB"}, "y": {"field": "s", "label": "Build", "unit": "s"}, "series": {"field": "target"},
        "rows": [{"kb": 410, "s": 12.4, "target": "web"}, {"kb": 455, "s": 13.1, "target": "web"}, {"kb": 520, "s": 15.8, "target": "web"}, {"kb": 480, "s": 13.9, "target": "web"}, {"kb": 610, "s": 18.2, "target": "desktop"}, {"kb": 700, "s": 21.5, "target": "desktop"}, {"kb": 655, "s": 19.9, "target": "desktop"}, {"kb": 735, "s": 22.8, "target": "desktop"}]});
    let week = json!({"type": "pie", "title": "Where the week went", "x": {"field": "activity"}, "y": {"field": "hours", "unit": "h"},
        "rows": [{"activity": "Coding", "hours": 21}, {"activity": "Review", "hours": 8}, {"activity": "Meetings", "hours": 6}, {"activity": "Other", "hours": 5}]});
    let delta = json!({"type": "bar", "title": "Change in build time", "x": {"field": "year"}, "y": {"field": "delta", "label": "Change", "unit": "%"},
        "rows": [{"year": 2022, "delta": 18}, {"year": 2023, "delta": -12.5}, {"year": 2024, "delta": 4}, {"year": 2025, "delta": -6}]});
    Conversation {
        id: Some("fixture-charts".into()),
        title: "How the quarter went".into(),
        project: Some("kunai".into()),
        model_label: "Opus 5.5".into(),
        turns: vec![
            turn(0, "How did latency and revenue move?", vec![
                Block::Text("Latency on the api climbed midweek and came back down; web stayed flat.".into()),
                chart("c1", lat),
                Block::Text("Revenue grew every quarter in every region, US fastest:".into()),
                chart("c2", rev),
            ]),
            turn(1, "And the rest?", vec![
                chart("c3", tokens),
                chart("c4", build),
                chart("c5", week),
                chart("c6", delta),
                Block::Text("Opus carried most of November; build time tracks bundle size closely on both targets.".into()),
            ]),
        ],
        ..Default::default()
    }
}
