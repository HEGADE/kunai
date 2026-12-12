package session

import (
	"encoding/json"
	"strings"
	"testing"

	"github.com/hegade/kunai/internal/chart"
	"github.com/hegade/kunai/internal/claude"
)

// A guest's session can still chart. The share guard refuses any tool it does
// not recognise, which is right for a tool that might touch a file and wrong
// for kunai's own display-only one; and a chart must never park a turn on an
// ask, in Ask mode or anywhere else.
func TestChartToolIsAllowedThroughTheShareGuard(t *testing.T) {
	drv := newFakeDriver()
	s := newSession("s", t.TempDir(), "", drv)
	s.autoAllow = NewManager().toolsFor("s", "", false).autoAllow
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

// Only the exact names of kunai's own auto-allowed tools are let through.
func TestOnlyKunaiAutoAllowToolsAreOwn(t *testing.T) {
	s := newSession("s", t.TempDir(), "", newFakeDriver())
	m := NewManager()
	m.RegisterTool(KunaiTool{MCPTool: claude.MCPTool{Name: "asks"}})
	s.autoAllow = m.toolsFor("s", "", false).autoAllow
	if !s.ownTool(chart.FullToolName) {
		t.Error("render_chart is not auto-allowed")
	}
	for _, n := range []string{"render_chart", "mcp__other__render_chart", "mcp__kunai__render_chartx", "Bash", FullToolName("asks")} {
		if s.ownTool(n) {
			t.Errorf("%q treated as kunai's own auto-allowed tool", n)
		}
	}
}

// The registry: a tool registered by the server joins render_chart on the one
// kunai server, bound to the calling session, and its prompt line composes
// with the chart's and with the session's own (a worktree's brief).
func TestRegisteredToolsShareOneServerAndComposePrompts(t *testing.T) {
	m := NewManager()
	var caller claude.ToolCall
	m.RegisterTool(KunaiTool{
		MCPTool: claude.MCPTool{Name: "delegate", InputSchema: json.RawMessage(`{"type":"object"}`),
			Call: func(c claude.ToolCall, _ json.RawMessage) (string, bool) { caller = c; return "ok", false }},
		Prompt: "Delegate with delegate.",
	})
	ts := m.toolsFor("sess-7", "You are in a worktree.", false)
	if ts.server.Name() != "kunai" {
		t.Fatalf("server %q", ts.server.Name())
	}
	want := chart.PromptLine + "\n\nDelegate with delegate.\n\nYou are in a worktree."
	if ts.prompt != want {
		t.Errorf("prompt:\n%q\nwant\n%q", ts.prompt, want)
	}
	list := string(ts.server.Handle(json.RawMessage(`{"method":"tools/list","jsonrpc":"2.0","id":1}`)))
	if !strings.Contains(list, `"render_chart"`) || !strings.Contains(list, `"delegate"`) {
		t.Errorf("tools/list lacks a tool: %s", list)
	}
	ts.server.Handle(json.RawMessage(`{"method":"tools/call","params":{"name":"delegate","arguments":{},"_meta":{"claudecode/toolUseId":"toolu_3"}},"jsonrpc":"2.0","id":2}`))
	if caller.SessionID != "sess-7" || caller.ToolUseID != "toolu_3" {
		t.Errorf("caller %+v", caller)
	}
	if NewManager().toolsFor("x", "", false).prompt != chart.PromptLine {
		t.Error("with nothing else, the prompt is the chart line alone")
	}
}
