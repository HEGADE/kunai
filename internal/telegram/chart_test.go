package telegram

import (
	"encoding/json"
	"strings"
	"testing"

	"github.com/hegade/kunai/internal/chart"
	"github.com/hegade/kunai/internal/session"
)

func chartCall(id, input string) session.AppEvent {
	return session.AppEvent{T: session.EvAssistant, Blocks: []session.AppBlock{
		{Type: "text", Text: "Here is the week."},
		{Type: "tool_use", ID: id, Name: chart.FullToolName, Input: json.RawMessage(input)},
	}}
}

// A drawn chart reaches the chat as its title and a table; a refused one says
// nothing, since the model is about to try again.
func TestChartBecomesATable(t *testing.T) {
	var c chartCalls
	c.note(chartCall("t1", `{"type":"bar","title":"Builds","x":{"field":"day"},"y":{"field":"s","unit":"s"},"rows":[{"day":"Mon","s":41},{"day":"Tue","s":38}]}`))
	table, ok := c.answer(session.AppEvent{T: session.EvToolResult, ToolUseID: "t1", Content: "rendered"})
	if !ok {
		t.Fatal("a chart answer was not recognised")
	}
	for _, want := range []string{"**Builds**", "| day |", "| Mon | 41 s |", "| Tue | 38 s |"} {
		if !strings.Contains(table, want) {
			t.Errorf("table lacks %q:\n%s", want, table)
		}
	}

	c.note(chartCall("t2", `{"type":"donut"}`))
	table, ok = c.answer(session.AppEvent{T: session.EvToolResult, ToolUseID: "t2", IsError: true})
	if !ok || table != "" {
		t.Errorf("a refused chart produced %q (ok=%v), want silence", table, ok)
	}

	if _, ok := c.answer(session.AppEvent{T: session.EvToolResult, ToolUseID: "other"}); ok {
		t.Error("an ordinary tool result was taken for a chart")
	}
}

// A long chart is cut, saying how much was left out.
func TestChartTableIsCapped(t *testing.T) {
	rows := []string{}
	for i := 0; i < 40; i++ {
		rows = append(rows, `{"y":1,"k":"`+string(rune('a'+i%26))+string(rune('a'+i/26))+`"}`)
	}
	spec := `{"type":"bar","title":"Many","x":{"field":"k"},"y":{"field":"y"},"rows":[` + strings.Join(rows, ",") + `]}`
	s, err := chart.Validate(json.RawMessage(spec))
	if err != nil {
		t.Fatal(err)
	}
	out := chart.Markdown(s, chartRows)
	if n := strings.Count(out, "\n| "); n != chartRows+2 { // header, rule, rows
		t.Errorf("%d table lines, want %d:\n%s", n, chartRows+2, out)
	}
	if !strings.Contains(out, "and 25 more rows") {
		t.Errorf("the cut is not stated:\n%s", out)
	}
}
