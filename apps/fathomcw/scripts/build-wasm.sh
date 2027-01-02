#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
rustup target add wasm32-unknown-unknown
cargo build -p fathom-wasm --target wasm32-unknown-unknown --release
wasm-bindgen --target web --out-dir web/src/pkg \
  ../../target/wasm32-unknown-unknown/release/fathom_wasm.wasm
echo "wasm package is in web/src/pkg"
