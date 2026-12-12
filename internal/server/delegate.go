package server

// The server half of delegation: kunai's delegate tools, and the Host that
// lets internal/delegate start real child sessions. See internal/delegate for
// what delegation is and the rules it keeps; this file is only how each rule
// meets the machinery that already exists.
//
// A child is an ORDINARY session: created through the same manager path as the
// New Session button, armed the same way (armSession), on the account's own
// compiled profile with its provider env. The only differences are the ones the
// tool asked for -- a parent, a toolset -- and they are all spawn-time fields
// that a respawn carries.

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"maps"
	"net/http"
	"os/exec"
	"path/filepath"
	"strings"
	"time"

	"github.com/hegade/kunai/internal/claude"
	"github.com/hegade/kunai/internal/delegate"
	"github.com/hegade/kunai/internal/session"
	"github.com/hegade/kunai/internal/worktree"
)

// delegateToolsOwner claims a read-mode child's withheld tools, so the share
// reconciler never reads them as an expired share and respawns the child.
const delegateToolsOwner = "delegate"

// delegateEditable is what an edit-mode child may use with nobody watching:
// reading, plus changing files in its own worktree. Not Bash: a shell run with
// nobody to ask is a shell that can reach past the worktree (a push, a delete
// in the home directory), and the worktree is the whole promise of edit mode.
var delegateEditable = append(append([]string(nil), reviewReadable...),
	"Write", "Edit", "MultiEdit", "NotebookEdit")

// delegateEditWithheld keeps the shell out of an edit-mode child's toolset.
var delegateEditWithheld = []string{"Bash", "BashOutput", "KillShell", "KillBash", "Monitor"}

// registerDelegateTools puts list_delegates, delegate and delegate_status on
// kunai's in-process MCP server, and wires the manager's hooks to the registry.
// Called once from New, before any session exists.
func (s *Server) registerDelegateTools() {
	path := ""
	if s.cfg.DataDir != "" {
		path = filepath.Join(s.cfg.DataDir, "delegations.json")
	}
	reg := delegate.NewRegistry(delegateHost{s}, path)
	s.delegates = reg
	s.mgr.SetTurnResultHook(func(id string, out session.TurnOutcome) {
		reg.OnResult(id, delegate.Outcome{
			Text: out.Text, IsError: out.IsError, CostUSD: out.CostUSD,
			NewTokens: out.NewTokens, CachedTokens: out.CachedTokens, OutputTokens: out.OutputTokens,
		})
	})
	s.mgr.SetStopHook(reg.OnStop)
	s.mgr.SetCloseHook(reg.OnStop)

	// Auto-allowed, because a delegation asks nothing of the person: the child
	// is visible in the sidebar and its own toolset is the boundary. That does
	// NOT let a guest through: the tools refuse any session with a share guard
	// installed (delegate.Caller.Guarded), checked at call time, since a guard
	// is installed on a running session long after its toolset was fixed.
	s.mgr.RegisterTool(session.KunaiTool{
		MCPTool: claude.MCPTool{
			Name: delegate.ToolList, Description: delegate.ListDescription,
			InputSchema: delegate.ListSchema(),
			Call: func(c claude.ToolCall, _ json.RawMessage) (string, bool) {
				return reg.List(s.lifetime(), c.SessionID)
			},
		},
		AutoAllow: true, TopLevelOnly: true,
	})
	s.mgr.RegisterTool(session.KunaiTool{
		MCPTool: claude.MCPTool{
			Name: delegate.ToolDelegate, Description: delegate.DelegateDescription,
			InputSchema: delegate.DelegateSchema(),
			// Loaded from the first turn, or the prompt line names a tool the
			// model has to search for before it can use it; the other two are
			// found by name from this one's description.
			AlwaysLoad: true,
			Call: func(c claude.ToolCall, args json.RawMessage) (string, bool) {
				return reg.Delegate(s.lifetime(), c.SessionID, c.ToolUseID, args)
			},
		},
		Prompt:    delegate.PromptLine,
		AutoAllow: true, TopLevelOnly: true,
	})
	s.mgr.RegisterTool(session.KunaiTool{
		MCPTool: claude.MCPTool{
			Name: delegate.ToolStatus, Description: delegate.StatusDescription,
			InputSchema: delegate.StatusSchema(),
			Call: func(c claude.ToolCall, args json.RawMessage) (string, bool) {
				return reg.Status(c.SessionID, args)
			},
		},
		AutoAllow: true, TopLevelOnly: true,
	})
}

// tagDelegates marks every child in a session list with the delegation it is
// answering, so the parent's tool card can find it and the sidebar can nest it.
func (s *Server) tagDelegates(metas []session.Meta) {
	if s.delegates == nil {
		return
	}
	runs := s.delegates.All()
	for i := range metas {
		if run, ok := runs[metas[i].ID]; ok {
			metas[i].Parent = run.Parent
			metas[i].Delegate = delegateTag(run)
		}
	}
}

func delegateTag(run delegate.Run) *session.DelegateTag {
	return &session.DelegateTag{
		ToolUseID: run.ToolUseID, Account: run.Account, Kind: run.Kind, Model: run.Model,
		Mode: run.Mode, Branch: run.Branch, State: run.State,
	}
}

// handleDelegations lists runs for the app: GET /api/delegations?parent=<id>.
// The parent's tool card reads its child from here when the child is no longer
// in the live list (it was closed, or kunai restarted).
func (s *Server) handleDelegations(w http.ResponseWriter, r *http.Request) {
	parent := r.URL.Query().Get("parent")
	out := []delegateView{}
	if s.delegates != nil {
		for _, run := range s.delegates.All() {
			if parent != "" && run.Parent != parent {
				continue
			}
			out = append(out, delegateView{ID: run.ID, Parent: run.Parent, DelegateTag: *delegateTag(run),
				StartedAt: run.StartedAt.UnixMilli(), EndedAt: endedMS(run.EndedAt), CostUSD: run.CostUSD})
		}
	}
	writeJSON(w, http.StatusOK, out)
}

type delegateView struct {
	ID     string `json:"id"`
	Parent string `json:"parent"`
	session.DelegateTag
	StartedAt int64   `json:"started_at"`
	EndedAt   int64   `json:"ended_at,omitempty"`
	CostUSD   float64 `json:"cost_usd,omitempty"`
}

func endedMS(t time.Time) int64 {
	if t.IsZero() {
		return 0
	}
	return t.UnixMilli()
}

// delegateHost is the Server as internal/delegate sees it.
type delegateHost struct{ s *Server }

func (h delegateHost) Caller(id string) (delegate.Caller, bool) {
	sess, ok := h.s.mgr.Get(id)
	if !ok {
		return delegate.Caller{}, false
	}
	return delegate.Caller{ID: sess.ID, Cwd: sess.Cwd, Parent: sess.Parent(), Guarded: sess.Guarded()}, true
}

func (h delegateHost) Alive(id string) bool { _, ok := h.s.mgr.Get(id); return ok }

func (h delegateHost) Stop(id string) {
	if sess, ok := h.s.mgr.Get(id); ok {
		_ = sess.Interrupt()
	}
}

func (h delegateHost) AddCost(parent string, usd float64) {
	if sess, ok := h.s.mgr.Get(parent); ok {
		sess.AddDelegatedCost(usd)
	}
}

func (h delegateHost) Prompt(id, text string) error {
	sess, ok := h.s.mgr.Get(id)
	if !ok {
		return errors.New("the session is gone")
	}
	return sess.Prompt(text, nil, nil)
}

// Delegates lists every account and provider with what it would run. Kept to
// cached checks (auth status is cached, quota readings are cached for a
// minute), because the model calls this as a quick look, not as a probe.
func (h delegateHost) Delegates(ctx context.Context) []delegate.Delegatable {
	s := h.s
	var out []delegate.Delegatable
	for _, p := range s.cliList() {
		if isProxyProfile(p) {
			continue
		}
		d := delegate.Delegatable{Name: p.Name, Kind: "claude", Model: s.model(),
			Models: []string{"opus", "sonnet", "haiku"}}
		d.SignedIn = authOKCached(p)
		if !d.SignedIn {
			d.Note = "signed out"
		} else if why := s.walledNote(ctx, p.Name, false); why != "" {
			d.Note = why
		}
		out = append(out, d)
	}
	for _, p := range s.providerList() {
		d := delegate.Delegatable{Name: p.Name, Kind: providerKind(p), Model: providerDisplayModel(p)}
		if why := s.providerLoginRefusal(ctx, p.Name); why != "" {
			d.Note = why
		} else {
			d.SignedIn = true
			d.Models = s.providerModelIDs(ctx, p)
			if why := s.walledNote(ctx, p.Name, true); why != "" {
				d.Note = why
			}
		}
		out = append(out, d)
	}
	return out
}

// walledNote says why an account cannot take work right now because its quota
// is spent, or "" when it can (or nobody can tell).
func (s *Server) walledNote(ctx context.Context, name string, provider bool) string {
	var u *Usage
	if provider {
		p := s.providerNamed(name)
		if p == nil {
			return ""
		}
		u = s.providerUsage(ctx, *p)
	} else {
		prof, ok := s.lookupCLI(name)
		if !ok {
			return ""
		}
		u, _ = s.usage.get(ctx, prof, s.cfg.DataDir)
	}
	a := availabilityFromUsage(name, provider, u)
	if a.Known && a.Remaining <= failoverFloor {
		return fmt.Sprintf("%s is out of quota until %s", name, resetLabel(a.ResetsAt))
	}
	return ""
}

// providerModelIDs is what may be named for a provider: z.ai's documented
// list for GLM, or what the provider's own endpoint lists (for Codex, the
// account's own catalogue, served by the native proxy).
func (s *Server) providerModelIDs(ctx context.Context, p Provider) []string {
	if providerKind(p) == glmKind {
		return glmModels
	}
	prof := s.providerProfile(p)
	base := prof.Env["ANTHROPIC_BASE_URL"]
	if base == "" {
		return nil
	}
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, base+"/v1/models", nil)
	if err != nil {
		return nil
	}
	return listModels(req, base, prof.Env["ANTHROPIC_AUTH_TOKEN"])
}

// Resolve judges an account. Never a fallback: an account that cannot take the
// work says so, and the calling model decides what to do about it.
func (h delegateHost) Resolve(ctx context.Context, account, model string) (delegate.Target, string) {
	s := h.s
	prof, ok := s.lookupCLI(account)
	if !ok {
		names := strings.Join(s.cliNames(), ", ")
		return delegate.Target{}, fmt.Sprintf("there is no account or provider called %q on this machine; the ones there are: %s", account, names)
	}
	t := delegate.Target{Account: prof.Name, Kind: "claude", Model: s.model()}
	if p := s.providerNamed(prof.Name); p != nil {
		t.Kind, t.Model = providerKind(*p), providerDisplayModel(*p)
		if why := s.providerLoginRefusal(ctx, p.Name); why != "" {
			return delegate.Target{}, why
		}
		if why := s.walledNote(ctx, p.Name, true); why != "" {
			return delegate.Target{}, why + ". Pick another account, or wait."
		}
		if model != "" {
			if ids := s.providerModelIDs(ctx, *p); len(ids) > 0 && !containsFold(ids, model) {
				return delegate.Target{}, fmt.Sprintf("%s does not offer %q; it offers: %s", p.Name, model, strings.Join(ids, ", "))
			}
			t.Model = model
		}
		return t, ""
	}
	if why := missingCLI(prof.Bin); why != "" {
		return delegate.Target{}, why
	}
	if !authOKCached(prof) {
		return delegate.Target{}, fmt.Sprintf("%s is signed out. The user can sign it in again in kunai's Accounts.", prof.Name)
	}
	if why := s.walledNote(ctx, prof.Name, false); why != "" {
		return delegate.Target{}, why + ". Pick another account, or wait."
	}
	if model != "" {
		t.Model = model
	}
	return t, ""
}

func containsFold(list []string, v string) bool {
	for _, x := range list {
		if strings.EqualFold(x, v) {
			return true
		}
	}
	return false
}

// Start creates the child session.
func (h delegateHost) Start(ctx context.Context, spec delegate.Spec) (delegate.Child, error) {
	s := h.s
	prof, ok := s.lookupCLI(spec.Target.Account)
	if !ok {
		return delegate.Child{}, fmt.Errorf("no account called %q", spec.Target.Account)
	}
	model := s.model()
	if isProxyProfile(prof) {
		// A named provider model is baked into THIS child's env only. Pinning it
		// on the provider (what the model picker does) would change the
		// provider's default for every later session as a side effect of one
		// tool call.
		if spec.Model != "" {
			prof.Env = maps.Clone(prof.Env)
			for _, key := range providerSlotEnv {
				prof.Env[key] = spec.Model
			}
		}
	} else if spec.Model != "" {
		model = spec.Model
	}
	prof = s.prepareCodexProfile(ctx, prof)

	opts := session.CreateOptions{
		Cwd: spec.Cwd, Title: spec.Title, Model: model, Effort: s.effort(),
		CLIName: prof.Name, Bin: prof.Bin, Env: prof.effectiveEnv(),
		Parent: spec.Parent,
		// Nobody is watching a delegate either, so it answers its own asks and
		// can never park on one. See CreateOptions.Unattended.
		Mode:       session.LoopPermissionMode,
		ToolsOwner: delegateToolsOwner,
	}
	child := delegate.Child{Model: spec.Target.Model}
	switch spec.Mode {
	case delegate.ModeEdit:
		if s.worktrees == nil {
			return delegate.Child{}, errors.New("edit mode needs a worktree, and worktrees need a data directory")
		}
		if !worktree.IsRepo(spec.Cwd) {
			return delegate.Child{}, fmt.Errorf("edit mode works in a new git worktree, and %s is not in a git repository; use read mode, or give a cwd inside a repository", spec.Cwd)
		}
		// Only a setup command the PROJECT declared is run. A suggested one is
		// a guess kunai shows a person before running, and there is no person
		// here to show it to.
		none := ""
		req := createRequest{Repo: spec.Cwd, Name: "delegate-" + spec.Target.Account, Setup: &none}
		if p := s.worktrees.setupFor(spec.Cwd); p.Source == worktree.SourceProject {
			req.Setup = &p.Command
		}
		rec, err := s.worktrees.create(req)
		if err != nil {
			return delegate.Child{}, errors.New(humanWorktreeError(err))
		}
		if err := s.applyWorktree(ctx, &opts, rec.Path); err != nil {
			return delegate.Child{}, err
		}
		opts.DisallowedTools, opts.Unattended = delegateEditWithheld, delegateEditable
		child.Branch, child.Worktree = rec.Branch, rec.Path
	default:
		opts.DisallowedTools, opts.Unattended = reviewToolset, reviewReadable
	}
	sess, err := s.mgr.Create(ctx, opts)
	if err != nil {
		return delegate.Child{}, err
	}
	s.armSession(sess)
	child.ID, child.Cwd = sess.ID, sess.Cwd
	return child, nil
}

// DiffStat is what an edit-mode child changed against where its branch began,
// committed or not, plus any new file git does not track yet.
func (h delegateHost) DiffStat(wt string) string {
	rec, ok := h.s.worktrees.get(wt)
	if !ok {
		return ""
	}
	base := rec.BaseSHA
	if base == "" {
		base = "HEAD"
	}
	var b strings.Builder
	if out, err := exec.Command("git", "-C", wt, "diff", "--stat", base).Output(); err == nil {
		b.Write(out)
	}
	if out, err := exec.Command("git", "-C", wt, "ls-files", "--others", "--exclude-standard").Output(); err == nil {
		for _, f := range strings.Fields(string(out)) {
			fmt.Fprintf(&b, " %s (new, untracked)\n", f)
		}
	}
	return b.String()
}
