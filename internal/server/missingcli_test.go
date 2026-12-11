package server

import (
	"errors"
	"strings"
	"testing"
)

func TestMissingCLISaysHowToFixIt(t *testing.T) {
	orig := lookCLI
	t.Cleanup(func() { lookCLI = orig })

	lookCLI = func(string) (string, error) { return "/usr/bin/claude", nil }
	if why := missingCLI(""); why != "" {
		t.Fatalf("an installed CLI was refused: %q", why)
	}

	var asked string
	lookCLI = func(b string) (string, error) { asked = b; return "", errors.New("not found") }
	why := missingCLI("")
	if asked != "claude" {
		t.Fatalf("an empty bin looked up %q, want the default claude", asked)
	}
	if !strings.Contains(why, "Claude Code is not installed") || !strings.Contains(why, "claude.com/claude-code") {
		t.Fatalf("the default CLI's refusal does not say what to install: %q", why)
	}
	if why := missingCLI("/opt/work/claude"); !strings.Contains(why, "/opt/work/claude") {
		t.Fatalf("a named CLI's refusal does not name it: %q", why)
	}
}
