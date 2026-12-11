package session

import (
	"encoding/json"
	"strings"
	"testing"

	"github.com/hegade/kunai/internal/claude"
)

// The frame a signed-out CLI answers a prompt with, as 2.1.345 emits it on
// stream-json (usage and the empty fields trimmed).
const signedOutRaw = `{"type":"assistant","message":{"id":"2549dbb7","model":"<synthetic>","role":"assistant","stop_reason":"stop_sequence","type":"message","content":[{"type":"text","text":"Not logged in · Please run /login"}]},"parent_tool_use_id":null,"session_id":"s","uuid":"u","error":"authentication_failed","is_api_error_message":true,"api_error":"no_credential"}`

// The same words from the model itself: a reply, with none of the markers.
const sayingItRaw = `{"type":"assistant","message":{"id":"msg_1","model":"claude-opus-5-5","role":"assistant","type":"message","content":[{"type":"text","text":"Not logged in · Please run /login"}]},"parent_tool_use_id":null,"session_id":"s","uuid":"u"}`

func assistantEvent(t *testing.T, raw string) claude.Event {
	t.Helper()
	var env struct {
		Message claude.AssistantMessage `json:"message"`
	}
	if err := json.Unmarshal([]byte(raw), &env); err != nil {
		t.Fatal(err)
	}
	return claude.Event{Kind: claude.EventAssistant, Assistant: &env.Message, Raw: json.RawMessage(raw)}
}

func TestSignedOutFrameMatchesOnlyTheCLIsOwnMarkers(t *testing.T) {
	if !signedOutFrame([]byte(signedOutRaw)) {
		t.Fatal("the CLI's signed-out frame was not recognised")
	}
	for name, raw := range map[string]string{
		"a reply that says the words": sayingItRaw,
		"another api error":           strings.Replace(signedOutRaw, `"authentication_failed"`, `"rate_limit"`, 1),
		"authentication_failed alone": strings.Replace(signedOutRaw, `"is_api_error_message":true`, `"is_api_error_message":false`, 1),
		"not json":                    `Not logged in · Please run /login`,
	} {
		if signedOutFrame([]byte(raw)) {
			t.Errorf("%s: rewritten, but it is not the CLI's signed-out frame", name)
		}
	}
}

func TestSignedOutMessageNamesTheAccountAndTheFix(t *testing.T) {
	if got := signedOutMessage("Claude"); got != "This account is signed out. Sign in from Settings > Accounts." {
		t.Errorf("default account: %q", got)
	}
	if got := signedOutMessage("work"); got != "The work account is signed out. Sign in from Settings > Accounts." {
		t.Errorf("named account: %q", got)
	}
}

// End to end through the session: the CLI's line never reaches a client as a
// reply; an error in kunai's words, pointing at Accounts, does.
func TestSignedOutReplyBecomesAnErrorWithTheFix(t *testing.T) {
	f := newFakeDriver()
	s := newSession("s1", "/tmp/p", "", f)
	defer s.Close()
	_, _, sub := s.Attach(0)
	if err := s.Prompt("hello", nil, nil); err != nil {
		t.Fatal(err)
	}
	drain(t, sub, 2) // user, state(running)

	f.events <- assistantEvent(t, signedOutRaw)
	got := drain(t, sub, 1)[0]
	if got.T != EvError || got.Fix != "accounts" || !strings.Contains(got.Message, "Settings > Accounts") {
		t.Fatalf("want an error pointing at Accounts, got %+v", got)
	}

	// A real reply with the same words is left alone.
	f.events <- assistantEvent(t, sayingItRaw)
	if got := drain(t, sub, 1)[0]; got.T != EvAssistant {
		t.Fatalf("a model reply was rewritten: %+v", got)
	}
}

// A provider authenticates with its own key; its refusals are authfail.go's.
func TestSignedOutIsLeftAloneForAProvider(t *testing.T) {
	f := newFakeDriver()
	s := newSession("s1", "/tmp/p", "", f)
	defer s.Close()
	s.cliEnv = map[string]string{"ANTHROPIC_BASE_URL": "https://api.z.ai/api/anthropic"}
	_, _, sub := s.Attach(0)
	if err := s.Prompt("hello", nil, nil); err != nil {
		t.Fatal(err)
	}
	drain(t, sub, 2)
	f.events <- assistantEvent(t, signedOutRaw)
	if got := drain(t, sub, 1)[0]; got.T != EvAssistant {
		t.Fatalf("a provider's frame was rewritten: %+v", got)
	}
}
