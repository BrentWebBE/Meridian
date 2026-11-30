#!/bin/sh
# Issue #57: XDG autostart starts exactly the entries it should.
#   scripts/autostart-test.sh
# Needs a development build (`cargo build -p meridian-comp`): only those
# honour MERIDIAN_TEST_XDG_AUTOSTART, which turns autostart on in nested
# mode (a real session does it by itself). Uses fixture folders for the
# user's and the system's autostart folders; nothing of yours is read.
set -u
cd "$(dirname "$0")/.." || exit 1
out=$(mktemp -d /tmp/meridian-autostart.XXXXXX)
user="$out/config/autostart"; system="$out/xdg/autostart"
mkdir -p "$user" "$system" "$out/config/meridian"
cat > "$out/config/meridian/config.toml" <<EOF
autostart = []
[session]
xdg-autostart-skip = ["skipped.desktop"]
EOF

entry() { # FOLDER NAME EXTRA-LINES
    printf '[Desktop Entry]\nType=Application\nName=%s\nExec=sh -c "touch %s/started-%s"\n%b' \
        "$2" "$out" "$2" "${3:-}" > "$1/$2.desktop"
}
entry "$system" plain
entry "$system" meridian-only 'OnlyShowIn=GNOME;Meridian;\n'
entry "$system" gnome-only 'OnlyShowIn=GNOME;\n'
entry "$system" not-here 'NotShowIn=Meridian;\n'
entry "$system" hidden 'Hidden=true\n'
entry "$system" disabled 'X-GNOME-Autostart-enabled=false\n'
entry "$system" tryexec 'TryExec=/nonexistent/program\n'
entry "$system" skipped
entry "$system" overridden
entry "$user" overridden 'Hidden=true\n'
entry "$user" users-own

MERIDIAN_TEST_XDG_AUTOSTART=1 XDG_CONFIG_HOME="$out/config" XDG_CONFIG_DIRS="$out/xdg" \
    ./target/debug/meridian-comp --winit > "$out/comp.log" 2>&1 &
comp=$!
sleep 5
kill "$comp"

started=$(ls "$out" | sed -n 's/^started-//p' | sort | tr '\n' ' ')
expected="meridian-only plain users-own "
echo "started:  $started"
echo "expected: $expected"
[ "$started" = "$expected" ] || { echo "FAIL (log: $out/comp.log)"; exit 1; }

# Nested without the test switch: your autostart apps must not open inside
# a test window.
rm -f "$out"/started-*
XDG_CONFIG_HOME="$out/config" XDG_CONFIG_DIRS="$out/xdg" ./target/debug/meridian-comp --winit > "$out/comp2.log" 2>&1 &
comp=$!
sleep 5
kill "$comp"
if ls "$out"/started-* > /dev/null 2>&1; then echo "FAIL: nested mode started autostart apps"; exit 1; fi
echo "nested without the switch: nothing started"
echo PASS
