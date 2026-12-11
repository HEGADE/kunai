// Package session turns raw claude.Session event streams into the app-facing
// protocol the PWA consumes: monotonically-sequenced events with a per-session
// replay buffer, permission tracking, and command handling. One claude process
// per Session; many phone connections may attach/detach without disturbing it.
package session

import (
	"encoding/json"

	"github.com/hegade/kunai/internal/project"
)

// AppEvent is a server→client frame. Every event carries a monotonic Seq within
// its session so a reconnecting client can request "everything after Seq N".
// Fields are shared across event types and omitted when empty; the client
// dispatches on T.
type AppEvent struct {
	Seq uint64 `json:"seq"`
	T   string `json:"t"`

	// "hello" (sent once on attach)
	ID string `json:"id,omitempty"`
	// Epoch identifies the process behind ID and changes on every respawn. A client
	// that sees a different epoch than the one it holds must reset its last-seen seq
	// and rebuild: the new process numbers its events from 1 again, so anything the
	// client kept would swallow the whole conversation as already-seen.
	Epoch   string `json:"epoch,omitempty"`
	Cwd     string `json:"cwd,omitempty"`
	Model   string `json:"model,omitempty"`
	Title   string `json:"title,omitempty"`
	State   string `json:"state,omitempty"`
	Mode    string `json:"mode,omitempty"`   // permission mode
	Effort  string `json:"effort,omitempty"` // reasoning effort (hello)
	CLI     string `json:"cli,omitempty"`    // which Claude account this session runs on (hello)
	HighSeq uint64 `json:"high_seq,omitempty"`
	// TurnStartedAt (hello) is when the running turn began, unix ms; 0 when idle.
	// Without it a client attaching mid-turn could only start the clock at the
	// moment it attached, so every open read "Working 0:00".
	TurnStartedAt int64      `json:"turn_started_at,omitempty"`
	Pending       []AppEvent `json:"pending,omitempty"` // unresolved permission asks
	Queued        []AppEvent `json:"queued,omitempty"`  // prompts waiting for the current turn
	// "hello": transcript byte offset where older-than-seed history begins. The
	// client pages it in on reverse scroll; 0 means nothing older to fetch.
	HistBefore int64 `json:"hist_before,omitempty"`

	// "hello": every codebase this session has been given context for.
	Projects []project.Info `json:"projects,omitempty"`

	// "project": a codebase just added to the session. Metadata only — nothing in
	// it has been read; the model reaches the files by path when it needs them.
	Project *project.Info `json:"project,omitempty"`

	// "hello" / "loop": the session's self-prompting run, if it has one. Sent on
	// every change (start, each iteration, and the ending) so a client that was
	// away can render the whole thing without keeping its own tally.
	Loop *LoopStatus `json:"loop,omitempty"`

	// "queued" / "unqueued": a prompt parked until the current turn ends. It is
	// unqueued when it starts running (a "user" event follows) or is cancelled.
	QueueID string `json:"queue_id,omitempty"`
	// Steer marks a prompt sent into the RUNNING turn (Send now). On "queued"
	// it re-announces an existing queue id: the message has gone to the agent
	// and is read at its next step, so it can no longer be cancelled. On "user"
	// it is that message landing where the agent read it, inside the turn.
	Steer bool `json:"steer,omitempty"`

	// "delta" / "thinking" / "user"
	Text string `json:"text,omitempty"`

	// From marks work that somebody other than the owner caused: set on "user",
	// "queued" and "permission" when a shared link sent it, and empty otherwise.
	//
	// It exists because approving a tool call is the one authority a guest never
	// gets, and an owner approving from a lock-screen notification sees a tool name
	// and nothing else. Without this, a guest's request for a risky action is
	// indistinguishable from one you made yourself a minute ago.
	From string `json:"from,omitempty"`

	// "user": what was attached to the prompt. Metadata only (name + type) — the
	// bytes already went to Claude and are never served back; this just lets the
	// message show what rode along with it.
	Attachments []Attachment `json:"attachments,omitempty"`

	// "assistant"
	Blocks []AppBlock `json:"blocks,omitempty"`

	// "permission" / "permission_resolved"
	RequestID   string          `json:"request_id,omitempty"`
	ToolName    string          `json:"tool_name,omitempty"`
	ToolUseID   string          `json:"tool_use_id,omitempty"`
	Input       json.RawMessage `json:"input,omitempty"`
	PermTitle   string          `json:"perm_title,omitempty"`
	Description string          `json:"description,omitempty"`
	Suggestions json.RawMessage `json:"suggestions,omitempty"`
	Behavior    string          `json:"behavior,omitempty"`

	// "hello" / "assistant" / "compact": tokens occupying the context window. On
	// hello/assistant it is the newest model call's per-call usage; on compact it
	// is the window after the summary replaced the conversation. Drives the
	// context meter. (Not on "result" — that frame's usage is cumulative over the
	// turn, not the context size.)
	ContextTokens int64 `json:"context_tokens,omitempty"`

	// "compact": the conversation was replaced by a summary. ContextTokens above
	// carries the full window afterwards (conversation plus the resident overhead
	// that never leaves), which drives the meter; PostTokens is the raw
	// conversation-only size the CLI reported, which the compaction divider shows
	// as the "after" number so it matches Claude's own /compact banner. PreTokens
	// is where it came from. The summary text itself is deliberately never sent: it
	// is the model's context, not a message anyone wrote, and dumping it in the log
	// buries the conversation.
	PreTokens  int64  `json:"pre_tokens,omitempty"`
	PostTokens int64  `json:"post_tokens,omitempty"`
	Trigger    string `json:"trigger,omitempty"` // "manual" (/compact) | "auto"

	// "result"
	IsError    bool    `json:"is_error,omitempty"`
	DurationMs int64   `json:"duration_ms,omitempty"`
	Tokens     int64   `json:"tokens,omitempty"`   // total tokens (input+output+cache) for the turn
	CostUSD    float64 `json:"cost_usd,omitempty"` // this turn's cost (see turnResult)

	// "result": how the turn's tokens break down, summed over its model calls.
	// New is what the model read fresh and cached is conversation it re-read on
	// each tool call, which is why a long turn's total runs to millions while
	// costing little — cached reads bill at a fraction of new input.
	NewTokens    int64 `json:"new_tokens,omitempty"`
	CachedTokens int64 `json:"cached_tokens,omitempty"`
	OutputTokens int64 `json:"output_tokens,omitempty"`

	// "tool_result" (ToolUseID + IsError reused from above)
	Content   string `json:"content,omitempty"`
	Truncated bool   `json:"truncated,omitempty"`

	// ParentToolUseID marks an event produced INSIDE a subagent: it is the id of
	// the Agent tool call that spawned it. Set on "assistant", "delta",
	// "thinking", and "tool_result". The client nests that work under the Agent's
	// card rather than showing it as the main agent's own, which is what it looked
	// like before this was carried.
	ParentToolUseID string `json:"parent_tool_use_id,omitempty"`
	// At is when a NESTED "assistant" frame arrived, in unix ms on the
	// server's clock, so a subagent's trace can say when each step happened
	// against AgentInfo.StartedAt (the same clock). A nested frame also
	// carries context_tokens: the subagent's own window, which a client must
	// never put on the session's meter.
	At int64 `json:"at,omitempty"`

	// "agents" (and "hello"): every subagent the session is running or has just
	// finished. The whole board each time, not a delta, so a client can never
	// drift from it. An empty board is sent as an "agents" event with no field.
	Agents []AgentInfo `json:"agents,omitempty"`

	// "error" / generic message
	Message string `json:"message,omitempty"`
	// "error": where the fix lives, for a client that can open it there.
	// "accounts" is Settings > Accounts (signedout.go).
	Fix string `json:"fix,omitempty"`

	// "rate_limit": the current usage window, when it resets, and whether the
	// last turn was allowed/limited — drives the in-chat "schedule after reset".
	Window      string `json:"window,omitempty"`
	ResetsAt    int64  `json:"resets_at,omitempty"`
	LimitStatus string `json:"limit_status,omitempty"`

	// "failover" (and "hello"): what auto-failover is doing to this session.
	// FailoverState is FailoverDeciding while it looks for an account with
	// headroom, FailoverEnded when it stops without moving the session (Message
	// says why). A successful move ends the session, so it is never announced
	// here: the replacement's hello reports the new account instead.
	//
	// This exists because a failover takes seconds -- reading each candidate's
	// quota means shelling `claude /usage` per account -- and during that window
	// the composer honestly shows the walled account with nothing happening.
	// Silence is indistinguishable from a broken feature, which is exactly how a
	// working failover got reported as not firing.
	FailoverState string `json:"failover_state,omitempty"`
	// "account_pending" (and "hello"): the account this session moves to once
	// the running turn ends, "" when the wait is over or withdrawn. A move
	// respawns the process, which would cut the turn off, so it waits.
	PendingCLI string `json:"pending_cli,omitempty"`
	// "elsewhere" (and "hello"): the conversation is also open in another
	// process, so this session is holding its prompts (elsewhere.go). Absent on
	// an "elsewhere" event means the hold was released.
	Elsewhere *Elsewhere `json:"elsewhere,omitempty"`
}

// App event type tags (the T field).
const (
	EvHello              = "hello"
	EvUser               = "user"
	EvQueued             = "queued"
	EvProject            = "project"
	EvUnqueued           = "unqueued"
	EvDelta              = "delta"
	EvThinking           = "thinking"
	EvAssistant          = "assistant"
	EvPermission         = "permission"
	EvPermissionResolved = "permission_resolved"
	EvToolResult         = "tool_result"
	EvCompact            = "compact"
	EvLoop               = "loop"
	EvMode               = "mode"
	EvResult             = "result"
	EvState              = "state"
	EvError              = "error"
	EvRateLimit          = "rate_limit"
	EvFailover           = "failover"
	EvAccountPending     = "account_pending"
	// EvElsewhere carries Elsewhere: set while the conversation is open in
	// another process and prompts are held, absent once released. Sent live
	// with no sequence number and never replayed, like agents; hello carries
	// the current state.
	EvElsewhere = "elsewhere"
	// EvAgents carries the whole subagent board (Agents). Sent live and never
	// replayed, like delta: hello carries the current board instead.
	EvAgents = "agents"
)

// Failover states carried on an EvFailover event's FailoverState.
//
// Only the in-progress state is durable (it rides on hello, so a client that
// attaches mid-decision sees it too). The end of a failover is a transient
// announcement: either the session is about to be replaced by one running on
// another account, in which case the new session's hello simply has no failover
// state, or nothing could be done and the reason is worth one line.
const (
	FailoverDeciding = "deciding"
	FailoverEnded    = "ended"
)

// DefaultPermissionMode is the mode every session starts in — new, resumed, or
// respawned. Auto lets Claude get on with safe work and stop only for what
// genuinely needs a decision: these sessions are usually driven from a phone,
// where a prompt per tool call is the difference between useful and unusable.
// It is applied when the process is spawned, so it holds from the first tool
// call; the composer can still switch any session to another mode.
const DefaultPermissionMode = "auto"

// ProviderPermissionMode is the mode a proxy-backed (provider) session starts in.
// Auto is safe here now: the native proxies handle the CLI's non-streaming Bash
// safety-classifier call correctly, so provider sessions can match Claude's default
// and get on with safe Bash without stopping for every command. The composer can
// still switch it.
const ProviderPermissionMode = "auto"

// BypassPermissionMode is YOLO: the CLI asks about nothing at all.
//
// It is not "acceptEdits turned up". The others differ in WHICH calls stop for a
// human; this one removes the stopping. Verified against a real CLI (2.1.222):
// a session spawned with it ran a Bash command with zero can_use_tool requests
// on the control channel. That is the feature, and it is also the reason
// everything below exists -- kunai has a boundary that is implemented AS a
// can_use_tool handler (the share guard), and a mode that stops the CLI asking
// does not weaken that boundary, it deletes it.
const BypassPermissionMode = "bypassPermissions"

// CLIModeFor is the mode the CLI process is actually run in for a given kunai
// mode, which is the same string for every mode except Yolo.
//
// Yolo is enforced by kunai (see Session.onPermission), not by the CLI, so the
// process runs in acceptEdits: permissive enough that nothing upstream blocks
// the work, and a mode the CLI will accept on a RUNNING session, which is the
// whole point. The CLI's own bypassPermissions can only be set at spawn -- it
// refuses a runtime switch with "the session was not launched with
// --dangerously-skip-permissions" -- so using it meant replacing the process
// every time somebody turned Yolo on, blanking the conversation while it
// reloaded. Passing --dangerously-skip-permissions on every spawn to avoid that
// is not an option either: measured against a real CLI, that flag overrides
// --permission-mode entirely, so a session in Ask stopped asking.
func CLIModeFor(mode string) string {
	if mode == BypassPermissionMode {
		return "acceptEdits"
	}
	return mode
}

// PermissionModes are the modes a session may be spawned in or switched to. The
// CLI rejects anything else, and a rejected mode is a session that starts in a
// mode nobody asked for, so a caller taking one off the wire has to check.
var PermissionModes = []string{"default", "auto", "acceptEdits", "plan", BypassPermissionMode}

// ValidPermissionMode returns mode when it is one the CLI understands, and ""
// otherwise, so a caller reads as "use it if it is real, else keep the default".
// Empty in means empty out: not choosing is not the same as choosing wrongly.
func ValidPermissionMode(mode string) string {
	for _, m := range PermissionModes {
		if mode == m {
			return mode
		}
	}
	return ""
}

// ValidGuestMode is ValidPermissionMode for anywhere a guest's work can land.
//
// Bypass is refused here whatever it is spelled, and separately from the
// ordinary validator, so the two cannot be confused at a call site: a share's
// standing mode goes through this one. The reason is mechanical rather than a
// matter of trust -- the share guard IS a can_use_tool handler, so a bypassed
// session never consults it, and a folder boundary that is never consulted is
// not a boundary. See Session.SetPermissionMode and the share create handler,
// which close the same hole from the other two directions.
func ValidGuestMode(mode string) string {
	if mode == BypassPermissionMode {
		return ""
	}
	return ValidPermissionMode(mode)
}

// Turn/session states.
const (
	StateStarting = "starting" // claude process is booting
	StateIdle     = "idle"
	StateRunning  = "running"
	StateAwaiting = "awaiting_permission"
)

// AppBlock is one content block of a full assistant message.
type AppBlock struct {
	Type  string          `json:"type"` // "text" | "tool_use" | "thinking"
	Text  string          `json:"text,omitempty"`
	ID    string          `json:"id,omitempty"`
	Name  string          `json:"name,omitempty"`
	Input json.RawMessage `json:"input,omitempty"`
}

// Command is a client→server frame.
type Command struct {
	T string `json:"t"`

	// "prompt"
	Text        string       `json:"text,omitempty"`
	Attachments []Attachment `json:"attachments,omitempty"`
	// Now hands the prompt to the running turn instead of queueing it behind
	// (steer.go). With no turn running it is an ordinary prompt.
	Now bool `json:"now,omitempty"`

	// "permission"
	RequestID string `json:"request_id,omitempty"`
	Behavior  string `json:"behavior,omitempty"` // "allow" | "deny"
	Always    bool   `json:"always,omitempty"`   // persist as a session rule
	// Answers is set only for the AskUserQuestion tool: question text -> chosen
	// answer (multi-select comma-joined). Merged into updatedInput on allow.
	Answers map[string]string `json:"answers,omitempty"`

	// "set_model"
	Model string `json:"model,omitempty"`

	// "set_mode"
	Mode string `json:"mode,omitempty"`

	// "cancel_queued" / "send_now"
	QueueID string `json:"queue_id,omitempty"`

	// "add_project"
	Path string `json:"path,omitempty"`

	// "start_loop"
	Loop *LoopConfig `json:"loop,omitempty"`
}

// Command type tags.
const (
	CmdPrompt       = "prompt"
	CmdPermission   = "permission"
	CmdInterrupt    = "interrupt"
	CmdSetModel     = "set_model"
	CmdSetMode      = "set_mode"
	CmdCancelQueued = "cancel_queued"
	CmdSendNow      = "send_now" // hand a queued prompt to the running turn
	CmdAddProject   = "add_project"
	CmdStartLoop    = "start_loop"
	CmdStopLoop     = "stop_loop"
)

// Attachment is an uploaded file/image referenced by a prompt (Phase 3). The
// server resolves ID to bytes it staged during upload.
type Attachment struct {
	ID        string `json:"id"`
	Name      string `json:"name,omitempty"`
	MediaType string `json:"media_type,omitempty"`
}

// Notification kinds: the reason kunai wants to wake a phone. They are the
// vocabulary shared by the things that raise a notification (a session, a loop,
// the thermal guard) and the server that turns one into push text, so they live
// here with the rest of the cross-package contract rather than as literals at
// each end.
//
// Every kind carries a `detail` string alongside it. That detail is always
// kunai's own description of its own state: which tool is waiting, why a loop
// ended, why the guard tripped. It is never model output or user text, which is
// what lets it ride the push channel without breaking the promise that a
// notification carries no session content.
const (
	NotifyPermission = "permission" // a tool call is waiting on you; detail is the tool's name
	NotifyDone       = "done"       // a turn finished; detail is how long it took and what it cost
	NotifyFailed     = "failed"     // a turn ended in an error; detail is how long it ran
	NotifyLoop       = "loop"       // a loop ended; detail is the limit that ended it
	NotifyThermal    = "thermal"    // the guard stopped everything; detail is why
)
