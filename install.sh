#!/usr/bin/env bash
# Kunai installer. Run this on the machine that will host Claude Code:
#
#   ./install.sh
#
# It finds or builds the kunai binary, detects your Tailscale address, mints a
# TLS certificate, installs a service (systemd user unit on Linux, launchd
# LaunchAgent on macOS), starts it, and prints the URL to open on your devices.
#
# Optional environment:
#   KUNAI_CHANNEL     "stable" (default) or "nightly". The nightly channel
#                     installs a separate "kunai-nightly" service on its own port
#                     (8444) and data dir (~/.kunai-nightly), so it runs ALONGSIDE
#                     a stable install and self-updates from the nightly release.
#   KUNAI_PORT        listen port (default 8443 stable, 8444 nightly)
#   KUNAI_PUSH_EMAIL  contact email for Web Push (VAPID)
#   KUNAI_HUB_URL     on a peer machine, the hub origin to forward push wake-ups
#                     to (e.g. https://hub.tailnet.ts.net:8443)
set -euo pipefail

say()  { printf '%s\n' "$*"; }
fail() { printf '%serror:%s %s\n' "${C_R:-}${C_B:-}" "${C_RST:-}" "$*" >&2; exit 1; }

# Colors — only when writing to a terminal, and never if NO_COLOR is set.
if [ -t 1 ] && [ -z "${NO_COLOR:-}" ]; then
  C_G=$'\033[32m'; C_R=$'\033[31m'; C_Y=$'\033[33m'; C_DIM=$'\033[2m'; C_B=$'\033[1m'; C_RST=$'\033[0m'
else
  C_G=; C_R=; C_Y=; C_DIM=; C_B=; C_RST=
fi

# banner is the wordmark shown once at the top. A kunai is a thrown blade, so the
# rule under the name reads as one in flight — restrained, monochrome, no color
# but bold/dim, matching the app's own aesthetic (no gradients, no emoji).
banner() {
  printf '\n'
  printf '   %s█ ▄▀  █ █  █▀█  ▄▀▄  █%s\n' "$C_B" "$C_RST"
  printf '   %s█▀▄   █ █  █ █  █▀█  █%s\n' "$C_B" "$C_RST"
  printf '   %s█ ▀▄  ▀▀▀  █ █  █ █  █%s\n' "$C_B" "$C_RST"
  printf '\n'
  # The tagline names what THIS install will be. Promising a tailnet to somebody
  # who has none is the first line they read and the first thing that is wrong.
  printf '   %s╾━━━━━━━━━━━━━━━━━━━▸%s  %s%s%s\n' "$C_DIM" "$C_RST" "$C_DIM" "$1" "$C_RST"
  printf '\n'
}

# phase draws the forged-blade progress: one line per real install phase, the
# blade growing as each completes (honest, not a fake percent). PHASE_TOTAL is the
# count of phase() calls on the happy path.
PHASE=0; PHASE_TOTAL=5
phase() {
  local pct f i bar='' trk='' w=26
  PHASE=$((PHASE + 1))
  pct=$(( PHASE * 100 / PHASE_TOTAL ))
  if [ "$pct" -gt 100 ]; then pct=100; fi
  f=$(( pct * w / 100 ))
  # Brace the expansions: macOS's bash 3.2 otherwise reads the name as bar/trk PLUS
  # the following multibyte glyph's bytes -> an unbound var under `set -u`.
  i=0; while [ "$i" -lt "$f" ]; do bar="${bar}━"; i=$((i + 1)); done
  i="$f"; while [ "$i" -lt "$w" ]; do trk="${trk}·"; i=$((i + 1)); done
  printf '  %s▸ %s%s%-13s%s %s%s%s%s%s%s %s%3d%%%s\n' \
    "$C_B" "$C_RST" "$C_B" "$1" "$C_RST" \
    "$C_B" "$bar" "$C_RST" "$C_DIM" "$trk" "$C_RST" "$C_DIM" "$pct" "$C_RST"
}

# Preflight report rows. chk_bad records a hint and flags MISSING so we can show
# the whole picture at once, then fail with everything the user needs to fix.
MISSING=0; HINTS=""; NEED_CLAUDE=0
chk_ok()  { printf '  %s✓%s %s%-12s%s %s%s%s\n' "$C_G" "$C_RST" "$C_B" "$1" "$C_RST" "$C_DIM" "$2" "$C_RST"; }
chk_opt() { printf '  %s•%s %s%-12s%s %s%s%s\n' "$C_Y" "$C_RST" "$C_B" "$1" "$C_RST" "$C_DIM" "$2" "$C_RST"; }
chk_bad() {
  printf '  %s✗%s %s%-12s%s %s%s%s\n' "$C_R" "$C_RST" "$C_B" "$1" "$C_RST" "$C_R" "$2" "$C_RST"
  MISSING=1
  HINTS="${HINTS}
    ${C_B}${1}${C_RST} — ${3}"
}

# find_bin locates a CLI on PATH, else at known fallback locations (e.g. the
# Tailscale CLI lives inside the macOS app bundle and isn't on PATH by default).
find_bin() {
  local n="$1"; shift
  local p; p="$(command -v "$n" 2>/dev/null || true)"
  if [ -n "$p" ]; then printf '%s' "$p"; return 0; fi
  local c; for c in "$@"; do [ -x "$c" ] && { printf '%s' "$c"; return 0; }; done
  return 1
}

# ask prompts on the controlling terminal (works even under `curl | bash`, where
# stdin is the piped script). Returns 0 only on an explicit yes; if there's no
# terminal it declines, so non-interactive runs never auto-install.
ask() {
  # Open the controlling terminal on fd 3; if there isn't one, decline silently.
  { exec 3<>/dev/tty; } 2>/dev/null || return 1
  printf '%s%s%s [y/N] ' "$C_B" "$1" "$C_RST" >&3
  local a; IFS= read -r a <&3 || { exec 3<&- 3>&-; return 1; }
  exec 3<&- 3>&-
  case "$a" in y | Y | yes | YES | Yes) return 0 ;; *) return 1 ;; esac
}

# ask_yes is ask for a question whose answer is usually yes: Enter accepts.
# With no terminal to ask on it still declines, because nobody is there to do
# what a yes leads to.
ask_yes() {
  { exec 3<>/dev/tty; } 2>/dev/null || return 1
  printf '%s%s%s [Y/n] ' "$C_B" "$1" "$C_RST" >&3
  local a; IFS= read -r a <&3 || { exec 3<&- 3>&-; return 1; }
  exec 3<&- 3>&-
  case "$a" in n | N | no | NO | No) return 1 ;; *) return 0 ;; esac
}

# Channel: stable is the normal install; nightly is a parallel install with its
# own name, port, and data dir so both run at once and never share state.
CHANNEL="${KUNAI_CHANNEL:-stable}"
NAME="kunai"
LABEL="com.kunai.agent"
DEF_PORT=8443
DATA_DIR="$HOME/.kunai"
if [ "$CHANNEL" = "nightly" ]; then
  NAME="kunai-nightly"
  LABEL="com.kunai.nightly"
  DEF_PORT=8444
  DATA_DIR="$HOME/.kunai-nightly"
fi
PORT="${KUNAI_PORT:-$DEF_PORT}"
BIN_DIR="$HOME/.local/bin"
HERE="$(cd "$(dirname "$0")" && pwd)"

OS="$(uname -s | tr '[:upper:]' '[:lower:]')"
ARCH="$(uname -m)"
case "$ARCH" in
  x86_64)  ARCH=amd64 ;;
  aarch64) ARCH=arm64 ;;
  arm64)   ARCH=arm64 ;;
esac
PLAT="$OS-$ARCH"

# dl_stdout/dl_file fetch a URL (via curl or wget) to stdout / to a file.
dl_stdout() {
  if command -v curl >/dev/null 2>&1; then curl -fsSL -m 15 "$1"
  elif command -v wget >/dev/null 2>&1; then wget -qO- --timeout=15 "$1"
  else return 1; fi
}
dl_file() {
  if command -v curl >/dev/null 2>&1; then curl -fsSL -m 600 -o "$2" "$1"
  elif command -v wget >/dev/null 2>&1; then wget -q --timeout=600 -O "$2" "$1"
  else return 1; fi
}
# dl_asset/dl_asset_stdout fetch a release asset BY ITS API URL. The octet-stream
# Accept header is what makes the API return the bytes rather than the JSON that
# describes them.
dl_asset() {
  if command -v curl >/dev/null 2>&1; then curl -fsSL -m 600 -H 'Accept: application/octet-stream' -o "$2" "$1"
  elif command -v wget >/dev/null 2>&1; then wget -q --timeout=600 --header='Accept: application/octet-stream' -O "$2" "$1"
  else return 1; fi
}
dl_asset_stdout() {
  [ -n "$1" ] || return 1
  if command -v curl >/dev/null 2>&1; then curl -fsSL -m 30 -H 'Accept: application/octet-stream' "$1"
  elif command -v wget >/dev/null 2>&1; then wget -qO- --timeout=30 --header='Accept: application/octet-stream' "$1"
  else return 1; fi
}
# asset_url picks one asset's API URL out of a release payload, by name.
#
# Parsed with awk rather than jq, which this script cannot assume. Within an
# asset GitHub emits "url" before "name", so the last url seen when a matching
# name appears is that asset's own. The uploader object nested inside carries a
# "url" too, but it comes after the name and is overwritten by the next asset's
# url before that asset's name is reached. "browser_download_url" and "html_url"
# do not match, because the character before `url` there is an underscore rather
# than a quote.
asset_url() {
  printf '%s\n' "$1" | awk -v want="$2" '
    /"url":/ { u=$0; sub(/.*"url": *"/,"",u); sub(/".*/,"",u) }
    /"name":/ { n=$0; sub(/.*"name": *"/,"",n); sub(/".*/,"",n); if (n==want) { print u; exit } }
  '
}
# sha256_of prints the hex sha256 of a file (empty if no hasher is available).
sha256_of() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | awk '{print $1}'
  elif command -v shasum >/dev/null 2>&1; then shasum -a 256 "$1" | awk '{print $1}'
  else printf ''; fi
}

# ensure_go sets GO to a usable `go`. If none is on PATH it bootstraps the
# official Go toolchain into $DATA_DIR/toolchain/go — a self-contained tarball,
# so no package manager, no root, and no PATH pollution (used only to build).
GO=""
GO_FALLBACK_VERSION="go1.23.5"
ensure_go() {
  if command -v go >/dev/null 2>&1; then GO="$(command -v go)"; return; fi
  local root="$DATA_DIR/toolchain/go" ver url tmp
  if [ -x "$root/bin/go" ]; then GO="$root/bin/go"; return; fi
  ver="$(dl_stdout 'https://go.dev/VERSION?m=text' 2>/dev/null | head -1 | tr -d '[:space:]')"
  [ -n "$ver" ] || ver="$GO_FALLBACK_VERSION"
  url="https://go.dev/dl/${ver}.${OS}-${ARCH}.tar.gz"
  say "go not found — fetching ${ver} (${OS}-${ARCH}) into $root ..."
  mkdir -p "$DATA_DIR/toolchain"
  tmp="$(mktemp)"
  if dl_file "$url" "$tmp" && tar -C "$DATA_DIR/toolchain" -xzf "$tmp" 2>/dev/null && [ -x "$root/bin/go" ]; then
    GO="$root/bin/go"
    say "installed Go toolchain ($ver)"
  else
    say "note: could not bootstrap Go (will look for a prebuilt binary instead)"
  fi
  rm -f "$tmp"
}

# --- prerequisites (preflight report) ---------------------------------------

# Locate the CLIs even when PATH is minimal (ssh) or the CLI lives off PATH
# (Tailscale on macOS ships its CLI inside the app bundle).
CLAUDE_BIN="$(find_bin claude "$HOME/.local/bin/claude" /usr/local/bin/claude /opt/homebrew/bin/claude || true)"
TS_BIN="$(find_bin tailscale /Applications/Tailscale.app/Contents/MacOS/Tailscale /usr/local/bin/tailscale /opt/homebrew/bin/tailscale /usr/bin/tailscale || true)"

if [ -n "$TS_BIN" ]; then banner "Claude Code, over your tailnet"
else banner "Claude Code, on this machine"; fi
say "${C_DIM}installing · $CHANNEL · $PLAT${C_RST}"
say ""

if [ -n "$CLAUDE_BIN" ]; then chk_ok "Claude Code" "$CLAUDE_BIN"
else chk_bad "Claude Code" "not found" "install Claude Code and sign in: https://claude.com/claude-code"; NEED_CLAUDE=1; fi

# Tailscale is OPTIONAL, and every check below it is too.
#
# It buys exactly one thing: reaching this machine from your phone. That is the
# headline feature, so it was once treated as a prerequisite and a missing
# Tailscale ended the install -- which left the people it was least useful to,
# the ones who only wanted to use kunai on the machine they were sitting at,
# with no way in at all. Loopback has always worked (a localhost origin is a
# secure context, so the app installs without a certificate); nothing let you
# choose it.
#
# So anything missing here degrades to local mode and says what that costs,
# rather than stopping. MODE is what the rest of the script reads.
MODE="local"
TS_IP=""; FQDN=""
if [ -n "$TS_BIN" ]; then
  chk_ok "Tailscale" "$TS_BIN"
  TS_IP="$("$TS_BIN" ip -4 2>/dev/null | head -1 || true)"
  if [ -n "$TS_IP" ]; then chk_ok "Tailnet" "$TS_IP"
  else chk_opt "Tailnet" "not connected — run: tailscale up"; fi

  FQDN="$("$TS_BIN" status --json 2>/dev/null \
    | /usr/bin/env sed -n 's/.*"DNSName": *"\([^"]*\)".*/\1/p' | head -1 | sed 's/\.$//')"
  if [ -n "$FQDN" ]; then chk_ok "MagicDNS" "$FQDN"
  else chk_opt "MagicDNS" "no name — enable MagicDNS in the Tailscale admin console (DNS tab)"; fi

  [ -n "$TS_IP" ] && [ -n "$FQDN" ] && MODE="tailnet"
else
  chk_opt "Tailscale" "not found — not needed on this machine"
fi

# Build toolchain is informational — the installer handles it automatically.
if command -v go >/dev/null 2>&1; then chk_ok "Go" "$(command -v go)"
elif [ -f "$HERE/go.mod" ]; then chk_opt "Go" "not installed — will fetch a local toolchain"
else chk_opt "Go" "not needed — using a prebuilt binary"; fi

# A downloader is required only when we'll need to fetch something.
if ! command -v curl >/dev/null 2>&1 && ! command -v wget >/dev/null 2>&1 \
   && { [ ! -f "$HERE/go.mod" ] || ! command -v go >/dev/null 2>&1; }; then
  chk_bad "curl / wget" "not found" "install curl or wget (needed to download Go or a binary)"
fi

say ""
if [ "$MISSING" -ne 0 ]; then
  printf '%s✗ some prerequisites are missing:%s\n' "$C_R$C_B" "$C_RST"
  printf '%s\n\n' "$HINTS"

  # Only Claude Code can land here now, and only on Linux can we offer to fetch
  # it: on macOS it is a browser sign-in flow, and in a non-interactive run there
  # is nobody to answer.
  if [ "$OS" = "linux" ] && [ "$NEED_CLAUDE" = 1 ] \
     && ask "Install Claude Code now?  (curl -fsSL https://claude.ai/install.sh | bash)"; then
    say "${C_DIM}installing Claude Code...${C_RST}"
    if dl_stdout https://claude.ai/install.sh | bash; then
      say ""
      say "${C_G}Installed.${C_RST} Now run ${C_B}claude${C_RST} once to sign in, then re-run ${C_B}./install.sh${C_RST}"
      exit 0
    fi
    say "${C_Y}Claude Code install did not complete${C_RST}"
  fi

  fail "install the above, then re-run ./install.sh"
fi

# With no usable Tailscale here, the phone is still one question away: kunai can
# join the tailnet as a device of its own, and then this machine needs no
# Tailscale at all. Asked, not hidden behind an environment variable nobody would
# know to set -- a person installing this wants their phone, and the honest
# moment to offer it is the moment we found out the usual way is not available.
# Enter means yes. KUNAI_TSNET=1 answers yes for an unattended install.
if [ "$MODE" = "local" ]; then
  if [ "${KUNAI_TSNET:-}" = "1" ] \
     || ask_yes "Reach kunai from your phone too? It can join your tailnet by itself; this machine needs no Tailscale."; then
    MODE="device"
  fi
  say ""
fi

# Say which of the installs this is BEFORE doing it, so nothing about the
# outcome is a surprise. Local mode is a real choice, not a failure to configure
# something, and the wording has to carry that or it reads as a warning.
if [ "$MODE" = "local" ]; then
  # One fewer phase to run: there is no certificate to mint. Left at 5 the blade
  # would stop at 80% on a finished install, which reads as "something did not
  # happen" on the one path where nothing went wrong.
  PHASE_TOTAL=4
  say "  ${C_B}Installing for this machine only.${C_RST}"
  say "  ${C_DIM}kunai will run at localhost. To reach it from your phone later, open${C_RST}"
  say "  ${C_DIM}Settings > Network and press Turn on. Nothing needs reinstalling.${C_RST}"
  say ""
elif [ "$MODE" = "device" ]; then
  # No certificate to mint here either: the device gets its own.
  PHASE_TOTAL=4
  say "  ${C_B}Installing as its own device on your tailnet.${C_RST}"
  say "  ${C_DIM}kunai runs at localhost on this machine and joins your tailnet by itself.${C_RST}"
  say "  ${C_DIM}You will get a link to sign it in at the end.${C_RST}"
  say ""
fi
phase "prerequisites"

# --- find or build the binary -----------------------------------------------

BIN=""
# In a source checkout, always build fresh — prebuilt dirs (dist/, ./kunai) may
# be stale artifacts from an earlier `make release`, so they must NOT win here.
# Go is bootstrapped automatically if it's not already installed.
if [ -f "$HERE/go.mod" ]; then
  ensure_go
fi
if [ -n "$GO" ]; then
  # The web app (internal/webui/dist) is committed and embedded, so npm is only
  # needed in the rare case that dist is missing.
  if [ ! -f "$HERE/internal/webui/dist/index.html" ]; then
    command -v npm >/dev/null 2>&1 || fail "building from source needs npm for the web app (or use a prebuilt binary)"
    say "building web app..."
    (cd "$HERE/web" && npm install --no-fund --no-audit >/dev/null && npm run build >/dev/null)
  fi
  say "building kunai..."
  VERSION="$(cd "$HERE" && git describe --tags --always 2>/dev/null || echo dev)"
  # The same slimmed Tailscale the release binaries get (see tailscale.tags).
  TAGS=""
  if [ -f "$HERE/tailscale.tags" ]; then
    TAGS="$(grep -v '^#' "$HERE/tailscale.tags" | grep -v '^$' | tr '\n' ',' | sed 's/,$//')"
  fi
  (cd "$HERE" && CGO_ENABLED=0 "$GO" build -tags "$TAGS" \
    -ldflags="-s -w -X 'github.com/hegade/kunai/internal/server.buildVersion=$VERSION' -X 'github.com/hegade/kunai/internal/server.buildChannel=$CHANNEL'" \
    -o "$HERE/kunai" ./cmd/kunai)
  BIN="$HERE/kunai"
fi

# Release tarball (no toolchain): use a bundled prebuilt binary if one is here.
if [ -z "$BIN" ]; then
  for c in "$HERE/dist/kunai-$PLAT" "$HERE/kunai-$PLAT" "$HERE/kunai"; do
    if [ -f "$c" ]; then BIN="$c"; break; fi
  done
fi

# Otherwise fetch the matching prebuilt from the latest GitHub release (curl or
# wget only — no gh, git, or Go) and verify its sha256. This is what makes
# `curl -fsSL .../install.sh | bash` work; re-running it later updates in place.
if [ -z "$BIN" ]; then
  # Resolved through the release API, not through /releases/download/<tag>/<name>.
  # Those name-based URLs are served by a CDN that caches BY URL, so for a window
  # after CI replaces an asset the PREVIOUS build is still handed out. That is not
  # theoretical: a nightly published at 23:36 was still installing the build
  # before it at 23:37, twice in a row. Every re-upload gets a new asset id, so
  # addressing assets by id leaves no shared URL to cache, and reading the release
  # once means the binary and its checksum cannot come from different generations
  # (which is why the checksum did not catch it: both halves were equally stale).
  if [ "$CHANNEL" = "nightly" ]; then
    REL_API="https://api.github.com/repos/HEGADE/kunai/releases/tags/nightly"
  else
    REL_API="https://api.github.com/repos/HEGADE/kunai/releases/latest"
  fi
  out="$DATA_DIR/kunai-$PLAT"
  mkdir -p "$DATA_DIR"
  say "${C_DIM}downloading prebuilt kunai ($PLAT, $CHANNEL) ...${C_RST}"

  # One read of the release, then each asset by its own id.
  REL_JSON="$(dl_stdout "$REL_API" 2>/dev/null || true)"
  BIN_URL="$(asset_url "$REL_JSON" "kunai-$PLAT")"
  SUM_URL="$(asset_url "$REL_JSON" "checksums.txt")"

  if [ -n "$BIN_URL" ] && dl_asset "$BIN_URL" "$out"; then
    want="$(dl_asset_stdout "$SUM_URL" 2>/dev/null | awk -v f="kunai-$PLAT" '{n=$2; sub(/^\*/,"",n); if (n==f) print $1}' | head -1)"
    got="$(sha256_of "$out")"
    if [ -n "$want" ] && [ -n "$got" ] && [ "$want" != "$got" ]; then
      rm -f "$out"; fail "checksum mismatch for kunai-$PLAT (expected $want, got $got)"
    fi
    chmod +x "$out"; BIN="$out"
  elif command -v gh >/dev/null 2>&1; then
    say "${C_DIM}trying gh...${C_RST}"
    GH_REL=""; [ "$CHANNEL" = "nightly" ] && GH_REL="nightly"
    gh release download $GH_REL -R HEGADE/kunai --pattern "kunai-$PLAT" -O "$out" --clobber \
      && chmod +x "$out" && BIN="$out"
  fi
fi

[ -n "$BIN" ] || fail "no kunai binary and could not build one (Go bootstrap needs curl or wget and network access). Put a kunai-$PLAT binary next to this script, or install Go, or install gh."
phase "binary"

# --- TLS certificate over Tailscale -----------------------------------------

# Only a tailnet install needs one. A loopback origin is trusted by the browser
# without a certificate, which is what makes local mode possible at all.
#
# A cert that cannot be minted drops to local mode rather than ending the
# install, because the machine is perfectly usable without one and the person
# running this has already waited through a build to find out.
CRT=""; KEY=""
if [ "$MODE" = "tailnet" ]; then
  TLS_DIR="$DATA_DIR/tls"
  mkdir -p "$TLS_DIR"
  CRT="$TLS_DIR/$FQDN.crt"
  KEY="$TLS_DIR/$FQDN.key"
  if [ ! -s "$CRT" ] || [ ! -s "$KEY" ]; then
    say "${C_DIM}minting TLS certificate for ${FQDN}...${C_RST}"
    if ! "$TS_BIN" cert --cert-file "$CRT" --key-file "$KEY" "$FQDN" 2>/dev/null; then
      sudo "$TS_BIN" cert --cert-file "$CRT" --key-file "$KEY" "$FQDN" 2>/dev/null \
        && sudo chown "$USER" "$CRT" "$KEY" || {
        say "  ${C_Y}could not mint a TLS certificate${C_RST}"
        say "  ${C_DIM}enable HTTPS Certificates in the Tailscale admin console (DNS tab),${C_RST}"
        say "  ${C_DIM}then re-run this installer to add phone access.${C_RST}"
        say "  ${C_DIM}continuing for this machine only.${C_RST}"
        MODE="local"; CRT=""; KEY=""
        # Two phases are already spent, so drop the one now being skipped.
        PHASE_TOTAL=4
      }
    fi
  fi
  [ "$MODE" = "tailnet" ] && phase "certificate"
fi

# --- install binary ----------------------------------------------------------

mkdir -p "$BIN_DIR" "$DATA_DIR"
install -m 0755 "$BIN" "$BIN_DIR/$NAME.new"
mv "$BIN_DIR/$NAME.new" "$BIN_DIR/$NAME"
# A prebuilt binary is cross-compiled on Linux and unsigned; macOS (Apple
# Silicon) kills an unsigned binary on exec. Ad-hoc sign it so the service can
# run it. A locally built binary is already signed by the Go toolchain, so this
# is a harmless no-op there.
if [ "$OS" = "darwin" ] && command -v codesign >/dev/null 2>&1; then
  codesign --force --sign - "$BIN_DIR/$NAME" 2>/dev/null || true
fi

PUSH_ARG=""
[ -n "${KUNAI_PUSH_EMAIL:-}" ] && PUSH_ARG="-push-email ${KUNAI_PUSH_EMAIL}"

# The two modes differ in exactly three things: what the server binds, whether it
# terminates TLS, and the origin it calls itself. Everything downstream reads
# these, so the difference lives here and nowhere else.
#
# Local mode binds LOOPBACK rather than every interface, and that is the whole
# security model: the server refuses anything whose Host is not loopback, so
# nothing on the network can reach it and no page in the browser can drive it by
# resolving its own name here. See internal/server/localmode.go.
if [ "$MODE" = "tailnet" ]; then
  BIND="$TS_IP:$PORT"
  URL="https://$FQDN:$PORT"
  TLS_ARGS="-tls-cert $CRT -tls-key $KEY"
else
  # Local and device modes both bind loopback only. The device's own address
  # lives inside kunai, not on any interface of this machine.
  BIND="127.0.0.1:$PORT"
  URL="http://localhost:$PORT"
  TLS_ARGS=""
fi

# This machine's own origin, so it can identify itself in the machine registry
# the multi-machine client reads.
IDENT_ARGS="-public-url $URL"
PUBLIC_ARGS=(-public-url "$URL")
if [ "$MODE" = "device" ]; then
  # No -public-url: the device supplies this machine's address once it is
  # signed in, and a flag here would only be one more thing to disagree with it.
  IDENT_ARGS=""
  PUBLIC_ARGS=()
  if [ -n "${KUNAI_TSNET_HOSTNAME:-}" ]; then
    IDENT_ARGS="-tsnet-hostname ${KUNAI_TSNET_HOSTNAME}"
    PUBLIC_ARGS=(-tsnet-hostname "$KUNAI_TSNET_HOSTNAME")
  fi
  # Turned on through the same saved switch Settings > Network uses, NOT the
  # -tsnet flag: the flag would override the card, so "Turn off" there would
  # quietly undo itself at the next restart.
  printf '{"enabled":true}' > "$DATA_DIR/tsnet.json"
fi
# On a peer machine, point -hub-url at the machine you installed the PWA from so
# its Web Push wake-ups reach your phone via that hub.
[ -n "${KUNAI_HUB_URL:-}" ] && IDENT_ARGS="$IDENT_ARGS -hub-url ${KUNAI_HUB_URL}"

# --- service ------------------------------------------------------------------

if [ "$OS" = "linux" ] && command -v systemctl >/dev/null 2>&1; then
  UNIT_DIR="$HOME/.config/systemd/user"
  mkdir -p "$UNIT_DIR"
  CLAUDE_DIR="$(dirname "$CLAUDE_BIN")"
  # Only wait for tailscaled when we bind its address; a local install has no
  # such unit and should not name one in its ordering.
  AFTER="network-online.target"
  [ "$MODE" = "tailnet" ] && AFTER="$AFTER tailscaled.service"
  cat > "$UNIT_DIR/$NAME.service" <<EOF
[Unit]
Description=Kunai ($CHANNEL) - self-hosted client for Claude Code
After=$AFTER

[Service]
Environment=PATH=$CLAUDE_DIR:/usr/local/bin:/usr/bin:/bin
ExecStart=$BIN_DIR/$NAME -addr $BIND $TLS_ARGS -data $DATA_DIR $IDENT_ARGS $PUSH_ARG
Restart=always
RestartSec=2
# Every session's CLI, and every build or test it runs, lives in this unit.
# The default (stop) answers one of them being OOM-killed by stopping kunai
# and every other session with it.
OOMPolicy=continue

[Install]
WantedBy=default.target
EOF
  export XDG_RUNTIME_DIR="${XDG_RUNTIME_DIR:-/run/user/$(id -u)}"
  loginctl enable-linger "$USER" 2>/dev/null || sudo loginctl enable-linger "$USER" 2>/dev/null \
    || say "note: could not enable lingering; the service stops when you log out (sudo loginctl enable-linger $USER)"
  systemctl --user daemon-reload
  systemctl --user enable --now "$NAME" >/dev/null 2>&1 || systemctl --user restart "$NAME"
  sleep 2
  systemctl --user is-active --quiet "$NAME" || {
    journalctl --user -u "$NAME" -n 10 --no-pager >&2 || true
    fail "service failed to start (see log above)"
  }
elif [ "$OS" = "darwin" ]; then
  # macOS: a launchd LaunchAgent is the systemd-user equivalent (auto-start,
  # keep-alive, survives reboot).
  PLIST="$HOME/Library/LaunchAgents/$LABEL.plist"
  mkdir -p "$HOME/Library/LaunchAgents"
  CLAUDE_DIR="$(dirname "$CLAUDE_BIN")"
  # ${a[@]+"${a[@]}"}, not "${a[@]}": macOS ships bash 3.2, where expanding an
  # EMPTY array under set -u is an unbound-variable error, and device mode is
  # exactly the case that leaves it empty.
  ARGS=(-addr "$BIND" -data "$DATA_DIR" ${PUBLIC_ARGS[@]+"${PUBLIC_ARGS[@]}"})
  [ -n "$CRT" ] && ARGS+=(-tls-cert "$CRT" -tls-key "$KEY")
  [ -n "${KUNAI_HUB_URL:-}" ]    && ARGS+=(-hub-url "$KUNAI_HUB_URL")
  [ -n "${KUNAI_PUSH_EMAIL:-}" ] && ARGS+=(-push-email "$KUNAI_PUSH_EMAIL")
  {
    printf '<?xml version="1.0" encoding="UTF-8"?>\n'
    printf '<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">\n'
    printf '<plist version="1.0"><dict>\n'
    printf '  <key>Label</key><string>%s</string>\n' "$LABEL"
    printf '  <key>ProgramArguments</key><array>\n'
    printf '    <string>%s</string>\n' "$BIN_DIR/$NAME"
    for a in "${ARGS[@]}"; do printf '    <string>%s</string>\n' "$a"; done
    printf '  </array>\n'
    printf '  <key>EnvironmentVariables</key><dict><key>PATH</key><string>%s</string></dict>\n' "$CLAUDE_DIR:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin"
    printf '  <key>RunAtLoad</key><true/>\n'
    printf '  <key>KeepAlive</key><true/>\n'
    printf '  <key>StandardOutPath</key><string>%s</string>\n' "$DATA_DIR/kunai.log"
    printf '  <key>StandardErrorPath</key><string>%s</string>\n' "$DATA_DIR/kunai.log"
    printf '</dict></plist>\n'
  } > "$PLIST"
  launchctl unload "$PLIST" 2>/dev/null || true
  sleep 1 # let any previous instance release the port before rebinding
  launchctl load "$PLIST" || fail "launchctl load failed (see $DATA_DIR/kunai.log)"
  # Readiness is confirmed by the shared health check below.
else
  say "no service manager for this platform. Run manually:"
  say "  $BIN_DIR/$NAME -addr $BIND $TLS_ARGS -data $DATA_DIR $IDENT_ARGS $PUSH_ARG"
fi
phase "service"

# --- thermal safety privileges (opt-in) ---------------------------------------
#
# The thermal guard's default action (stop everything, let the machine sleep to
# cool) needs no privileges. Its Phase 2 escalations do: reading Mac temperature
# (powermetrics), holding a Mac lid shut (pmset disablesleep), and powering the
# machine off. Those are granted ONLY when the installer is run with
# KUNAI_THERMAL_PRIVILEGED=1, and this prints exactly what it granted. Best-effort:
# a failure here never fails the install, it just leaves those features off.
if [ "${KUNAI_THERMAL_PRIVILEGED:-}" = "1" ]; then
  say ""
  say "${C_B}Granting thermal-safety privileges (you asked with KUNAI_THERMAL_PRIVILEGED=1):${C_RST}"
  if [ "$OS" = "darwin" ]; then
    # One sudoers file, validated before install so a bad line can never lock you
    # out of sudo. NOPASSWD for exactly three commands, nothing broader.
    SUDO_TMP="$(mktemp)"
    cat > "$SUDO_TMP" <<EOF
# kunai thermal safety — added by install.sh (KUNAI_THERMAL_PRIVILEGED=1)
$USER ALL=(root) NOPASSWD: /usr/bin/pmset -a disablesleep *, /usr/bin/powermetrics *, /sbin/shutdown -h now
EOF
    if sudo visudo -cf "$SUDO_TMP" >/dev/null 2>&1; then
      sudo install -m 0440 "$SUDO_TMP" /etc/sudoers.d/kunai-thermal \
        && say "  ${C_G}granted${C_RST} sudo (no password) for: pmset disablesleep, powermetrics, shutdown -h now" \
        || say "  ${C_DIM}could not install sudoers file; thermal escalations stay off${C_RST}"
    else
      say "  ${C_DIM}sudoers validation failed; nothing granted${C_RST}"
    fi
    rm -f "$SUDO_TMP"
  elif [ "$OS" = "linux" ]; then
    # A polkit rule granting this user two actions: powering off (for the hard
    # trip), and holding a handle-lid-switch inhibitor (for lid-closed work).
    # Both are denied to an ordinary user by default, so both are needed.
    RULE=/etc/polkit-1/rules.d/49-kunai-thermal.rules
    if sudo tee "$RULE" >/dev/null 2>&1 <<EOF
// kunai thermal safety — added by install.sh (KUNAI_THERMAL_PRIVILEGED=1)
polkit.addRule(function(action, subject) {
  if (subject.user == "$USER" && (
      action.id == "org.freedesktop.login1.power-off" ||
      action.id == "org.freedesktop.login1.inhibit-handle-lid-switch")) {
    return polkit.Result.YES;
  }
});
EOF
    then
      say "  ${C_G}granted${C_RST} power-off and lid-switch inhibit (polkit) to $USER"
    else
      say "  ${C_DIM}could not write polkit rule; escalations stay off${C_RST}"
    fi
  fi
  say "  ${C_DIM}Enable the features in Settings on each machine; they stay off until you do.${C_RST}"
fi

# --- health check -------------------------------------------------------------

# URL and BIND were fixed with MODE, above.
#
# The health check asks the LOCAL address in both modes. In tailnet mode the FQDN
# resolves here through MagicDNS and works, but asking loopback proves the server
# is up without also depending on DNS, so a name that has not propagated yet
# reports as "the server did not start" when it plainly did.
HEALTH="$URL"
[ "$MODE" = "tailnet" ] && HEALTH="https://$FQDN:$PORT"

# The local link, preferring a name over a bare port.
#
# The whole .localhost TLD is reserved for loopback (RFC 6761) and browsers
# resolve it themselves, so "$NAME.localhost" needs no certificate, no resolver
# config and no entry in /etc/hosts. But the OS resolver is not required to know
# it -- systemd-resolved does, macOS does not always -- so the name is PROVED
# against the running server before it is printed, and we fall back to plain
# localhost rather than hand out a link that might not open.
LOCAL_URL="http://localhost:$PORT"

# --- device mode: sign it in, then hand over the phone link --------------------
#
# The device needs one sign-in from a person, and the link for it otherwise
# exists only in a log file, so the installer prints it and waits. Then it does
# the two things the Settings card would otherwise ask for: one restart, so
# kunai takes the device's address as this machine's, and a wait for the HTTPS
# certificate, so the first visit from the phone does not time out on a device
# that is up. A person who walks away is told where to finish rather than kept
# waiting for ever.
node_field() { # node_field <json> <field>: one value from /api/tailnet-node, without jq
  printf '%s' "$1" | sed -n "s/.*\"$2\":\"\{0,1\}\([^\",}]*\).*/\1/p" | head -1
}
restart_service() {
  if [ "$OS" = "darwin" ]; then
    launchctl unload "$PLIST" 2>/dev/null || true
    sleep 1
    launchctl load "$PLIST" 2>/dev/null || true
  else
    systemctl --user restart "$NAME" 2>/dev/null || true
  fi
}
device_finish() {
  local st state said="" restarted="" waited=0
  while [ "$waited" -lt 600 ]; do
    st="$(curl -s -m 3 "http://127.0.0.1:$PORT/api/tailnet-node" 2>/dev/null || true)"
    state="$(node_field "$st" state)"
    if [ "$state" = "needs_login" ]; then
      local auth; auth="$(node_field "$st" auth_url)"
      if [ -n "$auth" ] && [ "$auth" != "$said" ]; then
        say "  ${C_B}Sign it in${C_RST}        ${C_B}$auth${C_RST}"
        say "                    ${C_DIM}open it in any browser and sign in to your tailnet; this waits for you${C_RST}"
        said="$auth"
      fi
    elif [ "$state" = "running" ]; then
      if [ "$(node_field "$st" adopted)" != "true" ] && [ -z "$restarted" ]; then
        # Signed in after kunai started, so it is not yet this machine's address.
        restarted=1
        say "  ${C_DIM}signed in; restarting kunai once so it uses its new address...${C_RST}"
        restart_service
        sleep 3
      elif [ "$(node_field "$st" cert_ready)" = "true" ]; then
        say "  ${C_B}From your phone${C_RST}   ${C_B}$(node_field "$st" url)${C_RST}"
        say "                    ${C_DIM}any device signed into your tailnet; this machine needs no Tailscale app${C_RST}"
        say ""
        say "  iPhone: open the phone link in Safari, then Share > Add to Home Screen."
        return 0
      elif [ -z "$said" ] || [ "$said" != "cert" ]; then
        say "  ${C_DIM}getting its HTTPS certificate (first time only, up to a minute)...${C_RST}"
        said="cert"
      fi
    fi
    sleep 2
    waited=$((waited + 2))
  done
  say "  ${C_B}From your phone${C_RST}   ${C_DIM}not signed in yet. Finish it from Settings > Network at $LOCAL_URL${C_RST}"
}

pretty_local() {
  command -v curl >/dev/null 2>&1 || return 1
  curl -s -m 3 -o /dev/null "http://$NAME.localhost:$PORT/api/stats" || return 1
  LOCAL_URL="http://$NAME.localhost:$PORT"
}
if command -v curl >/dev/null 2>&1; then
  for i in 1 2 3 4 5 6 7 8 9 10 11 12; do
    if curl -s -m 4 -o /dev/null "$HEALTH/api/stats"; then
      phase "live"
      say ""
      say "  ${C_B}kunai is live.${C_RST}  ${C_DIM}forged and thrown.${C_RST}"
      say ""
      # Both ways in, always, in the order you will want them: the machine you
      # are sitting at first, then the phone. The second line is the one that
      # used to be missing entirely, and in local mode it is the one that says
      # what you do next rather than leaving you to work out why there is no
      # link for your phone.
      # The local link is a REAL second address, not the tailnet one relabelled.
      # kunai serves loopback alongside the tailnet listener, on the same port, so
      # using it on this machine never goes through Tailscale and keeps working
      # when tailscaled is down or you are signed out.
      pretty_local || true
      say "  ${C_B}On this machine${C_RST}   ${C_B}$LOCAL_URL${C_RST}"
      if [ "$MODE" = "device" ]; then
        device_finish
      elif [ "$MODE" = "tailnet" ]; then
        say "  ${C_B}From your phone${C_RST}   ${C_B}$URL${C_RST}"
        say "                    ${C_DIM}any device signed into your tailnet${C_RST}"
        say ""
        say "  iPhone: open the phone link in Safari, then Share > Add to Home Screen."
      else
        say "  ${C_B}From your phone${C_RST}   ${C_DIM}off for now${C_RST}"
        say ""
        say "  ${C_DIM}Turn it on any time: open the link above, Settings > Network > Turn on.${C_RST}"
        say "  ${C_DIM}This machine needs no Tailscale for it; your phone does.${C_RST}"
      fi
      say ""
      say "  ${C_DIM}Update later: re-run this installer (it swaps the binary and restarts the service).${C_RST}"
      if [ "$OS" = "darwin" ]; then
        say "  ${C_DIM}Manage: launchctl list | grep $NAME; logs: $DATA_DIR/kunai.log${C_RST}"
        say "  ${C_DIM}Stop:   launchctl unload ~/Library/LaunchAgents/$LABEL.plist${C_RST}"
      else
        say "  ${C_DIM}Manage: systemctl --user status|restart $NAME; logs: journalctl --user -u $NAME -f${C_RST}"
      fi
      exit 0
    fi
    sleep 1
  done
  if [ "$OS" = "darwin" ]; then
    fail "server did not answer at $HEALTH/api/stats. Check: tail $DATA_DIR/kunai.log"
  fi
  fail "server did not answer at $HEALTH/api/stats. Check: journalctl --user -u $NAME -n 20"
fi
say "installed. Open $URL"
