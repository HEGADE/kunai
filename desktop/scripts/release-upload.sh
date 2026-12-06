#!/usr/bin/env bash
# Attaches desktop builds to a GitHub release with their lines merged into
# the release's kunai-desktop-checksums.txt (scripts/checksums-merge.sh), so
# the other platforms' lines stay. Used by CI and by scripts/mac-publish.sh.
#
#   scripts/release-upload.sh TAG BUILD FILE...
#
# Needs the gh CLI signed in (GH_TOKEN in CI). Only files named
# kunai-desktop-* are ever uploaded or replaced, so a release's other assets
# are never touched. The checksums file goes last: an app that checks between
# the two uploads sees the old sums beside a new file, refuses it, and takes
# it at its next check.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
if [ $# -lt 3 ]; then
  echo "usage: release-upload.sh TAG BUILD FILE..." >&2
  exit 2
fi
tag=$1
build=$2
shift 2
repo="${GITHUB_REPOSITORY:-HEGADE/kunai}"
for f in "$@"; do
  case "$(basename "$f")" in kunai-desktop-*) ;; *) echo "refusing to upload $f: not a kunai-desktop-* file" >&2; exit 1 ;; esac
done

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/old" "$work/new"
gh release download "$tag" --repo "$repo" --pattern kunai-desktop-checksums.txt --dir "$work/old" >/dev/null 2>&1 || true
"$here/checksums-merge.sh" "$work/old/kunai-desktop-checksums.txt" "$build" "$@" > "$work/new/kunai-desktop-checksums.txt"
gh release upload "$tag" "$@" --repo "$repo" --clobber
gh release upload "$tag" "$work/new/kunai-desktop-checksums.txt" --repo "$repo" --clobber
