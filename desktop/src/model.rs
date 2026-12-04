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
}

#[derive(Clone, Debug)]
pub struct Turn {
    pub user: Option<UserMessage>,
    /// The agent's reply in order: prose, groups of tool steps, file diffs.
    pub blocks: Vec<Block>,
    pub duration_ms: Option<u64>,
}

#[derive(Clone, Debug)]
pub struct UserMessage {
    pub text: String,
    pub attachments: Vec<String>,
}

#[derive(Clone, Debug)]
pub enum Block {
    /// Markdown from the model.
    Text(String),
    /// A run of tool calls, shown folded as "Worked for 1m 42s · 4 steps".
    Steps { summary: String, steps: Vec<Step> },
    Diff(FileDiff),
}

#[derive(Clone, Debug)]
pub struct Step {
    pub kind: StepKind,
    /// "Read", "Ran", "Edited", "Tested".
    pub verb: String,
    /// A path or a command, shown in mono.
    pub target: String,
    /// Right-hand note: "52 lines", "+71 −20", "passed".
    pub note: Option<String>,
    pub ok: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepKind {
    Read,
    Run,
    Edit,
    Check,
    Other,
}

#[derive(Clone, Debug)]
pub struct FileDiff {
    pub path: String,
    pub added: u32,
    pub removed: u32,
    pub lines: Vec<DiffLine>,
}

#[derive(Clone, Debug)]
pub struct DiffLine {
    pub kind: DiffKind,
    pub number: Option<u32>,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffKind {
    Context,
    Added,
    Removed,
}

#[derive(Clone, Debug)]
pub struct LiveActivity {
    pub label: String,
    pub elapsed_ms: u64,
}

#[derive(Clone, Debug)]
pub struct AgentRun {
    pub id: Id,
    pub title: String,
    pub activity: String,
    pub elapsed_ms: u64,
    pub running: bool,
}

#[derive(Clone, Debug)]
pub struct Queued {
    pub id: Id,
    pub text: String,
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
}

/// The reference screen's conversation (the approved Calm mockup), so either
/// half can be built and screenshot without a server.
pub fn fixture() -> Conversation {
    let step = |kind, verb: &str, target: &str, note: &str, ok| Step {
        kind,
        verb: verb.into(),
        target: target.into(),
        note: Some(note.into()),
        ok,
    };
    Conversation {
        id: Some("fixture".into()),
        title: "Ring buffer stops copying".into(),
        project: Some("kunai".into()),
        running: true,
        model_label: "Opus 5.5".into(),
        effort_label: Some("High".into()),
        context: Some(0.62),
        turns: vec![Turn {
            user: Some(UserMessage {
                text: "The session ring preallocates 8000 slots and shifts the whole slice on every add once it's full. Make it grow lazily and go circular.".into(),
                attachments: vec![],
            }),
            blocks: vec![
                Block::Steps {
                    summary: "Worked for 1m 42s".into(),
                    steps: vec![
                        step(StepKind::Read, "Read", "internal/session/ring.go", "52 lines", None),
                        step(StepKind::Run, "Ran", "go test -bench RingAdd ./internal/session", "0.49 ms per add", None),
                        step(StepKind::Edit, "Edited", "internal/session/ring.go", "+71 −20", Some(true)),
                        step(StepKind::Check, "Tested", "go test ./internal/session", "passed", Some(true)),
                    ],
                },
                Block::Text("Each `AppEvent` is 744 bytes, so an empty session reserved 5.7 MB before it held anything, and a full one moved all of it on every new event.\n\nThe ring now keeps a head index and grows as events arrive. Adding to a full ring takes **78 ns instead of 0.49 ms**, and an idle session costs about 48 KB.".into()),
                Block::Diff(FileDiff {
                    path: "internal/session/ring.go".into(),
                    added: 71,
                    removed: 20,
                    lines: vec![
                        DiffLine { kind: DiffKind::Removed, number: Some(36), text: "\t\tcopy(r.buf, r.buf[1:])".into() },
                        DiffLine { kind: DiffKind::Removed, number: Some(37), text: "\t\tr.buf[len(r.buf)-1] = ev".into() },
                        DiffLine { kind: DiffKind::Added, number: Some(36), text: "\t\tr.buf[r.head] = ev".into() },
                        DiffLine { kind: DiffKind::Added, number: Some(37), text: "\t\tr.head = (r.head + 1) % len(r.buf)".into() },
                    ],
                }),
            ],
            duration_ms: None,
        }],
        live: Some(LiveActivity { label: "Writing the wrap-around test".into(), elapsed_ms: 24_000 }),
        agents: vec![
            AgentRun { id: "a1".into(), title: "Every caller of ring.since".into(), activity: "grep \"since(\" internal/".into(), elapsed_ms: 41_000, running: true },
            AgentRun { id: "a2".into(), title: "Benchmark the new add".into(), activity: "go test -bench .".into(), elapsed_ms: 12_000, running: true },
        ],
        queued: vec![Queued { id: "q1".into(), text: "Then push it to nightly".into() }],
        pending: vec![],
    }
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
