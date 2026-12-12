// Package delegate lets the agent in one kunai session hand a task to another
// account or provider set up on this machine (Codex, Grok, GLM, another Claude
// account), and get the answer back as the result of a tool call.
//
// The whole idea rests on a fact kunai already had: a provider session IS the
// full Claude Code harness with that provider's model as its brain. So a
// delegation is not a new kind of agent, it is an ordinary kunai session started
// from a tool call instead of from the New Session button, tagged with the
// session that asked for it, and watched until its turn ends. Claude Code's own
// subagents only take Anthropic models, and routing Claude's own traffic through
// a kunai proxy is ruled out because kunai never touches Claude's login; this is
// how the model in front of you reaches a different one.
//
// This package is the logic and only the logic: who may delegate, how the task
// is framed, waiting with a bound, the registry of what is running, stopping a
// parent's children, and billing a child's spend to its parent. Everything that
// needs the server (resolving an account, spawning the session, worktrees) is
// behind Host, so every rule here is testable without a CLI.
package delegate

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"sync"
	"time"
)

// Modes. Read is the default because it is the one that cannot surprise
// anybody: the child reads, answers, and changes nothing.
const (
	ModeRead = "read"
	ModeEdit = "edit"
)

// States of a delegation.
const (
	StateRunning = "running"
	StateDone    = "done"
	StateFailed  = "failed"
	StateStopped = "stopped"
)

// WaitTimeout bounds a waiting delegate call. Long enough for a real
// investigation, short enough that a parent turn is never held hostage by a
// child that has gone quiet: past it the call returns "still running" with the
// child's id, and delegate_status picks it up from there. A var for tests.
var WaitTimeout = 20 * time.Minute

// livenessEvery is how often a waiting call checks the child is still alive,
// so a child whose process died without a result is reported rather than
// waited on for the whole timeout. A var for tests.
var livenessEvery = 3 * time.Second

// keepRuns bounds the persisted registry. Old entries only tag Recent rows.
const keepRuns = 500

// Request is the delegate tool's input.
type Request struct {
	Account string `json:"account"`
	Model   string `json:"model,omitempty"`
	Task    string `json:"task"`
	Cwd     string `json:"cwd,omitempty"`
	Mode    string `json:"mode,omitempty"`
	// Wait is a pointer because absent means true: a model that leaves it out
	// wants the answer, which is the common case.
	Wait *bool `json:"wait,omitempty"`
}

// Caller is the session asking, as the registry needs to judge it.
type Caller struct {
	ID     string
	Cwd    string
	Parent string // non-empty: the caller is itself a delegate
	// Guarded is true while the caller is shared with a guest. A guest's prompt
	// must not be able to start sessions on the owner's other accounts, which a
	// delegation is, so a guarded caller is refused outright.
	Guarded bool
}

// Target is an account resolved and judged ready to take work.
type Target struct {
	Account string // the name as kunai knows it
	Kind    string // claude, codex, grok, glm, kimi
	Model   string // the model it will run, for display
}

// Spec is everything the host needs to start a child.
type Spec struct {
	Parent    string
	ToolUseID string
	Target    Target
	Model     string // requested model, "" for the account's own
	Cwd       string
	Mode      string
	Title     string
}

// Child is a started (not yet prompted) child session.
type Child struct {
	ID       string
	Cwd      string
	Branch   string // edit mode: the worktree's branch
	Worktree string // edit mode: the worktree's path
	Model    string // the model it actually runs, when the host knows better
}

// Delegatable is one entry of list_delegates.
type Delegatable struct {
	Name     string   `json:"name"`
	Kind     string   `json:"kind"`
	SignedIn bool     `json:"signed_in"`
	Model    string   `json:"model,omitempty"`  // what it runs when no model is named
	Models   []string `json:"models,omitempty"` // what may be named
	// Note says why it cannot take work right now (walled, signed out), so the
	// model does not pick it and learn the hard way.
	Note string `json:"note,omitempty"`
}

// Host is the server side of delegation.
type Host interface {
	// Caller describes a live session, false when there is none.
	Caller(id string) (Caller, bool)
	// Delegates lists what this machine can delegate to.
	Delegates(ctx context.Context) []Delegatable
	// Resolve judges an account: the target, or a sentence saying why it cannot
	// take work now (unknown, signed out, walled). Never a fallback.
	Resolve(ctx context.Context, account, model string) (Target, string)
	// Start creates the child session (armed, tagged with its parent) and
	// returns it before anything is sent, so the registry can be ready for an
	// answer before it can possibly arrive.
	Start(ctx context.Context, spec Spec) (Child, error)
	// Prompt sends the child its task.
	Prompt(childID, text string) error
	// Alive reports whether a session is still running.
	Alive(id string) bool
	// Stop interrupts a child's running turn.
	Stop(childID string)
	// AddCost bills a child's spend to its parent.
	AddCost(parentID string, usd float64)
	// DiffStat summarises what an edit-mode child changed in its worktree.
	DiffStat(worktree string) string
}

// Run is one delegation, as the registry keeps it.
type Run struct {
	ID        string    `json:"id"`
	Parent    string    `json:"parent"`
	ToolUseID string    `json:"tool_use_id,omitempty"`
	Account   string    `json:"account"`
	Kind      string    `json:"kind,omitempty"`
	Model     string    `json:"model,omitempty"`
	Mode      string    `json:"mode"`
	Cwd       string    `json:"cwd"`
	Branch    string    `json:"branch,omitempty"`
	Worktree  string    `json:"worktree,omitempty"`
	Title     string    `json:"title,omitempty"`
	State     string    `json:"state"`
	StartedAt time.Time `json:"started_at"`
	EndedAt   time.Time `json:"ended_at,omitempty"`
	Reply     string    `json:"reply,omitempty"`
	IsError   bool      `json:"is_error,omitempty"`
	Reason    string    `json:"reason,omitempty"` // why it failed or stopped
	CostUSD   float64   `json:"cost_usd,omitempty"`
	NewTokens int64     `json:"new_tokens,omitempty"`
	Cached    int64     `json:"cached_tokens,omitempty"`
	Output    int64     `json:"output_tokens,omitempty"`
	DiffStat  string    `json:"diff_stat,omitempty"`
}

// Outcome is a child's finished turn, as the session layer reports it.
type Outcome struct {
	Text         string
	IsError      bool
	CostUSD      float64
	NewTokens    int64
	CachedTokens int64
	OutputTokens int64
}

// Registry is every delegation this machine knows about.
type Registry struct {
	host Host
	path string

	mu   sync.Mutex
	runs map[string]*Run
	done map[string]chan struct{} // closed when a run leaves StateRunning
}

// NewRegistry loads the registry from path ("" keeps it in memory). Runs that
// were still running when kunai went down are marked failed: nothing is
// driving them any more and a status call must not report work that is not
// happening.
func NewRegistry(host Host, path string) *Registry {
	r := &Registry{host: host, path: path, runs: map[string]*Run{}, done: map[string]chan struct{}{}}
	if path != "" {
		if b, err := os.ReadFile(path); err == nil {
			var list []*Run
			if json.Unmarshal(b, &list) == nil {
				for _, run := range list {
					if run.State == StateRunning {
						run.State, run.Reason = StateFailed, "kunai restarted while it ran"
						if run.EndedAt.IsZero() {
							run.EndedAt = time.Now()
						}
					}
					r.runs[run.ID] = run
				}
			}
		}
	}
	return r
}

// Get returns a copy of a run.
func (r *Registry) Get(id string) (Run, bool) {
	r.mu.Lock()
	defer r.mu.Unlock()
	run, ok := r.runs[id]
	if !ok {
		return Run{}, false
	}
	return *run, true
}

// All returns a copy of every run, keyed by child id, for tagging lists.
func (r *Registry) All() map[string]Run {
	r.mu.Lock()
	defer r.mu.Unlock()
	out := make(map[string]Run, len(r.runs))
	for id, run := range r.runs {
		out[id] = *run
	}
	return out
}

// Children returns the ids of a parent's runs still in flight.
func (r *Registry) running(parent string) []string {
	r.mu.Lock()
	defer r.mu.Unlock()
	var out []string
	for id, run := range r.runs {
		if run.Parent == parent && run.State == StateRunning {
			out = append(out, id)
		}
	}
	return out
}

// Refusals the model reads. Each says what to do instead.
var (
	errNoCaller = errors.New("delegation is only available inside a kunai session")
	errShared   = errors.New("delegation is turned off in a shared session: a guest's request must not start work on the owner's other accounts")
	errDepth    = errors.New("you are a delegate yourself, and delegation is one level deep: do this task yourself and report back")
)

// Delegate runs the delegate tool. ctx is the tool call's own lifetime.
func (r *Registry) Delegate(ctx context.Context, callerID, toolUseID string, args json.RawMessage) (string, bool) {
	caller, err := r.admit(callerID)
	if err != nil {
		return err.Error(), true
	}
	var req Request
	if err := json.Unmarshal(args, &req); err != nil {
		return "invalid arguments: " + err.Error(), true
	}
	req.Account = strings.TrimSpace(req.Account)
	req.Task = strings.TrimSpace(req.Task)
	if req.Account == "" {
		return "name an account to delegate to; list_delegates says which there are", true
	}
	if req.Task == "" {
		return "the task is empty: say what the delegate should do", true
	}
	switch req.Mode {
	case "":
		req.Mode = ModeRead
	case ModeRead, ModeEdit:
	default:
		return fmt.Sprintf("mode %q is not one of read, edit", req.Mode), true
	}
	if strings.TrimSpace(req.Cwd) == "" {
		req.Cwd = caller.Cwd
	}
	wait := req.Wait == nil || *req.Wait

	// A walled or signed-out account is the ANSWER, not something to route
	// around: the model chose that account for a reason (a second opinion from a
	// particular model), and quietly running it somewhere else would hand back
	// an answer from a model it did not ask.
	target, why := r.host.Resolve(ctx, req.Account, req.Model)
	if why != "" {
		return why, true
	}
	child, err := r.host.Start(ctx, Spec{
		Parent: caller.ID, ToolUseID: toolUseID, Target: target, Model: req.Model,
		Cwd: req.Cwd, Mode: req.Mode, Title: title(target, req.Task),
	})
	if err != nil {
		return "the delegate could not be started: " + err.Error(), true
	}
	model := target.Model
	if child.Model != "" {
		model = child.Model
	}
	run := &Run{
		ID: child.ID, Parent: caller.ID, ToolUseID: toolUseID,
		Account: target.Account, Kind: target.Kind, Model: model, Mode: req.Mode,
		Cwd: child.Cwd, Branch: child.Branch, Worktree: child.Worktree,
		Title: title(target, req.Task), State: StateRunning, StartedAt: time.Now(),
	}
	done := make(chan struct{})
	r.mu.Lock()
	r.runs[run.ID] = run
	r.done[run.ID] = done
	r.saveLocked()
	r.mu.Unlock()

	if err := r.host.Prompt(child.ID, Frame(req.Mode, child.Branch, req.Task)); err != nil {
		r.finish(child.ID, StateFailed, "the task could not be sent: "+err.Error(), nil)
		return "the delegate started but would not take the task: " + err.Error(), true
	}
	if !wait {
		return fmt.Sprintf("Started delegate %s (%s). It is working now; call delegate_status with this id to collect the answer.", child.ID, label(*run)), false
	}
	return r.await(ctx, child.ID, done)
}

// admit decides whether a session may delegate at all.
func (r *Registry) admit(callerID string) (Caller, error) {
	caller, ok := r.host.Caller(callerID)
	if !ok {
		return Caller{}, errNoCaller
	}
	if caller.Guarded {
		return Caller{}, errShared
	}
	if caller.Parent != "" {
		return Caller{}, errDepth
	}
	return caller, nil
}

// await blocks until the child answers, dies, the bound passes, or the call
// itself is cancelled (the parent was stopped).
func (r *Registry) await(ctx context.Context, id string, done chan struct{}) (string, bool) {
	timeout := time.NewTimer(WaitTimeout)
	defer timeout.Stop()
	tick := time.NewTicker(livenessEvery)
	defer tick.Stop()
	for {
		select {
		case <-done:
			run, _ := r.Get(id)
			return Report(run), run.State != StateDone || run.IsError
		case <-ctx.Done():
			// The parent's tool call was cancelled: the parent was stopped, so
			// the child is too, or it would run on with nobody to answer to.
			r.stop(id, "the session that asked for it was stopped")
			run, _ := r.Get(id)
			return Report(run), true
		case <-timeout.C:
			run, _ := r.Get(id)
			return fmt.Sprintf("Delegate %s (%s) is still running after %s. It keeps working; call delegate_status with id %q to collect the answer later.",
				id, label(run), WaitTimeout.Round(time.Minute), id), false
		case <-tick.C:
			if !r.host.Alive(id) {
				r.finish(id, StateFailed, "the delegated session ended before it answered", nil)
			}
		}
	}
}

// Status runs the delegate_status tool.
func (r *Registry) Status(callerID string, args json.RawMessage) (string, bool) {
	if _, err := r.admit(callerID); err != nil {
		return err.Error(), true
	}
	var a struct {
		ID string `json:"id"`
	}
	if err := json.Unmarshal(args, &a); err != nil || strings.TrimSpace(a.ID) == "" {
		return "give the id the delegate call returned", true
	}
	run, ok := r.Get(strings.TrimSpace(a.ID))
	// Only the parent may read its child: another session's delegation is that
	// session's business, and an id is easy to have seen in a shared screen.
	if !ok || run.Parent != callerID {
		return "no delegation with that id was started from this session", true
	}
	if run.State == StateRunning && !r.host.Alive(run.ID) {
		r.finish(run.ID, StateFailed, "the delegated session ended before it answered", nil)
		run, _ = r.Get(run.ID)
	}
	return Report(run), false
}

// List runs the list_delegates tool.
func (r *Registry) List(ctx context.Context, callerID string) (string, bool) {
	if _, err := r.admit(callerID); err != nil {
		return err.Error(), true
	}
	list := r.host.Delegates(ctx)
	if len(list) == 0 {
		return "No other accounts or providers are set up on this machine. The user can add them in kunai's Settings.", false
	}
	b, _ := json.MarshalIndent(list, "", "  ")
	return string(b), false
}

// OnResult takes a finished turn of ANY session and settles it if it is a
// running delegate. Wired to session.Manager's turn-result hook.
func (r *Registry) OnResult(id string, out Outcome) {
	r.mu.Lock()
	run, ok := r.runs[id]
	running := ok && run.State == StateRunning
	// A child stopped mid-turn reports its turn's spend a moment AFTER the stop
	// settled the run (the interrupted turn still ends with a result). That
	// money was spent on the parent's behalf, so it is billed once, late,
	// rather than dropped because the run had already been closed.
	late := ok && run.State == StateStopped && run.CostUSD == 0 && out.CostUSD > 0 && time.Since(run.EndedAt) < time.Minute
	if late {
		run.CostUSD = out.CostUSD
		r.saveLocked()
	}
	parent := ""
	if ok {
		parent = run.Parent
	}
	r.mu.Unlock()
	if late {
		r.host.AddCost(parent, out.CostUSD)
	}
	if !running {
		return
	}
	state := StateDone
	reason := ""
	if out.IsError {
		state, reason = StateFailed, "the turn ended in an error"
	}
	r.finish(id, state, reason, &out)
}

// OnStop stops a parent's running children. Wired to session.Manager's stop
// and close hooks; a no-op for a session that delegated nothing.
func (r *Registry) OnStop(parentID string) {
	for _, id := range r.running(parentID) {
		r.stop(id, "the session that asked for it was stopped")
	}
}

func (r *Registry) stop(id, reason string) {
	r.mu.Lock()
	run, ok := r.runs[id]
	running := ok && run.State == StateRunning
	r.mu.Unlock()
	if !running {
		return
	}
	r.host.Stop(id)
	r.finish(id, StateStopped, reason, nil)
}

// finish settles a run once. The child's spend is billed to the parent here,
// exactly once, whichever way it ended: a child stopped half way through still
// spent what it spent.
func (r *Registry) finish(id, state, reason string, out *Outcome) {
	r.mu.Lock()
	run, ok := r.runs[id]
	if !ok || run.State != StateRunning {
		r.mu.Unlock()
		return
	}
	run.State, run.Reason, run.EndedAt = state, reason, time.Now()
	if out != nil {
		run.Reply, run.IsError = strings.TrimSpace(out.Text), out.IsError
		run.CostUSD = out.CostUSD
		run.NewTokens, run.Cached, run.Output = out.NewTokens, out.CachedTokens, out.OutputTokens
	}
	worktree, parent, cost := run.Worktree, run.Parent, run.CostUSD
	done := r.done[id]
	delete(r.done, id)
	r.mu.Unlock()

	// Outside the lock: both reach into the server.
	if worktree != "" {
		stat := r.host.DiffStat(worktree)
		r.mu.Lock()
		run.DiffStat = stat
		r.mu.Unlock()
	}
	if cost > 0 {
		r.host.AddCost(parent, cost)
	}
	r.mu.Lock()
	r.saveLocked()
	r.mu.Unlock()
	if done != nil {
		close(done)
	}
}

func (r *Registry) saveLocked() {
	if r.path == "" {
		return
	}
	list := make([]*Run, 0, len(r.runs))
	for _, run := range r.runs {
		list = append(list, run)
	}
	sort.Slice(list, func(i, j int) bool { return list[i].StartedAt.After(list[j].StartedAt) })
	if len(list) > keepRuns {
		for _, old := range list[keepRuns:] {
			delete(r.runs, old.ID)
		}
		list = list[:keepRuns]
	}
	b, err := json.Marshal(list)
	if err != nil {
		return
	}
	tmp := r.path + ".tmp"
	if err := os.MkdirAll(filepath.Dir(r.path), 0o755); err != nil {
		return
	}
	if err := os.WriteFile(tmp, b, 0o600); err != nil {
		return
	}
	_ = os.Rename(tmp, r.path)
}
