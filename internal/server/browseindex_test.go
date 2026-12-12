package server

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"testing"
	"time"

	"github.com/hegade/kunai/internal/fsbrowse"
)

// The picker's search reads the folder index over the same mux as every other
// owner route, and the answer is the shape the desktop decodes: the home it
// was built from, the folders with git marked, and whether it is complete.
func TestBrowseIndexServesTheFolderIndex(t *testing.T) {
	home := t.TempDir()
	for _, d := range []string{"coding/kunai/.git", "coding/kunai/node_modules/x", "notes", ".config"} {
		if err := os.MkdirAll(filepath.Join(home, d), 0o755); err != nil {
			t.Fatal(err)
		}
	}
	if err := os.WriteFile(filepath.Join(home, "coding/kunai/.git/HEAD"), []byte("ref: refs/heads/main\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	s := &Server{folders: fsbrowse.NewIndexCache(home, fsbrowse.DefaultIndexOptions, time.Minute)}
	mux := http.NewServeMux()
	mux.HandleFunc("GET /api/browse/index", s.handleBrowseIndex)

	rec := httptest.NewRecorder()
	mux.ServeHTTP(rec, httptest.NewRequest("GET", "/api/browse/index", nil))
	if rec.Code != http.StatusOK {
		t.Fatalf("status %d: %s", rec.Code, rec.Body)
	}
	var got struct {
		Home    string `json:"home"`
		Partial bool   `json:"partial"`
		Folders []struct {
			Path   string `json:"path"`
			Name   string `json:"name"`
			Repo   bool   `json:"repo"`
			Branch string `json:"branch"`
		} `json:"folders"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &got); err != nil {
		t.Fatal(err)
	}
	if got.Home != home || got.Partial {
		t.Fatalf("home %q partial %v, want %q complete", got.Home, got.Partial, home)
	}
	byName := map[string]bool{}
	for _, f := range got.Folders {
		byName[f.Name] = true
		if f.Name == "kunai" && (!f.Repo || f.Branch != "main") {
			t.Errorf("kunai = %+v, want a repo on main", f)
		}
	}
	for _, want := range []string{"coding", "kunai", "notes"} {
		if !byName[want] {
			t.Errorf("%s missing from %v", want, got.Folders)
		}
	}
	for _, never := range []string{"node_modules", "x", ".config"} {
		if byName[never] {
			t.Errorf("%s should not be indexed", never)
		}
	}
}

// A Server built without the index (a test's bare struct) refuses plainly
// rather than panicking.
func TestBrowseIndexWithoutAnIndexRefuses(t *testing.T) {
	rec := httptest.NewRecorder()
	(&Server{}).handleBrowseIndex(rec, httptest.NewRequest("GET", "/api/browse/index", nil))
	if rec.Code != http.StatusServiceUnavailable {
		t.Fatalf("status %d, want 503", rec.Code)
	}
}
