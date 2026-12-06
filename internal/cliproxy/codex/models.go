package codex

// models.go serves the real upstream model list so the app's model picker offers
// every model the Codex account can run, not a stub. The native proxy used to
// return an empty /v1/models, which is why a Codex provider session showed only
// its one saved model with nothing to switch to. The list comes from ChatGPT's
// codex backend (`/models?client_version=...`, whose entries carry a `slug`),
// cached briefly so opening the picker does not hammer the upstream.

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

type modelsCache struct {
	mu     sync.Mutex
	ids    []string
	at     time.Time
	good   bool
	warned time.Time // last time a failed fetch was logged
}

func (p *Proxy) handleModels(w http.ResponseWriter, r *http.Request) {
	ids := p.models(r.Context())
	w.Header().Set("Content-Type", "application/json")
	out := struct {
		Object string           `json:"object"`
		Data   []map[string]any `json:"data"`
	}{Object: "list"}
	for _, id := range ids {
		out.Data = append(out.Data, map[string]any{"id": id, "object": "model"})
	}
	_ = json.NewEncoder(w).Encode(out)
}

// models returns the account's Codex model ids, cached for a few minutes. On any
// upstream failure it returns the curated fallback, so the picker is never empty.
func (p *Proxy) models(ctx context.Context) []string {
	p.mc.mu.Lock()
	if p.mc.good && time.Since(p.mc.at) < 5*time.Minute {
		ids := p.mc.ids
		p.mc.mu.Unlock()
		return ids
	}
	p.mc.mu.Unlock()

	ids, err := p.fetchModels(ctx)
	if err == nil && len(ids) == 0 {
		err = errors.New("the backend listed no selectable model")
	}
	if err != nil {
		p.mc.mu.Lock()
		if timeNow().Sub(p.mc.warned) >= modelsWarnEvery {
			p.mc.warned = timeNow()
			log.Printf("codex models: %v; offering the built-in list", err)
		}
		p.mc.mu.Unlock()
		return codexFallbackModels
	}
	p.mc.mu.Lock()
	p.mc.ids, p.mc.at, p.mc.good = ids, timeNow(), true
	p.mc.mu.Unlock()
	return ids
}

func (p *Proxy) fetchModels(ctx context.Context) ([]string, error) {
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
	return parseCodexModels(body)
}

// parseCodexModels pulls the selectable model ids out of the codex backend's
// /models response (entries carry a `slug`; some also an `id`), dropping what
// the backend marks `visibility: "hide"` (internal and retired models the codex
// CLI's own picker does not offer either) and the known non-chat ones. A hidden
// model a provider is already set to keeps working; the clients add the current
// model to the menu when the list does not name it. Pure, so it is unit-tested
// without a network.
func parseCodexModels(body []byte) ([]string, error) {
	var parsed struct {
		Models []struct {
			Slug       string `json:"slug"`
			ID         string `json:"id"`
			Visibility string `json:"visibility"`
		} `json:"models"`
	}
	if err := json.Unmarshal(body, &parsed); err != nil {
		return nil, err
	}
	var ids []string
	for _, m := range parsed.Models {
		id := m.Slug
		if id == "" {
			id = m.ID
		}
		if id == "" || modelsExclude[id] || m.Visibility == "hide" {
			continue
		}
		ids = append(ids, id)
	}
	return ids, nil
}

// timeNow is a var so tests are deterministic.
var timeNow = time.Now

type statusErr int

func (e statusErr) Error() string { return fmt.Sprintf("upstream answered %d", int(e)) }
func errStatus(code int) error    { return statusErr(code) }
