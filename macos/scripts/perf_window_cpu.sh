#!/bin/bash
# P2 regression check for issue #4: idle CPU of the main window.
#
# Usage:
#   scripts/perf_window_cpu.sh [path/to/BatteryHarbor.app]
#
# Defaults to build.noindex/BatteryHarbor.app (the developer build from package-swift.sh).
# The app is launched with -hasLaunched 1 so it does not hit the first-install auto-open path;
# --show-window then opens exactly one main window.
#
# Environment:
#   BH_PERF_CPU_THRESHOLD   visible-window CPU limit in percent (default 8)
#   BH_PERF_SAMPLE_SECONDS  measurement window in seconds (default 6)
#
# A GUI login session is required. This is intentionally a local/release-check script, not a
# GitHub Actions hard gate: macOS runners do not provide a stable WindowServer/focus setup.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
app="${1:-$root/build.noindex/BatteryHarbor.app}"
threshold="${BH_PERF_CPU_THRESHOLD:-8}"
sample_seconds="${BH_PERF_SAMPLE_SECONDS:-6}"

if [[ ! -d "$app" ]]; then
    echo "找不到应用包：$app" >&2
    echo "用法：$0 [path/to/BatteryHarbor.app]" >&2
    exit 2
fi
app="${app%/}"
bin="$app/Contents/MacOS/BatteryHarbor"
if [[ ! -x "$bin" ]]; then
    echo "应用包内没有可执行文件：$bin" >&2
    exit 2
fi

bundle_id="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$app/Contents/Info.plist" 2>/dev/null || true)"

pid=""
cleanup() {
    if [[ -n "$pid" ]] && kill -0 "$pid" 2>/dev/null; then
        kill "$pid" 2>/dev/null || true
    fi
}
trap cleanup EXIT

# Launch a fresh instance so a developer's already-running copy does not contaminate the
# measurement. `open -n` gives us a new process even when the app is registered.
existing="$(pgrep -f "$bin" || true)"
open -n "$app" --args -hasLaunched 1 --show-window --section overview >/dev/null 2>&1
for _ in $(seq 1 50); do
    candidate="$(pgrep -n -f "$bin" || true)"
    if [[ -n "$candidate" ]] && ! grep -qx "$candidate" <<<"$existing"; then
        pid="$candidate"
        break
    fi
    sleep 0.2
done
if [[ -z "$pid" ]]; then
    echo "应用没有启动或没有产生新进程" >&2
    exit 2
fi

# Give SwiftUI one layout pass, then bring the app to the front. On some macOS versions a
# background app throttles animations; the point of the check is the foreground cost.
sleep 3
if [[ -n "$bundle_id" ]]; then
    osascript -e "tell application id \"$bundle_id\" to activate" >/dev/null 2>&1 || true
fi

read_cpu_seconds() {
    ps -p "$1" -o time= | awk -F: '
        NF == 3 { printf "%.2f\n", $1 * 3600 + $2 * 60 + $3; next }
        NF == 2 { printf "%.2f\n", $1 * 60 + $2 }
    '
}

cpu_start="$(read_cpu_seconds "$pid")"
rss="$(ps -p "$pid" -o rss= | awk '{ printf "%.1f", $1 / 1024 }')"
sleep "$sample_seconds"
cpu_end="$(read_cpu_seconds "$pid")"
if [[ -z "$cpu_start" || -z "$cpu_end" ]]; then
    echo "进程在测量期间退出" >&2
    exit 2
fi
cpu="$(awk -v a="$cpu_start" -v b="$cpu_end" -v s="$sample_seconds" 'BEGIN { printf "%.1f", (b - a) / s * 100 }')"

echo "visible-window CPU: ${cpu}% over ${sample_seconds}s (threshold ${threshold}%; RSS ${rss} MB)"
if ! awk -v value="$cpu" -v limit="$threshold" 'BEGIN { exit !(value <= limit) }'; then
    echo "FAIL: 主窗口空闲 CPU 超过阈值；检查是否又出现 SwiftUI repeatForever 或高帧率重绘。" >&2
    exit 1
fi

# Optional hidden-window check. If Accessibility is unavailable the script still validates
# the foreground regression; it only prints SKIP for this part.
if osascript -e "tell application \"System Events\" to tell (first process whose unix id is $pid) to set value of attribute \"AXMinimized\" of window 1 to true" >/dev/null 2>&1; then
    sleep 1
    hidden_start="$(read_cpu_seconds "$pid")"
    sleep 3
    hidden_end="$(read_cpu_seconds "$pid")"
    hidden_cpu="$(awk -v a="$hidden_start" -v b="$hidden_end" 'BEGIN { printf "%.1f", (b - a) / 3 * 100 }')"
    echo "hidden-window CPU: ${hidden_cpu}% over 3s"
    if ! awk -v value="$hidden_cpu" -v limit="2" 'BEGIN { exit !(value <= limit) }'; then
        echo "FAIL: 主窗口最小化后仍有明显 CPU 占用；检查 HarborWindowActivity 是否还生效。" >&2
        exit 1
    fi
else
    echo "SKIP hidden-window check (需要辅助功能权限来最小化窗口)"
fi

echo "PASS: issue #4 性能回归检查通过"
