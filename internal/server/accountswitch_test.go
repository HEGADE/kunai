package server

import (
	"bytes"
	"errors"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/hegade/kunai/internal/session"
)

// fakeCLI writes a stand-in for claude that stays up until it is killed, so a
// session made from it is live for the whole test. The script's own path is in
// its command line, which is how processesFor finds what is left running.
func fakeCLI(t *testing.T) string {
	t.Helper()
	bin := filepath.Join(t.TempDir(), "fake-claude")
	if err := os.WriteFile(bin, []byte("#!/bin/sh\nwhile :; do sleep 1; done\n"), 0o755); err != nil {
		t.Fatal(err)
	}
	return bin
}

// processesFor counts live fake CLIs for session id. Linux only: it reads /proc.
func processesFor(t *testing.T, bin, id string) int {
	t.Helper()
	dirs, err := os.ReadDir("/proc")
	if err != nil {
		t.Skip("no /proc on this platform")
	}
	n := 0
	for _, d := range dirs {
		b, err := os.ReadFile(filepath.Join("/proc", d.Name(), "cmdline"))
		if err != nil {
			continue
		}
		if bytes.Contains(b, []byte(bin)) && bytes.Contains(b, []byte(id)) {
			n++
		}
	}
	return n
}

// moveFixture is a server with three accounts and one live session on the first,
// whose transcript is long enough that copying it takes real time.
type moveFixture struct {
	srv  *Server
	bin  string
	id   string
	dirs map[string]string
	size int64
}

func newMoveFixture(t *testing.T) moveFixture {
	t.Helper()
	bin := fakeCLI(t)
	dirs := map[string]string{"A": t.TempDir(), "B": t.TempDir(), "C": t.TempDir()}
	srv := &Server{mgr: session.NewManager()}
	for _, n := range []string{"A", "B", "C"} {
		srv.clis = append(srv.clis, CLIProfile{Name: n, Bin: bin, Dir: dirs[n]})
	}
	cwd := t.TempDir()
	sess, err := srv.mgr.Create(t.Context(), session.CreateOptions{Cwd: cwd, CLIName: "A", Bin: bin, Env: srv.clis[0].effectiveEnv()})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(srv.mgr.CloseAll)
	// ~16MB of conversation: big enough that two copies of it overlap.
	line := `{"type":"user","message":{"role":"user","content":"` + strings.Repeat("x", 4000) + `"}}` + "\n"
	body := strings.Repeat(line, 4000)
	path := writeTranscriptAt(t, dirs["A"], "-proj", sess.ID, body)
	fi, _ := os.Stat(path)
	return moveFixture{srv: srv, bin: bin, id: sess.ID, dirs: dirs, size: fi.Size()}
}

func (f moveFixture) on(t *testing.T) string {
	t.Helper()
	s, ok := f.srv.mgr.Get(f.id)
	if !ok {
		t.Fatal("the session is gone")
	}
	return s.Meta().CLI
}

// The bug the owner saw as "I change the account and sometimes it won't
// change": two moves of one session ran side by side, staged the same
// transcript through the same temp file and deleted each other's copy, so one
// or both failed ("stat ...jsonl.tmp: no such file or directory", straight from
// the service log) and the session stayed where it was. Every move must land,
// in turn, and leave exactly one CLI running for the session.
func TestConcurrentMovesOfOneSessionAllLand(t *testing.T) {
	f := newMoveFixture(t)
	targets := []string{"B", "C", "B", "C", "B", "C"}
	errs := make([]error, len(targets))
	var wg sync.WaitGroup
	for i, name := range targets {
		wg.Add(1)
		go func() {
			defer wg.Done()
			_, errs[i] = f.srv.moveSession(t.Context(), f.id, f.srv.resolveCLI(name), "", nil)
		}()
	}
	wg.Wait()
	for i, err := range errs {
		if err != nil {
			t.Errorf("move %d to %s failed: %v", i, targets[i], err)
		}
	}
	if on := f.on(t); on != "B" && on != "C" {
		t.Fatalf("session ended on %q, want one of the targets", on)
	}
	for _, n := range []string{"B", "C"} {
		fi, err := os.Stat(filepath.Join(f.dirs[n], "projects", "-proj", f.id+".jsonl"))
		if err != nil || fi.Size() != f.size {
			t.Errorf("%s holds a damaged transcript: %v (size %d of %d)", n, err, sizeOf(fi), f.size)
		}
	}
	// Killed processes take a moment to leave /proc.
	deadline := time.Now().Add(5 * time.Second)
	for processesFor(t, f.bin, f.id) != 1 && time.Now().Before(deadline) {
		time.Sleep(50 * time.Millisecond)
	}
	if n := processesFor(t, f.bin, f.id); n != 1 {
		t.Fatalf("%d CLI processes are running for one session, want 1 (a respawn orphaned one)", n)
	}
	if n := len(f.srv.mgr.List()); n != 1 {
		t.Fatalf("%d sessions listed, want 1", n)
	}
}

func sizeOf(fi os.FileInfo) int64 {
	if fi == nil {
		return -1
	}
	return fi.Size()
}

// A failover decided while the session sat on A must not move it once a person
// has moved it to B: the check is asked inside the move's lock, against the
// session as it stands then. Checked before the lock, a pick landing while the
// failover copied the transcript was overridden the moment the copy finished.
func TestAMoveWithdrawnForAPickThatLandedFirst(t *testing.T) {
	f := newMoveFixture(t)
	if _, err := f.srv.moveSession(t.Context(), f.id, f.srv.resolveCLI("B"), "", nil); err != nil {
		t.Fatal(err)
	}
	_, err := f.srv.moveSession(t.Context(), f.id, f.srv.resolveCLI("C"), "", func(cur *session.Session) error {
		if movedByHand("A", cur.Meta().CLI) {
			return errStoodDown
		}
		return nil
	})
	if !errors.Is(err, errStoodDown) {
		t.Fatalf("got %v, want the failover to stand down", err)
	}
	if on := f.on(t); on != "B" {
		t.Fatalf("session is on %q, want B, where the person put it", on)
	}
}

// A move reads the account the session is on NOW, so the transcript it carries
// is the current one: a move that captured the session before another move took
// it elsewhere used to copy from the account it had already left, dropping every
// turn taken since.
func TestAMoveCopiesFromWhereTheSessionIsNow(t *testing.T) {
	f := newMoveFixture(t)
	if _, err := f.srv.moveSession(t.Context(), f.id, f.srv.resolveCLI("B"), "", nil); err != nil {
		t.Fatal(err)
	}
	// A turn taken on B: only B's copy has it.
	bPath := filepath.Join(f.dirs["B"], "projects", "-proj", f.id+".jsonl")
	fh, err := os.OpenFile(bPath, os.O_APPEND|os.O_WRONLY, 0)
	if err != nil {
		t.Fatal(err)
	}
	const turn = `{"type":"user","message":{"role":"user","content":"asked on B"}}` + "\n"
	fh.WriteString(turn)
	fh.Close()

	if _, err := f.srv.moveSession(t.Context(), f.id, f.srv.resolveCLI("C"), "", nil); err != nil {
		t.Fatal(err)
	}
	got, _ := os.ReadFile(filepath.Join(f.dirs["C"], "projects", "-proj", f.id+".jsonl"))
	if !bytes.HasSuffix(got, []byte(turn)) {
		t.Fatal("C's transcript is missing the turn taken on B: the move copied from an account the session had left")
	}
}

// Two copies to one destination at once both succeed, and leave no temp file.
func TestConcurrentCopiesToOneDestination(t *testing.T) {
	dir := t.TempDir()
	src := filepath.Join(dir, "src.jsonl")
	if err := os.WriteFile(src, bytes.Repeat([]byte("0123456789abcdef"), 1<<20), 0o600); err != nil {
		t.Fatal(err)
	}
	dst := filepath.Join(dir, "out", "dst.jsonl")
	var wg sync.WaitGroup
	errs := make([]error, 6)
	for i := range errs {
		wg.Add(1)
		go func() { defer wg.Done(); errs[i] = copyFile(src, dst) }()
	}
	wg.Wait()
	for i, err := range errs {
		if err != nil {
			t.Errorf("copy %d: %v", i, err)
		}
	}
	if fi, err := os.Stat(dst); err != nil || fi.Size() != 16<<20 {
		t.Fatalf("destination: %v, size %d", err, sizeOf(fi))
	}
	left, _ := filepath.Glob(filepath.Join(dir, "out", "*.tmp"))
	if len(left) > 0 {
		t.Fatalf("temp files left behind: %v", left)
	}
}
