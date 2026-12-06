package server

import (
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
)

func TestInsideAppBundle(t *testing.T) {
	cases := map[string]bool{
		"/Applications/kunai.app/Contents/MacOS/kunai-server":       true,
		"/Users/me/Downloads/kunai.app/Contents/MacOS/kunai-server": true,
		"/Users/me/.local/bin/kunai":                                false,
		"/home/me/kunai.application/kunai":                          false,
		"":                                                          false,
	}
	for exe, want := range cases {
		if got := insideAppBundle(exe); got != want {
			t.Errorf("insideAppBundle(%q) = %v, want %v", exe, got, want)
		}
	}
}

// A server the app owns must refuse the in-place swap before it downloads
// anything, and say who updates it instead.
func TestUpdateIsRefusedWhenTheAppOwnsTheServer(t *testing.T) {
	s := &Server{cfg: Config{NoSelfUpdate: true}}
	w := httptest.NewRecorder()
	s.handleUpdate(w, httptest.NewRequest(http.MethodPost, "/api/update", nil))
	if w.Code != http.StatusConflict {
		t.Fatalf("status = %d, want 409", w.Code)
	}
	if !strings.Contains(w.Body.String(), "kunai app") {
		t.Fatalf("body %q does not say the app updates it", w.Body.String())
	}
}
