package checkpoint

import (
	"context"
	"fmt"
	"os"
	"path/filepath"
	"runtime"
	"strconv"
	"strings"
	"syscall"
	"testing"
	"time"
)

// A tree with a huge untracked file is refused BEFORE anything is hashed: no ref,
// and nothing new in the object store. The file is sparse, so the test does not
// write the gigabytes it claims.
func TestCaptureRefusesOversizedTree(t *testing.T) {
	dir := newRepo(t)
	big := filepath.Join(dir, "desktop", "target-xray", "huge.bin")
	if err := os.MkdirAll(filepath.Dir(big), 0o755); err != nil {
		t.Fatal(err)
	}
	f, err := os.Create(big)
	if err != nil {
		t.Fatal(err)
	}
	if err := f.Truncate(MaxCaptureBytes + 1); err != nil {
		t.Fatal(err)
	}
	f.Close()
	before := looseObjects(t, dir)

	ref := RefFor("s", 1)
	_, err = Capture(context.Background(), dir, ref, "turn")
	if !IsTooLarge(err) {
		t.Fatalf("want a size refusal, got %v", err)
	}
	if Exists(dir, ref) {
		t.Fatal("an oversized capture still wrote its ref")
	}
	if after := looseObjects(t, dir); after != before {
		t.Fatalf("an oversized capture hashed something: %d loose objects -> %d", before, after)
	}
	if !strings.Contains(err.Error(), "desktop/target-xray") {
		t.Fatalf("the refusal should name the directory to gitignore: %v", err)
	}
	top := Survey(dir, 3)
	if len(top) == 0 || top[0].Dir != "desktop/target-xray" || top[0].Bytes <= MaxCaptureBytes {
		t.Fatalf("survey should name the offender first, got %v", top)
	}

	// Once it is ignored, the same tree captures normally.
	write(t, dir, ".gitignore", "node_modules/\n*.log\ndesktop/target*/\n")
	if _, err := Capture(context.Background(), dir, ref, "turn"); err != nil {
		t.Fatalf("capture after gitignoring the offender: %v", err)
	}
}

// Many small files are refused on count even though their bytes are trivial.
func TestCaptureRefusesTooManyFiles(t *testing.T) {
	if testing.Short() {
		t.Skip("writes 20k files")
	}
	dir := newRepo(t)
	gen := filepath.Join(dir, "gen", "out")
	if err := os.MkdirAll(gen, 0o755); err != nil {
		t.Fatal(err)
	}
	for i := 0; i <= MaxCaptureFiles; i++ {
		if err := os.WriteFile(filepath.Join(gen, strconv.Itoa(i)), nil, 0o644); err != nil {
			t.Fatal(err)
		}
	}
	_, err := Capture(context.Background(), dir, RefFor("s", 1), "turn")
	var tl *TooLargeError
	if !IsTooLarge(err) {
		t.Fatalf("want a count refusal, got %v", err)
	}
	tl = err.(*TooLargeError)
	if tl.Files <= MaxCaptureFiles || tl.Bytes != 0 {
		t.Fatalf("refused on the wrong measure: %+v", tl)
	}
}

// A deadline KILLS git and every process it forked, rather than only stopping
// waiting for it. The fake git forks a child and records both pids, then hangs.
func TestTimeoutKillsGitAndItsChildren(t *testing.T) {
	if runtime.GOOS == "windows" {
		t.Skip("process groups are a unix test")
	}
	tmp := t.TempDir()
	pids := filepath.Join(tmp, "pids")
	fake := filepath.Join(tmp, "git")
	script := fmt.Sprintf("#!/bin/sh\nsleep 300 &\necho $$ $! > %s\nwait\n", pids)
	if err := os.WriteFile(fake, []byte(script), 0o755); err != nil {
		t.Fatal(err)
	}
	old := gitBin
	gitBin = fake
	t.Cleanup(func() { gitBin = old })

	ctx, cancel := context.WithTimeout(context.Background(), 500*time.Millisecond)
	defer cancel()
	start := time.Now()
	_, err := gitCtx(ctx, tmp, nil, "add", "-A")
	if err == nil {
		t.Fatal("a hung git reported success")
	}
	if took := time.Since(start); took > 5*time.Second {
		t.Fatalf("gitCtx returned after %s; the deadline did not end it", took)
	}
	b, rerr := os.ReadFile(pids)
	if rerr != nil {
		t.Fatalf("fake git never started: %v", rerr)
	}
	for _, f := range strings.Fields(string(b)) {
		pid, _ := strconv.Atoi(f)
		deadline := time.Now().Add(3 * time.Second)
		for alive(pid) {
			if time.Now().After(deadline) {
				t.Fatalf("pid %d survived the timeout", pid)
			}
			time.Sleep(20 * time.Millisecond)
		}
	}
}

// alive reports whether pid still exists and is not a zombie.
func alive(pid int) bool {
	if syscall.Kill(pid, 0) != nil {
		return false
	}
	b, err := os.ReadFile(fmt.Sprintf("/proc/%d/stat", pid))
	if err != nil {
		return runtime.GOOS != "linux"
	}
	// state is the field after the ")" that closes the command name
	s := string(b)
	if i := strings.LastIndexByte(s, ')'); i >= 0 && i+2 < len(s) {
		return s[i+2] != 'Z'
	}
	return true
}

func looseObjects(t *testing.T, dir string) int {
	t.Helper()
	n := 0
	filepath.Walk(filepath.Join(dir, ".git", "objects"), func(p string, fi os.FileInfo, err error) error {
		if err == nil && !fi.IsDir() && len(filepath.Base(filepath.Dir(p))) == 2 {
			n++
		}
		return nil
	})
	return n
}
