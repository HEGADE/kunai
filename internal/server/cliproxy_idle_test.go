package server

import (
	"net/http"
	"net/http/httptest"
	"path/filepath"
	"testing"
)

// Asking for the model list with no provider named (what Settings does) must
// not start the sidecar when nothing needs it. It used to, which is why a
// machine whose providers all go through the native proxies still had a 40MB
// cli-proxy-api running.
func TestModelListDoesNotStartAnIdleSidecar(t *testing.T) {
	dir := t.TempDir()
	s := &Server{clis: defaultCLIs(), providers: newProviderStore(filepath.Join(dir, "providers.json"))}
	s.cfg.DataDir = dir
	s.cliproxy = newCLIProxyManager(dir)
	if s.anyProviderNeedsSidecar() {
		t.Fatal("no providers, yet the sidecar is needed")
	}
	w := httptest.NewRecorder()
	s.handleProviderModels(w, httptest.NewRequest(http.MethodGet, "/api/providers/models", nil))
	if w.Code != http.StatusOK || w.Body.String() != "[]\n" {
		t.Errorf("got %d %q, want an empty list", w.Code, w.Body)
	}
	s.cliproxy.mu.Lock()
	started := s.cliproxy.started
	s.cliproxy.mu.Unlock()
	if started {
		t.Error("listing models started the sidecar")
	}
}
