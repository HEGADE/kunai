package server

// Where a provider's login lives on this machine. One answer, read by the
// proxy that serves sessions and by the quota reader alike, so the two can
// never disagree about which login a provider is on.
//
// The in-app logins live in <dataDir>/cliproxy/auth. The name is historical
// (the folder was the sidecar's), and it is kept because existing logins are
// in it: renaming it would sign everybody out of Codex and Grok on update.

import (
	"os"
	"path/filepath"
)

// providerAuthDir is where kunai's own sign-ins write a provider login.
func providerAuthDir(dataDir string) string {
	return filepath.Join(dataDir, "cliproxy", "auth")
}

// codexLoginFile finds the Codex login: the one signed in from the app first
// (kunai wrote it and may rewrite it, so owns is true), then the codex CLI's
// own ~/.codex/auth.json (which kunai reads but never writes).
func codexLoginFile(dataDir string) (path string, owns, ok bool) {
	if dataDir != "" {
		if m, _ := filepath.Glob(filepath.Join(providerAuthDir(dataDir), "codex-*.json")); len(m) > 0 {
			return m[0], true, true
		}
	}
	if home, err := os.UserHomeDir(); err == nil {
		p := filepath.Join(home, ".codex", "auth.json")
		if _, err := os.Stat(p); err == nil {
			return p, false, true
		}
	}
	return "", false, false
}

// grokHomeLogin is the grok CLI's own login, a var so a test can stub it.
var grokHomeLogin = func() (string, bool) {
	home, err := os.UserHomeDir()
	if err != nil {
		return "", false
	}
	p := filepath.Join(home, ".grok", "auth.json")
	if _, err := os.Stat(p); err != nil {
		return "", false
	}
	return p, true
}

// grokLoginFile finds the Grok login. In order: one signed in from the app
// (grok-*.json, which carries its issuer and so can be refreshed), one the old
// sidecar sign-in wrote (xai-*.json, usable until its token lapses), then the
// grok CLI's own ~/.grok/auth.json.
func grokLoginFile(dataDir string) (string, bool) {
	if dataDir != "" {
		for _, pat := range []string{"grok-*.json", "xai-*.json"} {
			if m, _ := filepath.Glob(filepath.Join(providerAuthDir(dataDir), pat)); len(m) > 0 {
				return m[0], true
			}
		}
	}
	return grokHomeLogin()
}
