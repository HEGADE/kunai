package session

import (
	"encoding/json"
	"errors"
	"os"
	"path/filepath"
	"sync"
	"testing"
	"time"

	"github.com/hegade/kunai/internal/claude"
)

// fakeDriver feeds canned claude events into a Session and records commands.
type fakeDriver struct {
	events chan claude.Event

	done      chan struct{}
	closeOnce sync.Once

	mu        sync.Mutex
	resolved  map[string]claude.PermissionResult
	prompts   []string
	interrupt int
	steers    []string // uuids of messages written into a running turn
}

func newFakeDriver() *fakeDriver {
	return &fakeDriver{events: make(chan claude.Event, 64), done: make(chan struct{}), resolved: map[string]claude.PermissionResult{}}
}

func (f *fakeDriver) Events() <-chan claude.Event { return f.events }

// errFakeClosed mirrors what the real driver returns once its process is gone:
// "claude: session closed". The fake used to accept sends for ever and close its
// channel twice, neither of which the real one does, and the difference hid a
// prompt that was claimed as a running turn and then refused.
var errFakeClosed = errors.New("claude: session closed")

func (f *fakeDriver) SendUser(content any) error {
	return f.send("")
}
func (f *fakeDriver) SendUserSteer(content any, uuid string) error {
	f.mu.Lock()
	f.steers = append(f.steers, uuid)
	f.mu.Unlock()
	return f.send(content.(string))
}
func (f *fakeDriver) SendUserText(text string) error {
	return f.send(text)
}
func (f *fakeDriver) send(text string) error {
	select {
	case <-f.done:
		return errFakeClosed
	default:
	}
	f.mu.Lock()
	f.prompts = append(f.prompts, text)
	f.mu.Unlock()
	return nil
}
func (f *fakeDriver) Resolve(requestID string, r claude.PermissionResult) error {
	f.mu.Lock()
	f.resolved[requestID] = r
	f.mu.Unlock()
	return nil
}
func (f *fakeDriver) Interrupt() error {
	f.mu.Lock()
	f.interrupt++
	f.mu.Unlock()
	return nil
}
func (f *fakeDriver) SetModel(model string) error         { return nil }
func (f *fakeDriver) SetPermissionMode(mode string) error { return nil }

// Close is idempotent, as the real driver's is (closeOnce): a session closed
// twice is ordinary, not a panic.
// PID is 0: the fake has no process, and a session with no process owns no
// listening ports, which is the honest answer for a test double.
func (f *fakeDriver) PID() int { return 0 }

func (f *fakeDriver) Close() error {
	f.closeOnce.Do(func() { close(f.done); close(f.events) })
	return nil
}

// drain reads n events from a Subscriber (fails the test on timeout).
func drain(t *testing.T, sub *Subscriber, n int) []AppEvent {
	t.Helper()
	out := make([]AppEvent, 0, n)
	for i := 0; i < n; i++ {
		select {
		case ev := <-sub.ch:
			out = append(out, ev)
		case <-time.After(2 * time.Second):
			t.Fatalf("timed out waiting for event %d/%d", i+1, n)
		}
	}
	return out
}

// sentPrompts returns what the driver has actually been asked to run.
func (f *fakeDriver) sentPrompts() []string {
	f.mu.Lock()
	defer f.mu.Unlock()
	return append([]string(nil), f.prompts...)
}

// waitPrompts blocks until the driver has received want prompts (or fails).
func waitPrompts(t *testing.T, f *fakeDriver, want int) []string {
	t.Helper()
	deadline := time.Now().Add(2 * time.Second)
	for {
		if got := f.sentPrompts(); len(got) >= want {
			return got
		}
		if time.Now().After(deadline) {
			t.Fatalf("driver got %v, want %d prompts", f.sentPrompts(), want)
		}
		time.Sleep(5 * time.Millisecond)
	}
}

// A prompt sent while a turn is running must wait for that turn rather than be
// pushed into the CLI mid-stream, and must start on its own once the turn ends —
// with no client attached, since the queue lives in the session.
func TestPromptQueuesWhileRunningThenDrains(t *testing.T) {
	f := newFakeDriver()
	s := newSession("s1", "/tmp/p", "", f)
	defer s.Close()
	_, _, sub := s.Attach(0)

	if err := s.Prompt("first", nil, nil); err != nil {
		t.Fatal(err)
	}
	if err := s.Prompt("second", nil, nil); err != nil {
		t.Fatal(err)
	}
	if got := f.sentPrompts(); len(got) != 1 || got[0] != "first" {
		t.Fatalf("second prompt must queue, driver got %v", got)
	}

	// user, state(running), queued
	got := drain(t, sub, 3)
	if got[2].T != EvQueued || got[2].Text != "second" || got[2].QueueID == "" {
		t.Fatalf("want a queued event for the second prompt, got %+v", got[2])
	}

	// The turn ends: the queued prompt starts by itself.
	f.events <- claude.Event{Kind: claude.EventResult, Raw: json.RawMessage(`{"subtype":"success"}`)}
	if got := waitPrompts(t, f, 2); got[1] != "second" {
		t.Fatalf("queued prompt should have run, driver got %v", got)
	}
	if s.Meta().State != StateRunning {
		t.Fatalf("want running after the queue drained, got %q", s.Meta().State)
	}
	// A fresh attach no longer advertises it as queued: it is running now.
	if hello, _, _ := s.Attach(0); len(hello.Queued) != 0 {
		t.Fatalf("hello should have an empty queue, got %+v", hello.Queued)
	}
}

func TestCancelQueuedAndInterruptClearsQueue(t *testing.T) {
	f := newFakeDriver()
	s := newSession("s2", "/tmp/p", "", f)
	defer s.Close()

	_ = s.Prompt("running", nil, nil)
	_ = s.Prompt("cancel me", nil, nil)
	_ = s.Prompt("drop me", nil, nil)

	hello, _, _ := s.Attach(0)
	if len(hello.Queued) != 2 {
		t.Fatalf("want 2 queued on hello, got %d", len(hello.Queued))
	}

	s.CancelQueued(hello.Queued[0].QueueID)
	if h, _, _ := s.Attach(0); len(h.Queued) != 1 || h.Queued[0].Text != "drop me" {
		t.Fatalf("cancel should remove only that prompt, got %+v", h.Queued)
	}

	// Stop means stop: nothing queued behind the turn survives it.
	_ = s.Interrupt()
	if h, _, _ := s.Attach(0); len(h.Queued) != 0 {
		t.Fatalf("interrupt should clear the queue, got %+v", h.Queued)
	}
	f.events <- claude.Event{Kind: claude.EventResult, Raw: json.RawMessage(`{"subtype":"success"}`)}
	time.Sleep(50 * time.Millisecond)
	if got := f.sentPrompts(); len(got) != 1 {
		t.Fatalf("no queued prompt should run after an interrupt, driver got %v", got)
	}
}

// The CLI's total_cost_usd is the session's running total, so a per-turn footer
// has to difference it. Measured from a real CLI: two turns costing ~6.5c then
// ~2.4c report 0.064708 and then 0.088073, not 0.064708 and 0.023365.
func TestResultCostIsPerTurnNotTheSessionTotal(t *testing.T) {
	f := newFakeDriver()
	s := newSession("s3", "/tmp/p", "", f)
	defer s.Close()
	_, _, sub := s.Attach(0)

	f.events <- claude.Event{Kind: claude.EventResult, Raw: json.RawMessage(`{"subtype":"success","total_cost_usd":0.064708}`)}
	f.events <- claude.Event{Kind: claude.EventResult, Raw: json.RawMessage(`{"subtype":"success","total_cost_usd":0.088073}`)}

	var costs []float64
	for _, ev := range drain(t, sub, 3) { // state(idle), result, result
		if ev.T == EvResult {
			costs = append(costs, ev.CostUSD)
		}
	}
	if len(costs) != 2 {
		t.Fatalf("want 2 results, got %v", costs)
	}
	if d := costs[0] - 0.064708; d > 1e-9 || d < -1e-9 {
		t.Fatalf("first turn should cost the whole total so far, got %v", costs[0])
	}
	// The second turn cost the difference, not the running total.
	if d := costs[1] - 0.023365; d > 1e-9 || d < -1e-9 {
		t.Fatalf("second turn should be the delta (~0.023365), got %v", costs[1])
	}
}

func TestSequencingAndReplay(t *testing.T) {
	f := newFakeDriver()
	s := newSession("s1", "/tmp/p", "", f)
	defer s.Close()

	// Attach a live Subscriber so we can observe processing order deterministically.
	_, _, sub := s.Attach(0)

	f.events <- claude.Event{Kind: claude.EventTextDelta, Text: "he"}
	f.events <- claude.Event{Kind: claude.EventTextDelta, Text: "llo"}
	f.events <- claude.Event{Kind: claude.EventResult, Raw: json.RawMessage(`{"subtype":"success","duration_ms":42}`)}

	// Streaming deltas reach the live subscriber but are transient: they carry no
	// Seq and are never buffered. Only the durable events are sequenced, so the
	// result (which also flips starting->idle) yields state(seq 1), result(seq 2).
	got := drain(t, sub, 4)
	if got[0].T != EvDelta || got[0].Seq != 0 || got[0].Text != "he" {
		t.Fatalf("delta 0 should be transient (seq 0): %+v", got[0])
	}
	if got[1].T != EvDelta || got[1].Seq != 0 || got[1].Text != "llo" {
		t.Fatalf("delta 1 should be transient (seq 0): %+v", got[1])
	}
	if got[2].T != EvState || got[2].State != StateIdle || got[2].Seq != 1 {
		t.Fatalf("want state(idle) seq 1, got %+v", got[2])
	}
	if got[3].T != EvResult || got[3].Seq != 2 {
		t.Fatalf("want result seq 2, got %+v", got[3])
	}

	// A fresh reconnect from seq 0 replays only the durable events (no deltas).
	hello, backlog, _ := s.Attach(0)
	if hello.HighSeq != 2 {
		t.Fatalf("hello.HighSeq want 2, got %d", hello.HighSeq)
	}
	if len(backlog) != 2 || backlog[0].T != EvState || backlog[1].T != EvResult {
		t.Fatalf("replay from seq0 want [state, result], got %+v", backlog)
	}
}

// TestStreamingDeltasDoNotEvictHistory guards the fix for the bug where the
// replay ring buffered every streaming token delta: a single turn emits hundreds
// of them, so the ring filled up within a few turns and evicted the actual
// conversation, and reopening a session showed only the most recent messages.
// Deltas must be fanned out live but never buffered.
func TestStreamingDeltasDoNotEvictHistory(t *testing.T) {
	f := newFakeDriver()
	s := newSession("s1", "/tmp/p", "", f)
	defer s.Close()

	// A durable turn, then a flood of deltas far exceeding the ring capacity,
	// then another durable turn. Under the old behavior the flood evicted the
	// first turn from the ring.
	f.events <- claude.Event{Kind: claude.EventResult, Raw: json.RawMessage(`{"subtype":"success"}`)}
	for i := 0; i < ringCapacity+1000; i++ {
		f.events <- claude.Event{Kind: claude.EventTextDelta, Text: "x"}
	}
	f.events <- claude.Event{Kind: claude.EventResult, Raw: json.RawMessage(`{"subtype":"success"}`)}

	// Poll the ring snapshot until both durable results have been processed.
	var backlog []AppEvent
	deadline := time.Now().Add(3 * time.Second)
	for time.Now().Before(deadline) {
		_, backlog, _ = s.Attach(0)
		results := 0
		for _, ev := range backlog {
			if ev.T == EvResult {
				results++
			}
		}
		if results >= 2 {
			break
		}
		time.Sleep(5 * time.Millisecond)
	}

	for _, ev := range backlog {
		if ev.T == EvDelta {
			t.Fatalf("delta events must never be buffered (ring has %d events)", len(backlog))
		}
	}
	// The ring holds only the handful of durable events despite the flood; the
	// first turn survived rather than being evicted.
	if len(backlog) > 20 {
		t.Fatalf("ring should hold only durable events, got %d", len(backlog))
	}
	if backlog[0].T != EvState || backlog[len(backlog)-1].T != EvResult {
		t.Fatalf("first durable turn should survive the delta flood, got %+v", backlog)
	}
}

func TestPermissionPendingAndResolve(t *testing.T) {
	f := newFakeDriver()
	s := newSession("s1", "/tmp/p", "", f)
	defer s.Close()

	_, _, sub := s.Attach(0)

	sugg := json.RawMessage(`[{"type":"addRules","rules":[{"toolName":"Bash","ruleContent":"git:*"}],"behavior":"allow","destination":"session"}]`)
	f.events <- claude.Event{Kind: claude.EventPermission, Permission: &claude.PermissionAsk{
		RequestID: "req-1", ToolName: "Bash", ToolUseID: "tu-1",
		Input: json.RawMessage(`{"command":"git status"}`), Suggestions: sugg,
	}}

	// Expect a state change (idle→awaiting) and the permission event.
	evs := drain(t, sub, 2)
	var perm *AppEvent
	for i := range evs {
		if evs[i].T == EvPermission {
			perm = &evs[i]
		}
	}
	if perm == nil || perm.RequestID != "req-1" || perm.ToolName != "Bash" {
		t.Fatalf("permission event missing/wrong: %+v", evs)
	}

	// A reconnecting client learns about the pending ask via hello.
	hello, _, _ := s.Attach(perm.Seq)
	if len(hello.Pending) != 1 || hello.Pending[0].RequestID != "req-1" {
		t.Fatalf("hello.Pending should carry req-1, got %+v", hello.Pending)
	}
	if hello.State != StateAwaiting {
		t.Fatalf("state want awaiting, got %q", hello.State)
	}

	// Resolve allow+always → driver gets allow with persisted permissions.
	if err := s.ResolvePermission("req-1", "allow", true, nil); err != nil {
		t.Fatalf("resolve: %v", err)
	}
	f.mu.Lock()
	r, ok := f.resolved["req-1"]
	f.mu.Unlock()
	if !ok || r.Behavior != "allow" {
		t.Fatalf("driver.Resolve not called with allow: %+v", r)
	}
	if len(r.UpdatedPermissions) != 1 || r.UpdatedPermissions[0].Rules[0].RuleContent != "git:*" {
		t.Fatalf("always-allow should forward suggestions, got %+v", r.UpdatedPermissions)
	}

	// Pending must be cleared for future attaches.
	hello2, _, _ := s.Attach(0)
	if len(hello2.Pending) != 0 {
		t.Fatalf("pending should be empty after resolve, got %+v", hello2.Pending)
	}
}

func TestPromptSetsRunningState(t *testing.T) {
	f := newFakeDriver()
	s := newSession("s1", "/tmp/p", "", f)
	defer s.Close()

	_, _, sub := s.Attach(0)
	if err := s.Prompt("hi", nil, nil); err != nil {
		t.Fatalf("prompt: %v", err)
	}
	// Prompt echoes the user turn, then transitions to running.
	got := drain(t, sub, 2)
	if got[0].T != EvUser || got[0].Text != "hi" {
		t.Fatalf("want user echo first, got %+v", got[0])
	}
	if got[1].T != EvState || got[1].State != StateRunning {
		t.Fatalf("want running state event, got %+v", got[1])
	}
	f.mu.Lock()
	defer f.mu.Unlock()
	if len(f.prompts) != 1 || f.prompts[0] != "hi" {
		t.Fatalf("prompt not forwarded to driver: %+v", f.prompts)
	}
}

// The turn-end hook is what account auto-failover hangs on: it must fire after a
// turn, and report rateLimited=true only on a hard rejection -- an approaching
// warning is not a wall. This drives the real trigger path (rate-limit event ->
// afterTurn -> hook) with the fake driver, exactly as a walled account behaves.
func TestTurnEndHookReportsRateLimit(t *testing.T) {
	check := func(status string, wantRL bool) {
		f := newFakeDriver()
		s := newSession("fo", "/tmp/p", "", f)
		defer s.Close()

		var mu sync.Mutex
		var calls []bool
		s.SetTurnEndHook(func(rl, _ bool) { mu.Lock(); calls = append(calls, rl); mu.Unlock() })

		if err := s.Prompt("do the thing", nil, nil); err != nil {
			t.Fatal(err)
		}
		waitPrompts(t, f, 1)
		if status != "" {
			f.events <- claude.Event{Kind: claude.EventRateLimit, Window: "seven_day", ResetsAt: 1, LimitStatus: status}
		}
		endTurn(f, 0.01)
		quiet()

		mu.Lock()
		defer mu.Unlock()
		if len(calls) != 1 {
			t.Fatalf("status %q: hook fired %d times, want once", status, len(calls))
		}
		if calls[0] != wantRL {
			t.Fatalf("status %q: hook rateLimited=%v, want %v", status, calls[0], wantRL)
		}
		// The last prompt must be recoverable for the resend on the new account.
		if got := s.LastPromptText(); got != "do the thing" {
			t.Fatalf("LastPromptText=%q, want the prompt to resend", got)
		}
		// And a real wall latches the window for failover to report.
		if wantRL {
			if w, _ := s.LastLimit(); w != "seven_day" {
				t.Fatalf("LastLimit window=%q, want seven_day", w)
			}
		}
	}
	check("rejected", true)         // a hard wall -> failover should fire
	check("allowed_warning", false) // approaching the limit is NOT a wall
	check("", false)                // an ordinary turn
}

// The turn-end hook must not run on the driver event pump, because the pump's exit
// is what closes Done() and the hook's whole job is to respawn the session, which
// waits on Done() (Manager.restart). Called inline, failover reacting to a spent
// window deadlocked the pump against itself: the CLI was killed, Done() never
// closed, and the session was left wedged on the walled account -- after which
// every later restart, including a manual account switch from the app, blocked on
// the same Done() and never answered. This drives the real path and asserts the
// respawn's wait can complete.
func TestTurnEndHookDoesNotDeadlockRespawn(t *testing.T) {
	f := newFakeDriver()
	s := newSession("wall", "/tmp/p", "", f)
	defer s.Close()

	finished := make(chan struct{})
	s.SetTurnEndHook(func(rl, _ bool) {
		if !rl {
			return
		}
		// Exactly what moveSession -> Manager.restart does.
		s.Close()
		<-s.Done()
		close(finished)
	})

	if err := s.Prompt("do the thing", nil, nil); err != nil {
		t.Fatal(err)
	}
	waitPrompts(t, f, 1)
	f.events <- claude.Event{Kind: claude.EventRateLimit, Window: "seven_day", ResetsAt: 1, LimitStatus: "rejected"}
	endTurn(f, 0.01)

	select {
	case <-finished:
	case <-time.After(5 * time.Second):
		t.Fatal("the turn-end hook deadlocked waiting on Done(): it is running on the pump goroutine whose exit closes it")
	}
}

// Two creates of one id at once (two respawns racing) must not both win: the
// second insert used to replace the first silently, leaving a CLI running that
// nothing could close.
func TestConcurrentCreatesOfOneIDLeaveOne(t *testing.T) {
	m := NewManager()
	defer m.CloseAll()
	const id = "11111111-2222-4333-8444-555555555555"
	// The stand-in CLI must outlive the race. /bin/true exited at once, so the
	// winner could end and be reaped before a later create ran, which then won
	// honestly and failed the test about once in a hundred runs.
	bin := filepath.Join(t.TempDir(), "claude")
	if err := os.WriteFile(bin, []byte("#!/bin/sh\nexec sleep 30\n"), 0o755); err != nil {
		t.Fatal(err)
	}
	var wg sync.WaitGroup
	var mu sync.Mutex
	won := 0
	for range 8 {
		wg.Add(1)
		go func() {
			defer wg.Done()
			if _, err := m.Create(t.Context(), CreateOptions{Cwd: t.TempDir(), SessionID: id, Bin: bin}); err == nil {
				mu.Lock()
				won++
				mu.Unlock()
			}
		}()
	}
	wg.Wait()
	if won != 1 {
		t.Fatalf("%d creates of one id succeeded, want exactly 1", won)
	}
}
