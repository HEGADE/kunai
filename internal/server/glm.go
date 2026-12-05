package server

import (
	"net/url"
	"strings"
)

// GLM is z.ai's coding plan, and it is the simplest provider kunai has: z.ai
// serves an Anthropic-compatible endpoint that the claude CLI can talk to
// directly, so there is no proxy to run, no sidecar to download and no OAuth to
// bridge. A GLM provider is only a base URL, the API key the owner pastes, and
// which GLM model each Claude slot maps to.
//
// Every value below is read from z.ai's own documentation rather than recalled
// (docs.z.ai/devpack/tool/claude and docs.z.ai/devpack/latest-model, checked
// 2026-12-05), and each is one edit away when z.ai moves on:
//   - the endpoint for Claude Code is https://api.z.ai/api/anthropic;
//   - the recommended mapping is glm-5.4[1m] for the opus and sonnet slots and
//     glm-5.3-flash[1m] for haiku;
//   - the `[1m]` suffix is what turns on the 1M-token context window, alongside
//     CLAUDE_CODE_AUTO_COMPACT_WINDOW=1000000, and z.ai recommends a long
//     API_TIMEOUT_MS because its models think for a while before answering.
const (
	glmKind    = "glm"
	glmBaseURL = "https://api.z.ai/api/anthropic"
	// glmKeyURL is where an owner gets the key to paste, shown beside the field.
	glmKeyURL = "https://z.ai/manage-apikey/apikey-list"
	// glmTimeoutMS is z.ai's recommended API_TIMEOUT_MS for Claude Code.
	glmTimeoutMS = "3000000"
	// glmCompactWindow is the auto-compact window z.ai pairs with a [1m] model.
	glmCompactWindow = "1000000"
)

// glmModels is what the model pickers offer for a GLM provider. The [1m] forms
// come first because they are what z.ai's own Claude Code configuration uses;
// the bare names are the same models at the CLI's ordinary window.
var glmModels = []string{"glm-5.4[1m]", "glm-5.3-flash[1m]", "glm-5.4", "glm-5.3-flash"}

// glmDefaults is z.ai's documented slot mapping.
var glmDefaults = map[string]string{
	"opus":   "glm-5.4[1m]",
	"sonnet": "glm-5.4[1m]",
	"haiku":  "glm-5.3-flash[1m]",
}

// isGLMModel reports whether a model id is one of z.ai's GLM models.
func isGLMModel(model string) bool {
	return strings.HasPrefix(strings.ToLower(strings.TrimSpace(model)), "glm")
}

// isGLMHost reports whether a base URL points at z.ai (or its mainland twin,
// which serves the same API under another name).
func isGLMHost(raw string) bool {
	u, err := url.Parse(strings.TrimSpace(raw))
	if err != nil {
		return false
	}
	h := strings.ToLower(u.Hostname())
	for _, d := range []string{"z.ai", "bigmodel.cn"} {
		if h == d || strings.HasSuffix(h, "."+d) {
			return true
		}
	}
	return false
}

// providerKind names which product a provider is, so a client can draw the
// right mark and offer the right setup: "glm", "codex", "grok", "kimi", or "" when
// nothing says. A saved kind wins; otherwise it is read off the endpoint and the
// model, the same evidence the routing already goes by.
func providerKind(p Provider) string {
	if p.Kind != "" {
		return p.Kind
	}
	model := providerDisplayModel(p)
	switch {
	case isGLMHost(p.BaseURL) || isGLMModel(model):
		return glmKind
	case isCodexModel(model):
		return "codex"
	case isGrokModel(model):
		return "grok"
	case strings.HasPrefix(strings.ToLower(model), "kimi"), strings.HasPrefix(strings.ToLower(model), "moonshot"):
		return "kimi"
	}
	return ""
}

// glmEnv adds the two settings z.ai documents for Claude Code on top of the
// ordinary provider env. The compact window only goes in when the model the
// session spawns under carries the [1m] suffix, because telling the CLI it has a
// million tokens to fill when the model only takes the ordinary window would
// let it overrun instead of compacting.
func glmEnv(p Provider, env map[string]string) {
	env["API_TIMEOUT_MS"] = glmTimeoutMS
	if strings.HasSuffix(strings.ToLower(providerDisplayModel(p)), "[1m]") {
		env["CLAUDE_CODE_AUTO_COMPACT_WINDOW"] = glmCompactWindow
	}
}

// normalizeGLM fills in what a GLM provider needs and the owner did not type:
// z.ai's endpoint and the documented slot mapping. A slot left blank takes the
// default rather than nothing, since kunai decides nothing about which slot the
// CLI spawns under.
func normalizeGLM(p *Provider) {
	p.Kind = glmKind
	if strings.TrimSpace(p.BaseURL) == "" {
		p.BaseURL = glmBaseURL
	}
	if p.Models == nil {
		p.Models = map[string]string{}
	}
	for slot, model := range glmDefaults {
		if strings.TrimSpace(p.Models[slot]) == "" {
			p.Models[slot] = model
		}
	}
}

// providerKindInfo is what a client needs to offer one kind of provider that is
// set up with a pasted key rather than a sign-in: where the key comes from, which
// models there are, and which goes in each slot unless the owner says otherwise.
// Kept on the server so the two clients cannot drift apart on it.
type providerKindInfo struct {
	ID       string            `json:"id"`
	Name     string            `json:"name"`
	Hint     string            `json:"hint"`
	BaseURL  string            `json:"base_url"`
	KeyURL   string            `json:"key_url"`
	Models   []string          `json:"models"`
	Defaults map[string]string `json:"defaults"`
}

func glmKindInfo() providerKindInfo {
	return providerKindInfo{
		ID:       glmKind,
		Name:     "GLM",
		Hint:     "z.ai coding plan",
		BaseURL:  glmBaseURL,
		KeyURL:   glmKeyURL,
		Models:   append([]string(nil), glmModels...),
		Defaults: map[string]string{"opus": glmDefaults["opus"], "sonnet": glmDefaults["sonnet"], "haiku": glmDefaults["haiku"]},
	}
}

// glmUsageNote is why a GLM provider shows no quota. z.ai has a 5-hour and a
// weekly window, but publishes no endpoint for reading them; the only place
// they are shown is the plan page in its console.
const glmUsageNote = "z.ai publishes no usage endpoint; the plan page on z.ai shows the 5-hour and weekly quota"
