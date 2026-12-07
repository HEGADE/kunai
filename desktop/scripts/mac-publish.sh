#!/usr/bin/env bash
# Publishes the Mac app to its GitHub release, the way the running apps will
# find it and update themselves (src/update/). On a Mac, from desktop/:
#
#   KUNAI_SIGN_IDENTITY="Developer ID Application: ..." \
#   KUNAI_NOTARY_PROFILE=<notarytool profile> \
#   scripts/mac-publish.sh [nightly|vX.Y.Z]
#
# With no argument the release comes from the checkout: the nightly branch
# publishes to the moving nightly pre-release; anything else must be exactly
# at a v* tag, which is the release it goes to (scripts/desktop-version.sh).
#
# Steps, all of them shared with CI's mac job (.github/workflows/desktop.yml),
# which runs this script with --package-only and uploads every platform at
# once:
#   1. build, sign, notarize and staple kunai.app (scripts/mac-bundle.sh),
#      stamped with the release's version and channel
#   2. zip the stapled app with ditto, which keeps its signature
#   3. upload the zip and merge its line into kunai-desktop-checksums.txt on
#      the release, keeping the Windows and Linux lines
#      (scripts/release-upload.sh)
#
#   --package-only DIR   steps 1 and 2 only; the zip is left in DIR
#
# Credentials are referred to by NAME only, exactly as mac-bundle.sh does:
# nothing here reads, prints or exports a key, a password or a token. An ad
# hoc identity is refused: the running apps only accept an update signed by
# the team that signed them.
set -euo pipefail

cd "$(dirname "$0")/.."
package_only=""
if [ "${1:-}" = "--package-only" ]; then
  package_only="${2:?--package-only needs a folder}"
  shift 2
fi

IDENTITY="${KUNAI_SIGN_IDENTITY:?set KUNAI_SIGN_IDENTITY to the Developer ID Application identity name}"
if [ "$IDENTITY" = "-" ]; then
  echo "refusing an ad hoc identity: the apps only take an update signed by their own team" >&2
  exit 1
fi
: "${KUNAI_NOTARY_PROFILE:?set KUNAI_NOTARY_PROFILE to the notarytool keychain profile name}"
if [ "$(uname -s)" != Darwin ]; then
  echo "this runs on a Mac" >&2
  exit 1
fi
if ! git diff --quiet HEAD -- . ; then
  echo "desktop/ has uncommitted changes; a release is built from a commit" >&2
  exit 1
fi

eval "$(scripts/desktop-version.sh "${1:-}")"
export KUNAI_DESKTOP_VERSION KUNAI_DESKTOP_CHANNEL
echo "==> $KUNAI_DESKTOP_VERSION ($KUNAI_DESKTOP_CHANNEL) for release $KUNAI_RELEASE_TAG"

OUT="${KUNAI_MAC_OUT:-target/mac}"
export KUNAI_MAC_OUT="$OUT"
# Notarizing is not optional for a release.
unset SKIP_NOTARIZE
scripts/mac-bundle.sh

APP="$OUT/kunai.app"
xcrun stapler validate "$APP"
ZIP_NAME=kunai-desktop-macos-arm64.zip
DEST="${package_only:-$OUT}"
mkdir -p "$DEST"
ZIP="$DEST/$ZIP_NAME"
rm -f "$ZIP"
echo "==> zipping $APP"
ditto -c -k --keepParent "$APP" "$ZIP"
# The installer image beside it, for people: the zip is what the app updates
# itself from, the image is what someone downloads to install kunai (a
# drag-to-Applications window, signed, notarized and stapled by mac-bundle.sh).
DMG_NAME=kunai-desktop-macos-arm64.dmg
xcrun stapler validate "$OUT/kunai.dmg"
cp "$OUT/kunai.dmg" "$DEST/$DMG_NAME"

if [ -n "$package_only" ]; then
  echo "Packaged $ZIP_NAME and $DMG_NAME ($KUNAI_DESKTOP_VERSION) in $DEST"
  exit 0
fi

echo "==> uploading to $KUNAI_RELEASE_TAG"
scripts/release-upload.sh "$KUNAI_RELEASE_TAG" "$KUNAI_DESKTOP_VERSION" "$ZIP" "$DEST/$DMG_NAME"
echo "Published $ZIP_NAME and $DMG_NAME ($KUNAI_DESKTOP_VERSION) to the $KUNAI_RELEASE_TAG release"
