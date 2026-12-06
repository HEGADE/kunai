package server

// Refusing a switch onto a provider whose login is dead, before the session is
// touched.
//
// A Claude account is checked before a switch (authOK): the move closes the
// running process first, so a switch to a signed-out account would only fail
// afterwards. A provider had no such check, and its failure was worse because
// it was quiet. Measured on a machine whose Grok refresh token had been revoked:
// the switch answered 200 in 27ms, the pill named Grok, and the first prompt
// sent there came back eight seconds later as "API Error: 400 grok auth: grok
// login could not be refreshed". The session had moved onto a provider that
// could not answer, the only sign was a reply that read like a model error, and
// getting back meant a second switch, which re-reads the whole conversation
// again. So the native proxies' own token code is asked first, the same code a
// turn would use (it refreshes an expired token, and persists a rotated one),
// and a login it reports dead refuses the switch while the session is still
// running where it was.
//
// Only a login that is DEAD refuses. A network blip, or a provider served by
// the sidecar or its own endpoint, lets the switch go ahead: refusing then
// would send somebody to sign in to a login that is fine.

import (
	"context"
	"time"

	"github.com/hegade/kunai/internal/cliproxy/codex"
	"github.com/hegade/kunai/internal/cliproxy/grok"
)

// providerTokens are the native proxies' token calls, vars so a test answers
// instead of a real login.
var (
	grokTokenAt  = func(ctx context.Context, path string) error { _, err := grok.Token(ctx, path); return err }
	codexTokenAt = func(ctx context.Context, path string, owns bool) error {
		_, _, err := codex.Credentials(ctx, path, owns)
		return err
	}
)

// providerLoginRefusal is the sentence to refuse a switch onto provider name
// with, or "" to let it go ahead.
func (s *Server) providerLoginRefusal(ctx context.Context, name string) string {
	ctx, cancel := context.WithTimeout(ctx, 15*time.Second)
	defer cancel()
	switch {
	case s.providerUsesNativeGrok(name):
		path, _ := s.nativeGrok.tokenPath()
		if err := grokTokenAt(ctx, path); grokSignedOut(err) {
			return "The " + name + " login on " + hostLabel() + " has expired, so this session stays where it is. Run `grok` on " + hostLabel() + " to sign in again, then retry."
		}
	case s.providerUsesNative(name):
		path, owns, _ := s.nativeCodex.codexTokenPath()
		if err := codexTokenAt(ctx, path, owns); codexSignedOut(err) {
			return "The " + name + " login on " + hostLabel() + " has expired, so this session stays where it is. Sign in to Codex again in Settings → Providers, then retry."
		}
	}
	return ""
}
