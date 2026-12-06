package server

import (
	"encoding/json"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

// writeLogin puts a login file where an in-app sign-in would.
func writeLogin(t *testing.T, dataDir, name, body string) {
	t.Helper()
	dir := providerAuthDir(dataDir)
	if err := os.MkdirAll(dir, 0o700); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(dir, name), []byte(body), 0o600); err != nil {
		t.Fatal(err)
	}
}

// Every provider without an endpoint of its own runs on a proxy in this
// process, whether or not it is signed in yet. There is no other place for it
// to go any more: the downloaded sidecar is gone.
func TestProviderRouting(t *testing.T) {
	t.Setenv("HOME", t.TempDir()) // no real ~/.codex or ~/.grok leaks in
	dir := t.TempDir()
	s := &Server{nativeCodex: newNativeCodexManager(dir), nativeGrok: newNativeGrokManager(dir)}
	s.cfg.DataDir = dir
	s.providers = &providerStore{}

	codexP := Provider{Name: "Codex", Models: map[string]string{"opus": "gpt-5.5"}}
	grokP := Provider{Name: "Grok", Models: map[string]string{"opus": "grok-4.5"}}
	// A loopback base_url is what the old sidecar saved: dead, so ignored.
	stale := Provider{Name: "Old", BaseURL: "http://127.0.0.1:8317", Token: "sk-old", Models: map[string]string{"opus": "gpt-5.5"}}
	ext := Provider{Name: "Ext", BaseURL: "https://api.example.com", Token: "k", Models: map[string]string{"opus": "m"}}
	kimi := Provider{Name: "Kimi", Models: map[string]string{"opus": "kimi-k3"}}

	want := map[string]string{
		"Codex": s.localCodex().BaseURL(),
		"Grok":  s.localGrok().BaseURL(),
		"Old":   s.localCodex().BaseURL(),
		"Ext":   "https://api.example.com",
	}
	for _, p := range []Provider{codexP, grokP, stale, ext} {
		prof := s.providerProfile(p)
		if got := prof.Env["ANTHROPIC_BASE_URL"]; got != want[p.Name] || got == "" {
			t.Errorf("%s -> %q, want %q", p.Name, got, want[p.Name])
		}
		if !isProxyProfile(prof) {
			t.Errorf("%s compiled to a Claude profile", p.Name)
		}
	}
	if s.localCodex().BaseURL() == s.localGrok().BaseURL() {
		t.Error("Codex and Grok share a port")
	}
	if tok := s.providerProfile(stale).Env["ANTHROPIC_AUTH_TOKEN"]; tok == "sk-old" {
		t.Error("the old sidecar's key went to kunai's own proxy")
	}
	// A model kunai has no translator for still compiles to a proxy profile,
	// one that says why at the first prompt.
	prof := s.providerProfile(kimi)
	if !isProxyProfile(prof) {
		t.Fatal("an unservable provider compiled to a Claude profile")
	}
	msg := askMessages(t, prof.Env["ANTHROPIC_BASE_URL"])
	if !strings.Contains(msg, "own endpoint") {
		t.Errorf("the unservable provider answered %q", msg)
	}
}

// A proxy with no login answers a prompt at once, with how to sign in, as a
// 400 `claude` does not retry. Sign in afterwards and the same proxy, with no
// restart, finds the login.
func TestProxyWithoutLoginSaysHowToSignIn(t *testing.T) {
	t.Setenv("HOME", t.TempDir())
	dir := t.TempDir()
	s := &Server{nativeCodex: newNativeCodexManager(dir)}
	s.cfg.DataDir = dir
	px := s.localCodex()
	if px.signedIn() {
		t.Fatal("test setup: signed in already")
	}
	if msg := askMessages(t, px.BaseURL()); !strings.Contains(msg, "Sign in to Codex") {
		t.Fatalf("no-login answer %q", msg)
	}
	resp, err := http.Get(px.BaseURL() + "/v1/models")
	if err != nil {
		t.Fatal(err)
	}
	b, _ := io.ReadAll(resp.Body)
	resp.Body.Close()
	if resp.StatusCode != 200 || !strings.Contains(string(b), `"data":[]`) {
		t.Errorf("models without a login: %d %s", resp.StatusCode, b)
	}
	writeLogin(t, dir, "codex-me.json", `{"access_token":"t"}`)
	if !px.signedIn() {
		t.Fatal("a login written after start was not found")
	}
	if h, ok := px.current(); !ok || h == nil {
		t.Error("the proxy did not pick up the new login")
	}
}

// askMessages posts a prompt and returns the error message it is refused with.
func askMessages(t *testing.T, base string) string {
	t.Helper()
	resp, err := http.Post(base+"/v1/messages", "application/json", strings.NewReader(`{"model":"x","max_tokens":1,"messages":[{"role":"user","content":"hi"}]}`))
	if err != nil {
		t.Fatal(err)
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusBadRequest {
		t.Errorf("status %d, want 400 (a status claude does not retry)", resp.StatusCode)
	}
	var e struct {
		Error struct {
			Type    string `json:"type"`
			Message string `json:"message"`
		} `json:"error"`
	}
	_ = json.NewDecoder(resp.Body).Decode(&e)
	if e.Error.Type != "invalid_request_error" {
		t.Errorf("error type %q", e.Error.Type)
	}
	return e.Error.Message
}
