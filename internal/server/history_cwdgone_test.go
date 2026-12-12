package server

import (
	"path/filepath"
	"testing"
)

func TestMarkGoneCwds(t *testing.T) {
	here := t.TempDir()
	out := []HistoryEntry{{Cwd: here}, {Cwd: filepath.Join(here, "nope")}, {Cwd: here}}
	markGoneCwds(out)
	if out[0].CwdGone || !out[1].CwdGone || out[2].CwdGone {
		t.Fatalf("got %+v", out)
	}
}
