#!/bin/sh
# Compare compositors in nested mode: one terminal open, nothing moving.
#   scripts/bench-nested.sh OUT_DIR COMMAND...
# COMMAND starts the compositor as a window on the current desktop, with one
# alacritty window inside it. Config, state and cache folders point into
# OUT_DIR, so nothing under ~/.config is read or written.
#
# Measures the compositor process only (from /proc, independent of the
# compositor's own statistics):
#   - CPU over 60 s, 10 s after start
#   - context switches per second over the same 60 s: how often the process
#     wakes up, a stand-in for idle redraws that works for any compositor
#   - RSS and PSS at the end (PSS divides shared GPU and library pages
#     among their users, so it is the fairer memory figure)
# Leave the window alone while it runs: input counts as activity.
set -u
out=$1; shift
mkdir -p "$out/config" "$out/state" "$out/cache"

XDG_CONFIG_HOME="$out/config" XDG_STATE_HOME="$out/state" XDG_CACHE_HOME="$out/cache" \
    "$@" > "$out/log" 2>&1 &
pid=$!
sleep 10
if ! kill -0 "$pid" 2>/dev/null; then
    echo "compositor exited early, see $out/log"; exit 1
fi

ticks() { awk '{ sub(/.*\) /, ""); print $12 + $13 }' "/proc/$pid/stat"; }
switches() { awk '/ctxt_switches/ { n += $2 } END { print n }' "/proc/$pid/status"; }
t0=$(ticks); s0=$(switches)
sleep 60
t1=$(ticks); s1=$(switches)
rss=$(awk '/VmRSS/ { print $2 }' "/proc/$pid/status")
pss=$(awk '/^Pss:/ { print $2 }' "/proc/$pid/smaps_rollup")
kill "$pid"; wait "$pid" 2>/dev/null

# 100 clock ticks per second on Linux.
awk -v c="$1" -v t="$((t1 - t0))" -v s="$((s1 - s0))" -v r="$rss" -v p="$pss" 'BEGIN {
    printf "%-14s cpu %5.2f%%  wakeups %6.1f/s  rss %6.1f MB  pss %6.1f MB\n",
        c, t / 60, s / 60, r / 1024, p / 1024 }' | tee "$out/result.txt"
