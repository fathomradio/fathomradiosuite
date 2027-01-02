#!/bin/sh
# Build the desktop app from a fresh checkout or after a pull: the WASM
# decoder package, the web UI dependencies, then the Tauri bundle.
# `cargo tauri build` runs `npm run build` itself but does not rebuild the
# WASM package, so running it alone can ship a stale decoder.
#
#   scripts/build-desktop.sh                    # all bundles for this OS
#   scripts/build-desktop.sh --bundles deb      # arguments go to `cargo tauri build`
#   scripts/build-desktop.sh --no-bundle        # binary only, no installers
set -eu
root="$(cd "$(dirname "$0")/.." && pwd)"

"$root/scripts/build-wasm.sh"

echo "installing web dependencies"
(cd "$root/web" && npm run foundation && npm ci)

echo "building the desktop app"
cd "$root/src-tauri"
cargo tauri build "$@"

echo "binary: $root/src-tauri/target/release/fathom-desktop"
echo "bundles, if any: $root/src-tauri/target/release/bundle/"
