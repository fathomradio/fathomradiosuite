#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
rustup target add wasm32-unknown-unknown
cargo build --locked -p fathomsatellite-web --target wasm32-unknown-unknown --release
wasm-bindgen --target web --out-dir web/pkg \
  ../../target/wasm32-unknown-unknown/release/fathomsatellite_web.wasm
echo "wasm package is in web/pkg"
