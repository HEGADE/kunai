package server

import "testing"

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
