package server

import (
	"os"
	"path/filepath"
	"testing"
)

// The default account follows the CLI: when kunai itself runs with
// CLAUDE_CONFIG_DIR set, that is where the default account's transcripts are,
// and a named account's own dir still wins.
func TestClaudeRootFollowsInheritedConfigDir(t *testing.T) {
	t.Setenv("CLAUDE_CONFIG_DIR", "/tmp/inherited")
	if got := claudeRoot(""); got != filepath.Join("/tmp/inherited", "projects") {
		t.Fatalf("default account read %q, want the inherited config dir", got)
	}
	if got := claudeRoot("/tmp/named"); got != filepath.Join("/tmp/named", "projects") {
		t.Fatalf("named account read %q", got)
	}
	t.Setenv("CLAUDE_CONFIG_DIR", "")
	home, _ := os.UserHomeDir()
	if got := claudeRoot(""); got != filepath.Join(home, ".claude", "projects") {
		t.Fatalf("with nothing set read %q, want ~/.claude", got)
	}
}
