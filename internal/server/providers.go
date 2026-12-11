package server

import (
	"context"
	"encoding/json"
	"log"
	"net/http"
	"net/url"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"time"
)

// baseURLIsLocalOrEmpty reports whether a provider base_url is unset or points at a
// loopback address (what the sidecar kunai used to run saved there). Both mean
// kunai's own proxy serves it; a non-loopback host is a deliberate endpoint of the
// provider's own and is left alone.
func baseURLIsLocalOrEmpty(raw string) bool {
	if strings.TrimSpace(raw) == "" {
		return true
	}
	u, err := url.Parse(raw)
	if err != nil {
		return false
	}
	switch u.Hostname() {
	case "127.0.0.1", "localhost", "::1", "[::1]":
		return true
	}
	return false
}

// A Provider is a proxy-backed model source: another model (Codex, Grok, GLM,
// ...) reached by pointing the ordinary `claude` agent at an endpoint that speaks
// the Anthropic Messages API instead of at Anthropic: kunai's own translating
// proxy for Codex and Grok, or the provider's own endpoint (GLM). The agent
// itself is unchanged -- tools, permissions, file edits and bash all still run
// through the CLI -- only the model behind it changes. A Provider compiles down
// to a CLIProfile whose Env carries the proxy address, token, and per-slot model
// mapping, so every existing session / switch / loop path runs it unmodified.
// The only special-casing is skipping the OAuth sign-in and the /usage poll,
// which only mean something for a real Anthropic subscription.
type Provider struct {
	Name    string `json:"name"`     // display name and picker label, e.g. "Codex"
	BaseURL string `json:"base_url"` // ANTHROPIC_BASE_URL; blank for kunai's own proxy
	Token   string `json:"token"`    // ANTHROPIC_AUTH_TOKEN (an endpoint's key; blank for kunai's proxy)
	// Models maps a Claude model slot (opus|sonnet|haiku) to the upstream model
	// string the proxy routes to. kunai always spawns with --model <slot>, and the
	// CLI resolves that slot through these env vars, so mapping all three to the
	// same model makes every in-app model pick land on this provider's model.
	Models map[string]string `json:"models,omitempty"`
	// Kind says which product this is when the endpoint and model alone might
	// not ("glm" for z.ai). Empty for the providers that predate it, whose kind
	// is read off the model (see providerKind).
	Kind string `json:"kind,omitempty"`
}

// providerView is a provider as a client sees it: everything but the key. A key
// pasted into Settings is a credential for somebody's paid plan, so once saved
// it never leaves the machine again; the client is only told that one is set,
// which is all a settings row needs to say.
type providerView struct {
	Name     string            `json:"name"`
	BaseURL  string            `json:"base_url"`
	Models   map[string]string `json:"models,omitempty"`
	Kind     string            `json:"kind,omitempty"`
	HasToken bool              `json:"has_token"`
}

func viewOf(p Provider) providerView {
	return providerView{Name: p.Name, BaseURL: p.BaseURL, Models: p.Models, Kind: providerKind(p), HasToken: p.Token != ""}
}

// providerSlotEnv names the env vars claude 2.x reads to map its model slots to
// upstream models (the 1.x ANTHROPIC_MODEL/ANTHROPIC_SMALL_FAST_MODEL pair is not
// used; the installed CLI is 2.x).
var providerSlotEnv = map[string]string{
	"opus":   "ANTHROPIC_DEFAULT_OPUS_MODEL",
	"sonnet": "ANTHROPIC_DEFAULT_SONNET_MODEL",
	"haiku":  "ANTHROPIC_DEFAULT_HAIKU_MODEL",
}

// profile compiles the provider into a runnable CLIProfile: the ordinary `claude`
// binary, the proxy env, and its own config dir so its transcripts (and the
// Recent list) stay separate from the real Claude account.
func (p Provider) profile(dataDir string) CLIProfile {
	env := map[string]string{}
	if p.BaseURL != "" {
		env["ANTHROPIC_BASE_URL"] = p.BaseURL
	}
	if p.Token != "" {
		env["ANTHROPIC_AUTH_TOKEN"] = p.Token
	}
	for slot, model := range p.Models {
		if model == "" {
			continue
		}
		if key := providerSlotEnv[slot]; key != "" {
			env[key] = model
		}
	}
	if providerKind(p) == glmKind {
		glmEnv(p, env)
	}
	dir := ""
	if dataDir != "" {
		dir = filepath.Join(dataDir, "providers", providerSlug(p.Name))
	}
	return CLIProfile{Name: p.Name, Bin: "claude", Env: env, Dir: dir}
}

// providerDisplayModel is the model to show for a provider session: the opus
// slot (kunai's default spawn slot) if set, else any mapped model, else "".
func providerDisplayModel(p Provider) string {
	if m := p.Models["opus"]; m != "" {
		return m
	}
	for _, slot := range []string{"sonnet", "haiku"} {
		if m := p.Models[slot]; m != "" {
			return m
		}
	}
	return ""
}

// isProxyProfile reports whether a resolved profile is proxy-backed, true exactly
// when it carries a base-URL override. Proxy profiles skip the OAuth sign-in
// preflight and the /usage poll, both of which assume a real Anthropic account.
func isProxyProfile(p CLIProfile) bool {
	return p.Env["ANTHROPIC_BASE_URL"] != ""
}

// isClaudeTierModel reports whether a model string names a Claude tier the UI's
// model picker recognizes (same families as web/src/lib/models.ts modelLabel). A
// provider model like "grok-4.5" is not one, so it leaves the picker blank.
func isClaudeTierModel(model string) bool {
	l := strings.ToLower(model)
	for _, fam := range []string{"opus", "sonnet", "haiku", "fable"} {
		if strings.Contains(l, fam) {
			return true
		}
	}
	return false
}

// switchModelFor returns the model to spawn under when switching a session to the
// target account. Switching to a Claude account while carrying a provider model
// (e.g. grok-4.5 after Codex->Grok->Claude) would leave --model as a value the CLI
// cannot use and the picker blank ("Model"), so it resets to the default Claude
// model. A provider target keeps its env-driven slot ("" = carry over).
func (s *Server) switchModelFor(target CLIProfile, currentModel string) string {
	if isProxyProfile(target) || isClaudeTierModel(currentModel) {
		return ""
	}
	return s.model()
}

// providerSlug is a filesystem-safe folder name for a provider's config dir.
func providerSlug(name string) string {
	var b strings.Builder
	for _, r := range strings.ToLower(strings.TrimSpace(name)) {
		switch {
		case r >= 'a' && r <= 'z', r >= '0' && r <= '9':
			b.WriteRune(r)
		case r == ' ' || r == '-' || r == '_' || r == '.':
			b.WriteRune('-')
		}
	}
	s := strings.Trim(b.String(), "-")
	if s == "" {
		s = "provider"
	}
	return s
}

// providerStore persists the provider list to providers.json, mirroring
// machineStore. It is kept separate from clis.json so the raw account editor
// never clobbers a provider and vice versa.
type providerStore struct {
	mu   sync.Mutex
	path string
	list []Provider
}

func newProviderStore(path string) *providerStore {
	s := &providerStore{path: path}
	if b, err := os.ReadFile(path); err == nil {
		_ = json.Unmarshal(b, &s.list)
	}
	return s
}

func (s *providerStore) all() []Provider {
	s.mu.Lock()
	defer s.mu.Unlock()
	// A non-nil slice so the GET handler serializes [] (not null) for the client.
	out := make([]Provider, len(s.list))
	copy(out, s.list)
	return out
}

// save upserts a provider by name (case-insensitive) and persists.
func (s *providerStore) save(p Provider) {
	s.mu.Lock()
	defer s.mu.Unlock()
	for i, x := range s.list {
		if strings.EqualFold(x.Name, p.Name) {
			s.list[i] = p
			s.saveLocked()
			return
		}
	}
	s.list = append(s.list, p)
	s.saveLocked()
}

func (s *providerStore) remove(name string) {
	s.mu.Lock()
	defer s.mu.Unlock()
	out := s.list[:0]
	for _, x := range s.list {
		if !strings.EqualFold(x.Name, name) {
			out = append(out, x)
		}
	}
	s.list = out
	s.saveLocked()
}

func (s *providerStore) saveLocked() {
	if s.path == "" {
		return
	}
	if b, err := json.MarshalIndent(s.list, "", "  "); err == nil {
		_ = os.WriteFile(s.path, b, 0o600)
	}
}

// --- handlers ----------------------------------------------------------------

// handleProviders lists providers (GET) or upserts one (POST). Machine-local,
// like clis. A POST creates the provider's config dir so the CLI has somewhere to
// write, and refuses a name that collides with a real account (which would shadow
// it in resolveCLI, since accounts are matched first).
func (s *Server) handleProviders(w http.ResponseWriter, r *http.Request) {
	if r.Method == http.MethodGet {
		all := s.providers.all()
		out := make([]providerView, 0, len(all))
		for _, p := range all {
			out = append(out, viewOf(p))
		}
		writeJSON(w, http.StatusOK, out)
		return
	}
	var p Provider
	if err := json.NewDecoder(r.Body).Decode(&p); err != nil {
		writeErr(w, http.StatusBadRequest, "invalid body")
		return
	}
	p.Name = strings.TrimSpace(p.Name)
	p.BaseURL = strings.TrimSpace(p.BaseURL) // blank = kunai's own proxy
	p.Token = strings.TrimSpace(p.Token)
	p.Kind = strings.TrimSpace(p.Kind)
	if p.Name == "" {
		writeErr(w, http.StatusBadRequest, "name is required")
		return
	}
	// The key is never sent back, so a client editing a provider cannot send it
	// either: a blank key on an existing provider means "keep the one saved",
	// not "remove it".
	if prev := s.providerNamed(p.Name); prev != nil && p.Token == "" {
		p.Token = prev.Token
	}
	if p.Kind == glmKind {
		if p.Token == "" {
			writeErr(w, http.StatusBadRequest, "paste the API key from your z.ai account")
			return
		}
		normalizeGLM(&p)
	}
	for _, c := range s.cliList() {
		if strings.EqualFold(c.Name, p.Name) {
			writeErr(w, http.StatusConflict, "that name is already used by an account")
			return
		}
	}
	if dir := s.providerProfile(p).configDir(); dir != "" {
		_ = os.MkdirAll(dir, 0o700)
	}
	s.providers.save(p)
	writeJSON(w, http.StatusOK, viewOf(p))
}

// handleProviderKinds lists the providers that are set up with a pasted key and
// what each needs, so both clients offer the same models and defaults.
func (s *Server) handleProviderKinds(w http.ResponseWriter, r *http.Request) {
	writeJSON(w, http.StatusOK, []providerKindInfo{glmKindInfo()})
}

func (s *Server) handleDeleteProvider(w http.ResponseWriter, r *http.Request) {
	s.providers.remove(r.PathValue("name"))
	w.WriteHeader(http.StatusNoContent)
}

// pinProviderModel points every slot of a provider at one model and persists it.
//
// Every slot, because the CLI decides which of opus/sonnet/haiku it spawns under
// and we do not: leaving the others unset would mean the model you picked
// applied or not depending on a tier the provider does not have. Persisted,
// because the mapping is the provider's configuration rather than one session's
// -- so choosing a model here is also choosing it for this provider's next
// session, which is the same rule the composer's switcher has always followed.
//
// Shared by the composer's switch and by session create, so the two cannot mean
// different things by "run this provider on that model".
func (s *Server) pinProviderModel(p *Provider, model string) {
	p.Models = map[string]string{"opus": model, "sonnet": model, "haiku": model}
	s.providers.save(*p)
}

// handleSetProviderModel changes which upstream model a provider session runs on.
// The model is baked into the spawn env (the slot mapping), so this updates the
// provider's saved mapping and respawns the session under it -- the conversation
// resumes from the transcript, and future sessions on the provider use the new
// model too. Only valid for a session currently on a provider.
func (s *Server) handleSetProviderModel(w http.ResponseWriter, r *http.Request) {
	id := r.PathValue("id")
	sess, ok := s.mgr.Get(id)
	if !ok {
		writeErr(w, http.StatusNotFound, "session not found")
		return
	}
	var body struct {
		Model string `json:"model"`
	}
	if err := json.NewDecoder(r.Body).Decode(&body); err != nil {
		writeErr(w, http.StatusBadRequest, "invalid body")
		return
	}
	model := strings.TrimSpace(body.Model)
	if model == "" {
		writeErr(w, http.StatusBadRequest, "model is required")
		return
	}
	p := s.providerNamed(sess.Meta().CLI)
	if p == nil {
		writeErr(w, http.StatusBadRequest, "this session is not on a provider")
		return
	}
	s.pinProviderModel(p, model)
	ctx, cancel := context.WithTimeout(r.Context(), 45*time.Second)
	defer cancel()
	prof := s.prepareCodexProfile(ctx, s.providerProfile(*p))
	restarted, err := s.mgr.RestartWithAccount(ctx, id, prof.Name, prof.Bin, prof.effectiveEnv(), loadTranscriptTurns)
	if err != nil {
		writeErr(w, http.StatusBadRequest, err.Error())
		return
	}
	s.armSession(restarted)
	writeJSON(w, http.StatusOK, restarted.Meta())
}

// providerList is the nil-safe snapshot the resolve/list paths use, so a Server
// built without newProviderStore (some tests) does not panic.
func (s *Server) providerList() []Provider {
	if s.providers == nil {
		return nil
	}
	return s.providers.all()
}

// isProviderName reports whether the given CLI name is a proxy provider (as
// opposed to a real Claude account), so the create/switch paths know to check
// its login rather than a Claude one.
func (s *Server) isProviderName(name string) bool {
	return s.providerNamed(name) != nil
}

// providerNamed returns the provider with this name, or nil.
func (s *Server) providerNamed(name string) *Provider {
	for _, p := range s.providerList() {
		if strings.EqualFold(p.Name, name) {
			p := p
			return &p
		}
	}
	return nil
}

// logRoute records which proxy a provider compiled onto, and says so only when
// the answer changes. Which proxy is serving a provider is worth knowing, but
// providerProfile runs on every stats poll, so logging it each time buried the
// journal in the same two lines a second and made the log useless for diagnosing
// anything else.
func (s *Server) logRoute(name, to string) {
	s.routeMu.Lock()
	if s.routeLog == nil {
		s.routeLog = map[string]string{}
	}
	same := s.routeLog[name] == to
	s.routeLog[name] = to
	s.routeMu.Unlock()
	if !same {
		log.Printf("provider %q -> %s", name, to)
	}
}

// providerProfile compiles a provider to a runnable profile. A provider with an
// endpoint of its own (GLM, or any base_url that is not loopback) runs on it as
// given. Every other one runs on kunai's own proxy for its model: Codex or Grok.
// A loopback base_url counts as "none": it is what the sidecar kunai used to run
// saved on a provider, and that address is dead.
//
// A provider kunai cannot serve (no endpoint, and a model it has no translator
// for) is pointed at a proxy that answers every request with why, so the first
// turn says so at once instead of `claude` going looking for a Claude login in
// the provider's empty config folder.
func (s *Server) providerProfile(p Provider) CLIProfile {
	if !baseURLIsLocalOrEmpty(p.BaseURL) {
		return p.profile(s.cfg.DataDir)
	}
	model := providerDisplayModel(p)
	var px *localProxy
	route := ""
	switch {
	case isCodexModel(model):
		px, route = s.localCodex(), "codex proxy"
	case isGrokModel(model):
		px, route = s.localGrok(), "grok proxy"
	default:
		px, route = s.localNowhere(), "no endpoint"
	}
	p.BaseURL, p.Token = "", ""
	if px != nil {
		p.BaseURL, p.Token = px.BaseURL(), px.APIKey()
	}
	s.logRoute(p.Name, route+" ("+model+")")
	return p.profile(s.cfg.DataDir)
}

// localCodex is the running Codex proxy, started on first use.
func (s *Server) localCodex() *localProxy {
	if s.nativeCodex == nil {
		return nil
	}
	if err := s.nativeCodex.start(s.lifetime()); err != nil {
		log.Printf("codex proxy: %v", err)
	}
	return &s.nativeCodex.localProxy
}

// localGrok is the running Grok proxy, started on first use.
func (s *Server) localGrok() *localProxy {
	if s.nativeGrok == nil {
		return nil
	}
	if err := s.nativeGrok.start(s.lifetime()); err != nil {
		log.Printf("grok proxy: %v", err)
	}
	return &s.nativeGrok.localProxy
}

// localNowhere answers for a provider kunai has no proxy for.
func (s *Server) localNowhere() *localProxy {
	s.routeMu.Lock()
	if s.nowhere == nil {
		s.nowhere = &localProxy{
			find:   func() (string, bool, bool) { return "", false, false },
			signIn: "kunai cannot run this model on its own. Give the provider its own endpoint and key in Settings, Providers.",
		}
	}
	px := s.nowhere
	s.routeMu.Unlock()
	if err := px.start(s.lifetime(), "provider"); err != nil {
		log.Printf("provider proxy: %v", err)
	}
	return px
}

// lifetime is the server's own context, for things that run as long as it does.
func (s *Server) lifetime() context.Context {
	if s.baseCtx != nil {
		return s.baseCtx
	}
	return context.Background()
}
