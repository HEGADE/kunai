package server

import (
	"os"
	"path/filepath"
	"testing"
	"time"
)

// stubGrokToken makes the grok CLI's own login report present or absent.
func stubGrokToken(t *testing.T, present bool) {
	t.Helper()
	orig := grokHomeLogin
	grokHomeLogin = func() (string, bool) {
		if present {
			return "/fake/.grok/auth.json", true
		}
		return "", false
	}
	t.Cleanup(func() { grokHomeLogin = orig })
}

// Which Grok login is used, in order: one signed in from the app (refreshable),
// one the old sidecar sign-in wrote, then the grok CLI's own.
func TestGrokLoginOrder(t *testing.T) {
	if !isGrokModel("grok-4.5") || isGrokModel("gpt-5.5") {
		t.Fatal("isGrokModel wrong")
	}
	stubGrokToken(t, true)
	dir := t.TempDir()
	m := newNativeGrokManager(dir)
	if p, _ := m.tokenPath(); p != "/fake/.grok/auth.json" {
		t.Errorf("with nothing in kunai, got %q, want the grok CLI's", p)
	}
	writeLogin(t, dir, "xai-old.json", `{"access_token":"tok","type":"xai"}`)
	if p, _ := m.tokenPath(); p != providerAuthDir(dir)+"/xai-old.json" {
		t.Errorf("got %q, want the old in-app login", p)
	}
	writeLogin(t, dir, "grok-me.json", `{}`)
	if p, _ := m.tokenPath(); p != providerAuthDir(dir)+"/grok-me.json" {
		t.Errorf("got %q, want the new in-app login", p)
	}
	stubGrokToken(t, false)
	if _, ok := newNativeGrokManager(t.TempDir()).tokenPath(); ok {
		t.Error("found a login where there is none")
	}
}

// Two logins for one provider: the newest wins, not the first by name. The
// older one's token is the one a rotation has revoked.
func TestNewestLoginWins(t *testing.T) {
	t.Setenv("HOME", t.TempDir())
	dir := t.TempDir()
	writeLogin(t, dir, "codex-8c04-old.json", `{}`)
	writeLogin(t, dir, "codex-b302-new.json", `{}`)
	old := filepath.Join(providerAuthDir(dir), "codex-8c04-old.json")
	past := time.Now().Add(-72 * time.Hour)
	if err := os.Chtimes(old, past, past); err != nil {
		t.Fatal(err)
	}
	if p, _, _ := codexLoginFile(dir); filepath.Base(p) != "codex-b302-new.json" {
		t.Fatalf("got %q, want the newer login", p)
	}
	// And the other way round: a refresh of the first-by-name file makes it
	// the newest, and then it is the one used.
	now := time.Now().Add(time.Hour)
	if err := os.Chtimes(old, now, now); err != nil {
		t.Fatal(err)
	}
	if p, _, _ := codexLoginFile(dir); filepath.Base(p) != "codex-8c04-old.json" {
		t.Fatalf("got %q after the older file was refreshed", p)
	}
}
