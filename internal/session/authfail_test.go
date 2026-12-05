package session

import (
	"encoding/json"
	"strings"
	"testing"
	"time"

	"github.com/hegade/kunai/internal/claude"
)

// The frame the CLI writes when a model call is refused and will be retried,
// as 2.1.325 emits it.
func retryFrame(status int) claude.Event {
	raw := `{"type":"system","subtype":"api_retry","attempt":1,"max_retries":10,"retry_delay_ms":515,"error_status":` +
		itoa(status) + `,"error":"authentication_failed"}`
	return claude.Event{Kind: claude.EventSystem, Raw: json.RawMessage(raw)}
}

func itoa(n int) string { b, _ := json.Marshal(n); return string(b) }

func (f *fakeDriver) interrupts() int {
	f.mu.Lock()
	defer f.mu.Unlock()
	return f.interrupt
}

// An API key refused by an endpoint kunai does not run is said once and ends
// the turn: retrying the same key nine more times only spends the owner's
// account, and the turn otherwise sat on "Thinking" for four minutes.
func TestRefusedKeyOnExternalEndpointIsReportedAndStopsTheTurn(t *testing.T) {
	f := newFakeDriver()
	s := newSession("s1", "/tmp/p", "", f)
	defer s.Close()
	s.cliName = "GLM"
	s.cliEnv = map[string]string{"ANTHROPIC_BASE_URL": "https://api.z.ai/api/anthropic"}
	_, _, sub := s.Attach(0)
	if err := s.Prompt("hi", nil, nil); err != nil {
		t.Fatal(err)
	}
	drain(t, sub, 2) // user, state(running)

	f.events <- retryFrame(401)
	f.events <- retryFrame(401) // a second retry in the same turn says nothing new
	got := drain(t, sub, 1)
	if got[0].T != EvError || !strings.Contains(got[0].Message, "GLM refused the credentials (401)") ||
		!strings.Contains(got[0].Message, "Settings > Providers") {
		t.Fatalf("want one error naming the provider and where to fix it, got %+v", got[0])
	}
	deadline := time.Now().Add(2 * time.Second)
	for f.interrupts() == 0 && time.Now().Before(deadline) {
		time.Sleep(5 * time.Millisecond)
	}
	if f.interrupts() != 1 {
		t.Fatalf("interrupts = %d, want the turn stopped once", f.interrupts())
	}
}

// Against Anthropic or kunai's own loopback proxies the refusal is reported but
// the turn is left to the CLI, which may refresh its own login and succeed.
func TestRefusalOnOwnEndpointIsReportedNotStopped(t *testing.T) {
	for _, env := range []map[string]string{nil, {"ANTHROPIC_BASE_URL": "http://127.0.0.1:41234"}} {
		f := newFakeDriver()
		s := newSession("s1", "/tmp/p", "", f)
		s.cliEnv = env
		_, _, sub := s.Attach(0)
		if err := s.Prompt("hi", nil, nil); err != nil {
			t.Fatal(err)
		}
		drain(t, sub, 2)
		f.events <- retryFrame(403)
		if got := drain(t, sub, 1); got[0].T != EvError || !strings.Contains(got[0].Message, "retrying") {
			t.Fatalf("env %v: got %+v", env, got[0])
		}
		time.Sleep(50 * time.Millisecond)
		if n := f.interrupts(); n != 0 {
			t.Fatalf("env %v: interrupted %d times, want none", env, n)
		}
		s.Close()
	}
}

// Anything but an auth refusal (an overload, a 429) is the CLI's to retry and
// says nothing here.
func TestOtherRetriesAreLeftAlone(t *testing.T) {
	for _, raw := range []string{
		`{"type":"system","subtype":"api_retry","error_status":529,"error":"overloaded"}`,
		`{"type":"system","subtype":"api_retry","error_status":null,"error":"connection"}`,
		`{"type":"system","subtype":"hook_started"}`,
	} {
		if _, _, ok := parseAuthRefusal([]byte(raw)); ok {
			t.Errorf("%s read as an auth refusal", raw)
		}
	}
}
