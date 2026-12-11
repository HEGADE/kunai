package session

import (
	"time"

	"github.com/hegade/kunai/internal/claude"
)

// The subagents a session is running, as the composer shows them.
//
// The CLI reports every agent through system task_* frames, and kunai dropped
// all of them as unknown, so nothing on screen could say an agent was working:
// three agents reading for five minutes looked like a turn that had stalled.
// This board is fed by those frames and nothing else. It does not infer an
// agent from its Agent tool call, because a BACKGROUND agent's tool_result
// arrives the moment it is launched, so "no result yet" calls it finished while
// it is still running -- the exact case that most needs showing.
//
// It belongs to the session rather than the turn for the same reason: a
// background agent outlives the turn that started it.
//
// Progress fires on every tool call of every agent, so it is sent live and kept
// OUT of the replay ring, like streaming deltas; hello carries the board, which
// is all a client attaching late needs.

// updateAgents changes the board and, if anything a client shows changed, sends
// the whole board. Emitted without a sequence number so it never enters the
// replay ring (see the note above).
func (s *Session) updateAgents(fn func(*agentBoard, time.Time) bool) {
	s.mu.Lock()
	defer s.mu.Unlock()
	now := time.Now()
	if !fn(&s.agents, now) {
		return
	}
	s.emitLocked(AppEvent{T: EvAgents, Agents: s.agents.snapshot(now)})
}

// AgentInfo is one subagent, as the client renders it.
type AgentInfo struct {
	ID        string `json:"id"`
	ToolUseID string `json:"tool_use_id,omitempty"`
	// Title is what the agent was asked to do.
	Title string `json:"title"`
	// Activity is what it is doing now, in the CLI's own words.
	Activity   string `json:"activity,omitempty"`
	Kind       string `json:"kind,omitempty"` // subagent_type
	Background bool   `json:"background,omitempty"`
	// Depth is 1 for an agent the main agent started, 2 for one that agent
	// started, and so on.
	Depth  int   `json:"depth,omitempty"`
	Tools  int   `json:"tools,omitempty"`
	Tokens int64 `json:"tokens,omitempty"`
	// ElapsedMs is measured on the server when the board is sent, so a phone
	// whose clock disagrees with the machine's still counts correctly: it adds
	// only the time since it received this.
	ElapsedMs int64 `json:"elapsed_ms"`
	// StartedAt is when the board first heard of it, unix ms on the server's
	// clock: the origin a nested frame's "at" is measured from.
	StartedAt int64  `json:"started_at,omitempty"`
	Running   bool   `json:"running"`
	Status    string `json:"status,omitempty"`
}

type agentEntry struct {
	info    AgentInfo
	started time.Time
	ended   time.Time
}

// agentKeep is how long a finished agent stays on the board. The client shows a
// finished row only briefly; this is just the bound on what is carried.
const agentKeep = time.Minute

// agentCap bounds the board, so a session that fans out to hundreds of agents
// over a day cannot grow it without limit.
const agentCap = 64

type agentBoard struct {
	byID  map[string]*agentEntry
	order []string
}

// apply folds one frame into the board and reports whether anything a client
// would show has changed.
func (b *agentBoard) apply(f *claude.TaskFrame, now time.Time) bool {
	if f == nil {
		return false
	}
	if b.byID == nil {
		b.byID = map[string]*agentEntry{}
	}
	if f.Subtype == claude.SubBackgroundTasksList {
		return b.reconcileBackground(f, now)
	}
	if f.TaskID == "" {
		return false
	}
	e := b.byID[f.TaskID]
	if e == nil {
		// Started, or first heard of mid-flight (a progress frame for an agent
		// whose start was missed still deserves a row).
		e = &agentEntry{started: now, info: AgentInfo{ID: f.TaskID, Running: true, Status: "running", StartedAt: now.UnixMilli()}}
		b.byID[f.TaskID] = e
		b.order = append(b.order, f.TaskID)
	}
	if f.ToolUseID != "" {
		e.info.ToolUseID = f.ToolUseID
	}
	if f.SubagentType != "" {
		e.info.Kind = f.SubagentType
	}
	if f.Usage != nil {
		e.info.Tools = f.Usage.ToolUses
		e.info.Tokens = f.Usage.TotalTokens
	}

	switch f.Subtype {
	case claude.SubTaskStarted:
		e.info.Title = f.Description
		e.info.Background = f.IsBackgrounded
		e.info.Depth = f.SpawnDepth
	case claude.SubTaskProgress:
		if e.info.Title == "" {
			e.info.Title = f.Description
		}
		e.info.Activity = activityOf(f, e.info.Title)
	case claude.SubTaskUpdated:
		if f.Patch != nil && f.Patch.Status != "" {
			b.setStatus(e, f.Patch.Status, now)
		}
	case claude.SubTaskNotification:
		status := f.Status
		if status == "" {
			status = "completed"
		}
		b.setStatus(e, status, now)
	}
	b.prune(now)
	return true
}

// activityOf says what an agent is doing, in the CLI's words where it gave any.
// The last progress frame repeats the agent's own title, since it has finished
// its work and is handing the answer back, which reads better said as that.
func activityOf(f *claude.TaskFrame, title string) string {
	if f.LastToolName == "SubagentHandback" {
		return "Reporting back"
	}
	if f.Description == title {
		return ""
	}
	return f.Description
}

func (b *agentBoard) setStatus(e *agentEntry, status string, now time.Time) {
	e.info.Status = status
	running := status == "running" || status == "pending"
	if e.info.Running && !running {
		e.ended = now
		e.info.Activity = ""
	}
	e.info.Running = running
}

// reconcileBackground ends any background agent the CLI no longer lists as
// running. The task frames normally say so themselves; this is the backstop for
// one whose ending was never reported, which would otherwise sit on the board
// for the life of the session.
func (b *agentBoard) reconcileBackground(f *claude.TaskFrame, now time.Time) bool {
	live := map[string]bool{}
	for _, t := range f.Tasks {
		live[t.TaskID] = true
	}
	changed := false
	for _, e := range b.byID {
		if e.info.Background && e.info.Running && !live[e.info.ID] {
			b.setStatus(e, "completed", now)
			changed = true
		}
	}
	return changed
}

// endTurn settles the foreground agents when a turn ends. A foreground agent
// always reports back before its turn finishes, so one still marked running
// then is one whose ending was lost (an interrupt, a CLI that never sent it),
// and leaving it would show work happening that is not. Background agents are
// untouched: outliving the turn is what they are for.
func (b *agentBoard) endTurn(now time.Time) bool {
	changed := false
	for _, e := range b.byID {
		if e.info.Running && !e.info.Background {
			b.setStatus(e, "stopped", now)
			changed = true
		}
	}
	return changed
}

// stopAll ends every agent, for a process that has gone: nothing it started can
// still be running.
func (b *agentBoard) stopAll(now time.Time) bool {
	changed := false
	for _, e := range b.byID {
		if e.info.Running {
			b.setStatus(e, "stopped", now)
			changed = true
		}
	}
	return changed
}

func (b *agentBoard) prune(now time.Time) {
	keep := b.order[:0]
	for _, id := range b.order {
		e := b.byID[id]
		if e == nil {
			continue
		}
		if !e.info.Running && now.Sub(e.ended) > agentKeep {
			delete(b.byID, id)
			continue
		}
		keep = append(keep, id)
	}
	b.order = keep
	// Over the cap, finished agents go first, oldest first; a running one is
	// never dropped, since that is the row somebody is looking for.
	for len(b.order) > agentCap {
		dropped := false
		for i, id := range b.order {
			if !b.byID[id].info.Running {
				delete(b.byID, id)
				b.order = append(b.order[:i], b.order[i+1:]...)
				dropped = true
				break
			}
		}
		if !dropped {
			break
		}
	}
}

// snapshot is the board as sent, in the order the agents started.
func (b *agentBoard) snapshot(now time.Time) []AgentInfo {
	out := make([]AgentInfo, 0, len(b.order))
	for _, id := range b.order {
		e := b.byID[id]
		if e == nil {
			continue
		}
		info := e.info
		end := now
		if !info.Running {
			end = e.ended
		}
		info.ElapsedMs = end.Sub(e.started).Milliseconds()
		out = append(out, info)
	}
	return out
}

// running counts the agents still working, for the session list.
func (b *agentBoard) running() int {
	n := 0
	for _, e := range b.byID {
		if e.info.Running {
			n++
		}
	}
	return n
}
