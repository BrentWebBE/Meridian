#!/bin/sh
# Audit #22: when the lock program cannot start, the session must stay
# locked (blank, with a hint) instead of showing the desktop again.
#   scripts/lock-fail-closed-test.sh [COMPOSITOR_BINARY]
# Runs a nested compositor from a copy in a temporary folder, with no
# `meridian-lock` next to it and an empty PATH, asks it to lock, and checks
# after 12 s that it still reports itself locked. A screenshot of the blank
# screen (with the hint) is left in the output folder.
set -u
cd "$(dirname "$0")/.." || exit 1
comp_src=${1:-target/release/meridian-comp}
out=$(mktemp -d /tmp/meridian-fail-closed.XXXXXX)
mkdir -p "$out/bin" "$out/config/meridian" "$out/pictures"
cp "$comp_src" "$out/bin/meridian-comp"
echo 'autostart = []' > "$out/config/meridian/config.toml"

PATH=/nonexistent XDG_CONFIG_HOME="$out/config" XDG_PICTURES_DIR="$out/pictures" \
    "$out/bin/meridian-comp" --winit > "$out/comp.log" 2>&1 &
comp=$!
sleep 3
display=$(grep -o 'WAYLAND_DISPLAY=[a-z0-9-]*' "$out/comp.log" | head -1 | cut -d= -f2)
sock="$XDG_RUNTIME_DIR/meridian-$display.sock"

ipc() { printf '%s\n' "$1" | timeout 2 socat -t1 - "UNIX-CONNECT:$sock" 2>/dev/null; }
state() { timeout 2 socat -u "UNIX-CONNECT:$sock" - 2>/dev/null | head -1; }

ipc '{"action":"lock"}' > /dev/null
sleep 12
ipc '{"action":"screenshot"}' > /dev/null
sleep 1
locked=$(state | grep -o '"locked":[a-z]*')
kill "$comp"
failures=$(grep -c 'the lock screen is not running' "$out/comp.log")

echo "state after 12 s: $locked; restart attempts logged: $failures"
echo "screenshot: $(ls "$out"/pictures/Screenshots/*.png 2>/dev/null | head -1)"
if [ "$locked" = '"locked":true' ] && [ "$failures" -ge 1 ]; then
    echo PASS
else
    echo "FAIL (log: $out/comp.log)"
    exit 1
fi
