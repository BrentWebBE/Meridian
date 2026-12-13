#!/bin/sh
# Protocol checks against a nested compositor (stabilization step 6).
#   scripts/protocol-check.sh [OUTPUT_DIR]
# Needs `cargo build --release -p meridian-comp -p meridian-testclient`.
# The window must stay visible: frames of a hidden window are never shown,
# so presentation-time cannot answer.
set -u
out=${1:-/tmp/meridian-protocol-check}
mkdir -p "$out/config/meridian"
cd "$(dirname "$0")/.." || exit 1
echo 'autostart = []' > "$out/config/meridian/config.toml"

XDG_CONFIG_HOME="$out/config" ./target/release/meridian-comp --winit > "$out/comp.log" 2>&1 &
comp=$!
sleep 3
display=$(grep -o 'WAYLAND_DISPLAY=[a-z0-9-]*' "$out/comp.log" | head -1 | cut -d= -f2)

fails=0
for check in security-context presentation fullscreen; do
    printf '== %s\n' "$check"
    WAYLAND_DISPLAY=$display timeout 30 ./target/release/meridian-testclient "$check" || fails=$((fails + 1))
done
printf '== globals\n'
WAYLAND_DISPLAY=$display wayland-info 2>/dev/null | grep -c "interface: '" | sed 's/^/advertised: /'

kill "$comp"
grep -E 'ERROR|panicked' "$out/comp.log" | head -5

# App menus and window snapping end to end: need synthetic input, which only development builds
# of the compositor accept (`cargo build -p meridian-comp`).
if [ -x target/debug/meridian-comp ]; then
    XDG_CONFIG_HOME="$out/config" ./target/debug/meridian-comp --winit > "$out/comp-debug.log" 2>&1 &
    comp=$!
    sleep 4
    display=$(grep -o 'WAYLAND_DISPLAY=[a-z0-9-]*' "$out/comp-debug.log" | head -1 | cut -d= -f2)
    printf '== menu\n'
    WAYLAND_DISPLAY=$display timeout 30 ./target/release/meridian-testclient menu || fails=$((fails + 1))
    printf '== snap\n'
    WAYLAND_DISPLAY=$display timeout 40 ./target/release/meridian-testclient snap || fails=$((fails + 1))
    kill "$comp"
else
    printf '== menu, snap\nSKIP: no debug build of meridian-comp\n'
fi
exit "$fails"
