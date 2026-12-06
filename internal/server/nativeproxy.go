package server

// The local endpoint a provider session talks to. kunai keeps driving `claude`;
// a provider only changes where `claude` sends its model calls, and this is
// that place: a localhost port in this process that translates the Anthropic
// Messages API to the provider's own (internal/cliproxy/codex, .../grok).
//
// The login is looked up on EVERY request rather than once at start, for two
// reasons that both used to bite. Signing in after kunai started (from the app,
// or with the provider's own CLI) must work without a restart, and the proxy
// used to keep the file it found first for the life of the process. And a
// provider with no login at all must answer at once with what to do about it,
// as a non-retryable 400, because `claude` retries anything else for minutes
// while the screen says "Thinking". The lookup is a glob and a stat, nothing
// next to a model call.

import (
	"context"
	"log"
	"net"
	"net/http"
	"strconv"
	"sync"
	"time"

	"github.com/hegade/kunai/internal/cliproxy/codex"
)

// localProxy serves one provider family on a loopback port.
type localProxy struct {
	// find locates the login; ok is false when there is none.
	find func() (path string, owns, ok bool)
	// build makes the translating handler for a login.
	build func(path string, owns bool) (http.Handler, any)
	// signIn is the sentence a request gets when there is no login.
	signIn string

	mu      sync.Mutex
	port    int
	started bool
	path    string
	handler http.Handler
	impl    any // what build returned beside the handler (the Grok proxy keeps its quota)
}

// BaseURL is what a provider's ANTHROPIC_BASE_URL is set to, "" until started.
func (p *localProxy) BaseURL() string {
	p.mu.Lock()
	defer p.mu.Unlock()
	if p.port == 0 {
		return ""
	}
	return "http://127.0.0.1:" + strconv.Itoa(p.port)
}

// APIKey is a placeholder: the proxy authenticates upstream itself, but
// `claude` insists on a non-empty ANTHROPIC_AUTH_TOKEN.
func (p *localProxy) APIKey() string { return "kunai-native" }

// signedIn reports whether there is a login to serve with.
func (p *localProxy) signedIn() bool {
	_, _, ok := p.find()
	return ok
}

// current is the handler for the login on disk now, rebuilt when that changed.
func (p *localProxy) current() (http.Handler, bool) {
	path, owns, ok := p.find()
	if !ok {
		return nil, false
	}
	p.mu.Lock()
	defer p.mu.Unlock()
	if p.handler == nil || p.path != path {
		p.handler, p.impl = p.build(path, owns)
		p.path = path
	}
	return p.handler, true
}

func (p *localProxy) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	h, ok := p.current()
	if ok {
		h.ServeHTTP(w, r)
		return
	}
	if r.URL.Path == "/v1/models" {
		w.Header().Set("Content-Type", "application/json")
		_, _ = w.Write([]byte(`{"object":"list","data":[]}`))
		return
	}
	codex.WriteAnthropicError(w, http.StatusBadRequest, "invalid_request_error", p.signIn)
}

// start binds the port and serves until ctx ends. Idempotent, and it needs no
// login: a request made without one is answered with how to sign in.
func (p *localProxy) start(ctx context.Context, name string) error {
	p.mu.Lock()
	if p.started {
		p.mu.Unlock()
		return nil
	}
	ln, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		p.mu.Unlock()
		return err
	}
	srv := &http.Server{Handler: p, ReadHeaderTimeout: 30 * time.Second}
	p.port = ln.Addr().(*net.TCPAddr).Port
	p.started = true
	p.mu.Unlock()
	go func() {
		if err := srv.Serve(ln); err != nil && err != http.ErrServerClosed {
			log.Printf("%s proxy: %v", name, err)
		}
	}()
	go func() {
		<-ctx.Done()
		shut, cancel := context.WithTimeout(context.Background(), 3*time.Second)
		defer cancel()
		_ = srv.Shutdown(shut)
	}()
	return nil
}
