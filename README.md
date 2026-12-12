<div align="center">

<img src="docs/logo.svg" alt="kunai" width="112" />

# kunai

**Claude Code on your own machines, from any device you carry.**

<p>
<img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-52525b?style=flat-square" />
<img alt="Go 1.27.4" src="https://img.shields.io/badge/Go-1.27.4-52525b?style=flat-square&logo=go&logoColor=white" />
<img alt="Server: Linux and macOS" src="https://img.shields.io/badge/server-Linux%20%7C%20macOS-52525b?style=flat-square" />
<img alt="Latest release" src="https://img.shields.io/github/v/release/HEGADE/kunai?style=flat-square&color=52525b" />
</p>

</div>

kunai is a single Go binary that runs the `claude` CLI for you and serves an app
to drive it: a web app you can install on your phone, and a native desktop app.
Each session is a `claude` process on your machine, not in a terminal tab, so it
keeps working after you close the app, lock your phone or walk away. When the
turn is done your phone buzzes.

- **Your hardware, your network.** The app talks to your machines directly over
  your own [Tailscale](https://tailscale.com) network, or on `localhost` with no
  Tailscale at all. kunai runs no server in the middle and relays nothing
  through one. Your conversation does go to the model you choose (Anthropic,
  or a Codex or Grok subscription), and to Telegram if you turn that channel
  on. A push notification says only what kunai measured about its own work (a
  turn finished, how long it took, which tool wants approval), never your
  conversation.
- **One app, every machine.** Install the same binary on your Linux box and your
  Mac and they sit side by side in one sidebar.
- **Everything Claude Code does,** with the tools, permissions and diffs intact,
  plus what a terminal cannot give you: several accounts, other models, agents
  in parallel worktrees, per-turn undo, schedules, pull request review and more.

<p align="center">
<img src="docs/images/desktop-conversation.png" alt="The kunai desktop app: a sidebar of sessions grouped by project, and a conversation with a turn in progress" width="900" />
</p>

**Contents:**
[Quick start](#quick-start) ·
[The desktop app](#the-desktop-app) ·
[Features](#features) ·
[How it works](#how-it-works) ·
[Configuration](#configuration) ·
[Security](#security) ·
[Develop](#develop)

## Quick start

You need a Linux or macOS machine with
[Claude Code](https://claude.com/claude-code) installed and signed in, so that
`claude` is on your `PATH`. That is the only hard requirement. Tailscale is
optional; it is what lets your phone reach the machine.

### 1. Install on the machine you use most

```sh
curl -fsSL https://raw.githubusercontent.com/HEGADE/kunai/main/install.sh | bash
```

The installer downloads the prebuilt binary for your platform (checking its
sha256 against the release's `checksums.txt` when a hasher such as `sha256sum`
or `shasum` is present; the `gh` download fallback does not check), installs a service (a systemd user unit on Linux, a launchd agent on
macOS), starts it, and prints two links: one for this machine and one for your
phone. No toolchain is needed; the web app is built into the binary.

<sub>From a source checkout instead: `git clone https://github.com/HEGADE/kunai && cd kunai && ./install.sh`. It always builds fresh, and fetches a Go toolchain under `~/.kunai` if `go` is missing.</sub>

It picks one of three modes and never blocks on Tailscale:

| You have | You get |
| --- | --- |
| Tailscale, with MagicDNS and HTTPS certificates on | kunai on your tailnet address with a certificate from `tailscale cert`, reachable from every device you own |
| No usable Tailscale, and you answer yes to "Reach kunai from your phone too?" | kunai joins your tailnet as a device of its own (`kunai-<machine>`), so this machine needs no Tailscale app. You sign in once with the link it prints |
| Neither | a local install on `http://localhost:8443`. Everything works on this machine, and you can add the phone later from Settings > Network |

On the machine itself kunai always answers on `http://localhost:<port>` (and
`http://kunai.localhost:<port>`), so local use never depends on Tailscale being
up.

### 2. Put it on your phone

Open the phone link. On iOS, use Safari, then Share, then Add to Home Screen,
and allow notifications once it is installed. The machine that served the app
is now your **hub**.

### 3. Add more machines

Run the installer on each other machine, pointing it at the hub so its
notifications reach your phone:

```sh
curl -fsSL https://raw.githubusercontent.com/HEGADE/kunai/main/install.sh \
  | KUNAI_HUB_URL=https://<hub>.<tailnet>.ts.net:8443 bash
```

Use the hub's port in `KUNAI_HUB_URL`: `:8443` for a normal install, or no port
(443) when the hub runs as its own tailnet device.

The hub discovers kunai on your tailnet by itself, so the new machine appears in
the app with no further setup, as long as two things hold: the hub has the
`tailscale` CLI, and the new machine serves on the same port as the hub (a
nightly install on 8444 is not found by a stable hub on 8443). Anything
discovery misses can be added by address in Settings. The desktop app can also do this install for
you over SSH (see below).

### Updating

When a machine is behind the latest release the app shows an Update badge. Tap
it and that machine downloads the new binary from GitHub, verifies its sha256,
swaps it in and restarts; open sessions resume from their transcripts. Re-running
the installer also upgrades in place, keeping your sessions and settings.

### Nightly channel

New work lands on the `nightly` branch first. Every push to it rebuilds every
platform into a moving `nightly` pre-release, and you can run it **beside** a
stable install: it is a separate `kunai-nightly` service on port `8444` with its
own data in `~/.kunai-nightly`, so the two share nothing.

```sh
curl -fsSL https://raw.githubusercontent.com/HEGADE/kunai/nightly/install.sh | KUNAI_CHANNEL=nightly bash
```

Each install updates itself from its own channel, so the two never cross.
Expect rough edges on nightly.

## The desktop app

`desktop/` is a native client written in Rust on [GPUI](https://www.gpui.rs/),
in its own calm design: a cream canvas, a borderless sidebar and replies set in
a serif. It speaks the same API as the phone, so the server stays the source of
truth and you can switch between them mid-conversation.

- **Quick panel.** A system-wide shortcut (Cmd+Shift+Space on a Mac,
  Ctrl+Shift+Space elsewhere; change it in Settings > This app) opens a panel
  over whatever you are doing. It lists sessions that need you, recent ones to
  resume and a few actions. Open a session there to read its last reply, allow
  or deny a tool, reply or stop it, without switching windows.
- **The sidebar is arranged by where work lives:** each machine is a section,
  sessions sit under their project, and a folder's `+` starts a session in it.
- **Add a machine** installs kunai on another computer over SSH, with a key or a
  password. The installer travels inside the app; the credentials are used for
  that install only.

**kunai.app carries the server on macOS.** The app bundle includes the kunai
server and registers it as the app's own background agent, so installing the app
is the whole install: with nothing installed it starts the server and only
speaks up if `claude` is missing. If you already run kunai from `install.sh` it
asks before taking that over, counts the sessions that are working, and offers
to wait until they finish; the move can be undone from Settings > App. A nightly
install is never touched.

**Desktop app on Windows and Linux.** Every change to the app on the `nightly`
branch builds it for both and attaches the builds to the
[nightly pre-release](https://github.com/HEGADE/kunai/releases/tag/nightly):
`kunai-desktop-windows-x64.zip` (one exe, nothing to install) and
`kunai-desktop-linux-x64.tar.gz` (one binary; X11 or Wayland, and a Vulkan
driver). They are nightly builds, unsigned. On Windows the app is a client
only: kunai's server does not run there, so the app connects to one running on
another machine, for example your Linux box over the tailnet. Type its address
in Settings > This app > Server (`https://<host>.<tailnet>.ts.net:8443`), or
start the app with `--server <url>`. Point at it works there too; the
microphone uses Windows' own, so allow desktop apps to use it in Privacy &
security.

**Building it yourself.** On a Mac (where the app carries the server), or for a
build of your own anywhere, build from a checkout:

```sh
# macOS, Apple silicon: builds kunai.app and a drag-to-Applications kunai.dmg in desktop/target/mac
cd desktop
KUNAI_SIGN_IDENTITY="Developer ID Application: <you>" KUNAI_NOTARY_PROFILE=<profile> scripts/mac-bundle.sh

# without a Developer ID, sign ad hoc for your own Mac (makes kunai-TEST-adhoc.dmg)
KUNAI_SIGN_IDENTITY=- scripts/mac-bundle.sh

# Linux, or a quick run anywhere: a client for the kunai on this machine
cargo run            # or: cargo run -- --server https://<host>.<tailnet>.ts.net:8443
```

Given a `notarytool` keychain profile the bundle script also notarizes and
staples. It needs Rust and Go (the Command Line Tools are enough, no Xcode). See
[desktop/README.md](desktop/README.md) for Linux build notes.

## Features

**Sessions that outlive the app.** Closing the app or losing signal drops the
connection, not the session; when you come back the client replays what it
missed. Past sessions reopen with their conversation and tool output.

**Readable replies.** Markdown as it streams, syntax highlighting, red and green
diffs for edits, and a changed-files card under every reply that touched files,
so you can review what one question did from a phone.

**A permission gate you can trust.** Anything that needs approval shows you the
actual command or diff first. Modes: Ask, Auto, Accept edits, Plan, and Yolo,
which never asks and is coloured so you cannot miss it.

**From the terminal to your phone.** Type `/kunai` in a terminal Claude Code
session and it becomes a kunai link; open it and the same conversation continues
in the app. kunai writes that slash command for you on every start.

**Several Claude accounts.** Add accounts from the app (you sign in to Claude in
your own browser; no terminal), pick one when you start a session, and move a
running session to another account when one hits its limit. The other account
continues with the whole conversation. With failover on (Settings), kunai makes
that move for you at a usage limit.

**Other models.** Run a session on a Codex or Grok subscription, or GLM with an
API key. kunai keeps driving the same `claude` CLI and only changes the endpoint
it calls, so every tool, edit and permission keeps working. The Codex and Grok
translation runs inside kunai. Codex is verified end to end; Grok runs on the
same code.

**Quotas and usage.** The home screen shows each account's 5-hour and 7-day
quota (and Codex's), read from the CLI itself. The Usage page works out what
your sessions would have cost at API prices, by model, day and machine, across
every machine at once, computed from the transcripts already on disk.

**Several agents, one repository.** Start a session in a git worktree and it
gets its own checkout and branch, so agents can work on the same codebase at
once without touching each other's files. A `kunai.json` at the repository root
names one setup command to run in each new worktree:

```json
{ "setup": "pnpm install --frozen-lockfile && ln -sf \"$KUNAI_PROJECT_ROOT/.env\" .env" }
```

When the work is done, merge it, open a pull request (through `gh`), or discard
it, from the app.

**Undo a turn.** Every turn in a git repository takes a snapshot first, kept on
a private ref that never touches your branch or index. Revert in the turn's
footer shows what it will change before it does it, and Undo revert puts things
back.

**Work that carries on without you.** A loop feeds one task back each time a
turn ends, until an iteration or spend limit, the task reporting itself done, or
Stop; it survives a restart. Schedules start a prompt at a time you pick, or the
moment a usage window resets. The thermal guard stops every session and lets a
laptop sleep when it runs too hot or has been held awake too long (off until you
turn it on in Settings).

**Pull request review.** Click Review on a pull request and an agent reads a
checkout of it in phases: survey, find, then an independent pass that tries to
refute each finding before you see it. You accept or dismiss findings and post
the review through your own GitHub App, so it appears as a bot rather than as
you.

**Previews.** When an agent starts a dev server, kunai notices the port and can
forward it to your tailnet, so you can open what it built on your phone.

**Share a session.** A share link shows one conversation and nothing else, with
an expiry and a tier: view, ask (read-only tools) or work (edits within the
session's folders). Sending anything needs a pairing step you approve. Links
work on your tailnet, or publicly through Tailscale Funnel.

**Telegram.** Drive sessions from a Telegram bot with no Tailscale on the phone:
the bot long-polls outbound, so nothing is exposed. Strangers are let in by a
pairing code you approve. By default tool inputs and outputs are not sent, but
the assistant's replies are, and a reply can quote a file or a command's output;
`/get <path>` sends a session's file on request. `/new <path>` starts a session; anything that is not a command is a
prompt.

**Reaching it.** Besides the tailnet, kunai can [join your tailnet as its own
device](#tailnet-device) and can serve devices on your wifi once you set a PIN
(Settings > Network access). LAN access is the web app only, over HTTPS with a
self-signed certificate: each device warns once and you accept it, and the
browser still withholds app install and push there.

## How it works

```
Phone, browser or desktop app
    |  REST + WebSocket, straight to each machine (tailnet or localhost)
    v
kunai (one Go binary per machine)
    web app        embedded with go:embed
    sessions       one claude process each, every event numbered and buffered for replay
    /api, /ws      sessions, history, machines, push, usage, reviews, shares
    |  stdin/stdout, stream-json, one process per session
    v
claude (Claude Code CLI)
```

kunai drives the CLI over its stream-json control protocol, the same one the
Claude Agent SDK speaks. A client that reconnects sends the last event number it
saw and gets the gap replayed, which is how a phone can sleep mid-turn and come
back to the full reply.

With several machines, the one that served you the app is the **hub**: it holds
the machine list, discovers peers on the tailnet and sends Web Push. Every other
machine is a **peer** running the same binary. The app reads the machine list
from the hub, then talks to each machine directly, so nothing is proxied.

<a id="tailnet-device"></a>
**kunai as its own tailnet device.** Turn it on in Settings > Network (or with
`-tsnet`) and kunai joins your tailnet as `kunai-<machine>`, with its own address
and certificate, served on port 443. The machine's own Tailscale app can then be
absent, off, or signed in to another tailnet. You still need your tailnet and the
Tailscale app on your phone.

The deep detail lives in [CLAUDE.md](CLAUDE.md).

## Configuration

Most settings live in the app. The server's flags each take an environment
variable too:

| Flag | Env | Default | What it does |
| --- | --- | --- | --- |
| `-addr` | `KUNAI_ADDR` | `127.0.0.1:8443` | Bind address: the tailnet IP, or loopback for a local install |
| `-tls-cert`, `-tls-key` | `KUNAI_TLS_CERT`, `KUNAI_TLS_KEY` | | TLS certificate and key; empty means plain HTTP, which loopback does not need |
| `-data` | `KUNAI_DATA` | `~/.kunai` | Data directory |
| `-public-url` | `KUNAI_PUBLIC_URL` | | This machine's own tailnet origin |
| `-hub-url` | `KUNAI_HUB_URL` | | On a peer, the hub to forward push wake-ups to |
| `-model`, `-effort` | `KUNAI_MODEL`, `KUNAI_EFFORT` | | Default model and reasoning effort for new sessions |
| `-tsnet` | `KUNAI_TSNET` | `false` | Join the tailnet as a device of its own (the switch in Settings is the usual way) |
| `-tsnet-hostname` | `KUNAI_TSNET_HOSTNAME` | `kunai-<machine>` | That device's name |
| `-no-self-update` | `KUNAI_NO_SELF_UPDATE` | `false` | Refuse the in-place self-update |

Run `kunai -h` for the rest (push contact, thermal guard, Telegram, provider proxies).
Accounts live in `~/.kunai/clis.json`, and `~/.kunai/pricing.json` can override
the Usage page's prices.

The installer reads `KUNAI_CHANNEL` (`stable` or `nightly`), `KUNAI_PORT`
(`8443` stable, `8444` nightly), `KUNAI_HUB_URL`, `KUNAI_PUSH_EMAIL`,
`KUNAI_TSNET=1` (answer yes to the device question without a terminal) and
`KUNAI_THERMAL_PRIVILEGED=1`. The last grants, once, the privileges the thermal
guard needs to hold a closed lid, read temperature on a Mac and power off as a
last resort (a sudoers line on macOS, a polkit rule on Linux). Put it on the
`bash` side of the pipe:

```sh
curl -fsSL https://raw.githubusercontent.com/HEGADE/kunai/main/install.sh | KUNAI_THERMAL_PRIVILEGED=1 bash
```

## Security

- **Reaching kunai is reaching the machine.** Anyone who can reach the port can
  run Claude Code in any directory your user can read. On a tailnet install the
  tailnet is the perimeter, so your Tailscale ACLs decide who that is; bind to
  the tailnet IP, never `0.0.0.0`.
- **A local install guards loopback:** it refuses any request whose `Host` is
  not a loopback name or that carries a cross-site `Origin`, so a web page in
  your browser cannot drive it.
- **LAN access is locked by a PIN** of 6 to 12 digits, stored as argon2id. Easy
  PINs are refused, guesses are throttled globally as well as per device and the
  throttle survives restarts, and traffic is encrypted with a self-signed
  certificate. Loopback never needs the PIN, so you can always get back in from
  the machine.
- **Share links and Telegram are narrow on purpose.** A share reaches one
  session, a guest who can send needs your approval, and Bash is withheld at
  every tier that can prompt. Telegram hides tool inputs and outputs unless you
  turn detail on, but it does carry the assistant's replies (which can quote
  files or command output) and any file you ask for with `/get`.
- **What leaves your machines:** your conversation goes to the model provider
  you chose (and to Telegram if you use it). Push goes through Apple's and
  Google's push services and carries a wake-up line plus kunai's own measurement
  of the event (the tool waiting for approval, a turn's duration and cost, a
  loop's limit, a thermal stop's reason), never session content and not even a
  session's title, since that is the prompt you typed.
- Certificates from `tailscale cert` last about 90 days; kunai renews them
  before they expire and reloads them without a restart.

## Install count

Released builds count installs, anonymously, so we know how many people use
kunai. The server and the desktop app each send one event to PostHog the first
time they start (`kunai_installed`) and one the first time they start on a new
version (`kunai_updated`), and nothing else, ever: no periodic pings, nothing
on an ordinary start. Each event carries exactly `install_id` (a random id made
on first start and kept in the data folder), `source` (`server` or `desktop`),
`version`, `channel`, `os`, `arch`, and on an update `from_version`; it is sent
with no person profile, no IP and no location lookup. No names, paths,
sessions, accounts or usage. Set `DO_NOT_TRACK=1` or `KUNAI_TELEMETRY=0` to
turn it off. A build from source sends nothing.

## Develop

```sh
make build                       # web app, then a local binary
make release                     # every platform into dist/
make deploy HOST=user@machine    # push a Linux build to a host and restart its service
go test ./...                    # Go tests
(cd web && npm run check)        # svelte-check and tsc
node web/tests/units.mjs         # client unit tests
```

The web app is committed to `internal/webui/dist` and embedded, so after a
frontend change rebuild it **before** the Go binary, or the binary serves the old
UI:

```sh
cd web && npm run build && cd ..
go build -o kunai ./cmd/kunai
```

Run one locally with `go run ./cmd/kunai -addr 127.0.0.1:8899 -data /tmp/kunai-data`
(needs `claude` on `PATH`). The installed service is ordinary:
`systemctl --user status kunai` and `journalctl --user -u kunai -f` on Linux,
`~/.kunai/kunai.log` on macOS.

**Releases.** Pushing a `v*` tag runs `.github/workflows/release.yml`, which
tests, cross-compiles Linux and macOS for amd64 and arm64, and publishes the
binaries with checksums and `install.sh`. Every push to `nightly` does the same
into the moving `nightly` pre-release. Both `main` and `nightly` take changes
through pull requests.

Issues and pull requests are welcome: run the three test commands above first,
and keep emojis and em dashes out of commit messages and docs.
[CLAUDE.md](CLAUDE.md) explains how each part works and why, and is where the
code layout is described.

## License

[MIT](LICENSE).
