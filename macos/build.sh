#!/bin/zsh
# Builds BatteryHarbor.app from the Swift package.
set -eu
project_dir="${0:A:h}"
exec "${project_dir}/package-swift.sh" "$@"