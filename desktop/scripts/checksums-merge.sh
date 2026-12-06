#!/usr/bin/env bash
# Writes a release's kunai-desktop-checksums.txt to stdout: the lines already
# on the release for every OTHER asset, kept as they were, plus a sha256 line
# and a "# build" line for each file given. A platform published on its own
# (the Mac, or Windows and Linux from CI) therefore never drops the others.
#
#   scripts/checksums-merge.sh EXISTING BUILD FILE...
#
# EXISTING is the file currently on the release (missing is fine), BUILD what
# the given files were stamped with (scripts/desktop-version.sh). The app
# reads the result in src/update/release.rs.
set -euo pipefail

if [ $# -lt 3 ]; then
  echo "usage: checksums-merge.sh EXISTING BUILD FILE..." >&2
  exit 2
fi
existing=$1
build=$2
shift 2

sha() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi
}

names=" "
for f in "$@"; do
  [ -f "$f" ] || { echo "no file $f" >&2; exit 1; }
  names="$names$(basename "$f") "
done
replaced() { case "$names" in *" $1 "*) return 0 ;; *) return 1 ;; esac; }

echo "# kunai desktop: the sha256 of each asset, and the build it holds"
if [ -f "$existing" ]; then
  while IFS= read -r line || [ -n "$line" ]; do
    case "$line" in
      "# build "*)
        n=$(printf '%s\n' "$line" | awk '{print $3}')
        replaced "$n" || printf '%s\n' "$line"
        ;;
      "#"* | "") ;;
      *)
        n=$(printf '%s\n' "$line" | awk '{print $2}')
        n=${n#\*}
        replaced "$n" || printf '%s\n' "$line"
        ;;
    esac
  done < "$existing"
fi
for f in "$@"; do
  n=$(basename "$f")
  echo "# build $n $build"
  echo "$(sha "$f")  $n"
done
