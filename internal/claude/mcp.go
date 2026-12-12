package claude

// In-process MCP servers: tools kunai itself provides to the model.
//
// The CLI can reach an MCP server that lives in the process driving it, with
// no subprocess and no port: name it in the initialize request's
// sdkMcpServers, and every JSON-RPC message for it arrives as a control_request
// of subtype mcp_message, answered by a control_response carrying
// {"mcp_response": <JSON-RPC reply>}. Verified against CLI 2.1.346 end to end:
// initialize, notifications/initialized, tools/list, and tools/call with the
// tool_use id in params._meta. A loopback HTTP server passed by --mcp-config
// would also work, but it is a port on the machine that anything local can
// call, for a tool whose whole point is to be private to one session.

import (
	"encoding/json"
)

// MCPServer is one in-process MCP server. Handle takes a JSON-RPC message and
// returns the reply, or nil for a notification (which has none).
type MCPServer interface {
	Name() string
	Handle(msg json.RawMessage) json.RawMessage
}

// MCPTool is a tool served by a ToolServer.
type MCPTool struct {
	Name        string
	Description string
	InputSchema json.RawMessage
	// AlwaysLoad keeps the tool in the model's toolset from the first turn.
	// The CLI otherwise defers MCP tools behind its tool search, and a
	// deferred tool is one the model has to think of looking for: measured,
	// a model asked to draw a chart searched for the tool first, and one not
	// asked never would. Sent as _meta["anthropic/alwaysLoad"].
	AlwaysLoad bool
	// Call runs the tool and returns its text answer, or an error answer the
	// model reads and corrects from. It runs on its own goroutine, so a tool
	// may take as long as it needs; the CLI waits for the answer.
	Call func(c ToolCall, args json.RawMessage) (text string, isError bool)
}

// ToolCall says who is calling: the kunai session whose model made the call
// (one server is built per session, so this is always known) and the
// tool_use id, which correlates the call with the transcript and the app.
type ToolCall struct {
	SessionID string
	ToolUseID string
}

// ToolServer is a minimal MCP server offering a fixed list of tools.
type ToolServer struct {
	name    string
	session string
	tools   []MCPTool
}

// NewToolServer makes a server named name, serving the session sessionID,
// offering tools.
func NewToolServer(name, sessionID string, tools ...MCPTool) *ToolServer {
	return &ToolServer{name: name, session: sessionID, tools: tools}
}

// Name is the server's name; the CLI exposes its tools as mcp__<name>__<tool>.
func (t *ToolServer) Name() string { return t.name }

type rpcMsg struct {
	ID     json.RawMessage `json:"id,omitempty"`
	Method string          `json:"method"`
	Params json.RawMessage `json:"params,omitempty"`
}

type rpcErr struct {
	Code    int    `json:"code"`
	Message string `json:"message"`
}

// Handle answers one JSON-RPC message.
func (t *ToolServer) Handle(raw json.RawMessage) json.RawMessage {
	var m rpcMsg
	if err := json.Unmarshal(raw, &m); err != nil {
		return reply(nil, nil, &rpcErr{Code: -32700, Message: "parse error"})
	}
	if len(m.ID) == 0 {
		return nil // a notification: nothing to say
	}
	switch m.Method {
	case "initialize":
		var p struct {
			ProtocolVersion string `json:"protocolVersion"`
		}
		_ = json.Unmarshal(m.Params, &p)
		if p.ProtocolVersion == "" {
			p.ProtocolVersion = "2025-06-18"
		}
		// Echo the client's version: the server has no version-specific
		// behaviour, and the CLI refuses a version it did not ask for.
		return reply(m.ID, map[string]any{
			"protocolVersion": p.ProtocolVersion,
			"capabilities":    map[string]any{"tools": map[string]any{}},
			"serverInfo":      map[string]any{"name": t.name, "version": "1"},
		}, nil)
	case "ping":
		return reply(m.ID, map[string]any{}, nil)
	case "tools/list":
		list := make([]map[string]any, 0, len(t.tools))
		for _, tl := range t.tools {
			d := map[string]any{"name": tl.Name, "description": tl.Description, "inputSchema": tl.InputSchema}
			if tl.AlwaysLoad {
				d["_meta"] = map[string]any{"anthropic/alwaysLoad": true}
			}
			list = append(list, d)
		}
		return reply(m.ID, map[string]any{"tools": list}, nil)
	case "tools/call":
		var p struct {
			Name      string          `json:"name"`
			Arguments json.RawMessage `json:"arguments"`
			Meta      struct {
				ToolUseID string `json:"claudecode/toolUseId"`
			} `json:"_meta"`
		}
		if err := json.Unmarshal(m.Params, &p); err != nil {
			return reply(m.ID, nil, &rpcErr{Code: -32602, Message: "invalid params"})
		}
		for _, tl := range t.tools {
			if tl.Name == p.Name {
				text, isErr := tl.Call(ToolCall{SessionID: t.session, ToolUseID: p.Meta.ToolUseID}, p.Arguments)
				return reply(m.ID, map[string]any{
					"content": []map[string]any{{"type": "text", "text": text}},
					"isError": isErr,
				}, nil)
			}
		}
		return reply(m.ID, nil, &rpcErr{Code: -32602, Message: "unknown tool " + p.Name})
	}
	return reply(m.ID, nil, &rpcErr{Code: -32601, Message: "method not found: " + m.Method})
}

func reply(id json.RawMessage, result any, e *rpcErr) json.RawMessage {
	out := map[string]any{"jsonrpc": "2.0"}
	if len(id) > 0 {
		out["id"] = id
	} else {
		out["id"] = nil
	}
	if e != nil {
		out["error"] = e
	} else {
		out["result"] = result
	}
	b, _ := json.Marshal(out)
	return b
}

// handleMCP answers an mcp_message control request. A notification still gets
// an acknowledgement, since the CLI's control channel pairs every request with
// a response; an unknown server is an error response rather than silence, or
// the CLI would wait on it.
func (s *Session) handleMCP(requestID string, body ControlRequestBody) {
	var srv MCPServer
	for _, m := range s.opts.MCPServers {
		if m.Name() == body.ServerName {
			srv = m
		}
	}
	if srv == nil {
		_ = s.send(ControlResponse{Type: TypeControlResponse, Response: ControlResponseBody{
			Subtype: "error", RequestID: requestID, Error: "no MCP server named " + body.ServerName,
		}})
		return
	}
	resp := srv.Handle(body.Message)
	if resp == nil {
		resp = json.RawMessage(`{"jsonrpc":"2.0","result":{},"id":0}`)
	}
	_ = s.send(ControlResponse{Type: TypeControlResponse, Response: ControlResponseBody{
		Subtype: "success", RequestID: requestID, Response: map[string]json.RawMessage{"mcp_response": resp},
	}})
}

func mcpNames(servers []MCPServer) []string {
	var out []string
	for _, m := range servers {
		out = append(out, m.Name())
	}
	return out
}
