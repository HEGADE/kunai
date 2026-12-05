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
# Credentials are referred to by NAME only: the signing identity in the login
# keychain and a notarytool keychain profile. Nothing here reads a key,
# password or token, and nothing should be added that does.
#   KUNAI_SIGN_IDENTITY   the "Developer ID Application: …" identity name
#   KUNAI_NOTARY_PROFILE  the notarytool --keychain-profile name
# Output goes to target/mac/ (kunai.app, kunai.dmg).
set -euo pipefail

cd "$(dirname "$0")/.."
IDENTITY="${KUNAI_SIGN_IDENTITY:?set KUNAI_SIGN_IDENTITY to the Developer ID Application identity name}"
PROFILE="${KUNAI_NOTARY_PROFILE:-}"
TARGET_DIR="${CARGO_TARGET_DIR:-target}"
OUT=target/mac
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

echo "==> bundling $APP"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$TARGET_DIR/release/kunai-desktop" "$APP/Contents/MacOS/kunai"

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
</dict>
</plist>
PLIST

echo "==> signing"
# Hardened runtime and a secure timestamp are both required for notarization.
# There is no nested code (the fonts and icons are compiled into the binary),
# so the app is signed as one piece.
codesign --force --options runtime "$TIMESTAMP" --sign "$IDENTITY" "$APP"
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
xcrun notarytool submit "$DMG" --keychain-profile "$PROFILE" --wait

echo "==> stapling"
xcrun stapler staple "$APP"
xcrun stapler staple "$DMG"
xcrun stapler validate "$DMG"

echo "==> Gatekeeper"
spctl -a -t exec -vv "$APP"
spctl -a -t open --context context:primary-signature -vv "$DMG"
echo "done: $APP and $DMG"
