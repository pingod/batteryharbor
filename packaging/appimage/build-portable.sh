#!/usr/bin/env bash
#
# Builds the AppImage inside Ubuntu 24.04, so the result only needs glibc 2.39 and GTK 4.14
# rather than the glibc of the machine running the build. An AppImage cannot carry glibc, so
# the distribution it is built on is the oldest one the artifact runs on.
#
#   ./packaging/appimage/build-portable.sh
#   # -> target/appimage/BatteryHarbor-x86_64.AppImage
#
# Needs docker or podman with the permission to run containers. Extra environment for slow
# mirrors (all optional):
#
#   APT_MIRROR=http://mirrors.ustc.edu.cn/ubuntu/          # replaces the archive and security URIs
#   RUSTUP_DIST_SERVER=https://mirrors.ustc.edu.cn/rust-static
#   RUSTUP_UPDATE_ROOT=https://mirrors.ustc.edu.cn/rust-static/rustup
#   CARGO_MIRROR=sparse+https://mirrors.ustc.edu.cn/crates.io-index/
#
set -euo pipefail

here="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
root="$(cd -- "$here/../.." && pwd)"
out="${BATTERYHARBOR_APPIMAGE_OUT:-$root/target/appimage}"

if [[ "${1-}" != --inside ]]; then
  runtime="$(command -v docker || command -v podman || true)"
  if [[ -z "$runtime" ]]; then
    echo "build-portable.sh needs docker or podman; use build.sh to build on this host." >&2
    exit 2
  fi
  mkdir -p "$out"
  # Fetch the pinned tools here, where the network settings are known to work.
  bash "$here/build.sh" --fetch-tools
  exec "$runtime" run --rm \
    -e APT_MIRROR -e RUSTUP_DIST_SERVER -e RUSTUP_UPDATE_ROOT -e CARGO_MIRROR \
    -v "$root:/src-ro:ro" \
    -v "$here/tools:/tools:ro" \
    -v "$out:/out" \
    -v "$here/build-portable.sh:/build.sh:ro" \
    "${BATTERYHARBOR_APPIMAGE_IMAGE:-ubuntu:24.04}" \
    bash /build.sh --inside
fi

export DEBIAN_FRONTEND=noninteractive
if [[ -n "${APT_MIRROR-}" ]]; then
  sed -i \
    -e "s|http://archive.ubuntu.com/ubuntu|${APT_MIRROR%/}|g" \
    -e "s|http://security.ubuntu.com/ubuntu|${APT_MIRROR%/}|g" \
    /etc/apt/sources.list.d/ubuntu.sources
fi

apt-get update
apt-get install -y --no-install-recommends \
  ca-certificates curl build-essential pkg-config file desktop-file-utils \
  libgtk-4-dev libadwaita-1-dev libudev-dev libusb-1.0-0-dev \
  adwaita-icon-theme librsvg2-common librsvg2-dev

# Ubuntu's rustc is older than the workspace's MSRV, so use rustup.
curl -sSf https://sh.rustup.rs -o /tmp/rustup.sh
sh /tmp/rustup.sh -y --profile minimal --default-toolchain stable --no-modify-path
. "$HOME/.cargo/env"

mkdir -p /work
(cd /src-ro && tar -cf - --exclude=./target --exclude=./.git --exclude=./packaging/appimage/tools .) \
  | (cd /work && tar -xf -)

if [[ -n "${CARGO_MIRROR-}" ]]; then
  mkdir -p /work/.cargo
  cat > /work/.cargo/config.toml <<EOF
[source.crates-io]
replace-with = "mirror"

[source.mirror]
registry = "$CARGO_MIRROR"
EOF
fi

cd /work
BATTERYHARBOR_APPIMAGE_TOOLS=/tools BATTERYHARBOR_APPIMAGE_OUT=/out \
  bash packaging/appimage/build.sh

echo "== glibc requirement of the result =="
for f in /out/AppDir/usr/lib/libgtk-4.so.1 /out/AppDir/usr/bin/batteryharbor-gui; do
  printf '%s: ' "$f"
  objdump -T "$f" | grep -o 'GLIBC_2\.[0-9]*' | sort -uV | tail -1
done
