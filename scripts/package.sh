#!/usr/bin/env bash
# Build the station's Debian, RPM and Arch packages and portable archives.
#
#   scripts/package.sh [amd64] [arm64] [armhf]
#
# All three without arguments. They run on systems with glibc 2.31 or newer:
# Debian 11, Ubuntu 20.04, 64 or 32-bit Raspberry Pi OS 11, Fedora, openSUSE
# Leap 15.3, RHEL 9 and Arch. armhf needs an ARMv7 processor, so a Pi 2 or newer.
#
# Needs dpkg-deb, rpmbuild, bsdtar, zstd, xz, python3 and cargo-zigbuild with zig (pip install
# cargo-zigbuild ziglang), which links for an older glibc and for ARM. ALSA's
# library is taken from the distribution's own package, only to link with.
# Everything is written to target/packages, with the source beside it.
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
  local arch=$1 target triple rpmarch pacarch
  case $arch in
    amd64) target=x86_64-unknown-linux-gnu triple=x86_64-linux-gnu rpmarch=x86_64 pacarch=x86_64 ;;
    arm64) target=aarch64-unknown-linux-gnu triple=aarch64-linux-gnu rpmarch=aarch64 pacarch=aarch64 ;;
    armhf) target=armv7-unknown-linux-gnueabihf triple=arm-linux-gnueabihf rpmarch=armv7hl pacarch=armv7h ;;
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
  install -m 644 LICENSE NOTICE.md licenses/GPL-3.0.txt packaging/README.md packaging/fathom-station.service "$stage/THIRD-PARTY.txt" "$tar/"
  tar --sort=name --owner=0 --group=0 --numeric-owner --mtime="@$SOURCE_DATE_EPOCH" \
    -C "$stage/tar" -c "$name" | gzip -9n >"$OUT/$name.tar.gz"

  # The Debian package.
  local deb="$stage/deb"
  local doc="$deb/usr/share/doc/fathom-station"
  mkdir -p "$deb/DEBIAN" "$deb/usr/bin" "$deb/usr/lib/systemd/user" "$doc"
  for program in "${PROGRAMS[@]}"; do install -m 755 "$built/$program" "$deb/usr/bin/"; done
  install -m 644 packaging/fathom-station.service "$deb/usr/lib/systemd/user/"
  install -m 644 packaging/README.md docs/station-api.md docs/compatibility.md "$doc/"
  { cat NOTICE.md; echo; cat LICENSE; echo; cat licenses/GPL-3.0.txt; echo; cat "$stage/THIRD-PARTY.txt"; } >"$doc/copyright"
  chmod 644 "$doc/copyright"
  cat >"$deb/DEBIAN/control" <<CONTROL
Package: fathom-station
Version: ${VERSION/-/\~}
Architecture: $arch
Maintainer: Fathom Radio <https://github.com/fathomradio/fathomradiosuite>
Section: hamradio
Priority: optional
Installed-Size: $(du -ks "$deb/usr" | cut -f1)
Depends: libc6 (>= $GLIBC), libasound2 (>= 1.1.0) | libasound2t64
Recommends: libhamlib-utils
Homepage: https://github.com/fathomradio/fathomradiosuite
Description: owner of the radio for the Fathom apps
 One program owns the radio's control link, transmitter and audio, and the
 other Fathom apps ask it. It listens on this computer only and receives only,
 until you allow more. Installing it starts nothing.
CONTROL
  dpkg-deb --root-owner-group -Zxz -b "$deb" "$OUT/fathom-station_${VERSION}_$arch.deb" >/dev/null

  # The files of the other two, with the licenses where those look for them.
  local files="$stage/files" about="owner of the radio for the Fathom apps"
  mkdir -p "$files/usr/share/licenses/fathom-station"
  cp -r "$deb/usr" "$files/"
  mv "$files/usr/share/doc/fathom-station/copyright" "$files/usr/share/licenses/fathom-station/LICENSE"

  # The RPM. rpmbuild reads from the programs which libraries they need.
  local top="$PWD/$stage/rpm"
  mkdir -p "$top"
  cat >"$top/station.spec" <<SPEC
Name: fathom-station
Version: ${VERSION/-/\~}
Release: 1
Summary: ${about^}
License: GPL-3.0-or-later
URL: https://github.com/fathomradio/fathomradiosuite
Recommends: hamlib
%description
One program owns the radio's control link, transmitter and audio, and the
other Fathom apps ask it. It listens on this computer only and receives only,
until you allow more. Installing it starts nothing.
%install
cp -a "$PWD/$files/." "%{buildroot}/"
%files
%license /usr/share/licenses/fathom-station/LICENSE
%doc /usr/share/doc/fathom-station
/usr/bin/*
/usr/lib/systemd/user/fathom-station.service
SPEC
  # Nothing of this computer's own settings gets in: no stripping with tools
  # for another processor, and a compression that every rpm reads.
  rpmbuild -bb --quiet --target "$rpmarch-linux" \
    --define "_topdir $top" --define "_rpmdir $top/out" --define "_build_id_links none" \
    --define "debug_package %{nil}" --define "__os_install_post %{nil}" \
    --define "_binary_payload w6.xzdio" --define "_buildhost localhost" \
    --define "use_source_date_epoch_as_buildtime 1" --define "clamp_mtime_to_source_date_epoch 1" \
    --define "_unpackaged_files_terminate_build 1" --define "_docdir /usr/share/doc" \
    "$top/station.spec"
  mv "$top/out/$rpmarch/"*.rpm "$OUT/fathom-station-$VERSION-1.$rpmarch.rpm"

  # The Arch package.
  cat >"$files/.PKGINFO" <<INFO
pkgname = fathom-station
pkgbase = fathom-station
pkgver = ${VERSION/-/}-1
pkgdesc = ${about^}
url = https://github.com/fathomradio/fathomradiosuite
builddate = $SOURCE_DATE_EPOCH
packager = Fathom Radio <https://github.com/fathomradio/fathomradiosuite>
size = $(du -bs "$files/usr" | cut -f1)
arch = $pacarch
license = GPL-3.0-or-later
depend = glibc>=$GLIBC
depend = alsa-lib
optdepend = hamlib: many radios through rigctld
INFO
  find "$files" -exec touch -h -d "@$SOURCE_DATE_EPOCH" {} +
  (
    cd "$files"
    export LC_ALL=C
    bsdtar --uid 0 --gid 0 -cf - --format=mtree \
      --options='!all,use-set,type,uid,gid,mode,time,size,md5,sha256,link' .PKGINFO usr | gzip -9n >.MTREE
    touch -d "@$SOURCE_DATE_EPOCH" .MTREE
  )
  tar --sort=name --owner=root:0 --group=root:0 --mtime="@$SOURCE_DATE_EPOCH" \
    -C "$files" -c .MTREE .PKGINFO usr | zstd -q -19 -f -o "$OUT/fathom-station-$VERSION-1-$pacarch.pkg.tar.zst"
}

# The source that the packages are built from, with every Rust library. Whoever
# gets a package must be able to get it, so it belongs beside them.
source_archive() {
  local name="fathom-station-$VERSION-source" stage=target/package-source
  git diff --quiet HEAD || { echo "commit your changes first" >&2; exit 1; }
  rm -rf "$stage" && mkdir -p "$stage/$name/.cargo"
  git archive HEAD | tar -x -C "$stage/$name"
  (cd "$stage/$name" && cargo vendor --locked --versioned-dirs vendor >>.cargo/config.toml 2>/dev/null)
  git rev-parse HEAD >"$stage/$name/COMMIT"
  tar --sort=name --owner=0 --group=0 --numeric-owner --mtime="@$SOURCE_DATE_EPOCH" \
    -C "$stage" -c "$name" | xz -T0 -6 >"$OUT/$name.tar.xz"
}

[ $# -gt 0 ] || set -- amd64 arm64 armhf
source_archive
for arch in "$@"; do package "$arch"; done
(cd "$OUT" && sha256sum -- *.deb *.rpm *.pkg.tar.zst *.tar.gz *.tar.xz >SHA256SUMS && cat SHA256SUMS)
