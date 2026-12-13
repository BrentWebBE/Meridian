#!/usr/bin/env python3
"""Film the Terra desktop for promo videos: short MP4 clips and PNG stills.

A development aid. Each scene starts its own nested compositor (a window on
your current desktop, 1920x1080) with its own D-Bus session, config folder
and a made-up home folder, so nothing of yours shows up in the footage and
nothing under your real ~/.config changes. The compositor films itself (see
meridian-comp/src/record.rs) and ffmpeg encodes the frames.

Needs a build with the test hooks switched on:

    RUSTFLAGS="-C debug-assertions=on" cargo build --release --workspace --target-dir target/demo

Then:

    scripts/record-demo.py ~/Videos/terra-promo            # every scene
    scripts/record-demo.py ~/Videos/terra-promo snap find  # some scenes

Leave the nested windows alone while it runs: a click or key press there
ends up in the footage.
"""

import argparse
import json
import math
import os
import re
import shutil
import signal
import socket
import subprocess
import sys
import threading
import time
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
BIN = REPO / "target/demo/release"
FPS = 30
BTN_LEFT = 272
SIZE = (1920, 1080)

THEMES = ("morning", "dusk", "night")

# Alacritty colours per mood, from the Terra tokens.
TERMINAL_COLOURS = {
    "morning": ("#fbf9f3", "#26302a", "#b85a32"),
    "dusk": ("#2d2535", "#f3e9e2", "#e8a15c"),
    "night": ("#1c2623", "#e4ebe3", "#d9a566"),
}


def log(message):
    print(f"[{time.strftime('%H:%M:%S')}] {message}", flush=True)


# ---- the made-up home folder ---------------------------------------------


def prepare_home(work: Path, fonts: Path | None):
    """A tidy home folder: what Files, Find and the desktop icons show."""
    home = work / "home"
    if home.exists():
        shutil.rmtree(home)
    files = {
        "Documents/Reading list.md": "# Reading list\n",
        "Documents/Trip to the coast.md": "# Trip to the coast\n",
        "Documents/Budget 2027.ods": "",
        "Documents/night-sky-notes.md": "# Night sky notes\n",
        "Pictures/night-hills.png": "",
        "Pictures/morning-light.jpg": "",
        "Music/Evening playlist.m3u": "",
        "Downloads/terra-wallpaper.svg": "",
        "Projects/garden-planner/README.md": "# Garden planner\n",
        "Projects/night-owl/notes.txt": "",
    }
    for name, text in files.items():
        path = home / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)
    (home / "Videos").mkdir()
    (home / "Desktop").mkdir()
    # A copy of the project, so the terminal and editor show real code.
    project = home / "Projects/meridian"
    project.mkdir(parents=True)
    for name in ("README.md", "Cargo.toml", "LICENSE"):
        if (REPO / name).exists():
            shutil.copy(REPO / name, project / name)
    shutil.copy(REPO / "meridian-common/resources/default-config.toml", project / "config.toml")
    for crate in sorted(REPO.glob("meridian-*")):
        if (crate / "Cargo.toml").exists():
            (project / crate.name).mkdir()
    if fonts and fonts.is_dir():
        dest = home / ".local/share/fonts"
        dest.mkdir(parents=True)
        for font in fonts.glob("*.ttf"):
            shutil.copy(font, dest / font.name)
    return home


def terminal_script(work: Path):
    """What the terminal types: a short look at the project."""
    script = work / "terminal-demo.sh"
    script.write_text(r"""#!/bin/bash
cd "$HOME/Projects/meridian" || exit 1
type_out() { local s="$1"; for ((i=0; i<${#s}; i++)); do printf '%s' "${s:i:1}"; sleep 0.045; done; printf '\n'; }
prompt() { printf '\e[38;2;184;90;50mterra\e[0m ~/meridian $ '; }
clear
sleep 0.8
prompt; type_out "ls"
ls --color=always -C
echo
prompt; type_out "grep -c '^\[' config.toml"
grep -c '^\[' config.toml
echo
prompt; type_out "cargo build --release"
for crate in meridian-common meridian-comp meridian-bar meridian-dock meridian-launcher meridian-settings; do
  printf '   \e[1;32mCompiling\e[0m %s v0.18.0\n' "$crate"; sleep 0.25
done
printf '    \e[1;32mFinished\e[0m `release` profile [optimized] target(s)\n'
echo
export PS1='\[\e[38;2;184;90;50m\]terra\[\e[0m\] ~/meridian $ '
exec bash --norc --noprofile
""")
    script.chmod(0o755)
    return script


# ---- one nested session ----------------------------------------------------


class Session:
    def __init__(self, work: Path, out: Path, home: Path, name: str, theme: str,
                 find_query: str | None = None, config_extra: str = ""):
        self.work, self.out, self.home, self.name = work, out, home, name
        self.theme = theme
        self.find_query = find_query
        self.config_extra = config_extra
        self.dir = work / name
        self.pointer = (SIZE[0] // 2, SIZE[1] // 2)
        self.state = {}
        self.lines = []
        self.proc = None
        self.sock = None

    # -- config ------------------------------------------------------------

    def config_path(self):
        return self.dir / "config/meridian/config.toml"

    def write_config(self, theme: str, extra: str | None = None):
        extra = self.config_extra if extra is None else extra
        text = f"""# Written by scripts/record-demo.py
[session]
xdg-autostart = false

[appearance]
theme = "{theme}"
follow-time-of-day = false

[idle]
screen-off-after = 0
lock-after = 0

{extra}
"""
        path = self.config_path()
        path.parent.mkdir(parents=True, exist_ok=True)
        # Write then rename: the compositor watches the file and must never
        # read half of it.
        tmp = path.with_suffix(".tmp")
        tmp.write_text(text)
        tmp.replace(path)
        bg, fg, accent = TERMINAL_COLOURS[theme]
        alacritty = self.dir / "config/alacritty/alacritty.toml"
        alacritty.parent.mkdir(parents=True, exist_ok=True)
        alacritty.write_text(f"""[window]
padding = {{ x = 18, y = 14 }}
dynamic_padding = true

[font]
size = 11.5

[colors.primary]
background = "{bg}"
foreground = "{fg}"

[colors.cursor]
cursor = "{accent}"
""")

    # -- start and stop ------------------------------------------------------

    def start(self):
        if self.dir.exists():
            shutil.rmtree(self.dir)
        self.dir.mkdir(parents=True)
        self.write_config(self.theme)
        # The compositor saves screenshots in $XDG_PICTURES_DIR/Screenshots.
        self.shots = self.dir / "pictures/Screenshots"
        self.shots.mkdir(parents=True)
        env = {k: v for k, v in os.environ.items()
               if k != "DBUS_SESSION_BUS_ADDRESS"}
        env.update(
            HOME=str(self.home),
            XDG_CONFIG_HOME=str(self.dir / "config"),
            XDG_DATA_HOME=str(self.home / ".local/share"),
            XDG_CACHE_HOME=str(self.home / ".cache"),
            XDG_STATE_HOME=str(self.home / ".local/state"),
            XDG_PICTURES_DIR=str(self.dir / "pictures"),
            XDG_CURRENT_DESKTOP="Meridian",
            GTK_A11Y="none",
            LANG="en_US.UTF-8",
            LC_ALL="en_US.UTF-8",
            # Files would list the host's phones and drives otherwise.
            GIO_USE_VOLUME_MONITOR="unix",
            GIO_USE_VFS="local",
            MERIDIAN_NESTED_SIZE=f"{SIZE[0]}x{SIZE[1]}",
            MERIDIAN_DEMO="1",
            MERIDIAN_DEMO_NAME="Alex",
            MERIDIAN_LOCK_ALLOW_UNINSTALLED="1",
            RUST_LOG="warn,meridian_comp=info,meridian_comp::ipc=debug",
            PATH=f"{BIN}:{env.get('PATH', '/usr/bin')}",
        )
        if self.find_query:
            env["MERIDIAN_FIND_TEST_QUERY"] = self.find_query
        self.log_path = self.dir / "session.log"
        self.log_file = open(self.log_path, "w")
        self.proc = subprocess.Popen(
            ["dbus-run-session", "--", str(BIN / "meridian-comp"), "--winit"],
            env=env, stdout=self.log_file, stderr=subprocess.STDOUT,
            start_new_session=True,
        )
        display = None
        for _ in range(200):
            time.sleep(0.1)
            text = self.log_path.read_text(errors="replace")
            match = re.search(r"WAYLAND_DISPLAY=([a-z0-9-]+)", text)
            if match:
                display = match.group(1)
                break
            if self.proc.poll() is not None:
                raise RuntimeError(f"compositor exited, see {self.log_path}")
        if not display:
            raise RuntimeError(f"no WAYLAND_DISPLAY in {self.log_path}")
        path = Path(os.environ["XDG_RUNTIME_DIR"]) / f"meridian-{display}.sock"
        for _ in range(50):
            if path.exists():
                break
            time.sleep(0.1)
        self.sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.sock.connect(str(path))
        threading.Thread(target=self._read, daemon=True).start()
        # Keep apps drawing even while the host hides our window.
        self.send({"debug-record": {"path": "", "fps": FPS, "seconds": 600}})
        log(f"{self.name}: compositor up on {display}")

    def _read(self):
        buffer = b""
        while True:
            try:
                data = self.sock.recv(65536)
            except OSError:
                return
            if not data:
                return
            buffer += data
            while b"\n" in buffer:
                line, buffer = buffer.split(b"\n", 1)
                try:
                    message = json.loads(line)
                except ValueError:
                    continue
                if isinstance(message, dict) and "windows" in message:
                    self.state = message

    def stop(self):
        if self.proc and self.proc.poll() is None:
            # The whole D-Bus session and everything in it goes with the group.
            try:
                os.killpg(self.proc.pid, signal.SIGTERM)
            except ProcessLookupError:
                pass
            try:
                self.proc.wait(timeout=8)
            except subprocess.TimeoutExpired:
                os.killpg(self.proc.pid, signal.SIGKILL)
        if self.sock:
            self.sock.close()
        self.log_file.close()

    # -- talking to the compositor ---------------------------------------------

    def send(self, request):
        self.sock.sendall((json.dumps(request) + "\n").encode())

    def action(self, action):
        self.send({"action": action})

    def spawn(self, command: str):
        self.action({"spawn": command})

    def windows(self):
        return self.state.get("windows", [])

    def wait_windows(self, count: int, timeout=15.0):
        end = time.time() + timeout
        while time.time() < end:
            if len(self.windows()) >= count:
                time.sleep(0.6)  # let the first frames arrive
                return
            time.sleep(0.1)
        raise RuntimeError(f"{self.name}: expected {count} windows, have {self.windows()}")

    def title(self, app_hint: str) -> str:
        for window in self.windows():
            if app_hint.lower() in (window["app_id"] + window["title"]).lower():
                return window["title"]
        raise RuntimeError(f"no window like {app_hint!r}: {self.windows()}")

    def window_origin(self, title: str):
        """Where a window is, from the compositor's debug log."""
        pattern = re.compile(
            r'debug-pointer "' + re.escape(title) + r'" .*window at Point<[^>]*> \{ x: (-?\d+), y: (-?\d+) \}')
        found = None
        for match in pattern.finditer(self.log_path.read_text(errors="replace")):
            found = (int(match.group(1)), int(match.group(2)))
        return found

    # -- the pointer -------------------------------------------------------------

    def pointer_to(self, x, y, button=None, pressed=False, title=""):
        request = {"title": title, "x": int(x), "y": int(y), "pressed": pressed}
        if button is not None:
            request["button"] = button
        self.send({"debug-pointer": request})
        if not title:
            self.pointer = (int(x), int(y))

    def glide(self, x, y, seconds=0.7):
        """Move the pointer like a hand would: ease in and out."""
        (x0, y0) = self.pointer
        steps = max(2, int(seconds * 60))
        for i in range(1, steps + 1):
            t = i / steps
            e = 0.5 - 0.5 * math.cos(math.pi * t)
            self.pointer_to(x0 + (x - x0) * e, y0 + (y - y0) * e)
            time.sleep(seconds / steps)

    def press(self):
        self.pointer_to(*self.pointer, button=BTN_LEFT, pressed=True)

    def release(self):
        self.pointer_to(*self.pointer, button=BTN_LEFT, pressed=False)

    def click(self, x, y, seconds=0.6):
        self.glide(x, y, seconds)
        time.sleep(0.12)
        self.press()
        time.sleep(0.08)
        self.release()

    def grab_point(self, title: str):
        """Where to grab a window to move it, relative to its top-left corner."""
        app = next((w["app_id"] for w in self.windows() if w["title"] == title), "")
        if app == "org.gnome.Nautilus":
            return (90, 22)  # the "Files" label above the sidebar
        if app.startswith("org.gnome") or app.startswith("org.meridian"):
            return (230, 20)  # empty space in the GTK header bar
        return (140, -21)  # the title bar the compositor draws

    def place(self, title: str, x: int, y: int):
        """Put a window's top-left corner at (x, y) without filming it:
        grab its title bar where it is and drop it at the target."""
        grab = self.grab_point(title)
        # Raise it first, or the press lands on whatever covers it.
        window = next((w for w in self.windows() if w["title"] == title), None)
        if window:
            self.send({"focus-window": {"id": window["id"]}})
            time.sleep(0.15)
        self.pointer_to(grab[0], grab[1], title=title)
        time.sleep(0.1)
        start = self.window_origin(title)
        self.pointer_to(grab[0], grab[1], button=BTN_LEFT, pressed=True, title=title)
        time.sleep(0.1)
        # GTK windows draw their own title bar: they only ask to be moved
        # once the pointer has travelled a little while pressed, so move in
        # small steps like a hand does.
        sx, sy = (start[0] + grab[0], start[1] + grab[1]) if start else (x + grab[0], y + grab[1])
        steps = 24
        for i in range(1, steps + 1):
            t = i / steps
            self.pointer_to(sx + (x + grab[0] - sx) * t, sy + (y + grab[1] - sy) * t)
            time.sleep(0.02)
        time.sleep(0.1)
        self.pointer_to(x + grab[0], y + grab[1], button=BTN_LEFT, pressed=False)
        time.sleep(0.2)

    def origin_now(self, title: str):
        """Ask where a window is now (moves the pointer onto it)."""
        self.pointer_to(0, 0, title=title)
        time.sleep(0.15)
        return self.window_origin(title)

    def drag_title(self, start, end, seconds=1.2, hold=0.0):
        """Film-friendly drag: glide to the title bar, press, move, release."""
        self.glide(*start, 0.6)
        time.sleep(0.15)
        self.press()
        time.sleep(0.12)
        self.glide(*end, seconds)
        time.sleep(hold)
        self.release()

    # -- stills and video ------------------------------------------------------

    def still(self, name: str):
        before = set(self.shots.glob("*.png"))
        self.action("screenshot")
        for _ in range(50):
            time.sleep(0.1)
            new = set(self.shots.glob("*.png")) - before
            if new:
                time.sleep(0.3)
                dest = self.out / "screenshots" / f"{name}.png"
                dest.parent.mkdir(parents=True, exist_ok=True)
                shutil.move(str(new.pop()), dest)
                log(f"{self.name}: still {dest.name}")
                return dest
        log(f"{self.name}: still {name} FAILED")

    def record(self, seconds: float):
        """Start filming; returns a function that waits for the file."""
        fifo = self.dir / "frames.fifo"
        if fifo.exists():
            fifo.unlink()
        os.mkfifo(fifo)
        clip = self.out / "clips" / f"{self.name}.mp4"
        clip.parent.mkdir(parents=True, exist_ok=True)
        ffmpeg = subprocess.Popen(
            ["ffmpeg", "-hide_banner", "-loglevel", "error", "-y",
             "-f", "rawvideo", "-pix_fmt", "rgba", "-s", f"{SIZE[0]}x{SIZE[1]}",
             "-r", str(FPS), "-i", str(fifo),
             "-c:v", "libx264", "-preset", "slow", "-crf", "16",
             "-pix_fmt", "yuv420p", "-movflags", "+faststart", str(clip)],
            stdin=subprocess.DEVNULL,
        )
        frames = int(seconds * FPS)
        self.send({"debug-record": {"path": str(fifo), "fps": FPS, "seconds": math.ceil(seconds)}})
        started = time.time()
        log(f"{self.name}: recording {seconds:.0f} s")

        def finish():
            remaining = started + math.ceil(seconds) + 1 - time.time()
            if remaining > 0:
                time.sleep(remaining)
            try:
                ffmpeg.wait(timeout=60)
            except subprocess.TimeoutExpired:
                ffmpeg.kill()
            log(f"{self.name}: clip {clip.name} ({frames} frames planned)")
            return clip

        return finish


def check_size(session: Session):
    """The footage assumes the nested output is exactly SIZE."""
    shot = session.still(f"_size-{session.name}")
    if not shot:
        raise RuntimeError("cannot take a screenshot")
    header = shot.read_bytes()[16:24]
    width, height = int.from_bytes(header[:4], "big"), int.from_bytes(header[4:], "big")
    shot.unlink()
    if (width, height) != SIZE:
        raise RuntimeError(f"nested output is {width}x{height}, not {SIZE}: "
                           "is your display scaled? Set the size in SIZE to match.")


# ---- the scenes ----------------------------------------------------------------

def open_three(s: Session, terminal: Path):
    """Terminal, editor and Files, placed in a pleasant cascade."""
    s.spawn(f"alacritty --title Terminal -o window.dimensions.columns=84 -o window.dimensions.lines=24 -e {terminal}")
    s.wait_windows(1)
    s.spawn(f"gnome-text-editor --standalone {s.home}/Projects/meridian/config.toml")
    s.wait_windows(2)
    s.spawn(f"nautilus --new-window {s.home}")
    s.wait_windows(3)
    time.sleep(1.5)


LAYOUT = {"files": (230, 110), "editor": (1010, 150), "terminal": (600, 420)}


def arrange(s: Session):
    """Files top left, editor top right, terminal in front at the bottom."""
    t, e, f = s.title("alacritty"), s.title("texteditor"), s.title("nautilus")
    for title, key in ((f, "files"), (e, "editor"), (t, "terminal")):
        for _ in range(3):
            s.place(title, *LAYOUT[key])
            where = s.origin_now(title)
            if where and abs(where[0] - LAYOUT[key][0]) <= 6 and abs(where[1] - LAYOUT[key][1]) <= 6:
                break
            log(f"{s.name}: {key} is at {where}, placing it again")
        else:
            raise RuntimeError(f"cannot place {key}")
    return t, e, f


def title_bar(s: Session, title: str, origin):
    grab = s.grab_point(title)
    return (origin[0] + grab[0], origin[1] + grab[1])


def scene_open_apps(s: Session, terminal: Path):
    finish = s.record(16)
    time.sleep(2.5)
    s.glide(960, 1040, 1.0)  # towards the dock
    time.sleep(0.4)
    s.spawn(f"alacritty --title Terminal -o window.dimensions.columns=84 -o window.dimensions.lines=24 -e {terminal}")
    time.sleep(3.5)
    s.spawn(f"gnome-text-editor --standalone {s.home}/Projects/meridian/config.toml")
    time.sleep(3.0)
    s.spawn(f"nautilus --new-window {s.home}")
    time.sleep(3.0)
    s.glide(1100, 600, 1.2)
    finish()
    s.still("01-morning-apps")


def scene_moods(s: Session, terminal: Path):
    open_three(s, terminal)
    arrange(s)
    s.glide(1500, 900, 0.1)
    time.sleep(1.0)
    s.still("02-mood-morning")
    finish = s.record(14)
    time.sleep(3.0)
    for theme in ("dusk", "night"):
        s.write_config(theme)
        time.sleep(1.2)
        if theme == "dusk":
            pass
        time.sleep(3.3)
    s.write_config("morning")
    time.sleep(1.5)
    finish()
    for theme in ("dusk", "night"):
        s.write_config(theme)
        time.sleep(2.5)
        s.still(f"02-mood-{theme}")
    s.write_config("morning")


def scene_find(s: Session, terminal: Path, tag: str):
    open_three(s, terminal)
    arrange(s)
    s.glide(1500, 900, 0.1)
    time.sleep(1.0)
    finish = s.record(9)
    time.sleep(1.5)
    s.spawn("meridian-launcher")
    time.sleep(4.5)
    s.still(f"03-find-{tag}")
    time.sleep(1.0)
    s.spawn("meridian-launcher")  # a second start closes it
    finish()


def scene_snap(s: Session, terminal: Path):
    open_three(s, terminal)
    t, e, f = arrange(s)
    s.glide(1500, 900, 0.1)
    time.sleep(1.0)
    finish = s.record(19)
    time.sleep(1.2)
    # In this order each title bar is still in view when its turn comes.
    # Files to the bottom-right corner: the outline shows a quarter.
    s.drag_title(title_bar(s, f, LAYOUT["files"]), (1916, 1076), 1.4, hold=0.9)
    time.sleep(1.0)
    # Editor to the top-right corner: another quarter.
    s.drag_title(title_bar(s, e, LAYOUT["editor"]), (1916, 38), 1.3, hold=0.9)
    time.sleep(1.0)
    # Terminal to the left edge: the left half.
    s.drag_title(title_bar(s, t, LAYOUT["terminal"]), (3, 560), 1.3, hold=0.9)
    time.sleep(1.2)
    s.glide(1500, 700, 0.8)
    time.sleep(0.8)
    s.still("04-snapped")
    s.action("maximize")  # Mod+Up on the focused window
    time.sleep(1.8)
    s.action("snap-left")  # Mod+Left
    time.sleep(1.8)
    finish()


def scene_tiling(s: Session, terminal: Path):
    open_three(s, terminal)
    arrange(s)
    s.glide(1500, 900, 0.1)
    finish = s.record(10)
    time.sleep(2.0)
    s.action("toggle-layout")
    time.sleep(3.5)
    s.still("05-tiled")
    s.action("toggle-layout")
    time.sleep(3.0)
    finish()


def scene_overview(s: Session, terminal: Path):
    open_three(s, terminal)
    arrange(s)
    s.glide(1500, 900, 0.1)
    finish = s.record(14)
    time.sleep(1.5)
    s.action("toggle-overview")
    time.sleep(3.0)
    s.still("06-overview")
    s.action("toggle-overview")
    time.sleep(1.5)
    s.action({"move-to-workspace": 2})
    time.sleep(1.5)
    s.action({"workspace": 2})
    time.sleep(2.0)
    s.action({"workspace": 1})
    time.sleep(2.5)
    finish()


def scene_notifications(s: Session, terminal: Path):
    open_three(s, terminal)
    arrange(s)
    script = s.dir / "notify.sh"
    script.write_text("""#!/bin/sh
notify-send -a "Calendar" -i x-office-calendar "Standup in 5 minutes" "Daily sync, room Oak"
sleep 1.6
notify-send -a "Meridian" -i system-software-update "Build finished" "meridian-comp compiled in 41 s"
sleep 1.6
notify-send -a "Files" -i folder-download "Download complete" "terra-wallpaper.svg"
""")
    script.chmod(0o755)
    s.glide(1500, 900, 0.1)
    finish = s.record(12)
    time.sleep(1.5)
    s.spawn(f"sh {script}")
    time.sleep(4.0)
    s.still("07-notifications")
    time.sleep(5.0)
    finish()


def scene_lock(s: Session, terminal: Path):
    open_three(s, terminal)
    arrange(s)
    s.glide(1500, 900, 0.1)
    finish = s.record(9)
    time.sleep(1.5)
    s.action("lock")
    time.sleep(5.0)
    s.still("08-lock")
    time.sleep(1.5)
    finish()


def scene_settings(s: Session, terminal: Path):
    s.spawn("meridian-settings")
    s.wait_windows(1)
    title = s.windows()[0]["title"]
    s.place(title, 360, 110)
    s.glide(1500, 900, 0.1)
    time.sleep(1.0)
    s.still("09-settings")
    # The mood cards sit at these points when the window's corner is at
    # (360, 110); clicking one changes the whole desktop.
    finish = s.record(13)
    time.sleep(1.5)
    s.click(935, 320, 1.0)   # Dusk
    time.sleep(2.2)
    s.still("09-settings-dusk")
    s.click(1163, 320, 0.9)  # Night
    time.sleep(2.2)
    s.click(707, 320, 0.9)   # Morning
    time.sleep(1.5)
    s.click(435, 232, 0.8)   # Launching apps
    time.sleep(2.0)
    s.still("09-settings-launching")
    finish()


def scene_dock_modes(s: Session, terminal: Path):
    open_three(s, terminal)
    arrange(s)
    s.glide(1500, 600, 0.1)
    finish = s.record(14)
    time.sleep(2.5)
    s.write_config("morning", '[dock]\nmode = "auto-hide"\n')
    time.sleep(2.5)
    s.glide(960, 1079, 1.0)  # the dock slides up at the edge
    time.sleep(2.0)
    s.glide(1300, 600, 0.8)
    time.sleep(1.5)
    s.write_config("morning", '[dock]\nmode = "off"\n')  # Find only
    time.sleep(2.5)
    s.still("10-dock-find-only")
    finish()


def scene_probe(s: Session, terminal: Path):
    """Not filmed: where windows open and where their title bars are."""
    open_three(s, terminal)
    s.still("_probe-open")
    for window in s.windows():
        s.pointer_to(10, 10, title=window["title"])
        time.sleep(0.2)
        log(f"probe: {window['app_id']!r} {window['title']!r} at {s.window_origin(window['title'])}")


SCENES = {
    # name: (theme, function, extra arguments)
    "probe": ("morning", scene_probe, {}),
    "open-apps": ("morning", scene_open_apps, {}),
    "moods": ("morning", scene_moods, {}),
    "find-fuzzy": ("morning", lambda s, t: scene_find(s, t, "fuzzy"), {"find_query": "ffx"}),
    "find-files": ("dusk", lambda s, t: scene_find(s, t, "files"), {"find_query": "night"}),
    "snap": ("morning", scene_snap, {}),
    "tiling": ("dusk", scene_tiling, {}),
    "overview": ("night", scene_overview, {}),
    "notifications": ("morning", scene_notifications, {}),
    "lock": ("dusk", scene_lock, {}),
    "settings": ("morning", scene_settings, {}),
    "dock-modes": ("morning", scene_dock_modes, {}),
}


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("out", type=Path, help="folder for clips/ and screenshots/")
    parser.add_argument("scenes", nargs="*", help=f"scenes to film (default: all): {', '.join(SCENES)}")
    parser.add_argument("--fonts", type=Path, help="folder with DM Sans and Fraunces .ttf files")
    args = parser.parse_args()

    if not (BIN / "meridian-comp").exists():
        sys.exit("build first, see the top of this script")
    for tool in ("ffmpeg", "dbus-run-session", "alacritty", "gnome-text-editor", "nautilus", "notify-send"):
        if not shutil.which(tool):
            sys.exit(f"missing: {tool}")
    names = args.scenes or [n for n in SCENES if n != "probe"]
    unknown = [n for n in names if n not in SCENES]
    if unknown:
        sys.exit(f"unknown scenes: {unknown}")

    out = args.out.expanduser().resolve()
    out.mkdir(parents=True, exist_ok=True)
    work = Path(os.environ.get("XDG_RUNTIME_DIR", "/tmp")) / "terra-record"
    work.mkdir(exist_ok=True)
    home = prepare_home(work, args.fonts)
    terminal = terminal_script(work)

    failed = []
    for name in names:
        theme, scene, extra = SCENES[name]
        session = Session(work, out, home, name, theme, **extra)
        try:
            session.start()
            time.sleep(3.0)  # bar, dock and desktop icons start
            check_size(session)
            scene(session, terminal)
        except Exception as err:  # keep going with the next scene
            log(f"{name}: FAILED: {err}")
            failed.append(name)
        finally:
            session.stop()
            time.sleep(1.0)
    log(f"done. clips in {out / 'clips'}, stills in {out / 'screenshots'}")
    if failed:
        log(f"failed scenes: {', '.join(failed)}")
        sys.exit(1)


if __name__ == "__main__":
    main()
