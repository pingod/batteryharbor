#!/bin/zsh
# Builds the Swift package and assembles BatteryHarbor.app.
#   ./package-swift.sh [output-dir]        -> build.noindex/BatteryHarbor.app
#   RELEASE=1 ./package-swift.sh release   -> verified ad hoc candidate directory
# Only the candidate mode packs a DMG. It is not a notarized or public release.
set -eu
project_dir="${0:A:h}"

# RELEASE=1 builds candidates, and a candidate is published as-is. It may be signed ad hoc
# (the default, and what CI does) or with a self-signed certificate: a certificate keeps the
# designated requirement stable across builds, so the Input Monitoring grant survives an
# update. Apple-issued identities are refused on purpose -- shipping one without
# notarization is worse than ad hoc, and this path does not notarize.
release_identity="${RELEASE_SIGN_IDENTITY:--}"
if [[ "${RELEASE:-0}" == 1 && "${CODE_SIGN_IDENTITY:--}" != '-' ]]; then
  print -u2 'RELEASE=1 signs with RELEASE_SIGN_IDENTITY (ad hoc by default); use CODE_SIGN_IDENTITY for local builds.'
  exit 1
fi
case "${release_identity}" in
  "Developer ID Application"*|"Apple Development"*)
    print -u2 'RELEASE_SIGN_IDENTITY must be a self-signed certificate; Apple-issued identities need notarization.'
    exit 1
    ;;
esac

sdk_version=$(xcrun --sdk macosx --show-sdk-version) || {
  print -u2 'Cannot find the macOS SDK; select Xcode 26 or newer with xcode-select or DEVELOPER_DIR.'
  exit 1
}
sdk_major="${sdk_version%%.*}"
if [[ "${sdk_major}" != <-> ]] || (( sdk_major < 26 )); then
  print -u2 "The macOS 26 SDK or newer is required to build (found ${sdk_version}). The app still targets macOS 14+."
  exit 1
fi

if [[ "${RELEASE:-0}" == 1 ]]; then
  output_dir="${1:-${project_dir}/release.noindex}"
else
  output_dir="${1:-${project_dir}/build.noindex}"
fi
case "${output_dir}/" in
  *.noindex/*) ;;
  *) output_dir="${output_dir}.noindex" ;;
esac
mkdir -p "${output_dir}"
output_dir="${output_dir:A}"

# Keep SwiftPM's default sandbox outside environments that cannot nest it.
# Set this only when the enclosing environment already restricts the build.
swift_flags=()
if [[ "${SWIFTPM_DISABLE_SANDBOX:-0}" == "1" ]]; then
  swift_flags+=(--disable-sandbox)
fi

# Architectures. Developer builds stay native (fast); release candidates are universal so
# Intel Macs keep working for battery, Bluetooth and the menu bar (DDC display control is
# Apple Silicon only and says so in the UI). ARCHS overrides either mode, e.g.
#   ARCHS=arm64 ./package-swift.sh
arch_flags=()
for arch in ${=ARCHS:-$([[ "${RELEASE:-0}" == 1 ]] && print "arm64 x86_64" || uname -m)}; do
  arch_flags+=(--arch "${arch}")
done

print "→ swift build (unsigned release, ${arch_flags[*]:-native})"
( cd "${project_dir}" && swift build -c release --product BatteryHarbor "${arch_flags[@]}" "${swift_flags[@]}" )
# The bin path must be queried with the same flags: multi-arch output lives elsewhere and
# the location differs between SwiftPM versions.
binary="$( cd "${project_dir}" && swift build -c release "${arch_flags[@]}" --show-bin-path "${swift_flags[@]}" )/BatteryHarbor"

if [[ "${RELEASE:-0}" == 1 ]]; then
  # A single-arch candidate must never be published as a universal one. `lipo -archs`
  # lists slices in whatever order the objects were linked, so compare a sorted set --
  # "x86_64 arm64" is just as universal as "arm64 x86_64".
  built_archs="$(lipo -archs "${binary}" | tr ' ' '\n' | sort | tr '\n' ' ')"
  built_archs="${built_archs% }"
  if [[ "${built_archs}" != "arm64 x86_64" ]]; then
    print -u2 "Expected a universal (arm64 x86_64) binary, got: ${built_archs}"
    exit 1
  fi
fi

if [[ "${RELEASE:-0}" == 1 ]]; then
  # Never delete the normal build or another invocation's app when staging a candidate.
  candidate_app_dir=$(mktemp -d "${output_dir}/candidate-app.XXXXXX")
  cleanup_candidate_app() {
    if [[ "${candidate_app_dir}" == "${output_dir}"/candidate-app.* &&
          "${candidate_app_dir:A}" == "${candidate_app_dir}" &&
          -d "${candidate_app_dir}" && ! -L "${candidate_app_dir}" ]]; then
      rm -rf -- "${candidate_app_dir}"
    fi
  }
  candidate_helper_pid=''
  cancel_candidate() {
    if [[ -n "${candidate_helper_pid}" ]]; then
      kill -TERM "${candidate_helper_pid}" 2>/dev/null || true
      wait "${candidate_helper_pid}" || true
    fi
    exit "$1"
  }
  trap cleanup_candidate_app EXIT
  trap 'cancel_candidate 130' INT
  trap 'cancel_candidate 143' TERM
  bundle="${candidate_app_dir}/BatteryHarbor.app"
else
  bundle="${output_dir}/BatteryHarbor.app"
  if [[ -L "${bundle}" || ( -e "${bundle}" && ! -d "${bundle}" ) ]]; then
    print -u2 "Refusing to replace a non-directory or symlink: ${bundle}"
    exit 1
  fi
  rm -rf -- "${bundle}"
fi
mkdir -p "${bundle}/Contents/MacOS" "${bundle}/Contents/Resources"
cp "${binary}" "${bundle}/Contents/MacOS/BatteryHarbor"

# Keep the icon in the repository instead of depending on an installed copy.
icon_source="${project_dir}/Assets/AppIcon.icns"
[[ -f "${icon_source}" ]] && cp "${icon_source}" "${bundle}/Contents/Resources/AppIcon.icns"

# Menu bar template: a transparent glyph the system tints for either appearance.
menu_icon_source="${project_dir}/Assets/MenuBarIcon.png"
[[ -f "${menu_icon_source}" ]] && cp "${menu_icon_source}" "${bundle}/Contents/Resources/MenuBarIcon.png"

# Built-in wallpapers: four graded 2560×1707 HEICs plus their 640×400 gallery crops.
wallpapers="${project_dir}/Sources/BatteryHarbor/Resources/Wallpapers"
[[ -d "${wallpapers}" ]] && cp -R "${wallpapers}" "${bundle}/Contents/Resources/Wallpapers"

# Device category glyphs (Harbor Blue), one PNG per category.
device_icons="${project_dir}/Assets/DeviceIcons"
[[ -d "${device_icons}" ]] && cp -R "${device_icons}" "${bundle}/Contents/Resources/DeviceIcons"

python3 - "${bundle}/Contents/Info.plist" <<'PY'
import os, plistlib, sys
p = {
    # Keep in sync with Preferences.bundleIdentifier.
    'CFBundleIdentifier': 'io.github.caigg188.batteryharbor',
    'CFBundleName': 'BatteryHarbor',
    'CFBundleDisplayName': 'BatteryHarbor',
    'CFBundleExecutable': 'BatteryHarbor',
    'CFBundlePackageType': 'APPL',
    'CFBundleShortVersionString': os.environ.get('BATTERYHARBOR_VERSION', '0.9.3'),
    'CFBundleVersion': os.environ.get('BATTERYHARBOR_BUILD', '31'),
    'LSMinimumSystemVersion': '14.0',
    'LSUIElement': True,
    'CFBundleIconFile': 'AppIcon',
    'NSHighResolutionCapable': True,
    'NSBluetoothAlwaysUsageDescription': '读取已配对蓝牙键鼠的电量并显示在设备列表中。',
    'NSBluetoothPeripheralUsageDescription': '读取已配对蓝牙键鼠的电量并显示在设备列表中。',
    'NSHumanReadableCopyright': 'BatteryHarbor · local utility · swift',
}
with open(sys.argv[1], 'wb') as f:
    plistlib.dump(p, f)
PY

# TCC records Input Monitoring against the signature; a stable identity keeps the grant
# across rebuilds, so prefer the Apple Development certificate over ad-hoc.
signing_identity="${CODE_SIGN_IDENTITY:-}"
if [[ "${RELEASE:-0}" == 1 ]]; then
  signing_identity="${release_identity}"
elif [[ -z "${signing_identity}" ]]; then
  signing_identity=$(security find-identity -v -p codesigning 2>/dev/null | sed -n 's/.*"\(Apple Development: .*\)"/\1/p' | head -1)
fi
[[ -n "${signing_identity}" ]] || signing_identity="-"
print "Signing with: ${signing_identity}"
if [[ "${signing_identity}" == "-" && "${RELEASE:-0}" != 1 ]]; then
  print "Warning: ad-hoc signature — each build gets a new one, so an existing Input Monitoring grant will not apply to it."
  print "         Sign with a certificate instead: CODE_SIGN_IDENTITY=\"<name>\" ./build.sh (see docs/SIGNING.md)."
fi
# Name the keychain explicitly when a certificate is used: without it codesign can fail
# with errSecInternalComponent even though `security find-identity` lists the identity.
signing_args=(--sign "${signing_identity}")
if [[ "${signing_identity}" != '-' ]]; then
  signing_args+=(--keychain "${HOME}/Library/Keychains/login.keychain-db")
fi
codesign --force "${signing_args[@]}" --identifier io.github.caigg188.batteryharbor "${bundle}"
codesign --verify --strict --verbose=2 "${bundle}"

if [[ "${RELEASE:-0}" == 1 ]]; then
  candidate_args=(package "${bundle}"
    "--output-dir=${RELEASE_OUTPUT_DIR:-${project_dir}/release}"
    "--staging-dir=${output_dir}")
  if [[ "${signing_identity}" != '-' ]]; then
    candidate_args+=("--signing-identity=${signing_identity}")
  fi
  # Some hdiutil hosts require a specific scratch volume. Respect an explicit path
  # (or TMPDIR) and do not silently fall back to a different disk.
  image_scratch="${RELEASE_IMAGE_TMPDIR:-${TMPDIR:-}}"
  if [[ -n "${image_scratch}" ]]; then candidate_args+=("--image-temp-dir=${image_scratch}"); fi
  python3 "${project_dir}/scripts/release_candidate.py" "${candidate_args[@]}" &
  candidate_helper_pid=$!
  wait "${candidate_helper_pid}"
  candidate_helper_pid=''
else
  print "Built: ${bundle}"
  print "Install with: ditto --noextattr --norsrc '${bundle}' /Applications/BatteryHarbor.app && xattr -cr /Applications/BatteryHarbor.app"
fi
