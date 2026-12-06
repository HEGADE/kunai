package grok

import (
	"context"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"sync/atomic"
	"testing"
	"time"
)

// fakeXAI stands in for auth.x.ai: discovery, a device code, and a token
// endpoint that says "pending" until approved.
func fakeXAI(t *testing.T, approveAfter int32, deny bool) *httptest.Server {
	t.Helper()
	var polls atomic.Int32
	mux := http.NewServeMux()
	var srv *httptest.Server
	mux.HandleFunc("/.well-known/openid-configuration", func(w http.ResponseWriter, r *http.Request) {
		fmt.Fprintf(w, `{"device_authorization_endpoint":%q,"token_endpoint":%q}`, srv.URL+"/device", srv.URL+"/token")
	})
	mux.HandleFunc("/device", func(w http.ResponseWriter, r *http.Request) {
		_ = r.ParseForm()
		if r.Form.Get("client_id") != LoginClient || !strings.Contains(r.Form.Get("scope"), "offline_access") {
			w.WriteHeader(400)
			return
		}
		fmt.Fprintf(w, `{"device_code":"dev","user_code":"ABCD-1234","verification_uri":"https://accounts.x.ai/device","verification_uri_complete":"https://accounts.x.ai/device?code=ABCD-1234","expires_in":60,"interval":0}`)
	})
	mux.HandleFunc("/token", func(w http.ResponseWriter, r *http.Request) {
		_ = r.ParseForm()
		if r.Form.Get("device_code") != "dev" || r.Form.Get("grant_type") != deviceGrant {
			w.WriteHeader(400)
			fmt.Fprint(w, `{"error":"invalid_grant"}`)
			return
		}
		if deny {
			w.WriteHeader(400)
			fmt.Fprint(w, `{"error":"access_denied"}`)
			return
		}
		if polls.Add(1) <= approveAfter {
			w.WriteHeader(400)
			fmt.Fprint(w, `{"error":"authorization_pending"}`)
			return
		}
		claims := base64.RawURLEncoding.EncodeToString([]byte(`{"sub":"u-1","email":"me@example.com"}`))
		fmt.Fprintf(w, `{"access_token":"acc","refresh_token":"ref","id_token":"h.%s.s","expires_in":3600}`, claims)
	})
	srv = httptest.NewServer(mux)
	t.Cleanup(srv.Close)
	origD, origH := discoveryURL, allowHost
	discoveryURL = srv.URL + "/.well-known/openid-configuration"
	allowHost = strings.TrimPrefix(srv.URL, "http://")
	t.Cleanup(func() { discoveryURL, allowHost = origD, origH })
	return srv
}

// The whole sign-in: a code to show, polling through "pending", and a login
// written in the grok CLI's shape, which is what lets it be refreshed later.
func TestGrokSignIn(t *testing.T) {
	fakeXAI(t, 1, false)
	dir := t.TempDir()
	f, err := startLogin(dir, 10*time.Millisecond)
	if err != nil {
		t.Fatal(err)
	}
	if f.Code != "ABCD-1234" || !strings.Contains(f.URL, "code=ABCD-1234") {
		t.Fatalf("code %q url %q", f.Code, f.URL)
	}
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	if err := f.Wait(ctx); err != nil {
		t.Fatal(err)
	}
	path := f.Saved()
	if filepath.Base(path) != "grok-me-example-com.json" {
		t.Errorf("saved as %q", path)
	}
	if fi, _ := os.Stat(path); fi == nil || fi.Mode().Perm() != 0o600 {
		t.Errorf("login file is not private: %v", fi)
	}
	b, _ := os.ReadFile(path)
	var saved map[string]authEntry
	if err := json.Unmarshal(b, &saved); err != nil {
		t.Fatal(err)
	}
	e, ok := saved[Issuer+"::u-1"]
	if !ok || e.Key != "acc" || e.RefreshToken != "ref" || e.OIDCIssuer != Issuer || e.OIDCClientID != LoginClient {
		t.Fatalf("saved %s", b)
	}
	// And the proxy's own token reader takes it as it is.
	tok, err := Token(context.Background(), path)
	if err != nil || tok != "acc" {
		t.Fatalf("Token = %q, %v", tok, err)
	}
}

func TestGrokSignInDeclined(t *testing.T) {
	fakeXAI(t, 0, true)
	f, err := startLogin(t.TempDir(), 10*time.Millisecond)
	if err != nil {
		t.Fatal(err)
	}
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	if err := f.Wait(ctx); err == nil || !strings.Contains(err.Error(), "declined") {
		t.Fatalf("err %v", err)
	}
	if f.Saved() != "" {
		t.Error("a declined sign-in saved a login")
	}
}

// The token endpoint is where a login's secrets go, so discovery may not send
// them anywhere but x.ai.
func TestDiscoveryOnlyTrustsXAI(t *testing.T) {
	for raw, want := range map[string]bool{
		"https://auth.x.ai/oauth2/token": true,
		"https://x.ai/t":                 true,
		"http://auth.x.ai/t":             false,
		"https://auth.x.ai.evil.com/t":   false,
		"https://evilx.ai/t":             false,
		"":                               false,
	} {
		if onXAI(raw) != want {
			t.Errorf("onXAI(%q) = %v", raw, !want)
		}
	}
}
