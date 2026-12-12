// Wire types: the JSON the server speaks. They mirror
// internal/session/protocol.go (AppEvent, Command), internal/session Meta,
// internal/server HistoryEntry/Stats/Usage and web/src/lib/types.ts. Only the
// fields this client reads are declared; serde ignores the rest, so a server
// that grows a field never breaks the app.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One server->client frame. AppEvent is one flat struct shared by every tag
/// (`t`), so every field is optional here too.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct AppEvent {
    pub seq: u64,
    pub t: String,

    // hello
    pub id: String,
    pub epoch: String,
    pub cwd: String,
    pub model: String,
    pub title: String,
    pub state: String,
    pub mode: String,
    pub effort: String,
    pub cli: String,
    pub high_seq: u64,
    /// hello: when the running turn began (unix ms); 0 when idle.
    pub turn_started_at: i64,
    pub pending: Vec<AppEvent>,
    pub queued: Vec<AppEvent>,
    /// Transcript byte offset older-than-seed history begins before; 0 when
    /// there is nothing older to page in.
    pub hist_before: i64,

    // queued / unqueued
    pub queue_id: String,
    /// queued: re-announced once Send now handed it to the running turn (it
    /// can no longer be cancelled). user: that message, read mid-turn.
    pub steer: bool,

    // delta / thinking / user
    pub text: String,
    pub attachments: Vec<Attachment>,

    // assistant
    pub blocks: Vec<AppBlock>,

    // permission
    pub request_id: String,
    pub tool_name: String,
    pub tool_use_id: String,
    pub input: Option<Value>,
    pub perm_title: String,
    pub description: String,

    pub context_tokens: i64,

    // result
    pub is_error: bool,
    pub duration_ms: i64,
    pub tokens: i64,
    pub cost_usd: f64,
    pub new_tokens: i64,
    pub cached_tokens: i64,
    pub output_tokens: i64,

    // compact
    pub pre_tokens: i64,
    pub post_tokens: i64,
    pub trigger: String,

    // project
    pub project: Option<ProjectInfo>,

    // tool_result
    pub content: String,
    pub truncated: bool,

    pub parent_tool_use_id: String,
    /// A nested assistant frame: when it arrived (unix ms, server clock).
    pub at: i64,

    // agents / hello
    pub agents: Vec<AgentInfo>,

    // hello / loop (`loop` is a Rust keyword)
    #[serde(rename = "loop")]
    pub loop_: Option<LoopStatus>,

    // error / failover (why a failover stopped without moving the session)
    pub message: String,
    /// error: where the fix lives ("accounts": Settings > Accounts).
    pub fix: String,

    // hello / failover: "deciding" while auto-failover looks for an account
    // with headroom, else empty.
    pub failover_state: String,

    // hello / account_pending: the account a switch waits to move the session
    // to once it has finished what it is doing; empty when none waits.
    pub pending_cli: String,

    // hello / elsewhere: the conversation is also open in another `claude`
    // process, so the session holds its prompts. Absent on an `elsewhere`
    // event means the hold was released.
    pub elsewhere: Option<Elsewhere>,
}

/// Another process that has the same conversation open: the server's
/// `session.Elsewhere`, on a socket event and on a refused resume.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Elsewhere {
    /// An interactive terminal `claude`; otherwise another program driving
    /// the CLI (a `claude -p`, another kunai).
    pub terminal: bool,
    pub pid: i64,
    /// How long ago that process was last active, measured on the server when
    /// it answered; 0 when unknown.
    pub ago_ms: i64,
}

impl AppEvent {
    pub fn parse(s: &str) -> serde_json::Result<AppEvent> {
        serde_json::from_str(s)
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct AppBlock {
    #[serde(rename = "type")]
    pub kind: String,
    pub text: String,
    pub id: String,
    pub name: String,
    pub input: Option<Value>,
    /// Not on the wire: a nested block's arrival (unix ms, server clock),
    /// copied from its frame so a trace can time each step.
    #[serde(skip)]
    pub at: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Attachment {
    pub id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub media_type: String,
    /// What the server did to make it sendable ("resized"); never sent back.
    #[serde(skip_serializing)]
    pub note: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct AgentInfo {
    pub id: String,
    pub tool_use_id: String,
    pub title: String,
    pub activity: String,
    /// The subagent's type ("general-purpose"); empty for a background shell
    /// command, which the CLI reports through the same task frames.
    pub kind: String,
    pub background: bool,
    pub elapsed_ms: i64,
    /// When the board first heard of it (unix ms, server clock).
    pub started_at: i64,
    /// task_progress: tool calls so far.
    pub tools: i64,
    pub running: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct LoopStatus {
    pub state: String,
    pub prompt: String,
    pub promise: String,
    pub iteration: i64,
    pub max_iters: i64,
    pub spent_usd: f64,
    pub max_usd: f64,
    pub reason: String,
}

/// A codebase the session has context for (project.Info), the fields shown.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct ProjectInfo {
    pub name: String,
    pub path: String,
}

/// GET /api/sessions/{id}/history?before=N: one page of older turns.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct OlderTurns {
    pub events: Vec<AppEvent>,
    pub older: i64,
}

/// GET /api/sessions/{id}/checkpoints: a turn with a pre-turn snapshot.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Checkpoint {
    pub seq: u64,
}

/// GET /api/sessions/{id}/revert?seq=N: what a revert would change, asked of git.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct RevertPreview {
    pub changed: Vec<RevertChange>,
    pub removed: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct RevertChange {
    pub status: String,
    pub path: String,
}

/// POST /api/sessions/{id}/revert: the safety ref that undoes it.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct RevertResult {
    pub safety_ref: String,
}

/// A client->server frame (session.Command).
#[derive(Clone, Debug, Default, Serialize)]
pub struct Command {
    pub t: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub queue_id: String,
    // permission: the answer to an ask (session.Command RequestID/Behavior/Always)
    #[serde(skip_serializing_if = "String::is_empty")]
    pub request_id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub behavior: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub always: bool,
    /// AskUserQuestion only: question text -> chosen answer (comma-joined).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answers: Option<std::collections::BTreeMap<String, String>>,
    // set_model / set_mode
    #[serde(skip_serializing_if = "String::is_empty")]
    pub model: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub mode: String,
    // add_project: the folder to hand the session
    #[serde(skip_serializing_if = "String::is_empty")]
    pub path: String,
    // start_loop: the loop's task and limits (session.LoopConfig)
    #[serde(rename = "loop", skip_serializing_if = "Option::is_none")]
    pub loop_config: Option<Value>,
}

impl Command {
    /// Hands another codebase to the session (the web's ChatConnection.addProject).
    pub fn add_project(path: impl Into<String>) -> Self {
        Command { t: "add_project".into(), path: path.into(), ..Default::default() }
    }
    /// Starts a self-prompting run: {prompt, promise, max_iters, max_usd}.
    pub fn start_loop(config: Value) -> Self {
        Command { t: "start_loop".into(), loop_config: Some(config), ..Default::default() }
    }
    pub fn stop_loop() -> Self {
        Command { t: "stop_loop".into(), ..Default::default() }
    }
    pub fn prompt(text: impl Into<String>) -> Self {
        Command { t: "prompt".into(), text: text.into(), ..Default::default() }
    }
    pub fn interrupt() -> Self {
        Command { t: "interrupt".into(), ..Default::default() }
    }
    /// What the web's ChatConnection.resolve sends: allow or deny one ask,
    /// `always` making it a rule for the rest of the session.
    pub fn permission(request_id: impl Into<String>, allow: bool, always: bool) -> Self {
        Command {
            t: "permission".into(),
            request_id: request_id.into(),
            behavior: if allow { "allow" } else { "deny" }.into(),
            always,
            ..Default::default()
        }
    }
    /// Switches the model for the next turns; the CLI applies it live.
    pub fn set_model(model: impl Into<String>) -> Self {
        Command { t: "set_model".into(), model: model.into(), ..Default::default() }
    }
    /// Asks for a permission mode. Not applied locally: the server can refuse
    /// (a shared session cannot go Yolo) and echoes a `mode` event when it does not.
    pub fn set_mode(mode: impl Into<String>) -> Self {
        Command { t: "set_mode".into(), mode: mode.into(), ..Default::default() }
    }
    /// A prompt with files that were uploaded first (POST /api/upload).
    pub fn prompt_with(text: impl Into<String>, attachments: Vec<Attachment>) -> Self {
        Command { t: "prompt".into(), text: text.into(), attachments, ..Default::default() }
    }
    /// The answer to an AskUserQuestion: an allow carrying the chosen answers.
    pub fn answer(request_id: impl Into<String>, answers: std::collections::BTreeMap<String, String>) -> Self {
        Command { answers: Some(answers), ..Command::permission(request_id, true, false) }
    }
    /// What the web's ChatConnection.sendNow sends: hand a queued prompt to the
    /// running turn, which reads it at its next step.
    pub fn send_now(queue_id: impl Into<String>) -> Self {
        Command { t: "send_now".into(), queue_id: queue_id.into(), ..Default::default() }
    }
    /// What the web's ChatConnection.cancelQueued sends.
    pub fn cancel_queued(queue_id: impl Into<String>) -> Self {
        Command { t: "cancel_queued".into(), queue_id: queue_id.into(), ..Default::default() }
    }
}

/// GET /api/sessions: a live session.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Meta {
    /// Which machine of the fleet it is on ("" for the one the app was started
    /// against), tagged when fetched; never on the wire.
    #[serde(skip)]
    pub machine: String,
    pub id: String,
    pub cwd: String,
    pub model: String,
    pub effort: String,
    pub cli: String,
    pub title: String,
    pub state: String,
    pub turn_started_at: i64,
    pub turn_ended_at: i64,
    pub running_agents: i64,
    /// An account switch asked for mid-turn, waiting for the turn to end.
    pub pending_cli: String,
    pub pinned: bool,
    pub workspace: String,
    pub repo: String,
    pub project: String,
    pub branch: String,
    pub review: bool,
    /// How many codebases the session holds (more than one makes naming its
    /// workspace worth offering).
    pub projects: i64,
    /// Parked on the snoozed shelf until this time (unix ms), and when it was
    /// parked; 0 for not.
    pub snoozed_until: i64,
    pub snoozed_at: i64,
    /// The session that delegated this one ("" for an ordinary session), and
    /// the delegation it answers (internal/delegate).
    pub parent: String,
    pub delegate: Option<DelegateTag>,
}

/// Which delegate call started a session, on what, and how it is going.
/// Mirrors internal/session DelegateTag.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct DelegateTag {
    pub tool_use_id: String,
    pub account: String,
    pub kind: String,
    pub model: String,
    pub mode: String,
    pub branch: String,
    pub state: String,
}

/// GET /api/history: a past session (a transcript on disk).
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct HistoryEntry {
    /// Which machine of the fleet it is on ("" for the one the app was started
    /// against), tagged when fetched; never on the wire.
    #[serde(skip)]
    pub machine: String,
    pub id: String,
    pub cwd: String,
    pub title: String,
    pub cli: String,
    pub mtime: String,
    pub pinned: bool,
    pub workspace: String,
    pub repo: String,
    pub project: String,
    pub branch: String,
    pub review: bool,
    pub snoozed_until: i64,
    pub snoozed_at: i64,
    /// The folder it ran in is gone (a test probe, usually): not shown.
    pub cwd_gone: bool,
    pub parent: String,
    pub delegate: Option<DelegateTag>,
}

/// A model-tagged capacity, so a delayed stats update cannot resize a new model.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct ProviderContextWindow {
    pub model: String,
    pub window: i64,
}

/// GET /api/stats, the few fields the shell shows.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Stats {
    pub hostname: String,
    pub clis: Vec<String>,
    pub model_versions: std::collections::HashMap<String, String>,
    /// Provider name -> the model it serves ("Codex" -> "gpt-5.4").
    pub provider_models: std::collections::HashMap<String, String>,
    pub provider_context_windows: std::collections::HashMap<String, ProviderContextWindow>,
    /// Provider name -> which product it is ("codex", "grok", "glm", "kimi").
    pub provider_kinds: std::collections::HashMap<String, String>,
    /// The battery; None on a machine without one, which shows no glyph and
    /// no Power page.
    pub power: Option<Power>,
    /// The machine's power alert policy, beside its battery.
    pub power_alerts: Option<PowerSettings>,
}

/// One battery reading (internal/power Status). Zero is a field the platform
/// cannot provide.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct Power {
    pub level: i64,
    /// "battery" or "ac".
    pub source: String,
    pub charging: bool,
    /// On battery: time to empty. 0 is "not known yet".
    pub minutes_left: i64,
    /// Charging: time to full (to the charge limit, on Linux).
    pub minutes_to_full: i64,
    /// Full charge as a percentage of design ("91% of new").
    pub capacity: i64,
    pub cycles: i64,
    /// The Linux charge limit, read only.
    pub limit: i64,
    /// A Mac's adapter wattage, 0 when none.
    pub adapter_w: i64,
    /// A Mac's own verdict: "Normal", "Service Recommended".
    pub condition: String,
}

impl Power {
    pub fn on_battery(&self) -> bool {
        self.source == "battery"
    }
}

/// A machine's power alert policy (internal/power Settings, GET/PUT /api/power).
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct PowerSettings {
    pub unplugged: bool,
    pub replugged: bool,
    pub low: bool,
    pub low_at: i64,
    pub critical: bool,
    pub critical_at: i64,
    pub stop_at_critical: bool,
    pub offline: bool,
    pub phone: bool,
    pub telegram: bool,
    pub desktop: bool,
}

impl Default for PowerSettings {
    /// The server's defaults (power.DefaultSettings), for a reading that
    /// arrived without its settings.
    fn default() -> Self {
        Self {
            unplugged: true,
            replugged: false,
            low: true,
            low_at: 20,
            critical: true,
            critical_at: 5,
            stop_at_critical: false,
            offline: true,
            phone: true,
            telegram: true,
            desktop: true,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct UsageWindow {
    pub percent: f64,
    pub resets_at: i64,
    /// How long the window is, in seconds (0 from an older server). A
    /// ChatGPT plan's one ~30-day window lands in `weekly` and is not a week.
    pub window_secs: i64,
}

/// GET /api/usage: the account's quota windows, or why there are none.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Usage {
    pub session: Option<UsageWindow>,
    pub weekly: Option<UsageWindow>,
    /// A sentence, for a client that shows only this.
    pub unavailable: String,
    /// Two words for the account's state ("Signed out"); empty from an
    /// older server, which sent only `unavailable`.
    pub status: String,
    /// What to do about it, short ("run grok on linux to sign in").
    pub fix: String,
    /// The precise reason, for a hover.
    pub detail: String,
    pub cli: String,
}

/// POST /api/sessions body. `resume` continues a transcript (what the web's
/// resumeById does for a Recent row).
#[derive(Clone, Debug, Default, Serialize)]
pub struct CreateSession {
    pub cwd: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub model: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub effort: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub mode: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub resume: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub cli: String,
    /// A worktree made by POST /api/worktrees; the server makes it the cwd.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub worktree: String,
    /// The upstream model to run when `cli` names a provider (glm-5.4).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub provider_model: String,
    /// Ask the server to refuse a resume, saying why, when the conversation
    /// is open in another `claude` process right now (rest::OpenElsewhere).
    #[serde(skip_serializing_if = "is_false")]
    pub check_elsewhere: bool,
    /// "Open anyway": resume although another process has it open.
    #[serde(skip_serializing_if = "is_false")]
    pub ignore_elsewhere: bool,
    /// "Open a copy": continue `resume` as a fork under a new id, so the
    /// original transcript is never written by this session.
    #[serde(skip_serializing_if = "is_false")]
    pub fork: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hello_with_loop_and_agents() {
        let ev = AppEvent::parse(
            r#"{"seq":0,"t":"hello","id":"abc","state":"running","high_seq":12,
               "queued":[{"seq":0,"t":"queued","queue_id":"q1","text":"next"}],
               "agents":[{"id":"a","title":"look","elapsed_ms":40,"running":true}],
               "loop":{"state":"running","prompt":"p","iteration":4,"max_iters":20,"spent_usd":0,"max_usd":5},
               "unknown_field":true}"#,
        )
        .unwrap();
        assert_eq!(ev.t, "hello");
        assert_eq!(ev.high_seq, 12);
        assert_eq!(ev.queued[0].queue_id, "q1");
        assert_eq!(ev.agents[0].title, "look");
        assert_eq!(ev.loop_.unwrap().iteration, 4);
    }

    #[test]
    fn commands_serialize_like_the_web() {
        assert_eq!(serde_json::to_string(&Command::interrupt()).unwrap(), r#"{"t":"interrupt"}"#);
        assert_eq!(
            serde_json::to_string(&Command::cancel_queued("q1")).unwrap(),
            r#"{"t":"cancel_queued","queue_id":"q1"}"#
        );
    }
}
