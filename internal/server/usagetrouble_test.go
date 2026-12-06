package server

import (
	"context"
	"encoding/json"
	"errors"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

// Real `claude -p /usage` output from CLI 2.1.325, Dec 2026, with the activity
// breakdown under it cut. Two shapes the old parse could not take: a 5-hour reset
// ON the hour ("4am", no minutes), and a window nobody has used yet (no reset).
const usageOutOnTheHour = `You are currently using your subscription to power your Claude Code usage

Current session: 67% used · resets Dec 6, 4am (Asia/Kolkata)
Current week (all models): 48% used · resets Dec 11, 4:30pm (Asia/Kolkata)
Current week (Fable): 0% used · resets Dec 11, 4:30pm (Asia/Kolkata)

What's contributing to your usage?
Approximate · sessions on this machine only · shares overlap
`

const usageOutIdleSession = `You are currently using your subscription to power your Claude Code usage

Current session: 0% used
Current week (all models): 77% used · resets Dec 7, 5:29pm (Asia/Kolkata)
Current week (Fable): 3% used · resets Dec 7, 5:29pm (Asia/Kolkata)
`

// What the same CLI prints for /usage on an account that is NOT signed in: its
// cost summary, exit 0, no quota lines at all.
const usageOutSignedOut = `Total cost:            $0.0000
Total duration (API):  0s
Total duration (wall): 0s
Total code changes:    0 lines added, 0 lines removed
Usage:                 0 input, 0 output, 0 cache read, 0 cache write
`

func kolkata(t *testing.T) *time.Location {
	t.Helper()
	l, err := time.LoadLocation("Asia/Kolkata")
	if err != nil {
		t.Skip("no tzdata")
	}
	return l
}

// The bug behind "reset time unknown" beside rows that had one: the CLI drops
// the minutes on the hour, and only "3:04pm" was a layout.
func TestParseUsageResetOnTheHour(t *testing.T) {
	ist := kolkata(t)
	now := time.Date(2026, 12, 6, 1, 0, 0, 0, ist)
	u := parseUsage(usageOutOnTheHour, now)
	if u == nil || u.Session == nil || u.Weekly == nil {
		t.Fatalf("usage = %+v", u)
	}
	if want := time.Date(2026, 12, 6, 4, 0, 0, 0, ist).Unix(); u.Session.ResetsAt != want {
		t.Errorf("session resets_at = %v, want %v", time.Unix(u.Session.ResetsAt, 0).In(ist), time.Unix(want, 0).In(ist))
	}
	if want := time.Date(2026, 12, 11, 16, 30, 0, 0, ist).Unix(); u.Weekly.ResetsAt != want {
		t.Errorf("weekly resets_at = %v, want %v", time.Unix(u.Weekly.ResetsAt, 0).In(ist), time.Unix(want, 0).In(ist))
	}
	if u.Session.WindowSecs != 5*3600 || u.Weekly.WindowSecs != 7*86400 {
		t.Errorf("window lengths = %d, %d, want 5h and 7d", u.Session.WindowSecs, u.Weekly.WindowSecs)
	}
}

// An unused window legitimately has no reset; it must still parse, at 0%.
func TestParseUsageIdleSession(t *testing.T) {
	u := parseUsage(usageOutIdleSession, time.Date(2026, 12, 6, 1, 0, 0, 0, time.UTC))
	if u == nil || u.Session == nil || u.Session.Percent != 0 || u.Session.ResetsAt != 0 {
		t.Fatalf("session = %+v, want 0%% with no reset", u.Session)
	}
	if u.Weekly == nil || u.Weekly.Percent != 77 || u.Weekly.ResetsAt == 0 {
		t.Fatalf("weekly = %+v", u.Weekly)
	}
}

func TestParseResetAtForms(t *testing.T) {
	ist := kolkata(t)
	now := time.Date(2026, 12, 6, 10, 0, 0, 0, ist)
	cases := map[string]time.Time{
		"Dec 6, 4pm (Asia/Kolkata)":    time.Date(2026, 12, 6, 16, 0, 0, 0, ist),
		"Dec 6, 4:15pm (Asia/Kolkata)": time.Date(2026, 12, 6, 16, 15, 0, 0, ist),
		"Dec 6 at 4 PM (Asia/Kolkata)": time.Date(2026, 12, 6, 16, 0, 0, 0, ist),
		"Dec 6 4pm (Asia/Kolkata)":     time.Date(2026, 12, 6, 16, 0, 0, 0, ist),
		"4pm (Asia/Kolkata)":           time.Date(2026, 12, 6, 16, 0, 0, 0, ist),
		"8am (Asia/Kolkata)":           time.Date(2026, 12, 7, 8, 0, 0, 0, ist), // gone today: tomorrow
		"Dec 12 (Asia/Kolkata)":        time.Date(2026, 12, 12, 0, 0, 0, 0, ist),
		"Jan 2, 1am (Asia/Kolkata)":    time.Date(2027, 1, 2, 1, 0, 0, 0, ist),
		"Dec 6, 4:30pm (Not/AZone)":    time.Date(2026, 12, 6, 16, 30, 0, 0, time.Local),
	}
	for in, want := range cases {
		if got := parseResetAt(in, now); got != want.Unix() {
			t.Errorf("parseResetAt(%q) = %v, want %v", in, time.Unix(got, 0).In(ist), want.In(ist))
		}
	}
}

// swapAuth answers the auth probe instead of a real CLI.
func swapAuth(loggedIn bool, method string) func() {
	old := usageAuth
	usageAuth = func(context.Context, CLIProfile) (bool, string, string) { return loggedIn, method, "" }
	return func() { usageAuth = old }
}

// The bug behind "no usage in CLI output": a signed-out account exits 0 and
// prints a cost summary. That must reach the dashboard as "Signed out" with the
// fix, never as the parser's phrase.
func TestHandleUsageSignedOutAccount(t *testing.T) {
	defer swapRun(func(context.Context, string, []string, string, ...string) ([]byte, error) {
		return []byte(usageOutSignedOut), nil
	})()
	defer swapAuth(false, "none")()
	s := usageTestServer(t)
	rec := httptest.NewRecorder()
	s.handleUsage(rec, httptest.NewRequest("GET", "/api/usage?cli=Work", nil))
	var body map[string]string
	if err := json.Unmarshal(rec.Body.Bytes(), &body); err != nil {
		t.Fatal(err)
	}
	if body["status"] != "Signed out" || body["fix"] == "" {
		t.Errorf("body = %v, want status Signed out with a fix", body)
	}
	if strings.Contains(body["unavailable"], "CLI output") {
		t.Errorf("unavailable = %q: the parser's phrase reached the person", body["unavailable"])
	}
}

// A signed-out answer does not change in ten seconds, so it is held as long as
// a good one rather than re-shelling the CLI on the failure TTL.
func TestSignedOutIsHeldForTheFullTTL(t *testing.T) {
	runs := 0
	defer swapRun(func(context.Context, string, []string, string, ...string) ([]byte, error) {
		runs++
		return []byte(usageOutSignedOut), nil
	})()
	defer swapAuth(false, "none")()
	u := newUsageCache()
	p := CLIProfile{Bin: "claude", Dir: t.TempDir()}
	for i := 0; i < 2; i++ {
		_, _ = u.get(context.Background(), p, t.TempDir())
	}
	e := u.entryFor(p)
	e.at = time.Now().Add(-usageFailTTL - time.Second)
	_, _ = u.get(context.Background(), p, t.TempDir())
	if runs != 1 {
		t.Errorf("shelled %d times, want 1: a settled failure waits the full TTL", runs)
	}
}

func TestClaudeTroubleAPIKeyAndUnreadable(t *testing.T) {
	defer swapAuth(true, "api_key")()
	if got := claudeTrouble(context.Background(), CLIProfile{Bin: "claude"}, usageOutSignedOut, nil); got.Status != troubleAPIKey {
		t.Errorf("api key account: status = %q", got.Status)
	}
	defer swapAuth(true, "claude.ai")()
	got := claudeTrouble(context.Background(), CLIProfile{Bin: "claude"}, "Some new layout\n", nil)
	if got.Status != troubleUnreadable || !strings.Contains(got.Detail, "Some new layout") {
		t.Errorf("unreadable: %+v", got)
	}
}

// A CLI that cannot say who it is signed in as (a locked keychain, a timeout)
// is not a signed-out account: telling somebody to sign in again to an account
// that is fine is the wrong fix stated with confidence.
func TestClaudeTroubleUnknownAuthIsNotSignedOut(t *testing.T) {
	old := usageAuth
	usageAuth = func(context.Context, CLIProfile) (bool, string, string) { return false, "", "keychain is locked" }
	defer func() { usageAuth = old }()
	got := claudeTrouble(context.Background(), CLIProfile{Bin: "claude"}, usageOutSignedOut, nil)
	if got.Status == troubleSignedOut || got.Settled || !strings.Contains(got.Detail, "keychain") {
		t.Errorf("unknown auth: %+v", got)
	}
}

// The usage poll runs with the account's environment and nothing inherited: a
// kunai launched from inside a Claude session must not read the default
// account's quota from that session's config dir.
//
// And the transcript that run writes lands under ~/.claude, so that is where it
// must be deleted from, not the inherited dir: getting this half wrong left a
// /usage session in Recent on every poll.
func TestFetchDropsInheritedConfigDir(t *testing.T) {
	home := t.TempDir()
	t.Setenv("HOME", home)
	t.Setenv("CLAUDE_CONFIG_DIR", filepath.Join(t.TempDir(), "inherited"))
	cwd := t.TempDir()
	var got []string
	var wrote string
	defer swapRun(func(_ context.Context, _ string, env []string, _ string, args ...string) ([]byte, error) {
		got = env
		dir := filepath.Join(home, ".claude", "projects", projectSlug(cwd))
		_ = os.MkdirAll(dir, 0o755)
		wrote = filepath.Join(dir, args[2]+".jsonl")
		_ = os.WriteFile(wrote, []byte("{}\n"), 0o600)
		return []byte(usageOut), nil
	})()
	if _, err := newUsageCache().fetch(context.Background(), CLIProfile{Bin: "claude"}, cwd); err != nil {
		t.Fatal(err)
	}
	for _, e := range got {
		if strings.HasPrefix(e, "CLAUDE_CONFIG_DIR=") {
			t.Errorf("default account ran with %s", e)
		}
	}
	if _, err := os.Stat(wrote); err == nil {
		t.Errorf("the poll's transcript %s was left behind", wrote)
	}
}

// A dead Grok login is "Signed out" with the fix; the refresh error is kept as
// the detail rather than printed as the state.
func TestGrokSignedOutClassified(t *testing.T) {
	err := errors.New("HTTP 401, the grok login is no longer valid")
	if !grokSignedOut(err) || !grokSignedOut(errNoGrokLogin) {
		t.Error("a refused or missing login must read as signed out")
	}
	if grokSignedOut(errors.New("context deadline exceeded")) {
		t.Error("a timeout is not a dead login")
	}
	var f usageFailure
	f.reportLogin(time.Now(), time.Minute, "grok quota", "grok login could not be refreshed (Invalid or unknown refresh token)", true)
	tr := providerTrouble(f.reason(), f.signedOut(), "sign in to Grok again from Providers")
	b := tr.body("Grok")
	if b["status"] != "Signed out" || b["detail"] == nil || !strings.HasPrefix(b["unavailable"].(string), "Signed out") {
		t.Errorf("body = %v", b)
	}
}

func TestCodexSignedOutClassified(t *testing.T) {
	if !codexSignedOut(errNoCodexLogin) || !codexSignedOut(errors.New("HTTP 401")) {
		t.Error("a missing or refused Codex login must read as signed out")
	}
	if codexSignedOut(errors.New("HTTP 502")) {
		t.Error("a 502 is a blip, not a dead login")
	}
}
