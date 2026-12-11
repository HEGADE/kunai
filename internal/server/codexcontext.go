package server

// Native Codex capacity comes from the same cached catalog as the request guard.
// Discovery happens at launch boundaries, never inside collectStats or a profile
// lookup. Only child processes receive the context/compaction declarations.

import (
	"context"
	"maps"
	"strconv"

	"github.com/hegade/kunai/internal/cliproxy/codex"
)

type providerContextWindow struct {
	Model  string `json:"model"`
	Window int    `json:"window"`
}

// cachedProxy is the Codex proxy serving the login on disk now, or nil when
// there is none. Building it reads no network, so stats may call this.
func (m *nativeCodexManager) cachedProxy() *codex.Proxy {
	if m == nil {
		return nil
	}
	if _, ok := m.current(); !ok {
		return nil
	}
	m.mu.Lock()
	defer m.mu.Unlock()
	px, _ := m.impl.(*codex.Proxy)
	return px
}

// Process-wide declarations must be safe even when a background call chooses a
// smaller model from another slot. The proxy still guards each requested model.
func codexProfileLimits(proxy *codex.Proxy, env map[string]string) codex.ContextLimits {
	var limits codex.ContextLimits
	for _, key := range providerSlotEnv {
		model := env[key]
		l := proxy.ContextLimits(model)
		if limits.Window == 0 || l.Window < limits.Window {
			limits.Window = l.Window
		}
		if limits.InputBudget == 0 || l.InputBudget < limits.InputBudget {
			limits.InputBudget = l.InputBudget
		}
	}
	return limits
}

func (s *Server) prepareCodexProfile(ctx context.Context, prof CLIProfile) CLIProfile {
	proxy := s.nativeCodex.cachedProxy()
	// A profile with no base URL is a Claude account, never Codex. Without
	// this, a proxy that exists but has no port yet reports "" too, the two
	// matched, and the nil Env of a plain Claude profile was written to: every
	// session create panicked on a machine that also had a Codex login.
	base := prof.Env["ANTHROPIC_BASE_URL"]
	if proxy == nil || base == "" || base != s.nativeCodex.BaseURL() {
		return prof
	}
	proxy.RefreshModels(ctx)
	limits := codexProfileLimits(proxy, prof.Env)
	if limits.Window <= 0 || limits.InputBudget <= 0 {
		return prof
	}
	prof.Env = maps.Clone(prof.Env)
	prof.Env["CLAUDE_CODE_MAX_CONTEXT_TOKENS"] = strconv.Itoa(limits.Window)
	prof.Env["CLAUDE_CODE_AUTO_COMPACT_WINDOW"] = strconv.Itoa(limits.InputBudget)
	return prof
}

// A saved loop can carry yesterday's ephemeral native port. Refresh only the
// managed endpoint and window values, keeping its account and model-slot mapping.
func (s *Server) prepareLoopCodexEnv(ctx context.Context, name string, env map[string]string) map[string]string {
	p := s.providerNamed(name)
	if p == nil || !isCodexModel(providerDisplayModel(*p)) || !baseURLIsLocalOrEmpty(p.BaseURL) || s.nativeCodex == nil {
		return env
	}
	current := s.providerProfile(*p)
	if current.Env["ANTHROPIC_BASE_URL"] != s.nativeCodex.BaseURL() || s.nativeCodex.cachedProxy() == nil {
		return env
	}
	fresh := maps.Clone(env)
	if fresh == nil {
		fresh = map[string]string{}
	}
	for _, key := range []string{"ANTHROPIC_BASE_URL", "ANTHROPIC_AUTH_TOKEN"} {
		fresh[key] = current.Env[key]
	}
	return s.prepareCodexProfile(ctx, CLIProfile{Env: fresh}).Env
}

// providerContext reads cached state only. External gateways and sidecar routes
// must not inherit capabilities belonging to this machine's native account.
func (s *Server) providerContext(p Provider) (providerContextWindow, bool) {
	proxy := s.nativeCodex.cachedProxy()
	if proxy == nil || !isCodexModel(providerDisplayModel(p)) || !baseURLIsLocalOrEmpty(p.BaseURL) {
		return providerContextWindow{}, false
	}
	limits := codexProfileLimits(proxy, p.profile("").Env)
	return providerContextWindow{Model: providerDisplayModel(p), Window: limits.Window}, limits.Window > 0
}
