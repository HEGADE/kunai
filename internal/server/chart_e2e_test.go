package server_test

import (
	"context"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/coder/websocket"

	"github.com/hegade/kunai/internal/chart"
	"github.com/hegade/kunai/internal/server"
	"github.com/hegade/kunai/internal/session"
)

// TestChartEndToEnd proves the chart tool against a real CLI, through the full
// server and socket: the model is never told the tool's name, only given
// numbers, and still draws them with render_chart (so the system prompt line
// and the always-loaded tool reach it); kunai answers the tool call itself
// with no permission ask in the default mode; and a spec the validator refuses
// comes back as an error the model corrects on its own. Opt-in:
//
//	KUNAI_E2E=1 go test ./internal/server/ -run TestChartEndToEnd -v
func TestChartEndToEnd(t *testing.T) {
	if os.Getenv("KUNAI_E2E") != "1" {
		t.Skip("set KUNAI_E2E=1 to run the live-claude chart test")
	}
	cwd := t.TempDir()
	mgr := session.NewManager()
	defer mgr.CloseAll()
	ts := httptest.NewServer(server.New(server.Config{}, mgr).Handler())
	defer ts.Close()
	id := createSession(t, ts.URL, cwd)
	defer removeTranscript(id)

	ctx, cancel := context.WithTimeout(context.Background(), 4*time.Minute)
	defer cancel()
	c, _, err := websocket.Dial(ctx, strings.Replace(ts.URL, "http", "ws", 1)+"/ws/app/"+id+"?since=0", nil)
	if err != nil {
		t.Fatalf("dial ws: %v", err)
	}
	defer c.CloseNow()
	c.SetReadLimit(16 << 20)
	readEvent(t, ctx, c) // hello

	// 1. Unprompted: numbers that want a picture, no tool named.
	send(t, ctx, c, session.Command{T: session.CmdPrompt,
		Text: "Build times this week in seconds: Mon 41, Tue 38, Wed 55, Thu 47, Fri 36. Show me how the week went. Do not use any file or shell tools."})
	calls, results := chartTurn(t, ctx, c)
	t.Logf("turn 1: %d chart call(s), results %q", len(calls), results)
	if len(calls) == 0 {
		t.Fatal("the model did not call render_chart unprompted")
	}
	if len(results) == 0 || !strings.HasPrefix(results[len(results)-1], "rendered") {
		t.Fatalf("no rendered answer: %q", results)
	}

	// 2. A spec the validator refuses: the error must reach the model, which
	// must try again with something that renders.
	send(t, ctx, c, session.Command{T: session.CmdPrompt,
		Text: `Call render_chart with exactly this input first, unchanged: {"type":"donut","title":"Split","x":{"field":"k"},"y":{"field":"v"},"rows":[{"k":"a","v":1},{"k":"b","v":2}]}. If it is refused, fix it and call again.`})
	calls, results = chartTurn(t, ctx, c)
	t.Logf("turn 2: %d chart call(s), results %q", len(calls), results)
	if len(results) < 2 || !strings.Contains(results[0], "use \"pie\"") || !strings.HasPrefix(results[len(results)-1], "rendered") {
		t.Fatalf("want a refusal then a rendered retry, got %q", results)
	}
}

// chartTurn pumps one turn, failing on any permission ask (the chart tool
// must never produce one), and returns the chart calls and their answers.
func chartTurn(t *testing.T, ctx context.Context, c *websocket.Conn) (calls []string, results []string) {
	t.Helper()
	ids := map[string]bool{}
	for {
		ev := readEvent(t, ctx, c)
		switch ev.T {
		case session.EvAssistant:
			for _, b := range ev.Blocks {
				if b.Type == "tool_use" && chart.IsTool(b.Name) {
					ids[b.ID] = true
					calls = append(calls, string(b.Input))
				}
			}
		case session.EvToolResult:
			if ids[ev.ToolUseID] {
				results = append(results, ev.Content)
			}
		case session.EvPermission:
			if chart.IsTool(ev.ToolName) {
				t.Fatalf("render_chart reached a human as a permission ask")
			}
			send(t, ctx, c, session.Command{T: session.CmdPermission, RequestID: ev.RequestID, Behavior: "deny"})
		case session.EvResult:
			return
		case session.EvError:
			t.Fatalf("error event: %s", ev.Message)
		}
	}
}

// removeTranscript deletes the throwaway session's transcript so a test run
// leaves nothing in the Recent list.
func removeTranscript(id string) {
	home, _ := os.UserHomeDir()
	matches, _ := filepath.Glob(filepath.Join(home, ".claude", "projects", "*", id+".jsonl"))
	for _, m := range matches {
		_ = os.Remove(m)
		if strings.Contains(filepath.Base(filepath.Dir(m)), "TestChartEndToEnd") {
			_ = os.RemoveAll(filepath.Dir(m)) // the temp folder's own project dir
		}
	}
}
