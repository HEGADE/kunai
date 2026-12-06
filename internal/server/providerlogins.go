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

// newestLogin is the most recently written file matching pattern, "" if none.
//
// The newest, not the first by name. A machine collects more than one login for
// a provider: a sign-in made through the sidecar kunai used to run and a later
// one made by kunai itself are different files, often for the SAME account. A
// provider that rotates refresh tokens revokes the older file's token the moment
// the newer one is issued or refreshed, and taking the first by name chose the
// dead one: on the owner's machine `codex-8c04...` (Dec 3, revoked) sorted
// ahead of `codex-b302...` (refreshed that afternoon, working), so every Codex
// quota read and session got a 401 "token_expired" while a working login sat
// beside it, and signing in again would only have rewritten the second file.
// A refresh writes its file back, so the newest is also the one last known
// good.
func newestLogin(pattern string) string {
	m, _ := filepath.Glob(pattern)
	best, bestAt := "", int64(0)
	for _, p := range m {
		fi, err := os.Stat(p)
		if err != nil || fi.IsDir() {
			continue
		}
		if at := fi.ModTime().UnixNano(); best == "" || at > bestAt {
			best, bestAt = p, at
		}
	}
	return best
}

// codexLoginFile finds the Codex login: the newest one signed in from the app first
// (kunai wrote it and may rewrite it, so owns is true), then the codex CLI's
// own ~/.codex/auth.json (which kunai reads but never writes).
func codexLoginFile(dataDir string) (path string, owns, ok bool) {
	if dataDir != "" {
		if p := newestLogin(filepath.Join(providerAuthDir(dataDir), "codex-*.json")); p != "" {
			return p, true, true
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
			if p := newestLogin(filepath.Join(providerAuthDir(dataDir), pat)); p != "" {
				return p, true
			}
		}
	}
	return grokHomeLogin()
}
