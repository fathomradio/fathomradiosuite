#!/usr/bin/env bash
# Download the source archives for the third-party binaries in the Windows
# installer and check them against packaging/hamlib/sources.sha256.
#
#   scripts/third-party-sources.sh OUT_DIR
set -euo pipefail
out=${1:?usage: $0 OUT_DIR}
sums="$(cd "$(dirname "$0")/.." && pwd)/packaging/hamlib/sources.sha256"
mkdir -p "$out"
cd "$out"
curl -fsSL -o hamlib-4.7.2.tar.gz \
  https://github.com/Hamlib/Hamlib/releases/download/4.7.2/hamlib-4.7.2.tar.gz
curl -fsSL -o libusb-1.0.24.tar.bz2 \
  https://github.com/libusb/libusb/releases/download/v1.0.24/libusb-1.0.24.tar.bz2
grep -E ' (hamlib-4\.7\.2\.tar\.gz|libusb-1\.0\.24\.tar\.bz2)$' "$sums" | sha256sum -c -
