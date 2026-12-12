package claude

import (
	"encoding/json"
	"strings"
	"testing"
)

func testServer() *ToolServer {
	return NewToolServer("kunai", "sess-1", MCPTool{
		Name: "echo", Description: "d", InputSchema: json.RawMessage(`{"type":"object"}`), AlwaysLoad: true,
		Call: func(c ToolCall, args json.RawMessage) (string, bool) {
			return "got " + string(args) + " from " + c.SessionID + "/" + c.ToolUseID, strings.Contains(string(args), "bad")
		},
	})
}

func rpc(t *testing.T, s MCPServer, msg string) map[string]any {
	t.Helper()
	out := s.Handle(json.RawMessage(msg))
	if out == nil {
		return nil
	}
	var v map[string]any
	if err := json.Unmarshal(out, &v); err != nil {
		t.Fatalf("reply %s: %v", out, err)
	}
	return v
}

// The exchange the CLI makes, in the order it makes it (captured from 2.1.346).
func TestToolServerSpeaksTheCLIsExchange(t *testing.T) {
	s := testServer()
	init := rpc(t, s, `{"method":"initialize","params":{"protocolVersion":"2025-11-25"},"jsonrpc":"2.0","id":0}`)
	if init["result"].(map[string]any)["protocolVersion"] != "2025-11-25" {
		t.Fatalf("initialize did not echo the client's version: %v", init)
	}
	if rpc(t, s, `{"jsonrpc":"2.0","method":"notifications/initialized"}`) != nil {
		t.Fatal("a notification was answered")
	}
	list := rpc(t, s, `{"method":"tools/list","jsonrpc":"2.0","id":1}`)
	tools := list["result"].(map[string]any)["tools"].([]any)
	tl := tools[0].(map[string]any)
	if tl["name"] != "echo" || tl["_meta"].(map[string]any)["anthropic/alwaysLoad"] != true {
		t.Fatalf("tools/list: %v", tl)
	}
	call := rpc(t, s, `{"method":"tools/call","params":{"name":"echo","arguments":{"a":1},"_meta":{"claudecode/toolUseId":"toolu_9","progressToken":2}},"jsonrpc":"2.0","id":2}`)
	res := call["result"].(map[string]any)
	if res["isError"] != false || !strings.Contains(res["content"].([]any)[0].(map[string]any)["text"].(string), `{"a":1} from sess-1/toolu_9`) {
		t.Fatalf("tools/call: %v", res)
	}
	bad := rpc(t, s, `{"method":"tools/call","params":{"name":"echo","arguments":{"bad":1}},"jsonrpc":"2.0","id":3}`)
	if bad["result"].(map[string]any)["isError"] != true {
		t.Fatalf("an error answer was not flagged: %v", bad)
	}
	if rpc(t, s, `{"method":"nope","jsonrpc":"2.0","id":4}`)["error"] == nil {
		t.Fatal("an unknown method was not an error")
	}
}

// The initialize request names the in-process servers, which is the whole of
// what makes the CLI connect to them.
func TestInitializeNamesSDKServers(t *testing.T) {
	b, _ := json.Marshal(InitializeRequest{Subtype: SubInitialize, SDKMCPServers: mcpNames([]MCPServer{testServer()})})
	if !strings.Contains(string(b), `"sdkMcpServers":["kunai"]`) {
		t.Fatalf("initialize: %s", b)
	}
	b, _ = json.Marshal(InitializeRequest{Subtype: SubInitialize})
	if strings.Contains(string(b), "sdkMcpServers") {
		t.Fatalf("an empty server list was sent: %s", b)
	}
}
