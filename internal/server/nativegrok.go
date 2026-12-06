package server

// A Grok provider: kunai's own translating proxy (internal/cliproxy/grok, which
// reuses the Codex translator since xAI speaks the same Responses format) on a
// loopback port, and kunai's own sign-in (xAI's device flow).

import (
	"context"
	"fmt"
	"net/http"
	"strings"
	"sync"
	"time"

	"github.com/hegade/kunai/internal/cliproxy/grok"
)

type nativeGrokManager struct {
	localProxy
	dataDir string
}

func newNativeGrokManager(dataDir string) *nativeGrokManager {
	m := &nativeGrokManager{dataDir: dataDir}
	m.find = func() (string, bool, bool) {
		p, ok := grokLoginFile(dataDir)
		return p, false, ok
	}
	m.build = func(path string, _ bool) (http.Handler, any) {
		p := grok.NewProxy(path)
		return p.Handler(), p
	}
	m.signIn = "There is no Grok login on " + hostLabel() + ". Sign in to Grok in Settings, Providers, then send again."
	return m
}

// tokenPath is the login this machine's Grok provider runs on.
func (m *nativeGrokManager) tokenPath() (string, bool) {
	if m == nil {
		return grokLoginFile("")
	}
	return grokLoginFile(m.dataDir)
}

func (m *nativeGrokManager) start(ctx context.Context) error { return m.localProxy.start(ctx, "grok") }

// freeQuotaUsage returns the free-tier token quota the proxy captured from a
// 429, as a Usage window, or nil if none was seen (or it is too stale to
// trust). It is the only source of the free tier's 1M/24h limit; a paid
// account reads the billing endpoint instead.
func (m *nativeGrokManager) freeQuotaUsage() *Usage {
	m.mu.Lock()
	p, _ := m.impl.(*grok.Proxy)
	m.mu.Unlock()
	if p == nil {
		return nil
	}
	used, limit, at, ok := p.FreeQuota()
	if !ok || limit <= 0 || time.Since(at) > 24*time.Hour {
		return nil
	}
	pct := float64(used) / float64(limit) * 100
	if pct > 100 {
		pct = 100
	}
	// A 24h rolling window is a short window, so the session row. The 429 gives
	// no precise reset time, so ResetsAt stays 0.
	return &Usage{Session: &UsageWindow{Percent: pct, WindowSecs: 24 * 60 * 60}, FetchedAt: at.Unix()}
}

// isGrokModel reports whether a provider's model is a Grok one.
func isGrokModel(model string) bool {
	return strings.HasPrefix(strings.ToLower(model), "grok")
}

// --- sign-in ------------------------------------------------------------------

// grokLoginManager runs Grok sign-ins, writing the login where grokLoginFile
// looks first.
type grokLoginManager struct {
	authDir string
	mu      sync.Mutex
	flows   map[string]*grok.LoginFlow
}

func newGrokLoginManager(dataDir string) *grokLoginManager {
	return &grokLoginManager{authDir: providerAuthDir(dataDir), flows: map[string]*grok.LoginFlow{}}
}

// startLogin is a var so a test can stand in for xAI.
var startGrokLogin = grok.StartLogin

func (lm *grokLoginManager) start() (id string, f *grok.LoginFlow, err error) {
	f, err = startGrokLogin(lm.authDir)
	if err != nil {
		return "", nil, err
	}
	id = randID()
	lm.mu.Lock()
	lm.flows[id] = f
	lm.mu.Unlock()
	// A device code lasts minutes; an abandoned one is dropped once it ends, so
	// the map cannot grow with sign-ins nobody finished.
	go func() {
		_ = f.Wait(context.Background())
		time.Sleep(time.Minute) // long enough for a status poll to read the outcome
		lm.forget(id)
	}()
	return id, f, nil
}

// finish waits for the approval. There is no code to deliver: xAI hears it
// from the browser directly.
func (lm *grokLoginManager) finish(id string) error {
	f := lm.get(id)
	if f == nil {
		return fmt.Errorf("this sign-in expired; start it again")
	}
	ctx, cancel := context.WithTimeout(context.Background(), 60*time.Second)
	defer cancel()
	return f.Wait(ctx)
}

func (lm *grokLoginManager) status(id string) (bool, error) {
	f := lm.get(id)
	if f == nil {
		return true, nil
	}
	return f.Status()
}

func (lm *grokLoginManager) cancel(id string) {
	if f := lm.get(id); f != nil {
		f.Cancel()
	}
	lm.forget(id)
}

func (lm *grokLoginManager) get(id string) *grok.LoginFlow {
	lm.mu.Lock()
	defer lm.mu.Unlock()
	return lm.flows[id]
}

func (lm *grokLoginManager) forget(id string) {
	lm.mu.Lock()
	delete(lm.flows, id)
	lm.mu.Unlock()
}
