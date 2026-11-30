#!/bin/sh
# Plan item 2: volume keys change the volume through the compositor's worker
# and the bar shows the level. Without touching your real audio: a fake
# `wpctl` on PATH records what it is asked and answers "Volume: 0.55".
#   scripts/osd-test.sh
# Needs release builds of meridian-comp and meridian-bar. Runs nested, with
# the bar, on a private D-Bus (so media keys find no player of yours).
set -u
cd "$(dirname "$0")/.." || exit 1
if [ -z "${MERIDIAN_OSD_TEST_INNER:-}" ]; then
    MERIDIAN_OSD_TEST_INNER=1 exec dbus-run-session -- "$0" "$@"
fi
out=$(mktemp -d /tmp/meridian-osd.XXXXXX)
mkdir -p "$out/bin" "$out/config/meridian"
echo 'autostart = ["meridian-bar"]' > "$out/config/meridian/config.toml"
cat > "$out/bin/wpctl" <<EOF
#!/bin/sh
echo "\$*" >> "$out/wpctl-calls"
case "\$1" in get-volume) echo "Volume: 0.55" ;; esac
EOF
chmod +x "$out/bin/wpctl"

PATH="$out/bin:$PATH" GTK_A11Y=none XDG_CONFIG_HOME="$out/config" XDG_PICTURES_DIR="$out" \
    ./target/release/meridian-comp --winit > "$out/comp.log" 2>&1 &
comp=$!
sleep 6
display=$(grep -o 'WAYLAND_DISPLAY=[a-z0-9-]*' "$out/comp.log" | head -1 | cut -d= -f2)
sock="$XDG_RUNTIME_DIR/meridian-$display.sock"
send() { printf '%s\n' "$1" | socat -t0.2 - "UNIX-CONNECT:$sock" > /dev/null; }
state() { timeout 2 socat -u "UNIX-CONNECT:$sock" - 2>/dev/null | head -1; }

fails=0
check() { if eval "$2"; then echo "PASS $1"; else echo "FAIL $1"; fails=$((fails + 1)); fi; }

send '{"action":"volume-up"}'
sleep 0.6
send '{"action":"screenshot"}'
sleep 0.5
check "volume-up asked wpctl for +5% with a 100% limit" 'grep -q "set-volume -l 1.0 @DEFAULT_AUDIO_SINK@ 5%+" "$out/wpctl-calls"'
check "the state carries the new level for the display" 'state | grep -q "\"osd\":{\"seq\":1,\"kind\":\"volume\",\"level\":0.55"'

sleep 2.5
send '{"action":"screenshot"}'
sleep 0.5
send '{"action":"lock"}'
sleep 1
send '{"action":"volume-mute"}'
sleep 0.6
check "the mute key works while locked" 'grep -q "set-mute @DEFAULT_AUDIO_SINK@ toggle" "$out/wpctl-calls"'
send '{"action":"media-play-pause"}'
sleep 0.6
check "play/pause with no player logs and does nothing" 'grep -q "no media player is running" "$out/comp.log"'

kill "$comp" 2>/dev/null
echo "screenshot with the display: $(ls "$out"/Screenshots/*.png 2>/dev/null | head -1)"
[ "$fails" -eq 0 ] && echo "ALL PASS" || echo "$fails FAILED (log: $out/comp.log)"
exit "$fails"
