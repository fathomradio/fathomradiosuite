#!/usr/bin/env bash
# Write the source that belongs to a build of the checked-out commit:
#
#   scripts/source.sh OUT_DIR [NAME]
#
# The archive has this repository and every Rust library, so every app builds
# from it. Whoever gets a package must be able to get this archive: put it
# beside the packages. NAME is for a release, such as fathomcw-v0.2.0.
set -euo pipefail
out=$(mkdir -p "${1:?usage: $0 OUT_DIR [NAME]}" && cd "$1" && pwd)
cd "$(dirname "$0")/.."

git diff --quiet HEAD || { echo "commit your changes first" >&2; exit 1; }
name="${2:-fathom-suite-$(git rev-parse --short=12 HEAD)}-source"
case $name in */* | -*) echo "not a name: $name" >&2; exit 2 ;; esac
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
tree="$work/$name"
mkdir -p "$tree/.cargo"
git archive HEAD | tar -x -C "$tree"

# The config that it prints has cargo take the libraries from the archive.
(cd "$tree" && cargo vendor --locked --versioned-dirs vendor >>.cargo/config.toml 2>"$work/log") || { cat "$work/log" >&2; exit 1; }
cat >"$tree/SOURCE.txt" <<TEXT
Source of the Fathom Radio suite
Commit: $(git rev-parse HEAD)

Build each app as its README.md says. cargo takes every Rust library from the
vendor folder. "npm ci" gets the libraries of the pages from npm, with the
checksums in package-lock.json.
TEXT
time=$(git log -1 --format=%ct)
tar --sort=name --owner=0 --group=0 --numeric-owner --mtime="@$time" -C "$work" -c "$name" | xz -T0 -6 >"$out/$name.tar.xz"
(cd "$out" && sha256sum "$name.tar.xz")
