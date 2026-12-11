package session

import (
	"encoding/json"
	"strings"
)

// A signed-out account answers the first prompt with the CLI's own line,
// "Not logged in · Please run /login", sent as an ordinary assistant message.
// On screen that reads as the model's reply, and /login is a command that
// means nothing in kunai. So the frame is recognised and replaced by an error
// in kunai's words that names where the fix is.
//
// The match is on the frame's own markers, never on the words: the CLI stamps
// a message it made up itself with is_api_error_message, and a refused login
// with error "authentication_failed" (verified against CLI 2.1.345, which also
// sets api_error "no_credential" and model "<synthetic>"). A model that merely
// SAYS "not logged in" carries neither, so a real reply is never rewritten.

// signedOutFrame reports whether a raw assistant frame is the CLI saying the
// account has no usable login.
func signedOutFrame(raw []byte) bool {
	var f struct {
		Error             string `json:"error"`
		IsAPIErrorMessage bool   `json:"is_api_error_message"`
	}
	return json.Unmarshal(raw, &f) == nil && f.IsAPIErrorMessage && f.Error == "authentication_failed"
}

// signedOutApplies is whether this session's login is a Claude account kunai
// can send somebody to: a provider (a base URL in the env) authenticates with
// its own key, and its refusals are handled in authfail.go.
func signedOutApplies(env map[string]string) bool {
	return strings.TrimSpace(env["ANTHROPIC_BASE_URL"]) == ""
}

// signedOutMessage is the sentence a client shows in place of the CLI's.
func signedOutMessage(account string) string {
	who := "This account"
	if a := strings.TrimSpace(account); a != "" && !strings.EqualFold(a, "claude") {
		who = "The " + a + " account"
	}
	return who + " is signed out. Sign in from Settings > Accounts."
}
