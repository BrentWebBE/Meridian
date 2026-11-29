#!/bin/sh
# Lock and unlock 20 times in nested mode, then check that nothing leaked.
#   scripts/lock-cycle-test.sh [OUTPUT_DIR] [CYCLES]
# Needs `cargo build --release -p meridian-comp` and a debug build of
# meridian-lock (`cargo build -p meridian-lock`): only debug builds honour
# MERIDIAN_LOCK_TEST_UNLOCK_MS, which unlocks without a password.
#
# Measures the compositor's CPU (15 s idle) and memory before and after the
# cycles, and checks: every cycle locked and unlocked, the session ends
# unlocked, and no lock program is left running. Leave the window alone.
set -u
out=${1:-/tmp/meridian-lock-cycles}
cycles=${2:-20}
mkdir -p "$out/config/meridian" "$out/state"
cd "$(dirname "$0")/.." || exit 1
repo=$(pwd)
echo 'autostart = []' > "$out/config/meridian/config.toml"

# The compositor prefers the `meridian-lock` next to its own binary, so put
# the release compositor and the debug lock screen side by side.
mkdir -p "$out/bin"
cp "$repo/target/release/meridian-comp" "$repo/target/debug/meridian-lock" "$out/bin/"
MERIDIAN_LOCK_TEST_UNLOCK_MS=1500 XDG_CONFIG_HOME="$out/config" XDG_STATE_HOME="$out/state" \
    "$out/bin/meridian-comp" --winit alacritty > "$out/comp.log" 2>&1 &
comp=$!
sleep 8
display=$(grep -o 'WAYLAND_DISPLAY=[a-z0-9-]*' "$out/comp.log" | head -1 | cut -d= -f2)
sock="$XDG_RUNTIME_DIR/meridian-$display.sock"

sample() { # label: CPU over 15 s and memory of the compositor
    t0=$(awk '{ sub(/.*\) /, ""); print $12 + $13 }' "/proc/$comp/stat")
    sleep 15
    t1=$(awk '{ sub(/.*\) /, ""); print $12 + $13 }' "/proc/$comp/stat")
    pss=$(awk '/^Pss:/ { print $2 }' "/proc/$comp/smaps_rollup")
    fds=$(ls "/proc/$comp/fd" | wc -l)
    awk -v l="$1" -v t="$((t1 - t0))" -v p="$pss" -v f="$fds" \
        'BEGIN { printf "%-7s cpu %5.2f%%  pss %6.1f MB  open fds %d\n", l, t / 15, p / 1024, f }'
}

{
    sample before
    # Lock over IPC, wait for the published state to say locked and then
    # unlocked again (the debug lock screen unlocks itself after 1.5 s).
    python3 - "$sock" "$cycles" <<'EOF'
import json, socket, sys, time
sock, cycles = sys.argv[1], int(sys.argv[2])
s = socket.socket(socket.AF_UNIX); s.connect(sock); s.settimeout(10)
buf = b""
def wait_for(locked):
    global buf
    deadline = time.time() + 10
    while time.time() < deadline:
        while b"\n" in buf:
            line, buf = buf.split(b"\n", 1)
            try:
                if json.loads(line).get("locked") == locked:
                    return True
            except ValueError:
                pass
        try:
            buf += s.recv(65536)
        except socket.timeout:
            break
    return False
ok = 0
for i in range(cycles):
    s.sendall(b'{"action":"lock"}\n')
    if wait_for(True) and wait_for(False):
        ok += 1
    else:
        print(f"cycle {i + 1}: did not lock and unlock within 10 s")
    time.sleep(0.5)
print(f"cycles  {ok}/{cycles} locked and unlocked")
EOF
    sleep 3
    sample after
    left=$(pgrep -x meridian-lock | wc -l)
    echo "lock programs still running: $left"
} | tee "$out/summary.txt"
kill "$comp"
grep -E 'ERROR|panicked' "$out/comp.log" | head -5
