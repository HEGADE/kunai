package session

import (
	"github.com/hegade/kunai/internal/chart"
	"github.com/hegade/kunai/internal/claude"
)

// chartServer is the in-process MCP server that offers render_chart.
//
// The tool does nothing on this machine: it validates the spec and answers.
// The drawing happens in each client, from the tool call's input, which is
// already on the wire and already in the transcript, so a chart needs no new
// event and a resumed session draws its old charts for free.
func chartServer() claude.MCPServer {
	return claude.NewToolServer(chart.ServerName, claude.MCPTool{
		Name:        chart.ToolName,
		Description: chart.Description,
		InputSchema: chart.Schema(),
		AlwaysLoad:  true,
		Call:        chart.Call,
	})
}

// ownTool reports a tool call kunai answers itself without asking anybody.
//
// render_chart reads no file, runs nothing and reaches nothing: its whole
// effect is a picture in the reply. So it is allowed in every mode, ahead of
// the share guard as well. That is not a hole in the guard, which exists to
// keep a guest's prompt inside the share's folders and refuses any tool it
// does not recognise; this one has no folder to be outside of, and a guest
// asking for a chart of the numbers they are looking at is the feature
// working. Matched on the exact full name, which only kunai's own server can
// produce.
func ownTool(name string) bool { return chart.IsTool(name) }
