package server

import (
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/hegade/kunai/internal/tailnode"
	"github.com/tailscale/hujson"
)

// The snippet is pasted into somebody's tailnet policy, so it must parse as
// HuJSON once wrapped in the file's braces, and say exactly the three rules.
func TestTailnetPolicySnippet(t *testing.T) {
	snip := tailnetPolicySnippet("me@example.com", "8443")
	v, err := hujson.Parse([]byte("{\n" + snip + "}"))
	if err != nil {
		t.Fatalf("snippet is not valid HuJSON: %v\n%s", err, snip)
	}
	v.Minimize()
	got := string(v.Pack())
	for _, want := range []string{
		`"tagOwners":{"tag:kunai":["me@example.com"]}`,
		`{"src":["me@example.com"],"dst":["tag:kunai"],"ip":["tcp:443","tcp:8443"]}`,
		`{"src":["tag:kunai"],"dst":["tag:kunai"],"ip":["tcp:8443"]}`,
	} {
		if !strings.Contains(got, want) {
			t.Errorf("snippet lacks %s\n%s", want, got)
		}
	}
	if s := tailnetPolicySnippet("", "443"); !strings.Contains(s, `"you@example.com"`) || strings.Count(s, "tcp:443") != 2 {
		t.Errorf("placeholder owner or single port wrong:\n%s", s)
	}
	if s := tailnetPolicySnippet(`a"b@x.com`, "8443"); !strings.Contains(s, `"a\"b@x.com"`) {
		t.Errorf("owner not quoted:\n%s", s)
	}
}

func TestTagRefusalSentence(t *testing.T) {
	for _, msg := range []string{
		"requested tags [tag:kunai] are invalid or not permitted",
		"backend error: requested tags [tag:kunai] are invalid or not permitted",
		"tag:kunai is not owned by you",
	} {
		if why := tailnode.TagRefusal(msg); !strings.Contains(why, "tagOwners") {
			t.Errorf("%q mapped to %q", msg, why)
		}
	}
	for _, msg := range []string{"", "connection refused", "Tagged devices cannot be logged out"} {
		if why := tailnode.TagRefusal(msg); why != "" {
			t.Errorf("%q should not map, got %q", msg, why)
		}
	}
}

// Tagging needs the owner's login, since a tagged device has no person; and
// the owner cannot be cleared while the device is tagged.
func TestTaggingNeedsAnOwner(t *testing.T) {
	s := gatedServer(t, ownerTailnet())
	h := s.localHandler()
	post := func(path, body string) *httptest.ResponseRecorder {
		r := httptest.NewRequest("POST", path, strings.NewReader(body))
		r.RemoteAddr = "127.0.0.1:5000"
		r.Host = "127.0.0.1:8443"
		w := httptest.NewRecorder()
		h.ServeHTTP(w, r)
		return w
	}
	if w := post("/api/tailnet-node/tag", `{"tagged":true}`); w.Code != http.StatusBadRequest || !strings.Contains(w.Body.String(), "owner") {
		t.Fatalf("tagging with no owner got %d %s", w.Code, w.Body)
	}
	if w := post("/api/tailnet-access", `{"owner":"me@example.com"}`); w.Code != http.StatusOK {
		t.Fatalf("setting the owner got %d %s", w.Code, w.Body)
	}
	w := post("/api/tailnet-node/tag", `{"tagged":true}`)
	if w.Code != http.StatusOK || !strings.Contains(w.Body.String(), `"tag_device":true`) {
		t.Fatalf("tagging got %d %s", w.Code, w.Body)
	}
	if !tailnode.WantTagged(s.cfg.DataDir) || tailnode.Wanted(s.cfg.DataDir) {
		t.Errorf("the tag choice must be saved without touching the on/off switch")
	}
	if w := post("/api/tailnet-access", `{"owner":""}`); w.Code != http.StatusBadRequest {
		t.Errorf("clearing the owner of a tagged device got %d", w.Code)
	}
}
