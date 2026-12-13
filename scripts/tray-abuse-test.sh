#!/bin/sh
# Issue #27: the tray watcher must refuse bad registrations and cap items.
#   scripts/tray-abuse-test.sh [COMPOSITOR_BINARY]
# Needs `cargo build` and PyGObject. Runs a nested compositor with only the
# bar, on a private D-Bus, and runs scripts/tray-abuse-test.py against it.
# Leaves a screenshot in $out/shot.png: the left-most tray icon should be a
# red square (an icon found only in the item's own IconThemePath).
set -u
cd "$(dirname "$0")/.." || exit 1
if [ -z "${MERIDIAN_TRAY_TEST_INNER:-}" ]; then
    MERIDIAN_TRAY_TEST_INNER=1 exec dbus-run-session -- "$0" "$@"
fi
comp_bin=${1:-target/debug/meridian-comp}
out=$(mktemp -d /tmp/meridian-tray-abuse.XXXXXX)
mkdir -p "$out/config/meridian" "$out/icons" "$out/pictures"
echo 'autostart = ["meridian-bar"]' > "$out/config/meridian/config.toml"
# A 16x16 red PNG, named like no icon in any system theme.
python3 -c 'import gi; gi.require_version("GdkPixbuf","2.0"); from gi.repository import GdkPixbuf as P
p=P.Pixbuf.new(P.Colorspace.RGB,True,8,16,16); p.fill(0xff0000ff); p.savev(__import__("sys").argv[1],"png",[],[])' \
    "$out/icons/meridian-own-test-icon.png"
GTK_A11Y=none XDG_PICTURES_DIR="$out/pictures" XDG_CONFIG_HOME="$out/config" "$comp_bin" --winit > "$out/comp.log" 2>&1 &
comp=$!
sleep 6
display=$(grep -o 'WAYLAND_DISPLAY=[a-z0-9-]*' "$out/comp.log" | head -1 | cut -d= -f2)
sock="$XDG_RUNTIME_DIR/meridian-$display.sock"
bar=$(pgrep -n -x meridian-bar)

python3 scripts/tray-abuse-test.py "$out/icons" > "$out/result" 2>&1 &
client=$!
sleep 12
echo '{"action":"screenshot"}' | socat -t1 - "UNIX-CONNECT:$sock" > /dev/null
sleep 2
cat "$out/result"
fails=0
grep -q '^invalid name: refused' "$out/result" || fails=$((fails + 1))
items=$(sed -n 's/.*items now \([0-9]*\).*/\1/p' "$out/result")
[ -n "$items" ] && [ "$items" -le 64 ] || fails=$((fails + 1))
kill -0 "$bar" 2>/dev/null && echo "bar still running" || { echo "bar DIED"; fails=$((fails + 1)); }
echo "rss of the bar: $(awk '/VmRSS/{print $2" kB"}' /proc/"$bar"/status 2>/dev/null)"
kill "$client" "$comp" 2>/dev/null
echo "screenshot: $(ls "$out"/pictures/Screenshots/*.png "$out"/pictures/*.png 2>/dev/null | head -1)"
[ "$fails" -eq 0 ] && echo PASS || echo "FAIL (log: $out/comp.log)"
exit "$fails"
