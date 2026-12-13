#!/bin/sh
# Issue #28: bad notifications must not stall or bloat meridian-notify.
#   scripts/notify-abuse-test.sh [COMPOSITOR_BINARY]
# Needs `cargo build`, notify-send (libnotify) and python3. Runs a nested
# compositor with only the notification daemon, on a private D-Bus, and sends:
#   icons that are /dev/zero, a FIFO, and a PNG of 30000x30000 pixels
#   a 1 MB body and 100 actions
#   a replace of another app's notification
# then a normal notification with a 1 s timeout. It must expire (the GTK
# thread is not stuck), and the daemon's peak RSS may grow by at most 50 MB
# over its RSS after one ordinary notification (GTK's renderer starts with
# the first visible window and takes most of the memory in this process).
# Against a build from before the fix, the /dev/zero icon makes the daemon
# eat memory until it is killed: do not run it there on a small machine.
set -u
cd "$(dirname "$0")/.." || exit 1
if [ -z "${MERIDIAN_NOTIFY_TEST_INNER:-}" ]; then
    MERIDIAN_NOTIFY_TEST_INNER=1 exec dbus-run-session -- "$0" "$@"
fi
comp_bin=${1:-target/debug/meridian-comp}
out=$(mktemp -d /tmp/meridian-notify-abuse.XXXXXX)
mkdir -p "$out/config/meridian"
echo 'autostart = ["meridian-notify"]' > "$out/config/meridian/config.toml"
mkfifo "$out/fifo"
# A valid PNG of 30000 x 30000 black pixels: a few MB on disk, 3.6 GB decoded.
python3 - "$out/bomb.png" <<'PY'
import struct, sys, zlib
w = h = 30000
def chunk(kind, data):
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
z = zlib.compressobj(9)
row = b"\0" + b"\0" * (w * 4)
idat = b"".join(z.compress(row) for _ in range(h)) + z.flush()
with open(sys.argv[1], "wb") as f:
    f.write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0))
            + chunk(b"IDAT", idat) + chunk(b"IEND", b""))
PY
GTK_A11Y=none XDG_CONFIG_HOME="$out/config" "$comp_bin" --winit > "$out/comp.log" 2>&1 &
comp=$!
sleep 6
daemon=$(pgrep -n -x meridian-notify)
rss() { awk '/VmRSS/{print $2}' /proc/"$daemon"/status 2>/dev/null; }
echo "daemon RSS at start: $(rss) kB"
timeout 5 notify-send -t 500 first first; sleep 2
base=$(rss)
echo "daemon RSS after one ordinary notification: $base kB"

gdbus monitor --session --dest org.freedesktop.Notifications > "$out/signals" 2>&1 &
monitor=$!
fails=0
timeout 5 notify-send -i /dev/zero zero zero; echo "icon /dev/zero sent (exit $?)"
timeout 5 notify-send -i "$out/fifo" fifo fifo; echo "icon FIFO sent (exit $?)"
timeout 5 notify-send -i "$out/bomb.png" bomb bomb; echo "icon 30000x30000 PNG sent (exit $?)"
body=$(head -c 1000000 /dev/zero | tr '\0' 'x')
actions=$(seq 100 | sed 's/.*/-A a&=Action&/' | tr '\n' ' ')
# shellcheck disable=SC2086
timeout 5 notify-send $actions big "$body" > /dev/null & sleep 1
echo "1 MB body and 100 actions sent"

# Replacing: app "mail" keeps its connection open; "chat" tries to replace it.
python3 -c '
import gi, time; from gi.repository import Gio, GLib
c = Gio.bus_get_sync(Gio.BusType.SESSION)
r = c.call_sync("org.freedesktop.Notifications", "/org/freedesktop/Notifications", "org.freedesktop.Notifications",
    "Notify", GLib.Variant("(susssasa{sv}i)", ("mail", 0, "", "mail", "inbox", [], {}, 0)), None, 0, 2000, None)
print(r.unpack()[0], flush=True); time.sleep(30)' > "$out/mail-id" &
mailer=$!
sleep 1
mail_id=$(cat "$out/mail-id")
replaced=$(timeout 5 notify-send -p -a chat -r "$mail_id" spoof spoof)
echo "replace another app's notification $mail_id: got id $replaced"
[ "$replaced" != "$mail_id" ] || { echo "FAIL: replaced another app's notification"; fails=$((fails + 1)); }

start=$(date +%s%N)
ok_id=$(timeout 5 notify-send -p -t 1000 ok ok)
expired=no
for _ in $(seq 40); do
    if grep -q "NotificationClosed (uint32 $ok_id, uint32 1)" "$out/signals"; then expired=yes; break; fi
    sleep 0.1
done
ms=$(( ($(date +%s%N) - start) / 1000000 ))
echo "normal notification $ok_id expired: $expired (after $ms ms, timeout 1000 ms)"
[ "$expired" = yes ] || fails=$((fails + 1))
if kill -0 "$daemon" 2>/dev/null; then echo "daemon running"; else echo "daemon DIED"; fails=$((fails + 1)); fi
peak=$(awk '/VmHWM/{print $2}' /proc/"$daemon"/status 2>/dev/null)
echo "daemon RSS now: $(rss) kB, peak: $peak kB (growth $((peak - base)) kB)"
[ -n "$peak" ] && [ $((peak - base)) -lt 51200 ] || fails=$((fails + 1))
kill "$mailer" "$monitor" "$comp" 2>/dev/null
[ "$fails" -eq 0 ] && echo PASS || echo "FAIL (log: $out/comp.log)"
exit "$fails"
