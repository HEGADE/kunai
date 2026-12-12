package session

import (
	"encoding/json"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/hegade/kunai/internal/claude"
)

// A delegate's spend is part of what the parent's turn cost: it lands on the
// next result the parent reports and on its running total, exactly once.
func TestDelegatedCostRollsIntoTheParentsTurn(t *testing.T) {
	f := newFakeDriver()
	s := newSession("p", t.TempDir(), "", f)
	defer s.Close()
	_, _, sub := s.Attach(0)

	if err := s.Prompt("ask codex", nil, nil); err != nil {
		t.Fatal(err)
	}
	s.AddDelegatedCost(1.20)
	endTurn(f, 0.04)

	res := waitResult(t, sub)
	if diff := res.CostUSD - 1.24; diff > 1e-9 || diff < -1e-9 {
		t.Fatalf("turn cost %.4f, want 1.24 (own 0.04 + delegate 1.20)", res.CostUSD)
	}
	if got := s.SpentUSD(); got < 1.2399 || got > 1.2401 {
		t.Fatalf("SpentUSD %.4f, want 1.24", got)
	}
	// The next turn is not billed for it again.
	if err := s.Prompt("again", nil, nil); err != nil {
		t.Fatal(err)
	}
	endTurn(f, 0.06)
	if res := waitResult(t, sub); res.CostUSD < 0.0199 || res.CostUSD > 0.0201 {
		t.Fatalf("second turn cost %.4f, want 0.02", res.CostUSD)
	}
}

// A turn the CLI reports no cost for still carries its delegate's cost.
func TestDelegatedCostWithNoOwnCost(t *testing.T) {
	f := newFakeDriver()
	s := newSession("p2", t.TempDir(), "", f)
	defer s.Close()
	_, _, sub := s.Attach(0)
	_ = s.Prompt("x", nil, nil)
	s.AddDelegatedCost(0.5)
	f.events <- claude.Event{Kind: claude.EventResult, Raw: json.RawMessage(`{"subtype":"success"}`)}
	if res := waitResult(t, sub); res.CostUSD != 0.5 {
		t.Fatalf("cost %v", res.CostUSD)
	}
}

func waitResult(t *testing.T, sub *Subscriber) AppEvent {
	t.Helper()
	deadline := time.After(2 * time.Second)
	for {
		select {
		case ev := <-sub.Events():
			if ev.T == EvResult {
				return ev
			}
		case <-deadline:
			t.Fatal("no result event")
		}
	}
}

// Stopping a session tells the delegation registry, so its children stop too;
// and every turn's outcome is reported with its words and cost.
func TestStopAndResultHooksFire(t *testing.T) {
	f := newFakeDriver()
	s := newSession("p3", t.TempDir(), "", f)
	defer s.Close()
	var mu sync.Mutex
	var stopped []string
	var got TurnOutcome
	results := make(chan struct{}, 1)
	s.onStop = func(id string) { mu.Lock(); stopped = append(stopped, id); mu.Unlock() }
	s.onResult = func(id string, out TurnOutcome) { mu.Lock(); got = out; mu.Unlock(); results <- struct{}{} }

	_ = s.Prompt("go", nil, nil)
	says(f, "here is the report")
	endTurn(f, 0.3)
	select {
	case <-results:
	case <-time.After(2 * time.Second):
		t.Fatal("no outcome reported")
	}
	mu.Lock()
	if got.Text != "here is the report" || got.CostUSD != 0.3 {
		t.Errorf("outcome %+v", got)
	}
	mu.Unlock()

	_ = s.Interrupt()
	deadline := time.Now().Add(2 * time.Second)
	for time.Now().Before(deadline) {
		mu.Lock()
		n := len(stopped)
		mu.Unlock()
		if n == 1 {
			return
		}
		time.Sleep(5 * time.Millisecond)
	}
	t.Fatal("stopping the session did not reach the stop hook")
}

// A delegated child stays a child across every respawn, and a child is never
// offered a top-level-only tool: that is what holds delegation to one level.
func TestParentSurvivesRespawnAndChildLacksTopLevelTools(t *testing.T) {
	sp := fullSpec()
	sp.parent = "parent-1"
	for _, ov := range []restartOverride{{effort: "low"}, {acct: &acctOverride{name: "B", bin: "claude"}}, {}} {
		var opts CreateOptions
		sp.withOverrides(ov).apply(&opts)
		if opts.Parent != "parent-1" {
			t.Fatalf("respawn %+v dropped the parent", ov)
		}
	}

	m := NewManager()
	m.RegisterTool(KunaiTool{
		MCPTool:      claude.MCPTool{Name: "delegate", InputSchema: json.RawMessage(`{"type":"object"}`)},
		Prompt:       "Delegate when it helps.",
		TopLevelOnly: true,
	})
	list := func(child bool) string {
		ts := m.toolsFor("x", "", child)
		return string(ts.server.Handle(json.RawMessage(`{"method":"tools/list","jsonrpc":"2.0","id":1}`))) + ts.prompt
	}
	if top := list(false); !strings.Contains(top, `"delegate"`) || !strings.Contains(top, "Delegate when it helps.") {
		t.Fatalf("a top-level session lacks the tool: %s", top)
	}
	if child := list(true); strings.Contains(child, `"delegate"`) || strings.Contains(child, "Delegate when it helps.") {
		t.Fatalf("a delegated child was offered the delegate tool: %s", child)
	}
}
