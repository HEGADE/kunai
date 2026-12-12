package server

import "testing"

// A message sent into a running turn is recorded as a queued_command
// attachment at the point the agent read it (CLI 2.1.345); a resumed session
// must show it there, as the live one did.
func TestSeedShowsAMessageSentMidTurn(t *testing.T) {
	data := []byte(`{"type":"user","message":{"role":"user","content":"long task"}}
{"type":"attachment","attachment":{"type":"queued_command","prompt":"also do this","commandMode":"prompt"}}
{"type":"attachment","attachment":{"type":"queued_command","prompt":"<task-notification>x</task-notification>","commandMode":"task-notification"}}
`)
	turns := parseSeedTurns(data)
	if len(turns) != 2 || turns[1].Role != "user" || turns[1].Text != "also do this" {
		t.Fatalf("want the mid-turn message seeded as a user turn, got %+v", turns)
	}
}
