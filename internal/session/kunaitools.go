package session

// kunai's own tools: the in-process MCP server every session is given.
//
// One server, named "kunai", so the model sees every kunai tool as
// mcp__kunai__<name>, and a registry on the Manager rather than a list here,
// because the tools come from different places: render_chart needs nothing but
// its spec, while a tool that reaches other sessions or machines needs the
// server's state and is registered by the server at wiring time. A tool is
// added with Manager.RegisterTool before any session exists; each session's
// driver then gets a server built from the registry, bound to that session's
// id so a tool can tell who called it (claude.ToolCall).
//
// Each tool may bring one line of system prompt (KunaiTool.Prompt). The lines
// are composed in registration order, ahead of the session's own appended
// prompt (a worktree's brief), so a new tool adds its sentence without
// displacing anybody else's. Composed in Create, the one place a driver is
// configured, so a respawn composes them again rather than doubling them.

import (
	"encoding/json"
	"strings"

	"github.com/hegade/kunai/internal/chart"
	"github.com/hegade/kunai/internal/claude"
)

// KunaiToolServer is the in-process MCP server's name.
const KunaiToolServer = chart.ServerName // "kunai"

// KunaiTool is one tool on kunai's in-process MCP server.
type KunaiTool struct {
	claude.MCPTool
	// Prompt is one sentence appended to the system prompt saying WHEN to use
	// the tool. The description says how; a model that has not been told the
	// tool exists for this situation reaches for its old habits instead.
	Prompt string
	// AutoAllow answers the tool's permission ask with yes in every mode,
	// ahead of a shared session's guard. Only for a tool that reads no file,
	// runs nothing on this machine and reaches nothing a guest should not:
	// the guard exists to keep a guest's prompt inside the share's folders,
	// and refuses any tool it does not recognise, which is right for a tool
	// that might touch a file. Leave it false and the tool is asked about
	// like any other.
	AutoAllow bool
	// TopLevelOnly withholds the tool from a delegated session (one with a
	// Parent). The delegate tools are registered this way, which is what holds
	// delegation to a depth of one: a child is never offered the tool, and the
	// tool itself refuses a child too, in case anything ever slips through.
	TopLevelOnly bool
}

// RegisterTool adds a tool to kunai's in-process MCP server. Call it at
// wiring time, before sessions are created: a running session's toolset is
// fixed at spawn, so a tool registered later reaches only sessions created
// after it (including respawns).
func (m *Manager) RegisterTool(t KunaiTool) {
	m.mu.Lock()
	defer m.mu.Unlock()
	for i, have := range m.tools {
		if have.Name == t.Name {
			m.tools[i] = t
			return
		}
	}
	m.tools = append(m.tools, t)
}

// builtinTools are registered on every Manager.
func builtinTools() []KunaiTool {
	return []KunaiTool{{
		MCPTool: claude.MCPTool{
			Name:        chart.ToolName,
			Description: chart.Description,
			InputSchema: chart.Schema(),
			AlwaysLoad:  true,
			Call: func(_ claude.ToolCall, args json.RawMessage) (string, bool) {
				return chart.Call(args)
			},
		},
		Prompt: chart.PromptLine,
		// The chart's whole effect is a picture in the reply, and a guest
		// asking for a chart of the numbers they are looking at is the
		// feature working.
		AutoAllow: true,
	}}
}

// toolSet is a snapshot of the registry for one spawn.
type toolSet struct {
	server    claude.MCPServer
	prompt    string // the tools' lines plus the session's own, composed
	autoAllow map[string]bool
}

func (m *Manager) toolsFor(sessionID, ownPrompt string, child bool) toolSet {
	m.mu.Lock()
	tools := append([]KunaiTool(nil), m.tools...)
	m.mu.Unlock()
	ts := toolSet{autoAllow: map[string]bool{}}
	var mcp []claude.MCPTool
	var lines []string
	for _, t := range tools {
		if child && t.TopLevelOnly {
			continue
		}
		mcp = append(mcp, t.MCPTool)
		if t.Prompt != "" {
			lines = append(lines, t.Prompt)
		}
		if t.AutoAllow {
			ts.autoAllow[FullToolName(t.Name)] = true
		}
	}
	if strings.TrimSpace(ownPrompt) != "" {
		lines = append(lines, ownPrompt)
	}
	ts.prompt = strings.Join(lines, "\n\n")
	if len(mcp) > 0 {
		ts.server = claude.NewToolServer(KunaiToolServer, sessionID, mcp...)
	}
	return ts
}

// FullToolName is the name the model and the permission asks use for a kunai
// tool: mcp__kunai__<name>.
func FullToolName(name string) string { return "mcp__" + KunaiToolServer + "__" + name }

// ownTool reports a tool call kunai answers itself without asking anybody:
// one of its own tools registered with AutoAllow. Matched on the exact full
// name, which only kunai's own server can produce.
func (s *Session) ownTool(name string) bool {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.autoAllow[name]
}
