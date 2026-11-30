#!/bin/sh
# Issue #59: apps get dark or light from the mood through Terra's settings
# portal. Runs the real xdg-desktop-portal on a private D-Bus with our
# backend and a nested compositor; nothing is installed and your own
# settings and session are not touched.
#   scripts/portal-test.sh
# Needs release builds of meridian-comp and meridian-portal, and
# xdg-desktop-portal (+ -gtk) installed. Optionally takes a screenshot of
# GNOME Text Editor at Night to show the app really turned dark.
set -u
cd "$(dirname "$0")/.." || exit 1
if [ -z "${MERIDIAN_PORTAL_TEST_INNER:-}" ]; then
    MERIDIAN_PORTAL_TEST_INNER=1 exec dbus-run-session -- "$0" "$@"
fi
repo=$(pwd)
out=$(mktemp -d /tmp/meridian-portal.XXXXXX)
mkdir -p "$out/config/meridian" "$out/config/xdg-desktop-portal" "$out/portals"
write_config() { # MOOD
    printf 'autostart = []\n[appearance]\ntheme = "%s"\nfollow-time-of-day = false\n' "$1" > "$out/config/meridian/config.toml"
}
write_config night
cp packaging/portals/meridian-portals.conf "$out/config/xdg-desktop-portal/"
cp packaging/portals/meridian.portal /usr/share/xdg-desktop-portal/portals/gtk.portal "$out/portals/"
export XDG_CONFIG_HOME="$out/config" XDG_CURRENT_DESKTOP=Meridian XDG_DESKTOP_PORTAL_DIR="$out/portals" XDG_PICTURES_DIR="$out"

./target/release/meridian-comp --winit > "$out/comp.log" 2>&1 &
comp=$!
sleep 3
display=$(grep -o 'WAYLAND_DISPLAY=[a-z0-9-]*' "$out/comp.log" | head -1 | cut -d= -f2)
export WAYLAND_DISPLAY=$display MERIDIAN_SOCKET="$XDG_RUNTIME_DIR/meridian-$display.sock"
# On a real system D-Bus starts it on demand; here we start it ourselves.
"$repo/target/release/meridian-portal" > "$out/portal.log" 2>&1 &
backend=$!
sleep 1
/usr/lib/xdg-desktop-portal > "$out/xdp.log" 2>&1 &
xdp=$!
sleep 2

read_scheme() {
    gdbus call --session --dest org.freedesktop.portal.Desktop --object-path /org/freedesktop/portal/desktop \
        --method org.freedesktop.portal.Settings.ReadOne org.freedesktop.appearance color-scheme 2>&1
}
fails=0
check() { if eval "$2"; then echo "PASS $1"; else echo "FAIL $1"; fails=$((fails + 1)); fi; }

night=$(read_scheme)
check "Night: apps are told dark (1), got $night" 'echo "$night" | grep -q "uint32 1"'
accent=$(gdbus call --session --dest org.freedesktop.portal.Desktop --object-path /org/freedesktop/portal/desktop \
    --method org.freedesktop.portal.Settings.ReadOne org.freedesktop.appearance accent-color 2>&1)
check "the accent colour is published, got $accent" 'echo "$accent" | grep -q "("'

if [ -x /usr/bin/gnome-text-editor ]; then
    GTK_A11Y=none gnome-text-editor --standalone > /dev/null 2>&1 &
    editor=$!
    sleep 4
    printf '{"action":"screenshot"}\n' | socat -t1 - "UNIX-CONNECT:$MERIDIAN_SOCKET" > /dev/null
    sleep 1
fi

dbus-monitor --session "type='signal',interface='org.freedesktop.portal.Settings',member='SettingChanged'" > "$out/signals.txt" 2>&1 &
monitor=$!
sleep 1
write_config morning   # the compositor sees the file change and switches mood
sleep 2
morning=$(read_scheme)
check "Morning: apps are told light (2), got $morning" 'echo "$morning" | grep -q "uint32 2"'
check "the change was announced (SettingChanged color-scheme)" 'grep -q "color-scheme" "$out/signals.txt"'
if [ -n "${editor:-}" ]; then
    printf '{"action":"screenshot"}\n' | socat -t1 - "UNIX-CONNECT:$MERIDIAN_SOCKET" > /dev/null
    sleep 1
    kill "$editor" 2>/dev/null
fi

echo "backend: $(grep VmRSS "/proc/$backend/status" 2>/dev/null | tr -s ' \t' ' '), CPU ticks $(awk '{ print $14 + $15 }' "/proc/$backend/stat" 2>/dev/null)"
kill "$comp" 2>/dev/null
sleep 1
check "the backend ends with the session (compositor gone)" '! kill -0 "$backend" 2>/dev/null'
kill "$monitor" "$xdp" "$backend" 2>/dev/null
echo "screenshots (Night, then Morning): $(ls "$out"/Screenshots/meridian-*.png 2>/dev/null | tr '\n' ' ')"
[ "$fails" -eq 0 ] && echo "ALL PASS" || echo "$fails FAILED (logs: $out)"
exit "$fails"
