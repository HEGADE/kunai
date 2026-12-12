package server

import (
	"fmt"
	"os/exec"
)

// missingCLI says, as a sentence for the person, why a session cannot start
// because the Claude Code it would run is not on this machine; "" when it is.
//
// The lookup is the one exec makes at spawn (the server's own PATH), so the
// answer cannot disagree with what the spawn would have found.
func missingCLI(bin string) string {
	if bin == "" {
		bin = "claude"
	}
	if _, err := lookCLI(bin); err == nil {
		return ""
	}
	if bin == "claude" {
		return "Claude Code is not installed on this machine, so there is nothing for kunai to run. Install it from claude.com/claude-code, then try again."
	}
	return fmt.Sprintf("kunai cannot find %s, the Claude Code this account runs. Install it there, or change the account in Settings > Accounts.", bin)
}

// lookCLI is exec.LookPath, swappable so a test does not depend on what the
// machine running it has installed.
var lookCLI = exec.LookPath
