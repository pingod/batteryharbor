#!/usr/bin/env bash
#
# Builds BatteryHarbor-x86_64.AppImage from this checkout.
#
# The AppImage bundles GTK 4, libadwaita, GLib and the other shared libraries the window
# needs, so the machine that runs it does not have to carry a GTK 4 stack of its own. It
# does not bundle glibc: build it on the oldest distribution you want to support.
#
# Build host needs cargo and the GTK 4 development packages (on Arch: gtk4 libadwaita
# pkgconf; on Debian/Ubuntu: libgtk-4-dev libadwaita-1-dev pkg-config).
#
#   ./packaging/appimage/build.sh
#
# The packaging tools are downloaded once into packaging/appimage/tools/ (git-ignored) and
# checked against the sha256 values below, so a replaced asset fails the build instead of
# being run. Point BATTERYHARBOR_APPIMAGE_TOOLS at a directory of already downloaded tools
# to skip the download, and BATTERYHARBOR_APPIMAGE_OUT at another output directory.
#
set -euo pipefail

here="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
root="$(cd -- "$here/../.." && pwd)"

arch="$(uname -m)"
if [[ "$arch" != x86_64 ]]; then
  echo "build.sh only builds the x86_64 AppImage (the pinned tools are x86_64 builds)." >&2
  exit 2
fi

tools="${BATTERYHARBOR_APPIMAGE_TOOLS:-$here/tools}"
out="${BATTERYHARBOR_APPIMAGE_OUT:-$root/target/appimage}"
mkdir -p "$tools" "$out"

# Pinned packaging tools. github.com/linuxdeploy/* and github.com/AppImage/* publish no
# versioned asset for every tool, so the sha256 below is what pins the bytes; update the
# hash and the URL together, never the hash alone.
linuxdeploy_url="https://github.com/linuxdeploy/linuxdeploy/releases/download/continuous/linuxdeploy-x86_64.AppImage"
linuxdeploy_sha256="36afdc02a991409fc418c110ecc23b1d0e89b792b437551d64a165c585efb0a1"
appimagetool_url="https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage"
appimagetool_sha256="e8c1169c4af66c3184d7ee110713d4be04befe671fa358e2c1591ee840553b03"
# linuxdeploy-plugin-gtk has no releases; this is linuxdeploy-plugin-gtk.sh at commit
# 7a3fbc31a9e5075073ff8790f26effbac5f84453 (master, 2026-07-04).
plugin_url="https://raw.githubusercontent.com/linuxdeploy/linuxdeploy-plugin-gtk/7a3fbc31a9e5075073ff8790f26effbac5f84453/linuxdeploy-plugin-gtk.sh"
plugin_sha256="b0f4cbc684a0103a9651f0955b635eaea0096b3a66c0f5a2c2aa337960375171"
# appimagetool fetches its runtime itself when this is missing, which fails on a machine that
# cannot reach GitHub; hand it a verified copy instead.
runtime_url="https://github.com/AppImage/type2-runtime/releases/download/continuous/runtime-x86_64"
runtime_sha256="617aa77314d57c8b8e4fae9c3f0b35af7b30d5529cb69e98f64f92510ed98a46"

fetch() { # url destination sha256
  local url="$1" dest="$2" want="$3"
  if [[ -f "$dest" ]] && printf '%s  %s\n' "$want" "$dest" | sha256sum -c --status; then
    return
  fi
  echo "downloading $(basename "$dest")"
  # --speed-limit aborts a stalled transfer instead of waiting on it forever; the retry then
  # starts over. BATTERYHARBOR_DOWNLOAD_MIRROR can prefix a GitHub accelerator.
  curl -fL --retry 3 --retry-delay 2 --connect-timeout 20 --speed-limit 16384 --speed-time 30 \
    -o "$dest.part" "${BATTERYHARBOR_DOWNLOAD_MIRROR:-}$url"
  if ! printf '%s  %s\n' "$want" "$dest.part" | sha256sum -c --status; then
    echo "sha256 mismatch for $url" >&2
    rm -f "$dest.part"
    exit 1
  fi
  mv "$dest.part" "$dest"
}

fetch "$linuxdeploy_url" "$tools/linuxdeploy-x86_64.AppImage" "$linuxdeploy_sha256"
fetch "$appimagetool_url" "$tools/appimagetool-x86_64.AppImage" "$appimagetool_sha256"
fetch "$plugin_url" "$tools/linuxdeploy-plugin-gtk.sh" "$plugin_sha256"
fetch "$runtime_url" "$tools/runtime-x86_64" "$runtime_sha256"
for tool in linuxdeploy-x86_64.AppImage appimagetool-x86_64.AppImage linuxdeploy-plugin-gtk.sh; do
  # The tools may be mounted read-only into a build container; they are already executable
  # there, so only fix the mode when the downloaded copy lost it.
  [[ -x "$tools/$tool" ]] || chmod +x "$tools/$tool"
done

# build-portable.sh calls this on the host, where the network is known to work, and mounts
# the downloaded tools into the container.
if [[ "${1-}" == --fetch-tools ]]; then
  exit 0
fi

version="$(awk '/^\[workspace.package\]/{f=1;next} /^\[/{f=0} f&&/^version = /{gsub(/[",]/,""); print $3}' "$root/Cargo.toml")"
if [[ -z "$version" ]]; then
  echo "could not read the workspace version from Cargo.toml" >&2
  exit 1
fi

echo "building release binaries"
(cd "$root" && cargo build --release --workspace --locked)

appdir="$out/AppDir"
rm -rf "$appdir"

echo "staging the AppDir"
install -Dm755 "$root/target/release/batteryharbor" "$appdir/usr/bin/batteryharbor"
install -Dm755 "$root/target/release/batteryharbord" "$appdir/usr/bin/batteryharbord"
install -Dm755 "$root/target/release/batteryharbor-gui" "$appdir/usr/bin/batteryharbor-gui"
install -Dm644 "$root/packaging/batteryharbor.desktop" \
  "$appdir/usr/share/applications/io.github.pingod.BatteryHarbor.desktop"
install -Dm644 "$root/packaging/icons/io.github.pingod.BatteryHarbor.png" \
  "$appdir/usr/share/icons/hicolor/512x512/apps/io.github.pingod.BatteryHarbor.png"
install -Dm644 "$root/LICENSE" "$appdir/usr/share/licenses/batteryharbor/LICENSE"
install -Dm644 "$root/packaging/udev/60-batteryharbor.rules" \
  "$appdir/usr/share/batteryharbor/60-batteryharbor.rules"

# Bundle the Adwaita icon theme. Without it the window falls back to whatever the host has,
# and a GTK older than the host's theme draws the wrong glyphs for the symbolic names.
# build-portable.sh takes it from Ubuntu 24.04, the same release as the bundled GTK.
icon_theme="${BATTERYHARBOR_ICON_THEME:-/usr/share/icons/Adwaita}"
if [[ -d "$icon_theme" ]]; then
  mkdir -p "$appdir/usr/share/icons"
  cp -a "$icon_theme" "$appdir/usr/share/icons/"
else
  echo "warning: $icon_theme not found; the AppImage will use the host icon theme" >&2
fi

echo "deploying shared libraries"
# GTK draws its symbolic icons from SVG through gdk-pixbuf's SVG loader, and nothing on the
# executables' NEEDED list pulls librsvg in, so ask linuxdeploy for it explicitly when the
# build host has it.
deploy_args=(
  --appdir "$appdir"
  --executable "$root/target/release/batteryharbor"
  --executable "$root/target/release/batteryharbord"
  --executable "$root/target/release/batteryharbor-gui"
  --custom-apprun "$here/AppRun"
  --desktop-file "$appdir/usr/share/applications/io.github.pingod.BatteryHarbor.desktop"
  --icon-file "$appdir/usr/share/icons/hicolor/512x512/apps/io.github.pingod.BatteryHarbor.png"
  --plugin gtk
)
rsvg_libdir="$(pkg-config --variable=libdir librsvg-2.0 2>/dev/null || true)"
if [[ -n "$rsvg_libdir" && -f "$rsvg_libdir/librsvg-2.so.2" ]]; then
  deploy_args+=(--library "$rsvg_libdir/librsvg-2.so.2")
fi

# FUSE is not required: APPIMAGE_EXTRACT_AND_RUN makes both tools extract themselves first.
PATH="$tools:$PATH" APPIMAGE_EXTRACT_AND_RUN=1 DEPLOY_GTK_VERSION=4 \
  "$tools/linuxdeploy-x86_64.AppImage" "${deploy_args[@]}"

if ! compgen -G "$appdir/usr/lib/*pixbufloader-svg.so" >/dev/null; then
  echo "warning: no SVG pixbuf loader was deployed; symbolic icons will be missing." >&2
  echo "         install librsvg (librsvg2-common on Debian/Ubuntu) and build again." >&2
fi

appimage="$out/BatteryHarbor-$version-x86_64.AppImage"
rm -f "$appimage"

echo "packing $appimage"
APPIMAGE_EXTRACT_AND_RUN=1 ARCH=x86_64 VERSION="$version" \
  "$tools/appimagetool-x86_64.AppImage" --runtime-file "$tools/runtime-x86_64" \
  "$appdir" "$appimage"

echo "checking the packed AppImage"
APPIMAGE_EXTRACT_AND_RUN=1 "$appimage" batteryharbor --version

ls -lh "$appimage"
