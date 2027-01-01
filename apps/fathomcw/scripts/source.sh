#!/usr/bin/env bash
# Write the source that belongs to a build of the checked-out commit:
#
#   scripts/source.sh OUT_DIR
#
# The archive has this repository, the fathom repository at the commit that
# Cargo.toml names, and every Rust library, so it builds without access to
# either repository. Whoever gets a package must be able to get this archive:
# put it beside the packages.
#
# Uses the fathom checkout in .foundation, or one that FATHOM_SOURCE names.
set -euo pipefail
out=$(mkdir -p "${1:?usage: $0 OUT_DIR}" && cd "$1" && pwd)
cd "$(dirname "$0")/.."

git diff --quiet HEAD || { echo "commit your changes first" >&2; exit 1; }
product=$(sed -n 's/^ *"productName": "\(.*\)".*/\1/p' src-tauri/tauri.conf.json)
version=$(sed -n 's/^ *"version": "\(.*\)".*/\1/p' src-tauri/tauri.conf.json | head -1)
rev=$(sed -n 's/^fathom-.*rev = "\([0-9a-f]\{40\}\)".*/\1/p' Cargo.toml | sort -u)
[ "$(wc -w <<<"$rev")" = 1 ] || { echo "expected one fathom commit in Cargo.toml" >&2; exit 1; }

name="${product// /}-$version-source"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
tree="$work/$name"
mkdir -p "$tree/.foundation"
git archive HEAD | tar -x -C "$tree"
git -C "${FATHOM_SOURCE:-.foundation}" archive "$rev" | tar -x -C "$tree/.foundation"

# The config that it prints has cargo take the libraries from the archive.
mkdir -p "$tree/.cargo"
(cd "$tree" && cargo vendor --locked --versioned-dirs --sync src-tauri/Cargo.toml vendor >>.cargo/config.toml 2>"$work/log") || { cat "$work/log" >&2; exit 1; }
cat >"$tree/SOURCE.txt" <<TEXT
Source of $product $version
Commit: $(git rev-parse HEAD)
Shared code in .foundation, fathom commit: $rev

Build it as README.md says, with these differences:
- Leave out "npm run foundation". The shared code is here already.
- cargo takes every Rust library from the vendor folder.
- "npm ci" gets the libraries of the page from npm, with the checksums in
  package-lock.json.
TEXT
time=$(git log -1 --format=%ct)
tar --sort=name --owner=0 --group=0 --numeric-owner --mtime="@$time" -C "$work" -c "$name" | xz -T0 -6 >"$out/$name.tar.xz"
(cd "$out" && sha256sum "$name.tar.xz")
