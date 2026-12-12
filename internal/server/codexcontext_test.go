package server

import (
	"context"
	"encoding/json"
	"fmt"
	"io"
	"maps"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"sync/atomic"
	"testing"
	"time"

	"github.com/hegade/kunai/internal/cliproxy/codex"
)

type catalogTestTransport func(*http.Request) (*http.Response, error)

func (f catalogTestTransport) RoundTrip(r *http.Request) (*http.Response, error) { return f(r) }

func contextTestServer(t *testing.T) (*Server, *atomic.Int32) {
	t.Helper()
	t.Setenv("KUNAI_CODEX_WINDOW", "")
	path := filepath.Join(t.TempDir(), "dummy-token.json")
	b, _ := json.Marshal(map[string]string{"access_token": "test-token", "refresh_token": "test-refresh", "account_id": "test-account", "expired": time.Now().Add(time.Hour).UTC().Format(time.RFC3339), "type": "codex"})
	if err := os.WriteFile(path, b, 0600); err != nil {
		t.Fatal(err)
	}
	var calls atomic.Int32
	old := http.DefaultTransport
	http.DefaultTransport = catalogTestTransport(func(r *http.Request) (*http.Response, error) {
		calls.Add(1)
		if r.URL.Host != "chatgpt.com" || r.URL.Path != "/backend-api/codex/models" {
			return nil, fmt.Errorf("unexpected test request: %s", r.URL.Path)
		}
		body := `{"models":[{"slug":"gpt-large","context_window":272000,"max_context_window":1000000},{"slug":"gpt-small","context_window":200000},{"slug":"gpt-5.5","max_context_window":1000000}]}`
		return &http.Response{StatusCode: 200, Header: http.Header{}, Body: io.NopCloser(strings.NewReader(body))}, nil
	})
	proxy := codex.NewProxy(path, false)
	proxy.RefreshModels(context.Background())
	http.DefaultTransport = old
	if calls.Load() != 1 || proxy.ContextLimits("gpt-large").Window != 1000000 {
		t.Fatal("test catalog did not load")
	}
	m := &nativeCodexManager{localProxy: localProxy{
		find:    func() (string, bool, bool) { return path, false, true },
		port:    12345,
		started: true,
		path:    path,
		handler: proxy.Handler(),
		impl:    proxy,
	}}
	return &Server{nativeCodex: m}, &calls
}

func TestNativeContextProfileAndStatsAgree(t *testing.T) {
	s, calls := contextTestServer(t)
	p := Provider{Name: "Codex", Models: map[string]string{"opus": "gpt-large", "sonnet": "gpt-large", "haiku": "gpt-large"}}
	prof := p.profile(t.TempDir())
	prof.Env["ANTHROPIC_BASE_URL"] = s.nativeCodex.BaseURL()
	original := maps.Clone(prof.Env)
	ready := s.prepareCodexProfile(context.Background(), prof)
	if ready.Env["CLAUDE_CODE_MAX_CONTEXT_TOKENS"] != "1000000" || ready.Env["CLAUDE_CODE_AUTO_COMPACT_WINDOW"] != "950000" {
		t.Fatal(ready.Env)
	}
	if !maps.Equal(prof.Env, original) {
		t.Fatal("preparation mutated a shared profile")
	}
	if ready.Dir != prof.Dir || ready.Name != prof.Name {
		t.Fatal("preparation changed account")
	}
	capacity, ok := s.providerContext(p)
	if !ok || capacity.Model != "gpt-large" || capacity.Window != 1000000 {
		t.Fatal(capacity)
	}
	p.Models["haiku"] = "gpt-small"
	if limits := codexProfileLimits(s.nativeCodex.cachedProxy(), p.profile("").Env); limits.Window != 200000 || limits.InputBudget != 190000 {
		t.Fatal(limits)
	}
	capacity, _ = s.providerContext(p)
	if capacity.Window != 200000 {
		t.Fatal("stats ignored smaller background slot")
	}
	if calls.Load() != 1 {
		t.Fatal("cached profile/stats work fetched the catalog")
	}
	p.BaseURL = "https://external.example"
	if _, ok := s.providerContext(p); ok {
		t.Fatal("external provider borrowed native capabilities")
	}
	external := p.profile("")
	if got := s.prepareCodexProfile(context.Background(), external); !maps.Equal(got.Env, external.Env) {
		t.Fatal("external profile changed")
	}
}

func TestNativeContextExplicitBudget(t *testing.T) {
	s, _ := contextTestServer(t)
	t.Setenv("KUNAI_CODEX_WINDOW", "700000")
	p := Provider{Name: "Codex", Models: map[string]string{"opus": "gpt-large", "sonnet": "gpt-large", "haiku": "gpt-large"}}
	prof := p.profile("")
	prof.Env["ANTHROPIC_BASE_URL"] = s.nativeCodex.BaseURL()
	got := s.prepareCodexProfile(context.Background(), prof)
	capacity, _ := s.providerContext(p)
	if got.Env["CLAUDE_CODE_MAX_CONTEXT_TOKENS"] != "700000" || got.Env["CLAUDE_CODE_AUTO_COMPACT_WINDOW"] != "700000" || capacity.Window != 700000 {
		t.Fatal("override not applied consistently")
	}
}

func TestLoopContextRefreshKeepsAccountAndSlots(t *testing.T) {
	s, _ := contextTestServer(t)
	s.providers = newProviderStore(filepath.Join(t.TempDir(), "providers.json"))
	s.providers.save(Provider{Name: "Codex", Models: map[string]string{"opus": "gpt-large", "sonnet": "gpt-large", "haiku": "gpt-large"}})
	env := map[string]string{"ANTHROPIC_BASE_URL": "http://127.0.0.1:11111", "ANTHROPIC_AUTH_TOKEN": "old-dummy", "CLAUDE_CONFIG_DIR": "/test/account", "UNRELATED": "keep", "ANTHROPIC_DEFAULT_OPUS_MODEL": "gpt-small", "ANTHROPIC_DEFAULT_SONNET_MODEL": "gpt-small", "ANTHROPIC_DEFAULT_HAIKU_MODEL": "gpt-small"}
	fresh := s.prepareLoopCodexEnv(context.Background(), "Codex", env)
	if fresh["ANTHROPIC_BASE_URL"] != s.nativeCodex.BaseURL() || fresh["CLAUDE_CODE_MAX_CONTEXT_TOKENS"] != "200000" || fresh["CLAUDE_CODE_AUTO_COMPACT_WINDOW"] != "190000" {
		t.Fatal(fresh)
	}
	for _, key := range []string{"CLAUDE_CONFIG_DIR", "UNRELATED", "ANTHROPIC_DEFAULT_OPUS_MODEL", "ANTHROPIC_DEFAULT_HAIKU_MODEL"} {
		if fresh[key] != env[key] {
			t.Fatalf("%s changed", key)
		}
	}
	if env["ANTHROPIC_BASE_URL"] != "http://127.0.0.1:11111" {
		t.Fatal("persisted environment mutated")
	}
}
