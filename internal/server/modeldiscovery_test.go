package server

import (
	"os"
	"path/filepath"
	"testing"
	"time"
)

// A minor version is 1-2 digits (opus-4-8 -> 4.8); a longer second segment is a
// DATE (opus-4-20250514), not a minor, and must not beat a real newer version.
// This is the bug the real binary exposed: opus-4-<date> read as 4.20250514.
func TestScanClaudeModelVersions(t *testing.T) {
	// A stand-in "binary": a blob of the ids the real one bakes in, dates and all.
	blob := []byte("junk\x00claude-opus-4-20250514\x00claude-opus-4-8 " +
		"claude-opus-5 claude-fable-5 claude-fable-5-mythos-5 " +
		"claude-haiku-4-5-20251001-v1 claude-sonnet-4-6-20251114 claude-sonnet-5\x00more")
	dir := t.TempDir()
	path := filepath.Join(dir, "fakeclaude")
	if err := os.WriteFile(path, blob, 0o755); err != nil {
		t.Fatal(err)
	}
	got := scanClaudeModelVersions(path)
	want := map[string]string{"opus": "5", "fable": "5", "haiku": "4.5", "sonnet": "5"}
	for fam, v := range want {
		if got[fam] != v {
			t.Errorf("%s = %q, want %q (full: %v)", fam, got[fam], v, got)
		}
	}
}

// A model id split across a read boundary must still be found (the streaming
// overlap): put one right at a 4MB+ chunk edge.
func TestScanClaudeModelVersions_AcrossChunkBoundary(t *testing.T) {
	dir := t.TempDir()
	path := filepath.Join(dir, "big")
	f, _ := os.Create(path)
	pad := make([]byte, (4<<20)-8) // leave "claude-o" before the boundary
	f.Write(pad)
	f.WriteString("claude-opus-5 padding") // straddles the 4MB read edge
	f.Close()
	if got := scanClaudeModelVersions(path); got["opus"] != "5" {
		t.Fatalf("opus across boundary = %q, want 5", got["opus"])
	}
}

// The scan reads a ~260MB binary and took 3.4s of the first stats request after
// a boot. A request must never wait on it: it answers with what is known (nil
// on a first boot) while one scan runs in the background, and a restart answers
// from the persisted copy at once.
func TestModelVersionsNeverBlockAndSurviveARestart(t *testing.T) {
	dir := t.TempDir()
	release := make(chan struct{})
	scans := 0
	slow := func(string) map[string]string {
		scans++
		<-release
		return map[string]string{"opus": "5.5"}
	}
	c := &modelVersionCache{scan: slow}

	start := time.Now()
	if got := c.get("bin|1|1", "bin", dir); got != nil {
		t.Fatalf("first call answered %v before any scan finished", got)
	}
	if got := c.get("bin|1|1", "bin", dir); got != nil {
		t.Fatalf("second call answered %v", got)
	}
	if d := time.Since(start); d > 200*time.Millisecond {
		t.Fatalf("a request waited %v on the scan", d)
	}
	close(release)
	deadline := time.Now().Add(2 * time.Second)
	for {
		c.mu.Lock()
		done := c.vers != nil
		c.mu.Unlock()
		if done {
			break
		}
		if time.Now().After(deadline) {
			t.Fatal("scan never landed")
		}
		time.Sleep(5 * time.Millisecond)
	}
	if scans != 1 {
		t.Fatalf("scanned %d times, want 1 (a second request must not start another)", scans)
	}
	if got := c.get("bin|1|1", "bin", dir); got["opus"] != "5.5" {
		t.Fatalf("after the scan got %v", got)
	}

	// A restart: a fresh cache answers from disk without scanning.
	never := func(string) map[string]string { t.Error("scanned a binary the disk already described"); return nil }
	again := &modelVersionCache{scan: never}
	if got := again.get("bin|1|1", "bin", dir); got["opus"] != "5.5" {
		t.Fatalf("after a restart got %v, want the persisted copy", got)
	}

	// An updated CLI: the old list answers while the new one is read.
	block := make(chan struct{})
	newer := &modelVersionCache{scan: func(string) map[string]string { <-block; return map[string]string{"opus": "6"} }}
	if got := newer.get("bin|2|2", "bin", dir); got["opus"] != "5.5" {
		t.Fatalf("an updated CLI answered %v, want the previous list while it scans", got)
	}
	close(block)
	for end := time.Now().Add(2 * time.Second); time.Now().Before(end); time.Sleep(5 * time.Millisecond) {
		newer.mu.Lock()
		landed := newer.vers["opus"] == "6"
		newer.mu.Unlock()
		if landed {
			return
		}
	}
	t.Fatal("the updated CLI's scan never replaced the old list")
}
