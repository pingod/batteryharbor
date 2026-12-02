#!/bin/zsh
# Creates the ZIP the in-app updater expects. The resulting file's size and SHA-256
# go into the channel manifest's `download` object.
set -eu
app="${1:?usage: make_update_zip.sh <BatteryHarbor.app> <output.zip>}"
out="${2:?usage: make_update_zip.sh <BatteryHarbor.app> <output.zip>}"
[[ -d "$app" && ! -L "$app" ]] || { print -u2 "Not an app bundle: $app"; exit 1; }
ditto -c -k --sequesterRsrc --keepParent "$app" "$out"
shasum -a 256 "$out"
