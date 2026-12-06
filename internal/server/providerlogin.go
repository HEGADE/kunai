package server

// Signing a provider in from the app, and listing the models it offers.
//
// kunai signs in to Codex and Grok itself: Codex with OpenAI's PKCE flow (a
// localhost callback, or the pasted callback URL from another machine), Grok
// with xAI's device flow (approve a code in the browser; nothing comes back
// through kunai at all). Any other model is added with an endpoint and key of
// its own, since kunai has no translator for it.

import (
	"crypto/rand"
	"encoding/hex"
	"encoding/json"
	"net/http"
	"strings"
	"time"
)

func randID() string {
	b := make([]byte, 8)
	_, _ = rand.Read(b)
	return hex.EncodeToString(b)
}

// loginKind reads which family a sign-in is for. "xai" is the name the
// clients have always sent for Grok.
func loginKind(provider string) string {
	switch strings.ToLower(strings.TrimSpace(provider)) {
	case "codex":
		return "codex"
	case "xai", "grok":
		return "grok"
	}
	return ""
}

func (s *Server) handleProviderLoginStart(w http.ResponseWriter, r *http.Request) {
	var req struct {
		Provider string `json:"provider"`
	}
	if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
		writeErr(w, http.StatusBadRequest, "invalid body")
		return
	}
	switch loginKind(req.Provider) {
	case "codex":
		id, url, err := s.codexLogin.start()
		if err != nil {
			writeErr(w, http.StatusBadRequest, err.Error())
			return
		}
		writeJSON(w, http.StatusOK, map[string]string{"login_id": "codex:" + id, "url": url})
	case "grok":
		id, f, err := s.grokLogin.start()
		if err != nil {
			writeErr(w, http.StatusBadGateway, err.Error())
			return
		}
		// "code" is what xAI's page asks for, shown beside the link in case the
		// link does not carry it. "approve" says there is nothing to paste back.
		writeJSON(w, http.StatusOK, map[string]any{"login_id": "grok:" + id, "url": f.URL, "code": f.Code, "approve": true})
	default:
		writeErr(w, http.StatusBadRequest,
			"kunai can sign in to Codex and Grok. For another model, add it with its own endpoint and key.")
	}
}

// splitLogin reads "codex:<id>" or "grok:<id>". "native:" is the older
// spelling of a Codex sign-in, from a client that started one before update.
func splitLogin(loginID string) (kind, id string) {
	if id, ok := strings.CutPrefix(loginID, "grok:"); ok {
		return "grok", id
	}
	for _, p := range []string{"codex:", "native:"} {
		if id, ok := strings.CutPrefix(loginID, p); ok {
			return "codex", id
		}
	}
	return "", loginID
}

func (s *Server) handleProviderLoginFinish(w http.ResponseWriter, r *http.Request) {
	var req struct {
		LoginID string `json:"login_id"`
		Code    string `json:"code"`
	}
	if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
		writeErr(w, http.StatusBadRequest, "invalid body")
		return
	}
	var err error
	switch kind, id := splitLogin(req.LoginID); kind {
	case "codex":
		err = s.codexLogin.finish(id, req.Code)
	case "grok":
		err = s.grokLogin.finish(id)
	default:
		writeErr(w, http.StatusBadRequest, "this sign-in expired; start it again")
		return
	}
	if err != nil {
		writeErr(w, http.StatusBadRequest, err.Error())
		return
	}
	tidyLogins(s.cfg.DataDir) // the login just written supersedes any older one
	writeJSON(w, http.StatusOK, map[string]bool{"ok": true})
}

func (s *Server) handleProviderLoginStatus(w http.ResponseWriter, r *http.Request) {
	var req struct {
		LoginID string `json:"login_id"`
	}
	if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
		writeErr(w, http.StatusBadRequest, "invalid body")
		return
	}
	done, err := true, error(nil)
	switch kind, id := splitLogin(req.LoginID); kind {
	case "codex":
		done, err = s.codexLogin.status(id)
	case "grok":
		done, err = s.grokLogin.status(id)
	}
	if done && err == nil {
		tidyLogins(s.cfg.DataDir) // finished on its own: same as finish
	}
	out := map[string]any{"done": done}
	if err != nil {
		out["error"] = err.Error()
	}
	writeJSON(w, http.StatusOK, out)
}

func (s *Server) handleProviderLoginCancel(w http.ResponseWriter, r *http.Request) {
	var req struct {
		LoginID string `json:"login_id"`
	}
	if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
		writeErr(w, http.StatusBadRequest, "invalid body")
		return
	}
	switch kind, id := splitLogin(req.LoginID); kind {
	case "codex":
		s.codexLogin.cancel(id)
	case "grok":
		s.grokLogin.cancel(id)
	}
	w.WriteHeader(http.StatusNoContent)
}

// handleProviderModels lists the models a provider can run, for the pickers.
//
// Named (?cli=<provider>), it asks that provider's own endpoint. Unnamed, it is
// what is on offer right after a sign-in, before the provider exists: the
// models of every family this machine is signed in to. Nothing is started that
// was not already going to be, since the proxies are part of kunai itself.
func (s *Server) handleProviderModels(w http.ResponseWriter, r *http.Request) {
	// A GLM provider is answered from the list z.ai documents rather than by
	// asking z.ai: its Anthropic endpoint is not promised to serve a model list,
	// and the pickers have to work before a key is even saved.
	if r.URL.Query().Get("kind") == glmKind {
		writeJSON(w, http.StatusOK, glmModels)
		return
	}
	var bases []string
	keys := map[string]string{}
	if p := s.providerNamed(r.URL.Query().Get("cli")); p != nil {
		if providerKind(*p) == glmKind {
			writeJSON(w, http.StatusOK, glmModels)
			return
		}
		prof := s.providerProfile(*p)
		if base := prof.Env["ANTHROPIC_BASE_URL"]; base != "" {
			bases = append(bases, base)
			keys[base] = prof.Env["ANTHROPIC_AUTH_TOKEN"]
		}
	} else {
		for _, px := range []*localProxy{s.localCodex(), s.localGrok()} {
			if px == nil || !px.signedIn() {
				continue
			}
			if base := px.BaseURL(); base != "" {
				bases = append(bases, base)
				keys[base] = px.APIKey()
			}
		}
	}
	ids := []string{}
	seen := map[string]bool{}
	for _, base := range bases {
		for _, id := range listModels(r, base, keys[base]) {
			if !seen[id] {
				seen[id] = true
				ids = append(ids, id)
			}
		}
	}
	writeJSON(w, http.StatusOK, ids)
}

// listModels reads an endpoint's /v1/models, or nothing if it will not say.
func listModels(r *http.Request, base, key string) []string {
	req, _ := http.NewRequestWithContext(r.Context(), http.MethodGet, base+"/v1/models", nil)
	req.Header.Set("Authorization", "Bearer "+key)
	resp, err := (&http.Client{Timeout: 5 * time.Second}).Do(req)
	if err != nil {
		return nil
	}
	defer resp.Body.Close()
	var body struct {
		Data []struct {
			ID string `json:"id"`
		} `json:"data"`
	}
	_ = json.NewDecoder(resp.Body).Decode(&body)
	out := make([]string, 0, len(body.Data))
	for _, m := range body.Data {
		out = append(out, m.ID)
	}
	return out
}
