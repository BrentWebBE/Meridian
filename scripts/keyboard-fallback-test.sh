#!/bin/sh
# Audit #26: a keyboard layout typo in config.toml must not stop the
# compositor. Starts a nested compositor with `layout = "zz-not-a-layout"`
# and checks that its Wayland socket appears and it keeps running.
#   scripts/keyboard-fallback-test.sh [COMPOSITOR_BINARY]
set -u
cd "$(dirname "$0")/.." || exit 1
comp_bin=${1:-target/release/meridian-comp}
out=$(mktemp -d /tmp/meridian-keyboard.XXXXXX)
mkdir -p "$out/config/meridian"
printf 'autostart = []\n[keyboard]\nlayout = "zz-not-a-layout"\n' > "$out/config/meridian/config.toml"
XDG_CONFIG_HOME="$out/config" "$comp_bin" --winit > "$out/comp.log" 2>&1 &
comp=$!
sleep 5
display=$(grep -o 'WAYLAND_DISPLAY=[a-z0-9-]*' "$out/comp.log" | head -1 | cut -d= -f2)
if kill -0 "$comp" 2>/dev/null && [ -n "$display" ] && [ -S "$XDG_RUNTIME_DIR/$display" ]; then
    kill "$comp"
    grep -o 'keyboard: could not load the configured keymap' "$out/comp.log" | head -1
    echo PASS
else
    wait "$comp"
    echo "compositor exit status: $?"
    tail -3 "$out/comp.log"
    echo "FAIL (log: $out/comp.log)"
    exit 1
fi
