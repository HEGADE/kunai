package delegate

import (
	"encoding/json"
	"fmt"
	"strings"
	"time"
)

// Tool names. kunai serves them from its own in-process MCP server, the same
// one render_chart lives in, so the CLI exposes them as mcp__kunai__<name>.
const (
	ServerName     = "kunai"
	ToolList       = "list_delegates"
	ToolDelegate   = "delegate"
	ToolStatus     = "delegate_status"
	FullToolPrefix = "mcp__" + ServerName + "__"
)

// IsTool reports whether a tool call is one of kunai's delegation tools.
func IsTool(name string) bool {
	switch name {
	case FullToolPrefix + ToolList, FullToolPrefix + ToolDelegate, FullToolPrefix + ToolStatus:
		return true
	}
	return false
}

// PromptLine is the one sentence of system prompt delegation gets, composed
// with the chart line. It says WHEN, and says it as an option: a session that
// delegated by reflex would spend somebody's other subscriptions on work it
// could do itself.
const PromptLine = "You can hand a task to another model the user has set up in kunai (Codex, Grok, GLM or another Claude account) with the " +
	FullToolPrefix + ToolDelegate + " tool: useful for a second opinion from a different model, a parallel read-only investigation, or spending a subscription with headroom. It is optional; do the work yourself when that is simpler."

// Descriptions. Short, because they are read on every turn.
const (
	ListDescription = "List the accounts and providers on this machine that a task can be delegated to: name, kind (claude, codex, grok, glm), whether it is signed in, the model it runs by default and the models that may be named. Call this before delegate if you do not already know the names."

	DelegateDescription = "Hand a task to another model the user has set up in kunai. It runs as a separate kunai session the user can open and watch, and its final reply comes back as this tool's result.\n" +
		"Good for: a second opinion from a different model, an investigation that can run while you work (wait: false), or using an account with quota to spare. Not for trivial work you can do directly.\n" +
		"The delegate cannot see this conversation: write the task so it stands alone (what to look at, what to answer, what form the answer takes).\n" +
		"mode \"read\" (default) can read the code but not change it or run commands. mode \"edit\" works in its own new git worktree on its own branch, so it never touches your files; the result names the branch and what changed.\n" +
		"An account that is signed out or out of quota is refused, never swapped for another. With wait (default true) the call returns when the delegate answers, or after 20 minutes with its id; with wait false it returns the id at once. Use delegate_status to collect a result later."

	StatusDescription = "Check on a delegate started from this session: its state, how long it has run, and its answer once it has one. Takes the id delegate returned."
)

// Schemas.
func ListSchema() json.RawMessage {
	return json.RawMessage(`{"type":"object","properties":{},"additionalProperties":false}`)
}

func DelegateSchema() json.RawMessage {
	s := map[string]any{
		"type": "object",
		"properties": map[string]any{
			"account": map[string]any{"type": "string", "description": "The account or provider name, as list_delegates gives it."},
			"model":   map[string]any{"type": "string", "description": "Optional: a model that account offers. Defaults to the account's own."},
			"task":    map[string]any{"type": "string", "description": "The task, self-contained: the delegate sees nothing else."},
			"cwd":     map[string]any{"type": "string", "description": "Optional: the folder to work in. Defaults to yours."},
			"mode":    map[string]any{"type": "string", "enum": []string{ModeRead, ModeEdit}, "description": "read (default): look, do not change. edit: change files in a new git worktree."},
			"wait":    map[string]any{"type": "boolean", "description": "Wait for the answer (default true). false returns the delegate's id at once."},
		},
		"required":             []string{"account", "task"},
		"additionalProperties": false,
	}
	b, _ := json.Marshal(s)
	return b
}

func StatusSchema() json.RawMessage {
	return json.RawMessage(`{"type":"object","properties":{"id":{"type":"string","description":"The id delegate returned."}},"required":["id"],"additionalProperties":false}`)
}

// Frame wraps a task in the note a delegate needs: who asked, that nobody will
// read anything but its final reply, and what it may do. The tag lets the
// Recent list recognise kunai's own wrapper (a first prompt starting with "<"
// is otherwise skipped as harness boilerplate).
func Frame(mode, branch, task string) string {
	var b strings.Builder
	fmt.Fprintf(&b, "<kunai-delegation mode=%q>\n", mode)
	b.WriteString("Another agent working in kunai delegated this task to you. It cannot see this conversation, only your final reply, so end with a self-contained report: what you found or did, with file paths and line numbers where they matter.\n")
	switch mode {
	case ModeEdit:
		if branch != "" {
			fmt.Fprintf(&b, "You are working in your own git worktree on branch %s, so change files freely here; nobody else is writing them. Do not commit unless the task asks you to, and list what you changed in the report.\n", branch)
		} else {
			b.WriteString("You may change files here. List what you changed in the report.\n")
		}
	default:
		b.WriteString("This is a read-only task: you can read and search the code but not change files or run commands.\n")
	}
	b.WriteString("</kunai-delegation>\n\n")
	b.WriteString(task)
	return b.String()
}

// IsFrame reports whether a prompt is a delegation's framed task.
func IsFrame(text string) bool { return strings.HasPrefix(text, "<kunai-delegation") }

// Report is what the parent's model reads about a run.
func Report(run Run) string {
	var b strings.Builder
	elapsed := run.EndedAt.Sub(run.StartedAt)
	if run.EndedAt.IsZero() {
		elapsed = time.Since(run.StartedAt)
	}
	switch run.State {
	case StateRunning:
		fmt.Fprintf(&b, "Delegate %s (%s) is still working, %s so far.", run.ID, label(run), clock(elapsed))
		return b.String()
	case StateDone:
		fmt.Fprintf(&b, "Delegate %s (%s) answered in %s", run.ID, label(run), clock(elapsed))
	case StateStopped:
		fmt.Fprintf(&b, "Delegate %s (%s) was stopped after %s: %s", run.ID, label(run), clock(elapsed), run.Reason)
	default:
		fmt.Fprintf(&b, "Delegate %s (%s) failed after %s: %s", run.ID, label(run), clock(elapsed), run.Reason)
	}
	if run.CostUSD > 0 || run.NewTokens+run.Cached+run.Output > 0 {
		fmt.Fprintf(&b, " (cost $%.2f; tokens %s new, %s cached, %s out)", run.CostUSD,
			short(run.NewTokens), short(run.Cached), short(run.Output))
	}
	b.WriteString(".\n")
	if run.Mode == ModeEdit && run.Branch != "" {
		fmt.Fprintf(&b, "Its changes are on branch %s in the worktree %s, not in your checkout.\n", run.Branch, run.Worktree)
		if strings.TrimSpace(run.DiffStat) != "" {
			b.WriteString("Changed:\n" + strings.TrimRight(run.DiffStat, "\n") + "\n")
		} else {
			b.WriteString("It changed no files.\n")
		}
	}
	if run.Reply != "" {
		b.WriteString("\nIts reply:\n\n" + run.Reply)
	} else if run.State == StateDone {
		b.WriteString("\nIt finished without saying anything.")
	}
	return strings.TrimRight(b.String(), "\n")
}

// label is "Codex · gpt-6.3-astra, read".
func label(run Run) string {
	s := run.Account
	if run.Model != "" {
		s += " · " + run.Model
	}
	return s + ", " + run.Mode
}

// title names the child in the sidebar: where it was sent and what about.
func title(t Target, task string) string {
	line := strings.TrimSpace(strings.SplitN(task, "\n", 2)[0])
	if r := []rune(line); len(r) > 60 {
		line = string(r[:60]) + "..."
	}
	return "Delegated to " + t.Account + ": " + line
}

func clock(d time.Duration) string {
	d = d.Round(time.Second)
	if d < time.Minute {
		return fmt.Sprintf("%ds", int(d.Seconds()))
	}
	if d < time.Hour {
		return fmt.Sprintf("%dm %ds", int(d.Minutes()), int(d.Seconds())%60)
	}
	return fmt.Sprintf("%dh %dm", int(d.Hours()), int(d.Minutes())%60)
}

func short(n int64) string {
	switch {
	case n >= 1_000_000:
		return fmt.Sprintf("%.1fM", float64(n)/1e6)
	case n >= 1_000:
		return fmt.Sprintf("%.1fk", float64(n)/1e3)
	}
	return fmt.Sprint(n)
}
