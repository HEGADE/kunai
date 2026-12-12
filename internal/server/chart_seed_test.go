package server

import (
	"encoding/json"
	"testing"

	"github.com/hegade/kunai/internal/chart"
)

// A resumed session draws its old charts: the call's input and the server's
// answer are both in the transcript, which is all a client needs, so seeding
// must carry the tool_use with its name and input and the result with its
// error flag. The lines are the shape CLI 2.1.346 writes for an in-process
// MCP tool (the result is an array of text blocks).
func TestSeedCarriesAChartAndItsAnswer(t *testing.T) {
	data := []byte(`{"type":"user","message":{"role":"user","content":"chart it"}}
{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"Here."},{"type":"tool_use","id":"toolu_1","name":"mcp__kunai__render_chart","input":{"type":"bar","title":"T","x":{"field":"a"},"y":{"field":"b"},"rows":[{"a":"x","b":1}]}}]}}
{"type":"user","message":{"role":"user","content":[{"tool_use_id":"toolu_1","type":"tool_result","content":[{"type":"text","text":"rendered: bar chart \"T\", 1 rows."}]}]}}
{"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","id":"toolu_2","name":"mcp__kunai__render_chart","input":{"type":"donut"}}]}}
{"type":"user","message":{"role":"user","content":[{"tool_use_id":"toolu_2","type":"tool_result","is_error":true,"content":[{"type":"text","text":"The chart was not drawn."}]}]}}
`)
	turns := parseSeedTurns(data)
	var call *json.RawMessage
	results := map[string]bool{}
	for _, t := range turns {
		for _, b := range t.Blocks {
			if b.Type == "tool_use" && b.Name == chart.FullToolName && b.ID == "toolu_1" {
				in := b.Input
				call = &in
			}
		}
		if t.Role == "tool_result" {
			results[t.ToolUseID] = t.IsError
		}
	}
	if call == nil {
		t.Fatalf("the chart call was not seeded: %+v", turns)
	}
	if _, err := chart.Validate(*call); err != nil {
		t.Fatalf("the seeded input no longer validates: %v", err)
	}
	if isErr, ok := results["toolu_1"]; !ok || isErr {
		t.Errorf("drawn chart's answer: seeded=%v error=%v", ok, isErr)
	}
	if isErr, ok := results["toolu_2"]; !ok || !isErr {
		t.Errorf("refused chart's answer: seeded=%v error=%v", ok, isErr)
	}
}
