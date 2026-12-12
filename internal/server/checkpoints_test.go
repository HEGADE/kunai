package server

import (
	"context"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"sync/atomic"
	"testing"
	"time"

	"github.com/hegade/kunai/internal/checkpoint"
)

func gitRepo(t *testing.T) string {
	t.Helper()
	dir := t.TempDir()
	for _, args := range [][]string{{"init", "-q"}, {"add", "-A"}} {
		_ = args
	}
	run := func(args ...string) {
		t.Helper()
		cmd := exec.Command("git", args...)
		cmd.Dir = dir
		cmd.Env = append(os.Environ(), "GIT_AUTHOR_NAME=t", "GIT_AUTHOR_EMAIL=t@t", "GIT_COMMITTER_NAME=t", "GIT_COMMITTER_EMAIL=t@t")
		if out, err := cmd.CombinedOutput(); err != nil {
			t.Fatalf("git %v: %v: %s", args, err, out)
		}
	}
	run("init", "-q")
	os.WriteFile(filepath.Join(dir, "code.txt"), []byte("v0\n"), 0o644)
	run("add", "-A")
	run("commit", "-qm", "init")
	return dir
}

// The full backend path: capture a pre-turn checkpoint, "run a turn" that edits the
// file, then revert by the turn's seq -> the edit is undone. Exactly what the
// session hook + revert endpoint chain together.
func TestCheckpointManager_CaptureAndRevert(t *testing.T) {
	repo := gitRepo(t)
	m := newCheckpointManager()

	// Turn seq 7 starts: snapshot the pre-turn tree (code.txt == "v0").
	m.capture("sessA", repo, 7)

	ref, ok := m.refForSeq("sessA", repo, 7)
	if !ok {
		t.Fatal("no checkpoint recorded for the turn")
	}
	if len(m.list("sessA", repo)) != 1 {
		t.Fatalf("expected 1 checkpoint, got %d", len(m.list("sessA", repo)))
	}

	// The "agent" edits the file and adds a new one during the turn.
	os.WriteFile(filepath.Join(repo, "code.txt"), []byte("AGENT EDIT\n"), 0o644)
	os.WriteFile(filepath.Join(repo, "extra.txt"), []byte("agent added\n"), 0o644)

	// Revert the turn (what handleRevert does with the ref).
	safety, err := checkpoint.Restore(repo, ref, checkpoint.SafetyRefFor("sessA", 999))
	if err != nil {
		t.Fatalf("revert: %v", err)
	}

	if b, _ := os.ReadFile(filepath.Join(repo, "code.txt")); string(b) != "v0\n" {
		t.Errorf("code.txt = %q, want the pre-turn v0", b)
	}
	if _, err := os.Stat(filepath.Join(repo, "extra.txt")); err == nil {
		t.Error("extra.txt should be removed by the revert")
	}
	if safety == "" {
		t.Error("revert should return a safety ref for undo")
	}
}

func TestCheckpointManager_NonGitAndRecords(t *testing.T) {
	m := newCheckpointManager()
	// A non-git cwd records nothing (silently skipped).
	m.capture("s", t.TempDir(), 1)
	if len(m.list("s", "")) != 0 {
		t.Error("non-git session should have no checkpoints")
	}
	// record replaces a re-prompted turn's ref rather than duplicating it.
	m.record("s", 3, checkpoint.Ref("refs/kunai/checkpoints/s/3"))
	m.record("s", 3, checkpoint.Ref("refs/kunai/checkpoints/s/3b"))
	if l := m.list("s", ""); len(l) != 1 || l[0].Ref != "refs/kunai/checkpoints/s/3b" {
		t.Errorf("re-prompt should replace the checkpoint, got %+v", l)
	}
	m.forget("s")
	if len(m.list("s", "")) != 0 {
		t.Error("forget should clear the session's checkpoints")
	}
}

// The restart guarantee: the in-memory map dies with the process, but the git
// shadow refs persist. A FRESH manager (cold map, like a just-restarted kunai)
// must rebuild a session's checkpoints from git via cwd, so the revert buttons
// don't vanish after an auto-update or crash.
func TestCheckpointManager_RebuildsFromGitAfterRestart(t *testing.T) {
	repo := gitRepo(t)

	// Process 1 captures two turns.
	m1 := newCheckpointManager()
	m1.capture("sessR", repo, 4)
	m1.capture("sessR", repo, 9)
	if len(m1.list("sessR", repo)) != 2 {
		t.Fatalf("pre-restart: expected 2 checkpoints, got %d", len(m1.list("sessR", repo)))
	}

	// Process 2: a brand-new manager with an empty map (the restart).
	m2 := newCheckpointManager()
	got := m2.list("sessR", repo)
	if len(got) != 2 {
		t.Fatalf("post-restart list should rebuild 2 from git, got %d: %+v", len(got), got)
	}
	// And a revert by seq must resolve its ref from git too.
	ref, ok := m2.refForSeq("sessR", repo, 9)
	if !ok || ref != checkpoint.RefFor("sessR", 9) {
		t.Fatalf("post-restart refForSeq(9) = %q,%v; want the git ref", ref, ok)
	}

	// With no cwd (a closed session we can't locate), it honestly returns nothing
	// rather than guessing.
	if len(newCheckpointManager().list("sessR", "")) != 0 {
		t.Error("no cwd should list nothing, not panic or guess")
	}
}

// A capture still running when the next turn starts is not stacked on: the new
// turn is skipped, and undo for it says why rather than a bare "no checkpoint".
func TestCheckpointManager_NoStacking(t *testing.T) {
	repo := gitRepo(t)
	m := newCheckpointManager()
	started, release := make(chan struct{}), make(chan struct{})
	var calls atomic.Int32
	m.snap = func(ctx context.Context, dir string, ref checkpoint.Ref, msg string) (checkpoint.Ref, error) {
		if calls.Add(1) == 1 {
			close(started)
			<-release
		}
		return ref, nil
	}
	done := make(chan struct{})
	go func() { m.capture("s", repo, 1); close(done) }()
	<-started

	m.capture("s", repo, 2) // must return at once, not wait on turn 1
	if n := calls.Load(); n != 1 {
		t.Fatalf("a second capture ran alongside the first (%d calls)", n)
	}
	if _, ok := m.refForSeq("s", "", 2); ok {
		t.Fatal("a skipped turn has a checkpoint")
	}
	if msg := m.missing("s", 2); !strings.Contains(msg, "still running") {
		t.Fatalf("undo should say why turn 2 has none: %q", msg)
	}

	close(release)
	<-done
	if _, ok := m.refForSeq("s", "", 1); !ok {
		t.Fatal("the first capture was not recorded")
	}
	m.capture("s", repo, 3) // the guard is released once the first finishes
	if _, ok := m.refForSeq("s", "", 3); !ok {
		t.Fatal("a capture after the first finished was skipped")
	}
}

// An oversized tree skips the turn with a reason undo can show, and explains
// itself once per session rather than on every turn.
func TestCheckpointManager_OversizeSkipsAndWarnsOnce(t *testing.T) {
	repo := gitRepo(t)
	m := newCheckpointManager()
	m.snap = func(ctx context.Context, dir string, ref checkpoint.Ref, msg string) (checkpoint.Ref, error) {
		return "", &checkpoint.TooLargeError{Bytes: 1 << 40, Files: 1}
	}
	var surveys atomic.Int32
	m.survey = func(dir string, n int) []checkpoint.DirSize {
		surveys.Add(1)
		return []checkpoint.DirSize{{Dir: "desktop/target-xray", Bytes: 5 << 30}}
	}
	for seq := uint64(1); seq <= 3; seq++ {
		m.capture("s", repo, seq)
		if msg := m.missing("s", seq); !strings.Contains(msg, "gitignore") {
			t.Fatalf("turn %d: undo should say what to do: %q", seq, msg)
		}
	}
	time.Sleep(50 * time.Millisecond)
	if n := surveys.Load(); n != 1 {
		t.Fatalf("explained the oversize %d times, want once per session", n)
	}
}
