# internal/cliproxy/grok — native Grok (xAI) proxy

A kunai-native proxy for a Grok provider, the sibling of internal/cliproxy/codex.
It accepts the Anthropic Messages API the `claude` CLI speaks, translates to xAI's
`/responses` format, and calls xAI's CLI chat-proxy with the grok CLI's session
token. No CLIProxyAPI sidecar.

## How it reuses Codex

xAI's `/responses` is the same OpenAI-Responses shape Codex uses, so the
Anthropic<->Responses translation is **reused verbatim** from the codex package
(`codex.ConvertClaudeRequestToCodex` / `ConvertCodexResponseToClaude`). Only three
things are Grok-specific and live here:

- **Endpoint**: `https://cli-chat-proxy.grok.com/v1/responses`.
- **Auth** (`auth.go`): reads the grok CLI login at `~/.grok/auth.json` (the session
  token under the single `<issuer>::<id>` key), refreshing against the OIDC issuer
  when near expiry.
- **Headers**: `Authorization: Bearer <key>`, `X-XAI-Token-Auth: xai-grok-cli`,
  `x-grok-client-version`, `User-Agent: xai-grok-workspace/<ver>`.

## Wired into the server

Every Grok provider runs on this proxy; there is no other path. `nativeGrokManager`
(internal/server/nativegrok.go) serves it on a localhost port and `providerProfile`
bakes it as the provider's `ANTHROPIC_BASE_URL`. The login is found per request
(internal/server/providerlogins.go): one signed in from the app first, then the
grok CLI's own `~/.grok/auth.json`.

## Sign-in

`login.go` is xAI's device flow (RFC 8628) with the grok CLI's public client:
discovery at auth.x.ai, a device code the person approves on xAI's page, then
polling the token endpoint. Nothing is pasted back and nothing listens locally, so
it works the same from a phone. The login is saved in the grok CLI's own shape
(`{"<issuer>::<sub>": {key, refresh_token, expires_at, oidc_issuer,
oidc_client_id}}`) because that is the shape `auth.go` can refresh. Discovery
endpoints off `x.ai` are refused: the token endpoint is where the secrets go.

## Verification status

- Offline: `TestGrokTokenParse`, `TestGrokProxyRoundTrip` (mock upstream, auth headers
  reach it, Responses SSE -> Anthropic SSE), plus the server routing test.
- Live (KUNAI_GROK_LIVE=1, real Grok grok-4.5): single-turn `pong`, multi-turn
  tool-use (calls a tool, returns 391), real `claude` CLI end to end, and a full
  kunai WebSocket session on a Grok provider returning `pong` with no sidecar.

## Still to do

- A real xAI approval end to end needs a person at the browser; discovery and the
  device-code request are verified live, the rest against a stand-in server.
