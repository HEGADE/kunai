package server

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"path/filepath"
	"strings"
	"testing"
)

func glmTestServer(t *testing.T) *Server {
	t.Helper()
	dir := t.TempDir()
	s := &Server{clis: defaultCLIs(), providers: newProviderStore(filepath.Join(dir, "providers.json"))}
	s.cfg.DataDir = dir
	return s
}

func postProvider(t *testing.T, s *Server, body string) *httptest.ResponseRecorder {
	t.Helper()
	w := httptest.NewRecorder()
	s.handleProviders(w, httptest.NewRequest(http.MethodPost, "/api/providers", strings.NewReader(body)))
	return w
}

// A GLM provider needs only a key: the endpoint and the documented slot
// mapping are filled in, and it compiles to a profile that talks to z.ai
// directly with the key as the bearer token.
func TestGLMProviderIsFilledInAndCompiles(t *testing.T) {
	s := glmTestServer(t)
	if w := postProvider(t, s, `{"name":"GLM","kind":"glm","token":"zk-secret"}`); w.Code != http.StatusOK {
		t.Fatalf("save = %d %s", w.Code, w.Body)
	}
	p := s.providerNamed("GLM")
	if p == nil {
		t.Fatal("not saved")
	}
	if p.BaseURL != glmBaseURL {
		t.Errorf("base_url = %q, want %q", p.BaseURL, glmBaseURL)
	}
	if p.Models["opus"] != "glm-5.4[1m]" || p.Models["sonnet"] != "glm-5.4[1m]" || p.Models["haiku"] != "glm-5.3-flash[1m]" {
		t.Errorf("models = %v, want z.ai's documented mapping", p.Models)
	}
	prof := s.providerProfile(*p)
	want := map[string]string{
		"ANTHROPIC_BASE_URL":              glmBaseURL,
		"ANTHROPIC_AUTH_TOKEN":            "zk-secret",
		"ANTHROPIC_DEFAULT_OPUS_MODEL":    "glm-5.4[1m]",
		"ANTHROPIC_DEFAULT_HAIKU_MODEL":   "glm-5.3-flash[1m]",
		"API_TIMEOUT_MS":                  glmTimeoutMS,
		"CLAUDE_CODE_AUTO_COMPACT_WINDOW": glmCompactWindow,
	}
	for k, v := range want {
		if prof.Env[k] != v {
			t.Errorf("env[%s] = %q, want %q", k, prof.Env[k], v)
		}
	}
	if !isProxyProfile(prof) {
		t.Error("a GLM provider must skip the Claude sign-in and /usage, like any provider")
	}
	// Nothing about it needs the sidecar.
	if s.providerNeedsSidecar(*p) {
		t.Error("a GLM provider must not download the sidecar")
	}
}

// The compact window only goes in for a [1m] model: telling the CLI it has a
// million tokens on a model that takes the ordinary window lets it overrun.
func TestGLMCompactWindowFollowsTheModel(t *testing.T) {
	p := Provider{Name: "GLM", Kind: glmKind, BaseURL: glmBaseURL, Token: "k", Models: map[string]string{"opus": "glm-5.4"}}
	if _, ok := p.profile("").Env["CLAUDE_CODE_AUTO_COMPACT_WINDOW"]; ok {
		t.Error("compact window set for a model without the 1M context")
	}
	// And a provider that is not GLM gets neither setting.
	q := Provider{Name: "Codex", BaseURL: "http://127.0.0.1:1", Models: map[string]string{"opus": "gpt-5.5"}}
	if _, ok := q.profile("").Env["API_TIMEOUT_MS"]; ok {
		t.Error("z.ai's timeout leaked onto another provider")
	}
}

// The key never leaves the machine once saved: neither the list nor the save
// reply carries it, only that one is set.
func TestGLMKeyIsNeverSentBack(t *testing.T) {
	s := glmTestServer(t)
	w := postProvider(t, s, `{"name":"GLM","kind":"glm","token":"zk-secret"}`)
	if strings.Contains(w.Body.String(), "zk-secret") {
		t.Fatalf("save reply carries the key: %s", w.Body)
	}
	g := httptest.NewRecorder()
	s.handleProviders(g, httptest.NewRequest(http.MethodGet, "/api/providers", nil))
	if strings.Contains(g.Body.String(), "zk-secret") {
		t.Fatalf("list carries the key: %s", g.Body)
	}
	var list []providerView
	if err := json.Unmarshal(g.Body.Bytes(), &list); err != nil || len(list) != 1 {
		t.Fatalf("list = %s (%v)", g.Body, err)
	}
	if !list[0].HasToken || list[0].Kind != glmKind {
		t.Errorf("view = %+v, want has_token and kind glm", list[0])
	}
}

// Editing a provider without retyping the key keeps the saved one, because the
// client was never given it to send back.
func TestGLMEditKeepsTheKey(t *testing.T) {
	s := glmTestServer(t)
	postProvider(t, s, `{"name":"GLM","kind":"glm","token":"zk-secret"}`)
	if w := postProvider(t, s, `{"name":"GLM","kind":"glm","models":{"opus":"glm-5.4","sonnet":"glm-5.4","haiku":"glm-5.3-flash"}}`); w.Code != http.StatusOK {
		t.Fatalf("edit = %d %s", w.Code, w.Body)
	}
	p := s.providerNamed("GLM")
	if p.Token != "zk-secret" {
		t.Errorf("token = %q, want the saved key kept", p.Token)
	}
	if p.Models["opus"] != "glm-5.4" {
		t.Errorf("models not updated: %v", p.Models)
	}
}

// A new GLM provider with no key is refused with a sentence that says what to do.
func TestGLMNeedsAKey(t *testing.T) {
	s := glmTestServer(t)
	w := postProvider(t, s, `{"name":"GLM","kind":"glm"}`)
	if w.Code != http.StatusBadRequest || !strings.Contains(w.Body.String(), "API key") {
		t.Fatalf("got %d %s, want a 400 asking for the key", w.Code, w.Body)
	}
	if s.providerNamed("GLM") != nil {
		t.Error("a keyless GLM provider was saved")
	}
}

// The model list is z.ai's documented one, answered without calling z.ai.
func TestGLMModelsAreServedLocally(t *testing.T) {
	s := glmTestServer(t)
	for _, q := range []string{"?kind=glm", "?cli=GLM"} {
		if q == "?cli=GLM" {
			postProvider(t, s, `{"name":"GLM","kind":"glm","token":"k"}`)
		}
		w := httptest.NewRecorder()
		s.handleProviderModels(w, httptest.NewRequest(http.MethodGet, "/api/providers/models"+q, nil))
		var got []string
		_ = json.Unmarshal(w.Body.Bytes(), &got)
		if len(got) == 0 || got[0] != "glm-5.4[1m]" {
			t.Errorf("%s -> %v", q, got)
		}
	}
}

// The kind is read off the endpoint or the model for a provider saved without
// one, so a hand-written providers.json still gets the right mark.
func TestProviderKind(t *testing.T) {
	cases := []struct {
		p    Provider
		want string
	}{
		{Provider{BaseURL: "https://api.z.ai/api/anthropic"}, "glm"},
		{Provider{BaseURL: "https://open.bigmodel.cn/api/anthropic"}, "glm"},
		{Provider{Models: map[string]string{"opus": "glm-5.4[1m]"}}, "glm"},
		{Provider{Models: map[string]string{"opus": "gpt-5.5"}}, "codex"},
		{Provider{Models: map[string]string{"opus": "grok-4.5"}}, "grok"},
		{Provider{Models: map[string]string{"opus": "kimi-k3"}}, "kimi"},
		{Provider{BaseURL: "https://evil-z.ai.example.com"}, ""},
		{Provider{Kind: "glm", Models: map[string]string{"opus": "gpt-5.5"}}, "glm"},
	}
	for _, c := range cases {
		if got := providerKind(c.p); got != c.want {
			t.Errorf("providerKind(%+v) = %q, want %q", c.p, got, c.want)
		}
	}
}

