#!/bin/sh
# Frame time and CPU while a window is dragged, plus idle before it
# (audit #36, plan item P). Nested, release build with synthetic input.
#   scripts/drag-bench.sh [OUTPUT_DIR]
# Builds `meridian-comp --features synthetic-input` into target/bench (never
# packaged) and needs `cargo build --release -p meridian-testclient`.
# Keep the nested window visible and do not touch it: a hidden window draws
# nothing, and your own input would mix into the numbers.
#
# Steps: 15 s idle with one window, then 10 s dragging it in a circle by its
# title bar at 120 motion events per second. Prints idle and drag numbers
# from the compositor's statistics (MERIDIAN_STATS) and /proc.
set -u
cd "$(dirname "$0")/.." || exit 1
out=${1:-$(mktemp -d /tmp/meridian-drag.XXXXXX)}
mkdir -p "$out/config/meridian"
echo 'autostart = []' > "$out/config/meridian/config.toml"
cargo build --release -q -p meridian-comp --features synthetic-input --target-dir target/bench || exit 1
comp_bin=target/bench/release/meridian-comp

MERIDIAN_STATS="$out/stats.csv" XDG_CONFIG_HOME="$out/config" XDG_PICTURES_DIR="$out" "$comp_bin" --winit > "$out/comp.log" 2>&1 &
comp=$!
sleep 3
display=$(grep -o 'WAYLAND_DISPLAY=[a-z0-9-]*' "$out/comp.log" | head -1 | cut -d= -f2)
WAYLAND_DISPLAY=$display ./target/release/meridian-testclient hold drag-bench 40 > /dev/null 2>&1 &
client=$!
sleep 3

echo "idle 15 s..."
idle_cpu=$(scripts/cpu-sample.sh 15 meridian-comp | awk '{ print $5 }' | head -1)
mark_idle_end=$(awk -F, 'END { print $1 }' "$out/stats.csv")

echo "dragging 10 s..."
scripts/cpu-sample.sh 10 meridian-comp > "$out/drag-cpu.txt" &
sampler=$!
python3 - "$XDG_RUNTIME_DIR/meridian-$display.sock" <<'EOF'
import json, math, socket, sys, time
sock = socket.socket(socket.AF_UNIX)
sock.connect(sys.argv[1])
def send(x, y, button=None, pressed=False):
    msg = {"debug-pointer": {"title": "drag-bench", "x": x, "y": y, "button": button, "pressed": pressed}}
    sock.sendall((json.dumps(msg) + "\n").encode())
BTN_LEFT = 0x110
grab = (80, -21)          # a point on the title bar, relative to the window
send(*grab); time.sleep(0.1)
send(*grab, BTN_LEFT, True); time.sleep(0.05)
radius, hz, seconds = 150, 120, 10
prev = (radius, 0.0)
start = time.monotonic()
for i in range(1, hz * seconds + 1):
    angle = 2 * math.pi * i / (hz * 2)          # one turn every 2 s
    cur = (radius * math.cos(angle), radius * math.sin(angle))
    # The window follows the pointer, so window-relative positions are the
    # grab point plus this step's movement.
    send(round(grab[0] + cur[0] - prev[0]), round(grab[1] + cur[1] - prev[1]))
    prev = cur
    if i == hz // 2:
        # A quarter turn in: the window should be 150 px left and lower than
        # at the start. The screenshot shows whether it really moved.
        sock.sendall(b'{"action":"screenshot"}\n')
    time.sleep(max(0, start + i / hz - time.monotonic()))
send(*grab, BTN_LEFT, False)
EOF
wait "$sampler"
mark_drag_end=$(awk -F, 'END { print $1 }' "$out/stats.csv")
kill "$client" "$comp" 2>/dev/null
sleep 1

python3 - "$out/stats.csv" "$mark_idle_end" "$mark_drag_end" "$idle_cpu" "$(awk '{ print $5 }' "$out/drag-cpu.txt" | head -1)" <<'EOF' | tee "$out/summary.txt"
import csv, sys
rows = list(csv.DictReader(open(sys.argv[1])))
idle_end, drag_end = float(sys.argv[2] or 0), float(sys.argv[3] or 0)
idle = [r for r in rows if 3 <= float(r["seconds"]) <= idle_end and "input" not in r["reasons"]]
drag = [r for r in rows if idle_end < float(r["seconds"]) <= drag_end and int(r["redraws"]) > 20]
def avg(rs, k): return sum(float(r[k]) for r in rs) / len(rs) if rs else float("nan")
def mx(rs, k): return max((float(r[k]) for r in rs), default=float("nan"))
print(f"idle  ({len(idle)} s): {avg(idle, 'redraws'):.2f} redraws/s, cpu {sys.argv[4]} (/proc)")
print(f"drag  ({len(drag)} s): {avg(drag, 'redraws'):.0f} redraws/s, frame p50 {avg(drag, 'frame_p50_ms'):.2f} ms, "
      f"p95 {avg(drag, 'frame_p95_ms'):.2f} ms, max {mx(drag, 'frame_max_ms'):.2f} ms, cpu {sys.argv[5]} (/proc)")
if not drag:
    print("no drag seconds found: was the nested window visible, and did the drag reach the title bar?")
EOF
echo "details: $out"
