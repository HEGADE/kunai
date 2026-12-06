package server

// A Codex provider: kunai's own translating proxy (internal/cliproxy/codex) on
// a loopback port, and kunai's own sign-in (PKCE against auth.openai.com).

import (
	"context"
	"fmt"
	"net/http"
	"sync"
	"time"

	"github.com/hegade/kunai/internal/cliproxy/codex"
)

type nativeCodexManager struct {
	localProxy
	dataDir string
}

func newNativeCodexManager(dataDir string) *nativeCodexManager {
	m := &nativeCodexManager{dataDir: dataDir}
	m.find = func() (string, bool, bool) { return codexLoginFile(dataDir) }
	m.build = func(path string, owns bool) (http.Handler, any) {
		p := codex.NewProxy(path, owns)
		return p.Handler(), p
	}
	m.signIn = "There is no Codex login on " + hostLabel() + ". Sign in to Codex in Settings, Providers, then send again."
	return m
}

// codexTokenPath is the login this machine's Codex provider runs on.
func (m *nativeCodexManager) codexTokenPath() (path string, owns bool, ok bool) {
	return codexLoginFile(m.dataDir)
}

func (m *nativeCodexManager) start(ctx context.Context) error {
	return m.localProxy.start(ctx, "codex")
}

// --- sign-in ------------------------------------------------------------------

// nativeCodexLoginManager runs Codex sign-ins, writing the login where
// codexLoginFile looks first.
type nativeCodexLoginManager struct {
	authDir string
	mu      sync.Mutex
	flows   map[string]*codex.LoginFlow
}

func newNativeCodexLoginManager(dataDir string) *nativeCodexLoginManager {
	return &nativeCodexLoginManager{authDir: providerAuthDir(dataDir), flows: map[string]*codex.LoginFlow{}}
}

func (lm *nativeCodexLoginManager) start() (id, authURL string, err error) {
	// Only one Codex sign-in runs at a time (you are adding one account), and an
	// abandoned flow holds the localhost:1455 callback, so reclaim it: cancel any
	// prior flow before starting a new one, freeing the port to rebind.
	lm.mu.Lock()
	prior := lm.flows
	lm.flows = map[string]*codex.LoginFlow{}
	lm.mu.Unlock()
	for _, f := range prior {
		f.Cancel()
	}
	f, url, err := codex.StartLogin(lm.authDir)
	if err != nil {
		return "", "", err
	}
	id = randID()
	lm.mu.Lock()
	lm.flows[id] = f
	lm.mu.Unlock()
	return id, url, nil
}

func (lm *nativeCodexLoginManager) finish(id, code string) error {
	lm.mu.Lock()
	f := lm.flows[id]
	lm.mu.Unlock()
	if f == nil {
		return fmt.Errorf("this sign-in expired; start it again")
	}
	ctx, cancel := context.WithTimeout(context.Background(), 60*time.Second)
	defer cancel()
	err := f.Finish(ctx, code)
	if err == nil {
		lm.forget(id)
	}
	return err
}

func (lm *nativeCodexLoginManager) status(id string) (bool, error) {
	lm.mu.Lock()
	f := lm.flows[id]
	lm.mu.Unlock()
	if f == nil {
		return true, nil
	}
	done, err := f.Status()
	if done {
		lm.forget(id)
	}
	return done, err
}

func (lm *nativeCodexLoginManager) cancel(id string) {
	lm.mu.Lock()
	f := lm.flows[id]
	delete(lm.flows, id)
	lm.mu.Unlock()
	if f != nil {
		f.Cancel()
	}
}

func (lm *nativeCodexLoginManager) forget(id string) {
	lm.mu.Lock()
	delete(lm.flows, id)
	lm.mu.Unlock()
}
