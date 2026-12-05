#!/usr/bin/env bash
# Packs a built kunai.app into the installer disk image: a fixed window with
# the app on the left, a link to Applications on the right, and a background
# that says to drag one onto the other. Called by mac-bundle.sh, which signs
# and notarizes the result; it can also be run on its own:
#
#   scripts/mac-dmg.sh target/mac/kunai.app target/mac/kunai.dmg   (from desktop/)
#
# KUNAI_DMG_VOLNAME overrides the volume name, so a test image never looks
# like the real one in Finder ("kunai TEST" rather than "kunai").
#
# Finder is never asked to do anything. The window layout is the volume's
# .DS_Store, which scripts/dmg-layout.py writes directly, so this works the
# same from a terminal, over SSH, or with nobody logged in. Everything used
# ships with macOS: hdiutil, tiffutil, ditto, xattr and python3.
set -euo pipefail

cd "$(dirname "$0")/.."
APP="${1:?usage: mac-dmg.sh <kunai.app> <out.dmg>}"
DMG="${2:?usage: mac-dmg.sh <kunai.app> <out.dmg>}"
LAYOUT=assets/dmg/layout.json
VOLNAME="${KUNAI_DMG_VOLNAME:-$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["volume"])' "$LAYOUT")}"

WORK=$(mktemp -d "${TMPDIR:-/tmp}/kunai-dmg.XXXXXX")
DEV=""
cleanup() {
  if [ -n "$DEV" ]; then hdiutil detach "$DEV" -force >/dev/null 2>&1 || true; fi
  rm -rf "$WORK"
}
trap cleanup EXIT

# hdiutil still works on current macOS but warns on every call that it is
# deprecated in favour of `diskutil image`, which can only make APFS from a
# folder. The image is HFS+ on purpose (it mounts on every macOS the app
# supports, and the background's alias names files by HFS+ catalog id), so
# hdiutil stays and only that one warning is dropped.
hdi() {
  local status=0
  hdiutil "$@" 2>"$WORK/hdiutil.err" || status=$?
  grep -v 'is deprecated' "$WORK/hdiutil.err" >&2 || true
  return "$status"
}

echo "==> staging the volume"
STAGE="$WORK/stage"
mkdir -p "$STAGE/.background"
# ditto keeps the signature, extended attributes and permissions intact.
ditto "$APP" "$STAGE/kunai.app"
ln -s /Applications "$STAGE/Applications"
# One TIFF holding both sizes, so Finder picks the sharp one on a Retina
# display. The PNGs are drawn by scripts/dmg-background.py.
if ! out=$(tiffutil -cathidpicheck assets/dmg/background.png assets/dmg/background@2x.png \
  -out "$STAGE/.background/background.tiff" 2>&1); then
  echo "$out" >&2
  exit 1
fi
# The volume's own icon, shown on the desktop and in the sidebar while mounted.
cp "$APP/Contents/Resources/AppIcon.icns" "$STAGE/.VolumeIcon.icns"

echo "==> writable image"
# Room for the .DS_Store and file system overhead on top of the contents.
SIZE_MB=$(( $(du -sm "$STAGE" | cut -f1) + 16 ))
hdi create -srcfolder "$STAGE" -volname "$VOLNAME" -fs HFS+ \
  -format UDRW -size "${SIZE_MB}m" -ov "$WORK/rw.dmg" >/dev/null

# Mounted at a private path, never under /Volumes, so an installer image the
# owner already has open (same volume name) is neither hit nor renamed.
ATTACH=$(hdi attach "$WORK/rw.dmg" -readwrite -noverify -noautoopen \
  -nobrowse -mountrandom "$WORK")
DEV=$(printf '%s\n' "$ATTACH" | awk '/^\/dev\// { print $1; exit }')
MNT=$(printf '%s\n' "$ATTACH" | awk -F '\t' '$NF ~ /^\// { m = $NF } END { print m }')
MNT="${MNT%"${MNT##*[![:space:]]}"}"
[ -d "$MNT" ] || { echo "could not find where the image mounted" >&2; exit 1; }

echo "==> window layout"
python3 scripts/dmg-layout.py write "$MNT" "$LAYOUT" "$VOLNAME"
# The custom-icon bit in the volume root's Finder info, which is what makes
# Finder use .VolumeIcon.icns. Cosmetic, so a refusal is not fatal.
xattr -wx com.apple.FinderInfo \
  0000000000000000040000000000000000000000000000000000000000000000 "$MNT" \
  || echo "note: could not mark the volume icon; the image works without it"
rm -rf "$MNT/.Trashes" "$MNT/.fseventsd" 2>/dev/null || true
sync

for i in 1 2 3 4 5; do
  if hdi detach "$DEV" >/dev/null 2>&1; then DEV=""; break; fi
  sleep "$i"
done
if [ -n "$DEV" ]; then hdi detach "$DEV" -force >/dev/null; DEV=""; fi

echo "==> compressing"
rm -f "$DMG"
hdi convert "$WORK/rw.dmg" -format UDZO -imagekey zlib-level=9 -o "$DMG" >/dev/null
echo "==> $DMG"
