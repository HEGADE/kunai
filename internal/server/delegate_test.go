package server

import (
	"encoding/json"
	"os/exec"
	"slices"
	"strings"
	"testing"

	"github.com/hegade/kunai/internal/delegate"
	"github.com/hegade/kunai/internal/session"
)

type denyAll struct{}

func (denyAll) Check(string, json.RawMessage) string { return "outside the share" }
func (denyAll) AutoMode() string                     { return "" }

func delegateFixture(t *testing.T) (*Server, string) {
	t.Helper()
	bin := fakeCLI(t)
	data := t.TempDir()
	srv := &Server{mgr: session.NewManager(), cfg: Config{DataDir: data}}
	srv.clis = []CLIProfile{{Name: "Claude", Bin: bin}, {Name: "Work", Bin: bin, Dir: t.TempDir()}}
	srv.worktrees = newWorktreeStore(data, srv.mgr.List)
	srv.registerDelegateTools()
	t.Cleanup(srv.mgr.CloseAll)
	return srv, bin
}

// A read-mode child is an ordinary session on the chosen account, tagged with
// its parent, with the reviewer's unattended read-only toolset: it cannot edit
// or run commands, and it answers its own permission asks.
func TestDelegateReadModeChild(t *testing.T) {
	srv, _ := delegateFixture(t)
	cwd := t.TempDir()
	child, err := delegateHost{srv}.Start(t.Context(), delegate.Spec{
		Parent: "parent-1", Target: delegate.Target{Account: "Work", Kind: "claude"},
		Cwd: cwd, Mode: delegate.ModeRead, Title: "Delegated to Work: look",
	})
	if err != nil {
		t.Fatal(err)
	}
	sess, ok := srv.mgr.Get(child.ID)
	if !ok {
		t.Fatal("child not live")
	}
	if sess.Parent() != "parent-1" || sess.Cwd != cwd {
		t.Fatalf("parent %q cwd %q", sess.Parent(), sess.Cwd)
	}
	if m := sess.Meta(); m.CLI != "Work" {
		t.Fatalf("ran on %q, want Work", m.CLI)
	}
	denied := sess.DisallowedTools()
	for _, tool := range []string{"Bash", "Write", "Edit", "Monitor"} {
		if !slices.Contains(denied, tool) {
			t.Errorf("read mode offers %s", tool)
		}
	}
	if sess.ToolsOwner() != delegateToolsOwner {
		t.Errorf("tools owner %q", sess.ToolsOwner())
	}
}

// An edit-mode child works in a NEW worktree on its own branch, never in the
// caller's checkout, and still cannot run a shell.
func TestDelegateEditModeWorktree(t *testing.T) {
	srv, _ := delegateFixture(t)
	repo := t.TempDir()
	for _, args := range [][]string{
		{"init", "-q", "-b", "main"},
		{"-c", "user.email=t@t", "-c", "user.name=t", "commit", "-q", "--allow-empty", "-m", "init"},
	} {
		if out, err := exec.Command("git", append([]string{"-C", repo}, args...)...).CombinedOutput(); err != nil {
			t.Fatalf("git %v: %v %s", args, err, out)
		}
	}
	child, err := delegateHost{srv}.Start(t.Context(), delegate.Spec{
		Parent: "parent-1", Target: delegate.Target{Account: "Claude", Kind: "claude"},
		Cwd: repo, Mode: delegate.ModeEdit, Title: "Delegated",
	})
	if err != nil {
		t.Fatal(err)
	}
	if child.Branch == "" || child.Worktree == "" || child.Worktree == repo {
		t.Fatalf("child %+v did not get a worktree of its own", child)
	}
	if !strings.HasPrefix(child.Branch, "kunai/") {
		t.Errorf("branch %q", child.Branch)
	}
	sess, _ := srv.mgr.Get(child.ID)
	if sess.Cwd != child.Worktree {
		t.Errorf("child runs in %q, not its worktree %q", sess.Cwd, child.Worktree)
	}
	denied := sess.DisallowedTools()
	if !slices.Contains(denied, "Bash") || slices.Contains(denied, "Edit") {
		t.Errorf("edit mode withholds %v", denied)
	}
	// And a folder that is not a repository is refused rather than edited in place.
	if _, err := (delegateHost{srv}).Start(t.Context(), delegate.Spec{
		Parent: "p", Target: delegate.Target{Account: "Claude"}, Cwd: t.TempDir(), Mode: delegate.ModeEdit,
	}); err == nil || !strings.Contains(err.Error(), "not in a git repository") {
		t.Errorf("edit outside a repo: %v", err)
	}
}

// A shared session cannot delegate, and a delegate cannot delegate further:
// both through the real session state, not a stand-in.
func TestDelegateRefusesGuestsAndChildren(t *testing.T) {
	srv, bin := delegateFixture(t)
	shared, err := srv.mgr.Create(t.Context(), session.CreateOptions{Cwd: t.TempDir(), CLIName: "Claude", Bin: bin})
	if err != nil {
		t.Fatal(err)
	}
	shared.SetToolGuard(denyAll{})
	args := json.RawMessage(`{"account":"Work","task":"look"}`)
	if text, isErr := srv.delegates.Delegate(t.Context(), shared.ID, "t", args); !isErr || !strings.Contains(text, "shared") {
		t.Fatalf("guest: %v %q", isErr, text)
	}

	child, err := srv.mgr.Create(t.Context(), session.CreateOptions{Cwd: t.TempDir(), CLIName: "Claude", Bin: bin, Parent: "someone"})
	if err != nil {
		t.Fatal(err)
	}
	if text, isErr := srv.delegates.Delegate(t.Context(), child.ID, "t", args); !isErr || !strings.Contains(text, "one level deep") {
		t.Fatalf("child: %v %q", isErr, text)
	}
	for _, m := range srv.mgr.List() {
		if m.Parent == shared.ID || m.Parent == child.ID {
			t.Fatalf("a refused call started %s", m.ID)
		}
	}
}

// Every top-level session is offered the three tools on the one kunai server;
// a status call is matched on the exact full name.
func TestDelegateToolsRegistered(t *testing.T) {
	srv, _ := delegateFixture(t)
	if srv.delegates == nil {
		t.Fatal("no registry")
	}
	for _, n := range []string{delegate.ToolList, delegate.ToolDelegate, delegate.ToolStatus} {
		if !delegate.IsTool(session.FullToolName(n)) {
			t.Errorf("%s is not recognised by its full name", n)
		}
	}
}
