package grok

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"testing"
	"time"
)

// TestPersistLocked_WritesRotatedTokenBack proves the fix for the revoked-token
// bug: xAI rotates refresh tokens, so a refreshed token must be written back or the
// next process reads the revoked one. persistLocked must update key/refresh_token/
// expires_at under the same "<issuer>::<id>" entry and preserve every other field.
func TestPersistLocked_WritesRotatedTokenBack(t *testing.T) {
	dir := t.TempDir()
	path := filepath.Join(dir, "auth.json")
	orig := `{"https://auth.x.ai::abc":{"key":"old-key","refresh_token":"old-rt","expires_at":"2020-01-01T00:00:00Z","oidc_issuer":"https://auth.x.ai","oidc_client_id":"cid","extra_field":"keep-me"}}`
	if err := os.WriteFile(path, []byte(orig), 0o600); err != nil {
		t.Fatal(err)
	}
	m := newTokenManager(path)
	if err := m.readLocked(); err != nil {
		t.Fatal(err)
	}
	// Simulate a successful refresh rotating the token.
	m.tok.Key = "new-key"
	m.tok.RefreshToken = "new-rt"
	m.exp = time.Date(2099, 1, 1, 0, 0, 0, 0, time.UTC)
	m.persistLocked()

	b, _ := os.ReadFile(path)
	var raw map[string]map[string]any
	if err := json.Unmarshal(b, &raw); err != nil {
		t.Fatalf("auth.json no longer valid: %v", err)
	}
	ent := raw["https://auth.x.ai::abc"]
	if ent["key"] != "new-key" || ent["refresh_token"] != "new-rt" {
		t.Errorf("rotated token not written back: %v", ent)
	}
	if ent["extra_field"] != "keep-me" {
		t.Errorf("write-back clobbered an unknown field: %v", ent["extra_field"])
	}
	if ent["oidc_issuer"] != "https://auth.x.ai" {
		t.Errorf("write-back dropped oidc_issuer")
	}
}

// TestDeadLogin_ReturnsReauthError: an expired token with no way to refresh must
// return the actionable "sign in again" error, not a doomed stale key.
func TestDeadLogin_ReturnsReauthError(t *testing.T) {
	dir := t.TempDir()
	path := filepath.Join(dir, "auth.json")
	// Expired, and no refresh token: cannot refresh, key is past expiry.
	body := `{"https://auth.x.ai::abc":{"key":"stale","expires_at":"2020-01-01T00:00:00Z"}}`
	if err := os.WriteFile(path, []byte(body), 0o600); err != nil {
		t.Fatal(err)
	}
	m := newTokenManager(path)
	_, err := m.token(nil)
	if err == nil {
		t.Fatal("expected an error for a dead login, got a token")
	}
	if !containsAll(err.Error(), "sign in again") {
		t.Errorf("error should tell the user to sign in again, got: %v", err)
	}
	// Typed, so the quota card can say "Signed out" without reading the prose,
	// and still typed once a caller has wrapped it.
	if !IsReauth(err) || !IsReauth(fmt.Errorf("grok quota: %w", err)) {
		t.Errorf("IsReauth(%v) = false, want true", err)
	}
}

func TestRefreshReason_ExtractsDescription(t *testing.T) {
	err := errors.New(`grok token refresh: HTTP 400: {"error":"invalid_grant","error_description":"Refresh token has been revoked"}`)
	if got := refreshReason(err); got != "Refresh token has been revoked" {
		t.Errorf("refreshReason = %q, want the revoked description", got)
	}
}

func containsAll(s string, subs ...string) bool {
	for _, sub := range subs {
		found := false
		for i := 0; i+len(sub) <= len(s); i++ {
			if s[i:i+len(sub)] == sub {
				found = true
				break
			}
		}
		if !found {
			return false
		}
	}
	return true
}

// The app-login fix: native grok must read the sidecar's flat CLIProxyAPI shape
// ({access_token, refresh_token, expired}) so an in-app login routes native.
func TestReadToken_FlatSidecarXAIShape(t *testing.T) {
	dir := t.TempDir()
	path := filepath.Join(dir, "xai-abc.json")
	body := `{"access_token":"xai-access-tok","refresh_token":"rt","expired":"2099-01-01T00:00:00Z","type":"xai"}`
	if err := os.WriteFile(path, []byte(body), 0o600); err != nil {
		t.Fatal(err)
	}
	m := newTokenManager(path)
	tok, err := m.token(nil)
	if err != nil {
		t.Fatalf("flat xai token: %v", err)
	}
	if tok != "xai-access-tok" {
		t.Errorf("token = %q, want the flat access_token", tok)
	}
}

// A key with no recorded expiry is unknown, not expired.
//
// The zero time compares as already past, so a login that never said when it
// ends was refused outright -- kunai declining to use a credential that would
// have worked. Both the older grok CLI shape and the flat in-app one omit it.
func TestTokenUsesAKeyWithNoRecordedExpiry(t *testing.T) {
	path := filepath.Join(t.TempDir(), "auth.json")
	if err := os.WriteFile(path, []byte(`{"iss::1":{"key":"tok"}}`), 0o600); err != nil {
		t.Fatal(err)
	}
	got, err := newTokenManager(path).token(context.Background())
	if err != nil {
		t.Fatalf("token() = %v, want the key used and the upstream left to judge it", err)
	}
	if got != "tok" {
		t.Errorf("token() = %q, want %q", got, "tok")
	}
}

// An expiry that HAS passed, with nothing to refresh with, is still a dead login
// and must say so rather than spend a request proving it.
func TestTokenRefusesAnExpiredKeyItCannotRefresh(t *testing.T) {
	path := filepath.Join(t.TempDir(), "auth.json")
	body := `{"iss::1":{"key":"tok","expires_at":"2020-01-01T00:00:00Z"}}`
	if err := os.WriteFile(path, []byte(body), 0o600); err != nil {
		t.Fatal(err)
	}
	if _, err := newTokenManager(path).token(context.Background()); err == nil {
		t.Fatal("token() succeeded on an expired key with no refresh token")
	}
}
