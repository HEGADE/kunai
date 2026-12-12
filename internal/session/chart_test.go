package session

import (
	"testing"

	"github.com/hegade/kunai/internal/chart"
)

// A guest's session can still chart. The share guard refuses any tool it does
// not recognise, which is right for a tool that might touch a file and wrong
// for kunai's own display-only one; and a chart must never park a turn on an
// ask, in Ask mode or anywhere else.
func TestChartToolIsAllowedThroughTheShareGuard(t *testing.T) {
	drv := newFakeDriver()
	s := newSession("s", t.TempDir(), "", drv)
	s.SetToolGuard(fakeGuard{deny: chart.FullToolName})
	s.mu.Lock()
	s.turnFrom = FromGuest
	s.mode = "default"
	s.mu.Unlock()

	ask(s, chart.FullToolName)

	drv.mu.Lock()
	got, answered := drv.resolved["req-"+chart.FullToolName]
	drv.mu.Unlock()
	if !answered || got.Behavior != "allow" {
		t.Fatalf("answered=%v behavior=%q, want an allow", answered, got.Behavior)
	}
	if len(got.UpdatedInput) == 0 {
		t.Error("an allow without updatedInput runs the tool with empty input")
	}
	s.mu.Lock()
	pending, state := len(s.pending), s.state
	s.mu.Unlock()
	if pending != 0 || state == StateAwaiting {
		t.Error("a chart call was put to a human")
	}
}

// Only the exact name kunai's server produces is let through.
func TestOnlyKunaiChartToolIsOwn(t *testing.T) {
	for _, n := range []string{"render_chart", "mcp__other__render_chart", "mcp__kunai__render_chartx", "Bash"} {
		if ownTool(n) {
			t.Errorf("%q treated as kunai's own tool", n)
		}
	}
}
