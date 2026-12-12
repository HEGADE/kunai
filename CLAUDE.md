# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## What this is

Kunai: a single Go binary that wraps the `claude` CLI and serves an embedded
Svelte PWA directly over Tailscale (no relay). One `claude` process per session,
driven over stdio; phone and laptop clients attach over WebSocket.

**Multi-machine:** every machine runs the same binary. The machine you install the
PWA from is the **hub** (serves the app, owns Web Push, the machine registry, and
peer discovery); the others are **peers**. The client fetches the machine list from
the hub, then talks **directly** to each machine's tailnet origin for REST and WS.
No proxy hop, so the relay-free promise holds across the fleet. See "Multi-machine"
below.

## Build and test

The frontend build outputs into `internal/webui/dist`, which is committed and
embedded via `go:embed`. **Any frontend change requires rebuilding the web app
before rebuilding the Go binary**, or the binary serves stale assets:

```sh
cd web && npm run build && cd ..          # -> internal/webui/dist
go build -o kunai ./cmd/kunai
```

```sh
go test ./...                                          # unit tests
go test ./internal/session/ -run TestSequencing -v     # single test
KUNAI_E2E=1 go test ./internal/server/ -run TestEndToEnd -v  # opt-in: spawns a real claude
cd web && npm run check                                # svelte-check + tsc
```

Run locally (needs `claude` on PATH): `go run ./cmd/kunai -addr 127.0.0.1:8899 -data /tmp/kunai-data`.
Without `-tls-cert/-tls-key` it serves plain HTTP, and on a **loopback** address
that is not a limitation: `localhost` and `127.0.0.1` are secure contexts by
specification, so the PWA, its service worker and Web Push all work with no
certificate. Only a non-loopback address needs TLS before a browser will install
the app. (This used to say "dev only; PWA install and push need HTTPS", which told
people local mode was broken while it worked in front of them.)

Deploy the hub (`your-hub`, systemd user service, Tailscale SSH). `make deploy`
cross-builds linux/amd64 with the version stamp, scps, and restarts:

```sh
make deploy HOST=user@your-hub
```

Install or upgrade a machine from a source checkout (one command; systemd on Linux,
launchd on macOS):

```sh
./install.sh                                          # standalone or hub
KUNAI_HUB_URL=https://<hub>.<tailnet>.ts.net:8443 ./install.sh   # a peer
```

`install.sh` picks its own mode and **never blocks on Tailscale**. With a tailnet
and MagicDNS it mints a cert and binds the tailnet IP, as before; with anything
missing (no CLI, not connected, no MagicDNS, or a cert that will not mint) it
falls back to local mode, binds `127.0.0.1`, and says so. Claude Code is the only
hard prerequisite left. The finish screen always prints **both** ways in, "On this
machine" and "From your phone", so the second one is either a link or the steps to
get one, rather than silently absent.

The third mode, **device**, is a QUESTION, never a flag a person has to know:
when the machine has no usable Tailscale, `install.sh` asks "Reach kunai from
your phone too? It can join your tailnet by itself" with Enter meaning yes
(`ask_yes`; with no terminal it declines, since nobody is there to sign in).
It used to need `KUNAI_TSNET=1 ./install.sh`, which nobody would ever type; that
variable survives only as the unattended yes. A machine WITH Tailscale installs
as before and is not asked, because the device is one click away in Settings
anyway, and an existing install never needs re-running for it. The local-mode
finish screen no longer says "install Tailscale and re-run": it points at
Settings > Network > Turn on. Device mode needs nothing from Tailscale on the
machine: kunai binds loopback only and joins your tailnet as its own device (see
the tailnet device note below). It is switched on through the same saved switch
Settings uses (`<dataDir>/tsnet.json`), not the `-tsnet` flag, because the flag
wins over the switch and "Turn off" on the card would undo itself at the next
restart. No `-public-url` is written, since the device supplies the address. The
finish screen prints the sign-in link and waits for it (up to ten minutes), then
restarts the service once so the device's address is adopted, waits for the
HTTPS certificate so the phone's first visit cannot time out, and only then
prints the phone link; somebody who walks away is told to finish from
Settings > Network. One trap for the Mac: `install.sh` runs under bash 3.2 with
`set -u`, where expanding an EMPTY array is an unbound-variable error, and device
mode is exactly what leaves the extra-args array empty, hence
`${a[@]+"${a[@]}"}`. That form could not be proved on the Linux box (bash 5.2's
compat mode does not reproduce the 3.2 bug), so the first real Mac install in
this mode is its test.

`install.sh` **always builds fresh in a source checkout**. It must never reuse a
stale `dist/` or `./kunai` artifact (that was a real bug). `internal/webui/dist`
(including the fingerprinted `assets/*.js|css`) is committed and embedded, so
`.gitignore` only ignores the repo-root `/dist/` release dir, never
`internal/webui/dist`.

**Nightly channel.** A second, bleeding-edge channel built from the `nightly`
branch coexists with a stable install, so you can run new work beside the setup
you rely on. `KUNAI_CHANNEL=nightly ./install.sh` installs a separate
`kunai-nightly` service on port 8444 with its own `~/.kunai-nightly` data dir and
binary, so nothing is shared. A build-time `buildChannel` ldflag (set by
`make ... CHANNEL=nightly`) decides which release the self-updater pulls from:
the moving `nightly` pre-release for nightly, `/releases/latest` for stable, so
the two never cross over. `.github/workflows/nightly.yml` rebuilds every platform
on each push to the branch and refreshes that pre-release; the client version
check is channel-aware (nightly compares a moving build id, stable keeps semver).
The native-provider work (Codex and Grok in-process proxies, native Codex login,
Codex/Grok quota) shipped to `main` in **v1.0.0**, was **reverted** as too buggy
(`main` went Claude-only for v1.0.2), then soaked and hardened on `nightly` and
**shipped back to `main` in v1.1.0** -- this time on the path a provider session
actually takes, because the native proxies are now **on by default**. The v1.0.0
bug was that native was off by default, so the default path used the unfixed
sidecar; every hardening below is on by default now. The downloaded sidecar has
since been **removed outright** (see "proxy-backed providers" below): Codex and
Grok run only on kunai's own proxies, each with its own in-app sign-in, and
`-native-codex`/`-native-grok` are accepted and ignored so an older service file
cannot stop kunai starting. Kimi is not built (no subscription). Providers are
inert for a Claude-only user: a proxy is a loopback port opened on first use.

The re-ship hardens the seam the CLI cannot see, because pointing `claude` at a
non-Claude backend means the CLI packs context to Claude's window while the upstream
model's is smaller (`internal/cliproxy/codex/resilience.go`, shared by the Grok
proxy):
- **Context-window sliding.** Before a request is sent, `FitContextToWindow`
  estimates its tokens (`EstimateTokens`, a deliberately conservative bytes/4.0 -- it
  must over-count, since the failure mode is letting an over-window request through)
  against the real upstream window (`ModelWindow`: ~260k Codex, ~240k Grok,
  env-overridable via `KUNAI_CODEX_WINDOW`/`KUNAI_GROK_WINDOW`). If the request
  overflows, it **drops the oldest whole turns until it fits** -- a sliding window --
  keeping the system prompt and tools and never orphaning a tool_result from its
  tool_use, so the session keeps working on its recent context instead of the
  upstream dropping the request mid-stream (the "stream disconnected" report). This
  is what the CLI's own compaction would do if it knew the real, smaller window; it
  does not, because it thinks it is Claude, so the proxy slides the window itself.
  Only when even the single latest turn plus the fixed overhead cannot fit does it
  return Anthropic's own `prompt is too long` 400 (`GuardContextWindow` /
  `PromptTooLongMessage`), the one case nothing can save. Playwright against a real
  Codex session proved a 9-turn conversation that grew past a lowered window kept
  answering every turn while the log showed `trimmed N oldest message(s)`, and that a
  single file read cannot overflow (the CLI caps a tool result) -- only conversation
  accumulated over many turns does, which is why the bug needed a long session to
  show. In practice the trim rarely fires: the CLI is NOT in 1M-context mode for a
  provider session (its request carries `context-management-2025-06-27` but no
  `context-1m` beta, confirmed live), so for a normal-window model like gpt-5.5
  (~272k) the CLI's own compaction fires around ~180k -- with a real summary -- well
  before the proxy would trim; the trim is the safety net for a smaller-window model
  or an edge spike. The one honest residue: when the trim does fire, the model forgets
  the oldest turns (a drop, not a summary). The context meter now reads the real
  provider window (`web/src/lib/context.ts` knows gpt/codex ~272k, grok ~256k) so a
  near-full provider session no longer pins falsely at 100%.
- **Guaranteed stream terminal.** `StreamTranslate` tracks whether it emitted
  `message_stop`; a socket drop, an early EOF, or an inline `response.failed` becomes
  a typed Anthropic `error` event (overflow -> `invalid_request_error` so the CLI
  compacts; a plain drop -> retryable `api_error`) rather than a truncated stream the
  CLI reports as disconnected. A client-cancelled request (the CLI got what it
  needed) is distinguished by `ctx.Err()` and never fabricates an error.
- **Overflow error mapping.** `ClassifyUpstreamError` reshapes an upstream
  context-length rejection into the same `prompt is too long`, and keeps the earlier
  permanent-vs-transient split (quota exhausted -> non-retryable 400).
- **Dual token format.** `codex/auth.go` now reads both the flat sidecar-login shape
  and the codex CLI's nested `tokens{...}` `~/.codex/auth.json`, deriving expiry from
  the access-token JWT. Pointing a Codex provider at a real Codex login used to fail
  with "no access or refresh token".
- **Grok rotating tokens + dead-login clarity.** xAI rotates refresh tokens (each
  refresh revokes the old one), so `grok/auth.go` now writes the rotated token back
  to `~/.grok/auth.json` (`persistLocked`, read-modify-write preserving other
  fields); without this, kunai refreshed once, kept the new token only in memory, and
  every restart re-read the now-revoked token and 401'd. A login that genuinely
  cannot refresh returns an actionable "run `grok` to sign in again" error, and an
  auth failure is now a non-retryable 400 (not a 401): the CLI retries a 401, so a
  dead login used to hang the turn on "Working..." for minutes before failing --
  which, on the sidecar path, was the "cooling down credentials" 3-5 minute hang.
  Both proxies return auth failures as invalid_request_error so they surface at once.

Validated live end to end: real `claude` CLI -> native proxy -> real Codex, single
and multi-turn with Read/Write tools, through the full server over WebSocket. Grok's
free tier was quota-exhausted at test time, so only its error path was exercised
live; its happy path rides the same shared translator/stream code as Codex.

Hub URL: `https://<hub>.<tailnet>.ts.net:8443`. Logs:
`journalctl --user -u kunai -f` (Linux) or `~/.kunai/kunai.log` (macOS). TLS certs
are minted with `tailscale cert` (roughly 90-day expiry); `certKeeper`
(`internal/server/tls.go`) auto-renews them, re-minting via `tailscale cert` once
within 20 days of expiry and hot-reloading the new keypair from disk without a
restart.

## Architecture

Data flow, end to end:

```
PWA (web/) <--wss /ws/app/:id--> internal/server <--> internal/session <--stdio stream-json--> claude CLI
```

- `internal/claude`: the driver. Spawns
  `claude -p --input-format stream-json --output-format stream-json
  --include-partial-messages --verbose --permission-prompt-tool stdio` and speaks
  the control protocol (initialize handshake, `can_use_tool`, interrupt, set_model,
  set_permission_mode) over stdin/stdout NDJSON. **All protocol types live in
  `protocol.go`** so a CLI change is a one-file fix. Tool results (which the CLI
  feeds back as `user` frames) are decoded in `toolresult.go` and surfaced as
  `EventToolResult`, correlated to their tool call by `tool_use_id`. The protocol
  is undocumented; the reference is the `.d.ts` files in the
  `@anthropic-ai/claude-agent-sdk` npm package. The hidden `--sdk-url` websocket
  flag is NOT usable: current CLIs reject non-Anthropic hosts, so do not attempt it.
- `internal/session`: app-facing layer. Each `Session` stamps every event with a
  monotonic `Seq`, keeps a ring buffer (`ringCapacity`, 8000), and fans out to any
  number of subscribers. The ring grows as events arrive and overwrites its
  oldest slot once full (`ring.go`); both halves were measured. An `AppEvent` is
  744 bytes, so preallocating every slot reserved 5.7 MB per session the moment
  it opened, and evicting by shifting the slice moved those 5.7 MB on every add
  once a long session filled up (0.49 ms per event, now 78 ns). Client reconnects send `?since=<seq>` and get the gap
  replayed. This is how mobile backgrounding works; the claude process is never tied
  to a client socket. The `hello` frame is the whole attachable state: cwd, model,
  effort, permission mode, `high_seq`, context tokens, pending permission asks,
  queued prompts, and the session's projects. Anything a late or reconnecting client
  needs belongs there, not only in the replayed events.
- `internal/session/loop.go`: the self-prompting run (see the invariants below).
  `Session.StartLoop` re-feeds one task each time a turn ends, until a limit it
  cannot argue with stops it.
- `internal/server/guardian.go`: the thermal safety net (see the invariants
  below). A background loop reads `cpuTemp()` and, when the host runs too hot or
  has been held awake too long, calls `Manager.StopForThermal` to end every
  session and drops the keep-awake hold so a closed-lid machine sleeps and cools.
  Temperature is read in the stats platform files (`cpuTemp()`, real on Linux via
  `/sys/class/hwmon`, 0 on macOS until a privileged Phase 2). Policy persists in
  `thermal.json`, mirroring `awake.json`.
- `internal/server/clis.go`: named Claude CLIs, so one machine can drive more than
  one Claude account. A `CLIProfile` is a name plus the binary to run plus optional
  env (a `CLAUDE_CONFIG_DIR` pointing at another account's auth). The list loads
  from `clis.json` (a starter file is written on first boot), the default is a
  single `Claude`/`claude`, and the first profile is always the default. The chosen
  profile flows `handleCreateSession` -> `CreateOptions{CLIName,Bin,Env}` ->
  `claude.Options{Bin,Env}`, where the driver execs that binary with the env
  appended. `/api/stats` sends the profile names (only when there is a real choice)
  for the New Session picker; `Meta.CLI` records which account a session runs on.
  A resumed loop carries the account: `LoopPersist` saves `CLIName/Bin/Env` and
  `resumeOneLoop` passes them back through `CreateOptions`, so an overnight loop on
  a work account stays on it across a restart instead of reverting to the default.
  Recent is per-account: an account's config dir (`CLIProfile.Dir` or its
  `CLAUDE_CONFIG_DIR`, folded into the driver env by `effectiveEnv`) is where its
  transcripts live, so `scanHistory` walks each account's `<configDir>/projects`
  and tags every `HistoryEntry.CLI`; the client sends that `cli` back on reopen and
  `handleCreateSession` seeds from that account's dir. `transcriptPath` and the
  loaders take the config dir; `RestartWithEffort` preserves the account across the
  respawn so an effort change never drops a work session to the default. A session
  shows and can switch its account live: hello carries `CLI`, the composer has an
  account pill (shown when the machine has >1 account), and
  `POST /api/sessions/{id}/account` copies the transcript into the target account's
  projects folder and calls `RestartWithAccount` (the shared `restart` core with an
  account override) to resume under it. Claude ties a conversation's memory to the
  account's config dir, so the copy is what lets the other account continue with
  full context; its first turn re-reads everything uncached (the accepted cost).
- `internal/server/accountlogin.go`: adding an account **from the app**, no
  terminal. `claude auth login --claudeai` is a full-screen TUI (nothing prints on
  a plain pipe; the OAuth URL only appears under a real terminal), and its
  subscription flow is a paste-code exchange (`redirect_uri=platform.claude.com/oauth/code/callback`,
  then "Paste code here"), NOT a localhost callback: so the driver runs it under a
  PTY (`creack/pty`) in a fresh config dir (`<dataDir>/accounts/<slug>`), scrapes
  the one URL out (`oauthURL`, matched only once terminated so a mid-read buffer
  can't truncate it), streams the one pasted code in, and verifies with
  `auth status --json` before saving the profile to `clis.json`. `login/start`
  returns the URL, `login/finish` the code; abandoned flows are swept on a TTL.
  When a login **hangs** (the CLI never exits after the code, the `loginDoneTimeout`
  case), the failure carries what the CLI was doing instead of a generic timeout:
  `ptyTail` keeps a bounded, redacted capture of the CLI's terminal output (the
  pasted code and anything token-shaped are stripped) and folds it into the error
  and the log. A **silent** tail is itself the diagnosis and says so: a login that
  hangs having printed nothing is blocked on an out-of-band prompt, on macOS a
  Keychain unlock a headless launchd service cannot answer. Discarding this output
  (the old `drain`) was the real gap in diagnosing a stuck login.
  Newer `claude` CLIs (2.1.217+) changed `--claudeai` from paste-code to a
  **localhost loopback** flow (`redirect_uri=http://localhost:<port>/callback`),
  which broke this login: a code redirected to a local port can't be carried to
  another machine. But kunai runs ON that machine, so it **bridges** the callback
  itself. `loopbackTarget` detects a localhost `redirect_uri` in the scraped URL;
  `finish` then does an HTTP GET to that local port (`forwardLoopback`, both
  loopback families tried) instead of typing the code into the PTY, handing the
  code to the CLI's own callback server. `codeFromPaste` accepts a bare code, a
  `code=&state=` fragment, or the whole failed callback URL, and reuses the state
  the authorize URL carried. This preserves the promise: the account owner
  authenticates in **their own browser** (credentials never leave it), only the
  code crosses to the machine running the CLI, and the localhost hop is local to
  that machine, so the two people can be on different networks. Confirmed against
  a real 2.1.217 login end to end (a shared account added on another person's Mac
  whose CLI produced the loopback flow), on top of the unit tests for each piece.
  Why one CLI emits loopback and another paste-code for the same version and
  command is still unexplained: there is no login flag to force paste-code
  (`--claudeai`/`--console`/`--email`/`--sso` are the only ones), so the flow is
  the CLI's own environment-dependent choice, and kunai handles both rather than
  trying to steer it. A loopback login
  can also finish with **no paste at all**: if the browser is on this machine it
  hits the CLI's localhost callback directly and the CLI exits. So a single
  `watch` goroutine per flow owns the PTY, waits for the CLI to exit, and
  `finalize`s the outcome once, registering the account via a callback whether
  the exit came from a pasted code or the browser completing it. `finish` waits
  on that; a `login/status` poll reads it, so the client closes the dialog
  hands-free in the local-browser case instead of waiting on a paste that never
  comes.
  The client surface is `Accounts.svelte` (a dedicated view off the sidebar, NOT in
  Settings): lists accounts with signed-in status and a two-step add flow (name ->
  open link + paste code). Nothing but the URL out and the code in ever crosses
  kunai: the user authenticates directly with Anthropic in their browser and the
  CLI writes its own login into the account's dir. The E2E test that spawns a real
  login is gated on `KUNAI_E2E`.
- `internal/server/usage.go`: the account's subscription quota, the same two
  numbers `claude`'s `/usage` prints, on the dashboard. A `rate_limit_info` frame
  only carries a window's reset time and whether a turn was rejected, so the "how
  full is it" half has to come from the account. There is no daily window; the
  limits are 5-hour and 7-day. We get them by **shelling the CLI**
  (`claude -p --session-id <uuid> /usage`, free: no model call, no tokens) rather
  than by calling the account's HTTP endpoint, and the reason is credentials: the
  CLI already knows how to read its own login, which on macOS lives in the
  Keychain rather than a file. Shelling means kunai never touches that login, so
  it can never rotate a token out from under a running session or drop a field
  and log the account out. The costs are real and accepted: ~2s per poll (hence
  the 60s cache) and prose to parse instead of JSON. Two costs are load-bearing
  and must not regress. **Every `-p` run records a transcript**, so the poll
  passes its *own* uuid and deletes exactly that file (`dropTranscript`); without
  it a 60s cadence buries the Recent list in ~1400 `/usage` sessions a day, and a
  fixed uuid cannot be reused (the CLI rejects it as "already in use"). And the
  CLI prints **no year** on a reset (`Jul 17, 10:29pm (Asia/Kolkata)`), so the
  parse infers the year that puts the reset ahead of now, which is what makes a
  window spanning New Year come out right. It also drops the **minutes on the
  hour** (`Dec 6, 4am`, not `4:00am`), and only the minutes form used to parse,
  so every window resetting on the hour read "reset time unknown" beside rows on
  the same machine that had one (measured on CLI 2.1.325). A window nobody has
  used prints no reset at all (`Current session: 0% used`), which is honest, not
  a gap. `usageRun` is injectable for the same
  reason `guardian.go` has `execRun`: a test asserts the command instead of
  spawning a real claude. It is handed the WHOLE environment (`accountAuthEnv`),
  never kunai's own plus additions, or a kunai launched from inside a Claude
  session reads the default account's quota from that session's account.
  **A quota that cannot be read is classified, never printed raw**
  (`usagetrouble.go`). A signed-out account's `/usage` exits 0 and prints the
  CLI's cost summary instead of quota lines, which reached the dashboard as the
  parser's own phrase, "no usage in CLI output". Prose cannot tell signed out
  from an API key, so a run with no quota lines asks `auth status --json`, and
  `/api/usage` answers with `status` (two words: Signed out, API key,
  Unreadable...), `fix` (what to do, short) and `detail` (the precise reason,
  for a hover); `unavailable` stays as a sentence built from the first two for
  older clients. A settled answer (signed out, API key) is cached for the full
  TTL rather than the 10s failure TTL. Only `"loggedIn": false` is "Signed
  out": an `auth status` that itself fails (a locked keychain, a timeout) is
  "Unavailable" with the CLI's complaint, because telling somebody to sign in
  again to an account that is fine is the wrong fix stated with confidence. Codex and Grok classify the same way
  (`codexSignedOut`, `grokSignedOut`, `grok.IsReauth`), so a dead Grok login is
  "Signed out · run grok on linux to sign in" with the refresh error on hover.
  Every window carries `window_secs`, so a client names it by its length: a
  ChatGPT plan's single ~30-day window arrives in the `weekly` slot and must
  read "Monthly", not "Weekly".
- `internal/usagestats` (+ `internal/server/usagepage.go`, the Usage view): what
  the work **cost**, which is the other half of the question `usage.go` answers.
  The quota meters say whether you can keep going; this says what you have been
  spending it on. It needed nothing to have been recorded in advance, because
  every assistant message in every transcript already carries its own `usage`
  block and model, so the whole page is computed **retroactively** over history
  that predates the feature. The corpus is the constraint (~1.5GB over ~145 files
  across seven accounts here), so a scan is **incremental by byte offset**: a
  transcript is append-only, the index in `<dataDir>/usage-index.json` remembers
  how far into each file the last pass read, and what it keeps per file is
  (day, model) buckets rather than anything proportional to size. It scans one
  file per **session**, not per file on disk, and that is a correctness rule
  rather than an optimisation: an account switch copies the whole transcript into
  the target account's folder, so a conversation that has moved around exists
  under every account it ever ran on, and counting files counts it once per copy.
  One session here sat in SEVEN folders and made up ~1.1GB of a 1.5GB corpus, so
  the page reported $44k where the truth was $11k. `scanHistory` already had this
  problem and already solved it the same way (newest mtime wins: the copies are
  successive prefixes of one another, so the newest is both the account it last
  ran on and the most complete record). Measured on the
  real corpus: 3.2s cold, **1.2ms warm**, a 20KB index. A file that SHRANK was
  replaced rather than appended to (the account-switch copy, and the `/usage`
  poll deleting its own transcript every minute) so its offset is meaningless and
  it is rescanned from zero; a file that has gone drops out entirely. The first
  scan never happens inside a request: it is warmed on boot beside
  `go s.discover(true)`, the endpoint answers immediately with the last report,
  and the client polls while `scanning` is true. Two honesty rules are
  load-bearing and must not regress. The headline is **not a bill** -- everything
  runs on subscriptions, so it is the counterfactual API cost, and the caption
  saying so is part of the number rather than a footnote. And a model with no
  published rate is reported **unpriced**, never folded in at a neighbour's rate
  and never shown as free: its tokens still count, the page states what share of
  the corpus it could not price, and `percent` clamps BOTH ends (`>99.9%` as well
  as `<0.1%`) because 99.93% printed as "100%" beside its own complement as
  "<0.1%" claims exactly the completeness being audited. The agent bar is
  **token** share, not cost share, for the same reason: an unpriced agent
  contributes zero cost, so a cost bar would show Claude at 100% on a machine
  that also ran millions of Codex tokens. Cache tiers are priced apart (5m write
  1.25x, 1h write 2x), so the transcript's own summed
  `cache_creation_input_tokens` is deliberately not what is used, and the cache
  READ discount is per-rate rather than a constant: Anthropic and OpenAI both bill
  a cached token at 0.1x input, xAI at 0.15x, and one hardcoded multiplier
  under-priced every Grok read. Every rate is a published list price read from the
  provider's own page (Anthropic, OpenAI, xAI), not recalled, and the non-Claude
  rows are the sub-200k/272k tier a coding session almost always sits in, so a very
  long context is under-priced rather than over-. A built-in table is still wrong
  twice over -- it goes stale on the next price change and cannot know a model
  released after the binary -- so `<dataDir>/pricing.json` overrides it
  (`{"gpt-6": {"in": 7, "out": 21}}`, prefix-matched the same way, an override
  beating a built-in of the same key). A missing file is normal and a malformed
  one is ignored rather than fatal: a typo in an optional override must not take
  the page down. Anything still unlisted stays unpriced rather than guessed, so
  the honesty rule is unchanged and only the source of truth is extensible.
  The view is a **route** (`/usage`), not a dialog, and that is a fix rather than
  a preference: a modal is for a decision you are making on top of what you were
  doing, and it takes the screen hostage to say so. Usage is a place you read,
  compare and come back to, so being a route buys the back button, a reload that
  lands where you were, a link you can send, and the full width the charts want
  instead of a 720px sheet with the app greyed out behind it. `syncUrl` puts
  Usage AHEAD of the active session (else opening it from inside a conversation
  leaves the address bar on the session and back does nothing), `applyPath`
  checks `/usage` BEFORE `currentPath` (which would otherwise read `usage` as a
  bare legacy session id), and `open()` clears it. It renders in the main pane,
  so `App.svelte`'s phone rule is now `data-full` ("something covers the
  sidebar") rather than `data-has-chat`; `themeColorFor` took the same rename for
  the same reason, since a session was simply the only thing that used to qualify.
  The page's charts are the second sanctioned break in the near-monochrome rule,
  and it is the same break as the first: colour is spent only where it stands for
  somebody else's product, because there it IS the information. Here that is
  load-bearing rather than decorative, since a stacked column split three ways is
  unreadable in three steps of the same gray. `web/src/lib/agentColors.ts` holds
  one hue per agent family in a **fixed order** (colour follows the agent, never
  its rank, so a quiet week cannot reshuffle the stack and repaint what a reader
  already learned), and the values are validated rather than chosen: every
  adjacent AND all-pairs gate passes for the three agents that occur -- CVD dE 9.4
  worst pair, normal-vision 20.9, all >= 3:1 on `--bg`. Two near misses are the
  reason to keep validating: Anthropic's own `--claude` clay (`#d97757`) FAILS
  against Codex's green at dE 4.6 under protanopia, so the chart uses a deeper
  step of that hue, and the obvious blue/violet pairing collapses to dE 1.9.
  Colour is never the only channel regardless -- every segment carries a 2px gap
  in the surface colour, every legend row names itself, and the breakdown table
  repeats every number as text. Two honesty rules joined the existing ones. A
  period-over-period delta is **withheld unless the records reach back through the
  whole prior window** (`comparable`): kunai started recording on some day, and a
  window straddling it is compared against a period that is empty because nothing
  was WRITTEN then, which reported a 155-fold rise in spend on a machine whose
  habits had not changed at all. And a rise past ten-fold prints as a multiplier,
  because "+15418%" is not a number anyone converts; it reads as a bug.
  The page reads the **whole fleet**, not one machine, and that is the default
  once there is one: three machines on a single Claude account are one bill being
  spent three ways, and reading them one at a time is the reader doing the
  addition kunai should have done. It fans out over `app.machines` with
  `Promise.allSettled` (the same shape as `AppStore.refresh`) and `mergeReports`
  folds the `(day, model)` buckets. Two rules make that honest. A machine that
  did not answer keeps its row and is **named on screen**: a fleet total missing
  a machine is a floor, not a total, and silently smaller is the only way these
  numbers can mislead while every one of them is correct. And a **Machine**
  breakdown sits beside Model and Day, because summing is only correct while each
  machine scans its own transcripts: sync `~/.claude` between them (Syncthing,
  Dropbox, a shared home) and the same session is counted once per machine.
  Nothing in a report identifies a session, so that cannot be detected in the
  client -- but two machines claiming a suspiciously identical figure is the
  tell, which is exactly what the breakdown shows. It is the same failure that
  once made the page read $44k instead of $11k, one level up. Note the fan-out
  needs the CORS wildcard, so it works on a tailnet install and NOT in local
  mode, where CORS is deliberately off -- which costs nothing, since local mode
  is by definition one machine.
  The page is a reading surface and **does not follow anything live**, which took
  fixing twice over. `load()` reads `app.machines`, and calling it straight from
  an `$effect` made the machine list a DEPENDENCY of that effect: the app store
  replaces the array on its own poll beat, so every few seconds the effect
  re-ran, blanked `sources` and refetched the whole fleet, tearing the DOM down
  under the reader. The effect now keys on `scope` plus a `fleetKey` STRING of
  machine ids (an array derived changes identity on every repoll even when the
  fleet has not moved) and calls `load()` inside `untrack`. On top of that the
  reports are cached at MODULE scope for `CACHE_MS` (60s, matching
  `usagepage.go`'s own `usageMaxAge`, since the server cannot produce anything
  newer inside that window anyway), so leaving the page and coming back repaints
  from what is in hand instead of blanking to a spinner. The only thing still
  followed is `scanning`, and only while it is true, because a cold first scan
  genuinely does grow. Re-reading is otherwise a button, and its label is an
  absolute time rather than "3 minutes ago": a relative one has to tick to stay
  true, which is the live thing being removed. Measured after the fix: 3 requests
  at first paint and **zero** over the next 40 idle seconds, a hover held for six
  seconds without the chart being rebuilt under it, and no refetch at all on
  leave-and-return inside the window.
- **X-ray** (`internal/usagestats/walk.go`, `xray.go`, `xraysession.go`,
  `internal/server/xraypage.go`, the desktop Usage screen's X-ray tab): where an
  agent's tokens went, as findings ranked by dollars, each with evidence and a
  fix. It is NOT a second transcript walker: `walk.go` is the one walker, and
  the usage scan feeds every line through it, so the usage rows and X-ray's
  per-session summary (`XState`: carried tool results, re-read files, per-tool
  totals, cache misses, the first call's context as overhead, compactions)
  come out of one pass and persist in the same `usage-index.json`. Two facts
  shape it. A model call is a MESSAGE ID, not a line: the CLI writes a line per
  content block and repeats the usage on each, which over-counted the usage
  page 1.9x on a real session, so the last few ids are kept across scans. And a
  tool result is paid for again by every later call until a compaction drops
  it, so "carried cost" is its tokens times the later calls, at the cache-read
  rate, kept exactly in O(1) per call as the tokens live in the segment.
  Subagent transcripts (`<id>/subagents/agent-*.jsonl`) are read with their
  session, from the copy that won the de-duplication; their spend was missing
  from the usage page before. Disk rules, from the owner: the transcripts are
  the database; the index is written only when a scan changed it, at most once
  a minute, by temp file and rename (`minSaveGap`, `Flush` on shutdown); per
  session it keeps top-N bounded lists (~600 bytes a session, ~210KB for the
  whole 3.4GB corpus here). Measured: cold 5.7-8.8s over 3.4GB with the scan
  parallel per file, warm 5-12ms. The summary (`GET /api/xray?days=N`) never
  scans in a request; dated waste (carried, cache-miss premium, context past
  150k) rides on the (day, model) rows so a window counts only its own days,
  and a finding that is a whole-session fact says "whole session, since ...".
  The drill-down (`GET /api/xray/session/{id}`) reads that one transcript on
  demand and keeps nothing (the last one is cached in memory).
- **X-ray export** (`internal/xrayexport`, `internal/server/xrayexport.go`):
  opt-in, off by default, per-call METADATA to the user's own PostHog. `Build`
  is the only place an event is made, field by field from structured values,
  so a prompt, reply, file content, command argument, path, branch, title or
  error text has no field to travel in; `Allowed` lists every key and a fuzz
  test plants secrets in every free-text spot of a transcript and fails on any
  that surfaces. Identifying values are HMAC-SHA256 under a per-install secret
  (never sent), 16 hex chars; `command_name` is the first word's base name
  only and must look like a program (lower case, short), because a token that
  lands first through a typo is not a program. Sends batch to `/batch/`, gzip,
  at most one request a minute, exponential backoff to 30 minutes, nothing
  while the queue is empty. Events live only in memory; the persisted state is
  `xray-export.json` (0600: choice, key, secret, a two-number cursor per
  transcript), written when it changed and at most once a minute, never by a
  machine that never turned export on. History is a button: the cursor's `b`
  is the call count when export was turned on and only "Send past history"
  sends below it, moving `b` once a transcript's history is SENT, and a uuid
  derived from (session, call) makes a re-send after a restart harmless. New
  calls flow through the usage scan's sink (`usagestats.CallSink`), and while
  export is on the existing 5-minute `usagePollLoop` tick runs the warm scan so
  they flow without the page open. The residue: live events queued but not yet
  sent when kunai restarts are lost (a minute's worth, longer during a backoff).
  The key is held by the server, since the server sends; it is never returned,
  only a hint.
- `internal/server/providers.go`, `nativeproxy.go`, `providerlogin.go`,
  `providerlogins.go`: **proxy-backed providers**, so one machine can run
  non-Claude models (Codex, Grok, GLM) without leaving the `claude` agent. The
  whole idea rests on one fact: kunai keeps driving `claude`; only the model
  endpoint it calls out to changes. `claude` honours
  `ANTHROPIC_BASE_URL`/`ANTHROPIC_AUTH_TOKEN` and the per-slot
  `ANTHROPIC_DEFAULT_{OPUS,SONNET,HAIKU}_MODEL`, so pointing it at an endpoint
  that speaks the Messages API keeps every tool, permission, edit, and bash call
  intact and swaps only the brain. A `Provider` (name + base_url + token +
  slot->model map) compiles to a `CLIProfile` whose `Env` carries exactly those
  vars, so it flows through the *entire* existing session/switch/loop machinery
  unchanged; the only special-casing is `isProxyProfile` (true when the env has a
  base URL), which skips the OAuth sign-in preflight and the `/usage` poll.
  `providerProfile` routes a provider one of three ways and there is no fourth: an
  endpoint of its own (GLM, or any non-loopback base_url) is used as given; a
  Codex or Grok model runs on kunai's own proxy for it (`localCodex`/`localGrok`,
  a loopback port in this process); and anything else is pointed at a proxy that
  answers every request with why kunai cannot run it. A loopback base_url counts
  as none, because that is the dead address the old sidecar saved. This replaced
  a **downloaded sidecar** (a 40MB third-party proxy fetched, checksummed,
  codesigned and supervised as a child process) that the native proxies had made
  redundant for sessions while it lived on as a fallback: a model-list request
  from Settings, or saving any Codex/Grok provider, still started it, so machines
  whose providers all ran native downloaded and ran it for nothing, and a kunai
  killed hard left it orphaned on its port.
  `localProxy` (`nativeproxy.go`) **finds the login on every request** rather
  than once at start: a sign-in made after kunai started works without a
  restart (the old proxy kept the first file it found for life), and a provider
  with no login answers at once with how to sign in, as a non-retryable 400,
  because `claude` retries anything else for minutes under "Thinking". The
  lookup is a glob and a stat. `providerlogins.go` is the ONE answer to "which
  login": the proxy and the quota readers both read it, so they cannot drift
  (they had: the Grok quota read only `~/.grok/auth.json` and never saw an
  in-app login). In-app logins live in `<dataDir>/cliproxy/auth`, a historical
  name kept because renaming it would sign everybody out on update. Order for
  Grok: `grok-*.json` (kunai's own sign-in, refreshable), `xai-*.json` (the old
  sidecar sign-in, usable until its token lapses), then the grok CLI's file.
  **The proxies and the quota readers share one token manager per file**
  (`managerFor`). The proxies used to build their own, which for Grok is the
  exact clash its rotation rule forbids: xAI revokes the old refresh token on
  each refresh, so two managers refreshing one file revoke each other. A fresh
  sign-in calls `Forget` on that path so the shared manager rereads it.
  Sign-in from the app (`providerlogin.go`): **Codex** is kunai's PKCE flow
  (`codex/login.go`, localhost:1455 callback or the pasted callback URL);
  **Grok** is xAI's device flow (`grok/login.go`): kunai asks auth.x.ai for a
  code, the person approves it on xAI's page, kunai polls the token endpoint.
  Nothing comes back through kunai and nothing listens on a port, so it works the
  same from a phone; the start answer says `approve: true` and carries the code,
  and both clients show a wait with the code instead of a paste field. The login
  is saved in the grok CLI's own shape (issuer and client id included) because
  that is the shape the refresh can use; discovery endpoints off `x.ai` are
  refused, since the token endpoint is where the secrets go. A provider with no
  working login, or a model kunai cannot run, is refused at session create and
  at account switch (`providerLoginRefusal`, 409) while nothing has started.
  Providers default to `session.ProviderPermissionMode` (auto), and `restart()`
  re-applies it whenever the account is proxy-backed. The native proxies handle
  the CLI's non-streaming Bash safety-classifier call correctly; the cost is one
  extra provider model call for each non-obvious Bash command.
  The composer shows a provider session's real model
  (from `/api/stats` `provider_models`) and lets you switch it
  (`/api/sessions/{id}/provider-model` updates the mapping and respawns), since
  the Claude-tier picker is meaningless there. `codexusage.go` puts a Codex
  provider's ChatGPT quota on the dashboard, the same two numbers Claude shows:
  the proxy exposes no rate-limit info and there is no `codex /usage` to shell, so
  kunai reads the account's OAuth token (the in-app login, else
  `~/.codex/auth.json`) and calls ChatGPT's `wham/usage` backend endpoint, the one
  CodexBar reads. This is the single place kunai reads a login it otherwise only
  shells, and it is read-only, only to show a number.
  Both quota readers **refresh an expired token** rather than sending it, and
  that is not an optimisation: they used to read the file and post whatever was
  in it, so once the access token lapsed they posted a dead one every minute
  forever while the refresh token needed to fix it sat in the same file they had
  just read. On this machine Codex's token expired on Aug 1 and the dashboard
  said "no quota" for a week with everything required to recover sitting on disk.
  The proxies already knew how to refresh, so the readers now share that code
  (`codex.Credentials`, `grok.Token`) rather than keeping a second, dumber view
  of the same file; the manager is shared per path, which for Grok is a
  correctness rule rather than tidiness, since xAI revokes the old refresh token
  on each rotation and two independent managers would invalidate each other.
  The residue: `~/.codex/auth.json` is the codex CLI's file, so `owns` is false
  and kunai's refresh is held in memory only — a restart starts again from
  whatever the CLI last wrote, which is correct but means the refresh repeats.
  A quota that cannot be read **says why, to the person rather than the log**.
  Both caches kept a precise sentence, reported it to the journal, and returned a
  bare nil, so the handler answered "usage not available for this provider" and
  the dashboard printed "no quota" — indistinguishable from "this provider has no
  quota to show", which is the wrong conclusion and the one a reader reaches. The
  reason now rides `unavailable` and the dashboard prints it under the pills.
  The Grok free tier is one of those reasons and is NOT a failure: xAI publishes
  no proactive endpoint for it, so it only appears once a request is refused. The windows
  are placed by length, not a fixed 5h/7d, because a plan varies (a ChatGPT Go plan
  has one ~30-day window); a short one is the session row, a long one the weekly
  row, so the reset time is always honest, and `window_secs` says how long it
  really is so the label is honest too. Confirmed end to end on Codex (login,
  session, model switch, account switch, and a real 17% quota reading) by an
  automated Playwright pass, which also caught the `send on closed channel`
  respawn crash fixed in `driver.go`. **Tested for Codex only; Grok rides the
  same path.**
- `internal/cliproxy/codex`, `internal/cliproxy/grok`: the **native provider
  proxies**, kunai's own in-process replacement for the sidecar it used to
  download, so a Codex or Grok provider needs no 40MB download at all. The whole idea rests on one
  measured fact: the 40MB sidecar IS the Anthropic<->provider translator matrix, so
  embedding its SDK does not shrink anything (kunai 9.3->37.7MB), but porting only
  the ~1500-LOC claude<->responses translator does (+0.41MB). `codex` ports that
  translator verbatim from CLIProxyAPI (MIT; proven against its own golden tests),
  wraps it in an executor (OAuth load+refresh in `auth.go`, the upstream call and
  SSE stream-translate in `proxy.go`), and a native OAuth login in `login.go` (PKCE
  S256 against auth.openai.com, the localhost:1455 callback), so Codex is fully
  sidecar-free including sign-in. `grok` **reuses the codex translator unchanged**,
  because xAI's `/responses` is the same OpenAI-Responses format; it only adds the
  xAI endpoint (`cli-chat-proxy.grok.com`), the grok CLI token (`~/.grok/auth.json`,
  refreshed via its OIDC issuer), and the `xai-grok-cli` headers. `internal/server/
  nativecodex.go`/`nativegrok.go` serve each on a localhost port and `providerProfile`
  bakes it as the provider's `ANTHROPIC_BASE_URL`. They are the only path now.
  Live-proven against real Codex and real Grok:
  single-turn, multi-turn tool use, reasoning-signature replay (Codex accepts the
  replayed signature, so the reference's replay cache is unnecessary here because the
  claude CLI replays reasoning itself), the real `claude` CLI end to end, and a full
  kunai WebSocket + UI session, all with the sidecar never downloaded. Kimi K3 is the
  remaining provider (Moonshot's Anthropic-native `api.kimi.com/coding/v1/messages`,
  the easiest of the three), not built yet.
  **The model pickers read each proxy's `/v1/models`**, which asks the upstream
  (`codex/models.go`, `grok/models.go`). The Codex backend's `client_version` is a
  FILTER, not an identity: it lists only models whose `minimal_client_version` is at
  or below it. Pinned to the user agent's 0.135.0, every current model was filtered
  out, the answer was only the hidden auto-review model, and the menu showed a stale
  built-in list (gpt-5.5/5.4/5.4-mini) the account no longer serves, with nothing
  saying so. The listing now asks with `modelsClientVersion` (999.0.0), drops what
  the backend marks `visibility: "hide"`, and a failed or empty fetch is LOGGED,
  because a fallback that looks like an answer is how this went unnoticed. Grok
  really is one model: the grok CLI's own cache of the same endpoint held only
  grok-4.5.
- **Making pictures** (`internal/cliproxy/codex/imagetool.go`,
  `internal/server/generatedimages.go`): pick Codex in kunai, ask for an image,
  get one. Editing an image you upload works the same way. The premise had to be
  measured, because the obvious conclusion is wrong and was very nearly shipped
  as the answer: Claude cannot draw at all, and the Codex proxy posts to
  `chatgpt.com/backend-api/codex/responses`, which reads like a coding endpoint,
  so the expected verdict was "this needs an OpenAI platform key billed per
  picture, and no subscription covers it". It does not. That endpoint accepts the
  Responses API's built-in `{"type":"image_generation"}` tool on the same OAuth
  token the Codex provider already uses, and it both generates from a prompt and
  **edits** an image handed to it as an `input_image` (the backend reports
  `action:"edit"`). Probed live before a line was written: a 1254x1254 PNG each
  way, billed as ordinary tokens (2326 in / 69 out for a generate), no API key
  anywhere.
  Three facts fix the shape. The **`claude` CLI never asks for the tool**, since
  it does not know it exists, so the proxy adds it on the way out rather than
  passing one through -- there is no amount of prompting that makes Claude Code
  declare another vendor's built-in. It is injected **after**
  `ConvertClaudeRequestToCodex`, not inside it, because that translator rewrites
  any non-`function` tool into a function (the tool loop in
  `translate_request.go`), so a built-in added before translation arrives
  nameless and is refused; doing it in the Codex proxy's own request builder also
  leaves Grok, which shares the translator, untouched. And the picture comes back
  inside a stream the CLI reads as an **Anthropic** response, which has no way to
  carry an image in an assistant message, so it is written to disk and announced
  as markdown -- which cost nothing to build, because `withLocalImages` in
  `Markdown.svelte` already turns `![alt](path)` in a reply into a request to the
  owner-only file route. Inlining it as a base64 data URL would also have
  rendered and was rejected: a megabyte of base64 would enter the transcript and
  be replayed into every later turn's context, a quarter of a million tokens to
  show one picture once.
  Images land in `<dataDir>/generated-images/` rather than the session's working
  directory, and that is forced rather than preferred: the proxy is one
  process-wide server for every session on the machine and the request carries a
  model and messages, not a session id, so it cannot know whose cwd to use. It is
  also the better answer, since a picture is not source and writing one into
  somebody's repository makes their next `git status` a mess they did not ask
  for. `handleSessionFile` gains that directory as a root beside the session's
  own folders and changes in no other way: still owner-only, still images-only,
  still size-capped and symlink-resolved, and still absent from the share gate.
  A **guest** gets a separate route rather than that one
  (`internal/server/sharedimage.go`, `GET /api/share/{token}/image?path=`),
  because before images existed nothing in a shared conversation needed a file
  and every picture rendered as the explained broken frame. It serves ONLY the
  generated-images directory, which holds nothing but what the model drew in the
  conversation the guest is already watching, so it leaks nothing they cannot
  read. The path they send is reduced to its base name and joined to that one
  directory, which makes traversal inexpressible rather than merely refused, and
  the owner's session-folder route stays owner-only and off the gate with its
  test intact. A guest also gets the **same "Working…" line the owner
  sees**: sending left nothing at all between the message and the first token, so
  a turn that thinks for half a minute was indistinguishable from one that was
  never delivered, and a guest has no other way to check. The header dot and the
  Stop button did change, but neither is where somebody looks after pressing
  Send. And a guest with a work link can **send a picture**
  (`internal/server/shareupload.go`), because a screenshot is most of what
  somebody sends when describing a problem. Three rules replace the blanket
  refusal that stood there, and each closes a hole the others do not. **Images
  only**: a non-image upload is copied into the session's working directory so
  the agent can read it, which for a guest is writing a file into somebody else's
  repository, while an image is inlined as base64 and never touches the project
  -- so the safe subset is exactly the one offered. **Only the paired guest**,
  since uploading is sending. And **only ids this link was issued**
  (`guestFiles`), which is the load-bearing one: the uploads directory holds the
  OWNER's files too and an id is all that names one, so an unchecked id is a way
  to have somebody else's screenshot inlined and read back. `redactEvent` keeps a
  guest's own attachments and still strips the owner's, or the message they just
  sent comes back without the picture that was the point of it.
  Two of those rules were enforced on the wrong thing, and a review of the merge
  caught both. **The frame is read for its ids and nothing else**: what decides
  whether bytes are inlined or WRITTEN INTO THE PROJECT is the media type
  `buildContent` branches on, and that one arrives on the prompt frame, which the
  guest writes -- so checking the upload's `Content-Type` and then trusting the
  frame meant images-only was enforced on a field nobody consults. Upload as
  `image/png`, attach as `text/plain`, and the else branch copies the bytes into
  the owner's repository under a name of the guest's choosing and tells the agent
  where they are. `guestFiles` therefore records the whole staged `Attachment`
  and `guestAttachments` rebuilds every one from that record, re-checking the
  type it will actually be read with. And **the cap is spent before the bytes**:
  `g.files.add` used to run after `StageUpload` returned, so a refused upload was
  already on disk with its id recorded nowhere -- nothing referenced it, nothing
  sweeps `uploadsDir` (unlike generated-images), and a paired guest could post
  8MB files past the cap for ever, which is the precise thing `maxGuestFiles`
  exists to prevent. `reserve`/`commit`/`release` take the slot first and give it
  back if the write fails.
  The directory is swept to `imageKeep` oldest-first, because pictures are ~800KB
  and nothing else would ever delete one. `SetImageSaver` is the whole switch:
  with no saver the tool is never offered, so the capability is gated on being
  able to deliver the result rather than on a flag that could disagree with
  reality. Proven end to end through the real app on a real Codex session --
  generate, and edit of an uploaded PNG -- each rendering inline in the chat at
  1254x1254.
- **Agent-drawn charts** (`internal/chart`, `internal/claude/mcp.go`,
  `internal/session/kunaitools.go`, `web/src/components/chart/`,
  `desktop/src/ui/chart/`): the agent draws bar, line, area, scatter and pie
  charts that render natively in the reply, on the web and the desktop. The
  emission is a TOOL whose input is the chart: `render_chart` takes a small
  spec (`type`, `title`, `x`/`y` naming fields with an optional `type`,
  `label`, `unit`, an optional `series` and `stack`, and flat `rows`, at most
  500), validated in Go with every error at once and each worded for the model
  (`internal/chart/spec.go`), so a refused spec costs one retry and the model
  corrects itself. Proven against CLI 2.1.346 (`TestChartEndToEnd`, KUNAI_E2E):
  given only numbers and no tool name, the model drew them, and a spec refused
  as `donut` came back as `pie` on its own.
  The tool is served by an **in-process MCP server**, not a port: the
  initialize request names it in `sdkMcpServers`, and the CLI reaches it with
  `control_request` subtype `mcp_message` (initialize, tools/list, tools/call,
  the tool_use id in `params._meta["claudecode/toolUseId"]`), answered with
  `{"mcp_response": <JSON-RPC reply>}`. A loopback HTTP server via
  `--mcp-config` would also work and was rejected: it is a port anything local
  can call. Two measured facts are load-bearing. The CLI **defers MCP tools
  behind its tool search**, so the model had to think of looking for the
  tool; `_meta["anthropic/alwaysLoad"]` on the tool keeps it in the toolset
  from the first turn. And a description alone does not make it used: one
  system prompt line (`chart.PromptLine`) says the app draws charts and to
  prefer the tool over chart code, ASCII bars or image files; the form
  heuristics (a stat or a table beats a chart, one axis, at most 8 series)
  live in the description.
  The server is a **registry**, because more kunai tools are coming:
  `Manager.RegisterTool(session.KunaiTool{MCPTool, Prompt, AutoAllow})`
  before sessions exist. Every tool is `mcp__kunai__<name>`, one server is
  built per session (so `claude.ToolCall` carries the calling session's id),
  and the tools' prompt lines compose in order ahead of the session's own
  (a worktree's brief), recomposed in `Create` so a respawn never doubles
  them. `AutoAllow` answers the ask in every mode AND ahead of the share
  guard, which is right only for a tool that touches nothing: the guard
  refuses any tool it does not recognise, and a guest asking for a chart of
  the numbers on screen is the feature working. render_chart is the only
  built-in and the only auto-allowed tool.
  **The tool does nothing on this machine**: it validates and answers
  "rendered" or the errors. The drawing happens in each client from the
  tool_use input, which is already on the wire and already in the transcript,
  so there is no new event and a **resumed session draws its old charts for
  free** (seeding carries the call and the answer's error flag;
  `TestSeedCarriesAChartAndItsAnswer`). A chart is **promoted out of the
  collapsed tool group** into the reply at the place it was called
  (`turns.ts` `chartState`, the desktop's `turns.rs` -> `Block::Chart`),
  because it is part of the answer, not a record of the work. A REFUSED call
  stays an ordinary tool card in the group, and an unanswered one draws
  nothing yet (it would flash a spec about to be refused). Each chart has a
  Data table (the table view the dataviz rules require, so no value is
  reachable only by hovering) and its Spec.
  The renderers keep the dataviz mark rules: bars at most 24px with a 4px
  rounded data end and a square baseline, a 2px surface gap between touching
  marks (never an outline), 2px lines, ringed dots, hairline grids, text in
  text tokens never the series colour, a legend for two or more series, and
  hover (crosshair on line/area, the band on bars, nearest point on scatter,
  the slice on a pie). **Three implementations of one arithmetic**
  (`internal/chart/scale.go`, `web/src/lib/chart/scale.ts`,
  `desktop/src/ui/chart/scale.rs`: nice scales, tick labels, value formats,
  ISO dates read as UTC) are pinned to `internal/chart/testdata` -- the
  fixtures carry each spec's derived model (`go test ./internal/chart
  -update` rewrites them; review that diff, it is the contract) and
  `format.json` the formats -- and the Go, web (`node web/tests/chart.mjs`)
  and desktop tests all read the same files.
  The **palette** is the second use of the Usage page's rule and starts from
  its hues: blue, clay, green, violet, magenta (the agent colours), then
  indigo, ochre and teal, in that FIXED order, the same hex in light and
  dark. Validated in order against `#faf9f6`, `#000000` and `#0b0b0c`: every
  check passes, worst adjacent CVD dE 9.4 (green/clay), normal vision 15.9
  (magenta/violet), all >= 3:1. Two caps come from the validator and the
  server enforces them: a scatter puts every pair side by side and only the
  first four slots pass all-pairs, so it takes four series; a pie is a ring,
  so its last slice touches its first, and five slices keep the wrap apart.
  `web/src/lib/chart/palette.ts` and `desktop/src/ui/chart/palette.rs` must
  change together (a desktop test reads the web file).
  **Telegram** gets the title and a markdown table of at most 15 rows inside
  the reply (`internal/telegram/chart.go`), under the strict policy too,
  since a chart is part of the answer rather than incidental spill.
- `internal/delegate`, `internal/session/delegate.go`, `internal/server/delegate.go`:
  **delegation**, the agent in one session handing a task to another account
  or provider set up on this machine (Codex, Grok, GLM, another Claude
  account) and getting the answer back as a tool result. It rests on a fact
  kunai already had: a provider session IS the full Claude Code harness with
  that provider's model as its brain, so a delegation is not a new kind of
  agent but an ordinary session started from a tool call. The CLI's own
  subagents only take Anthropic models, and routing Claude's own traffic
  through a kunai proxy is ruled out because kunai never touches Claude's
  login; this is how the model in front of you reaches a different one.
  Three tools on the shared in-process `kunai` MCP server (the registry
  render_chart uses): `list_delegates`, `delegate {account, model?, task,
  cwd?, mode: read|edit, wait}` and `delegate_status {id}`. `delegate` is
  AlwaysLoad and carries the one prompt line, which says when it helps (a
  second opinion from a different model, a parallel read-only investigation,
  a subscription with headroom) and that it is optional.
  The child is made through the manager and `armSession` like any other
  session, on the account's compiled profile with its provider env, and is
  listed with `Meta.Parent` / `Meta.Delegate` (tagged from the registry, so
  the tool_use id that started it is on the wire). **Read** mode takes the
  reviewer's unattended read-only toolset (`reviewToolset`/`reviewReadable`).
  **Edit** mode makes a new worktree of the caller's repository and allows
  edits there with the shell withheld: unattended Bash can reach past the
  worktree, and the worktree is the whole promise. Only a setup command the
  project DECLARED is run for it, never a suggested one, since nobody is there
  to see it first. A named provider model is baked into that child's env
  only; pinning it on the provider would change its default for every later
  session as a side effect of one tool call.
  The rules, each pinned by a test: **depth one** (a session with a Parent is
  never offered a `TopLevelOnly` tool, and the tools refuse a child anyway;
  Parent rides `spawnSpec`, so an effort change or failover cannot lift it);
  **no guests** (a session with a ToolGuard installed is refused at call
  time, because a guard arrives long after the toolset was fixed);
  **no fallback** (a signed-out or walled account IS the answer: the model
  asked for that model, and an answer from a different one is a lie);
  **stop cascades** (the manager's stop and close hooks reach the registry,
  installed on every session at create so a respawned child keeps them);
  **cost rolls up** (the child's turn cost is added to the parent's next turn
  result and `SpentUSD`, once; an interrupted child's spend arrives AFTER the
  stop settled the run and is billed late rather than dropped). Waiting is
  bounded at 20 minutes, after which the call says "still running" with the
  id; a child that dies without a result is noticed by a liveness tick rather
  than waited out. The registry persists in `delegations.json`, and a run left
  running by a restart is failed on load, never reported as working.
  The answer is collected by a manager-level turn-result hook, not by
  subscribing (a subscriber is dropped for lag, see answer.go) and not by
  the session's answer hook (a respawn builds a new Session and would drop it).
  The app draws a delegate call as a **card in the reply**, promoted out of
  the collapsed activity like a chart and shown while the turn runs
  ("Delegated to Codex · gpt-6.3-astra · Working 1:12"), with Open to the
  child; the sidebar puts a child right after its parent. The guest page
  gets no resolver, so a guest sees the card and no way into the owner's
  other session. Proven end to end against a real CLI: a Claude session
  delegated a read-only question to Codex gpt-6.3-astra, the child appeared
  tagged with its parent, and the answer came back as the tool result.
  Residue: a provider child's cost is the CLI's own estimate at the Claude
  slot's prices, the same number every provider session already shows.
- `internal/review`, `internal/ghapp`, `internal/server/prreview*.go`: **reviewing a
  pull request**. A review is an ORDINARY SESSION (same manager, same socket, same
  sidebar) given a detached worktree at the pull request's head, a prompt, and a
  toolset narrowed to reading. Nothing polls: a review happens because somebody
  clicked. Reviews post through a **GitHub App** so they appear as a bot rather than
  under whoever ran kunai, which is why shelling `gh` was rejected: it authenticates
  as the human. The App has **no webhook** (kunai exposes nothing inbound).
  The engine runs in **phases**, and that is a rewrite of a single-shot design whose
  failure is worth keeping: it asked for everything in one prompt and ended by
  telling the model to "delete the findings you cannot demonstrate", which is the
  author of a claim marking its own homework. The characteristic failure of machine
  review is confident nonsense, and asking harder does not catch it. So:
  **Survey** (what is this change for, where is the risk) -> **Find** (hunt, and be
  generous, because recall is the half that cannot be recovered later) ->
  **Verify** (hand every claim to a `Task` subagent and ask it to REFUTE the thing,
  defaulting to refuted when it cannot be demonstrated) -> **Rank**. `internal/review/phase.go`
  is the state machine and is pure: it takes the text an agent replied with and says
  what to ask next, so the whole progression is testable against fixtures rather than
  a live CLI. `prreviewrun.go` turns the handle.
  Only ONE skip answers the cost objection now: a small change (`worthSurveying`)
  goes straight to Find. There used to be a second, and removing it is the most
  important fix this engine has had. Verify was skipped when every candidate came
  back marked `high` confidence, which asks the finder whether the finder needs
  checking -- the same circularity the single-shot prompt was replaced FOR -- and
  `severityRules` then said the quiet part out loud ("a finding you mark high is
  posted without further checking"), which is an instruction on how to skip it.
  The finder took it: across every review completed under that rule, **5 findings
  out of 5 came back `high` and the verify phase never ran once**, so every card
  in the UI read "Not independently checked" and no reader could tell that from a
  reviewer nobody had asked to check. Confidence is now a report to the reader and
  nothing else, and `needsVerification` is just "is there anything to verify".
  **Verify runs in a session of its OWN** (`startVerifySession`), and that is a
  correctness fix before it is a cost one. Independence is the entire reason the
  phase exists, and running it in the session that produced the findings does not
  have it: that context still holds the reasoning that wrote them, so the model
  orchestrating the check is the same one being checked, agreeing with itself.
  Only the `Task` subagents were ever really independent. The borrowed session
  reads the same worktree on the same account (one `spawnSpec` shared by both, so
  it cannot end up on a different account or with a looser toolset), is
  registered against the SAME `reviewRun` so its answer routes back to the
  review, and is closed the moment it answers. Everything is recorded against
  `reviewRun.owner`, the review's own session: the one `prReviews` is keyed by,
  the one the sidebar shows and the one the view opens. Two consequences are
  load-bearing. `VerifyPrompt` takes the `Request` now, because a fresh context
  has never seen the pull request and the prompt opened with "A review of this
  pull request", which names nothing at all. And `tagReviewRepos` resolves a
  borrowed session through `reviewRuns.ownerOf`, because it has no record of its
  own and would otherwise bring back the phantom-repo bug that function exists to
  prevent, giving the sidebar a heading called "5" for as long as the check runs.
  A session that cannot be created falls back to checking in place: that must
  cost a weaker check, never the whole phase.
  An answer that cannot be PARSED is asked for again once (`Run.repair`,
  `RepairPrompt`, `maxRepairs`) before the review is given up on, because it was
  being thrown away whole over a missing fence: one real run died on "the reply
  contains no review block" after 32 model calls, with the reading done and the
  findings written up in a shape the parser would not take. The repair asks for
  the block ALONE and explicitly does not invite a reconsideration, or the model
  revises its conclusions to satisfy a formatting complaint.
  The diff is written **one file per changed file** at a path mirroring the
  file's own (`prreviewdiff.go`), plus the combined file only when the change is
  under `smallDiffLines`. A single blob can only be read from the top, so on a
  41-file, 9,800-line pull request the reviewer read it four times at byte
  offsets 2020, 3019, 7623 and 9836, and every chunk then sat in context and was
  re-billed on all eighty-odd later model calls: **18.25M cache-read tokens for
  two findings**. Addressable per-file diffs let it read the two files that
  matter and never see the lockfile. The rule for constructing the path is stated
  once in the prompt rather than repeated per row, and `findMethod` now says
  plainly that everything opened is paid for again at every later step.
  The answer hook fires at the end of EVERY turn including
  ones a person typed, so the driver **stops consuming answers once the phases are
  done**, or asking the reviewer a follow-up would be read as a malformed phase reply
  and replace a good draft with a parse error.
  `Task` is deliberately NOT withheld, and allowing it widens nothing: probed against
  a real CLI with `--disallowedTools "Bash,Write,Edit"`, a subagent reported its own
  toolset as Agent, Glob, Grep, Read, Skill, ToolSearch, with no permission denials.
  Bash IS withheld even on your own team's code (a permission mode that runs safe work
  still stops to ask about a risky command, and nobody watches a review by design).
  The withheld list is belt; `reviewReadable` is braces, and the braces are what
  hold. `session.CreateOptions.Unattended` names what a review may use and makes
  the session **answer its own permission asks** -- allow if listed, refuse with a
  reason if not -- so it can never park on a question nobody is there to answer.
  That was not theoretical: `reviewToolset` named the command-running tools of
  the CLI of the day, the CLI grew `Monitor` (which also runs a shell), and a
  review reached for it, was stopped at kunai's gate and sat there for the life
  of the process while the screen reported no findings, because none had
  arrived. **A denylist protecting something unattended goes stale in silence**
  every time somebody else ships a tool, so the rule is stated from the other
  side and the withheld list is now only a way to keep the offer out of the
  model's toolset. Carried by `spawnSpec` like the withheld list, or an effort
  change would drop it. And when something still does block -- a phase runs in a
  session of its OWN, so the ask lands where this screen is not attached -- the
  draft names the session holding it (`blocked_session`) and the view offers to
  go there, rather than showing a review that looks like it is working.
  **The hunt is DELEGATED, one question per subagent** (`findMethod`). Cost in a
  session is roughly (what it reads) x (how many steps come after), because
  everything opened stays in front of it and is re-billed on every later call.
  Measured on one real review: the find phase made **56 tool calls against a
  240k average context -- 13.42M cache-read tokens, $9.49 of a $24.95 review**,
  having been told in as many words to keep its reading bounded. Telling it
  harder is not the fix; the unit has to be smaller. A subagent's context dies
  with it, so the same file costs 1.25x ONCE rather than 0.1x on every remaining
  step, and the verification phase already demonstrates the shape at ~$2 per
  subagent. So the finder stops being a reader and becomes an orchestrator: one
  narrow Task per survey area, the reading where it is cheap, and it reads
  directly only where no area covers or an answer does not add up. Two things
  are load-bearing. It **keeps the judgement** -- it drops duplicates and
  anything whose failure the subagent could not name, because a fan-out that
  relays has nobody accountable for the list. And it fans out **only when there
  are areas**: a change small enough to have skipped the survey is small enough
  to read directly, where paying the fixed cost of a fresh context per file
  would cost more than it saves. Each phase now prices itself
  (`phaseStart.SpentUSD`), so the next version of this paragraph can be written
  from the product rather than from a script over the transcripts.
  **A review that stopped is picked up, not repeated** (`review.Resumed`,
  `prreviewresume.go`). The measurement that bought this: one evening, one pull
  request, four attempts at #7 costing **$45.72, of which $20.77 bought
  nothing**, because every interruption -- a permission ask nobody answered, a
  restart, somebody pressing stop -- threw the survey and the whole find phase
  away with the phase that actually stopped. Nothing about that was necessary.
  The phase machine is a pure reducer, so a run IS its phase plus what the
  phases before it produced; the survey was already on the record, and the
  CANDIDATES are now written at the phase boundary rather than held in the
  in-memory run (which is the same "unify execution state and business state"
  the 12-factor agents write-up names, and the reason this was impossible
  before). A review that stopped in `verify` therefore resumes by asking exactly
  one question, in a session that never needed the find phase's context anyway:
  measured against the same pull request, ~$11 instead of ~$25, with the earlier
  reading kept. Deliberately a BUTTON and never automatic on boot: a resumed
  review spends real money unattended, and one that stopped may have stopped
  because it was going wrong. The offer NAMES what it keeps
  (`candidates_kept`), because "resume" alone asks to be trusted about the one
  thing somebody is worried about. The diffs are written into the checkout again
  first, since they are files in a worktree that may have been swept, not state
  of their own.
  **Stopping a review is a property of the RUN, not of a turn**
  (`prreviewstop.go`). There was no way to stop one at all, and the obvious move
  -- open the conversation and press Stop -- looks like it should work and does
  not: that interrupts the running TURN, and the answer hook fires at the end of
  every turn and feeds the next phase in, so the review carries on with the Stop
  button apparently doing nothing. So `reviewRun.cancelled` is set first, under
  the run's own lock, and checked at the one place that decides whether to ask
  for another phase; only then is anything interrupted. Both halves are needed:
  without the flag the next phase starts anyway, and without the interrupt the
  turn in flight burns quota to the end. What was found so far is deliberately
  NOT kept, because unverified candidates presented as a review is the exact
  thing the engine exists to prevent, and the conversation still holds them for
  a reader who wants them.
  A finding carries **severity and confidence as two fields**, because they answer
  different questions -- how bad if true, how likely to be true -- and one score can
  only lie about one of them. Severity is what gives the review a shape; without it a
  reader faces a dozen identical cards in emission order with nothing saying which is
  the data-loss bug. A verdict may **lower** a severity or confidence and never raise
  either, so verification restrains claims instead of giving each a second chance to
  inflate. An unrecognised severity sorts LAST and normalises to `major` (the middle
  rung); an unrecognised confidence normalises to `medium`, never `high`, because
  `high` is what SKIPS verification.
  Two index-mapping hazards are pinned by tests, both silent and both posting the
  wrong thing: a verdict echoes its claim's `file`, so one that has drifted onto the
  wrong claim is discarded rather than refuting an unrelated finding, and edits are
  applied BEFORE the keep-filter, since filtering first shifts every edit onto its
  neighbour. Editing may change only the words and the severity: the anchor decides
  which line of somebody's pull request a comment lands on and stays server-side.
  What verification refuted is **kept and shown**, collapsed, with reasons
  (`DroppedList.svelte`). Three findings from a reviewer that dropped four is a
  different thing from three findings from one that only found three, and nothing
  else can tell them apart. This was lost when the surface was rebuilt as the
  three-column workspace -- `ReviewDraft.svelte` had rendered it and nothing took
  it over -- and the case where it matters most is the one with NO findings: a
  real run over 127 files found three things, the check refuted all three, and
  the screen said "Nothing worth reporting" and dropped the summary too. Ten
  minutes of reading, a summary that named the one thing it would fix before
  merging, and three refutations, reduced to two lines that read as a clean bill
  of health. So the empty state now carries the summary and the dropped list, and
  `emptyHeadline` refuses to call three refuted candidates "nothing".
  `ReviewView.svelte` is the only review surface (`ReviewDraft.svelte` is gone: two
  implementations of one thing is how they drift, and these had). **The server
  says whether a review is running**, on the draft (`running`, `stopped`), and
  the client must never infer it from the session, in either direction: a
  finished review reopened later reports `starting` while it resumes, and the
  verification phase runs in a session of its OWN, so the session this screen is
  attached to is IDLE for the whole of it. Reading that idle session made a
  review three minutes into checking a 122-file pull request render the empty
  state -- "Nothing worth reporting", with a button offering to post that to
  GitHub as the review. A clean bill of health is the one answer a reviewer must
  never give by accident, so there are three states and not two: `reviewInFlight`
  says the record never produced an answer, the runner registry says something is
  actually driving it, and a review with the first and not the second (kunai
  restarted mid-phase) is neither running nor a review of anything. It says so,
  and it cannot be posted. The running screen also explains its own quiet during
  the check, since nothing streams from a session that is not doing the work.
  The verdict counts the EDITED severity, or overruling the only blocker still
  announces a blocker.
  Whether a session IS a review rides on the session list (`Meta.Review`,
  `HistoryEntry.Review`, both tagged in `tagReviewRepos`/`handleHistory` off the
  map those loops already walk), because it decides which whole SCREEN renders
  and a question the client has to ask over the network is one it cannot answer
  at first paint. It used to probe `/review` per session and default to "not a
  review" while it waited, so opening a finished one showed a dead transcript --
  "this session has ended", offering a Reopen that cannot work, since the
  checkout a review reads is swept when it finishes -- and became the review a
  round trip later. The probe stays as the fallback for a session neither list
  has yet, and while NOTHING knows, nothing renders: a blank moment is honest
  and the wrong screen is not. Pinned by a smoke test that answers `/review`
  slowly, which is the only way this bug is visible at all.
  **A finished review can still be asked things** (`prreviewreopen.go`,
  `POST /api/sessions/{id}/review/reopen`). Its session ends -- Done, or a
  restart -- and the draft outlives it on purpose, so Ask opened a transcript
  with a dead composer and a Reopen underneath that answers "cannot tell which
  folder this session ran in": a review runs in a throwaway checkout that is
  swept when it ends, so the transcript's own cwd is gone and the ordinary
  reopen cannot work. Everything needed is on the record, and one fact makes it
  cheap: **a resumed session keeps its id** (`manager.go`: `id := opts.Resume`),
  so the record needs no rekeying and the draft, the verdicts and the posted URL
  still point at the same place. The checkout is remade at the commit that was
  READ, at the same deterministic path -- which is load-bearing rather than
  tidy, since a conversation lives in a folder named after the directory it
  happened in (`~/.claude/projects/-home-ninja--kunai-nightly-worktrees-kunai-review-6`),
  so a checkout remade anywhere else resumes nothing. It comes back under the
  same withheld tools it ran under, or a reopened review would quietly be a
  different thing wearing the same name. `Ask` calls it unconditionally (it is
  idempotent: a live review answers with its own id) and then SWAPS THE
  CONNECTION, because this tab's socket gave up the moment it 404'd and never
  retries by design. `prReview.CLI` records the account, since the transcript
  lives in that account's config dir and the reviewing account may have changed
  since. Proven end to end against a real CLI: a swept checkout, reopened, its
  model still answering from the conversation it had before.
  Reviews were also **invisible in Recent**, which is where somebody goes
  looking for a finished one. `probeTranscript` drops a session nobody ever
  asked anything, and skips a first prompt starting with `<` as harness
  boilerplate -- but every review prompt is wrapped in `<kunai-review>` and every
  loop iteration in `<loop-iteration>`, so both whole classes were filtered out
  as machinery (`ourWrapper` is the exception). A review row then opens the
  FINDINGS rather than resuming: the draft is what somebody came back for, and
  resuming would spend a CLI boot to reach the same screen and fail anyway on a
  cwd that is no longer there.
  **A pull request that moved is re-anchored, not refused** (`reanchor.go`).
  Posting used to stop dead with "#5 has moved on since this review (now
  8c802e4d); review it again before posting", throwing away a review that cost
  minutes and dollars over a commit that in the ordinary case touched no line any
  finding was about. A finding is about a line of CODE; the line NUMBER is only
  how GitHub is told where to put the comment, and it is the only part a push
  invalidates. So `finishReview` records `Finding.Quote`, the text of the lines
  each finding anchors to, captured from the diff that was READ (the only moment
  it is still in hand), and posting finds that text again in the current diff and
  moves the comment onto it. A rebase that shifts everything by twelve lines then
  costs nothing. Ambiguous text takes the nearest match, since lines shift by a
  few rather than teleport. Only a finding whose code has genuinely changed is
  held back (`Finding.Stale`), demoted to the summary saying so rather than
  posted onto whatever now occupies its old line, which is the one case the
  refusal was really protecting against and is a property of one finding rather
  than of the whole review. Permalinks still point at the commit that was read,
  because that is where the code a finding describes actually is, while
  `CommitID` becomes the CURRENT head, because that is the diff the line numbers
  now refer to. A review whose head moved says so in its body (`MovedNote`): the
  author is entitled to know an older commit was read, since that is the one
  thing that could make an otherwise correct finding wrong.
  A second click **joins a review only while it is still working**
  (`reviewInFlight`). It used to join any review whose SESSION was live, and a
  finished review's session stays live by design, so asking for a fresh review
  after a push handed back the old draft at the old commit -- exactly when a new
  reading is most wanted.
  The dashboard row reads its review state from the SERVER
  (`prSummary.Review`, from `prReviewStore.latestFor`), never from state the
  component holds. It used to remember a review only in a local map, so it knew
  about one just while that tab stayed open: a refresh, or opening a session and
  coming back, put "Review" back on a pull request that already had one, and
  clicking it started another whole reading. That is minutes of work and real
  quota spent because a button forgot. The row says what a finished review FOUND
  ("3 findings", "Nothing found") rather than "ready", since the count is the
  only thing that says whether it is worth opening, and a review of an older
  commit offers a fresh reading instead of pointing at a stale draft. The card
  follows a running review on a 5s poll and stops the moment none is running;
  it used to say "Reviewing" for ever, because the list was re-read only when the
  repositories changed. Every request goes through `fetchQuery` (`keys.pulls`,
  `keys.githubApp`), because **Home is mounted twice** (the dashboard and the
  sidebar's compact copy) and each fetch was therefore firing twice against
  somebody's GitHub rate limit -- the same trap the usage meters hit, with the
  same fix. Measured after: 1 App call and 1 listing per repo at first paint, 0
  over the next 20 idle seconds.
  The surface is a **three-column workspace**, implemented from a design in the
  owner's Claude Design project rather than invented here, and it is the one
  screen in kunai with a register of its own. Its tokens live in
  `web/src/review.css` scoped to `.rvx`, NOT in the app palette: the review
  earns an accent (`#ff6a3d`) because it is a workspace rather than a
  conversation, and scoping is what keeps that accent out of the sidebar and the
  composer. The accent is spent narrowly -- the mark, the active queue edge, the
  lines a claim is anchored to, the severity chip -- and blue (`#6e9bff`) means
  ACCEPTED and means a patch, which are the same idea: something you are going to
  do. Type is Inter + JetBrains Mono (the design asks for Inter Tight; the
  condensed cut is not vendored and -0.02em of tracking buys most of it).
  Each column answers a different question. `QueueRail` says where you are in a
  fixed list and collapses to numbered STUBS rather than to nothing, because
  losing your place costs more than the 272px; it also carries **checked and
  clean** (`review.CleanAreas`: survey areas that produced no finding), which is
  the half of a review that normally goes unsaid and the only thing that tells a
  thorough reviewer from one that stopped. `FindingPane` is the reading, stacked
  rather than one-at-a-time, with the active finding chosen by SCROLL POSITION
  (topmost past a reading line -- nearest-to-centre flickers on a finding taller
  than the window). `DetailRail` answers the four questions a reader has once
  they believe a claim, in order: what would I change, what checked it, who can
  reach it, what do I do.
  Three of those four are new on the wire. `Finding.Grounds` is labelled rows
  (TRACE / CALLERS / TESTS) rather than a paragraph, because two findings can
  only be compared when both answer in the same shape; `Finding.Impact` is who
  can reach it, what it reaches and what fixing it costs, which is what turns a
  list of true statements into an order to work in; `Finding.Short` is the claim
  in a handful of words, ASKED FOR rather than truncated, since a title cut at 40
  characters loses its verb as often as not. The **patch is computed, not asked
  for** (`review.PatchFor`): the lines a finding is anchored to are the before
  and the suggestion it already produced is the after, so only `FixTitle` is a
  new ask. Asking a model for a diff it could derive pays twice for one fact and
  gives it a second chance to disagree with itself.
  A patch shows only what CHANGED (`trimCommon`), and that is the difference
  between a patch and a restatement: a model asked to replace lines 196 to 202
  hands back all seven with one line different, so the naive version printed
  seven removals and seven near-identical additions, thirty wrapped lines in a
  344px rail with the reader left to spot the difference a diff exists to point
  at. The trim is whitespace-insensitive at the edges, because a suggestion is
  often the same code re-indented and a diff reporting eight changed lines when
  only the tabs moved is worse than none. Past `maxPatchLines` there is no
  patch at all: a suggestion that large is not the small, local, unambiguous fix
  the prompt asks for. Likewise a grounds row is a PHRASE (`maxGroundValue`),
  not a paragraph -- a 400-word value in a 344px panel with a 70px label column
  is a forty-line ribbon that makes the rows beside it unfindable, and long
  prose belongs in the pane behind the disclosure, which is gated on the prose
  existing and NOT on the rail having rows. And the margin the whole patch
  shares is stripped (`stripCommonIndent`, mirrored client-side in
  `reviewDeck.dedent` for a suggestion shown as text): code four levels deep
  spends a quarter of a 344px line on indentation before it says anything, and
  the relative indentation inside the patch is the only part carrying meaning,
  so the longest common WHITESPACE prefix goes, compared character by character
  so a tab is never taken for a space.
  Every panel answers from **whatever the record holds, and none of them may
  report a missing FIELD as a missing ANSWER**. The rail used to give up when a
  finding had no patch, no grounds and no impact, and print "no suggested
  change, nothing recorded about what checked it" into an otherwise empty
  column -- about a finding an independent pass had tried to refute and failed
  to, carrying a thousand words of evidence and a confidence the rail showed
  nowhere at all. Three of the four questions had answers under other names. So
  `checkRows` always reports whether verification ran (the single most useful
  thing about a claim, and the one thing prose cannot say) and the finding's own
  confidence, which is half its judgement and had no home on screen; a
  suggestion the server could not turn into a diff is shown AS TEXT (`fixOf`)
  rather than vanishing, since it is the answer to the panel's own question; and
  only a finding that genuinely offers no fix says so, in one line. **Ask is on
  every finding**, in the decision area rather than inside the patch panel,
  because a finding with no suggested fix is if anything the one most worth
  arguing with, and those were exactly the ones that had no way to.
    The patch can be **applied**, with copy beside it (`review.ApplyTo`,
  `prreviewapply.go`). This replaced a "copied, never applied" rule whose
  reasoning is worth recording as a mistake: a review runs with Write, Edit and
  Bash withheld, and a button that writes to the tree looked like a hole in
  that. Wrong ACTOR. Those tools stop the MODEL editing on its own initiative in
  a job nobody is watching; this is a person who has read the finding, read the
  diff and pressed a button, and refusing them on the model's behalf left the
  one screen whose entire job is deciding what to do about code unable to do
  anything about it. What does have to hold is that the change lands on the code
  the finding is about and NOWHERE else, and a line number cannot promise that,
  because the file has moved on since the commit that was read. So it is matched
  on TEXT, the same way posting is: `Finding.Quote` is found again in the file
  (nearest occurrence wins, trailing whitespace ignored) and a file that no
  longer contains it is refused with that as the reason, rather than written at
  a stale number. It writes to the working checkout, not the review's throwaway
  one (which is deleted), and it does **not commit**, so `git diff` is the whole
  record of what the button did and undoing it is one command somebody already
  knows. The path goes through `pathguard` and a finding whose file resolves
  outside the repository is refused, which is what makes writing files from a
  model's output acceptable at all; the client echoes the finding's file back
  with its index, so a stale page cannot apply one finding's fix under another's
  name.
  Verdicts are **accept / dismiss / undecided**, and the load-bearing rule is that
  an UNDECIDED finding is SENT. Silence is not a dismissal: a reviewer that
  quietly dropped everything you had not got to would be worse than one that
  posted too much, because you would never learn what it found. Dismissing is the
  deliberate act and the only thing that removes a finding. All of that
  arithmetic is `web/src/lib/reviewDeck.ts`, pure and unit-tested, because these
  numbers choose what lands publicly under a shared bot identity.
  Fetching goes through `DraftResource` (`lib/reviewQuery.svelte.ts`) on the
  shared cache: deduped in flight (the view re-reads when the session goes idle,
  which is exactly when the session poll fires), kept across a visit, and able to
  tell `pending` from `stale` -- a skeleton belongs on "nothing yet" and never on
  "refreshing behind what you can already see", which is what makes a poll
  flicker.
  **Setup is verified against GitHub before anything is written** (`githubverify.go`).
  Checking only that the PEM parses passes for a key from a different App, for the
  right key with the wrong id, and for an App installed nowhere, so all three reported
  "Configured" and failed later as a raw error on the dashboard. `Whoami` proves the
  id and key belong together; `Installations` answers the step everybody misses, since
  registering an App and installing it are separate actions. The three outcomes need
  three sentences: a pair GitHub refuses is refused while the fields are still on
  screen, an App installed nowhere saves with a link to install it, and an unreachable
  GitHub saves too and says so, because refusing there sends somebody to re-paste a key
  that was always correct.
- `internal/checkpoint` (+ `internal/server/checkpoints.go`): **undo for a turn**.
  Before the CLI sees a prompt, the session's working tree is snapshotted into a
  commit on a shadow ref (`refs/kunai/checkpoints/<sid>/<seq>`) through a
  throwaway index seeded from HEAD and `git add -A`, so the user's index, tree and
  HEAD are never touched. That runs on EVERY turn, on whatever folder the session
  is in, with nobody watching, and it once took the machine down: the kunai
  checkout held ~90GB of untracked, un-ignored `desktop/target-*` build output, so
  every turn hashed it, `.git` grew to 16GB, the git children took all 15GB of RAM
  and the kernel OOM-killed inside `kunai.service` four times in an hour, taking
  every session with it each time. Three rules close it, and each covers a hole
  the others leave. **A capture is measured before anything is hashed**
  (`size.go`): `ls-files -m` plus `ls-files --others --exclude-standard`, sized
  by `Lstat`, stopping (and killing the listing) the moment it passes
  `MaxCaptureBytes` (256MB) or `MaxCaptureFiles` (20k), since a turn's real work
  is kilobytes and anything past that is output somebody forgot to gitignore.
  Both caps are needed: bytes catch one huge file, the count a node_modules-shaped
  tree whose bytes look harmless. The turn then goes on with no checkpoint, and
  ONE log line per session names the biggest directories (`Survey`, a full
  list-and-stat pass, off the turn path) so the owner knows what to ignore; the
  refusal alone names only the first offender in path order. **Every git child is
  bounded** (`run.go`): a context deadline that KILLS it, its own process group so
  the helpers it forks die too, and nice 19 plus the idle IO class on Linux. The
  old code stopped WAITING after 20 seconds and logged "proceeding without
  waiting", which read as a timeout and was not one: the git kept running in the
  background, and the next turn started another. **One capture per session at a
  time**: a turn that starts while the last capture is still running is skipped,
  never stacked. A skipped turn is recorded with its reason, and the revert
  endpoints answer "no checkpoint for that turn: <why>" rather than the bare
  fact, so undo that is off says so and says what to do about it. `Restore`
  captures a safety snapshot first, so an oversized tree also refuses the revert:
  a hard reset with no way back is not one to make on somebody's behalf.
- `internal/project`: reads a directory into the description a session hands a model
  (`Scan` -> `Info`, `Info.Brief()`): layout, language mix, git head from `.git`,
  the files that name it. It never opens the code, and the walk skips `.git`,
  `node_modules` and friends and is capped, because it runs while someone waits.
- `internal/preview` (+ `internal/server/preview.go`, `previewforward.go`,
  `previewcwd.go`): **seeing what the agent built**. kunai could always say what
  an agent WROTE and never what it MADE -- the agent ends a task by running the
  thing (`npm run dev`, a docs server) and that is a port on a machine you are not
  sitting at. The package answers which ports are listening and whose they are;
  `previewforward.go` binds the SAME port on the tailnet address and splices TCP,
  so a phone can open it.
  Two attribution facts are load-bearing. Ancestry ALONE is wrong for the main
  case: the agent backgrounds the dev server, the shell exits, and the kernel
  reparents it to init, severing its chain to `claude` -- so `OwnedBy` matches by
  ancestry **or** by working directory (`withinDir`, compared segment-wise so
  `/home/me/app2` is not inside `/home/me/app`).
  But that rule is only as good as the directory, and it must be **refused for a
  container** (`attributableDir`): a session started in the HOME directory
  matched every process under home, which on a personal machine is nearly all of
  them. Observed live -- a session opened in `/home/ninja` offered `:8443 kunai`
  and the two ephemeral ports of the other instance's native Codex and Grok
  proxies as previews to share. Home, anything above it (`/home`, `/Users`) and
  the filesystem root attribute nothing and leave ancestry to work alone, which
  is the same distinction the sidebar's grouping had to learn: `~/coding` is
  where codebases live, not a codebase.
  And **another kunai is never a preview** (`isOurs`). `selfPID` covers this
  process only, which was enough until a machine ran two of them -- and the
  nightly channel is *designed* to sit beside a stable install, so two is the
  ordinary state of a developer's machine. Matched on process name, the one
  identifier both listener backends produce, against this binary's own base name
  plus the `kunai` prefix (the channels are `kunai` and `kunai-nightly` by
  design). It is a superset of the `selfPID` rule and keeps its load-bearing
  property: the **socket** is skipped, never the port, or a forwarded preview
  (two listeners on one port) would lose its row the instant you shared it.
  And **a test run is nobody's dev server** (`isTestBinary`): `go test ./...`
  compiles each package to `<pkg>.test` and a suite with an httptest server binds
  a real port for the seconds it takes, which kunai caught and offered as a
  preview to share -- a link to a process that had already exited. Matched on the
  toolchain's own `.test` suffix rather than a guess.
  And **do not go back to lsof for the socket list on Linux.** That was the
  original source and it silently went blind: a real `next-server` holding
  `*:3000`, owned by kunai's own user, with a readable `/proc/<pid>/fd/22 ->
  socket:[N]` and an entry in `/proc/net/tcp6`, produced **zero** rows from
  `lsof -i -P -n` and from `lsof -p <pid>` while lsof listed kunai's own sockets
  in the same run -- so the card was empty for exactly the case the feature
  exists for, with nothing wrong in the attribution logic. Reproduced twice on a
  real Next.js dev server. `listen_linux.go` therefore reads `/proc/net/tcp`
  and `/proc/net/tcp6` directly (state `0A` = LISTEN), decodes the hex address
  into a real `net.IP` so `::1` and IPv4-mapped loopback need no special case,
  and maps socket inode -> pid by walking `/proc/<pid>/fd`, which is what `ss`
  does. Proven side by side against lsof on the failing machine: 8 servers vs 7,
  the difference being the one that mattered. lsof stays as the fallback and is
  still the only path on macOS (no `/proc`), which is why `Listeners()` returns
  an `ok` bool -- "I cannot look" and "nothing is listening" must never collapse
  into the same answer, the same rule `scanPeers` learned in `discover.go`.
  Three more that were shipped wrong once each. The link is **always `http://`**:
  taking the scheme from `-public-url` produced `https://host:3000`, because that
  origin is https only since kunai terminates TLS on its OWN port with a
  tailscale cert -- one port over sits a plain dev server, and the forwarder is a
  raw TCP splice that adds no TLS, so the phone got `ERR_SSL_PROTOCOL_ERROR`
  (OpenSSL: "wrong version number"). Only the hostname is worth taking from the
  origin. kunai's own listeners are excluded **by pid** (`preview.selfPID`),
  never by port: forwarding a preview makes kunai a second listener on that same
  port, and since entries collapse by port, a port-based exclusion deleted the
  row the instant you shared it -- still forwarded, with the Stop button gone
  with it. And the process name comes from `/proc/<pid>/cmdline`, because `comm`
  is truncated at 15 bytes (`TASK_COMM_LEN`) and rendered Next.js as the
  baffling `next-server (v1`. The card is width-matched to the composer
  (`max-width: 720px`), which `.actionbar` in `Chat.svelte` had already learned:
  full-bleed, it hangs off both sides of the field it sits above.
- `internal/server`: REST, WS, and the embedded PWA. `history.go` scans
  `~/.claude/projects/*/<sessionId>.jsonl` transcripts for the Recent list and
  parses them into seed turns on resume (that is why resumed sessions show their old
  conversation and tool outputs: `--resume` alone loads model context but never
  re-emits messages). The Recent scan **remembers each transcript's probe** by
  size and mtime (`historyprobe.go`), because every client polls `/api/history`
  and the probe (sixty head lines decoded plus a 128KB tail) only changes when the
  file does: measured on the real corpus, 50ms and ~37MB allocated per request
  became 3.8ms and under 1MB. Only the file's own bytes may feed the memo;
  `projectDir`'s existence check runs on every scan, after it, so a deleted
  folder still drops out of a heading at once. Resume seeding is **tail-capped** (`seedTailBytes`,
  `transcriptTail`): only the last few MB of the transcript are read, aligned to a
  line start, so resume time stays constant as a session grows. Parsing a 69MB
  transcript in full took ~1.8s of synchronous handler time (two scans) and was
  the whole "resume is slow" delay; the client only mounts the trailing window
  anyway, so the tail is all a reopen shows. Scrollback past the tail is **paged
  in from disk on reverse scroll**, not lost: hello carries `hist_before` (the
  byte offset older history begins before, from `loadTranscriptSeed`), and
  `GET /api/sessions/{id}/history?before=<n>` (`handleOlderTurns`) returns the
  previous `histChunkBytes` slice parsed into the same app events a live seed
  emits (`session.SeedEvent`, shared so paged and seeded turns render identically),
  plus the next older cursor (0 = start reached). `ChatConnection.loadOlder`
  prepends them and `Chat.svelte`'s `maybeReveal` triggers it at the top of the
  window; byte-offset pages tile `[0, hist_before)` with no gap or overlap against
  the seed (`TestReverseScrollPagesEveryOlderTurn`). The one remaining trade: the
  overhead measurement only sees compactions inside the tail (an older one
  re-measures live at the next compaction).
- The changed-files review is **client-side and per-query**, not a server endpoint:
  `web/src/components/TurnChanges.svelte` renders what each query changed straight
  from that turn's Edit/Write/MultiEdit tool inputs (`fileEditsOf` in `toolMeta.ts`).
  See the "Rich chat rendering" section. An earlier git-shelling model
  (`internal/server/review.go`, a `/changes` + `/diff` endpoint pair diffing the
  working tree against a base commit) was removed: it read as one session-wide blob
  and went "Clean" the moment the work was committed, when what was wanted was
  always "what did *this query* change". The locally-built `/kunai` binary is still
  gitignored so it never shows as a phantom untracked change.
- `web/`: Svelte 5 (runes: `$state`/`$derived` in `.svelte.ts` stores), Vite plus
  vite-plugin-pwa with `injectManifest` and a hand-written `src/sw.ts`.
- `internal/server/stats.go` is cross-platform (disk via `syscall.Statfs`,
  versions); memory, uptime, and load are platform-split into `stats_linux.go`
  (`/proc`) and `stats_darwin.go` (`sysctl` plus `vm_stat`, called by **absolute
  path** because launchd's minimal PATH lacks `/usr/sbin`).

## Rich chat rendering

The web client renders the conversation richly from data already on the client
(tool inputs) plus tool results streamed from the driver:

- **The conversation is in the desktop's shape.** A reply is marked with the
  answering agent's mark in a tinted square in the gutter (leading the reply on a
  phone), your own message is the warm `--me-bg` bubble, the composer row is the
  desktop's quiet pills (mode sliders, model with its brand mark, effort in grey,
  account) with Send and Stop in clay, and on a wide screen the session's actions
  are icons in one hairline pill, as in the desktop's top bar. A subagent's trace
  (`AgentTrace.svelte`) is **summary first** (`lib/traceSum.ts`, the desktop's
  `tracesum.rs`): NOW, the counts, CHANGED / READ / RAN, then the latest seven
  steps with Show all. A **long paste** (over 20 lines or 2000 characters,
  `lib/paste.ts`, the desktop's `paste.rs`) is a chip in the composer, sent after
  the typed words under a `Pasted text:` heading in a fence longer than any it
  contains, and shown as the same chip in the sent bubble (`splitPastes`); a staged
  paste counts as a draft for the reload guard.

- `web/src/components/Markdown.svelte` highlights fenced code with `highlight.js`
  (a curated language set; the theme lives in `web/src/hljs-theme.css`) and adds
  a copy button. The in-flight streaming block
  renders unhighlighted for speed (`live` prop); committed blocks highlight once via
  a pure `$derived`.
- **A tool that returned a picture shows the picture.** Reading an image rendered
  as the literal text `[image]`, which is the marker the driver leaves where the
  bytes were -- right on the wire and useless on screen, and worst in exactly the
  case kunai exists for, looking at a machine you are not sitting at. Nothing has
  to be sent to fix it: the file is on that machine and the file route already
  serves it, the tool's own **input** says which file (the result carries no
  name), and the marker says there was one. `claude.ImageResultMarker` and
  `IMAGE_RESULT_MARKER`/`imageResultPath` (`web/src/lib/toolMeta.ts`) are the two
  halves of that contract, pinned by a test on the Go side. Both halves are
  required: the marker alone cannot say which file, and a path alone would draw a
  frame around any Read of a `.png`. The extension list mirrors `imageTypes` in
  `sessionfile.go` so the frame is never drawn around a request the route will
  refuse. The **honest limit**: that route is confined to the session's own
  folders, so an image the agent read from outside them (a screenshot in `/tmp`)
  is a 403 and renders as the explained broken frame rather than the picture.
- **An image in a reply is a thing you can use**, not just something that paints.
  `withImageFrames` (in `Markdown.svelte`) resolves the src as before and then
  wraps every image in a `<figure>` with a caption and a hover toolbar: expand
  and download. Rendering it was only half the job -- a picture arrives at
  whatever size the model drew it, inside a message column narrower than that,
  and the one thing you want to do with a picture somebody made for you is keep
  it. Inline height is capped (`460px`, px not vh so a phone's address bar hiding
  cannot resize it) so one image cannot push the rest of the reply off screen;
  full size is one click away.
  Four things are load-bearing. The frame is built from **real DOM nodes** and
  the caption is set with `textContent`, because alt text is model-written prose
  and string-concatenating it into markup is how a caption becomes an injection.
  The actions are wired by **delegation** in the component, for the same reason
  the code-copy button is: figures live inside `{@html}`, so there is no
  component per picture to hang a handler on. `lib/lightbox.svelte.ts` is a
  module-level store with ONE `<Lightbox />` mounted per entry point (App and
  Share), because Markdown renders once per assistant block and dozens are on
  screen at a time -- per-message overlay state would mount dozens of key
  handlers each with its own idea of whether it is open. And `saveImage`
  (`lib/imageActions.ts`) **fetches the bytes and saves a blob** rather than
  pointing an `<a download>` at the URL: the download attribute is ignored
  cross-origin, and cross-origin is the ordinary case here, since a session on a
  peer machine is served from that machine's origin while the app came from the
  hub. Left as a plain link, Download on a peer's image navigates away from the
  conversation instead of saving. It falls back to a plain link when fetch is
  refused, which is better than a button that appears to do nothing.
  The saved file is named from the `path` query parameter rather than the URL
  (`fileNameFor`), because every image in a session shares one route and a name
  taken from the path segments would call all of them "file". A picture that
  will not load is **marked and explains itself**: the file route refuses
  anything outside the session's folders (403) or that is not a raster image
  (415), and the browser's broken-image glyph says which of those happened not at
  all. The error listener is on the **capture** phase, since an `<img>` error
  does not bubble.
- `web/src/components/tools/ToolBody.svelte` dispatches per tool: `Edit` and
  `MultiEdit` render a red/green line diff (`web/src/lib/diff.ts`), `Write` shows
  highlighted content, `Bash` shows the command, `Read`/`Grep`/`Glob` show fields,
  `TodoWrite` a checklist, with a JSON fallback for unknown tools.
  `ResultView.svelte` renders the tool's output beneath the request.
- `ToolCard.svelte` is the wrapper: a tool call is a **light activity line**, not
  a bordered box: the row only highlights on hover / while open, and expanding
  threads the detail beneath it with a hairline rule. A `Bash` call reads as a
  terminal prompt (`❯` + command), with the agent's `cd <dir> &&` boilerplate
  dropped from the collapsed line (the full command stays in the body).
- `web/src/lib/{highlight,diff,toolMeta}.ts` hold the shared, pure helpers.
  `highlight.js` is the only new runtime dependency.

**Subagents are shown while they work** (`internal/session/agents.go`,
`web/src/lib/agents.ts`, `AgentStrip.svelte`). Nothing could say an agent was
running: three agents reading for five minutes looked like a stalled turn, and a
background agent still working after the reply looked like an idle session. The
CLI reports every agent through system `task_started` / `task_progress` /
`task_updated` / `task_notification` / `background_tasks_changed` frames, and the
driver dropped all of them as unknown. The board is built from those frames and
NOTHING else, which is load-bearing: a background agent's tool_result arrives the
moment it is LAUNCHED, so "an Agent call with no result yet" calls it finished
while it is still working (measured against CLI 2.1.325). The board lives on the
SESSION, not the turn, because a background agent outlives its turn; a turn's end
settles only foreground agents, which always report back before it finishes, and
`background_tasks_changed` ends a background agent whose finish was never
reported. Progress fires on every tool call of every agent, so the board is sent
live with no sequence number and never enters the replay ring (the delta rule);
`hello` carries it, which is all a late attach needs. Elapsed is measured on the
server at send time and the client adds only time since receipt, so a phone with
a wrong clock counts right; "just finished" is when THIS device saw it finish, so
an agent already done in a hello is never flashed. The web shows it as the
desktop's agent pill: ONE line on the composer's edge, a stack of circles
(numbered among agents, a terminal glyph for a background command, since a
command has no kind) beside `summary()` ("2 agents · 3 commands running · 1
done", counted apart so a shell command is never called an agent) and the
longest running clock; a tap opens the list, summary first, each row its title,
its kind in sentence case, the clock, and its activity only when that says
something (`activityLine` drops the `cd <dir> &&` the agent prepends, and an
activity that repeats the title). It replaced a stacked panel of full-width rows
with raw activity lines and uppercase tags that took a third of a phone screen.
A dismissed preview's "N hidden" sits in the same row as a pill rather than
floating on a line of its own. The sidebar row says the clock and keeps the
agents count in its tooltip, or `1 agent in the background` once the turn is
over, and `busy` counts a session with agents so that line keeps the fast poll. Proven
live on a real CLI: three parallel agents with one backgrounded, and one
background agent outliving its turn at phone width.

While a turn RUNS, its activity is **one line naming the call happening now**
(`LiveActivity.svelte`), not the list of everything so far. That distinction is
the whole design and it was briefly lost: opening the disclosure by default
showed every call at once, so the answer to "what is it doing NOW" sat at the
bottom of a growing column of what it had already done, which is clutter dressed
as information. Collapsed, the head IS the answer -- the current tool, the file
or the **command** it is running (a Bash call says which command, since for a
shell call the command is the entire answer), and a count of what came before.
It names the most recent call whether or not that call has come back, which
matters more than it sounds: it used to be shown only while UNANSWERED, and a
Read answers in a blink, so the head said "Thinking" for the whole turn and the
file it read could only be seen by expanding. A settled call recedes a step and
takes a tick, so the line reads as "it did this and is thinking about it" rather
than as a call still in flight.
Everything else is the record of how the answer was reached, and it belongs
behind a click: the disclosure here mid-turn, or the `ToolGroup` summary once the
turn ends. `liveOpen` therefore defaults to false and is reset per turn, keyed on
the NUMBER OF TURNS rather than on `running`, because a turn's blocks change
constantly while it works and only a new query should overrule the reader.
Opened, it shows the tool calls ONLY, in one bounded self-scrolling block BELOW
the reply. The order is load-bearing: what the agent has said so far is the thing
being read, so it stays where reading starts and grows downward as prose does,
while the activity sits at the bottom edge next to `Working…`, which is where the
eye already is. Above the reply it is chrome in front of the content, and
interleaved through it a paragraph and a command take turns shoving the page
down. It used to
render every block, which was wrong twice: `Chat.svelte` renders the prose below
it anyway, so opening printed the answer a second time, and interleaving the two
made a paragraph and a command take turns shoving the conversation down the page.
Calls above, prose below, and the box capped (260px, px not vh) so a turn that
makes forty of them does not grow the page by forty rows -- which is the exact
failure `LiveActivity` was built to prevent and that opening it by default
reintroduced.

`TurnChanges.svelte` renders a **per-query** changed-files card, right under the
reply that made the changes: the files that query's Edit/Write/MultiEdit calls
touched, each expandable to its diff. It is fed entirely from the turn's own tool
inputs (`fileEditsOf` in `toolMeta.ts`, the sibling of `fileChangesOf`) and the
same `DiffView`/`CodeView` the tool cards use, so it is **client-side only** (no
git, no server round-trip), scoped to one query, and stays correct after the work
is committed, because the diffs live in the conversation, not the working tree.
`Chat.svelte` renders one after every turn (the card self-hides when the turn
edited no files), so each query owns its own review. This deliberately **replaced**
an earlier git-shelling model (a single session-wide panel fed by
`internal/server/review.go`) that kept confusing: it showed the whole working tree
against a base commit, so it read as one big blob and went "Clean" the moment the
work was committed. The wanted behaviour was always "what did *this query* change",
which the tool inputs already answer. The `review.go`/`review_diff.go` endpoints
and their `Changes.svelte` client are gone; per-turn edits are the source of truth.

The log is windowed, and that is load-bearing rather than an optimisation. The
whole backlog arrives at once on open, so `Chat.svelte` waits for `chat.ready` (the
client's `lastSeq` reaching the hello's `high_seq`) and then mounts only a trailing
window of turns, pinned to the bottom, in one paint. Scrolling up reveals more and
re-anchors by distance from the bottom; the window only grows, so what you are
reading never shifts.
Leaving the bottom is decided by what the reader DID (an upward wheel, touch
drag, key or scrollbar drag), never by the scroll position alone: while a
reply streams the column grows under them, and a nudge up still measured as
"near the bottom" was pinned straight back on the next token, so scrolling up
through a streaming reply was impossible. Only reaching the bottom again
re-pins (`web/tests/scrollup.spec.mjs` drives it against a real stream). The
desktop app had the same symptom for a different reason: each token replaced
the streaming row in its list, which reset the reader's place in that row, so
changed rows are now remeasured rather than spliced. Mounting turns as they stream is what made opening a long
session crawl from the top.

Tool outputs flow end to end: `internal/claude/toolresult.go`
(`ParseToolResultBlocks`) is shared by the live driver (`route()` handles the
`user` frame) and transcript seeding (`internal/server/history.go`), so resumed
sessions show outputs too. The wire event tag is `tool_result` with `tool_use_id`,
`content`, `is_error`, and `truncated`; output is capped at 24 KB. The client keys
results by `tool_use_id` in `chat.toolResults` and each `ToolCard` looks up its own.

## Multi-machine

The **hub** is whichever machine served the PWA (`window.location.origin`). It owns
the registry, Web Push, and discovery. **Peers** are identical binaries the client
reaches directly. Server pieces (all additive):

- `internal/server/cors.go`: wildcard `Access-Control-Allow-Origin` on `/api/*`
  plus `OPTIONS` preflight, so the hub's PWA can call peer origins cross-origin.
  Cross-origin **WS already works** (`ws.go` sets `OriginPatterns:["*"]`).
- `internal/server/machines.go`: self identity from `-public-url` (`id` is the first
  FQDN label) plus a `machines.json` registry. `GET /api/machines` returns self plus
  manual plus discovered, minus ignored; `POST` and `DELETE /api/machines`.
- `internal/server/discover.go`: `GET /api/machines/discover` shells
  `tailscale status --json`, probes each online peer's `/api/stats` on the Kunai
  port, and keeps the ones that answer as Kunai (cached, folded into `/api/machines`
  so peers "appear on their own"). Finds the CLI on PATH or the macOS app bundle.
  The cache is **sticky with a last-seen window** (`peerTTL`), and that is
  load-bearing: a scan returns nil both when `tailscale status` itself fails
  (timeout, missing CLI) and when a peer's probe blips for one round, and the old
  cache *overwrote its whole result set with that nil*, so a single transient
  hiccup dropped every live peer from `/api/machines` until the next good scan.
  The client mirrors the hub's list verbatim, so the machine flickered out of the
  sidebar and only came back on a hard refresh. Now `scanPeers`/`tailscalePeers`
  return an `ok` bool that is false ONLY when tailscale could not be queried at
  all (distinct from a real empty tailnet), `merge` upserts each found peer's
  last-seen and prunes only peers unseen for the whole `peerTTL`, and a failed
  scan (`ok=false`) leaves the known peers untouched and does not advance the
  freshness clock. So a live machine survives a blipped round, and the fleet is
  warmed at startup (`go s.discover(true)`) so the first client load already sees
  it. `merge` is a pure method on `discoveryCache` so the stickiness is
  unit-testable (`discover_test.go`) without shelling tailscale.
- `internal/server/pushfwd.go`: a peer started with `-hub-url` forwards a generic
  wake-up to the hub's `POST /api/push/relay` (the hub holds the phone's
  subscription). With no `-hub-url`, the machine pushes locally (unchanged).
- **Power alerts** (`internal/power`, `internal/server/power.go`): every machine
  reads its OWN battery and the **hub sends every alert**. Reading needs no
  admin: sysfs on Linux (a `scope=Device` battery is a mouse, not the machine;
  `charge_control_end_threshold` is read, never written, since writing needs
  root), and on macOS `pmset -g batt`/`-g adapter`, `ioreg -rn AppleSmartBattery`
  and `system_profiler SPPowerDataType`, all by ABSOLUTE path (launchd's PATH)
  and the slow two cached for minutes and an hour. No battery is `ok=false`,
  never an error, and then nothing shows anywhere. The parsers are neutral and
  tested against captured output. `/api/stats` carries `power` and
  `power_alerts`, mirrored in `web/src/lib/types.ts` and `desktop/src/api/wire.rs`.
  The rules live in the pure `power.Alerter`, driven every 10s: a change of
  source must hold `Debounce` (20s) before "on battery"/"back on power" is sent,
  so a cable wiggle is nothing; low and critical fire ONCE per discharge and
  re-arm only after charging `Rearm` (5) points past the threshold, so 20/19/20
  is one alert; past critical is one alert, never low as well; and low/critical
  wait for the unplug to be announced, so the order reads right. Delivery
  follows push: a peer with `-hub-url` posts the event to the hub's
  `POST /api/power/relay`, and the hub renders the words (`power.Text`, the one
  copy for every channel) and sends Web Push, Telegram (`Bot.Broadcast` to every
  paired chat, with a `Stop N sessions` button on low and on critical-without-
  stop, callback `ps:<machine>`), and the desktop app (the fleet socket's
  `power_alert`, and the last 20 in `GET /api/power` for the app to announce).
  An alert names the machine, the event and the level and nothing about any
  session but a count, which is the same rule every push follows. **"Went
  offline" can only come from the hub**: a laptop that ran out cannot say so.
  The hub polls every peer's `/api/stats` every 30s (`power.Tracker`) and, when
  one LAST SEEN ON BATTERY stays silent for `OfflineAfter` (2 min), says it went
  offline, once, then "back online" when it answers; a machine that went quiet
  on power is not news. It keeps tracking a machine discovery has forgotten,
  since a dead laptop drops out of discovery exactly when it matters. Stop at
  critical (off by default) sends the alert FIRST, then `Manager.StopBusy`
  interrupts only working sessions, the Stop button's stop with "the battery
  ran low" as the reason. `POST /api/power/relay` and `/api/power/stop` joined
  `machineRoutes` (a tagged peer may call them; the reason is in tailnetgate.go)
  and every power route is closed on the share gate (pinned).

Client (`web/src/lib/`): `api.ts` functions and `ChatConnection` take a `base`
origin (`''` means the hub); **`push.ts` stays hub-relative** (push is hub-only).
The app store seeds "self" from `location`, loads the registry from the hub, and
`refresh()` **fans out** over all machines with `Promise.allSettled`, tagging each
`Meta`/`HistoryEntry` with its `machineId` (wire types stay pure;
`TaggedMeta`/`TaggedHistoryEntry` intersect the tag at fetch time). Routing is
`/m/<machineSlug>/<sessionId>` (legacy bare `/<id>` resolves to self). The sidebar
has a machine **dropdown** filter; the dashboard has a per-machine stats picker that
also scopes "Start on <machine>".

Contracts that must stay in sync manually:

- `internal/session/protocol.go` (AppEvent/Command) mirrors `web/src/lib/types.ts`.
  `AppEvent` is one flat struct shared by every event tag, so a new field means
  editing both files and saying which tag it belongs to: `tool_result`, the token
  split on `result`, `context_tokens`, `attachments`, `queued`/`unqueued`,
  `project`, `compact`, `loop`, `mode` and `elsewhere` all live there.
- Session state strings (`starting|idle|running|awaiting_permission`) appear in
  both, plus status maps in `Chat.svelte`/`Sidebar.svelte`.
- The chart arithmetic and palette: `internal/chart` (scale.go, derive.go),
  `web/src/lib/chart/` and `desktop/src/ui/chart/`, held together by the
  fixtures in `internal/chart/testdata`.
- `MachineInfo` (`machines.go`) mirrors `web/src/lib/types.ts`, and `/api/stats`
  `Stats` fields mirror the `Stats` interface there. `power.Status` and
  `power.Settings` mirror `PowerStatus`/`PowerSettings` there and `Power`/
  `PowerSettings` in `desktop/src/api/wire.rs`.

Behavioral invariants that were bugs before (do not regress):

- Approving `can_use_tool` MUST echo the original tool input as `updatedInput`; an
  allow without it makes the CLI execute the tool with empty input.
- Session create and resume are async: `Manager.Create` returns immediately
  (`starting` state), the CLI boots in a background goroutine, and prompts queue in
  the driver's out channel. The driver writes `initialize` directly to stdin before
  starting its write loop so a queued prompt can never overtake the handshake.
- The claude process lifetime must never be bound to an HTTP request context.
- Push payloads carry a generic wake-up string only, never session content. This is
  the relay-free promise of the project.
- The **install count** (`internal/telemetry`, `desktop/src/telemetry.rs`) sends
  `kunai_installed` once per install and `kunai_updated` once per new version,
  with exactly `install_id`, `source`, `version`, `channel`, `os`, `arch` and
  `from_version`, as an anonymous PostHog event (no person profile, `$ip` null,
  GeoIP off). Nothing else may ever be added to it (no names, paths, sessions,
  accounts, counts or timing, nothing periodic) without the owner's explicit OK;
  the tests assert the full key set. The key is baked in from the
  `KUNAI_TELEMETRY_KEY` repository variable, so a build without it is silent,
  and `DO_NOT_TRACK=1` / `KUNAI_TELEMETRY=0` turn it off. It shares nothing with
  the X-ray export, which is the user's own key and project.
- `POST /api/handoff` (`handoff.go`) turns a terminal Claude Code session into a
  kunai link, for the `/kunai` slash command the server itself writes to
  `~/.claude/commands/kunai.md` on every boot (`handoffcmd.go`, so a self-update
  alone is enough; it briefly lived in `install.sh`, which a self-update never
  runs). Nothing has to be transferred: the CLI already
  wrote the conversation to the transcript kunai's Recent list reopens from, and
  a running session exports `CLAUDE_CODE_SESSION_ID`, which is exactly that
  file's name (verified). The endpoint deliberately **does not start the
  session**: the terminal's own `claude` is still alive when the command fires,
  and two processes appending to one transcript corrupts it. The link resumes on
  **open** (`/resume/<id>` -> `AppStore.resumeById`), by which time the script has
  exited the terminal (`kill $CLAUDE_PID`, after a delay so the turn renders).
  The URL is also written straight to `/dev/tty`, because the CLI captures the
  command's stdout and the link has to survive that exit. `--fork-session` was
  rejected as the default: a fork diverges silently, and the ask is to continue.
- **One conversation, two writers, is warned about and never forced**
  (`internal/dualwrite` for the signals, `internal/server/elsewhere.go` for the
  wire, `internal/session/elsewhere.go` for the hold). Measured on CLI 2.1.345: a
  terminal `claude --resume <id>` and kunai resuming the same id both append to
  the one transcript and neither refuses, so the two contexts diverge in silence.
  The signals are chosen for having no false positives, because a false "busy"
  costs more than the warning buys. The primary one is the CLI's own process
  registry, `<configDir>/sessions/<pid>.json` (pid, the session id it holds NOW,
  entrypoint, start time): portable, and it follows a `claude -c` or an
  in-terminal `/resume` that no command line shows. Its files outlive a killed
  process, so an entry counts only once its pid is alive AND is the same process
  (Linux: `/proc/<pid>/stat` start ticks equal the entry's `procStart`; elsewhere
  `ps` lstart no later than `startedAt`), and kunai's own children never count.
  The fallback is transcript lines stamped `"entrypoint":"cli"` appended past
  kunai's own offset in the last ten minutes: an interactive terminal writes
  `cli`, while kunai's driver and any `claude -p` write `sdk-cli`; it is skipped
  when kunai's own environment would stamp `cli` too. Rejected: an open fd on the
  transcript (the CLI opens, appends, closes) and the command line. Two cases.
  Resuming one that is open elsewhere is refused with a 409 carrying `elsewhere`,
  but ONLY when the client sends `check_elsewhere`, so an older app is never
  refused; the card offers a copy (`fork`, i.e. `--fork-session` under a new id,
  which measurably leaves the original's bytes untouched), open anyway
  (`ignore_elsewhere`, which also ignores that process from then on) or cancel.
  A terminal opening one kunai is driving is found by a 15s sweep plus a check at
  every turn boundary (before a queued prompt or a loop iteration is sent), and
  the session then HOLDS: prompts queue as they do mid-turn, Send now leaves them
  queued, a loop pauses, the running turn finishes, nothing is killed. Dismiss
  releases it; Continue as a copy (`POST /api/sessions/{id}/fork`) forks from
  kunai's OWN last message (`--resume-session-at`, since the file's newest
  message may be the terminal's) and moves the held prompts across; and the hold
  lets itself go once the other process exits, so a client too old to show the
  banner is never stuck behind it. A `/kunai` handoff records itself, and for two
  minutes that conversation is not reported: the terminal handing it over is
  still alive, and still writing its reply, when the link opens. The `elsewhere`
  event is live-only and never replayed (like `agents`); hello carries the state.
  Proven end to end against a real terminal `claude` and a local kunai: the 409,
  a copy that answered from the full history while the original's md5 did not
  move, the hold with the prompt unsent for half a minute, dismiss, the copy
  carrying the held prompt, and the auto-release fifteen seconds after the
  terminal closed. The Mac identity check (`ps`) is unverified on a real Mac.
- `GET /api/sessions/{id}/file` (`sessionfile.go`) serves an image the agent made,
  so a screenshot appears in the conversation instead of as a path only the
  machine can open. It is **owner-only at every tier and must never be registered
  on the share gate**: a share link is a public URL, and a route that reads files
  inside the session's folders would hand whoever holds it every image in the
  project. Pinned by the gate's 404 list in `sharegate_test.go`. Confinement is
  `pathguard` (symlinks resolved before the containment check), and the served
  set is raster images only — SVG is refused because it is a scriptable document
  and this serves from kunai's own origin.
- A **Funnel mapping is re-aimed when the gate moves**
  (`reopenPublicPortIfStale`, the counterpart to `closePublicPortIfIdle`). The
  mapping is written into tailscaled and points at a NUMBER, so a restart that
  lands the share gate on a different loopback port leaves it resolving to
  nothing: the public link dies while the tailnet path keeps working, which
  reads as "sharing is broken outside Tailscale" rather than as a stale mapping,
  since from the owner's own machine nothing looks wrong. kunai self-updates and
  the service manager restarts it unattended, which is precisely when nobody is
  watching a link they handed out. `funnelStatus` already RECOGNISED the stale
  mapping (`staleLoopback`) and offered the port back; only a human clicking
  "make public" ever acted on it. It repoints **only a port this machine
  recorded funnelling itself** (`funnelOurs`, persisted beside the gate's port
  file), and that fact replaced an inference that was not safe unattended:
  `staleLoopback` is true of ANY funnel pointing at a loopback port nothing
  answers on, which is exactly what the owner's own mapping to their own app
  looks like while that app is stopped, restarting or being rebuilt. Adopting it
  would rewrite somebody's public surface to the share gate with nobody
  watching, and it would not come back when their service did. The guess was
  survivable while a person clicked "make public" with the port list in front of
  them; automatic, it is not. Losing the record is safe in the direction that
  matters, since an unrecorded port is left alone rather than claimed. Every
  caller reads the config through `askFunnel`, or a new one silently shells out
  in a test that thought it had stubbed the answer.
- A **Funnel mapping outlives the process that made it**, and on kunai's own port
  that is fatal rather than untidy. `tailscale funnel --https=<port>` is written
  into tailscaled, so it survives every restart and every reinstall; if it lands
  on the port kunai serves, kunai can never bind again, exits, is restarted by
  launchd/systemd, and is never up long enough to clear the mapping it made.
  Observed on a real Mac: `8443` funnelled to `127.0.0.1:59100`, a share gate
  port from days earlier, looping every ten seconds with nothing in the log but
  `bind: address already in use`. `funnelStatus` already refuses to OFFER a port
  anything on this machine is listening on (that is what the `SO_REUSEADDR`-off
  probe in `listenerOn` is for -- macOS otherwise permits the bind and reports
  the port free), but prevention cannot help a mapping that already exists.
  `diagnoseBindConflict` closes the other half: a bind failure asks tailscale who
  holds the port and turns the error into the command that frees it. It reports
  rather than repairs, deliberately -- turning off somebody's Funnel is a change
  to their tailnet, made by a program that has just failed to start, on a guess
  about what a loopback target used to be.
- The CORS wildcard is safe **only** because the perimeter is **the owner's
  identity on the tailnet**, checked per request by the tailnet gate (below), and
  the API uses no cookies or credentials. Do not add cookie or session auth
  without tightening CORS first. It is **off in local mode**, where that premise
  does not hold: see below.
- **The tailnet gate** (`internal/server/tailnetgate.go`, `tailnetaccess.go`).
  The tailnet used to be the whole perimeter, so any device on it, including one
  whose node key was stolen (a cloud kunai, a shared server), could create a
  session on every kunai, which is a shell. Every request on a TAILNET listener
  (the host address via `hostGate`, each tsnet device via `nodeGate`) is now
  identified with Tailscale's WhoIs (host: the local API, falling back to
  `tailscale whois --json`; device: its own `LocalClient`), cached per IP for a
  minute, and decided by `decideTailnet`, which is pure and table-tested:
  the **owner**, anyone in `<dataDir>/tailnet-access.json` `allowed`, and this
  machine's own tailnet address get everything; a device tagged **`tag:kunai`**
  gets only `machineRoutes` (`GET /api/stats` for discovery, `POST
  /api/push/relay` for push), a closed allowlist pinned by
  `TestTailnetGatePeerRoutesArePinned`; everybody else, any other tag, and any
  WhoIs error get a 403 that says why (logged once per source per hour). It
  **fails closed**. Never gated: loopback (checked first, always the way back
  in), local mode, the LAN listeners (their PIN), and the share gate (its own
  mux). The **owner** is the person the listener's own node is signed in as
  (plus `owner` from the file); a TAGGED node has no person, so it falls back
  to the configured owner, then the person that node was last seen signed in as
  (`last_owners`, per node, written by kunai), then the person kunai's other
  node is signed in as. Only when none is known are all PERSON devices let in
  (tags still refused) and the log says so: refusing everybody would have
  locked the owner of an existing tagged install (this box is `tag:linux`) out
  of their own machine on update. Settings refuses a change that would lock out
  the device making it. The refusal carries `"kunai":"refused"`, which
  discovery reads as "a kunai is here", since a tagged hub is now refused stats
  by a gated peer while the phone, which talks to it directly, is not. Proven
  live against the real tailscaled: the owner's phone, Macs and kunai device
  resolve to the owner, the tag:linux host resolves as a tag, an unknown
  address is "peer not found", and the CLI fallback answers the same.
- **The loopback listener always runs** (`localAddr`/`serveLocal`). A tailnet
  install serves `127.0.0.1` on the SAME port as well as its tailnet address, so
  using kunai on the machine it runs on never goes through Tailscale. The tailnet
  URL does resolve here (MagicDNS points it at this machine's own interface), but
  taking it means your own laptop needs tailscaled up, MagicDNS resolving and a
  valid certificate to reach a program running locally; sign out and the app dies
  with it. The same port is free to take because the main listener binds a
  specific address, not every interface. The local listener is plain HTTP, which
  is not a downgrade (loopback is a secure context) and is in fact required: the
  tailnet certificate names a ts.net host, so `https://localhost` would be
  refused. A failed bind is logged and survived, never fatal.
  The app also answers to any `*.localhost` name, so the local link can read
  `http://kunai.localhost:8443` instead of a bare port. That is free rather than
  clever: RFC 6761 reserves the whole `.localhost` TLD for loopback, browsers
  resolve it themselves without touching DNS, and it keeps secure-context status,
  so there is no certificate, no resolver config and no `/etc/hosts` entry. It
  does not weaken the rebinding guard, which turns on an attacker owning a name
  that resolves here, and `.localhost` cannot be registered; the suffix match
  requires the dot, so `localhost.evil.example` is still refused. The OS resolver
  is not obliged to know the name (systemd-resolved does, macOS may not), so
  `install.sh` **proves the name against the running server before printing it**
  and falls back to plain `localhost` rather than hand out a link that may not
  open. A local CA (the OrbStack/mkcert route to `https://` on a local name) was
  considered and rejected: the certificate is the easy part, but trusting it means
  a root-owned system store, a separate NSS database for each of Firefox and
  Chrome, an admin GUI prompt on macOS that a headless launchd service cannot
  answer, and a manual per-device install on phones -- to buy a padlock on an
  origin browsers already treat as secure. `tailscale cert` remains the answer for
  a real name with real HTTPS.
  The client half is load-bearing and was missed first time round: a machine
  reports itself with its `-public-url`, its tailnet origin, so taking that
  literally sent every request and socket for **this** machine back out to the
  tailnet name. The page loaded over localhost and then said the machine was
  offline. `app.svelte.ts` now uses `location.origin` for the `self` entry, on the
  grounds that the origin which just served the app is the one address proven
  reachable. Peers are untouched; their published URL is the only way to them.
- The **guest page follows the conversation**, which it did not do at all: there
  was no scrolling logic in `Share.svelte`, so a shared link opened at the TOP of
  the transcript and a streaming reply grew below the fold while the reader
  watched a stationary screen. That is the one thing a share is for -- somebody
  opens it to see what is happening now. Two attempts got it wrong the same way
  before the third worked, and the reason is worth keeping: scroll POSITION
  cannot tell you whether the reader moved. The column grows under them
  constantly (a picture finishing its download long after the markup that holds
  it, a reply streaming), so every position-based heuristic read "the content got
  taller" as "they scrolled up" and unpinned itself the instant after it pinned.
  Intent therefore comes only from things that unambiguously are intent (wheel,
  touchmove, keydown), growth is handled by a `ResizeObserver` on the column, and
  each programmatic jump SPENDS the `scrollend` it causes (`ownScrolls`) so the
  browser's own event cannot be mistaken for a person. The "Latest" pill is
  anchored to the footer's top edge rather than a fixed offset, because that
  footer is a composer for one guest, a join box for another and one line for a
  third, and a guessed offset landed the pill on top of whichever was tallest.
  On a phone (`max-width: 560px`) the picture cap drops to 300px (460 is over
  half an 844px screen), the send controls take a 40px tap target, the composer
  bar wraps so the owner's-approval caveat keeps its own line rather than being
  squeezed out, and the join box stops taking a sixth of the screen from somebody
  who may only ever want to watch.
- **kunai can be its own tailnet device** (`-tsnet`/`KUNAI_TSNET=1`, off by
  default; `internal/tailnode`, `internal/server/tailnetnode.go`). It embeds
  `tailscale.com/tsnet`, joins your tailnet as `kunai-<machine>` (or
  `kunai-nightly-<machine>`) with its own address and certificate, and serves
  the app there on 443, so the machine's Tailscale app can be absent, off, or on
  a company tailnet. It still needs YOUR tailnet and your phone still needs the
  app; the node shows in the device list beside the machine's own entry. Cost:
  the stripped binary goes 12.0 -> 26.1 MB, and the module floor to Go 1.27.4.
  Every build that ships (the Makefile, so both CI workflows, and `install.sh`)
  leaves out the Tailscale features the device does not use with the
  `ts_omit_*` build tags in `tailscale.tags`, which takes it back to 22.8 MB,
  about 3 MB less resident, and stops the device uploading its logs to
  log.tailscale.com. The file lists only what is omitted, so a Tailscale
  upgrade that adds a feature includes it by default; Funnel from the device
  will need `ts_omit_serve` removed. A plain `go build` or `go test` still
  builds everything, and the tests pass both ways.
  kunai also runs with `GOGC=50` unless the environment sets one (`tuneGC` in
  `main.go`): for a long-lived service on somebody's laptop, resident memory is
  what gets noticed. Measured under the same load, 50 held 30 to 33 MB where the
  default peaked at 51, for the same CPU.
  Load-bearing facts, each found the hard way or read from tsnet's source:
  `ListenTLS` blocks until signed in, so serving is started in a goroutine and
  retried, since MagicDNS or HTTPS being off in the admin panel is fixable
  without a restart. **Boot never waits on the network**: tsnet writes
  `tailscaled.state` the moment it starts, so that file is NOT evidence of a
  previous sign-in (treating it as one stalled every unsigned boot for the full
  timeout); the address the node had last time, written only once it was
  Running (`kunai-url`), is adopted as `PublicURL` instead, so the first start
  after sign-in needs one restart and every later one is right from the first
  second. The node gets the TAILNET perimeter (`tailnetHandler`), not the main
  listener's, because a node install binds loopback and the loopback guard
  refuses the node's name. Previews forward THROUGH the node
  (`newNodePreviewForwarder`), since its address lives in the userspace stack:
  `net.Listen` cannot bind it and a dev server on 0.0.0.0 is reachable on every
  address except the node's, so in this mode every preview needs forwarding.
  Public share links are refused (`nodeFunnelRefusal`) until the node funnels
  for itself with `ListenFunnel`: the machine's own Funnel publishes under the
  machine's name while every link names the node. Two residues: multi-machine
  discovery still probes host names on the old port, so node peers are added by
  hand for now; and a device TAGGED in the ACL (this box is `tag:linux`) may be
  unable to reach a user-owned node at all, so test from a phone, not from
  another server. Settings > Network shows the sign-in link, the address, the
  key expiry (a lapsed key kills the phone's link silently), and whether a
  restart is needed to adopt the address.
  **An untagged device acts as its owner**, so under the default access rules
  a kunai on a box somebody could break into reaches every device the owner
  has. Settings > Network can make it join as **`tag:kunai`** instead
  (`tailnode.WantTagged`/`SetTagged`, kept in `tsnet.json` beside the switch,
  applied as tsnet's `AdvertiseTags`; off by default). A signed-in device keeps
  the tags it registered with, so a mismatch asks once for a fresh sign-in
  (`reauth`). Turning it on needs `owner` in `tailnet-access.json`, because the
  gate has no person to match on a tagged device, and the owner cannot be
  cleared while tagged. A refused tag becomes "add it to tagOwners first"
  (`TagRefusal`). `tailnetPolicySnippet` is the policy to paste, in grants
  syntax checked against Tailscale's policy-syntax and grants pages: the owner
  owns the tag, the owner reaches `tag:kunai` on 443 and kunai's port, and
  `tag:kunai` reaches `tag:kunai` only on kunai's port; a test parses it as
  HuJSON. The tag path is unit-tested only: tagging a real device needs the
  owner to edit their tailnet policy first.
  **It is a switch, not a flag.** It shipped as `-tsnet` only, so the panel told
  you to edit a service file: a setting that sends you to a terminal is not a
  setting. `tailnode.Wanted`/`SetWanted` keep the choice in `<dataDir>/tsnet.json`
  (so it survives every update; the flag still works and wins), and Turn on
  starts a node AT ONCE with no restart. That runtime node is held apart from
  `s.node` (`nodeState.late`), because previews, the funnel refusal and
  `PublicURL` were all wired around the node kunai BOOTED with; swapping it
  under them would leave preview links naming the node while forwards opened on
  the host. So a late node serves the app and nothing else until the next start
  adopts it, and the card says so with a **Restart kunai** button
  (`POST /api/restart`) that names how many running sessions it would close.
  The restart is the same exit self-update already relies on: launchd
  `KeepAlive` and systemd `Restart=always` bring kunai straight back, so a
  service manager that would not restart it would already have broken every
  update. Turning off stops the node and keeps its identity, so turning it back
  on needs no second sign-in; turning off the BOOT node also asks for that
  restart, since everything else is still routed through it. `Node.Close` is
  safe before `Start` and twice (tsnet's own is neither), and a closed node's
  `Serve` and status poll end with it rather than retrying forever. Proven in a
  real browser under a stand-in restart loop: on, off, on again, boot from the
  saved switch, off, Restart, and the page reconnecting by itself, all without
  signing a device in.
  Three more, each found on a real machine the day the switch shipped. The
  **first visit timed out**: a new device has no certificate until asked, the
  first browser asked inside its own TLS handshake, and Let's Encrypt took
  longer than Go's handshake allows (which is ReadHeaderTimeout); both of
  Chrome's connections from a Mac died at exactly ten seconds, in the same
  second the certificate was written to disk. `prefetchCert` now fetches it the
  moment the device has a name (only for a STARTED node: tsnet's LocalClient
  starts a server that is not running, which a test would turn into joining a
  real tailnet), the device's handshake gets a minute, and the card says the
  certificate is on its way. The **restart never finished**: `install.sh`
  writes `-public-url` on every tailnet install, and the device's address was
  only adopted when none was given, so the card's Restart changed nothing and
  asked again, closing sessions each time. The device's address now wins, and
  the flag's is kept as `Config.HostURL` because `certKeeper` must go on renewing
  the HOST's certificate or the host listener would expire silently. And
  **kunai crash-looped without the host's Tailscale**: a tailnet install binds
  the machine's Tailscale IP, which exists only while the app is up, so
  stopping or uninstalling Tailscale made kunai exit on `bind: cannot assign
  requested address` and restart into the same failure, taking its own device
  down with it. `keepServing` now treats a missing address (`EADDRNOTAVAIL`, the
  same on Linux and macOS) as something to wait out: it says so once, keeps
  serving on localhost and the device, and retries every `mainRetry` so the
  address is taken back when Tailscale returns. Every other bind failure (a
  port somebody else holds) is still fatal and still explained. Measured side
  by side on a missing address: the released binary exited and answered
  nothing; the fixed one answered on localhost.
- **The network listener is locked** (`internal/lanauth` for the rules,
  `internal/server/lanauth.go` for the wire, `lanauthadmin.go` for managing it).
  kunai is open source, so the whole scheme is public to an attacker; nothing here
  is protected by being hard to find, and each layer states which other one covers
  its weakness. A PIN is 6-12 digits, refused at *set* time if it is one of the
  handful everyone picks (repeats, runs, keypad shapes), stored as argon2id with a
  random salt and never in the clear. The PIN buys a **session**: 32 random bytes,
  stored only as a SHA-256, in an `HttpOnly`/`SameSite=Strict` cookie -- a cookie
  specifically because a browser cannot set headers on a **websocket** handshake,
  and a token in the query string is the one place credentials reliably reach
  logs. What makes six digits defensible is the **throttle**, and its design turns
  on one fact: on a local network an attacker picks their own source address, so
  per-source limits are an inconvenience, not a bound. There is therefore a
  **global** counter that actually holds the line, the state is **persisted** so a
  restart does not hand back a fresh budget, and the table is capped so a map
  keyed by an attacker-chosen address cannot be grown instead of guessed. The
  throttle is consulted *before* the PIN is checked, every failure looks
  identical from outside (a wrong PIN and an unset one are the same reply, and an
  unset one still burns the same argon2 time), and the throttle key comes from the
  connection, never from `X-Forwarded-For`. The accepted cost is that an attacker
  can lock the owner out; it is bounded, and **loopback never authenticates**, so
  the machine itself is always the way back in. TLS is not optional on this
  listener: a self-signed cert is minted and *kept* (a cert that changed each boot
  would train you to click through warnings), because without encryption the PIN
  and every request after it cross a shared network in the clear. The gate's
  allowlist is written as "everything under `/api/` and `/ws/` is private unless
  named", so a route added later is closed by default -- pinned by a test, since
  getting it the other way round fails silently.
- **LAN access** (`internal/server/lan.go`, `-lan`/`KUNAI_LAN=1`, **off by
  default**, and it refuses to start without a PIN) serves every private address on the host so another device on the
  same wifi can open the app with no Tailscale. It is the web app and nothing
  else: a LAN address is not a secure context, so the browser withholds service
  workers (no PWA install, no offline shell, no auto-update) and Web Push.
  Measured, not assumed -- the app renders and the websocket streams. Each
  private IPv4 gets its own listener (`lanAddrs`), skipping loopback and the
  100.64/10 tailnet range because those are already served; a wildcard bind would
  simply fail against the main listener. `lanGuard` is its perimeter, and it is
  stricter than the loopback one in one way: the `Host` must be a private
  **address literal**, never a name, which makes DNS rebinding inexpressible
  rather than merely detected. The honest limit, which the flag's help text says:
  kunai has no login, so any device that can reach the port can drive the agent.
  The guard stops hostile web pages, not a machine on your wifi making the request
  itself. Turning it on means trusting the network.
- **An uploaded image is made sendable, or refused where you can see it**
  (`internal/imageprep`). kunai inlined anything whose media type began with
  `image/`, and the Messages API accepts exactly four formats -- JPEG, PNG, GIF,
  WebP -- with a 10MB per-image cap on the BASE64 (so ~7.5MB raw) and 8000x8000
  pixels. So an iPhone photo (HEIC), an AVIF from a website, a BMP, or simply a
  large photo went up and came back as "an image in the conversation could not
  be processed and was removed": minutes into a turn, with nothing saying which
  image or why, and the turn already paid for. The declared type is **never**
  trusted -- it is whatever the browser guessed from an extension or a sender
  chose to write, which is the same lesson the share gate learned when a guest
  could relabel its own upload -- so the bytes are sniffed (`Sniff`, magic
  numbers, which is also how a refusal can NAME the format). What is already
  fine passes through untouched, because re-encoding a screenshot costs quality
  exactly where the text is. What is merely too big is downscaled to a 2576px
  long edge, which is the API's own high-resolution target: nothing is lost that
  the model would have seen, and the upload, the tokens and the wait all shrink
  (a 5000x3000 JPEG: 1.7MB -> 426KB). What cannot be converted is refused at
  UPLOAD time with a sentence naming the format and what to do about it, and the
  client shows it rather than swallowing it as it used to. Stdlib only,
  deliberately: JPEG, PNG and GIF are what real uploads are, and a library to
  convert the tail would cost a dependency and still not decode HEIC (cgo).
  `guestImageTypes` lost `avif` and `bmp` for the same reason -- neither is one
  of the four, and a guest has no way to work out why their picture vanished.
- `web/src/lib/clipboard.ts` (`copyText`) exists because `navigator.clipboard` is
  not merely unreliable off a secure context, it is **undefined**. Every Copy
  button therefore did nothing on a LAN address, and `Markdown.svelte`'s
  `navigator.clipboard?.writeText(x).then(...)` read as guarded while calling
  `.then` on `undefined`, an uncaught TypeError inside a click handler. `copyText`
  falls back to a throwaway textarea plus `document.execCommand('copy')`, verified
  working in a real insecure-context browser.
- **Local mode** (`internal/server/localmode.go`) is a loopback-bound install,
  what you get with no Tailscale. It always worked -- the binary defaults to
  127.0.0.1 and a loopback origin is a secure context, so the PWA and its service
  worker install with no certificate -- but `install.sh` treated Tailscale as a
  prerequisite and refused to proceed, so the people it suited least, the ones who
  only wanted kunai on the machine in front of them, could not install at all.
  Tailscale is now optional and buys exactly one thing: the phone. What is
  load-bearing is that binding loopback **removes a perimeter rather than
  tightening one**. Nothing decides who reaches a localhost port, so every page in
  the browser can try, and `POST /api/sessions` takes any cwd and spawns a CLI in
  it. So local mode brings its own guard, wrapped outermost around everything
  including the websocket routes (a handshake is an ordinary request until it
  upgrades, which is why `ws.go` can go on accepting any origin): the `Host` must
  be a loopback name, and a cross-site `Origin` is refused. Both are needed and
  neither covers the other. DNS rebinding resolves an attacker's domain to
  127.0.0.1, so the browser sends no cross-site `Origin` at all and only the
  `Host` betrays it; and merely withholding the CORS header is no defence when the
  damage is done by the request arriving, since a POST that starts a session has
  already started it. A request with no `Origin` is allowed, because anything that
  can run curl here can run `claude` directly. Mode is derived from the bind
  address, never a flag, so a tailnet install is bit-for-bit unchanged and there
  is nothing to set wrongly; an empty host (`:8443`) is every interface and
  deliberately NOT local.
- Only the hub sends Web Push (one VAPID subscription per origin); peers forward.
- Session ids are unique only per machine, so client-side `{#each}` keys must be
  composite (`machineId:id`) and the client always routes REST/WS to a session's
  owning machine (it never assumes the current origin).
- A `result` frame's `usage` is **cumulative over every model call in the turn**, and
  its `total_cost_usd` is a **running session total**. So context comes from the
  newest assistant message's per-call usage (never the result), and the per-turn cost
  is the difference against the last total (`turnResult`). Reading either verbatim
  produced a meter past 100% and a footer claiming the whole session's spend on every
  turn.
- A prompt sent while a turn runs is **queued in the session**, not the client: the
  phone may be gone. `Prompt` claims the turn under the same lock that tested for it,
  or a second prompt races into the CLI mid-stream. Stop clears the queue.
- **Send now steers the running turn** (`internal/session/steer.go`). A prompt
  sent mid-turn still QUEUES by default (nothing changed for anyone); Send now on
  a queued row, or Ctrl/Cmd+Enter (`prompt` with `now`), writes it to the CLI at
  once. Measured against CLI 2.1.345: a user message written to stdin mid-turn
  with no `priority` (the default, `next`) is folded into the running turn at the
  next tool boundary ("The user sent a new message while you were working"), the
  agent acts on it one step later, same turn. `now` instead ENDS the turn at that
  boundary and starts a new one; `later` waits for the turn to end; so neither is
  used. The hard case is a steer that lands after the last tool call: the turn
  ends without reading it and the CLI starts a turn of its own for it. Only the
  steer's uuid can tell those apart, via `command_lifecycle` frames (`started`
  before the result = read mid-turn, after = its own turn), so a result with a
  steer outstanding does not idle the session and that `started` opens the next
  turn like a sent prompt. Gated on the `msg_lifecycle_v1` init capability: a CLI
  without it refuses Send now rather than start turns kunai cannot see. A steer
  is the CLI's once sent, so cancel no longer applies and Stop withdraws it with
  `cancel_queued:true` on the interrupt. A resumed transcript records it as a
  `queued_command` attachment, which `parseSeedTurns` seeds as a user turn.
- The scheduler **reserves an occurrence and saves it before firing**. Marking a
  job fired afterwards meant a restart mid-fire re-ran it, which duplicated a
  session. At-most-once is the deliberate choice: a missed run beats two agents.
  The job list itself is always persisted (`schedule.json`), so a restart before
  the fire time never loses a job; only a restart landing in the seconds-wide
  `mgr.Create` window at the exact fire moment drops that one occurrence, which is
  the accepted cost of at-most-once. `runOne` logs every outcome and records
  `LastStatus` (`fired` / `skipped (overdue)` / `error: …`), surfaced in the
  schedule row, so "did my job run?" is answerable from the UI or the logs (a fire
  that failed silently used to leave no trace at all).
- A **reset** trigger **pins** the observed reset onto the job (`Job.ArmedReset`)
  and fires at that reset plus the offset, never recomputing from the live
  `resets` map. A `rate_limit_info`'s `resetsAt` is always the *current* (future)
  window's end, so recomputing every tick left the fire time perpetually ahead of
  now and the job never became due on an always-on machine. The pin is persisted
  on the job, so it also survives a restart (the `resets` map is in-memory only);
  firing clears the pin so a rearm job latches onto the next observed reset.
  `allowed_warning` (the CLI approaching the wall, e.g. 91%) is **not** a limit:
  only `rejected` marks the window spent, so a warning never raises the banner or
  stops a loop, though its `resetsAt` is still recorded for pinning.
- Only fingerprinted `assets/*` may be cached immutably. `sw.js`, its registration
  shim, the manifest and the shell must revalidate: an immutably cached service
  worker strands clients on an old build no matter how often they reload.
- A long-open PWA updates itself (`web/src/lib/updater.ts`): the browser only
  re-checks the service worker on a navigation, so `startUpdatePolling` calls
  `registration.update()` on an interval and on refocus, and the existing
  `controllerchange` reload swaps in the new build. The reload is **held while the
  composer has an unsent prompt or a staged attachment** (the only thing a reload
  would lose) and applies the moment it clears, so an auto-refresh never eats a
  draft. `Chat.svelte` registers that guard via `setReloadGuard`.
- A loop (`internal/session/loop.go`) is a self-prompting run: the same task fed
  back every time a turn ends, which is Ralph's technique (ghuntley.com/ralph).
  It lives in the session for the same reason the queue does, because the point is
  that nobody is attached. The hard part is stopping, so every exit is a limit the
  loop cannot argue with: iterations, spend, the completion promise, a spent usage
  window, a failed turn, or Stop. Both user limits are hard and whichever comes
  first wins; `max_iters` is the one that still works when the CLI reports no cost,
  so it is never optional. Spend is measured as a delta against the session total
  at start, or a loop begun in a long conversation would inherit its whole bill and
  stop instantly. `Interrupt` must end the loop or Stop just looks broken. A loop
  takes `acceptEdits` for its duration and hands the mode back afterwards: auto
  still stops to ask about a risky action, which for an unattended run is a hang,
  not caution (proven the hard way: a real loop sat at `awaiting_permission` on its
  first file write and did nothing). This is the same trade the scheduler makes in
  `fireJob`. An ask that still gets through parks the loop rather than killing it,
  because your answer is worth more than the iterations it would throw away and
  nothing is spent while it waits, but the bar has to say so: a loop you believe is
  running while it sits on a click you never saw is worse than one that stopped.
  A loop must also not fire the per-turn "done" notification on every iteration;
  it announces its own ending instead.
- A running loop survives a restart (auto-update, crash, OOM, the service manager
  bouncing us), because the whole point is that nobody is attached to notice it
  died. `internal/server/looppersist.go` writes `loops/<sessionId>.json` while a
  loop runs and deletes it the moment the loop ends; on boot `resumeLoops`
  recreates each surviving session with `--resume` and calls `Session.ResumeLoop`
  to continue from the saved iteration and spend. The safety rests on one rule:
  the file exists ONLY while running, so a loop the thermal guard stopped (or that
  finished, or that you stopped) has no file and is never restarted, and the
  delete on a terminal state runs before the guardian's poweroff so it wins that
  race. A resumed CLI process starts its cost count at zero (verified against a
  real CLI), so `ResumeLoop` sets `startCost` to the negative of the prior spend
  to make the running total continue correctly; the iteration cap carries over as
  a plain integer, so it binds exactly even if the money math ever drifted.
  `maxLoopResumes` bounds a crash loop: a loop that keeps dying without ever
  ending cleanly is given up on rather than restarted forever.
- Every iteration a loop sends is wrapped in `<loop-iteration n=".." of="..">`
  (`session.LoopPrompt`, read back by `session.ParseLoopIteration`). The CLI writes
  every turn we send into the transcript, and resuming reads that file back, so
  without the wrapper reopening a fifty-iteration loop replayed fifty copies of the
  same instructions as user messages: the compaction summary's bug wearing a
  different hat. `history.go` turns those frames into `loop` seed turns, and they
  seed as `LoopSeam`, never `LoopRunning`: the loop died with the process that
  ran it, so a resumed session must show the seams without lighting up a live meter
  for a loop that is over.
- A permission mode change must be broadcast, not just sent to the CLI. It does
  not always come from a click: a loop borrows `acceptEdits` and hands it back, so
  a mode set server-side has to reach attached clients or the composer keeps
  showing the mode you last picked while the session runs in another one.
- The turn-end hook must never be called inline, and the respawn's wait for the
  old driver must never be unbounded. `Session.afterTurn` runs ON the driver event
  pump, and that goroutine's exit is what closes `Done()`; the hook's job is to
  respawn the session, and `Manager.restart` waits on `Done()`. So calling it
  inline deadlocked the pump against itself: auto-failover reacting to a spent
  window killed the CLI and then waited 37 minutes for the goroutine it was
  running on to return. The session was left with a dead process while still
  listed idle on the walled account, and because that `Done()` could now never
  close, every later restart piled up behind it: four manual account switches from
  the app blocked on the same channel, so the POST never answered and the app went
  on showing the account it was already using. The wall is exactly when somebody
  needs to move accounts, so the two failures arrived together. Both halves are
  load-bearing: the hook is dispatched with `go` (as the driver-ended path in
  `pump` already did, and for this reason), and the wait has a `closeGrace` bound
  that logs and proceeds, because `Close()` has already cancelled and killed the
  process so respawning is safe, and a UI action must answer even when a pump is
  wedged for some other reason. Pinned by `TestTurnEndHookDoesNotDeadlockRespawn`.
- **An account switch made mid-turn waits for the turn** (`pendingmove.go`,
  `session/pending_move.go`). A move respawns the session's `claude` process,
  and the process IS the turn, so switching while the agent worked killed the
  command it was running and dropped the reply; it read as kunai "stopping
  everything and behaving weirdly", since nothing said the switch did it. Now
  a switch asked for while the session is busy answers 202 with `pending_cli`,
  the session announces it (`account_pending`, and on `hello` for a late
  attach), and the turn-end hook runs it once the session is IDLE, not merely
  at the end of this turn: a queued prompt or a loop's next iteration starts
  the moment a turn ends, and moving then cuts that one off instead. The
  sign-in and provider checks run again at that point, because a turn can
  last an hour. Asking for the account it is already on withdraws the wait,
  and a person's waiting pick runs before failover and wins over it. Every
  switch is logged with the app that asked (`requester`: the desktop app
  names itself `kunai-desktop/<version>`, a browser is "a browser"), because
  "I did not switch it" was otherwise unanswerable from the log.
- An auto-failover must say it is happening, and must lose to a human.
  Choosing where to move a walled session means reading every candidate account's
  quota, and for a Claude account that is a `claude /usage` shell at a couple of
  seconds each. So there is a multi-second gap in which the composer correctly
  names the account that has just been walled and nothing else is on screen. A
  failover that worked perfectly was therefore reported as never firing: the log
  said `rolled from "claude-work" to "Codex"`, the user saw the limit message plus
  the old account, concluded it was broken, and switched by hand. Silence is
  indistinguishable from a broken feature, so `Session.BeginFailover` announces
  before the decision starts and `EndFailover` retracts with a reason if the
  session stays put; the state rides on `hello` too, because a phone that attaches
  mid-decision needs it. A successful roll announces nothing, since it replaces
  the session and the new `hello` names the new account.
  Two consequences follow. That manual switch **wins**: the decision re-reads the
  live session from the manager and stands down if the account changed under it
  (`movedByHand`), which also avoids rolling a `Session` the user's own respawn
  has already closed. And a provider is a **fallback, not a peer**: ranking on raw
  headroom sent a Claude session to Codex on 85%-vs-40%, silently changing which
  model answered, and the old "prefer Claude on a tie" rule could never fire
  because two quota percentages are never exactly equal. `sameBrain` now takes any
  Claude account above `sameBrainFloor` ahead of any provider, so moving accounts
  at a wall changes the bill and not the agent.
- **One account move of a session at a time** (`moveSession`,
  `internal/server/accountswitch.go`). A move is read-the-account, copy the
  transcript, close, respawn, and both a person and auto-failover ask for moves;
  they used to run side by side. That was the "I change the account and
  sometimes it won't change" report, and the service log had it: two switches of
  one session in the same second, one or both failing with `stat
  <id>.jsonl.tmp: no such file or directory`, because every copy to one
  destination staged through the same `.tmp` and began by deleting it as a
  leftover. Reproduced by two simultaneous `POST /account` calls on a session
  with a long transcript (both failed, the session stayed put). Four rules now
  hold, each pinned by a test: moves of one session are serialised and the
  session is re-read from the manager INSIDE that lock, so a move that waited
  copies from the account the session is on now rather than one it has left
  (`TestAMoveCopiesFromWhereTheSessionIsNow`); failover's `movedByHand` is asked
  under that lock (`still`), so a pick landing while failover copies the
  transcript can no longer be overridden by it; a failover already under way for
  a session makes the next one for the same wall stand aside (`begin`/`end`;
  one wall can end two turns); and `copyFile` stages through a temp name of its
  own. Underneath, `Manager.restart` is serialised per id (`IDLocks`) and
  `Create` checks and claims an id in one critical section, since two respawns
  could both pass the old check and leave a second CLI running that nothing
  could close. The web pill says where a move is going while it happens
  (`app.movingTo`, kept with its tab and a generation, so another tab never
  shows it and an earlier pick finishing never clears a later one), and a
  connection swap superseded by a newer one is dropped rather than installed
  over it (`swapGen`). Measured against the build before this, with a 61MB
  transcript: two simultaneous switches answered one 200 and one 400 `session
  <id> not live` every time; after it, both answer 200 and land in turn.
- **A switch onto a provider whose login is dead is refused before the session
  is touched** (`providerLoginRefusal`, `providerpreflight.go`), the provider
  counterpart of the Claude account's `authOK` check. Without it the failure
  was quiet: on a machine whose Grok refresh token had been revoked, the switch
  answered 200 in 27ms, the pill named Grok, and the first prompt came back
  eight seconds later as `API Error: 400 grok auth: ...`, which reads like a
  model error, with a second switch (another full re-read) the only way back.
  It asks the native proxies' own token code, the same call a turn makes, and
  refuses (409, with how to sign in again) only when that code reports the
  login MISSING or DEAD (or the model is one kunai cannot run): a network blip,
  or a provider with an endpoint of its own, lets the switch go ahead, because refusing then sends somebody to
  sign in to a login that is fine.
- The thermal guardian (`internal/server/guardian.go`) is a whole-machine safety
  net for unattended work, not a loop feature: a loop or a session a phone walked
  away from can pin the CPU for hours, and with the lid shut that cooks a laptop.
  When the host runs too hot (sustained, with hysteresis so a one-off spike never
  nukes a session) or has been held awake past a wall-clock cap, it stops every
  session via `Manager.StopForThermal` and releases the keep-awake hold. It does
  NOT power the machine off in this phase: the heat is the running turns, so
  stopping them is the fix, and on a closed lid dropping the hold lets the machine
  sleep, which drops the CPU to idle. Sleep is the cooldown. The two arming
  conditions are the same "whichever comes first" shape as a loop's caps, and the
  wall-clock cap is the macOS-safe fallback because macOS CPU temperature cannot be
  read without root or CGO (so `cpuTemp()` returns 0 there and only the time cap
  can fire). The guard depends on a `stopper` interface, not the concrete
  `*session.Manager`, so its safety logic is unit-testable without spawning claude.
- The guard's privileged escalations (Phase 2, default off) are the hard-ceiling
  poweroff, the lid-closed hold, and reading Mac temperature. Each needs a grant
  the plain service lacks, added by `install.sh` only under
  `KUNAI_THERMAL_PRIVILEGED=1`: a macOS sudoers NOPASSWD line for
  `pmset`/`powermetrics`/`shutdown`, or a Linux polkit rule for
  `org.freedesktop.login1.power-off` and
  `org.freedesktop.login1.inhibit-handle-lid-switch`. Every privileged action goes
  through the injectable `execRun` var so a test asserts the exact command without
  running it. The poweroff is the LAST resort: it fires only when the host is still
  over the hard ceiling after the soft trip already stopped everything of ours (so
  the heat is not our load), and a denied poweroff is logged and survived, never
  fatal. The lid hold is privileged on BOTH platforms, not just macOS: a Linux
  block inhibitor on `handle-lid-switch` is denied to an unprivileged user
  ("Failed to inhibit: Access denied"), so `lidhold_linux.go` watches for the
  child dying at once and reports the refusal instead of recording a phantom hold.
  macOS `pmset disablesleep` is sticky global state, so `lidhold_darwin.go` clears
  it at boot (undoing a crash that left it on) and the server clears it on graceful
  shutdown. Apple Silicon has no unprivileged die temperature: the `smc`
  powermetrics sampler does not even exist there (confirmed on a real Mac16,12,
  "unrecognized sampler: smc"), so the Mac guard runs on thermal PRESSURE instead
  (`sudo powermetrics --samplers thermal`, levels nominal/fair/serious/critical).
  `cpuTemp()` is 0 on macOS; `thermalPressure()` carries the level, and the guard
  trips on Serious (soft) or Critical (hard/poweroff). The `Stats` split is
  deliberate: `cpu_temp_c` for degree hosts (Linux), `thermal_pressure` for Apple
  Silicon, and the UI shows whichever the host reports. The parse lives in the
  platform-neutral `thermal_parse.go` so it is testable on Linux against captured
  output even though the reader is not. The privileged reader/hold/poweroff cannot
  run from a Linux dev box; only the pressure parse and the guard logic are proven
  there, so the Mac path must still be exercised on real hardware.
- A compaction (`/compact`, or automatic near the limit) is context, not
  conversation. The CLI feeds the summary back as a plain-string `user` frame and
  writes it to the transcript flagged `isCompactSummary`; both must be dropped.
  Seeding it replayed tens of thousands of characters as a user message and buried
  the conversation on every resumed session. Only the boundary is shown
  (`CompactDivider.svelte`). The boundary is also the *only* report of the new
  context size, because a compaction emits no assistant message: drop the frame
  and the context meter sits on the pre-compaction number until the next turn
  happens to correct it. The wire spells the metadata snake_case
  (`compact_metadata`/`post_tokens`); the transcript file on disk spells the same
  data camelCase (`compactMetadata`/`postTokens`), so each side decodes its own.
- But `post_tokens` counts only the compacted *conversation*, not the fixed
  overhead that stays resident in the window (system prompt, tool schemas, memory,
  skills, tens of thousands of tokens). Setting the meter to the bare `post_tokens`
  reads far too LOW right after a `/compact` (13k when Claude's own `/context`
  shows ~50k). The overhead is NOT recoverable from the frame: `pre_tokens` is the
  full pre-compaction context, the *same basis* as the assistant usage the meter
  comes from, so `pre_tokens - post_tokens` over-subtracts and collapses the meter
  right back to `post_tokens` (this was a real, twice-shipped bug). The only honest
  source is measurement: the gap between a compaction's `post_tokens` and the first
  assistant usage after it is the overhead (plus that turn's new prompt), so the
  smallest such gap is the estimate. The meter is then `post_tokens + overhead`.
  The overhead is measured live (`Session.overhead`, refined on the first usage
  after each compaction via `pendingPost`) and seeded from the transcript on resume
  (`loadTranscriptContextTokens` returns it too, carried through `CreateOptions.Overhead`
  and preserved across `RestartWithEffort`), so a resumed session is right the
  moment it next compacts instead of only after a full turn. The compaction event
  carries both: `context_tokens` is `post_tokens + overhead` (drives the meter) and
  `post_tokens` is the raw conversation-only size (the divider shows it, matching
  the CLI's own `/compact` banner).
- Sessions spawn in `session.DefaultPermissionMode` (auto), applied as the CLI flag
  at spawn so it holds from the first tool call. Sending it afterwards is too late.
  Scheduled jobs deliberately keep `acceptEdits`: auto can still stop for a risky
  action, which for an unattended run means stalling forever.
- **Yolo mode** (`session.BypassPermissionMode`, `bypassPermissions`) is not the
  end of the mode scale, it is a different kind of thing, and
  every rule below follows from one measured fact rather than from caution: a CLI
  spawned in it sends **no `can_use_tool` at all** (verified against 2.1.222 --
  a Bash call ran with zero control requests). So kunai's own tool boundary, which
  is implemented AS a `can_use_tool` handler, is not loosened by this mode, it is
  never consulted. That boundary is the **share guard**, so a shared session and
  bypass can never coexist, and the two orders are refused in two places because
  neither covers the other: `Session.SetPermissionMode` refuses bypass while a
  `ToolGuard` is installed (shared first, then YOLO), and the share create handler
  refuses a session already in bypass with a 409 (YOLO first, then shared). A
  share's own standing mode goes through `session.ValidGuestMode`, not
  `ValidPermissionMode`, since `applyShareTier` respawns the session into it.
  Refused rather than silently downgraded: the owner turned it on deliberately.
  A **loop keeps bypass** rather than borrowing `acceptEdits` (`loopModeFor`) --
  the borrow exists to make an unattended run more autonomous, and applied here it
  would do the opposite, hanging overnight on the Bash calls the owner had
  arranged not to be asked about, which is the exact failure `LoopPermissionMode`
  exists to prevent. Two client rules. `chat.setMode` is **not optimistic**,
  unlike `setModel`, because this one can be refused: setting it locally first
  left the composer reporting a permission state the session was not in, which is
  worse than either outcome it was hiding. And `dispatch` now calls
  `Session.ReportError` instead of only logging, because a refusal nobody is told
  about reads as a broken button.
  There is **no confirmation step**, and the one that was there is worth
  recording as a mistake: it hijacked the composer, which is a thing you do to
  somebody rather than for them, and it bought nothing that the row and the
  colour do not already buy. What replaced it is what the other four modes have
  always had -- a one-line description in the menu -- plus an info affordance for
  the part that does not fit on a line. The description had to be written
  carefully, because the obvious phrasing is wrong: "runs commands without
  asking" describes **Auto** too, which already runs safe ones on its own. The
  difference is not whether it runs commands, it is that nothing is left that
  makes it stop, so the hint is "Never asks, not even about risky commands" and
  the info bubble names what that covers (deletes, `git push`, installs, network
  calls) and that it is not confined to the session's folder. One layout note
  that cost a round trip: `.mode-pop button` sets `width: 100%`, which outranks a
  bare `.minfo`, so the info button took the whole row and squeezed the label
  into one word per line -- the icon's rules are scoped through `.mrow` for that
  reason.
  It is **named rather than described**, which is the opposite of the rule the
  other four modes follow, and that is the point: "Never ask" (the first label)
  read as one more setting on the same dial, and this is not on the dial. A name
  you have to learn is a name you cannot pick by accident. The state is then
  carried by the **composer itself** rather than by the pill: `.field.yolo`
  colours the border, the caret and the text you are typing with `--yolo-ink`
  (`#e0b978`, --busy's hue at a brighter step, 10.7:1 on `--panel` where 4.5 is
  the floor for prose). Both channels are needed -- a border is chrome the eye
  stops seeing, and text colour alone shows nothing on an empty composer. This is
  the one place amber is worn by prose instead of by a dot, and it earns the
  exception the same way the brand marks earn theirs: it is the only channel
  reporting a state whose mistakes cannot be taken back after the fact.
  **Yolo is kunai's mode, not the CLI's**, and that is what makes it a mode you
  can turn on without losing the process. `Session.onPermission` answers the ask
  itself when `s.mode` is bypass, and the CLI runs in `acceptEdits` underneath
  (`CLIModeFor`). Two measurements forced this. The CLI's own
  `bypassPermissions` cannot be set on a running session -- it answers `Cannot
  set permission mode to bypassPermissions because the session was not launched
  with --dangerously-skip-permissions` -- so using it made entering Yolo a
  respawn, and a respawn blanks the conversation for several seconds while it
  reloads, on a mode people flip on mid-task. And passing
  `--dangerously-skip-permissions` on every spawn to make the runtime switch
  legal is worse than it sounds: measured in kunai against a real CLI, that flag
  **overrides `--permission-mode` entirely**, so a session in Ask stopped asking
  about a `curl`. kunai is the `--permission-prompt-tool`, so it does not need
  the CLI to stop asking; it can stop asking the person. The auto-allow sits
  **after** the share guard deliberately, so a shared session's folder boundary
  still runs first and can still deny -- the guard is now consulted under Yolo
  rather than bypassed by it, which is why this version is safer than the
  original as well as quieter.

## Channels

A **channel** is a way to reach kunai that is not the PWA. Telegram is the first;
the UI and the server both assume there will be more (Slack is already listed as
a placeholder), so the shape matters more than the one implementation.

- `internal/telegram`: the bot. It **long-polls outbound**, so kunai still exposes
  nothing to the internet and needs no inbound hole, which is the point: the phone
  does not need Tailscale running to drive a session. `client.go` is the API
  (`ok:false` is an error, text clamped to 4096 runes), `commands.go` the command
  and callback vocabulary, `store.go` the persisted token/allow-list/bindings,
  `bot.go` the poll loop and one event pump per chat.
- **Pairing, not a numeric allow list.** A stranger who messages the bot gets a
  short code (`pairCode`, ambiguous glyphs excluded) which the owner approves in
  Channels. Codes expire in an hour. An empty allow list means nobody: a chat with
  this bot is a shell on the machine, so the safe direction is closed.
- **`render.go` owns what may leave the machine.** Telegram is a third party and
  everything sent through it lands in a log nobody here controls, so the default
  (`StrictPolicy`) sends a tool's name and shape, never file contents or command
  output. The risk being guarded is not really your source, it is the incidental
  spill: a config file the agent read, a token a test echoed. `Detail` turns it on
  deliberately and is off by default.
- **Files go both ways, and each direction has its own rule.** Inbound: a message
  carrying a photo or document has no `Text` at all (what you typed arrives as
  `Caption`), so reading only `Text` made a screenshot sent to the bot vanish
  silently. The largest photo rendition is taken, a document is taken as sent (which
  covers an image sent "as a file", uncompressed), and the bytes are handed to
  `Sessions.SendFiles` -- the channel never learns where uploads live or what shape
  the model wants, so the adapter stores them in the SAME uploads dir and builds
  content with the SAME `buildContent` as an app upload. A caption-less file supplies
  its own words, because an empty prompt is rejected and strands the turn on
  "Working...". Outbound (`/get <path>`) is deliberately NOT gated on `Detail`: that
  policy guards *incidental* spill, and a path you typed is the opposite of
  incidental. It is gated on **location** instead -- `resolveInside` resolves the path
  within the session's own folder, following symlinks BEFORE the check, so no
  spelling of the argument reaches `~/.claude` credentials or `/etc`. Always
  `sendDocument`, never `sendPhoto`: the reason to look at a file the agent made is
  usually to read it, and `sendPhoto` recompresses.
- **The channel never creates a session itself.** `internal/server/channelsessions.go`
  is the adapter and the only place a chat-born session is made, so it goes through
  `armSession` (notifications, rate-limit handling), the configured model/effort,
  the right Claude account, and the same transcript seeding a reopen in the app
  uses. The `telegram.Sessions` interface is deliberately narrow (Start, Resume,
  Recent, Get, List, Close) rather than passing `session.CreateOptions` through:
  a chat does not choose a model, and the next channel implements one thing
  instead of rediscovering how a session is born. Before this, a session started
  from Telegram silently skipped `armSession` and could not be resumed at all.
- **Closing a session is not losing it, and the chat must say so.** The transcript
  is on disk, so every exit (`/end`, or the session being closed in the app, which
  is the common case) answers with `resumeOffer`: a `/resume <id>` line that
  survives scrollback and a one-tap button carrying the id. The chat's binding is
  deliberately **kept** when its session dies, because it is the only record of
  which conversation that chat was having; `current()` reports "not live", never
  "not known". Telling someone to `/new` there would throw the conversation away.
  Callback data is capped at 64 bytes by Telegram, so an id that will not fit
  drops the button and keeps the command (`resumeKeyboard`).
- **The reply is a rich message, so Markdown renders.** The model writes
  Markdown and plain text is why a heading arrived as literal `**` and a fence
  as three backticks. Rich messages (Bot API 10.1) take **GitHub Flavored
  Markdown directly** (`InputRichMessage.markdown`, exactly one of markdown or
  html), which is the dialect already in hand, so there is no converter to keep
  honest against half-streamed text. The rejected alternatives: MarkdownV2 fails
  the whole message on one unescaped character, of which model output is full,
  and HTML would mean writing that converter. Rich applies **only to the model's
  reply**; everything the bot says itself stays plain, because those lines carry
  paths and tool names that a Markdown parser would mangle (`foo_bar_baz`).
  Rich also raises the cap from 4096 to 32768 runes (`clampRich`).
- **A draft must be retired, not just outlived** (`clearDraft`). A draft occupies
  the chat until something replaces it, so posting the finished reply on top of a
  live one leaves a block of empty space under the last message that **stays**.
  Leaving the chat and coming back hides it, because that rebuilds the view from
  the message list and a draft is not in it: that asymmetry is the tell, and it
  is what distinguished this from a rendering glitch. Empty text is the only
  retirement the Bot API offers, since MTProto's `clear_draft` flag is not
  exposed on `sendMessage`/`sendRichMessage`. Only sent when this reply actually
  drafted, or the empty push would plant a draft instead of clearing one.
- **A reply streams as a draft, and falls back to edits.** `sendMessageDraft`
  (Bot API 9.3, opened to all bots in 9.5) is the endpoint Telegram built for
  this and animates text the way its own assistant does; `editMessageText` works
  everywhere but is rate-limited hard enough that rewriting faster than about
  once a second gets the bot throttled mid-answer (hence `draftEvery` 400ms vs
  `editEvery` 1500ms). `stream.go` drafts by default and decides by **trying**:
  a draft is a private-chat method, so rather than sniff the chat type, the first
  refusal turns drafting off for that chat and the reply carries on as edits.
  That flag is per chat, not per turn, so a group costs one failed call ever, and
  `Reset` deliberately does not re-arm it. Two consequences of the API shape are
  load-bearing: a draft is an **ephemeral ~30s preview**, so `Flush` must still
  post the finished reply as a real message (a short reply whose flush text
  matches the draft is the case that would otherwise vanish), and equal
  `draft_id`s **animate into each other**, so it is one non-zero id per reply,
  incremented on `Reset`. The accepted cost: prose written before a long tool
  call scrolls off when its preview expires and returns when the turn ends.
  Rich and drafting are **two independent capability flags**, degraded one rung
  at a time (rich draft -> plain draft -> edits), each remembered per chat.
  A refused *draft* only loses a preview so it degrades and returns, but a
  refused *final send* would lose the whole reply, so `post` retries plain
  within the same call. `Reset` re-arms neither.
- **A downgrade needs a refusal, not a hiccup** (`unsupported`, `giveUp`). A
  capability is off for the life of the chat, so only a flat 4xx from Telegram
  may cost one: a transport timeout and a 429 both say nothing about what the
  chat supports. Degrading on any error is what made streaming "weird and slow"
  on a flaky route, since one timeout dropped rich and the next dropped
  drafting, leaving the chat on 1500ms edits for good. Every downgrade is
  logged, because otherwise the only symptom is a reply that quietly got worse.
- **`retry_after` is obeyed, not just noticed** (`backOff`, `coolUntil`). A 429
  carries a wait, and Telegram's edge caches the penalty window, so retrying
  early **resets** it and the wait gets longer: ignoring it turns one throttled
  push into a throttled turn. This was a real bug in other bots (agno #7360)
  before it was one here. Streaming pushes and the keep-alive both hold until
  the window lapses. The **finished reply is the exception**: it is the one
  thing that must not be dropped, so `post` waits the throttle out (bounded by
  `maxFinalWait`) and sends anyway. Note the 30 req/s ceiling is per bot token
  and shared across every method, drafts and `sendChatAction` included, so the
  budget is per machine, not per chat.
- **The draft is kept alive while a turn runs** (`stream.Refresh`, driven by the
  typing heartbeat at `draftRefresh`). A draft dies after ~30s and a model can
  think for longer than that without emitting a token, so without this a long
  answer showed nothing at all until it landed. With no text yet it sends an
  **empty** draft, which is Telegram's native "Thinking..." placeholder, so the
  wait before the first word reads as a wait rather than as silence. It stops
  once the real message is posted, and a placeholder never counts as `shown`.
- **A broken route is survived, and the token never reaches the log.**
  `transport.go` exists because of a real fifteen-minute outage: IPv6 to
  api.telegram.org completed 3 TCP handshakes in 10, while IPv4 to the same host
  and IPv6 to other hosts were both 10 for 10 (the v6 route left the country and
  came back at 270ms; ICMP crossed it happily, so `ping6` said all was well).
  What made an intermittent fault permanent was **connection reuse**: Go races
  the families, keeps the winner, and pins every later request to it, so winning
  once on v6 meant every poll after rode the bad path and burned the full 65s
  timeout. The fix is therefore NOT at the dial. On a transport failure (never
  on an `ok:false` refusal, which is a real round trip) the client drops its
  pooled connections and pins new ones to IPv4 for `familyPin`; a failed v4 dial
  releases the pin at once, so an IPv6-only network still works. The bot has its
  own `http.Transport` so closing idle connections cannot reach the rest of
  kunai's HTTP. Separately, the token is **in the request URL**, so a raw
  transport error puts full control of the bot into journalctl: `redact` strips
  it while keeping the wrapped error, so `errors.Is` still sees the deadline.
- **The typing indicator is a heartbeat, not a call.** Telegram's chat action
  expires after five seconds and is cleared the moment the bot sends anything,
  and a turn here runs for minutes while posting tool lines. `typing.go` re-asserts
  it every 4s, driven by the **session's state** rather than by the prompt path,
  so a turn started in the app shows in the chat too and the bubble drops the
  instant the session stops to ask permission (where it would be a lie).

## UI conventions

The PWA wears the **desktop app's two themes** (see "Desktop app"), tokens in
`web/src/app.css`: **Calm** light (cream canvas `#faf9f6`, a warmer sidebar
`#f3f0ea`, `#e0dcd3` hairlines, white cards and popovers, ink `#1f1e1c`) and
**K3** dark (true black, `#222` hairlines, off-white text, the tinted icon squares
left as the only real colour). The values are `desktop/src/theme.rs`'s, so the two
clients can be read side by side, and every component reads tokens (`--on-white`
for ink on the primary button, `--scrim`, `--shadow-pop`, `--pop-bg`, `--wash`,
the `--tint-*` pairs, `--me-bg`, `--code-bg`...), never a literal; a hex in a
component is a bug in one of the two themes. This **superseded** the dark-only
near-monochrome theme, and the rules below that are about restraint survived it.
**Light is the default and the app never opens dark** unless somebody chose
Dark, or System on a dark device (the owner insists). The choice is per device in
`localStorage` (`kunai-theme`, `lib/theme.svelte.ts`, pure rules in
`lib/themeRule.ts`), applied by an inline script in `index.html`/`share.html`
before the first paint, so neither theme flashes the other; that script also
writes the iOS status-bar style for the theme the app opens in (black-translucent
means WHITE status text, invisible over cream) and, on a nightly shell whose
light colour the server rewrote (`spa.go`), picks the night sky for dark. Settings
> Appearance offers Light / Dark / System, and the moon and sun sit in the top bar
(the chat header, the dashboard, every Page; the sidebar header on a phone).
Switching grows the new theme as a **circle from the button** (a view transition
whose pseudo-element is clipped by an animated `circle()`, 550ms ease-out cubic,
the desktop's `reveal.rs`); the dark side is always the circle, a second press
mid-sweep runs it back from where it got to, and reduced motion or a browser
without view transitions simply switches.
No glows or emojis, and gradients only where they were already sanctioned: the
dashboard's ambient wash (dark only now; on cream the white launcher card does the
lifting) and the nightly header (a lavender wash in light, the night sky in dark).
Hue means something. The clay accent (`--accent`) is kunai's own primary action
(New session's square, Send and Stop); the working blue (`--run`) is "running";
amber is "needs you"; the tinted squares (blue, peach, purple, green, grey) lead
nav items, Settings pages and session rows; code highlighting has a palette per
theme; and a colour still stands for somebody else's product where it is the
identity (brand marks, the Usage agent palette). Fonts are the desktop's: **Inter**
(UI), **JetBrains Mono** (data, paths, code), **Newsreader** for Claude's replies in
light, and Inter for replies in dark, where the serif's thin strokes shimmer
(`--reply`). Paths use the rtl-ellipsis trick and need `unicode-bidi: plaintext`
to keep the leading slash from jumping to the end.
**Ligatures are off** (`font-variant-ligatures: none` on `:root`, restated on
`code`/`pre`/`.mono`), because the code shown must BE the code. JetBrains Mono
(like Geist Mono before it) ships
coding ligatures on by default, so `!=` painted as one glyph and `args[1:]...)`
painted as `args[1:].)`: a reader judging a pull-request finding against its hunk
was reading characters the file does not contain, with no way to know. Set on the
root rather than per surface because the property inherits and the font is
switched in thirty-odd scoped stylesheets, so any list of selectors would be one
component behind for ever. The cost is fi/fl in sans prose at 12-13px, which is
not perceptible; the serif Claude's markdown is set in gets them back, where the
type is large enough to tell.

**An icon is drawn, never typed.** Every control in kunai is a 24-box inline SVG
at stroke 1.7, and the review workspace briefly broke that by using APL quad
characters for its two panel toggles. JetBrains Mono does not carry them, so the
browser fell back and the two controls in the top corners of the screen rendered
as empty boxes: literally tofu, on the newest surface in the app. A glyph is only
as portable as the font behind it, and the fonts here are chosen for text.

- **A failed action is a toast, never a line in the scroll area**
  (`lib/toast.svelte.ts`, `components/Toast.svelte`, one mounted per entry
  point beside `<Lightbox />` and for the same reason). Three surfaces were
  appending errors to the end of a scrolling column: the review (Post is a
  button in the bar at the BOTTOM, so the reason it failed rendered above it,
  after however many findings there were, styled like a footnote), the chat
  (`chat.errorLine`, which was also never cleared, so a refusal stayed at the
  end of the conversation long after it stopped being true), and the guest page.
  Toasts sit at the TOP centre, which is chosen for this app rather than copied:
  kunai's primary actions are all at the bottom, so a sticky error in the usual
  bottom corner would sit on top of the button you press to try again. An ERROR
  does not auto-dismiss, because it is the answer to something you asked for and
  usually names what to do next; anything else does. Identical messages collapse
  rather than stack, since pressing a failing button three times is one problem.
  Four things the first version got wrong, all of them the same mistake -- a
  toast is an ANSWER, and an answer has to be readable without being read.
  It sat 12px from the top, which on every screen with a header put a floating
  panel across the row holding the title and the actions, so it read as
  something having gone wrong rather than as a reply; it clears the chrome now.
  The kind was a 2px inset shadow down the left edge, invisible at a glance and
  indistinguishable between the three; it is an ICON in the colour that already
  means that thing here. The text was a paragraph -- "Applied to
  internal/server/shareupload.go:196 (-1 +2). Not committed." is two sentences
  in a 560px box -- so a toast is now a title plus an optional quieter `detail`
  line, and the copy was rewritten to fit. And an auto-dismissing toast fades
  over its last half second, because a message that vanishes with no warning
  reads as a glitch the first time it happens; the close button is only on the
  errors, which are the only ones that wait. The card is the desktop's alert
  (white, a hairline, two close shadows); the burning dwell hairline it had
  before could only sit ON the rounded card's border, a stray grey line across
  the foot of every toast, which is why the desktop dropped it and so did this.
  An error next to the FIELD that caused it (a dialog, a form) stays where it is:
  that is validation, and a toast is worse for it.
- The composer floats on the canvas with no full-width divider or band; the
  field's own edge defines it. The chat header is the exception: it is short and
  ghost-buttoned (no chrome at rest, a panel fill on hover) and sits on a hairline
  that **fades at both ends** (a masked gradient, not a hard rule), so the compact
  top chrome reads as a seam over the canvas. A hairline `.asep` sets the terminal
  Close action apart from the safe ones.
- **The sidebar is the desktop's tree** (`lib/sidebarTree.ts`, the desktop's
  `api/sidebartree.rs` + `sidebar.rs` ported and unit-tested;
  `Sidebar.svelte` draws it): a serif wordmark, the tinted-square nav (New
  session, Search, Needs you with its red count, Reviews), then machine > folder
  > session with curved guides (6px elbows), then Usage, Settings and the
  account row under a hairline. Machines sort this one, online, checking,
  offline; a peer nobody has asked yet is *checking* (`Machine.checked`), never
  offline. A folder with a session at work is always open, any other only if
  touched within a week, and what was opened or closed by hand wins and is
  remembered (`kunai-sb-folds`). Home and `/tmp` sessions go under Other (last),
  a `cwd_gone` session is hidden, each folder shows its newest three (live ones
  always) and N more, and the newest 40 past sessions are held (the rest are in
  All sessions). Since the astra port it follows the desktop's newer rules too:
  every machine is a level even when there is only one ("This Mac" / "This
  machine"); a machine opens by default only when it is this one or holds live or
  unread work, and an offline one is one muted line that cannot open; a closed
  machine or folder shows totals (bell, ring, unread dot); folders and families
  sort by urgency, then recency, then name; a delegated session nests one level
  in under its parent, the family naming its accounts; a branch shared by a
  folder's live work is named on the folder, several under each title; three
  sessions or fewer on one machine opens everything; View all sessions under the
  list opens every group with nothing held back (a fold ends it and keeps the
  rest open). Colours are the desktop's `astra()` set as `--a-*` tokens and
  glyphs its icon set (`lib/glyphs.ts`). Search (Ctrl/Cmd K) opens a field (with
  the machine scope) and expands everything it matches; Needs you opens the one
  session waiting or lists them; Reviews goes to the dashboard's pull requests.
  Pins are plain rows above the tree and the snoozed shelf sits below it; every
  row keeps its menu; a folder offers + (new session) on hover and a menu with
  a worktree session where it is a repository, View all sessions, and clearing
  its past sessions (armed). New session and a machine's + aim the New session
  screen (`app.launchAt`), which is the desktop's: the question beside the
  mountain print, the composer's sheet (attach, permission mode, model, effort
  bars, Send) over the destination line (machine / folder / checkout, account),
  then Recent folders and Machines; the quota, vitals, pull requests and
  schedules follow under it. The desktop's mic has no web counterpart.
  Channels, Accounts and Providers left the foot for the Settings tree (the
  account row opens Accounts). On a phone the sidebar scrolls as one page,
  rows are 44px, and Usage, Settings and the account are one row along the
  bottom edge. The rules below about headings and rows describe what the tree's
  rows are made of: grouping (`grouping.ts`) still decides a folder's LABEL.
- **Settings is the desktop's machine-first tree (S7)** (`SettingsTree.svelte`,
  `lib/settingsTree.ts`): opening Settings swaps the sidebar for Back to
  sessions, App (Appearance, Notifications, Machines), This computer, then every
  other machine folded, each page a tinted square. The machine Settings is about
  is open; another machine's page is `/settings/<machine>/<section>`. A page
  opens with a breadcrumb and its icon, and its groups are white cards
  (`.st-card`, reversing settings.css's no-box rule for the group itself, since
  the approved desktop design draws groups that way). On a phone Settings opens
  on the tree (`/settings`, `app.settingsIndex`) and a page's back button
  returns to it; with the sidebar collapsed on a wide screen the tree sits
  beside the page.
- Sessions are grouped in the sidebar by the codebase they belong to
  (`web/src/lib/grouping.ts`, pure and testable). Two kinds of heading, and the
  difference is who chose the name: a **project** group is derived, so every
  session has one for free; a **workspace** group is named by hand, which is what
  you reach for once a session holds more than one codebase and the directory it
  happened to start in stops describing it. A named heading wins over the derived
  one, sessions sharing a name group together, and clearing the name drops them
  back under their folder. Pinned stays flat (a pin is a priority list; grouping
  it would bury the thing you pinned), and a single group renders no heading at
  all, so a one-project machine looks exactly as it did before.
  What the derived heading is derived FROM took a second pass. It was the
  directory the session started in, which is not the same thing as its codebase:
  a session launched from `~/coding` got a heading called **coding**, a folder
  that holds every codebase on the machine and is not one itself. Twelve of
  twenty-five rows on this machine sat under `~`, `~/coding` or `/tmp` on that
  rule. The obvious fix -- hide a session whose folder has no `.git` -- is wrong,
  and measurably so: the two LARGEST transcripts here (51MB and 10MB) were both
  launched from `~/coding`, so it would have deleted the biggest work on the
  machine from Recent. The folder is uninformative; the session is not. So
  `Meta.Project`/`HistoryEntry.Project` carry a derived answer and `groupLabel`
  prefers `repo || project || cwd` (most-specific claim first: `repo` is "cwd is
  a worktree OF that codebase", `project` is "cwd is part of, or did its work in,
  that codebase"). It is derived in two steps. `project.Root` walks up for a
  `.git`, which alone merges `kunai/web` back under `kunai` and costs a few
  stats; that is all a **live** session gets, because this runs on every poll and
  reading a transcript per session per poll to improve a heading is not a trade
  worth making. A **past** session gets the second step (`projectDir` in
  `history.go`): cwd is a container, so ask the transcript where the work went.
  Every transcript line records the directory the agent was in, so the immediate
  child of cwd that most of them name is the codebase -- bucketed by immediate
  child, or a session that spent its time in `hiring-god/web` files under a
  heading called **web**. This is free, and staying free is the constraint:
  `claudeTitle` already read a 128KB tail of every transcript on every poll, so
  the histogram rides those same bytes (`tailBytes` read once, `claudeTitle` and
  `tailDirs` both fed from it). Taking it from the head instead would have meant
  giving up `probeTranscript`'s early break and unmarshalling sixty whole lines
  per transcript per poll, for a worse answer -- the tail is the better sample on
  its own terms, since it reports where the session was working by the end rather
  than which folder somebody typed at the start. Three things a candidate must
  be, each of which a real session tripped over: not a dotfolder (`~/.claude` is
  not a project), a directory that still **exists** (a heading you cannot start a
  session in is a bad heading, and one deleted folder was outpolling the right
  answer 25 to 26), and a **clear winner** (twice the runner-up, at least three
  lines). A near tie is not noise to be broken: it means the session genuinely
  spanned several codebases, there is no single honest heading, and the right
  answer is to leave it under its folder where naming it a workspace is offered.
  Measured on the real corpus: container headings 12 rows -> 8, four sessions
  moved to the codebase they actually worked in, `/api/history` unchanged at 37ms.
  The residue: a **live** session launched from a container folder keeps that
  folder as its heading until it closes, since only the transcript can rescue it.
- The workspace name lives in `sessionMetaStore` beside the rename and the pin,
  keyed by session id, because the grouping has to **outlive the process**: a
  session named while running must still be in that workspace tomorrow when it is
  a transcript in Recent. That is also its one limit: a closed session's project
  list died with it, so `Meta.Projects` (the count that marks a session as worth
  naming) is live-only, and an *unnamed* multi-project session falls back to its
  directory once closed. Naming it is what makes the grouping permanent.
- (Superseded by the tree's single-line row, which leads with the desktop's
  status square -- blue spinner working, peach bell needs you, grey dot resting
  -- and keeps the honest states below: `Needs you`, the turn clock from
  `TurnStartedAt`, agents in the background, Woke, Done, the branch as a mono
  suffix, and a brand mark only when the provider is not Claude, as on the
  desktop. What follows is the reasoning those states rest on.)
  A live session in the sidebar is a **three-line row**, read top to bottom:
  the codebase and what the agent is doing (`Working 17s`, or `Needs you`), then
  the session's title bright and bold, then the branch the work lands on and the
  brand mark of the account paying for it (`web/src/lib/providerMarks.ts`).
  **Each line appears only when it has something to say that is not already on
  screen**: the project is dropped when the group heading directly above already
  says it, and the branch line is dropped when there is no branch, in which case
  the mark rides on the title. Rendering all three unconditionally printed the
  same folder name on the heading, the row's top line and inside its bottom line
  at once. The branch is read from `.git/HEAD` for ANY session
  (`project.Branch`, applied in `worktreeStore.tagRepos`), not just a kunai-made
  worktree, or that line would be blank for most sessions. The active row takes a filled card, which
  earlier single-line rows deliberately avoided; with three lines the list needs
  a shape to say where one row ends. A past session stays a quiet single line.
  The status badge here was **tried once before and reverted for lying**, and
  what makes it honest now is data rather than presentation: only `running` and
  `awaiting_permission` are ever named (a resumed session reports `starting`
  until its first prompt), and the duration comes from `Meta.TurnStartedAt`,
  stamped in `startTurnLocked` and zeroed when the session goes idle -- never on
  `awaiting_permission`, which is the same turn paused, so approving does not
  restart the clock. A resumed session has no running turn and therefore shows
  no duration, which is the honest answer rather than a clock started at reopen.
  The client prefers an open tab's socket over the polled list for both the
  state and the start time (`liveState`, `liveTurnStart`), because the poll is a
  cycle behind by design -- but ONLY once that socket has actually heard the
  state (`ChatConnection.heard`). Its seed is `idle`, which is a real value and a
  plausible one, so before the fix a tab that had just opened answered "idle"
  with total confidence for a session that was mid-turn, and a socket that never
  connected answered it for ever. That is not a blink: opening a running review
  made the review view announce "this review stopped and never finished", and it
  drops the sidebar's own `Working 17s` for the same reason. Caught by giving the
  review smoke test a running fixture, which is the state nothing had covered.
- Open sessions live in a tab strip (`Tabs.svelte`), terminal-style, rendered as
  the **left of the header's top row** so the session actions ride the same line
  to its right (Chat.svelte's `.toprow`); the path sits on a quieter second row
  (`.pathrow`). Tabs is nested in the header rather than a sibling above it, which
  is why Chat imports and renders it, not App. Each tab keeps its own
  `ChatConnection` alive, not just the active one, so switching is instant and
  every tab's dot reports that session's real state: a tab is an agent that keeps
  working while you look at another one, so the strip doubles as a status board
  (amber pulses when a session needs you). Closing a tab only detaches the view;
  ending a session is a separate, explicit action.
- The header is one row and holds only what you **act on**: back/home, the tabs,
  and the action buttons. A session's *reference* context (cwd, git branch, the
  account it runs on, the codebases it spans) is not an action, so it lives
  behind the info button in `SessionInfo.svelte` (a small popover, folder
  copyable) rather than taking chrome. This retired three scattered bits at once:
  the cwd row, the `+N projects` pill, and repeating the account. The tab still
  names the session and shows its status; a fresh session's empty state still
  shows the cwd on open, so nothing is lost by moving it off the bar.
- The header's top row is the topmost chrome, so **it** owns `--safe-top` (a
  phone's status bar); the tab strip inside it no longer insets, and nothing
  below re-insets. Whatever is topmost carries the safe area.
- Mono is the data voice, and it is what makes the chrome legible at a glance: the
  context meter (`Context.svelte`), the token split, the project card, and the
  composer's paths all read as data, not prose. Prose explains; mono states.
- A turn's footer carries the turn's stats (duration, token split, cost) and a
  Copy button. The numbers come only from the live `result` stream and are never
  written to the transcript, so a turn seeded on reopen shows Copy but no stats:
  that is a known limitation, not a bug to keep chasing.
- A turn's tokens are shown split (new vs cached) with an info button, never as one
  total: a long turn re-reads its context on every tool call, so the total runs to
  millions and reads as nonsense next to the price.
- Anything that is context rather than conversation gets a card, not a bubble: a
  project joining the session (`ProjectCard.svelte`) and the files a message carried
  (`FileChips.svelte`) are metadata, and neither ships bytes back to the client.
- Queued prompts sit above the composer, numbered, because the order is what they
  run in. While a turn runs, Send stays next to Stop and queues.
- A loop shows one meter, not two. It ends at whichever limit arrives first, so
  the only honest reading of how close it is to over is the nearer of the two, and
  the line under it names which one and roughly when (`web/src/lib/loop.ts`). A
  budget you only learn about afterwards is not a safeguard, so the limits are the
  middle of the start form under the sentence that says what they do, not settings
  at the bottom. Iterations are hairline seams like a compaction boundary, never a
  card each: at fifty of them they would drown the work they exist to mark.
- Code syntax highlighting is the **one place hue is used to carry meaning**, and
  it is assigned by what a reader is actually looking for. Code here arrives
  inside a reply, in a log of what an agent already did, usually skimmed: the
  information is in the VALUES (the string it wrote, the path it touched, the
  number it chose) and the NAMES it called, while `const` and `function` are
  scaffolding you already know is there. So saturation goes on values and names
  and the structure recedes — the inverse of an editor theme. Four hues, in
  kunai's own muted register rather than an IDE's (`--code-string` sand,
  `--code-number` orchid, `--code-name` cyan, `--code-keyword` slate), none of
  them colliding with the green and red that mean status elsewhere. Every one
  clears 4.5:1 against the code block's `--bg`, comments included: kunai's source
  is comment-dense and those comments are the reasoning, so they recede without
  being the faintest thing on screen (they sat at `--text-4` and 3.1:1 before).
  A ```diff block keeps `--live`/`--alert`, since those already mean added and
  removed everywhere else. This deliberately **replaced** an all-grey theme whose
  rule was "differentiation comes from brightness, not hue"; that read as
  uniform at a glance, which is the one thing code cannot afford.

## Desktop app

`desktop/` is a native client in Rust on GPUI (Zed's UI framework), in the new
"Calm" design (cream canvas, borderless sidebar, Inter UI, Newsreader replies,
clay accent). It is one more client beside the phone and the browser: the Go
server stays the source of truth and the app speaks the same REST and
`/ws/app/{id}?since=<seq>` protocol the PWA does. It has its own Cargo
workspace and is not part of the Go build or the release workflow yet.

- **GPUI is pinned to one Zed commit** (`Cargo.toml`), because the standalone
  `gpui` repository is still a placeholder and the crates.io release is old.
  A git dependency does not inherit Zed's `[patch.crates-io]`, so the patches
  GPUI needs are repeated in ours at the same revisions; bumping the commit
  means re-reading Zed's patch section. The Rust version is Zed's
  (`rust-toolchain.toml`).
- **`model.rs` is the contract** between the data side (`api/`, `app.rs`,
  `ui/shell/`: wire types mirroring `protocol.go`, a socket thread per open
  session with `since` replay, a poller for lists, `ChatState` mirroring the
  web's `ChatConnection.apply`) and the UI side (`ui/conversation/`,
  `ui/composer/`). The UI never sees a wire event. `model::fixture()` is the
  approved reference screen, so the UI can be built and screenshot without a
  server (`cargo run --example conversation`).
- **The composer** is the "C1 Quiet" box (only the text; one Stop/Send button)
  with C4's in-chat pieces: running agents as a card in the conversation and
  queued prompts as dashed bubbles. Editing a queued prompt takes it back out
  of the queue into the box, so only the edited text is sent. Its bar carries
  the web composer's controls, designed in Calm (`ui/composer/bar.rs`, menus
  in `menu.rs`): + and the permission mode on the left, the mode always named
  by its word (Auto, Edits, Yolo) since it decides whether the next send stops
  to ask; the account, the model with its effort, and Send on the right. They
  drive the same calls the web does: `set_permission_mode` on the socket (not
  set locally, since the server can refuse Yolo on a shared session), `POST
  /effort`, and `POST /account`. The account button shows only with more than
  one account or provider, and its menu opens with the web's words ("Switches
  the account and resumes here...") and asks for every account's quota as it
  opens, so each row carries a short bar and its percentage, or "Signed out"
  for a login that cannot take the session, before anybody picks it. While a
  move runs the button names where it is going ("Grok..."), as the web's pill
  does, and only the newest pick clears it. The account shown, and whether the
  session is on a provider, come from the session's own hello
  (`ChatState.cli`) before the polled list, which runs a cycle late and put
  the old name back after a switch. Yolo is worn by the box itself (`YOLO_INK`
  on the border, the caret and the typed text), and its row has the web's
  longer explanation behind an info mark. Auto-failover's "finding an account
  with headroom" line sits above the box, as the web's banner does. `--fixture`
  fills the bar and every menu (`fixture_composer`; `KUNAI_FIXTURE_MODE` and
  `KUNAI_FIXTURE_MOVING` set the mode and a move under way) so all of it can be
  screenshot without a server.
- **A question** (AskUserQuestion, `ui/conversation/question/`) is a white
  card edge to edge with the composer, options as numbered rows (checkboxes
  for multi-select), Other as one more row that opens into a field. The
  answer rules live in `question/state.rs` and are tested there: a single
  choice has ONE answer (picking an option turns Other off, typing into Other
  lets the option go). It takes the keyboard only from an EMPTY composer
  (`QuestionShown` -> `focus_question`), so a half-written message keeps its
  digits. A single choice moves on by itself; the last question never sends
  on a pick, since a sent answer cannot be taken back. Text in a flex row
  wraps only under `min_w_0`; without it a long description ran off the card.
- **The log is a GPUI `list`** aligned to the bottom, with a per-row height key
  so a streaming reply remeasures one row; it follows new text unless the
  reader scrolled up. Markdown is parsed once per text (`pulldown-cmark`) into
  styled runs; the text field is GPUI's `EntityInputHandler` (IME-capable)
  extended to multi-line.
- **An idle window draws nothing.** In GPUI one `cx.notify()` on the shell
  repaints the whole window, so anything that notifies on a timer is a
  standing cost. The shell's one-second tick notifies only while a clock is on
  screen (`clock_showing`: a running turn or agent anywhere, or an overlay) and
  otherwise every `SLOW_BEAT` (30s) for the minute-grained notes ("3m ago").
  A list poll that brings back what it had is not merged and not drawn
  (`on_lists`, hence `PartialEq` on the wire lists), and `toast::expire` looks
  before it takes the global mutably, since taking it notifies its observers.
  The consequence for new code: **a transient state shown by elapsed time (a
  "Copied" or "Reverted" flash) must schedule its own repaint** with a timer,
  as `copied` and `revert_done` do; nothing else will take it away. Animations
  already ask for their own frames. Measured on a
  150-turn session: idle frames 1.5/s to 0.13/s, idle CPU 89 to 25 ms/s.
  `KUNAI_DESKTOP_PERF=1` prints per-second render, build and parse counts and
  private memory (`src/perf.rs`), which is how to check any of this.
- **A token does not rebuild the session.** `ChatState::conversation` runs for
  every streamed token, and it used to rebuild every turn (steps, diffs,
  footers) from the items each time, so a token cost the whole session. The
  finished turns are now kept (`api/chat/turns.rs`, `TurnCache`), keyed on
  `ChatState::version`, which `apply` bumps for every event except `delta`,
  `thinking` and `agents` (the only ones that leave the items and tool results
  alone). The rule that keeps this correct: **anything that changes `items` or
  `tool_results` outside `apply` must bump `version`**, as `prepend_older`
  does; a test rebuilds from scratch after every event and compares. A step's
  output is an `Arc<str>` because the kept turns are still cloned into each
  view model. Measured on a synthetic 300-turn session: 92 ms per token to
  5.2 ms; the rest is that clone (see the PR for the next step).
- **Headless development:** `scripts/shot.sh out.png [wait] [args]` runs the
  app on an Xvfb display sized to the window with Vulkan on the NVIDIA GPU and
  screenshots it. There is no input simulator on the Linux box, so the app
  drives itself: `--drive "<steps>"` (`src/drive.rs`) clicks, types, scrolls,
  drops files and takes `shot:PATH` screenshots through the window's own input
  dispatch, sending to the NEWEST window so a panel the app opened can be
  driven too. The first click after launch is sometimes dropped; a `move:`
  first makes it land. `examples/xpress.rs` presses keys at the X server
  itself, which is the only way to prove a system-wide shortcut: press and
  release must be paced like fingers, or the listener rightly ignores it.
- **The fast loop** is `scripts/preview.sh EXAMPLE out.png [secs] [-- flags]`:
  it builds one of `examples/` (conversation, settings, quick, screens; each
  header lists its flags, and most need no server), shoots it on a display of
  its own and stops both the app and the display. Start there, not with the
  full app. Three things made agents slow, all measured: a fresh
  `CARGO_TARGET_DIR` rebuilds GPUI from scratch (an hour), so everything uses
  the one shared dir, which the script sets; that dir takes one build at a
  time, and agents in different worktrees also rebuild each other's copy of
  the crate (a 29s build became a 217s check with three running), so run ONE
  desktop agent at a time; and full debug info made the debug binary 998MB,
  which is why `[profile.dev]` keeps line tables only. `shot.sh` leaves its
  Xvfb running by design (a reused display); `preview.sh` does not.
- **The PWA is the specification of behaviour and words, never of the look.**
  Every desktop screen is designed fresh in Calm; a reskinned PWA layout is
  the thing the owner rejected. One file per job (split past ~600 lines) and
  one copy of each widget; `ui/motion.rs` holds every timing, curve and spring.
- **Builds on a Mac with only the Command Line Tools:** GPUI's
  `runtime_shaders` compiles the Metal shaders at startup. A binary you build
  yourself needs no signing to run.
- **The Mac title bar is ours:** transparent, its window buttons placed in the
  sidebar header (`TRAFFIC_X/Y`), the header and top bar drag the window. With
  the sidebar closed the rail is the approved design's 76px column
  (`rail::RAIL_W`) on the sidebar's own ground and rule, wide enough to hold
  the window buttons, with the expand button 13 under them; then New session,
  Search, Needs you (its count a 15px circle) and Reviews as 40px targets, and
  at the foot the history button (it opens the tree with View all on), Usage,
  Settings and the account. The top bar no longer repeats the toggle and its
  content starts 10 after the rail (`rail::bar_pad`). An earlier 96px rail was
  rejected as a beige column for three circles; the approved 76 is the
  design's answer to the same problem. Usage, Reviews and Settings name
  themselves in their own header; the top bar does not repeat it.
- **The sidebar is arranged by where work lives** (`ui/shell/sessions.rs`,
  `api/sidebartree.rs`), as the approved "astra" design
  (`kunai-notes/designs/sidebar-astra`) draws it: 288 wide (the design's 328
  read a little big), nav rows of 35,
  pins under a rule, then every machine as a level of its own (even one, called
  "This Mac"), its folders, and their sessions, joined by 1px guides with
  rounded elbows. A row is marked by what it needs: a peach bell (Needs you),
  a blue ring with its clock, a blue dot for a result nobody has opened yet
  (`Shell::unread`, set when a turn finishes off screen, cleared on opening),
  or nothing for history. Folders sort by the most urgent thing in them; a
  delegated child sits one step in under its parent, and the two name their
  accounts ("Claude", "Codex"). A closed machine or folder shows totals of
  what it hides. A folder with work running or waiting can never be folded
  (kept from before: a session that needs you never hides), which the design
  would allow; any other folder is open if touched in the last week, which
  the design would fold. "View all sessions" under the list opens everything
  and drops the previews; a fold while it is on ends it and keeps the rest
  open. Hover replaces a row's trailing metadata with its + and ... actions; a
  folder's ... offers New session here and all its sessions. Every sidebar
  popover (the session menu, Needs you, the account and machine switcher)
  opens beside the sidebar at its width + 6 in the design's popover
  (`ui/shell/astrapop.rs`); the session menu is Rename, Pin, Snooze until |
  Share, Session details | Close, Delete, its single-key shortcuts still
  answering though no longer printed. The switcher lists machines in the
  usual order with those that cannot be reached disabled.
- **The fleet is read on a beat, not once** (`ui/shell/fleet.rs`). The
  sidebar draws exactly the machines in the hub's registry, and that registry
  used to be read at start and when the account card or Add a machine
  opened. The hub lets a discovered peer go after four minutes down (and
  names none at all until its first scan after boot), so a read in that
  window dropped the machine and nothing read again: a Linux box that lost
  power came back, the hub listed it online, and the Mac's sidebar never
  drew it until the app restarted. It is now read every `REGISTRY_EVERY`
  (30s) and on window focus, the newest read wins, `plan_fleet` restarts
  the poller of a machine that returned or moved, and a peer's poller backs
  off to every 15s while it does not answer and never ends on its own.
- **The New session screen** (`ui/shell/home.rs`, `ui/composer/sheet.rs`) is
  the approved "astra" design (`kunai-notes/designs/new-session-astra`): the
  heading beside a mountain print (`assets/art/ridge.svg`, rasterised to
  `ridge-day@3x.png`/`ridge-night@3x.png` with its grain baked in, since GPUI
  draws an svg as a one-colour mask), the composer's sheet (`Composer::embedded`)
  inside an outer edge with the destination line under it (machine / folder /
  this checkout or a worktree, the account at the far end), and Recent folders
  beside Machines. The account lives on that line, not in the sheet's toolbar;
  effort is its own four-bar button. Every picker hangs 16 under its button
  (`menu_at`), and the lists fade while one is open. Its colours are
  `theme::astra()`, kept apart from `Theme` so the conversation keeps its own.
  `--fixture` is the busy sample (`api/busyfixture.rs`), drawn through the real
  sidebar rules.
- **Usage and X-ray** (`ui/usage/toolbar.rs`, `ui/usage/xray/`): the Usage
  toolbar is drawn INSIDE the shell's top bar (`UsageView::toolbar`, the shell
  observes the view so the bar repaints), so the screen has one 64px band of
  chrome; the screens example has no shell and lets the view draw it
  (`set_hosted`). X-ray is a ranking of what to fix beside a preview of the
  selected finding, and a session page whose context trace is drawn in a canvas
  (`trace.rs`): the x axis is CALLS, not time (dates label only the ends), the
  y scale is a fixed 1M, the local space is the design's (986 x 260, x stretched
  to the width, height never), and only context (blue) and rebuilds (orange)
  wear a hue. A finding is phrased on the client from its `facts`
  (`words.rs`); a server too old to send them keeps its own sentences, and
  nothing is computed that the facts do not carry. Findings overlap, so they
  are never summed into savings, and the ranking is the server's. The
  preview's evidence is the finding's own session, read in the background and
  shared with the drill-down's cache. Opened from a finding, the session page
  opens that finding first and pins it on the trace; a summary finding with no
  whole-session twin (prompt overhead is per period) is shown as its own row
  scoped to the period. Tabs and table headers do not stick (GPUI has no
  sticky positioning), and type carries no tracking (no letter spacing).
- **The quick panel** (`ui/quick/`, `ui/shell/quick.rs`, `src/hotkey.rs`): a
  system-wide shortcut (Cmd+Shift+Space / Ctrl+Shift+Space, changed in
  Settings > This app by pressing the keys) opens a floating panel over
  anything. It is the owner's "L . Frosted" design (`.claude/quick-spec/L1`,
  `L2`): warm glass, a search row, rows of a tinted square, title, project
  and state ("Needs you", a live clock, "4m"), the selection a brighter pane,
  and a footer naming what Enter and Cmd+Enter do. A fixed-size panel in
  sections: live sessions by how much they want you, a few recent ones to
  resume, and Start (new session, Usage, Settings, Reviews, open kunai). Enter
  opens a live session to read its last reply, allow or deny (Cmd+Y/N), reply,
  or stop (Cmd+.). A session opened there uses its own connection, opened
  quietly and closed with the panel. While the panel has focus it holds the
  keyboard, so the system never sees the shortcut: the panel answers the same
  keys itself to close. The shortcut's own key release moves focus on X11, so
  the panel only treats losing focus as "clicked elsewhere" once it has
  actually held it.
  **The glass is real only on a Mac, and only because the window IS the
  panel** (`ui/quick/frameless.rs`). GPUI's `Blurred` background puts the
  system's blur under the whole window, square; the window used to be the
  panel plus a shadow margin, which is the ghost box the owner saw. So on a
  Mac the margin is 0, the blur view is cut to the card's 20px corners (a
  stretchable mask image, and the layer's corners as a second hold), and the
  shadow is the system's, re-read once the panel has painted. A GPUI shadow
  would need the margin back and darkens translucent glass from underneath,
  since it is not cut out under the card. The card is 72% over the blur; with
  no blur (Linux, or a Mac where the blur view could not be found) it is 94%,
  and elsewhere the window keeps its margin for a GPUI-drawn shadow. The Mac
  glass has to be judged by eye there: nothing on the Linux box can show it.
- **The Usage screen's Quota card** (`ui/usage/quota.rs`) is read in two
  seconds or it has failed: one row per account with two slim inline meters
  (the window names said once, in the column heads), accounts grouped under a
  small machine heading, the reset as a short relative time, and the fullest
  window named once in the card's head. Clay past 75%, red past 90%, gray
  otherwise; an empty window draws an empty track. An account with no numbers
  is one quiet line (`status · fix`, the detail on hover), never the server's
  raw error. `cargo run --example screens -- --fixture` shows every state.
  The account popover (`ui/shell/account.rs`) shares the card's naming
  (`window_name`, `pct_label`, `trouble_of`), so a window is called by its
  length there too and a dead login reads as its state, not "Quota
  unavailable". The PWA's Home still calls the long slot "weekly".
- **The menu bar** (`src/menus.rs`): kunai, File, Edit, View, Window, Help,
  set last in startup because a Mac menu reads each item's shortcut from the
  keymap. Every item sends an action the app already answers. The Edit items
  are menu actions every text box also answers, bound with no context, so a
  box's own binding for the same key still wins and an item greys out where
  nothing can take it. Shell items have a global fallback so they work with
  the quick panel in front. `set_menus` draws nothing on Linux or Windows.
- **Settings is a place, not a panel** (`ui/settings/`): opening it swaps
  the sidebar for a tree and the screen for the page picked in it; Back to
  sessions or Escape swaps them back, and up and down move through the tree.
  The tree is This app (Appearance, Voice, Quick panel, Updates) and then
  every machine with its five pages. Only the machine the window is pointed
  at is open and every other one is folded to one row; a fold set by hand
  holds for the session, and picking another machine's page opens it and
  folds the one it replaced (`tree.rs`, pure and tested). Its guides are
  the session sidebar's own code (`ui/treeguide.rs`). Every row is 52px: a
  16px outline icon (`assets/icons/line-*.svg`), the label, and one fixed
  240px column every value, drop-down, switch and link sits in (`look.rs`
  holds the numbers). Flows stay inline in their group, never in a dialog.
  `--fixture` seeds a three-machine fleet so it can be shot without a server.
- **Settings reads the fleet from the app's own server**, the one the app
  runs beside, whichever machine the window is pointed at; Usage does the
  same. A peer's registry calls that peer `is_self`, so reading it from the
  window's machine drew Linux as "This Mac" and left the Mac out. The
  window's machine only chooses which machine Settings opens on, matched by
  its address in the registry, else this computer.
- **Choosing a folder is a search** (`ui/shell/browse/`, `search.rs` pure and
  tested). The dialog opens on a focused field: empty, it offers Recent then
  Projects (the machine's git checkouts, latest worked in first); typed into,
  it ranks every folder the machine knows (exact name > prefix > substring >
  subsequence > path subsequence, with recent and checkouts first INSIDE a
  tier, never across one); `/` or `~` makes it a path completed a segment at
  a time from `/api/browse`, Tab completing. The folders come from
  `GET /api/browse/index` (`internal/fsbrowse/index.go`): home, four levels,
  at most 5000, dotfolders and dependency/build folders skipped, symlinks
  not followed, macOS's protected home folders named but never entered (or
  building it would raise the Documents prompt), one walk at a time cached a
  minute, a cold request held at most 400ms and then answered `partial`. It
  is sent whole and filtered on the client, because a search across the
  tailnet per keystroke is not instant. It reaches nothing `/api/browse` does
  not already list, and an older server without it falls back to its home
  listing. The PWA's pickers (`NewSession.svelte`, `AddProject.svelte`) are
  still the breadcrumb browser.
- **The app's own settings** (`src/config.rs`) live on this computer, not on a
  kunai server: `Library/Application Support/kunai-desktop/config.json` on a
  Mac, `~/.config/kunai-desktop/config.json` on Linux. A file that does not
  parse is ignored, never fatal.
- **Moving an install.sh server into the app** (`src/local/handover.rs`,
  `ui/serversetup/`) waits on the thing, never on a command having
  returned. A move failed twice on a friend's Mac and worked on the third
  try with nothing changed, which is the signature of races a first attempt
  loses: `launchctl bootout` returning before launchd has taken the service
  down (it is now polled, not read once), the old process holding the port
  after it stops answering (WaitStopped also connects to every address it
  bound and always runs, loaded or not), a server started into a held port
  exiting and waiting out KeepAlive's 10s throttle (WaitReady kickstarts it
  every 10s), and a first start in a new app outlasting 30s (now 90). A
  rollback's bootstrap waits for the app's server to let go of the port and
  retries. Move in from Settings and Try again on a failure run the check
  "asked", so they always answer (they used to do nothing silently unless a
  Terminal install was there to offer) and finish a half-done move on the
  sheet. Each step's sentence (`Step::doing`) is shown while it runs.
  Unproven on a real Mac with an old install; the fake in
  `handover_tests.rs` carries each lag as a clock.
- **Add a machine** (`ui/addmachine/`, `src/remote/`): installs kunai on
  another computer over SSH (pure-Rust `russh`), host key trusted on first
  use and kept in the app's own known_hosts, the installer carried inside
  the app. Credentials are used for the install only. One field takes
  `user@host[:port]` (`model::parse_address`, IPv6 in brackets); "My keys",
  the default, tries the ssh agent and then `~/.ssh/id_{ed25519,ecdsa,rsa}`
  like `ssh` does, and only when every one is refused does the sheet ask
  for a password or a key file, in place. The work is one checklist
  (`model::rows`, pure and tested). **Claude Code is asked about BEFORE
  kunai**, though the picture once drew it after: `install.sh` refuses to
  run without it, so Skip stops the run and says why. Install runs
  Anthropic's own `curl -fsSL https://claude.ai/install.sh | bash` on that
  machine (`remote/claude.rs`, macOS and Linux only) and proves it by
  asking `~/.local/bin/claude --version`, since a non-login SSH shell rarely
  has `~/.local/bin` on PATH. Once kunai answers, the sheet reads THAT
  machine's `/api/accounts` and, when none is signed in, runs its account
  sign-in (`/api/accounts/login/*`) with the link opened in this computer's
  browser; then it registers the machine with the hub. Hide keeps it
  working out of sight; it comes back when it needs an answer or is done.
  `examples/addmachine.rs --state NAME` draws every state with no SSH
  target; `--live` drives the real sheet (point it at a throwaway sshd).
- **Worktrees** (`api/worktrees.rs`, `ui/shell/wtstart.rs`, `worktree.rs`):
  the new-session "This checkout" pill is where a worktree is chosen, and
  picking New worktree keeps its panel open for the optional name (the
  branch preview) and the setup command, shown before anything runs. The
  session's card merges, opens a pull request and discards; every refusal
  goes through `worktrees::explain`, which turns the server's sentence into
  the step to take and the folder to take it in (a dirty main checkout, a
  conflict left for you, a checkout on another branch).
- **The session menu** (`ui/shell/sessionmenu.rs`) is one menu for the top
  bar's caret and a sidebar row's right-click: icons, a key per item while
  it is open (single letters, no modifier glyphs, which not every face
  carries), quiet groups, Close and Delete apart and tinted. It heads with
  the current state (Pinned, Snoozed until 6 PM). Snooze is a flyout with
  each time spelled out; a duplicate time (Sunday's "next week" is
  tomorrow) is dropped. Delete is offered for live sessions too, closing
  first, because the server refuses to delete a running session's transcript.
- **GLM (z.ai)** is a provider kind (an API key, no proxy); its endpoint,
  models and prices live in `internal/server/glm.go`. A provider's 401/403 ends
  the turn at once (`internal/session/authfail.go`), because the CLI retries a
  401 ten times and a bad key otherwise read as minutes of "Thinking".
- **One alert** (`ui/alert.rs`): the in-window toasts and the note that
  floats over other apps after "Point at it" draw the same card, sized
  before it is drawn (`alert::layout`), because the note's window must be
  exactly as big as its card: a window larger than the card showed as a black
  box wherever nothing composites. Where something does (a Mac, Wayland, an
  X11 compositor owning `_NET_WM_CM_S<n>`) the window is see-through with room
  for the shadow; elsewhere the window IS the card, square and unshadowed.
- **The installer image** (`scripts/mac-dmg.sh`, called by `mac-bundle.sh`)
  is a drag-to-Applications window, and Finder is never driven to make it:
  `scripts/dmg-layout.py` writes the volume's `.DS_Store` and the background's
  alias record directly (stdlib only), so it builds over SSH with no
  Automation grant. Art and icon positions share `assets/dmg/layout.json`; the
  PNGs are drawn by `scripts/dmg-background.py` and checked in. In a Finder
  `WindowBounds` the y is measured from the BOTTOM of the screen, and the title
  bar is 32pt on macOS 27, so the art runs 40px long rather than end short.
  An ad hoc build is named `kunai-TEST-adhoc.dmg`, volume "kunai TEST".
- **kunai.app carries the server** (`src/local/`, `ui/serversetup/`,
  `cmd/kunai/options.go`, `internal/server/appmanaged.go`), so installing the
  app from the DMG is the whole install. `scripts/mac-bundle.sh` builds it
  for darwin-arm64 exactly as a release is built (`make mac-server`: version
  stamp, `buildChannel=stable`, the `tailscale.tags`; it cross-compiles from
  Linux too, and `KUNAI_SERVER_BIN` takes a prebuilt one) and puts it at
  `Contents/MacOS/kunai-server`. Signing is **inside out and never
  `--deep`**: the server first, hardened runtime and timestamp, under its own
  identifier `dev.kunai.server`, then the app, whose seal covers it; `--deep`
  would re-sign it as the app.
  It runs as the app's own background agent, registered the system's way
  (SMAppService, through objc2 in `local/appservice.rs`, no new dependency)
  from `Contents/Library/LaunchAgents/dev.kunai.server.plist`. Chosen over
  writing `~/Library/LaunchAgents` ourselves because the system then knows
  the server is the app's: it runs only the signed binary inside the bundle,
  shows under the app's name in Login Items, can be switched off there, and
  leaves with the app. The plain LaunchAgent pointing into the bundle is
  still written if registration is refused, so an ad hoc build still works.
  KeepAlive is in both, so the server outlives the app and comes back from a
  crash. The cost of the system's way is that **the definition is static**,
  inside a signed app, while each person's options (the address and
  certificate an earlier install used, its `-public-url`, the PATH that finds
  their `claude`) differ. So the plist says only `-options-file
  ~/.kunai/server.json`, and the server reads `{args, env, log}` from there
  before any flag is defined (env first, since several flag defaults are
  `KUNAI_*` variables; args in front of the command line so a flag still
  wins; log because a static plist cannot name a per-person log either).
  launchd expands nothing, so the server expands the `~`.
  **A server inside an `.app` never updates itself** (`updatedByApp`,
  decided from where the binary is, with `-no-self-update` for anything
  else): the swap would rewrite a file under the app's signature and the next
  launch would be refused. `/api/update` answers 409 with who updates it, and
  `/api/stats` says `updated_by: "app"` so the desktop's machine list shows
  "Newer app available" instead of an Update that cannot work. The app being
  the updater is later work.
  **On launch** (only from a bundle, only against the default server) the app
  probes once (`system::probe`: port 8443, the agent's status, install.sh's
  `com.kunai.agent.plist`, where `claude` is) and `state::choose` decides.
  Nothing here: register and start, silently, and only speak if `claude` is
  missing (with its install line). Ours: nothing. An install.sh server: a
  small sheet offering to take it over, counting working sessions and
  offering "Switch when they finish". **Nightly is never touched** (label,
  binary name, data dir or port 8444 each rule it out), and nor is anything
  this app did not recognise. The handover (`local/handover.rs`) carries the
  old service's ProgramArguments verbatim plus its environment and log,
  `launchctl bootout`s it (stopping the process is not enough: KeepAlive
  restarts it, and a bootout that errors but worked is judged by whether the
  job is still loaded), MOVES the binary and plist to `~/.kunai/old-server/`,
  registers ours with the same options and data dir, and waits 30s for
  `/api/stats` to answer **as the app's server** (`updated_by`), not merely
  for something to answer. Every step that changed something records its
  undo, and a failure undoes them last first and says why; `~/.kunai` and
  `~/.claude` are never otherwise touched. All of that is plain values in and
  out, tested against an in-memory Mac. `kunai --server-check` (the app's
  own binary) prints what it would do here and changes nothing, and
  `KUNAI_DESKTOP_SERVER_SHEET=offer|busy|running|failed|...` shows each state
  of the sheet without touching anything.
  **The sheet is the approved "U · Three questions" design**
  (`.claude/quick-spec/U1.png`), and its words are load-bearing: the first
  version said "Run kunai from the app" over a table of an IP address, a data
  path and `~/.kunai/old-server`, and the owner called it unclear and ugly.
  The person it speaks to never ran install.sh by name, so the server is
  "the background part of kunai", the install.sh copy is "the Terminal
  install", and **no address, path, "server" or "install.sh" is on its
  face**. It answers three questions (what is moving, what stays the same,
  what will I notice), and the precise detail lives in `--server-check` and,
  on a failure, behind Details. The card is centred on the page beside the
  sidebar and dims only the page, as the design does. Two claims on it are
  kept true rather than assumed. "Phone link OK" appears only when the
  public URL answered as the app's server from this Mac after the move (a
  look, never a step: a phone link that is slow is reported, not undone),
  and the footer's "Settings > App > Undo" names a real row: Settings > App
  > Background service shows where kunai runs from and, while
  `~/.kunai/old-server` holds a copy nothing has replaced (`system::kept`),
  offers "Move back to the Terminal install". Moving back
  (`handover::back_plan`) is the handover reversed and runs through the SAME
  runner with its own undo records, so a move back that fails puts the app's
  server back; it never returns a kept file over one installed since. Done
  offers the same Undo at once.
- **Motion** (`desktop/MOTION.md`, every timing in `ui/motion.rs`): each
  moment, its trigger, what moves and why, with what was built and what was
  rejected. Motion confirms an action or shows where something came from; it
  is never decoration, never loops, and asks for frames only while it moves
  (an idle window still redraws about once in 30 seconds). It honours the
  system's reduced-motion setting and `KUNAI_REDUCE_MOTION=1`.
- **The app updates itself** (`desktop/src/update/`, `desktop/README.md`
  "Updates"): a stamped release build checks its channel at start, on focus
  (at most once a minute) and every 15 minutes, never through GitHub's API
  (the `/releases/latest` redirect and `kunai-desktop-checksums.txt`, which
  names each asset's sha256 and build), verifies, and swaps itself in by
  rename. `desktop/scripts/desktop-version.sh` is the one rule for the stamp;
  `mac-publish.sh` and CI's mac job share every publish step.
- **Power** (`ui/settings/power.rs`, `ui/settings/battery.rs`, rules in
  `api/battery.rs`): a page under each machine, after Automation, that exists
  ONLY for a machine that reports a battery (`tree::machine_pages`); such a
  machine also gets the laptop icon whatever it is called. The instrument is
  the one bold element: 50 cells of 2% (`filled = round(level/2)`, a value's
  cell `ceil(v/2)`), the thresholds ticked ON it, a Linux charge limit drawn as
  dashes above it, colour by state only (warn ink on battery at or under low,
  danger at critical, grey with a dashed case when offline). The ticks sit in a
  50-column row laid out exactly like the cells, so a tick lands on its cell's
  centre with no arithmetic. A machine row (Settings tree and the session
  sidebar) carries a small battery and its level ONLY while on battery, or,
  offline, the level and the time it was last heard from; on power it says
  nothing. Two servers answer the page: the machine (its reading and settings)
  and the HUB (the app's own server: phones, chats, sent alerts and every
  machine's last reading, which is all an offline machine's page can show).
  `KUNAI_FIXTURE_POWER=offline` with `--fixture` draws linux after it went
  quiet; the settings example takes `--machine ID` and `--appearance`.
  Power alerts reach the desktop as **system notifications** (`ui/shell/power.rs`):
  the app asks the hub's `GET /api/power` every 15s and posts every alert with
  a newer id whose machine kept "Desktop app" on, in the hub's own words; the
  first answer is a baseline, never announced. GPUI already speaks
  UNUserNotificationCenter inside the Mac app's bundle (with banners while the
  app is frontmost) and D-Bus on Linux, so this needed no signing work. The
  one alert the hub cannot send is its own death, so the app watches the hub
  itself: last seen on battery and silent for two minutes, it posts the same
  "went offline" locally.
- Not yet: answering on a real Mac for the title bar, the file picker and the
  quick panel over a full-screen app.

## Commit conventions

No `Co-Authored-By` trailers, no emojis, and no em dashes in commit messages or
docs (owner requirement; the project is intended to be open source, and history was
rewritten once to remove co-author and emoji trailers).
