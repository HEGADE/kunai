package codex

// models.go reads the Codex account's model catalog for two things: the picker's
// model ids, and each model's context capacity. The capacity matters because the
// proxy trims old turns to fit the model's window and the app's meter divides by
// it; a family constant made every model look like a 272k one. A default window
// and a larger supported maximum are kept apart, and a model the catalog does not
// describe keeps the conservative legacy budget rather than a guessed one.

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log"
	"net/http"
	"strings"
	"sync"
	"time"
)

// modelsClientVersion is the client_version sent to the codex backend's /models,
// which 400s without one. It is deliberately NOT the version in codexUserAgent.
// The backend reads it as a FILTER: it lists only the models whose
// minimal_client_version is at or below it. Pinned to the user agent's 0.135.0,
// every current model (gpt-6-sol needs 0.155.0, gpt-6.2-sol 0.166.0) was filtered
// out, the backend answered with nothing but the hidden auto-review model, and the
// picker silently showed the fallback below instead of what the account serves.
// The gate exists for the codex CLI's own client features; kunai translates every
// request itself, and the chat endpoint serves those models to this user agent,
// so the listing is asked for with a version no model will ever require.
const modelsClientVersion = "999.0.0"

// modelsExclude are upstream slugs that are not user-selectable chat models (an
// internal auto-review model), so the picker never offers them even if the
// backend stops marking them hidden.
var modelsExclude = map[string]bool{"codex-auto-review": true}

// codexFallbackModels is what /v1/models returns when the upstream cannot be
// reached, so the picker still offers something instead of nothing. It is the
// list the backend itself offered (visibility "list") on 2026-12-06; it goes
// stale, which is why a failed fetch is logged rather than passed off as the
// account's answer.
var codexFallbackModels = []string{
	"gpt-6.2-sol", "gpt-6.2-astra", "gpt-6.1-terra", "gpt-6.1-sol",
	"gpt-6-astra", "gpt-6-sol", "gpt-6-luna", "gpt-5.6-luna",
}

// modelsWarnEvery bounds how often a failing model listing is logged: the picker
// asks every time it opens, and one line per cause is enough to diagnose it.
const modelsWarnEvery = 10 * time.Minute

const (
	modelsTTL    = 5 * time.Minute  // a good catalog is re-read after this
	modelsRetry  = 30 * time.Second // a failed read is not retried sooner
	modelsMaxAge = time.Hour        // past this a catalog no longer grants capacity
	modelsWait   = 3 * time.Second  // the most a caller waits on a catalog read
)

// modelInfo is one catalog entry. Listed is false for a model the backend hides
// from its picker: it is not offered, but a provider already set to it keeps its
// capacity.
type modelInfo struct {
	ID               string
	Listed           bool
	ContextWindow    int
	MaxContextWindow int
	EffectivePercent int
}

// ContextLimits separates a model's capacity from the input budget the proxy
// trims to. KUNAI_CODEX_WINDOW is already a budget and is not discounted again.
type ContextLimits struct {
	Window      int `json:"window"`
	InputBudget int `json:"input_budget"`
}

func defaultCodexLimits() ContextLimits {
	return ContextLimits{Window: 272000, InputBudget: WindowCodex}
}

// limits picks the supported maximum when the catalog gives one, else the
// default window, and keeps a safety margin (95% unless the catalog says
// otherwise) between that and what a request may carry.
func (m modelInfo) limits() ContextLimits {
	window := m.ContextWindow
	if m.MaxContextWindow > 0 {
		window = m.MaxContextWindow
	}
	if window <= 0 {
		return defaultCodexLimits()
	}
	percent := m.EffectivePercent
	if percent <= 0 || percent > 100 {
		percent = 95
	}
	return ContextLimits{Window: window, InputBudget: window * percent / 100}
}

type modelsCache struct {
	mu          sync.Mutex
	entries     []modelInfo
	at          time.Time // when entries were read; zero until a good read
	nextAttempt time.Time // no read before this, after a failure
	loading     chan struct{}
	warned      time.Time // last time a failed fetch was logged
}

// ContextLimits reads cached metadata only, so it is safe on polling paths. A
// catalog survives a brief outage but never grants long context for ever.
func (p *Proxy) ContextLimits(model string) ContextLimits {
	if n := envWindow("KUNAI_CODEX_WINDOW", 0); n > 0 {
		return ContextLimits{Window: n, InputBudget: n}
	}
	model = codexModelOrFallback(ParseSuffix(model).ModelName)
	p.mc.mu.Lock()
	defer p.mc.mu.Unlock()
	if !p.mc.at.IsZero() && timeNow().Sub(p.mc.at) < modelsMaxAge {
		for _, m := range p.mc.entries {
			if m.ID == model {
				return m.limits()
			}
		}
	}
	return defaultCodexLimits()
}

func (p *Proxy) handleModels(w http.ResponseWriter, r *http.Request) {
	ids := p.models(r.Context())
	w.Header().Set("Content-Type", "application/json")
	out := struct {
		Object string           `json:"object"`
		Data   []map[string]any `json:"data"`
	}{Object: "list"}
	for _, id := range ids {
		out.Data = append(out.Data, map[string]any{"id": id, "object": "model", "context_window": p.ContextLimits(id).Window})
	}
	_ = json.NewEncoder(w).Encode(out)
}

// models returns the account's selectable Codex model ids. When the catalog
// cannot be read, or lists nothing selectable, it returns the built-in list, so
// the picker is never empty.
func (p *Proxy) models(ctx context.Context) []string {
	p.RefreshModels(ctx)
	p.mc.mu.Lock()
	defer p.mc.mu.Unlock()
	var ids []string
	if !p.mc.at.IsZero() {
		for _, m := range p.mc.entries {
			if m.Listed {
				ids = append(ids, m.ID)
			}
		}
	}
	if len(ids) == 0 {
		return codexFallbackModels
	}
	return ids
}

// RefreshModels re-reads the catalog when it is stale. Concurrent callers share
// one read, a failure keeps the last good catalog and backs off, and no caller
// waits longer than modelsWait however long the read takes.
func (p *Proxy) RefreshModels(ctx context.Context) {
	ctx, cancel := context.WithTimeout(ctx, modelsWait)
	defer cancel()
	p.mc.mu.Lock()
	now := timeNow()
	if (!p.mc.at.IsZero() && now.Sub(p.mc.at) < modelsTTL) || now.Before(p.mc.nextAttempt) {
		p.mc.mu.Unlock()
		return
	}
	if done := p.mc.loading; done != nil {
		p.mc.mu.Unlock()
		select {
		case <-done:
		case <-ctx.Done():
		}
		return
	}
	done := make(chan struct{})
	p.mc.loading = done
	p.mc.mu.Unlock()

	entries, err := p.fetchModels(ctx)
	if err == nil && !anyListed(entries) {
		err = errors.New("the backend listed no selectable model")
	}

	p.mc.mu.Lock()
	if err == nil {
		p.mc.entries, p.mc.at = entries, timeNow()
	} else if timeNow().Sub(p.mc.warned) >= modelsWarnEvery {
		p.mc.warned = timeNow()
		log.Printf("codex models: %v; offering the built-in list", err)
	}
	p.mc.nextAttempt = timeNow().Add(modelsRetry)
	p.mc.loading = nil
	close(done)
	p.mc.mu.Unlock()
}

func anyListed(entries []modelInfo) bool {
	for _, m := range entries {
		if m.Listed {
			return true
		}
	}
	return false
}

func (p *Proxy) fetchModels(ctx context.Context) ([]modelInfo, error) {
	access, account, err := p.tokens.creds(ctx)
	if err != nil {
		return nil, err
	}
	url := strings.TrimSuffix(p.baseURL, "/") + "/models?client_version=" + modelsClientVersion
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, url, nil)
	if err != nil {
		return nil, err
	}
	applyCodexHeaders(req, access, account)
	req.Header.Set("Accept", "application/json") // not the SSE default the chat call uses
	resp, err := p.client.Do(req)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()
	if resp.StatusCode < 200 || resp.StatusCode >= 300 {
		return nil, errStatus(resp.StatusCode)
	}
	body, err := io.ReadAll(io.LimitReader(resp.Body, 1<<20))
	if err != nil {
		return nil, err
	}
	return parseCodexCatalog(body)
}

// capabilityInt reads an optional positive count. A malformed one reads as
// absent rather than dropping an otherwise usable model, and it is bounded so
// applying a percentage cannot overflow.
func capabilityInt(raw json.RawMessage) int {
	var n int
	if json.Unmarshal(raw, &n) != nil || n <= 0 || n > int(^uint(0)>>1)/100 {
		return 0
	}
	return n
}

// parseCodexCatalog reads the codex backend's /models response: entries carry a
// `slug` (some also an `id`), the known non-chat models are dropped, and what
// the backend marks `visibility: "hide"` is kept for its capacity but not offered.
// Pure, so it is unit-tested without a network.
func parseCodexCatalog(body []byte) ([]modelInfo, error) {
	var parsed struct {
		Models []struct {
			Slug       string          `json:"slug"`
			ID         string          `json:"id"`
			Visibility string          `json:"visibility"`
			Context    json.RawMessage `json:"context_window"`
			Maximum    json.RawMessage `json:"max_context_window"`
			Percent    json.RawMessage `json:"effective_context_window_percent"`
		} `json:"models"`
	}
	if err := json.Unmarshal(body, &parsed); err != nil {
		return nil, err
	}
	var entries []modelInfo
	seen := map[string]bool{}
	for _, m := range parsed.Models {
		id := m.Slug
		if id == "" {
			id = m.ID
		}
		if id == "" || modelsExclude[id] || seen[id] {
			continue
		}
		seen[id] = true
		entries = append(entries, modelInfo{
			ID:               id,
			Listed:           m.Visibility != "hide",
			ContextWindow:    capabilityInt(m.Context),
			MaxContextWindow: capabilityInt(m.Maximum),
			EffectivePercent: capabilityInt(m.Percent),
		})
	}
	return entries, nil
}

// parseCodexModels is the picker's view of the catalog: the selectable ids.
func parseCodexModels(body []byte) ([]string, error) {
	entries, err := parseCodexCatalog(body)
	var ids []string
	for _, m := range entries {
		if m.Listed {
			ids = append(ids, m.ID)
		}
	}
	return ids, err
}

// timeNow is a var so tests are deterministic.
var timeNow = time.Now

type statusErr int

func (e statusErr) Error() string { return fmt.Sprintf("upstream answered %d", int(e)) }
func errStatus(code int) error    { return statusErr(code) }
