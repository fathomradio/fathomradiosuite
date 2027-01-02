#!/usr/bin/env bash
# The checks of one part of the suite, the same here and in CI.
#
#   scripts/check.sh PART [rust|web|shell]
#
# PART is shared, an app such as fathomlogger, or website. With no second word
# the Rust and the web checks run. `shell` checks a desktop window, which needs
# the WebKitGTK headers. Three parts check the whole suite:
#   deny    licenses and security notices of the Rust libraries
#   tree    example calls, copies of the artwork and the small scripts
#   suite   the apps together, against a made-up radio
set -euo pipefail
cd "$(dirname "$0")/.."
part=${1:-} kind=${2:-all}
say() { printf '\n== %s\n' "$*"; }
# Warnings fail. The exception is a suggestion of style that came with Rust 1.100,
# for code that FathomLogger and FathomDigital wrote with an older one.
strict=(-D warnings -A clippy::chunks_exact_to_as_chunks)
run() { say "$*"; "$@"; }

# The packages in a folder of crates, as -p arguments.
crates() {
  local file
  for file in "$1"/*/Cargo.toml; do printf -- '-p\n%s\n' "$(sed -n 's/^name = "\(.*\)"/\1/p' "$file" | head -1)"; done
}

rust() {
  local -a names
  mapfile -t names < <(crates "$1")
  # FathomCW formats only the files that a change touches.
  [ "$part" = fathomcw ] || run cargo fmt "${names[@]}" -- --check
  if [ "$part" = fathomcw ]; then run cargo clippy --locked "${names[@]}"
  else run cargo clippy --locked "${names[@]}" --all-targets -- "${strict[@]}"; fi
  run cargo test --locked "${names[@]}"
}

web() {
  local name=$1-web
  [ ! -x "apps/$1/scripts/build-wasm.sh" ] && [ ! -f "apps/$1/scripts/build-wasm.sh" ] || run sh "apps/$1/scripts/build-wasm.sh"
  if [ "$1" = fathomcw ]; then
    (cd apps/fathomcw/web && run node --experimental-strip-types --test ./*.test.ts)
  else
    run npm run typecheck -w "$name"
    run npm run lint -w "$name"
    run npm test -w "$name"
  fi
  run npm run build -w "$name"
}

shell() {
  local name
  name=$(sed -n 's/^name = "\(.*\)"/\1/p' "apps/$1/src-tauri/Cargo.toml" | head -1)
  [ -d "apps/$1/dist" ] || [ -d "apps/$1/web/dist" ] || run npm run build -w "$1-web"
  if [ "$1" = fathomcw ]; then run cargo clippy --locked -p "$name"
  else run cargo fmt -p "$name" -- --check; run cargo clippy --locked -p "$name" --all-targets -- "${strict[@]}"; fi
  run cargo test --locked -p "$name"
}

wants() { [ "$kind" = all ] || [ "$kind" = "$1" ]; }

case $part in
  shared)
    if wants rust; then
      rust crates
      run cargo clippy --locked -p fathom-audio --features alsa-direct,input-gain --all-targets -- "${strict[@]}"
      run cargo test --locked -p fathom-audio --features alsa-direct,input-gain
      run cargo clippy --locked -p fathom-rig --all-targets -- "${strict[@]}"
      run cargo test --locked -p fathom-rig
      run cargo clippy --locked -p fathom-receivers --all-targets --features soapy -- "${strict[@]}"
    fi
    if wants web; then
      for p in map theme ui waterfall; do
        for job in typecheck build test; do run npm run "$job" -w "@fathom/$p"; done
      done
    fi ;;
  fathomlogger | fathomcw | fathomdigital | fathomsatellite | fathomsdr | fathommodem)
    if wants rust; then
      rust "apps/$part/crates"
      case $part in
        fathomcw) run cargo build --locked -p fathom-server --release ;;
        fathomsdr)
          run cargo clippy --locked -p fathomsdr-cli --all-targets --features soapy -- "${strict[@]}"
          run cargo test --locked -p fathomsdr-cli --features soapy --test soapy ;;
      esac
    fi
    if wants web && [ "$part" != fathommodem ]; then web "$part"; fi
    if [ "$kind" = shell ]; then shell "$part"; fi ;;
  website)
    cd website
    run npm ci
    run npm run build
    run npm test ;;
  deny) run cargo deny check ;;
  tree)
    run bash apps/fathomcw/scripts/check-example-calls.sh
    run python3 apps/fathommodem/scripts/check-example-calls.py
    run node brand/sync.mjs
    run node --test scripts/*.test.mjs ;;
  suite)
    run cargo build --locked -p fathomlogger-cli -p fathomdigital-cli
    run cargo build --locked --release -p fathom-server -p fathommodem
    run cargo run --locked -p fathom-suitecheck -- --logger target/debug/fathomlogger --digital target/debug/fathomdigital \
      --cw target/release/fathom --modem target/release/fathommodem ;;
  *) sed -n '2,13s/^# \{0,1\}//p' "$0"; exit 2 ;;
esac
say "$part: fine"
