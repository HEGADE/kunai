package server

import (
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

// signedInCLI is a fake claude that answers `auth status` as signed in and
// otherwise idles, so a switch's sign-in check passes without a real CLI.
func signedInCLI(t *testing.T) string {
	t.Helper()
	bin := filepath.Join(t.TempDir(), "fake-claude")
	script := "#!/bin/sh\nif [ \"$1\" = auth ]; then echo '{\"loggedIn\":true}'; exit 0; fi\nwhile :; do sleep 1; done\n"
	if err := os.WriteFile(bin, []byte(script), 0o755); err != nil {
		t.Fatal(err)
	}
	return bin
}

func switchTo(t *testing.T, f moveFixture, name string) *httptest.ResponseRecorder {
	t.Helper()
	req := httptest.NewRequest(http.MethodPost, "/api/sessions/"+f.id+"/account", strings.NewReader(`{"name":"`+name+`"}`))
	req.SetPathValue("id", f.id)
	req.Header.Set("User-Agent", "kunai-desktop")
	rec := httptest.NewRecorder()
	f.srv.handleSetAccount(rec, req)
	return rec
}

// The bug: switching accounts while the agent was working respawned the CLI
// under it, killing the command it was running and the reply with it. A
// switch asked for mid-turn now waits, says where it is going, and happens
// once the session is idle. Asking for the account it is on takes it back.
func TestSwitchMidTurnWaitsForTheTurn(t *testing.T) {
	f := newMoveFixture(t)
	bin := signedInCLI(t)
	for i := range f.srv.clis {
		f.srv.clis[i].Bin = bin
	}
	sess, _ := f.srv.mgr.Get(f.id)
	if err := sess.Prompt("work on something", nil, nil); err != nil {
		t.Fatal(err)
	}
	if !sess.Busy() {
		t.Fatal("test setup: the session is not mid-turn")
	}

	rec := switchTo(t, f, "B")
	if rec.Code != http.StatusAccepted {
		t.Fatalf("status %d (%s), want 202: the move must wait", rec.Code, rec.Body)
	}
	if !strings.Contains(rec.Body.String(), `"pending_cli":"B"`) {
		t.Errorf("the answer does not say where it is going: %s", rec.Body)
	}
	if on := f.on(t); on != "A" {
		t.Fatalf("moved to %q mid-turn", on)
	}
	// Still mid-turn at turn end (a queued prompt took over): keep waiting.
	if f.srv.runPendingMove(sess) {
		t.Fatal("moved while the session was still busy")
	}
	if sess.PendingAccount() != "B" {
		t.Fatal("the waiting move was lost")
	}

	// Asking for the account it is on withdraws the wait.
	if rec := switchTo(t, f, "A"); rec.Code != http.StatusOK {
		t.Fatalf("withdraw: %d %s", rec.Code, rec.Body)
	}
	if sess.PendingAccount() != "" || f.srv.runPendingMove(sess) {
		t.Fatal("a withdrawn move still ran")
	}

	// Ask again, then let the turn end: the move happens.
	if rec := switchTo(t, f, "C"); rec.Code != http.StatusAccepted {
		t.Fatalf("second ask: %d %s", rec.Code, rec.Body)
	}
	_ = sess.Interrupt()
	if !f.srv.runPendingMove(sess) {
		t.Fatal("the waiting move did not run once the session was idle")
	}
	if on := f.on(t); on != "C" {
		t.Fatalf("ended on %q, want C", on)
	}
	if moved, _ := f.srv.mgr.Get(f.id); moved.PendingAccount() != "" {
		t.Error("the new session still claims a move is waiting")
	}
}

// An idle session moves at once, as it always did.
func TestSwitchWhileIdleMovesAtOnce(t *testing.T) {
	f := newMoveFixture(t)
	bin := signedInCLI(t)
	for i := range f.srv.clis {
		f.srv.clis[i].Bin = bin
	}
	done := make(chan *httptest.ResponseRecorder, 1)
	go func() { done <- switchTo(t, f, "B") }()
	select {
	case rec := <-done:
		if rec.Code != http.StatusOK {
			t.Fatalf("status %d (%s)", rec.Code, rec.Body)
		}
	case <-time.After(30 * time.Second):
		t.Fatal("the switch never answered")
	}
	if on := f.on(t); on != "B" {
		t.Fatalf("on %q, want B", on)
	}
}

func TestRequesterNamesTheApp(t *testing.T) {
	for ua, want := range map[string]string{
		"kunai-desktop/0.4":       "the desktop app at 10.0.0.5",
		"Mozilla/5.0 (Macintosh)": "a browser at 10.0.0.5",
		"":                        "an unnamed client at 10.0.0.5",
	} {
		r := httptest.NewRequest(http.MethodPost, "/", nil)
		r.RemoteAddr = "10.0.0.5:5555"
		r.Header.Set("User-Agent", ua)
		if got := requester(r); got != want {
			t.Errorf("%q -> %q, want %q", ua, got, want)
		}
	}
}
