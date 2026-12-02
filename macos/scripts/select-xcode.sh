#!/bin/bash
# Select the newest installed Xcode matching a version spec and export DEVELOPER_DIR.
#   ./scripts/select-xcode.sh 26          # newest Xcode 26.x (or 26.y.z)
#   ./scripts/select-xcode.sh 26.2        # newest Xcode 26.2*
# On GitHub Actions the selection is written to $GITHUB_ENV; otherwise the
# developer directory path is printed to stdout for `export DEVELOPER_DIR=$(...)`.
# Fails fast with the list of installed Xcodes when the spec is not available:
# runner images replace patch releases without notice, so never hardcode an app path.
set -euo pipefail

want="${1:?用法: select-xcode.sh <major[.minor]>（例如 26 或 26.2）}"

best=""
bestv=""

version_of() {
  # $1 = /Applications/Xcode*.app — echo its version (from the name when possible).
  local app="$1" base v
  base="$(basename "$app" .app)"
  v="${base#Xcode}"
  v="${v#_}"
  v="${v# }"
  case "$v" in
    [0-9]*.[0-9]*|[0-9]*) printf '%s\n' "$v" ;;
    *)
      # 读完整个输出再取值：awk 里提前 exit 会关闭管道，让 xcodebuild 收到
    # SIGPIPE 并以 134（SIGABRT）退出，在 set -o pipefail 下会连带脚本失败。
    DEVELOPER_DIR="$app/Contents/Developer" \
        "$app/Contents/Developer/usr/bin/xcodebuild" -version 2>/dev/null \
        | awk '/^Xcode /{v=$2} END{if (v) print v}' || true
      ;;
  esac
}

for app in /Applications/Xcode*.app; do
  [ -d "$app" ] || continue
  # 跳过无版本号的别名（如 /Applications/Xcode.app）。它只是某个版本化 App 的符号
  # 链接，解析它要额外 fork xcodebuild；而 runner 镜像会不定期新增/替换这类别名，
  # 早退的管道还可能导致 xcodebuild 因 SIGPIPE/SIGABRT 让整个脚本以 134 退出。
  case "$(basename "$app" .app)" in
    Xcode) continue ;;
  esac
  v="$(version_of "$app" 2>/dev/null || true)"
  [ -n "$v" ] || continue
  case "$v" in
    "$want"|"$want".*) ;;
    *) continue ;;
  esac
  if [ -z "$bestv" ] || [ "$(printf '%s\n%s\n' "$bestv" "$v" | sort -V | tail -1)" = "$v" ]; then
    best="$app"
    bestv="$v"
  fi
done

if [ -z "$best" ]; then
  installed="$(ls -d /Applications/Xcode*.app 2>/dev/null | xargs -n1 basename | tr '\n' ' ')"
  if [ -n "${GITHUB_ACTIONS:-}" ]; then
    echo "::error title=Xcode ${want}.x 未找到::镜像 $(sw_vers -productVersion) 当前仅提供: ${installed:-（无）}。请对照 runner-images 镜像清单 (https://github.com/actions/runner-images) 调整 XCODE_SPEC，不要硬编码 .app 路径。"
  else
    echo "select-xcode.sh: 未找到匹配 ${want} 的 Xcode；已安装: ${installed:-（无）}" >&2
  fi
  exit 1
fi

dev="$best/Contents/Developer"
echo "Selected Xcode $bestv → $best (SDK $(xcrun --sdk macosx --show-sdk-version 2>/dev/null || echo '?'))" >&2
if [ -n "${GITHUB_ENV:-}" ]; then
  echo "DEVELOPER_DIR=$dev" >> "$GITHUB_ENV"
else
  # 可直接 export DEVELOPER_DIR=$(./scripts/select-xcode.sh 26)
  printf '%s\n' "$dev"
fi
