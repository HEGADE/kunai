package session

import (
	"encoding/json"
	"fmt"
	"net/url"
	"strings"
)

// A refused credential has to reach the person, and on an endpoint that is not
// ours it has to end the turn.
//
// When a model call fails the CLI retries it, up to ten times with a backoff
// that reaches half a minute, and says so only in a system `api_retry` frame
// the driver used to drop. It retries a 401 too. Against Anthropic that can be
// worth it, since the CLI refreshes its own login between attempts; against a
// provider reached with a pasted API key (GLM on z.ai) a refused key is final,
// so the turn sat on "Thinking" for four minutes with nothing on screen while
// the CLI re-sent the same bad key. Measured against z.ai with a placeholder
// key: eight refusals before the turn was stopped by hand.
//
// So the first auth refusal in a turn is reported to every attached client,
// whatever the endpoint, and when the session talks to an endpoint kunai does
// not run itself, the turn is stopped as well: nothing a retry can do will make
// the key right, and every retry is another refused request on the owner's
// account.

// apiRetry is the CLI's stream-json report of a failed model call it is about
// to retry.
type apiRetry struct {
	Subtype     string          `json:"subtype"`
	Attempt     int             `json:"attempt"`
	MaxRetries  int             `json:"max_retries"`
	ErrorStatus *int            `json:"error_status"`
	Error       json.RawMessage `json:"error"`
}

// parseAuthRefusal reads a system frame and reports whether it is a retry of a
// call the endpoint refused for its credentials, with the endpoint's status and
// what it said when the frame carries it.
func parseAuthRefusal(raw []byte) (status int, detail string, ok bool) {
	var r apiRetry
	if json.Unmarshal(raw, &r) != nil || r.Subtype != "api_retry" || r.ErrorStatus == nil {
		return 0, "", false
	}
	if *r.ErrorStatus != 401 && *r.ErrorStatus != 403 {
		return 0, "", false
	}
	var s string
	if json.Unmarshal(r.Error, &s) != nil {
		s = ""
	}
	return *r.ErrorStatus, strings.TrimSpace(s), true
}

// externalEndpoint reports whether a session's env points the CLI at a model
// endpoint kunai does not run: a base URL on a host that is not this machine.
// kunai's own proxies listen on loopback and already answer an auth failure
// with a final 400 rather than a 401, so they never reach the retry path.
func externalEndpoint(env map[string]string) bool {
	raw := strings.TrimSpace(env["ANTHROPIC_BASE_URL"])
	if raw == "" {
		return false
	}
	u, err := url.Parse(raw)
	if err != nil {
		return false
	}
	switch u.Hostname() {
	case "", "127.0.0.1", "localhost", "::1":
		return false
	}
	return true
}

// authRefusalMessage is the sentence a client shows.
func authRefusalMessage(account string, status int, detail string, external bool) string {
	who := "The model endpoint"
	if account != "" {
		who = account
	}
	msg := fmt.Sprintf("%s refused the credentials (%d)", who, status)
	if detail != "" {
		msg += ": " + detail
	}
	if external {
		return msg + ". The turn was stopped; check the API key in Settings > Providers."
	}
	return msg + ". The CLI is retrying."
}

// onSystem handles the system frames the driver passes through as-is.
func (s *Session) onSystem(raw []byte) {
	status, detail, ok := parseAuthRefusal(raw)
	if !ok {
		return
	}
	s.mu.Lock()
	if s.authReported {
		s.mu.Unlock()
		return
	}
	s.authReported = true
	account, external := s.cliName, externalEndpoint(s.cliEnv)
	s.mu.Unlock()
	s.broadcast(AppEvent{T: EvError, Message: authRefusalMessage(account, status, detail, external)})
	if external {
		// Not inline: this runs on the driver's event pump, and stopping the
		// turn talks to that same driver.
		go s.interrupt("the provider refused the API key")
	}
}
