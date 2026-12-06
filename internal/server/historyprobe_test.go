package server

import (
	"os"
	"path/filepath"
	"testing"
	"time"
)

// A transcript is read once and then answered from memory until it changes,
// and a change of any kind (it grew, or was rewritten at the same length) is
// read again rather than served stale.
func TestScanHistoryRereadsOnlyWhatChanged(t *testing.T) {
	root := filepath.Join(t.TempDir(), "projects")
	writeTranscript(t, root, "-home-me-proj", "id-a", "/home/me/proj")
	path := filepath.Join(root, "-home-me-proj", "id-a.jsonl")
	roots := []accountRoot{{name: "Claude", root: root}}
	title := func() string {
		t.Helper()
		got := scanHistory(map[string]bool{}, 25, roots, nil)
		if len(got) != 1 {
			t.Fatalf("got %d entries, want 1", len(got))
		}
		return got[0].Title
	}
	if got := title(); got != "hello" {
		t.Fatalf("title %q, want hello", got)
	}
	// Remembered: the file is unchanged, so its cached probe is what answers.
	pm := transcriptProbes
	pm.mu.Lock()
	e := pm.m[path]
	e.probe.Title = "from memory"
	pm.m[path] = e
	pm.mu.Unlock()
	if got := title(); got != "from memory" {
		t.Fatalf("an unchanged transcript was read again: title %q", got)
	}
	// Grown: read again.
	line := `{"type":"user","cwd":"/home/me/proj","message":{"role":"user","content":"hello"}}` + "\n"
	more := line + `{"type":"summary","summary":"Renamed"}` + "\n"
	if err := os.WriteFile(path, []byte(more), 0o644); err != nil {
		t.Fatal(err)
	}
	if got := title(); got == "from memory" {
		t.Fatalf("a transcript that grew was served from memory")
	}
	// Same length, new time: read again too.
	pm.mu.Lock()
	e = pm.m[path]
	e.probe.Title = "from memory"
	pm.m[path] = e
	pm.mu.Unlock()
	later := time.Now().Add(time.Minute)
	if err := os.Chtimes(path, later, later); err != nil {
		t.Fatal(err)
	}
	if got := title(); got == "from memory" {
		t.Fatalf("a transcript with a new mtime was served from memory")
	}
}
