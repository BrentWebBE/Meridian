#!/bin/sh
# Audit #23: packaging/session/meridian-session must not stop or change
# another graphical session of the same user. Runs the script with fake
# `systemctl` and `meridian-comp` commands that record what they were asked,
# so the real systemd user manager is never touched.
#   scripts/session-script-test.sh
set -u
cd "$(dirname "$0")/.." || exit 1
script=$(pwd)/packaging/session/meridian-session
work=$(mktemp -d /tmp/meridian-session-test.XXXXXX)
mkdir -p "$work/bin"

# Fake systemctl: answers from files in $work, records every call.
cat > "$work/bin/systemctl" <<'FAKE'
#!/bin/sh
echo "systemctl $*" >> "$FAKE_DIR/calls"
case "$*" in
    *"is-active --quiet graphical-session.target"*) [ -e "$FAKE_DIR/graphical-active" ] ;;
    *"is-active --quiet meridian-session.target"*) [ -e "$FAKE_DIR/meridian-active" ] ;;
    *show-environment*) cat "$FAKE_DIR/environment" 2>/dev/null ;;
    *) true ;;
esac
FAKE
cat > "$work/bin/meridian-comp" <<'FAKE'
#!/bin/sh
echo "meridian-comp $*" >> "$FAKE_DIR/calls"
# What another session does meanwhile, if the test says so.
[ -e "$FAKE_DIR/environment-after" ] && cp "$FAKE_DIR/environment-after" "$FAKE_DIR/environment"
exit 0
FAKE
chmod +x "$work/bin/systemctl" "$work/bin/meridian-comp"

fails=0
run_case() { # NAME SETUP-COMMANDS
    rm -f "$work"/calls "$work"/graphical-active "$work"/meridian-active "$work"/environment "$work"/environment-after
    eval "$2"
    FAKE_DIR=$work PATH="$work/bin:/usr/bin:/bin" XDG_STATE_HOME="$work/state" sh "$script" > /dev/null 2>&1
    calls=$(cat "$work/calls")
}
check() { # NAME CONDITION-DESCRIPTION PATTERN-MUST(1)/MUSTNOT(0)
    if printf '%s\n' "$calls" | grep -q -- "$3"; then found=1; else found=0; fi
    if [ "$found" = "$4" ]; then echo "PASS $1: $2"; else echo "FAIL $1: $2"; fails=$((fails + 1)); fi
}

run_case "other session" "touch $work/graphical-active; echo XDG_CURRENT_DESKTOP=GNOME > $work/environment"
check "other session" "compositor runs without --session" "meridian-comp --session" 0
check "other session" "compositor runs" "^meridian-comp" 1
check "other session" "graphical-session.target is not stopped" "stop.*graphical-session.target" 0
check "other session" "no variables are unset" "unset-environment" 0

run_case "own session" "echo XDG_CURRENT_DESKTOP=Meridian > $work/environment"
check "own session" "compositor runs with --session" "meridian-comp --session" 1
check "own session" "our target is stopped at the end" "stop meridian-session.target" 1
check "own session" "graphical-session.target is not stopped by name" "stop.*graphical-session.target" 0
check "own session" "our variables are unset" "unset-environment" 1

run_case "taken over" "echo XDG_CURRENT_DESKTOP=Meridian > $work/environment; echo XDG_CURRENT_DESKTOP=GNOME > $work/environment-after"
check "taken over" "variables another session set meanwhile are kept" "unset-environment" 0

run_case "leftover" "touch $work/graphical-active $work/meridian-active"
check "leftover" "a crashed Meridian session is cleaned up and restarted with --session" "meridian-comp --session" 1

rm -rf "$work"
[ "$fails" -eq 0 ] && echo "ALL PASS" || echo "$fails FAILED"
exit "$fails"
