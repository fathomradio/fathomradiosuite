#!/usr/bin/env bash
# Build the station's Debian packages and portable archives.
#
#   scripts/package.sh [amd64] [arm64] [armhf]
#
# All three without arguments. They run on systems with glibc 2.31 or newer:
# Debian 11, Ubuntu 20.04 and 64 or 32-bit Raspberry Pi OS 11 onwards. armhf
# needs an ARMv7 processor, so a Pi 2 or newer.
#
# Needs dpkg-deb, python3 and cargo-zigbuild with zig (pip install
# cargo-zigbuild ziglang), which links for an older glibc and for ARM. ALSA's
# library is taken from the distribution's own package, only to link with.
# Everything is written to target/packages.
set -euo pipefail
cd "$(dirname "$0")/.."

GLIBC=2.31
PROGRAMS=(fathom-stationd fathom-voice fathom-netaudio)
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
# The same source gives the same file times.
export SOURCE_DATE_EPOCH="${SOURCE_DATE_EPOCH:-$(git log -1 --format=%ct)}"
export CARGO_PROFILE_RELEASE_STRIP=symbols
OUT=target/packages
mkdir -p "$OUT"

# ALSA's library for one architecture, in a folder of its own.
alsa() {
  local arch=$1 dir="target/alsa/$1" site=http://ports.ubuntu.com/ubuntu-ports
  [ "$arch" = amd64 ] && site=http://archive.ubuntu.com/ubuntu
  if [ ! -e "$dir/done" ]; then
    rm -rf "$dir" && mkdir -p "$dir"
    curl -fsS "$site/dists/focal/main/binary-$arch/Packages.gz" | gunzip >"$dir/index"
    local name entry file sum
    for name in libasound2 libasound2-dev; do
      entry=$(awk -v RS= -v name="$name" '$1 == "Package:" && $2 == name' "$dir/index")
      file=$(sed -n 's/^Filename: //p' <<<"$entry")
      sum=$(sed -n 's/^SHA256: //p' <<<"$entry")
      curl -fsS -o "$dir/$name.deb" "$site/$file"
      echo "$sum  $dir/$name.deb" | sha256sum -c --quiet
      dpkg-deb -x "$dir/$name.deb" "$dir/root"
    done
    touch "$dir/done"
  fi
}

package() {
  local arch=$1 target triple
  case $arch in
    amd64) target=x86_64-unknown-linux-gnu triple=x86_64-linux-gnu ;;
    arm64) target=aarch64-unknown-linux-gnu triple=aarch64-linux-gnu ;;
    armhf) target=armv7-unknown-linux-gnueabihf triple=arm-linux-gnueabihf ;;
    *) echo "unknown architecture $arch" >&2; exit 2 ;;
  esac
  alsa "$arch"
  local root lib
  root="$PWD/target/alsa/$arch/root"
  lib="$root/usr/lib/$triple"
  PKG_CONFIG_ALLOW_CROSS=1 PKG_CONFIG_SYSROOT_DIR="$root" PKG_CONFIG_LIBDIR="$lib/pkgconfig" \
    RUSTFLAGS="-L native=$lib" \
    cargo zigbuild --release --locked --target "$target.$GLIBC" "${PROGRAMS[@]/#/--package=}"

  local built="target/$target/release" stage="target/package-$arch" program
  rm -rf "$stage" && mkdir -p "$stage/deb" "$stage/tar"
  python3 scripts/licenses.py "$target" "${PROGRAMS[@]}" >"$stage/THIRD-PARTY.txt"

  # The portable archive.
  local name="fathom-station-$VERSION-linux-$arch"
  local tar="$stage/tar/$name"
  mkdir -p "$tar/bin"
  for program in "${PROGRAMS[@]}"; do install -m 755 "$built/$program" "$tar/bin/"; done
  install -m 644 LICENSE packaging/README.md packaging/fathom-station.service "$stage/THIRD-PARTY.txt" "$tar/"
  tar --sort=name --owner=0 --group=0 --numeric-owner --mtime="@$SOURCE_DATE_EPOCH" \
    -C "$stage/tar" -c "$name" | gzip -9n >"$OUT/$name.tar.gz"

  # The Debian package.
  local deb="$stage/deb"
  local doc="$deb/usr/share/doc/fathom-station"
  mkdir -p "$deb/DEBIAN" "$deb/usr/bin" "$deb/usr/lib/systemd/user" "$doc"
  for program in "${PROGRAMS[@]}"; do install -m 755 "$built/$program" "$deb/usr/bin/"; done
  install -m 644 packaging/fathom-station.service "$deb/usr/lib/systemd/user/"
  install -m 644 packaging/README.md docs/station-api.md docs/compatibility.md "$doc/"
  { cat LICENSE; echo; cat "$stage/THIRD-PARTY.txt"; } >"$doc/copyright"
  chmod 644 "$doc/copyright"
  cat >"$deb/DEBIAN/control" <<CONTROL
Package: fathom-station
Version: $VERSION
Architecture: $arch
Maintainer: Fathom Radio <https://github.com/fathomradio/fathom>
Section: hamradio
Priority: optional
Installed-Size: $(du -ks "$deb/usr" | cut -f1)
Depends: libc6 (>= $GLIBC), libasound2 (>= 1.1.0) | libasound2t64
Recommends: libhamlib-utils
Homepage: https://github.com/fathomradio/fathom
Description: owner of the radio for the Fathom apps
 One program owns the radio's control link, transmitter and audio, and the
 other Fathom apps ask it. It listens on this computer only and receives only,
 until you allow more. Installing it starts nothing.
CONTROL
  dpkg-deb --root-owner-group -Zxz -b "$deb" "$OUT/fathom-station_${VERSION}_$arch.deb" >/dev/null
}

[ $# -gt 0 ] || set -- amd64 arm64 armhf
for arch in "$@"; do package "$arch"; done
(cd "$OUT" && sha256sum -- *.deb *.tar.gz >SHA256SUMS && cat SHA256SUMS)
