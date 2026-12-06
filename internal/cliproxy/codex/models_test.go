package codex

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"reflect"
	"strconv"
	"strings"
	"testing"
)

// parseCodexModels must pull the selectable slugs from the real codex backend
// shape (models[].slug), keeping what the backend lists and dropping what it
// hides (an internal reserve model, retired ones) and the auto-review model.
func TestParseCodexModels_RealShape(t *testing.T) {
	body := []byte(`{"models":[
		{"slug":"gpt-6.2-sol","visibility":"list","prefer_websockets":true},
		{"slug":"gpt-reserve","visibility":"hide"},
		{"slug":"gpt-6-sol","visibility":"list"},
		{"slug":"gpt-5.6-sol","visibility":"hide"},
		{"slug":"gpt-5.6-luna"},
		{"slug":"codex-auto-review"}
	]}`)
	got, err := parseCodexModels(body)
	if err != nil {
		t.Fatal(err)
	}
	want := []string{"gpt-6.2-sol", "gpt-6-sol", "gpt-5.6-luna"}
	if !reflect.DeepEqual(got, want) {
		t.Errorf("got %v, want %v (hidden and auto-review excluded)", got, want)
	}
}

// versionGatedBackend answers /models the way the real codex backend does: a
// model is listed only when its minimal_client_version is at or below the
// client_version asked with. Measured against the real backend on 2026-12-06:
// client_version=0.135.0 returned only codex-auto-review, 0.200.0 and above
// returned all twelve models.
func versionGatedBackend(t *testing.T) *httptest.Server {
	t.Helper()
	type model struct{ slug, min string }
	all := []model{
		{"gpt-6.2-sol", "0.166.0"},
		{"gpt-6-sol", "0.155.0"},
		{"gpt-5.6-luna", "0.144.0"},
		{"codex-auto-review", "0.98.0"},
	}
	return httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		cv := r.URL.Query().Get("client_version")
		if cv == "" {
			http.Error(w, "client_version required", http.StatusBadRequest)
			return
		}
		var out struct {
			Models []map[string]string `json:"models"`
		}
		for _, m := range all {
			if versionLE(m.min, cv) {
				out.Models = append(out.Models, map[string]string{"slug": m.slug, "visibility": "list", "minimal_client_version": m.min})
			}
		}
		_ = json.NewEncoder(w).Encode(out)
	}))
}

func versionLE(a, b string) bool {
	pa, pb := strings.Split(a, "."), strings.Split(b, ".")
	for i := 0; i < 3; i++ {
		x, _ := strconv.Atoi(pa[i])
		y, _ := strconv.Atoi(pb[i])
		if x != y {
			return x < y
		}
	}
	return true
}

// The listing must not be gated out by the version it asks with. Pinned to the
// user agent's version, every current model was filtered upstream, the answer
// was only the excluded auto-review model, and the picker showed a stale
// built-in list that the account does not even serve.
func TestModelsAreNotGatedByClientVersion(t *testing.T) {
	up := versionGatedBackend(t)
	defer up.Close()
	p := NewProxy(writeToken(t), true)
	p.baseURL = up.URL
	got := p.models(t.Context())
	want := []string{"gpt-6.2-sol", "gpt-6-sol", "gpt-5.6-luna"}
	if !reflect.DeepEqual(got, want) {
		t.Errorf("got %v, want %v", got, want)
	}
}

// An upstream that lists nothing selectable, or fails, gets the built-in list,
// never an empty picker.
func TestModelsFallBackWhenUpstreamFails(t *testing.T) {
	up := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		http.Error(w, "nope", http.StatusUnauthorized)
	}))
	defer up.Close()
	p := NewProxy(writeToken(t), true)
	p.baseURL = up.URL
	if got := p.models(t.Context()); !reflect.DeepEqual(got, codexFallbackModels) {
		t.Errorf("got %v, want the fallback", got)
	}
}

func TestParseCodexModels_Empty(t *testing.T) {
	got, err := parseCodexModels([]byte(`{"models":[]}`))
	if err != nil || len(got) != 0 {
		t.Errorf("empty models: got %v err %v", got, err)
	}
}
