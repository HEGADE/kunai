package chart

import (
	"encoding/json"
	"fmt"
	"strings"
)

// The tool as the model sees it. kunai serves it from an in-process MCP server
// named ServerName, so the CLI exposes it as FullToolName.
const (
	ServerName   = "kunai"
	ToolName     = "render_chart"
	FullToolName = "mcp__" + ServerName + "__" + ToolName
)

// IsTool reports whether a tool call is kunai's own chart tool.
func IsTool(name string) bool { return name == FullToolName }

// PromptLine is the one sentence of system prompt that makes the tool used.
// The description below carries the how; this carries the when, because a
// model that has not been told a chart will be SEEN keeps writing plotting
// scripts and ASCII bars out of habit.
const PromptLine = "The app the user reads you in draws charts natively: when numbers would be clearer as a picture, call the " +
	FullToolName + " tool (the chart appears in your reply where you call it) instead of writing chart code, ASCII charts or image files."

// WithPrompt composes the chart line with any other appended system prompt
// (a worktree's brief), so neither displaces the other.
func WithPrompt(other string) string {
	if strings.TrimSpace(other) == "" {
		return PromptLine
	}
	return PromptLine + "\n\n" + other
}

// Description carries the form heuristics, short, because it is read on every
// turn: when a chart is the wrong answer, one axis, a series cap.
const Description = "Draw a chart inline in your reply. Use it when a picture of numbers says more than prose: bar to compare categories, line or area for change over time, scatter for how two measures relate, pie only for up to 5 parts of one whole.\n" +
	"Not everything is a chart: one or two headline numbers read better as text, and exact values to look up belong in a markdown table.\n" +
	"One y axis only (two measures on different scales are two charts), at most 8 series (fold the rest into \"Other\"), rows are flat objects that x.field, y.field and series.field name keys in, at most 500 rows.\n" +
	"The reader sees the chart, so say what it shows rather than repeating its numbers. A refusal lists what to fix; fix it and call again."

// Schema is the tool's input schema. It states the shape; Validate states the
// rules a schema cannot (every row has the fields, no duplicate points, the
// caps), with messages a model can act on.
func Schema() json.RawMessage {
	axis := func(desc string) map[string]any {
		return map[string]any{
			"type":        "object",
			"description": desc,
			"properties": map[string]any{
				"field": map[string]any{"type": "string", "description": "The key in each row holding this value."},
				"type": map[string]any{"type": "string", "enum": []string{Nominal, Ordinal, Quantitative, Temporal},
					"description": "Optional. Inferred when left out: bar and pie x are categories, numbers are quantitative, ISO dates temporal."},
				"label": map[string]any{"type": "string", "description": "Axis title; defaults to the field name."},
				"unit":  map[string]any{"type": "string", "description": "Optional unit such as $, %, ms, GB."},
			},
			"required":             []string{"field"},
			"additionalProperties": false,
		}
	}
	y := axis("The measure (a number in every row).")
	s := map[string]any{
		"type": "object",
		"properties": map[string]any{
			"type":  map[string]any{"type": "string", "enum": []string{Bar, Line, Area, Scatter, Pie}},
			"title": map[string]any{"type": "string", "description": "What the chart shows, in a few words."},
			"x":     axis("The category or the position along the bottom; for a pie, the slice names."),
			"y":     y,
			"series": map[string]any{
				"type":        "object",
				"description": "Optional: a field whose values split rows into separately coloured series (at most 8; 4 on a scatter).",
				"properties": map[string]any{
					"field": map[string]any{"type": "string"},
					"label": map[string]any{"type": "string"},
				},
				"required":             []string{"field"},
				"additionalProperties": false,
			},
			"stack": map[string]any{"type": "boolean", "description": "Stack the series (bar and area only)."},
			"rows": map[string]any{
				"type":        "array",
				"description": "The data: flat objects, one per point, e.g. {\"month\": \"Jan\", \"region\": \"EU\", \"sales\": 12}.",
				"items":       map[string]any{"type": "object"},
				"minItems":    1,
				"maxItems":    MaxRows,
			},
		},
		"required":             []string{"type", "title", "x", "y", "rows"},
		"additionalProperties": false,
	}
	b, _ := json.Marshal(s)
	return b
}

// Call runs the tool: the answer is what the model reads back. It says
// "rendered" with enough of a summary that the model can tell its chart is the
// one it meant, or lists every problem so the next call can fix them all.
func Call(args json.RawMessage) (text string, isError bool) {
	s, err := Validate(args)
	if err != nil {
		var b strings.Builder
		b.WriteString("The chart was not drawn. Fix these and call render_chart again:\n")
		if es, ok := err.(Errors); ok {
			for _, e := range es {
				b.WriteString("- " + e + "\n")
			}
		} else {
			b.WriteString("- " + err.Error() + "\n")
		}
		return strings.TrimRight(b.String(), "\n"), true
	}
	m := Derive(s)
	summary := fmt.Sprintf("rendered: %s chart %q, %d rows", s.Type, s.Title, len(s.Rows))
	if len(m.Series) > 0 {
		summary += fmt.Sprintf(", %d series", len(m.Series))
	}
	return summary + ". The user sees it in your reply; say what it shows rather than restating every number.", false
}
