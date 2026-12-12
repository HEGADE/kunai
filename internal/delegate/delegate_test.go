package delegate

import (
	"context"
	"encoding/json"
	"path/filepath"
	"strings"
	"sync"
	"testing"
	"time"
)

type fakeHost struct {
	mu       sync.Mutex
	callers  map[string]Caller
	refuse   string
	started  []Spec
	prompts  map[string]string
	stopped  []string
	dead     map[string]bool
	costs    map[string]float64
	nextID   int
	onPrompt func(id string)
}

func newHost() *fakeHost {
	return &fakeHost{
		callers: map[string]Caller{"parent": {ID: "parent", Cwd: "/work"}},
		prompts: map[string]string{}, dead: map[string]bool{}, costs: map[string]float64{},
	}
}

func (h *fakeHost) Caller(id string) (Caller, bool) {
	h.mu.Lock()
	defer h.mu.Unlock()
	c, ok := h.callers[id]
	return c, ok
}
func (h *fakeHost) Delegates(context.Context) []Delegatable {
	return []Delegatable{{Name: "Codex", Kind: "codex", SignedIn: true, Model: "gpt-6.3-astra"}}
}
func (h *fakeHost) Resolve(_ context.Context, account, model string) (Target, string) {
	if h.refuse != "" {
		return Target{}, h.refuse
	}
	return Target{Account: account, Kind: "codex", Model: "gpt-6.3-astra"}, ""
}
func (h *fakeHost) Start(_ context.Context, spec Spec) (Child, error) {
	h.mu.Lock()
	defer h.mu.Unlock()
	h.nextID++
	h.started = append(h.started, spec)
	c := Child{ID: "child-" + string(rune('0'+h.nextID)), Cwd: spec.Cwd}
	if spec.Mode == ModeEdit {
		c.Branch, c.Worktree = "kunai/delegate-x", "/wt/x"
	}
	return c, nil
}
func (h *fakeHost) Prompt(id, text string) error {
	h.mu.Lock()
	h.prompts[id] = text
	fn := h.onPrompt
	h.mu.Unlock()
	if fn != nil {
		go fn(id)
	}
	return nil
}
func (h *fakeHost) Alive(id string) bool {
	h.mu.Lock()
	defer h.mu.Unlock()
	return !h.dead[id]
}
func (h *fakeHost) Stop(id string) {
	h.mu.Lock()
	h.stopped = append(h.stopped, id)
	h.mu.Unlock()
}
func (h *fakeHost) AddCost(parent string, usd float64) {
	h.mu.Lock()
	h.costs[parent] += usd
	h.mu.Unlock()
}
func (h *fakeHost) DiffStat(string) string { return " a.go | 2 +-\n 1 file changed" }

func args(v map[string]any) json.RawMessage { b, _ := json.Marshal(v); return b }

// A delegate that waits returns the child's reply, and its cost is billed to
// the parent exactly once.
func TestDelegateWaitsAndBillsTheParent(t *testing.T) {
	h := newHost()
	r := NewRegistry(h, "")
	h.onPrompt = func(id string) {
		r.OnResult(id, Outcome{Text: "the answer is 42", CostUSD: 0.37, OutputTokens: 120})
	}
	text, isErr := r.Delegate(context.Background(), "parent", "toolu_1", args(map[string]any{"account": "Codex", "task": "what is it"}))
	if isErr || !strings.Contains(text, "the answer is 42") || !strings.Contains(text, "$0.37") {
		t.Fatalf("got %v %q", isErr, text)
	}
	if h.costs["parent"] != 0.37 {
		t.Fatalf("parent billed %v, want 0.37", h.costs["parent"])
	}
	// A late duplicate result must not bill again.
	r.OnResult("child-1", Outcome{Text: "again", CostUSD: 1})
	if h.costs["parent"] != 0.37 {
		t.Fatalf("billed twice: %v", h.costs["parent"])
	}
	sp := h.started[0]
	if sp.Mode != ModeRead || sp.Cwd != "/work" || sp.Parent != "parent" || sp.ToolUseID != "toolu_1" {
		t.Fatalf("spec %+v", sp)
	}
	if !IsFrame(h.prompts["child-1"]) || !strings.Contains(h.prompts["child-1"], "read-only") || !strings.HasSuffix(h.prompts["child-1"], "what is it") {
		t.Fatalf("framed task: %q", h.prompts["child-1"])
	}
}

// A delegate cannot delegate: depth is one.
func TestChildCannotDelegate(t *testing.T) {
	h := newHost()
	h.callers["child"] = Caller{ID: "child", Cwd: "/w", Parent: "parent"}
	r := NewRegistry(h, "")
	for name, call := range map[string]func() (string, bool){
		"delegate": func() (string, bool) {
			return r.Delegate(context.Background(), "child", "t", args(map[string]any{"account": "Codex", "task": "x"}))
		},
		"list":   func() (string, bool) { return r.List(context.Background(), "child") },
		"status": func() (string, bool) { return r.Status("child", args(map[string]any{"id": "x"})) },
	} {
		text, isErr := call()
		if !isErr || !strings.Contains(text, "one level deep") {
			t.Errorf("%s: %v %q", name, isErr, text)
		}
	}
	if len(h.started) != 0 {
		t.Fatal("a child started a grandchild")
	}
}

// A shared session cannot delegate: a guest's prompt must not reach the
// owner's other accounts.
func TestGuardedSessionRefused(t *testing.T) {
	h := newHost()
	h.callers["shared"] = Caller{ID: "shared", Cwd: "/w", Guarded: true}
	r := NewRegistry(h, "")
	text, isErr := r.Delegate(context.Background(), "shared", "t", args(map[string]any{"account": "Codex", "task": "x"}))
	if !isErr || !strings.Contains(text, "shared") || len(h.started) != 0 {
		t.Fatalf("%v %q started=%d", isErr, text, len(h.started))
	}
}

// A walled or signed-out account is the answer, never a silent fallback.
func TestUnavailableAccountIsReportedNotRerouted(t *testing.T) {
	h := newHost()
	h.refuse = "Codex is out of quota until 18:00."
	r := NewRegistry(h, "")
	text, isErr := r.Delegate(context.Background(), "parent", "t", args(map[string]any{"account": "Codex", "task": "x"}))
	if !isErr || text != h.refuse || len(h.started) != 0 {
		t.Fatalf("%v %q started=%d", isErr, text, len(h.started))
	}
}

// Past the wait bound the call returns "still running" with the id, and
// delegate_status collects the answer later.
func TestTimeoutThenStatus(t *testing.T) {
	old := WaitTimeout
	WaitTimeout = 50 * time.Millisecond
	defer func() { WaitTimeout = old }()
	h := newHost()
	r := NewRegistry(h, "")
	text, isErr := r.Delegate(context.Background(), "parent", "t", args(map[string]any{"account": "Codex", "task": "slow"}))
	if isErr || !strings.Contains(text, "still running") || !strings.Contains(text, "child-1") {
		t.Fatalf("%v %q", isErr, text)
	}
	st, _ := r.Status("parent", args(map[string]any{"id": "child-1"}))
	if !strings.Contains(st, "still working") {
		t.Fatalf("status while running: %q", st)
	}
	r.OnResult("child-1", Outcome{Text: "done now"})
	st, isErr = r.Status("parent", args(map[string]any{"id": "child-1"}))
	if isErr || !strings.Contains(st, "done now") {
		t.Fatalf("status after: %v %q", isErr, st)
	}
	// Only the parent may read it.
	h.callers["other"] = Caller{ID: "other", Cwd: "/w"}
	if st, isErr := r.Status("other", args(map[string]any{"id": "child-1"})); !isErr {
		t.Fatalf("another session read the run: %q", st)
	}
}

// wait:false returns at once with the id.
func TestNoWait(t *testing.T) {
	h := newHost()
	r := NewRegistry(h, "")
	text, isErr := r.Delegate(context.Background(), "parent", "t", args(map[string]any{"account": "Codex", "task": "x", "wait": false}))
	if isErr || !strings.Contains(text, "child-1") || !strings.Contains(text, "delegate_status") {
		t.Fatalf("%v %q", isErr, text)
	}
}

// Stopping the parent stops its running children and releases a waiting call.
func TestStopCascade(t *testing.T) {
	h := newHost()
	r := NewRegistry(h, "")
	out := make(chan string, 1)
	go func() {
		text, _ := r.Delegate(context.Background(), "parent", "t", args(map[string]any{"account": "Codex", "task": "x"}))
		out <- text
	}()
	deadline := time.Now().Add(2 * time.Second)
	for len(r.running("parent")) == 0 && time.Now().Before(deadline) {
		time.Sleep(5 * time.Millisecond)
	}
	r.OnStop("parent")
	select {
	case text := <-out:
		if !strings.Contains(text, "stopped") {
			t.Fatalf("got %q", text)
		}
	case <-time.After(2 * time.Second):
		t.Fatal("the waiting call was not released by the stop")
	}
	if len(h.stopped) != 1 || h.stopped[0] != "child-1" {
		t.Fatalf("stopped %v", h.stopped)
	}
	if run, _ := r.Get("child-1"); run.State != StateStopped {
		t.Fatalf("state %q", run.State)
	}
	// The stopped turn's spend arrives after the stop and is still billed, once.
	r.OnResult("child-1", Outcome{CostUSD: 0.2, IsError: true})
	r.OnResult("child-1", Outcome{CostUSD: 0.2, IsError: true})
	if h.costs["parent"] != 0.2 {
		t.Fatalf("stopped child's spend billed %v, want 0.2 once", h.costs["parent"])
	}
	// Another session's stop touches nothing of ours.
	r.OnStop("someone-else")
}

// A child whose process dies without answering is reported, not waited on.
func TestDeadChildIsReported(t *testing.T) {
	oldEvery := livenessEvery
	livenessEvery = 10 * time.Millisecond
	defer func() { livenessEvery = oldEvery }()
	h := newHost()
	h.onPrompt = func(id string) {
		h.mu.Lock()
		h.dead[id] = true
		h.mu.Unlock()
	}
	r := NewRegistry(h, "")
	text, isErr := r.Delegate(context.Background(), "parent", "t", args(map[string]any{"account": "Codex", "task": "x"}))
	if !isErr || !strings.Contains(text, "ended before it answered") {
		t.Fatalf("%v %q", isErr, text)
	}
}

// Edit mode names its branch and what changed.
func TestEditModeReportsBranchAndDiff(t *testing.T) {
	h := newHost()
	r := NewRegistry(h, "")
	h.onPrompt = func(id string) { r.OnResult(id, Outcome{Text: "changed a.go"}) }
	text, isErr := r.Delegate(context.Background(), "parent", "t", args(map[string]any{"account": "Codex", "task": "fix it", "mode": "edit"}))
	if isErr || !strings.Contains(text, "kunai/delegate-x") || !strings.Contains(text, "1 file changed") {
		t.Fatalf("%v %q", isErr, text)
	}
	if !strings.Contains(h.prompts["child-1"], "own git worktree on branch kunai/delegate-x") {
		t.Fatalf("frame: %q", h.prompts["child-1"])
	}
	if _, isErr := r.Delegate(context.Background(), "parent", "t", args(map[string]any{"account": "Codex", "task": "x", "mode": "yolo"})); !isErr {
		t.Fatal("an unknown mode was accepted")
	}
}

// A run in flight when kunai went down is failed on load, never reported as
// still working.
func TestRegistryPersistsAndFailsOrphans(t *testing.T) {
	path := filepath.Join(t.TempDir(), "delegations.json")
	h := newHost()
	r := NewRegistry(h, path)
	_, _ = r.Delegate(context.Background(), "parent", "t", args(map[string]any{"account": "Codex", "task": "x", "wait": false}))
	r2 := NewRegistry(h, path)
	run, ok := r2.Get("child-1")
	if !ok || run.State != StateFailed || run.Parent != "parent" {
		t.Fatalf("%v %+v", ok, run)
	}
}
