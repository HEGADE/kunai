#!/usr/bin/env bash
# Which release a desktop build goes to, and what it is stamped with: the one
# place that rule lives, so CI and scripts/mac-publish.sh can never disagree.
#
#   scripts/desktop-version.sh            from the checkout: the nightly
#                                         branch -> nightly; else the v* tag
#                                         at HEAD, refusing anything else
#   scripts/desktop-version.sh nightly    the moving nightly pre-release
#   scripts/desktop-version.sh v1.4.0     that tag, which must be at HEAD
#
# Prints shell assignments (for eval, or for $GITHUB_ENV):
#   KUNAI_RELEASE_TAG=nightly | v1.4.0
#   KUNAI_DESKTOP_VERSION=nightly-<12 hex of HEAD> | v1.4.0
#   KUNAI_DESKTOP_CHANNEL=nightly | stable
# build.rs stamps the app with the last two; the self-updater compares them
# with the build each release asset names in kunai-desktop-checksums.txt.
set -euo pipefail

want="${1:-}"
head=$(git rev-parse HEAD)
if [ -z "$want" ]; then
  branch=$(git rev-parse --abbrev-ref HEAD)
  if [ "$branch" = nightly ]; then
    want=nightly
  else
    want=$(git tag --points-at HEAD | grep '^v' | head -1 || true)
    if [ -z "$want" ]; then
      echo "HEAD is on '$branch' and not at a v* tag: check out nightly, or the tag being released" >&2
      exit 1
    fi
  fi
fi

case "$want" in
  nightly)
    echo "KUNAI_RELEASE_TAG=nightly"
    echo "KUNAI_DESKTOP_VERSION=nightly-$(printf '%s' "$head" | cut -c1-12)"
    echo "KUNAI_DESKTOP_CHANNEL=nightly"
    ;;
  v*)
    if ! printf '%s' "$want" | grep -Eq '^v[0-9]+\.[0-9]+(\.[0-9]+)?([-+][0-9A-Za-z.-]+)?$'; then
      echo "'$want' is not a version tag like v1.4.0" >&2
      exit 1
    fi
    at=$(git rev-parse -q --verify "refs/tags/$want^{commit}" 2>/dev/null || true)
    # A tag pushed to CI may not be fetched as a ref; the event names it.
    if [ -z "$at" ] && [ "${GITHUB_REF:-}" = "refs/tags/$want" ]; then at="${GITHUB_SHA:-}"; fi
    if [ "$at" != "$head" ]; then
      echo "HEAD is not at $want: check out the tag being released" >&2
      exit 1
    fi
    echo "KUNAI_RELEASE_TAG=$want"
    echo "KUNAI_DESKTOP_VERSION=$want"
    echo "KUNAI_DESKTOP_CHANNEL=stable"
    ;;
  *)
    echo "usage: desktop-version.sh [nightly|vX.Y.Z]" >&2
    exit 2
    ;;
esac
