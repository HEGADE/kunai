package server

import (
	"os"
	"testing"
)

// The tests that fake a home directory expect the default account to live
// under it. A developer running them from inside a Claude Code session has
// CLAUDE_CONFIG_DIR set, which the default account now follows (claudeRoot),
// so without clearing it those tests would read the real transcripts instead.
func TestMain(m *testing.M) {
	os.Unsetenv("CLAUDE_CONFIG_DIR")
	os.Exit(m.Run())
}
