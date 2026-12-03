#!/usr/bin/env bash
# Rebuilds the patched Servo checkout used by the C2 spike.
#
# The C2 evidence builds `crates/spike-servo` against a small patch on top of
# the pinned Servo revision (no fork, no edits to `vendor/viewport/`). This
# script recreates that checkout from the local cargo git cache and the patch
# stored in the repository. Running it again when the patch is already applied
# is a no-op.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
rev="0a5c50e52a65a13017290bc843afafe3758fd0ac"
staging="$root/staging/servo-c2"
cache="$HOME/.cargo/git/checkouts/servo-e53a6e7b994a25fe/$rev"
patch="$root/docs/spec/patches/0001-embedder-image-c2.patch"

if [ -d "$staging/.git" ] &&
    git -C "$staging" apply --check --reverse "$patch" >/dev/null 2>&1; then
    echo "C2 staging already patched at $staging"
    exit 0
fi

if [ ! -d "$staging/.git" ]; then
    git clone --shared "$cache" "$staging"
fi

git -C "$staging" checkout -B spike/C2 "$rev"
git -C "$staging" apply "$patch"

echo "C2 staging ready at $staging"
