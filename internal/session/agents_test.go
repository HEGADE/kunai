package session

import (
	"encoding/json"
	"testing"
	"time"

	"github.com/hegade/kunai/internal/claude"
)

// The frames a real CLI (2.1.325) sent for three parallel agents, the third
// backgrounded, trimmed of ids nothing here reads. Recorded rather than written
// from the shapes, so the board is tested against what actually arrives.
var probeFrames = []string{
	`{"type":"system","subtype":"task_started","task_id":"t1","tool_use_id":"toolu_1","description":"Count lines in f1.txt","subagent_type":"general-purpose","is_backgrounded":false,"spawn_depth":1}`,
	`{"type":"system","subtype":"task_started","task_id":"t2","tool_use_id":"toolu_2","description":"Count lines in f2.txt","subagent_type":"general-purpose","is_backgrounded":false,"spawn_depth":1}`,
	`{"type":"system","subtype":"background_tasks_changed","tasks":[{"task_id":"t3"}]}`,
	`{"type":"system","subtype":"task_started","task_id":"t3","tool_use_id":"toolu_3","description":"List files in directory","subagent_type":"general-purpose","is_backgrounded":true,"spawn_depth":1}`,
	`{"type":"system","subtype":"task_progress","task_id":"t3","tool_use_id":"toolu_3","description":"Finding *","usage":{"total_tokens":24716,"tool_uses":1,"duration_ms":1569},"last_tool_name":"Glob"}`,
	`{"type":"system","subtype":"task_progress","task_id":"t2","tool_use_id":"toolu_2","description":"Running Count lines in f2.txt or report if missing","usage":{"total_tokens":26244,"tool_uses":1,"duration_ms":1818},"last_tool_name":"Bash"}`,
}

func frame(t *testing.T, raw string) *claude.TaskFrame {
	t.Helper()
	var f claude.TaskFrame
	if err := json.Unmarshal([]byte(raw), &f); err != nil {
		t.Fatal(err)
	}
	return &f
}

func byID(agents []AgentInfo) map[string]AgentInfo {
	m := map[string]AgentInfo{}
	for _, a := range agents {
		m[a.ID] = a
	}
	return m
}

func TestTheBoardFollowsTheCLIsOwnFrames(t *testing.T) {
	var b agentBoard
	now := time.Now()
	for _, raw := range probeFrames {
		b.apply(frame(t, raw), now)
	}
	if got := b.running(); got != 3 {
		t.Fatalf("running = %d, want all three agents", got)
	}
	a := byID(b.snapshot(now))
	if a["t1"].Title != "Count lines in f1.txt" || a["t1"].Background {
		t.Errorf("t1 = %+v, want its own title and foreground", a["t1"])
	}
	if !a["t3"].Background {
		t.Error("the backgrounded agent is not marked as one")
	}
	// What it is doing now, in the CLI's words, and how much it has done.
	if a["t2"].Activity != "Running Count lines in f2.txt or report if missing" || a["t2"].Tools != 1 || a["t2"].Tokens != 26244 {
		t.Errorf("t2 = %+v, want its live activity and usage", a["t2"])
	}

	// Handing back, then done.
	b.apply(frame(t, `{"type":"system","subtype":"task_progress","task_id":"t3","description":"List files in directory","usage":{"total_tokens":29000,"tool_uses":2,"duration_ms":2662},"last_tool_name":"SubagentHandback"}`), now)
	if got := byID(b.snapshot(now))["t3"].Activity; got != "Reporting back" {
		t.Errorf("activity = %q, want the hand-back said as that", got)
	}
	b.apply(frame(t, `{"type":"system","subtype":"task_updated","task_id":"t3","patch":{"status":"completed","end_time":1796323201935}}`), now)
	if a := byID(b.snapshot(now))["t3"]; a.Running || a.Status != "completed" || a.Activity != "" {
		t.Errorf("t3 = %+v, want it finished with no activity left on it", a)
	}
	if got := b.running(); got != 2 {
		t.Errorf("running = %d after one finished, want 2", got)
	}
}

// The whole reason the board reads task frames and not tool calls: a background
// agent's tool_result arrives the moment it is LAUNCHED. Ending a turn settles
// the foreground agents, which always report back first, and must leave a
// background one running.
func TestEndingATurnLeavesBackgroundAgentsRunning(t *testing.T) {
	var b agentBoard
	now := time.Now()
	for _, raw := range probeFrames {
		b.apply(frame(t, raw), now)
	}
	b.endTurn(now)
	a := byID(b.snapshot(now))
	if a["t1"].Running || a["t2"].Running {
		t.Error("a foreground agent is still running after its turn ended")
	}
	if !a["t3"].Running {
		t.Error("the background agent was ended with the turn that launched it")
	}
}

// A background agent whose ending was never reported would otherwise sit on the
// board for the life of the session.
func TestTheBackgroundListEndsAnAgentItNoLongerHas(t *testing.T) {
	var b agentBoard
	now := time.Now()
	for _, raw := range probeFrames {
		b.apply(frame(t, raw), now)
	}
	b.apply(frame(t, `{"type":"system","subtype":"background_tasks_changed","tasks":[]}`), now)
	if byID(b.snapshot(now))["t3"].Running {
		t.Error("the CLI says nothing is running in the background, and the board disagrees")
	}
}

// Elapsed is measured on the server at send time, so a phone with a wrong clock
// still counts right; a finished agent's stops at its end.
func TestElapsedIsTheServersAndStopsWhenDone(t *testing.T) {
	var b agentBoard
	t0 := time.Now()
	b.apply(frame(t, probeFrames[0]), t0)
	if got := byID(b.snapshot(t0.Add(5 * time.Second)))["t1"].ElapsedMs; got != 5000 {
		t.Errorf("elapsed = %d, want 5000", got)
	}
	b.apply(frame(t, `{"type":"system","subtype":"task_notification","task_id":"t1","status":"completed"}`), t0.Add(7*time.Second))
	if got := byID(b.snapshot(t0.Add(30 * time.Second)))["t1"].ElapsedMs; got != 7000 {
		t.Errorf("elapsed after finishing = %d, want it frozen at 7000", got)
	}
}

func TestFinishedAgentsAgeOutAndRunningOnesNever(t *testing.T) {
	var b agentBoard
	t0 := time.Now()
	b.apply(frame(t, probeFrames[0]), t0)
	b.apply(frame(t, probeFrames[1]), t0)
	b.apply(frame(t, `{"type":"system","subtype":"task_notification","task_id":"t1","status":"completed"}`), t0)
	b.prune(t0.Add(agentKeep + time.Second))
	a := byID(b.snapshot(t0))
	if _, kept := a["t1"]; kept {
		t.Error("a long-finished agent is still on the board")
	}
	if _, kept := a["t2"]; !kept {
		t.Error("a running agent was pruned")
	}
}

// Progress fires on every tool call of every agent, so the board goes out live
// and never into the replay ring, where it would evict real conversation. A
// client attaching late gets it from hello instead.
func TestTheBoardIsNotReplayedButHelloCarriesIt(t *testing.T) {
	s := &Session{buf: newRing(16), subs: map[*Subscriber]struct{}{}}
	for _, raw := range probeFrames {
		f := frame(t, raw)
		s.updateAgents(func(b *agentBoard, now time.Time) bool { return b.apply(f, now) })
	}
	hello, backlog, _ := s.Attach(0)
	if len(backlog) != 0 || s.seq != 0 {
		t.Errorf("%d board events went into the replay ring (seq %d)", len(backlog), s.seq)
	}
	if len(hello.Agents) != 3 {
		t.Errorf("hello carries %d agents, want the 3 running", len(hello.Agents))
	}
	if s.Meta().RunningAgents != 3 {
		t.Errorf("Meta.RunningAgents = %d, want 3", s.Meta().RunningAgents)
	}
}
