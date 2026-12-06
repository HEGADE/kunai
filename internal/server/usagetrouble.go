package server

// Why a quota could not be read, said three ways.
//
// The handler used to answer a failed read with whatever string the failure
// happened to carry, and the dashboard printed it as the account's state. So a
// signed-out Claude account read "no usage in CLI output" (the parser's own
// phrase, which says nothing about the account), and a dead Grok login printed
// the whole token-refresh error, as wide as the card. A person looking at a
// quota wants to know what state the account is in and what to do about it;
// the precise reason is for when that is not enough. So each failure is now
// classified once, here, into:
//
//   - status: two words for the row ("Signed out"),
//   - fix:    what to do, short enough to sit beside it,
//   - detail: the precise reason, for a hover and the log,
//
// and `unavailable`, which older clients print as-is, is a sentence built from
// the first two rather than the raw error.

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"os/exec"
	"strings"
	"time"
)

// usageTrouble is one classified failure.
type usageTrouble struct {
	Status string
	Fix    string
	Detail string
	// Say overrides the sentence older clients print, where neither the fix
	// nor the detail reads well on its own.
	Say string
	// Settled means the state will not change by asking again soon (signed
	// out, an API key), so the answer is held as long as a good one.
	Settled bool
}

// usageTroubleErr carries a classified failure through the usage cache.
type usageTroubleErr struct{ t usageTrouble }

func (e *usageTroubleErr) Error() string { return e.t.Detail }

// sentence is the one-line form for a client that shows only `unavailable`.
func (t usageTrouble) sentence() string {
	switch {
	case t.Say != "":
		return t.Say
	case t.Fix != "":
		return t.Status + ": " + t.Fix
	case t.Detail != "":
		return t.Detail
	}
	return t.Status
}

// body is the JSON the handler sends for an account with no numbers.
func (t usageTrouble) body(cli string) map[string]any {
	b := map[string]any{"unavailable": t.sentence(), "status": t.Status, "cli": cli}
	if t.Fix != "" {
		b["fix"] = t.Fix
	}
	if t.Detail != "" && t.Detail != t.sentence() {
		b["detail"] = t.Detail
	}
	return b
}

// Statuses a client may show. Kept to a handful so a row reads the same way
// whichever provider it is.
const (
	troubleSignedOut  = "Signed out"
	troubleAPIKey     = "API key"
	troubleUnreadable = "Unreadable"
	troubleNoCLI      = "CLI missing"
	troubleTimedOut   = "Timed out"
	troubleFailed     = "Unavailable"
	troubleNoQuota    = "No quota published"
)

// hostLabel names this machine the way the app does, so a fix read from
// another machine ("no Grok login on linux") says which machine it means.
func hostLabel() string {
	h, _ := os.Hostname()
	if i := strings.IndexByte(h, '.'); i > 0 {
		h = h[:i]
	}
	if h == "" {
		return "this machine"
	}
	return h
}

// usageAuth asks the CLI who it is signed in as: whether it is signed in at
// all, how (claude.ai or an API key), and the CLI's own complaint when it
// cannot say. A var so a test answers instead of a real CLI.
var usageAuth = func(ctx context.Context, p CLIProfile) (loggedIn bool, method, why string) {
	ctx, cancel := context.WithTimeout(ctx, 15*time.Second)
	defer cancel()
	cmd := exec.CommandContext(ctx, p.Bin, "auth", "status", "--json")
	cmd.Env = accountAuthEnv(p)
	var errb bytes.Buffer
	cmd.Stderr = &errb
	out, err := cmd.Output()
	// A signed-out account answers with its JSON AND exit status 1 (CLI
	// 2.1.325), so the answer is read before the exit status is.
	var st struct {
		LoggedIn   *bool  `json:"loggedIn"`
		AuthMethod string `json:"authMethod"`
	}
	if json.Unmarshal(out, &st) == nil && st.LoggedIn != nil {
		return *st.LoggedIn, st.AuthMethod, ""
	}
	if err != nil {
		if d := strings.TrimSpace(errb.String()); d != "" {
			return false, "", firstLine(d)
		}
		return false, "", err.Error()
	}
	return false, "", "could not read the CLI's auth status"
}

// claudeTrouble explains a `/usage` run that produced no quota lines, or did
// not run at all. The prose alone cannot tell a signed-out account from an API
// key (both print the CLI's cost summary instead), so it asks the CLI.
//
// Measured against CLI 2.1.325: a signed-out account's `/usage` exits 0 and
// prints only "Total cost: $0.0000 / Total duration ..." -- the parse found
// nothing and the dashboard said "no usage in CLI output", while
// `auth status --json` said plainly `"loggedIn": false`.
func claudeTrouble(ctx context.Context, p CLIProfile, out string, runErr error) usageTrouble {
	if runErr != nil && errors.Is(runErr, exec.ErrNotFound) {
		return usageTrouble{Status: troubleNoCLI, Fix: "install Claude Code on " + hostLabel(), Detail: runErr.Error(), Settled: true}
	}
	if runErr != nil && errors.Is(runErr, context.DeadlineExceeded) {
		return usageTrouble{Status: troubleTimedOut, Detail: "the CLI took longer than " + usageTimeout.String() + " to answer /usage"}
	}
	loggedIn, method, why := usageAuth(ctx, p)
	if why != "" {
		// The CLI could not say who it is signed in as (a locked keychain, a
		// timeout). That is not "signed out", and claiming it would send
		// somebody to sign in to an account that is fine.
		detail := why
		if runErr != nil {
			detail = runFailure(runErr) + "; auth status: " + why
		}
		return usageTrouble{Status: troubleFailed, Detail: detail}
	}
	if !loggedIn {
		return usageTrouble{Status: troubleSignedOut, Fix: "sign in again from Accounts", Detail: "the CLI reports this account is not signed in", Settled: true}
	}
	if strings.Contains(strings.ToLower(method), "api") {
		return usageTrouble{Status: troubleAPIKey, Detail: "this account is billed per token through an API key, so it has no quota windows", Settled: true}
	}
	if runErr != nil {
		return usageTrouble{Status: troubleFailed, Detail: runFailure(runErr)}
	}
	first := firstLine(strings.TrimSpace(out))
	if len(first) > 120 {
		first = first[:120]
	}
	return usageTrouble{
		Status: troubleUnreadable,
		Say:    "the CLI answered /usage in a form kunai does not read",
		Detail: fmt.Sprintf("no quota lines in the CLI's /usage reply (it began %q)", first),
	}
}

// runFailure is the CLI's own complaint when it exited badly, which is what
// says why (a locked keychain, a refused login) where "exit status 1" does not.
func runFailure(err error) string {
	var ee *exec.ExitError
	if errors.As(err, &ee) {
		if d := strings.TrimSpace(string(ee.Stderr)); d != "" {
			return firstLine(d)
		}
	}
	return err.Error()
}

// troubleOf turns whatever the usage cache returned into a classified failure.
func troubleOf(err error) usageTrouble {
	var te *usageTroubleErr
	if errors.As(err, &te) {
		return te.t
	}
	if err == nil {
		return usageTrouble{Status: troubleFailed, Detail: "no usage reported"}
	}
	return usageTrouble{Status: troubleFailed, Detail: err.Error()}
}

// providerTrouble classifies a Codex or Grok quota that could not be read.
// signedOut comes from the cache, which saw the error itself; fix is how this
// provider is signed into again.
func providerTrouble(reason string, signedOut bool, fix string) usageTrouble {
	if signedOut {
		// The login errors end in their own "-- sign in again to Grok ...";
		// the fix says that already, so the detail keeps only the cause.
		if i := strings.Index(reason, " -- "); i > 0 {
			reason = reason[:i]
		}
		return usageTrouble{Status: troubleSignedOut, Fix: fix, Detail: reason}
	}
	return usageTrouble{Status: troubleFailed, Detail: reason}
}
