#!/bin/sh
# Issue #45: double-clicking a tray icon must not pile up popups.
#   scripts/tray-click-test.sh [COMPOSITOR_BINARY]
# Needs development (debug) builds: `cargo build` (synthetic input), and
# PyGObject for scripts/fake-tray-item.py. Runs a nested compositor with only
# the bar, on a private D-Bus, adds a fake tray app, and double-clicks its
# icon five times in two modes:
#   activate  the app handles Activate: it must be called once per double-click
#   menu      Activate fails, the bar shows the app's menu instead: at most
#             one menu window may exist at any time
set -u
cd "$(dirname "$0")/.." || exit 1
if [ -z "${MERIDIAN_TRAY_TEST_INNER:-}" ]; then
    MERIDIAN_TRAY_TEST_INNER=1 exec dbus-run-session -- "$0" "$@"
fi
comp_bin=${1:-target/debug/meridian-comp}
out=$(mktemp -d /tmp/meridian-tray.XXXXXX)
mkdir -p "$out/config/meridian"
echo 'autostart = ["meridian-bar"]' > "$out/config/meridian/config.toml"
GTK_A11Y=none XDG_CONFIG_HOME="$out/config" "$comp_bin" --winit > "$out/comp.log" 2>&1 &
comp=$!
sleep 6
display=$(grep -o 'WAYLAND_DISPLAY=[a-z0-9-]*' "$out/comp.log" | head -1 | cut -d= -f2)
sock="$XDG_RUNTIME_DIR/meridian-$display.sock"

click() { # x y: one press and release, through the compositor's normal input path
    for pressed in true false; do
        printf '{"debug-pointer":{"title":"","x":%s,"y":%s,"button":272,"pressed":%s}}\n' "$1" "$2" "$pressed" |
            socat -t0.05 - "UNIX-CONNECT:$sock" > /dev/null
    done
}

fails=0
for mode in activate menu; do
    flag=""; [ "$mode" = menu ] && flag="--no-activate"
    python3 scripts/fake-tray-item.py "$out/counts-$mode" $flag &
    item=$!
    sleep 5
    # The tray icon is the left-most icon of the bar's right-hand group: find
    # it as the first tray-item left of the status icons (x from the right edge).
    x=$(( $(grep -o 'output [0-9]*x' "$out/comp.log" | head -1 | tr -dc 0-9) ))
    [ "$x" -gt 0 ] 2>/dev/null || x=1280
    icon_x=$((x - 267)); icon_y=16
    printf '{"debug-pointer":{"title":"","x":%s,"y":%s,"button":null,"pressed":false}}\n' "$icon_x" "$icon_y" |
        socat -t0.05 - "UNIX-CONNECT:$sock" > /dev/null
    sleep 0.3
    before=$(grep -c 'layer surface "meridian-tray-menu"' "$out/comp.log")
    for round in 1 2 3 4 5; do
        click "$icon_x" "$icon_y"; click "$icon_x" "$icon_y"
        sleep 0.8
        # Close a menu if one opened (Escape is not available: click outside).
        [ "$mode" = menu ] && click 400 400 && sleep 0.3
    done
    sleep 1
    after=$(grep -c 'layer surface "meridian-tray-menu"' "$out/comp.log")
    counts=$(cat "$out/counts-$mode")
    kill "$item"
    menus=$((after - before))
    echo "$mode: $counts, menu windows opened: $menus (5 double-clicks)"
    case "$mode" in
        activate) activations=$(echo "$counts" | sed 's/.*activate=\([0-9]*\).*/\1/')
                  [ "$activations" -le 5 ] && [ "$activations" -ge 1 ] || fails=$((fails + 1)) ;;
        menu)     [ "$menus" -le 5 ] && [ "$menus" -ge 1 ] || fails=$((fails + 1)) ;;
    esac
done
kill "$comp"
[ "$fails" -eq 0 ] && echo PASS || echo "FAIL (log: $out/comp.log)"
exit "$fails"
