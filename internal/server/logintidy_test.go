package server

import (
	"os"
	"path/filepath"
	"testing"
	"time"
)

func age(t *testing.T, dir, name string, by time.Duration) {
	t.Helper()
	at := time.Now().Add(-by)
	if err := os.Chtimes(filepath.Join(providerAuthDir(dir), name), at, at); err != nil {
		t.Fatal(err)
	}
}

func exists(dir, rel string) bool {
	_, err := os.Stat(filepath.Join(providerAuthDir(dir), rel))
	return err == nil
}

// The owner's machine, reproduced: two Codex logins for one account (the old
// sidecar's and kunai's own), the older one revoked. Only the newer stays; the
// older is moved aside, not deleted. A login for ANOTHER account is left alone.
func TestTidyKeepsOneLoginPerAccount(t *testing.T) {
	dir := t.TempDir()
	writeLogin(t, dir, "codex-8c04-me@example.com-go.json", `{"account_id":"b302","access_token":"x"}`)
	writeLogin(t, dir, "codex-b302.json", `{"account_id":"b302","access_token":"y"}`)
	writeLogin(t, dir, "codex-other.json", `{"tokens":{"account_id":"zzzz"}}`)
	writeLogin(t, dir, "codex-unknown.json", `{}`)
	age(t, dir, "codex-8c04-me@example.com-go.json", 72*time.Hour)

	tidyLogins(dir)

	if !exists(dir, "codex-b302.json") || exists(dir, "codex-8c04-me@example.com-go.json") {
		t.Fatal("the newer login must stay and the older one leave")
	}
	if !exists(dir, "superseded/codex-8c04-me@example.com-go.json") {
		t.Fatal("the older login was not kept in superseded/")
	}
	if !exists(dir, "codex-other.json") || !exists(dir, "codex-unknown.json") {
		t.Fatal("a login for another account, or one that names none, was moved")
	}
	// Running again changes nothing.
	tidyLogins(dir)
	if !exists(dir, "codex-b302.json") || !exists(dir, "codex-other.json") {
		t.Fatal("a second tidy moved a kept login")
	}
}

// kunai's own Grok sign-in supersedes the old sidecar's logins.
func TestTidyGrokPrefersKunaisOwnLogin(t *testing.T) {
	dir := t.TempDir()
	writeLogin(t, dir, "xai-me@example.com.json", `{"access_token":"x"}`)
	tidyLogins(dir)
	if !exists(dir, "xai-me@example.com.json") {
		t.Fatal("the only Grok login was moved")
	}
	writeLogin(t, dir, "grok-me.json", `{}`)
	age(t, dir, "grok-me.json", 72*time.Hour) // older by date, still kunai's own
	tidyLogins(dir)
	if !exists(dir, "grok-me.json") || exists(dir, "xai-me@example.com.json") {
		t.Fatal("kunai's own Grok login must stay and the sidecar's leave, whatever their dates")
	}
	if !exists(dir, "superseded/xai-me@example.com.json") {
		t.Fatal("the sidecar's login was not kept in superseded/")
	}
}
