#!/bin/sh
# A nested Meridian compositor that is cut off from your real desktop:
#   - its own D-Bus session, so apps started inside it open INSIDE it
#     (without this, single-instance apps such as Firefox or Text Editor
#     hand the request to the copy already running on your real desktop);
#   - its own config folder, so nothing under ~/.config changes.
#
#   scripts/nested-session.sh              a terminal inside
#   scripts/nested-session.sh ime          input-method test: fcitx5 + Text Editor
#   scripts/nested-session.sh test NAME    one interactive protocol test, with
#                                          its instructions in this terminal:
#                                          activation, shortcuts, pointer-lock
#   scripts/nested-session.sh -- CMD ...   run CMD inside
#
# In the nested window the Mod key is Alt (your real desktop owns Super).
# Close the window, or press Alt+Shift+E, to end it.
set -u
cd "$(dirname "$0")/.." || exit 1
out="${XDG_RUNTIME_DIR:-/tmp}/meridian-nested"
mkdir -p "$out/config"
command="alacritty"

case "${1:-}" in
    ime)
        cat <<'EOF'
Input-method test (fcitx5 through text-input-v3 / input-method-v2):
  1. Wait for Text Editor to open inside the nested window, click in it.
  2. Press Ctrl+Alt+Shift+U (fcitx5's Unicode input), type 00e9, press Enter.
  PASS: "é" is typed, and a small fcitx5 box showed what you were typing.
  FAIL: nothing happens, or "u00e9" is typed as plain letters.
EOF
        # GTK must talk to fcitx5 through the compositor (text-input-v3),
        # not over D-Bus, or this would not test our protocols at all.
        export GTK_IM_MODULE=wayland
        command="sh -c 'fcitx5 -d >/dev/null 2>&1; sleep 1; exec gnome-text-editor'"
        ;;
    test)
        name=${2:-}
        [ -x target/release/meridian-testclient ] || { echo "build first: cargo build --release"; exit 1; }
        # No bar or dock: nothing else should take focus during the test.
        mkdir -p "$out/test-config/meridian"
        echo 'autostart = []' > "$out/test-config/meridian/config.toml"
        XDG_CONFIG_HOME="$out/test-config" ./target/release/meridian-comp --winit > "$out/session.log" 2>&1 &
        comp=$!
        sleep 3
        display=$(grep -o 'WAYLAND_DISPLAY=[a-z0-9-]*' "$out/session.log" | head -1 | cut -d= -f2)
        echo "A nested window opened. Follow the instructions below."
        WAYLAND_DISPLAY=$display ./target/release/meridian-testclient "$name"
        status=$?
        kill "$comp" 2>/dev/null
        exit "$status"
        ;;
    --)
        shift
        command="$*"
        ;;
    "") ;;
    *)
        echo "usage: $0 [ime | test NAME | -- COMMAND...]"; exit 2 ;;
esac

[ -x target/release/meridian-comp ] || { echo "build first: cargo build --release"; exit 1; }
echo "Starting; D-Bus and app messages go to $out/session.log"
# GTK_A11Y=none: no accessibility bus inside, which otherwise slows GTK
# start-up on a fresh D-Bus session.
exec dbus-run-session -- env \
    XDG_CONFIG_HOME="$out/config" XDG_CURRENT_DESKTOP=Meridian GTK_A11Y=none \
    sh -c "exec ./target/release/meridian-comp --winit $command" > "$out/session.log" 2>&1
