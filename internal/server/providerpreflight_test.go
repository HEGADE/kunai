package server

import (
	"context"
	"errors"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
)

func stubGrokLogin(t *testing.T, err error) {
	t.Helper()
	stubGrokToken(t, true)
	orig := grokTokenAt
	grokTokenAt = func(context.Context, string) error { return err }
	t.Cleanup(func() { grokTokenAt = orig })
}

// Only a DEAD login refuses: a blip says nothing about the login, and refusing
// on it would send somebody to sign in to one that is fine.
func TestProviderLoginRefusal(t *testing.T) {
	s := &Server{nativeGrok: newNativeGrokManager("")}
	s.providers = &providerStore{list: []Provider{{Name: "Grok", Models: map[string]string{"opus": "grok-4.5"}}}}
	for _, c := range []struct {
		name   string
		err    error
		refuse bool
	}{
		{"working login", nil, false},
		{"dead login", errNoGrokLogin, true},
		{"refused token", errors.New("billing: HTTP 401"), true},
		{"network blip", errors.New("dial tcp: i/o timeout"), false},
	} {
		t.Run(c.name, func(t *testing.T) {
			stubGrokLogin(t, c.err)
			why := s.providerLoginRefusal(t.Context(), "Grok")
			if (why != "") != c.refuse {
				t.Fatalf("refusal %q, want refused=%v", why, c.refuse)
			}
			if c.refuse && !strings.Contains(why, "Sign in to Grok") {
				t.Fatalf("the refusal %q does not say how to sign in again", why)
			}
		})
	}
	// A Claude account is not a provider: nothing to ask here.
	if why := s.providerLoginRefusal(t.Context(), "A"); why != "" {
		t.Fatalf("a non-provider was refused: %q", why)
	}
}

// The bug: a switch onto a provider whose login was dead answered 200, moved
// the session there, and the first prompt came back as an API error. It must
// be refused while the session is still running where it was.
func TestSwitchOntoADeadProviderLeavesTheSessionPut(t *testing.T) {
	f := newMoveFixture(t)
	f.srv.nativeGrok = newNativeGrokManager("")
	f.srv.providers = &providerStore{list: []Provider{{Name: "Grok", Models: map[string]string{"opus": "grok-4.5"}}}}
	stubGrokLogin(t, errNoGrokLogin)

	req := httptest.NewRequest(http.MethodPost, "/api/sessions/"+f.id+"/account", strings.NewReader(`{"name":"Grok"}`))
	req.SetPathValue("id", f.id)
	rec := httptest.NewRecorder()
	f.srv.handleSetAccount(rec, req)
	if rec.Code != http.StatusConflict {
		t.Fatalf("status %d (%s), want 409", rec.Code, rec.Body.String())
	}
	if on := f.on(t); on != "A" {
		t.Fatalf("the session moved to %q; a refused switch must leave it on A", on)
	}
}
