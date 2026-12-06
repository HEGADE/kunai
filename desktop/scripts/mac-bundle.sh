#!/usr/bin/env bash
# Builds kunai.app for macOS, signs it with a Developer ID, notarizes it and
# staples the ticket, so it opens without a Gatekeeper warning and macOS lets it
# post notifications.
#
# Run on a Mac, from desktop/:
#   scripts/mac-bundle.sh                 build, bundle, package, sign, notarize, staple
#   SKIP_NOTARIZE=1 scripts/mac-bundle.sh everything but notarizing
#
# The installer image is a drag-to-Applications window (scripts/mac-dmg.sh).
# For a local test without the keychain, KUNAI_SIGN_IDENTITY=- signs ad hoc;
# that image is named kunai-TEST-adhoc.dmg, volume "kunai TEST", so it can
# never be mistaken for a release.
#
# The app carries kunai's server (Contents/MacOS/kunai-server), so installing
# the app is the whole install: it registers the server as its own background
# agent (assets/mac/dev.kunai.server.plist). The server is built here with Go,
# the way the Makefile builds a release (version stamp, channel, the Tailscale
# build tags), for Apple silicon:
#   KUNAI_SERVER_BIN      use this already-built darwin-arm64 kunai instead
#                         (make mac-server OUT=... builds one, on Linux too)
#   KUNAI_MAC_OUT         where kunai.app and the image go (default target/mac)
#
# Credentials are referred to by NAME only: the signing identity in the login
# keychain and a notarytool keychain profile. Nothing here reads a key,
# password or token, and nothing should be added that does.
#   KUNAI_SIGN_IDENTITY   the "Developer ID Application: …" identity name
#   KUNAI_NOTARY_PROFILE  the notarytool --keychain-profile name
#   KUNAI_NOTARY_KEYCHAIN the keychain holding that profile, when it is not
#                         the login keychain (CI keeps it in a temporary one)
#   KUNAI_DESKTOP_VERSION, KUNAI_DESKTOP_CHANNEL  the stamp the self-updater
#                         compares (scripts/mac-publish.sh sets both)
# Output goes to target/mac/ (kunai.app, kunai.dmg).
set -euo pipefail

cd "$(dirname "$0")/.."
IDENTITY="${KUNAI_SIGN_IDENTITY:?set KUNAI_SIGN_IDENTITY to the Developer ID Application identity name}"
PROFILE="${KUNAI_NOTARY_PROFILE:-}"
TARGET_DIR="${CARGO_TARGET_DIR:-target}"
OUT="${KUNAI_MAC_OUT:-target/mac}"
APP="$OUT/kunai.app"
# Stable forever: macOS keys granted permissions (notifications, the global
# shortcut) to it, and a new one would forget them.
BUNDLE_ID=dev.kunai.desktop
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
BUILD=$(git rev-list --count HEAD 2>/dev/null || echo 1)
# An ad hoc signature cannot carry a secure timestamp.
TIMESTAMP=--timestamp
if [ "$IDENTITY" = "-" ]; then TIMESTAMP=--timestamp=none; fi

echo "==> building release ($VERSION, build $BUILD)"
cargo build --release --bin kunai-desktop

# The server. Always the stable channel: the app takes over the stable install
# (~/.kunai, port 8443, the tailnet device kunai-<machine>) and never the
# nightly one, and the app, not the server, keeps it current.
SERVER_BIN="${KUNAI_SERVER_BIN:-}"
if [ -z "$SERVER_BIN" ]; then
  GO="$(command -v go || true)"
  for g in /opt/homebrew/bin/go /usr/local/go/bin/go /usr/local/bin/go; do
    if [ -z "$GO" ] && [ -x "$g" ]; then GO="$g"; fi
  done
  if [ -z "$GO" ]; then
    echo "Go is needed to build the server the app carries." >&2
    echo "Install it, or build one elsewhere and pass it in:" >&2
    echo "  make mac-server OUT=/tmp/kunai-server        (from the repository root, any OS)" >&2
    echo "  KUNAI_SERVER_BIN=/tmp/kunai-server scripts/mac-bundle.sh" >&2
    exit 1
  fi
  SERVER_BIN="$TARGET_DIR/kunai-server"
  case "$SERVER_BIN" in /*) ;; *) SERVER_BIN="$PWD/$SERVER_BIN" ;; esac
  echo "==> building the server ($("$GO" version | cut -d' ' -f3))"
  make -C .. mac-server GO="$GO" CHANNEL=stable OUT="$SERVER_BIN"
fi
[ -f "$SERVER_BIN" ] || { echo "no server at $SERVER_BIN" >&2; exit 1; }

echo "==> bundling $APP"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$TARGET_DIR/release/kunai-desktop" "$APP/Contents/MacOS/kunai"
cp "$SERVER_BIN" "$APP/Contents/MacOS/kunai-server"
chmod 755 "$APP/Contents/MacOS/kunai-server"
# The server's background-agent definition, where the system looks for it
# when the app registers it.
mkdir -p "$APP/Contents/Library/LaunchAgents"
cp assets/mac/dev.kunai.server.plist "$APP/Contents/Library/LaunchAgents/"
plutil -lint "$APP/Contents/Library/LaunchAgents/dev.kunai.server.plist" >/dev/null

# The icon: assets/app-icon.svg rendered to an iconset, then to .icns. The PNG
# sizes are checked in under assets/AppIcon.iconset, so this needs only
# iconutil (part of macOS), not an SVG renderer.
iconutil -c icns assets/AppIcon.iconset -o "$APP/Contents/Resources/AppIcon.icns"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>kunai</string>
  <key>CFBundleDisplayName</key><string>kunai</string>
  <key>CFBundleIdentifier</key><string>${BUNDLE_ID}</string>
  <key>CFBundleExecutable</key><string>kunai</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${VERSION}</string>
  <key>CFBundleVersion</key><string>${BUILD}</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
  <key>NSMicrophoneUsageDescription</key><string>kunai listens only while you hold the mic, to type what you say.</string>
</dict>
</plist>
PLIST

echo "==> signing"
# Hardened runtime and a secure timestamp are both required for notarization,
# on every piece of code. Inside out: the server first, under its own
# identifier, then the app, whose signature seals the server's in. Never
# --deep, which would re-sign the server under the app's identifier.
codesign --force --options runtime "$TIMESTAMP" --identifier dev.kunai.server \
  --sign "$IDENTITY" "$APP/Contents/MacOS/kunai-server"
# The app's entitlements: under the hardened runtime the microphone is refused
# unless the signature asks for audio input (voice input, src/voice/).
codesign --force --options runtime "$TIMESTAMP" --entitlements assets/mac/kunai.entitlements \
  --sign "$IDENTITY" "$APP"
codesign --verify --strict --deep -vv "$APP"

echo "==> packaging"
DMG="$OUT/kunai.dmg"
if [ "$IDENTITY" = "-" ]; then
  DMG="$OUT/kunai-TEST-adhoc.dmg"
  export KUNAI_DMG_VOLNAME="kunai TEST"
fi
scripts/mac-dmg.sh "$APP" "$DMG"
codesign --force "$TIMESTAMP" --sign "$IDENTITY" "$DMG"

if [ -n "${SKIP_NOTARIZE:-}" ] || [ -z "$PROFILE" ]; then
  echo "==> signed, not notarized: $APP and $DMG"
  exit 0
fi

echo "==> notarizing (a few minutes)"
NOTARY_ARGS=(--keychain-profile "$PROFILE")
if [ -n "${KUNAI_NOTARY_KEYCHAIN:-}" ]; then NOTARY_ARGS+=(--keychain "$KUNAI_NOTARY_KEYCHAIN"); fi
xcrun notarytool submit "$DMG" "${NOTARY_ARGS[@]}" --wait

echo "==> stapling"
xcrun stapler staple "$APP"
xcrun stapler staple "$DMG"
xcrun stapler validate "$DMG"

echo "==> Gatekeeper"
spctl -a -t exec -vv "$APP"
spctl -a -t open --context context:primary-signature -vv "$DMG"
echo "done: $APP and $DMG"
