#!/bin/sh
# Issue #61: notification list and Focus, end to end. Nested, on a private
# D-Bus (your own notifications and config are not touched), with the bar
# and meridian-notify. Needs development builds (`cargo build`): the bell is
# opened with synthetic clicks.
#   scripts/notifications-test.sh
set -u
cd "$(dirname "$0")/.." || exit 1
if [ -z "${MERIDIAN_NOTIFY_TEST_INNER:-}" ]; then
    MERIDIAN_NOTIFY_TEST_INNER=1 exec dbus-run-session -- "$0" "$@"
fi
out=$(mktemp -d /tmp/meridian-notifications.XXXXXX)
mkdir -p "$out/config/meridian"
printf 'autostart = ["meridian-bar", "meridian-notify"]\n' > "$out/config/meridian/config.toml"
export XDG_CONFIG_HOME="$out/config" XDG_PICTURES_DIR="$out" GTK_A11Y=none

./target/debug/meridian-comp --winit > "$out/comp.log" 2>&1 &
comp=$!
sleep 7
display=$(grep -o 'WAYLAND_DISPLAY=[a-z0-9-]*' "$out/comp.log" | head -1 | cut -d= -f2)
sock="$XDG_RUNTIME_DIR/meridian-$display.sock"
send() { printf '%s\n' "$1" | socat -t0.2 - "UNIX-CONNECT:$sock" > /dev/null; }
shot() { send '{"action":"screenshot"}'; sleep 0.8; }
notify() { gdbus call --session --dest org.freedesktop.Notifications --object-path /org/meridian/Notifications \
    --method "org.meridian.Notifications.$1" "${2:-}" 2>&1; }
# gdbus prints the type only on the first list element, so look for summaries.
in_history() { notify GetHistory | grep -q "'$1'"; }
popups() { grep -c 'layer surface "meridian-notify"' "$out/comp.log"; }

fails=0
check() { if eval "$2"; then echo "PASS $1"; else echo "FAIL $1"; fails=$((fails + 1)); fi; }

before=$(popups)
notify-send -a Mail "First" "a normal notification"
sleep 1.5
check "a normal notification pops up" '[ "$(popups)" -gt "$before" ]'
check "and is in the list" 'in_history First'

gdbus call --session --dest org.freedesktop.Notifications --object-path /org/meridian/Notifications \
    --method org.meridian.Notifications.SetFocus true > /dev/null
sleep 6   # let the first pop-up time out
check "Focus is saved in the config" 'grep -q "focus = true" "$out/config/meridian/config.toml"'
# shellcheck disable=SC2034  # read inside the eval'd conditions below
before=$(popups)
notify-send -a Mail "Second" "while Focus is on"
sleep 1.5
check "with Focus on, a normal one does not pop up" '[ "$(popups)" -eq "$before" ]'
check "but it is in the list, with the first one" 'in_history Second && in_history First'
notify-send -u critical -a Battery "Battery low" "a critical notification"
sleep 1.5
check "with Focus on, a critical one still pops up" '[ "$(popups)" -gt "$before" ]'
shot   # the critical pop-up

# Open the bell's panel (the bell is the last icon before the clock).
bell_x=${BELL_X:-1134}
send "{\"debug-pointer\":{\"title\":\"\",\"x\":$bell_x,\"y\":16,\"button\":null,\"pressed\":false}}"
sleep 0.3
send "{\"debug-pointer\":{\"title\":\"\",\"x\":$bell_x,\"y\":16,\"button\":272,\"pressed\":true}}"
send "{\"debug-pointer\":{\"title\":\"\",\"x\":$bell_x,\"y\":16,\"button\":272,\"pressed\":false}}"
sleep 1.5
shot   # the panel

kill "$comp" 2>/dev/null
echo "screenshots: $(ls "$out"/Screenshots/*.png 2>/dev/null | tr '\n' ' ')"
[ "$fails" -eq 0 ] && echo "ALL PASS" || echo "$fails FAILED (log: $out/comp.log)"
exit "$fails"
