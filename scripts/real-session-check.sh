#!/bin/sh
# Audit #25: checks a real Terra session (logged in through the login
# manager or `meridian-session` on a text console), not the nested window.
#   scripts/real-session-check.sh            automatic checks only
#   scripts/real-session-check.sh --all      also the ones that need you
#                                            (unlock, sleep), asked one by one
# Run it from a terminal INSIDE the Terra session. Prints PASS / FAIL / SKIP
# per item and writes a report to ~/meridian-real-session-report.txt with
# your home folder replaced by "~" so it can be shared.
set -u
cd "$(dirname "$0")/.." || exit 1
report="$HOME/meridian-real-session-report.txt"
interactive=no; [ "${1:-}" = "--all" ] && interactive=yes
fails=0
out() { printf '%s\n' "$1" | sed "s#$HOME#~#g" | tee -a "$report"; }
pass() { out "  PASS  $1"; }
fail() { out "  FAIL  $1"; fails=$((fails + 1)); }
skip() { out "  SKIP  $1"; }
ask() { [ "$interactive" = yes ] && { printf '%s [y/N] ' "$1"; read -r reply; [ "$reply" = y ]; }; }
sock=${MERIDIAN_SOCKET:-}
state() { timeout 2 socat -u "UNIX-CONNECT:$sock" - 2>/dev/null | head -1; }
ipc() { printf '%s\n' "$1" | timeout 2 socat -t1 - "UNIX-CONNECT:$sock" > /dev/null 2>&1; }
log="${XDG_STATE_HOME:-$HOME/.local/state}/meridian/session.log"

: > "$report"
out "Terra real-session check, $(date -Iseconds), $(pacman -Q meridian-git 2>/dev/null || echo 'built from source')"
out "kernel $(uname -r)"

out ""; out "Session"
if [ "${XDG_CURRENT_DESKTOP:-}" = Meridian ]; then
    pass "inside a Terra session"
else
    # Stop here: the checks below kill and lock things, which must never
    # happen to another desktop.
    fail "not inside a Terra session (XDG_CURRENT_DESKTOP=${XDG_CURRENT_DESKTOP:-unset}); run this from a terminal in Terra"
    exit 1
fi
command -v socat > /dev/null || { fail "socat is missing (pacman -S socat); the IPC checks need it"; }
if [ -n "$sock" ] && state | grep -q '"nested":false'; then pass "compositor answers on its IPC socket, real (not nested) session"
else fail "no answer from the compositor IPC socket, or it runs nested"; fi
if terra-doctor > /tmp/terra-doctor.$$ 2>&1; then pass "terra-doctor: no FAILs"
else fail "terra-doctor reports $? FAIL(s):"; grep FAIL -A1 /tmp/terra-doctor.$$ | sed 's/^/        /' | while read -r line; do out "$line"; done; fi
rm -f /tmp/terra-doctor.$$
env=$(systemctl --user show-environment 2>/dev/null)
echo "$env" | grep -q "^WAYLAND_DISPLAY=" && echo "$env" | grep -q "^MERIDIAN_SOCKET=" &&
    pass "systemd knows WAYLAND_DISPLAY and MERIDIAN_SOCKET" || fail "systemd user environment lacks WAYLAND_DISPLAY or MERIDIAN_SOCKET"

out ""; out "Shell programs are restarted after a crash"
if systemctl --user is-active --quiet meridian-bar.service; then
    pkill -9 -x meridian-bar; sleep 3
    systemctl --user is-active --quiet meridian-bar.service && pass "meridian-bar came back after kill -9" || fail "meridian-bar did not come back"
else skip "meridian-bar.service is not active (session started without systemd?)"; fi

out ""; out "Idle"
idle=$(scripts/cpu-sample.sh 30 meridian-comp | awk '{ print $5 }' | tr -d '%' | head -1)
out "  compositor CPU over 30 s idle: ${idle:-?}% (do not touch anything)"
[ -n "$idle" ] && awk -v c="$idle" 'BEGIN { exit !(c < 1.0) }' && pass "idle CPU below 1%" || fail "idle CPU ${idle:-unknown}% (expected near 0)"

out ""; out "Monitors and GPUs"
for card in /sys/class/drm/card*-*; do
    [ -e "$card/status" ] || continue
    out "  $(basename "$card"): $(cat "$card/status")"
done
out "  render devices: $(ls /dev/dri 2>/dev/null | tr '\n' ' ')"
out "  MERIDIAN_DRM_DEVICE=${MERIDIAN_DRM_DEVICE:-unset}"

out ""; out "Lock (the lock screen will appear: unlock it with your password)"
if ask "Lock now and test unlocking with your real password?"; then
    loginctl lock-session; sleep 2
    state | grep -q '"locked":true' && pass "loginctl lock-session locks" || fail "loginctl lock-session did not lock"
    [ "$(loginctl show-session "${XDG_SESSION_ID:-}" -p LockedHint --value 2>/dev/null)" = yes ] && pass "logind LockedHint=yes" || fail "logind LockedHint is not yes"
    # Lock screen crash while locked: must stay locked and come back.
    pkill -9 -x meridian-lock; sleep 4
    state | grep -q '"locked":true' && pass "still locked after the lock screen was killed" || fail "UNLOCKED after the lock screen was killed"
    pgrep -x meridian-lock > /dev/null && pass "the lock screen came back" || fail "the lock screen did not come back"
    printf 'Unlock with your password now, then press Enter here... '; read -r _
    state | grep -q '"locked":false' && pass "unlocking with the real password works" || fail "still locked after you unlocked"
else skip "lock and unlock (run with --all)"; fi

out ""; out "Sleep"
if ask "Suspend now? Wake the computer after a few seconds; the lock screen must show at once."; then
    before=$(wc -l < "$log" 2>/dev/null || echo 0)
    systemctl suspend; sleep 8
    printf 'Unlock, then press Enter here... '; read -r _
    tail -n +"$((before + 1))" "$log" | grep -q "going to sleep" && pass "the log says the system went to sleep" || fail "no 'going to sleep' in the session log"
    tail -n +"$((before + 1))" "$log" | grep -q "session locked" && pass "the session locked before sleeping" || fail "no 'session locked' around the sleep"
    tail -n +"$((before + 1))" "$log" | grep -q "woke up" && pass "the log says the system woke up" || fail "no 'woke up' in the session log"
else skip "sleep and wake (run with --all)"; fi

out ""; out "Last 20 lines of the session log"
tail -n 20 "$log" 2>/dev/null | sed 's/\x1b\[[0-9;]*m//g' | while read -r line; do out "  $line"; done

out ""; out "$fails FAIL(s). Report: $report"
exit "$fails"
