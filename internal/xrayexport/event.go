// Package xrayexport sends X-ray's per-call metadata to the user's own PostHog
// project, when, and only when, they turn it on.
//
// What may leave the machine is decided here and nowhere else, by one rule:
// numbers, categories and names kunai or the CLI define go out; nothing the
// user typed, the model wrote, or that came out of a file does. A prompt, a
// reply, a file's contents, a command's arguments, a path, a branch, a title,
// an error's text: none of them has a field to travel in, because an event is
// built field by field from structured values rather than by stripping things
// out of a record that held them. Values that would identify somebody (a
// session, a machine, an account, a project, a file) are hashed with a key
// that never leaves the machine, so they can be grouped by but not guessed.
package xrayexport

import (
	"crypto/hmac"
	"crypto/sha256"
	"encoding/hex"
	"path/filepath"
	"runtime"
	"strings"
	"time"

	"github.com/hegade/kunai/internal/usagestats"
)

// EventName is what every exported event is called in PostHog.
const EventName = "kunai_model_call"

// hasher turns an identifying value into a stable, unguessable token: the
// first 16 hex characters of an HMAC-SHA256 under a per-install secret. A
// plain hash of a project name could be reversed by hashing likely names;
// without the secret it cannot.
type hasher []byte

func (h hasher) sum(v string) string {
	if v == "" {
		return ""
	}
	m := hmac.New(sha256.New, h)
	m.Write([]byte(v))
	return hex.EncodeToString(m.Sum(nil))[:16]
}

// Options are the user's choices about what is sent in the clear.
type Options struct {
	ProjectNames bool // send project names as they are, rather than hashed
	HashTargets  bool // hash a file's relative path (the default)
}

// Env is what the machine knows about itself.
type Env struct {
	Machine      string // this machine's id
	KunaiVersion string
}

// Build turns one model call into an event's properties. It is the only place
// an event is made, and every value in it is one of the allowed fields below.
func Build(h hasher, opt Options, env Env, m usagestats.Meta, c *usagestats.Call) map[string]any {
	p := map[string]any{
		"machine_id":    h.sum(env.Machine),
		"os":            runtime.GOOS,
		"arch":          runtime.GOARCH,
		"kunai_version": env.KunaiVersion,
		"session_id":    h.sum(m.Session),
		"turn_index":    c.Turn,
		"call_index":    c.Index,
		"session_kind":  m.Kind,
		"provider":      usagestats.Agent(c.Model),
		"model":         safeWord(c.Model),
		"account":       h.sum(m.Account),
		"agent_depth":   0,

		"input_tokens":          c.Tokens.Input,
		"output_tokens":         c.Tokens.Output,
		"cache_read_tokens":     c.Tokens.CacheRead,
		"cache_write_5m_tokens": c.Tokens.CacheWrite5m,
		"cache_write_1h_tokens": c.Tokens.CacheWrite1h,
		"context_tokens":        c.Context,
		"cost_usd":              round(c.Cost),
		"priced":                c.Priced,
		"carried_tokens":        c.Live,
		"carried_cost_usd":      round(c.Carried),
		"cache_rebuilt":         c.Miss,
		"tool_count":            len(c.Tools),
		"compaction":            c.Compact != nil,

		// Not a person: no profile is made for the id these events carry.
		"$process_person_profile": false,
	}
	set := func(k string, v string) {
		if v != "" {
			p[k] = v
		}
	}
	set("cli_version", safeWord(m.Version))
	set("session_source", source(m.Entry))
	set("effort", safeWord(c.Effort))
	set("permission_mode", safeWord(c.Mode))
	set("stop_reason", safeWord(c.Stop))
	if w := window(c.Model, c.Context); w > 0 {
		p["context_window"] = w
		p["context_pct"] = round(float64(c.Context) * 100 / float64(w))
	}
	if m.Parent != "" {
		p["parent_session_id"] = h.sum(m.Parent)
		p["agent_depth"] = 1
		set("subagent_type", safeWord(m.Agent))
	}
	proj := usagestats.ProjectOf(m.Cwd)
	if opt.ProjectNames {
		set("project", safeWord(proj))
	} else {
		set("project", h.sum(proj))
	}
	if cp := c.Compact; cp != nil {
		set("compaction_trigger", safeWord(cp.Trigger))
		if cp.Pre > 0 {
			p["pre_tokens"] = cp.Pre
		}
		if cp.Post > 0 {
			p["post_tokens"] = cp.Post
		}
	}

	if len(c.Tools) > 0 {
		t := c.Tools[0]
		set("tool_name", safeWord(t.Name))
		set("tool_kind", toolKind(t.Name))
		set("mcp_server", mcpServer(t.Name))
		set("command_name", safeWord(t.Command))
		if t.File != "" {
			set("file_ext", fileExt(t.File))
			// Hashed, any file can be told apart from any other. In the
			// clear, only a path inside the session's folder is sent; a file
			// elsewhere sends nothing, since its name alone could be anything.
			if opt.HashTargets {
				set("tool_target", h.sum(t.File))
			} else {
				set("tool_target", safePath(t.File))
			}
		} else if t.Command != "" {
			set("tool_target", safeWord(t.Command))
		}
		if t.Done {
			p["result_bytes"] = t.ResultSize
			p["result_tokens"] = t.ResultTok
			p["tool_error"] = t.Error
			if t.ResultAt > 0 && t.At > 0 && t.ResultAt >= t.At {
				p["tool_duration_ms"] = t.ResultAt - t.At
			}
		}
	}
	return p
}

// Allowed is every property an event may carry. A test holds Build to it.
var Allowed = map[string]bool{
	"machine_id": true, "os": true, "arch": true, "kunai_version": true, "cli_version": true,
	"session_id": true, "parent_session_id": true, "turn_index": true, "call_index": true,
	"session_kind": true, "session_source": true, "project": true,
	"provider": true, "model": true, "effort": true, "account": true, "permission_mode": true,
	"input_tokens": true, "output_tokens": true, "cache_read_tokens": true,
	"cache_write_5m_tokens": true, "cache_write_1h_tokens": true, "context_tokens": true,
	"context_window": true, "context_pct": true, "cost_usd": true, "priced": true,
	"carried_tokens": true, "carried_cost_usd": true, "cache_rebuilt": true,
	"tool_duration_ms": true, "tool_count": true, "tool_name": true, "tool_kind": true,
	"mcp_server": true, "command_name": true, "file_ext": true, "tool_target": true,
	"result_bytes": true, "result_tokens": true, "tool_error": true,
	"subagent_type": true, "agent_depth": true, "compaction": true, "compaction_trigger": true,
	"pre_tokens": true, "post_tokens": true, "stop_reason": true,
	"$process_person_profile": true, "distinct_id": true,
}

// Timestamp is the call's time in the form PostHog takes.
func Timestamp(c *usagestats.Call) string {
	if c.At == 0 {
		return ""
	}
	return time.UnixMilli(c.At).UTC().Format(time.RFC3339Nano)
}

func round(f float64) float64 {
	return float64(int64(f*1e6+0.5)) / 1e6
}

// safeWord passes a short identifier made of name characters, and nothing
// else. Every category-like value goes through it, so a field that one day
// holds something unexpected sends nothing rather than sending it.
func safeWord(s string) string {
	if s == "" || len(s) > 64 {
		return ""
	}
	for _, r := range s {
		if !(r >= 'a' && r <= 'z' || r >= 'A' && r <= 'Z' || r >= '0' && r <= '9' ||
			r == '-' || r == '_' || r == '.' || r == '+' || r == '[' || r == ']') {
			return ""
		}
	}
	return s
}

// safePath passes a relative path of name characters, for a user who turned
// target hashing off. An absolute path, a home-relative one, or one that
// climbs out of the project is never sent.
func safePath(p string) string {
	if p == "" || len(p) > 200 || strings.HasPrefix(p, "/") || strings.HasPrefix(p, "~") || strings.HasPrefix(p, "..") {
		return ""
	}
	for _, seg := range strings.Split(p, "/") {
		if safeWord(seg) == "" {
			return ""
		}
	}
	return p
}

func fileExt(p string) string {
	e := strings.TrimPrefix(strings.ToLower(filepath.Ext(p)), ".")
	if len(e) > 10 {
		return ""
	}
	return safeWord(e)
}

func source(entry string) string {
	switch entry {
	case "sdk-cli":
		return "app"
	case "cli":
		return "terminal"
	}
	return ""
}

func mcpServer(tool string) string {
	if !strings.HasPrefix(tool, "mcp__") {
		return ""
	}
	rest := strings.TrimPrefix(tool, "mcp__")
	if i := strings.Index(rest, "__"); i > 0 {
		return safeWord(rest[:i])
	}
	return ""
}

func toolKind(tool string) string {
	switch {
	case strings.HasPrefix(tool, "mcp__"):
		return "mcp"
	}
	switch tool {
	case "Read", "NotebookRead", "WebFetch":
		return "read"
	case "Edit", "MultiEdit", "Write", "NotebookEdit":
		return "write"
	case "Bash", "BashOutput", "KillShell", "Monitor":
		return "shell"
	case "Grep", "Glob", "WebSearch", "ToolSearch", "LS":
		return "search"
	case "Task", "Agent", "SendMessage":
		return "agent"
	}
	return "other"
}

// window is the context window a call ran in, as near as can be told: a call
// past 200k was necessarily in a long-context window.
func window(model string, ctx int64) int64 {
	m := strings.ToLower(model)
	switch {
	case strings.HasPrefix(m, "gpt"), strings.HasPrefix(m, "codex"):
		return 272_000
	case strings.HasPrefix(m, "grok"):
		return 256_000
	case strings.HasPrefix(m, "claude"):
		if strings.Contains(m, "[1m]") || ctx > 200_000 {
			return 1_000_000
		}
		return 200_000
	}
	return 0
}
