# Stabilization log

Running record of the stabilization phase: what was found, what was changed,
what was measured before and after, and what is still broken.

Rules for this file: a number is only written down if it was measured; a
feature is only called working if it was run and seen working. Anything else
is marked **UNVERIFIED** with the command that would verify it.

Test machine: ASUS laptop, AMD Radeon 890M (internal panel, `eDP-1`) plus
NVIDIA RTX 5070 Mobile (external `DP` output), Arch Linux, GNOME on Wayland as
the host session. All measurements so far are from **nested mode** (Meridian
running as a window inside GNOME). The real session (DRM/KMS on a TTY) cannot
be started from the development session, so nothing about it is measured yet.

## Step 0: audit and baseline

Status: audit done, baseline measured in nested mode, no behavior changed.
The only code added is the statistics facility (off by default).

### 0.1 Release build

| Check | Result |
|---|---|
| `cargo build --release` | 0 warnings |
| `cargo clippy --release --all-targets` | 0 warnings |
| `cargo test` | 35 passed, 0 failed |
| `meridian-comp` release binary | 13.9 MB |

### 0.2 Processes the session starts

| Process | Started by | How | Restarted if it dies |
|---|---|---|---|
| `meridian-comp` | login manager (`/usr/share/wayland-sessions/meridian.desktop`, `Exec=meridian-comp`) or by hand on a TTY | directly, no session script | no |
| `systemctl --user import-environment`, `dbus-update-activation-environment` | compositor, real session only | `Command::spawn` at startup | n/a |
| `meridian-bar` | compositor (`autostart` in config) | `Command::spawn`, child process | **no** |
| `meridian-dock` | compositor (`autostart`) | same | **no** |
| `meridian-desktop` | compositor (`autostart`) | same | **no** |
| `meridian-notify` | compositor (`autostart`) | same | **no** |
| `meridian-launcher --background` | compositor (`autostart`) | same | **no** |
| `meridian-launcher` (second copy) | compositor, on Super / Mod+Space / logo button | spawn; passes "activate" to the first copy and exits | n/a |
| `meridian-lock` | compositor, on Mod+L or the Find action | spawn | yes, while locked (1 s watchdog) |
| `meridian-settings` | Find or dock | GIO app launch from the shell program | no |
| terminal and other apps | compositor keybinding, Find, dock | spawn / GIO launch | no |

Nothing is a systemd unit. `graphical-session.target` is never started, so
services that are `PartOf=`/`WantedBy=graphical-session.target` (portals'
backends, polkit agents, and so on) do not start with a Meridian session.

### 0.3 Session services

Checked on the installed system (`meridian-git 0.12.0`) and in the code.
"In a Meridian session" means what would be true there; items that could only
be checked in the GNOME host session say so.

| Item | Status | Evidence |
|---|---|---|
| systemd user session integration | **MISSING** | No unit files are shipped (`pacman -Ql meridian-git` lists none). `graphical-session.target` is not started. The compositor does run `systemctl --user import-environment WAYLAND_DISPLAY XDG_CURRENT_DESKTOP` and `dbus-update-activation-environment --systemd` (real session only), but `XDG_SESSION_TYPE` and others are not imported, and nothing waits for the import before starting shell programs. UNVERIFIED on a real session. |
| Session `.desktop` | **PRESENT**, login path **UNVERIFIED** | `/usr/share/wayland-sessions/meridian.desktop` is installed; GDM is the active display manager. Nobody has logged in through it: the journal has no `meridian` entries from any boot. Verify: pick "Terra (Meridian)" in GDM, then `journalctl --user -b \| grep meridian`. |
| Notification daemon | **PRESENT**, partial | `meridian-notify` owns `org.freedesktop.Notifications` when no other daemon does (seen on a private bus: two toasts shown, `GetServerInformation` answered). Missing: actions (`ActionInvoked`), urgency, capabilities beyond `body`. |
| xdg-desktop-portal + backends | **BROKEN** in a Meridian session | `xdg-desktop-portal`, `-gtk` and `-gnome` are installed, but there is no `meridian-portals.conf`, and `gtk.portal` / `gnome.portal` say `UseIn=gnome`. With `XDG_CURRENT_DESKTOP=Meridian` no backend is selected. No screenshot or screencast portal backend exists for this compositor at all (it implements no screencopy protocol). |
| PipeWire / WirePlumber | **PRESENT** (system), start in session **UNVERIFIED** | `pipewire`, `wireplumber`, `pipewire-pulse` user services are active in the host session; they are socket-activated and not tied to a desktop. The bar reads volume through `wpctl`. |
| polkit authentication agent | **MISSING** | `polkit-kde-agent` is installed but nothing starts an agent in a Meridian session. `pkexec` would fail to prompt. |
| Keyring / Secret portal | **MISSING** in a Meridian session | `gnome-keyring` is installed and owns `org.freedesktop.secrets` in the host session; nothing starts or unlocks it for Meridian, and no portals.conf routes the Secret portal. |
| Tray (StatusNotifierWatcher + host) | **MISSING** | No owner of `org.kde.StatusNotifierWatcher` in our code; the bar has no tray host. |
| Clipboard persistence | **MISSING** | The compositor does not implement `ext-data-control` or `wlr-data-control`, so no clipboard manager can work. A selection dies with its source app. |
| XWayland | **MISSING** | `xorg-xwayland` is installed, `xwayland-satellite` is not, and the compositor starts neither. `DISPLAY` is removed from child environments, so X11-only apps fail to start. |
| qt5-wayland / qt6-wayland | **PRESENT** | `qt5-wayland 5.15.19`, `qt6-wayland 6.12.0` installed. Not a dependency of our package. |

### 0.4 Statistics facility

Added in `meridian-comp/src/stats.rs`. Off by default: when off it holds
`None`, every hook is one branch, no clock is read and no timer exists.

- `MERIDIAN_STATS=1 meridian-comp` logs one line per second.
- `MERIDIAN_STATS=/path/stats.csv meridian-comp` appends CSV rows.

Per second it reports: redraws that showed a frame, redraws that found nothing
changed, frame time p50 / p95 / max, frame callbacks sent, number of surfaces
(windows + layer surfaces), resident memory, compositor CPU use, and the
reasons redraws were requested.

"Frame time" is the CPU time from starting to build the frame until it is
handed to the display (element list, off-screen window textures, render,
submit). It does not include the GPU finishing the frame or the wait for the
monitor.

Scripts: `scripts/cpu-sample.sh` (CPU and memory of named processes over a
period, read from `/proc`, independent of the facility) and
`scripts/baseline-nested.sh` (the nested baseline below).

### 0.5 Baseline (nested mode, release build, `main` at 05c20e6)

Run with `scripts/baseline-nested.sh`: one terminal open, default config,
host refresh rate 120 Hz. The host window was in use from second 36 of the
run, so "idle" numbers come from the 26 clean seconds before that; the
60-second `/proc` sample is given too but includes that activity.

| Measure | Value | Source |
|---|---|---|
| Redraws per second, idle | 119 | stats, seconds 10-35 |
| Frame callbacks sent per second, idle | 540 | stats |
| Frame time p50 / p95, idle | 0.23 ms / 0.42 ms | stats |
| Longest single frame in the run | 23.5 ms | stats (during use) |
| Compositor CPU, 60 s | 3.53% | `/proc`, includes some use |
| Compositor CPU, idle | 4.6% | stats, seconds 10-35 |
| Compositor CPU, locked, 15 s | 2.67% (119 redraws/s) | `/proc` + stats, separate run |
| Compositor CPU, host window hidden | 0.0% (0 redraws/s) | stats, 232 s |
| Compositor memory after 9 min | RSS 283 MB, unchanged from start | stats |
| Compositor memory, proportional | PSS 56 MB, anonymous 30 MB | `/proc/PID/smaps_rollup` |
| `meridian-bar` | CPU 1.72%, RSS 329 MB, PSS 64 MB | `/proc` |
| `meridian-dock` | CPU 0.28%, RSS 328 MB | `/proc` |
| `meridian-launcher` | CPU 0.60%, RSS 346 MB (73 MB while it has never been shown) | `/proc` |
| `meridian-desktop` | RSS 323 MB | `ps` |
| `meridian-settings` | RSS 330 MB | `ps` |

Reading the memory numbers: RSS counts shared GPU-driver and library
mappings in full for every process. PSS divides shared pages among their
users and is the fairer figure: about 56 to 64 MB per process. A shell
program that has not yet shown a window (no GL context) sits at 73 MB RSS.

The run was stopped by hand at 9 minutes instead of 10 (the script was
edited while it ran, which can derail a running shell script); the locked
measurement was taken in a separate short run.

Not measured, and why:

| Wanted | Why not | How to measure |
|---|---|---|
| CPU and frame time while moving a window | Nothing in the development session can inject pointer input into the nested window. | `MERIDIAN_STATS=$HOME/drag.csv meridian-comp alacritty`, drag the window for 10 s, quit, read the `frame_p50_ms` / `frame_p95_ms` columns. |
| Unlock part of a lock/unlock cycle | Typing the password cannot be scripted, and trying passwords against the real account is off limits. | Lock with Alt+L, unlock by hand, compare `cpu_percent` rows before and after in the CSV. |
| Anything in the real session | No seat or TTY in the development session. | Ctrl+Alt+F3, log in, `MERIDIAN_STATS=$HOME/tty.csv meridian-comp 2> ~/meridian.log`, leave it idle for 60 s, drag a window, quit with Super+Shift+E. |

### 0.6 Findings from reading the code

These are not yet confirmed by measurement unless noted.

1. **Real-session render loop polls.** `tty_render` falls back to a 16 ms
   timer whenever a frame has no changes, and frame callbacks are sent from
   that same path. After every shown frame the next draw finds nothing new,
   so an animating client gets roughly one frame per (refresh interval + 16 ms).
   On a 120 Hz panel that is about 40 frames per second, and the cursor can
   lag by up to 16 ms. UNVERIFIED on hardware; a rewrite exists on the
   unmerged branch `smooth-redraw` and is the candidate for Step 2.
2. **Nested render loop draws continuously.** Every host frame triggers a
   full redraw with buffer age 0 (no damage tracking) and requests the next
   one. Confirmed by the baseline: see the redraws-per-second row.
3. **Effects are always on.** Every window is rendered into an off-screen
   texture and drawn through the rounded-corner shader on each redraw; there
   is no configuration flag to turn shadows, corners or title bars off.
4. **Wallpaper is a full-screen shader**, evaluated for every damaged pixel
   on every redraw rather than drawn once into a texture.
5. **Blocking work on the main loop:** process spawning (`Command::spawn`),
   config and theme reload (file reads and TOML parsing), screenshots (GPU
   read-back, PNG encoding and file write), cursor theme loading at startup.
   Wallpaper image decoding is already on a worker thread.
6. **Panic sites reachable while running:** 10 `unwrap`/`expect` calls in the
   compositor outside tests (6 in `input.rs`, 1 each in `state.rs`,
   `handlers/layer_shell.rs`, `handlers/compositor.rs`, `backend/mod.rs`).
   There is no panic hook.
7. **Shell programs are plain child processes** with no restart; if the bar
   or dock crashes it stays gone until the session restarts.
8. **Popup grabs are not implemented**, so menus do not close when clicking
   outside them.

### 0.7 Protocols (for Step 6)

Present: `wl_compositor`/subcompositor, `wl_shm`, `linux-dmabuf`, `wl_seat`
(keyboard, pointer), `wl_data_device`, `wl_output` + `xdg-output`,
`xdg-shell` (no popup grabs), `xdg-decoration`, `wlr-layer-shell`,
`ext-session-lock`.

Missing: fractional-scale, viewporter, xdg-activation, text-input /
input-method, idle-notify, idle-inhibit, data-control, primary-selection,
cursor-shape, pointer-constraints, relative-pointer, foreign-toplevel (the
dock uses our own IPC socket instead), output-management, presentation-time,
single-pixel-buffer, xdg-foreign.

## Step 1: session and startup

Status: written, partly verified (see the table). The real login path is
**UNVERIFIED**; it needs a real session.

### What changed

- **`meridian-session`** (`/usr/bin`): the session script, used by the login
  manager entry and usable from a text console. It sets `XDG_CURRENT_DESKTOP`,
  `XDG_SESSION_DESKTOP`, `XDG_SESSION_TYPE` and `QT_QPA_PLATFORM`, runs
  `meridian-comp --session`, writes the compositor's log to
  `~/.local/state/meridian/session.log` (previous one kept as `.old`), and on
  exit stops the session target and removes our variables from systemd.
- **`meridian-comp --session`**: after its sockets exist it runs
  `dbus-update-activation-environment --systemd` with `WAYLAND_DISPLAY`,
  `XDG_CURRENT_DESKTOP`, `XDG_SESSION_TYPE`, `XDG_SESSION_DESKTOP`,
  `MERIDIAN_SOCKET` and `QT_QPA_PLATFORM`, then
  `systemctl --user start meridian-session.target`. Both run on a worker
  thread; the result returns through a calloop channel. If either fails, the
  compositor starts the shell programs itself, as before.
- **systemd user units** (`/usr/lib/systemd/user`): `meridian-session.target`
  (`BindsTo=graphical-session.target`) and one service each for the bar,
  dock, desktop icons, notification daemon and Find, with
  `PartOf=graphical-session.target`, `Restart=on-failure`, `RestartSec=1`.
- **Nested mode is labelled**: the host window is titled "Meridian (nested dev
  mode, not a full session)", the bar shows a "Nested dev mode" chip, and the
  log prints a warning saying what is missing. Started by hand on a TTY
  without the script, the compositor warns that nothing will be restarted.
- **`terra-doctor`** (`/usr/bin`): prints PASS / FAIL / SKIP with a fix hint
  for session units, environment, notifications, portals, audio, polkit,
  keyring, tray, clipboard, XWayland and Qt. Exit status is the number of FAILs.

There is no settings daemon and no wallpaper process to make into units: the
wallpaper is drawn by the compositor and settings are a config file.

### Verification

| Check | Result |
|---|---|
| Unit files are valid | PASS: `systemd-analyze --user verify` on the target and services reports nothing |
| Session script syntax | PASS: `sh -n` |
| A shell program is restarted after a crash | PASS: the bar ran as a transient unit with the same settings (`Restart=on-failure`, `RestartSec=1`) against a nested compositor; after `kill -9` it was active again within 3 s with a new PID, `NRestarts=1`, and the compositor kept answering IPC |
| The test left nothing in the host's systemd environment | PASS: no `MERIDIAN_SOCKET` or `wayland-1` in `systemctl --user show-environment` afterwards |
| Nested mode is labelled | PASS: IPC state reports `"nested":true`, the bar shows the chip (screenshot), the log prints the warning |
| `terra-doctor` runs | PASS: run in the GNOME host session, 10 expected FAILs, exit status 10 |
| Login through GDM | **UNVERIFIED**. Choose "Terra (Meridian)" in GDM, then run `terra-doctor` in a terminal and `cat ~/.local/state/meridian/session.log` |
| Start from a TTY | **UNVERIFIED**. Ctrl+Alt+F3, log in, run `meridian-session`, then `terra-doctor` |
| Environment reaches systemd and D-Bus | **UNVERIFIED**. In the session: `systemctl --user show-environment \| grep -E "WAYLAND_DISPLAY\|MERIDIAN_SOCKET"` |
| Shell crash in the real session | **UNVERIFIED**. In the session: `pkill -9 meridian-bar; sleep 2; systemctl --user is-active meridian-bar.service` |
| Logout stops everything | **UNVERIFIED**. Quit with Super+Shift+E, then on a TTY: `systemctl --user is-active meridian-session.target` should say `inactive` |

### Logout path

Super+Shift+E (or "Log out" in Find) stops the compositor's event loop; the
session script then stops `meridian-session.target` and with it
`graphical-session.target` and every unit that is `PartOf` it.
**UNVERIFIED** on a real session.

## Step 2: render loop

Status: done and measured in nested mode. The real-session loop is rewritten
on the same design but **UNVERIFIED** (no hardware run).

### What changed

- **Draw on demand.** Nothing draws on a schedule. `queue_redraw(reason)` is
  called when a client commits, on input, when the cursor image changes, and
  on focus, layout, mood, wallpaper, lock, layer and output changes. Requests
  that arrive while a frame is in flight are merged.
- **Real session state machine:** `Idle -> Queued -> WaitingForVblank`, back
  to `Idle` or `Queued`. When a redraw finds nothing changed, no frame is
  submitted and the state is `WaitingForTimer` for one refresh interval (the
  "estimated VBlank"). Frame callbacks are sent when a cycle ends, so a client
  gets at most one per refresh. The 16 ms polling timer is gone.
- **Nested:** a redraw is requested from the host only when queued. The damage
  tracker is asked whether anything changed; if not, nothing is drawn or
  submitted and frame callbacks follow 16 ms later. If so, the window is
  repainted in full. (Partial repaints by EGL buffer age were tried and
  dropped: the age can only be read while the window is the current GL
  target, which off-screen passes and buffer imports change between frames.
  The failed reads logged an EGL error per frame and forced full repaints
  anyway.)
- **Clients are flushed after every event-loop pass**, not only after a
  frame. Found by measuring: with on-demand drawing a starting client waited
  forever for replies, and the lock screen never came up.
- **Effect flags** in `[effects]`: `rounded-corners`, `shadows`,
  `direct-scanout`. With rounded corners off, windows are drawn straight from
  their surfaces: no off-screen texture, no shader. With shadows off, no
  shadow element exists. Direct scanout stays off by default. There is no
  blur.
- **Wallpaper:** the landscape is painted on a worker thread once per output
  size and theme, uploaded once, and reused as a plain texture. The shader
  draws it until the texture arrives.
- **Real session:** the fastest refresh rate at the preferred resolution is
  chosen; the lock watchdog moved to its own 1 s timer (a locked idle screen
  draws no frames).

### Measurements (nested, release build, same script)

| Measure | Before (`main`) | After |
|---|---|---|
| Redraws per second, idle | 119 | 0.04 |
| Redraws that found nothing changed, per second | 0 (never checked) | 0.16 |
| Frame callbacks per second, idle | 540 | 0.8 |
| Compositor CPU, idle 60 s (`/proc`) | 3.53% | 0.08% |
| Compositor CPU, locked 15 s | 2.67% | 0.00% |
| Redraws per second, locked | 119 | 0 |
| Frame time p50 / p95, idle | 0.23 / 0.42 ms | 0.04 / 0.04 ms |
| Frame time p95 / max while the pointer moves over the window | not separated | 2.06 / 18.5 ms |
| EGL errors in the log | 0 | 0 (156 with the buffer-age attempt) |
| Tests | 35 pass | 38 pass |

The idle redraws that remain are one client commit every few seconds (the
bar's clock and tray).

### Not done or not verified

- **Real session:** the whole state machine, the refresh-rate choice and the
  estimated-VBlank timer. Verify with
  `MERIDIAN_STATS=$HOME/tty.csv meridian-session`, 60 s idle, then drag a
  window for 10 s; idle rows should show about 0 redraws and `cpu_percent`
  near 0, drag rows a `frame_p95_ms` under the refresh interval (8.3 ms at
  120 Hz).
- **Frame hitches:** single frames of 18 to 23 ms happen while windows open
  or the pointer first moves in. Cause not yet found; candidates are the
  first title-bar paint (font loading in pango) and texture creation.
- **Which wallpaper path drew a frame** is not logged, so "texture, not
  shader" is unconfirmed beyond the picture looking right.
- **Rounded corners still use an off-screen pass per window when on.** Its
  cost is inside the 0.04 to 0.2 ms frame times above, so it was left alone.
- **Animations:** the compositor has none. The dock's slide honours reduced
  motion with a zero duration.
- **Moving a window:** still not measurable here.

## Step 3: required services

Status: written; most of it verified in nested mode or on a private D-Bus
session with the real helper programs. Nothing verified inside a real
session yet.

| Item | Before | After | How it was checked |
|---|---|---|---|
| Clipboard persistence | **MISSING**: `wl-paste` says "Nothing is copied" once the source app exits | **WORKS**: text still pastes after the source exits; primary selection works | Nested, `wl-copy` / `wl-paste`, `wl-clip-persist` from the Arch package running on the new `ext-data-control` / `wlr-data-control` protocols |
| XWayland | **MISSING**: X11 apps cannot start | **WORKS** nested: `glxgears` opened and ran at 120 FPS | `xwayland-satellite :12` from the Arch package against the nested compositor (needed the new `viewporter` protocol) |
| Portals | **BROKEN**: no config, no backend chosen | **WORKS** for file chooser and settings; screenshot and screencast **MISSING** | Private bus with `XDG_CURRENT_DESKTOP=Meridian` and our `meridian-portals.conf`: `FileChooser.OpenFile` opened the GTK dialog as a window in the compositor, `Settings.Read` answered, `Screenshot` is not offered |
| Notifications | Partial: body only | **WORKS**: capabilities `body`, `actions`, `icon-static`; expiry, replace-by-id, critical urgency, close-by-call | Private bus, `gdbus call` and `gdbus monitor`: `NotificationClosed(1, 1)` after expiry, `(2, 3)` after `CloseNotification`; screenshot shows the critical card with its buttons 4 s after a 2 s timeout |
| Tray | **MISSING** | **WORKS** for showing items | Private bus, scripted StatusNotifierItem: registered item listed by the watcher, icon in the bar (screenshot), removed when the app quit; 20 appear/vanish cycles left the bar running, no items, PSS 83,320 -> 83,352 kB |
| polkit agent | **MISSING** | Unit added, **UNVERIFIED** | `meridian-polkit-agent.service` starts the first installed agent. Verify in a session: `pkexec true` should ask for the password |
| PipeWire / WirePlumber | Present on the system | Wanted by the session target, **UNVERIFIED** | Verify in a session: `terra-doctor` (Audio section) |
| Keyring | **MISSING** in a session | Secret portal routed to gnome-keyring, **UNVERIFIED** | gnome-keyring is D-Bus activated and unlocked by the login manager's PAM setup. Verify: `terra-doctor` (Authentication section) |
| `terra-doctor` | n/a | **WORKS** | Run in the host session; exit status equals the number of FAILs |

### What changed

- **Compositor protocols:** `ext-data-control`, `wlr-data-control`,
  `primary-selection`, `viewporter`.
- **Session units** (each skipped when its program is not installed):
  `meridian-clipboard.service` (`wl-clip-persist`),
  `meridian-xwayland.service` (`xwayland-satellite`),
  `meridian-polkit-agent.service` (first installed agent). The target also
  wants `pipewire.socket`, `pipewire-pulse.socket`, `wireplumber.service`.
- **`DISPLAY`:** the session script picks a free X display number and exports
  it; the compositor passes it to systemd and D-Bus and only strips `DISPLAY`
  from child processes when nested (where it is the host's).
- **`meridian-portals.conf`:** GTK backend by default, gnome-keyring for
  secrets, screenshot / screencast / remote desktop switched off.
- **Notifications:** actions as buttons, `ActionInvoked`, the default action
  on a click, urgency (critical never expires).
- **Tray:** the bar owns `org.kde.StatusNotifierWatcher`, shows each item's
  icon (theme name or pixels) and title, forwards a left click as `Activate`,
  and draws the item's dbusmenu in its own small window on a right click. All
  D-Bus calls are asynchronous.
- **Package dependencies:** `wl-clip-persist`, `xdg-desktop-portal` and
  `xdg-desktop-portal-gtk` are now required; `xwayland-satellite`,
  `polkit-gnome`, `gnome-keyring`, `pipewire-pulse` and the Qt Wayland
  plugins are optional with a reason each.

### Not done or not verified

- **Screenshot and screencast portals:** no backend can capture this
  compositor. The compositor implements no screen-copy protocol, which
  `xdg-desktop-portal-wlr` would need. The Print key still saves a screenshot.
- **`ActionInvoked` and tray clicks/menus:** need a pointer click. The menu
  parser is unit-tested; the menu window has never been seen.
- **XWayland scale:** only checked at scale 1 nested. HiDPI is unverified.
- **Everything as real session units:** verify with `terra-doctor`.

## Step 4: crash resilience

Status: done for what can be exercised nested; all checks below were run.

### What changed

- **No `unwrap` or `expect` left in the compositor's non-test code**
  (10 before, 0 after; counted with `grep` over `meridian-comp/src`). Missing
  seat devices return early, poisoned locks fall back to a default, and a
  client without our per-client data gets a shared spare instead of a panic.
  Indexing was reviewed: the three remaining `[...]` sites index fixed-size
  arrays or values bounded on the line above.
- **Panic hook:** a panic writes
  `~/.local/state/meridian/panic-<unix time>.log` with the message, location
  and a backtrace, and the same text goes to the session log.
- **IPC state has `locked`**, so tests and tools can see the lock state.
- **`scripts/abuse-test.sh`:** starts a nested compositor and mistreats it.

### Verification

| Check | Result |
|---|---|
| Deliberate panic (debug build, `MERIDIAN_TEST_PANIC=1`) | PASS: `panic-*.log` written with message, `main.rs:148` and backtrace; exit status 101 |
| 30 clients sending 4 kB of random bytes on the Wayland socket | PASS: compositor alive |
| Random bytes, invalid JSON, an unknown action and a 2 MB line on the IPC socket | PASS: compositor alive, a normal client is still answered |
| 5 windows whose client is killed with SIGKILL | PASS |
| Bar, dock, desktop icons and Find killed with SIGKILL (as plain children) | PASS: compositor and the open app survive each |
| Dock, desktop icons and Find as transient systemd units with the shipped settings, killed with SIGKILL | PASS: each `active` again within 3.5 s, `NRestarts=1` (the bar was checked in step 1) |
| Lock program killed while locked | PASS: `locked` stays true immediately after, the program is restarted, still locked |
| Focus request over IPC while locked | PASS: no window gets focus |
| Crash reports after the whole abuse run | PASS: none written |

`scripts/abuse-test.sh` exits 0 with 14 PASS lines.

### Not done or not verified

- **Panics inside Smithay or drivers** cannot be audited from here; the hook
  will at least record them.
- **The notification daemon as a unit** was not restart-tested: in the host
  session another daemon owns the bus name, so ours exits at once.
- **Malformed but well-typed protocol use** (for example absurd sizes or
  thousands of surfaces) is not covered by the random-bytes test. That
  belongs with the client-server tests in step 7.
- **Restart in a real session** with the installed units: see step 1.

## Step 5: power, lock, idle, resume

Status: written and tested nested; everything that needs logind, DRM or
real sleep is **UNVERIFIED** (commands below).

Since 2026-11-29 COSMIC and niri source code is used as reference (not as a
dependency): before writing each part I read how cosmic-comp 1.11 and niri
26.04 handle it. See `REFERENCE.md`.

### Reference benchmark (nested, release builds, built from source)

`scripts/bench-nested.sh`: each compositor as a window in GNOME, one
alacritty window inside, isolated config folders, 60 s idle sample of the
compositor process only. One run each, same machine, same hour.

| Compositor | CPU | Wakeups/s | RSS | PSS |
|---|---|---|---|---|
| meridian-comp (`main`, ae3bdf7) | 0.05% | 3.1 | 283 MB | 59 MB |
| niri v26.04 (default config) | 0.17% | 17.1 | 301 MB | 74 MB |
| cosmic-comp epoch-1.11.0 (built-in defaults) | 0.13% | 10.3 | 316 MB | 82 MB |

Read with care: one run each; niri and cosmic-comp do more (animations,
more protocols, cosmic-comp had no system config); part of the Meridian run
overlapped a `cargo build`. It says our idle loop is not worse than theirs.
It says nothing about the real session or about dragging windows.

A paired re-run of `main` and this step's build later read 0.00% CPU and 0
wakeups/s for both: the host window was evidently not being drawn (hidden),
so it only shows that the idle timer adds no wakeups of its own.

### What changed

- **Idle (`meridian-comp/src/idle.rs`):** new `[idle]` config section:
  `screen-off-after = 600`, `lock-after = 900` (seconds, 0 = never),
  `lock-before-sleep = true`. Input only stores a timestamp; one timer is
  armed for the next deadline and dropped once screens are off and the
  session is locked, so a dark locked machine never wakes up. Deadline logic
  is a pure function with unit tests.
- **Protocols:** `ext-idle-notify-v1` (activity reported once per event-loop
  pass, as niri does) and `zwp-idle-inhibit-v1` (a video player keeps the
  screens on; the idle clock restarts when the inhibitor goes away).
- **Screens off (TTY):** DRM surfaces are cleared; the next frame turns them
  on in one atomic commit (niri's approach). No drawing while off; a monitor
  plugged in while off stays dark. Any input turns them on.
- **logind (`meridian-comp/src/logind.rs`, worker thread, real session
  only):** a sleep *delay* inhibitor; on `PrepareForSleep(true)` the session
  locks and the inhibitor is released once the lock screen covers every
  monitor (at most 3 s). On wake: new inhibitor, screens on, every monitor's
  draw cycle reset (a VBlank pending at suspend never arrives; cosmic-comp
  issue #2096 is that bug), connectors rescanned. `loginctl lock-session`
  locks; `LockedHint` is set on lock and unlock. Neither cosmic-comp 1.11 nor
  niri 26.04 handles `PrepareForSleep` (cosmic-comp issue #2078).
- **Pending lock:** from the moment we start the lock program the screen is
  blank and input reaches no window (a password typed right after waking
  cannot land in a chat window). If the lock program has not locked after
  5 s, the desktop comes back and an error is logged, so a broken lock
  program cannot leave a black screen.
- **Unlock now broadcasts state**, so the bar sees `locked: false`.
- **Test aid:** debug builds of `meridian-lock` unlock by themselves after
  `MERIDIAN_LOCK_TEST_UNLOCK_MS`. Release builds ignore it.
- **`scripts/lock-cycle-test.sh`** (20 cycles) and **`scripts/bench-nested.sh`**.

### Verification (nested)

| Check | Result |
|---|---|
| 20 lock/unlock cycles (`scripts/lock-cycle-test.sh`) | PASS: 20/20; compositor PSS 58.9 MB before and after, open fds 34 before and after, CPU 0.00% idle after, no lock program left |
| Idle timers at 4 s / 7 s | PASS: screens off at 4.000 s, lock at 7.000 s, next lock 7.0 s after the unlock |
| Protocols advertised (`wayland-info`) | PASS: `ext_idle_notifier_v1` v2, `zwp_idle_inhibit_manager_v1` v1, `ext_session_lock_manager_v1` v1 |
| Tests / clippy | 44 tests pass (2 new); clippy clean |

A first run of the cycle test failed 19/20: the compositor starts the
`meridian-lock` next to its own binary, which was a stale release build
without the test hook. The script now puts both binaries side by side. A
suspected single-instance race in `meridian-lock` was tested and did not
reproduce (20/20 without a fix), so no change was made for it.

### Not done or not verified

All **UNVERIFIED**, real session only:

- Lock before sleep: log in to Terra, run `systemctl suspend`, wake. Expect
  the lock screen at once and in `~/.local/state/meridian/session.log`:
  `the system is going to sleep`, `session locked`, `the system woke up`.
  `systemd-inhibit --list` must show a `Terra ... sleep ... delay` line
  before suspending.
- Screens off: set `screen-off-after = 10` in `~/.config/meridian/config.toml`,
  wait 10 s; the monitors must go into standby and wake on a key press.
- `loginctl lock-session` locks; `loginctl show-session $XDG_SESSION_ID -p LockedHint`
  says `yes` while locked.
- Idle inhibit: play a video in mpv full screen with `screen-off-after = 10`;
  the screens must stay on.
- Hybrid GPU: the external monitor on the NVIDIA GPU is still dark in the
  TTY backend (single GPU); not part of this step.

## Step 6: protocol coverage

Status: 12 protocols added and the popup grab written; two checked
end-to-end from a test client, the rest only advertised (commands below).

### Coverage (globals advertised, nested, `wayland-info`)

niri v26.04 and cosmic-comp epoch-1.11.0 were built from source and listed
the same way, as reference. Before this step we advertised 18 globals, niri
40, cosmic-comp 57. Now 30.

| Protocol | Before | Now | niri | cosmic | Why it matters |
|---|---|---|---|---|---|
| xdg-shell popup grabs | no | yes | yes | yes | menus close on an outside click |
| xdg-activation-v1 | no | yes | yes | yes | links and notifications focus the right window |
| wp-presentation | no | yes | yes | yes | video players time their frames |
| cursor-shape-v1 | no | yes | yes | yes | apps name a cursor; real session draws it |
| pointer-constraints-v1 | no | yes | yes | yes | pointer lock: games, Blender, VMs, browsers |
| relative-pointer-v1 | no | yes | yes | no | raw mouse motion for the same apps |
| keyboard-shortcuts-inhibit-v1 | no | yes | yes | yes | VMs and remote desktops get every key |
| text-input-v3 / input-method-v2 | no | yes | yes | yes | input methods (fcitx5, ibus) |
| xdg-foreign-v2 | no | yes | yes | yes | portal dialogs attach to the app window |
| single-pixel-buffer-v1 | no | yes | no | yes | cheap solid surfaces (GTK) |
| security-context-v1 | no | yes | yes | yes | sandboxed apps lose privileged protocols |
| fractional-scale-v1 | no | no | yes | yes | needs fractional output scaling first |
| image-copy-capture / screencopy | no | no | wlr | ext | screenshots and screen sharing: own step |
| output-management (wlr) | no | no | yes | yes | display tools (kanshi, wdisplays) |
| foreign-toplevel-list / wlr | no | no | yes | ext | task bars; our dock uses IPC |
| ext-workspace-v1 | no | no | yes | yes | workspace widgets; our bar uses IPC |
| pointer-gestures, tablet-v2 | no | no | yes | yes | touchpad pinch in apps, drawing tablets |
| virtual keyboard / pointer | no | no | yes | partly | automation; privileged, deliberately left out |

Policies, written after reading niri's handlers (REFERENCE.md):

- **Popup grab** only for the window that has the keyboard, or for a shell
  surface (bar menus); otherwise the popup is dismissed. Never while locked.
- **Activation** only for a token whose serial is no older than the app's
  last keyboard or pointer focus, and within 10 s. Tokens without a serial
  ("urgent") are refused: there is no urgency indicator yet.
- **Shortcuts inhibit** granted at once; Ctrl+Alt+F-keys still switch VT.
- **Security context**: clients on a sandbox socket do not see layer shell,
  session lock, data control (both), input method, or the security-context
  manager itself. Before this step every app, sandboxed or not, could read
  the clipboard through data-control and lock the session.

### Bug found: a new window's first frame

`space.refresh()` ran only at the end of `after_frame`, after drawing. A
window opened since the previous frame was drawn but not yet known to be on
the output, so its first frame got **no frame callback and no presentation
feedback**. A client that waits for the callback stalled until something
else caused a redraw (5 s in the test). Found with the new test client
(server trace: the commit arrived, a frame was drawn, nothing was sent back).
Fix: refresh the space right before drawing, in both backends. This may be
part of the open finding "18 to 23 ms frames when windows open"; that is
**UNVERIFIED** (it needs a frame-time measurement in the real session).

### Verification (nested)

| Check | Result |
|---|---|
| `scripts/protocol-check.sh`: security context | PASS: sandboxed client sees 24 globals (normal socket 30); none of the 6 privileged ones |
| `scripts/protocol-check.sh`: presentation | PASS: 5/5 frames presented (refresh 0 = unknown, correct nested). FAIL before the `space.refresh` fix |
| Globals (`wayland-info`) | 18 -> 30 |
| 20 lock/unlock cycles | PASS: 20/20; PSS 63.6 -> 63.7 MB; fds 33 -> 33 |
| Idle, 60 s, compositor only | 0.00% CPU, 0.1 wakeups/s, PSS 64.1 MB |
| Tests / clippy | 44 pass / clean |

Baseline PSS is about 5 MB higher than in step 5 (58.9 to 63.6 MB, one run
each). Plausibly the new protocol state; not investigated further.

`meridian-testclient` is a new development-only crate (not packaged). It
drives protocols from the client side and is the start of step 7's
client-server tests.

### Not done or not verified

**UNVERIFIED**: these need a person. The first hand test (2026-11-29) went
wrong for a reason in the test, not the code: the nested window shared the
real desktop's D-Bus session, so `xdg-open` handed the link to the Firefox
already running on the real desktop. Two new tools fix that:

- `scripts/nested-session.sh`: nested Terra with its own D-Bus session and
  config folder; apps started inside open inside.
- `scripts/nested-session.sh test NAME`: one interactive test from
  `meridian-testclient`, which opens coloured windows, prints what to click
  or press, and prints PASS or FAIL.

| What | Command | Status |
|---|---|---|
| App menus (open, hover, click, close) | `scripts/protocol-check.sh` (menu) and Text Editor driven by synthetic input | PASS: automatic; in Text Editor hover highlights, a click runs the item (Check Spelling toggled) |
| Focus hand-over (activation) | `scripts/nested-session.sh test activation` | user: PASS |
| Shortcuts to a VM | `scripts/nested-session.sh test shortcuts` | user: PASS |
| Pointer lock | `scripts/nested-session.sh test pointer-lock` | user: FAIL (pointer moved 221 and 412 times while locked); fixed in PR #19, re-test pending |
| Input method | `scripts/nested-session.sh ime` (fcitx5 now installed) | needs a person; start-up checked: fcitx5 binds input-method-v2, no errors |
| Cursor shapes | real session only | cannot be tested nested |
| Flatpak security context | `flatpak run` any app inside a real Terra session | not tried |

**Synthetic input for tests.** Development builds of the compositor accept
a `debug-pointer` IPC request (move to a point in a named window, press or
release a button) that goes through the same code as a real mouse. Release
builds ignore it, so nothing on the IPC socket can click for you in a real
session. With it, `meridian-testclient menu` checks app menus end to end.

Two IPC bugs found while building it: a client that wrote a request and
closed at once lost the request, twice over (the server bailed out when the
greeting could not be sent, and it reported the close before parsing what
had arrived). Both fixed; unit test added.

Also changed after the first hand test: a pointer lock is released whenever
keyboard focus moves to another window (Alt+Tab, Mod+Q, a space switch), and
only the window with the keyboard can lock the pointer. Without this a game
that locks the pointer could leave you with no way to move it out.

### Window menu and focus (follow-up, 2026-11-30)

The hand test's "menus need work" turned out to be the bar's fake app menu
(File, Edit, View, Window labels that did nothing). App menus inside apps
were verified working with synthetic input (Text Editor: hover highlights,
a click toggles Check Spelling). The owner chose a **window menu**: click
the app name in the bar for New Window (when the app's desktop file offers
it), Minimize, Maximize/Restore, Move to Space, Close. Each action names its
window by id (`Request::Window`), because the menu holds the keyboard when
an item is clicked.

Bugs found while driving it with synthetic input, all fixed:

| Bug | Effect | Fix |
|---|---|---|
| Menus of the bar, dock and Find were never kept on screen | the window menu opened partly off the left edge | unconstrain layer-shell popups when their parent is set |
| Window menus were kept on the first monitor only | wrong place on a second monitor | use the window's own monitor |
| A closed menu kept the keyboard until the next input event | after Minimize or Close from a menu, no window had focus | on popup destroy, end the stale grab and refocus |
| Focus on the bar or dock (which never type) stayed there | same symptom after any bar menu | hand focus back to the top window |
| "Focused window" was empty while a menu or the bar had the keyboard | the bar hid the app name while its own menu was open | resolve menus to their window; keep the last shown window |
| The bar rebuilt an open menu on every state change | could keep GTK from finishing the close | apply updates once the menu has closed |
| Bar aborted when the session bus went away | crash at logout or bus restart | own the tray name with a RequestName call, not gio-rs's name-lost callback |
| Nested mode never passed cursor shapes to the host | no pointer change in the dev window | pass named cursors to the host window |

Verification (nested, debug compositor, synthetic input, Text Editor plus
the bar): hover shows the highlight and tooltip; the menu opens fully on
screen, solid Terra panel; New Window opens a second window that gets focus;
Minimize gives focus to the other window within 1 ms of the menu closing;
the reopened menu says Restore after Maximize; Move to Space 2 moves the
window and nothing on space 1 is reported focused; the tray name is owned
and nothing panics when the session bus ends. `scripts/protocol-check.sh`
(security context, presentation, menu) PASS; 20 lock/unlock cycles 20/20;
45 tests pass; clippy clean.

Not explained: one early run showed the menu open before the click and no
window drawn; it did not reproduce in eight later runs. Smithay logs
"surface missing from known popups" once per menu opening (GTK re-grabbing a
reused popup surface); harmless in every run here, related to cosmic-panel
issue #663.

**Memory measurements:** compositor PSS read 100.6 MB in this run against
63.6 MB in step 6. A breakdown by mapping showed about 70 MB of it is GPU
driver libraries (NVIDIA shader compiler, Mesa LLVM and Gallium), whose share
depends on how many other programs on the host have them loaded. The
compositor's own heap, anonymous memory and binary come to about 30 MB, in
line with step 0. Compare that figure, not total PSS, from now on.

## Performance harness: dragging (2026-11-30)

`scripts/drag-bench.sh` measures what step 0 could not: frame time and CPU
while a window is dragged (#36). It builds `meridian-comp` with the
`synthetic-input` feature into `target/bench` (never packaged), opens one
window with a server-side title bar (`meridian-testclient hold`), waits
15 s idle, then drags the window by its title bar in a circle, 120 motion
events per second for 10 s. A screenshot a quarter turn in shows the window
moved (152 px left and down, as sent).

Baseline (nested, release, `main` at 0c716f0 plus the harness), two runs:

| | Run 1 | Run 2 |
|---|---|---|
| Idle redraws/s | 0.10 | 0.06 |
| Idle CPU (/proc) | 0.60% (first seconds) | 0.07% |
| Drag redraws/s | 118 | 118 |
| Drag frame p50 / p95 / max | 0.14 / 0.35 / 0.68 ms | 0.12 / 0.29 / 0.58 ms |
| Drag CPU (/proc) | 2.70% | 2.70% |

Every feature PR from now on reports these numbers before and after. A
regression is: idle above 0.1 redraws/s or 0.1% CPU, drag p95 more than 10%
worse, or compositor heap+anon more than 5 MB higher after 10 minutes
(`baseline-nested.sh`).

## Feature 1: fullscreen windows (#53, 2026-11-30)

`meridian-comp/src/fullscreen.rs`. A window that asks (F11, a video's
button, or an app that starts fullscreen), `Mod+F`, or "Full Screen" in the
bar's window menu fills its monitor. While the topmost window on a monitor is
fullscreen, the bar and dock are drawn and hit-tested below the windows;
notifications and the lock screen stay above. No title bar, corners or
shadow (drawn straight from the surfaces, so direct scanout stays
possible). Leaving brings back the old place and size. Tiling skips
fullscreen windows.

| Check | Before | After |
|---|---|---|
| `meridian-testclient fullscreen` (start fullscreen, request, IPC flag, leave, Mod+F action) | FAIL: no fullscreen configure | PASS |
| Nested screenshots with the bar: before / fullscreen / after | | window over the bar without title bar; back afterwards |
| Window menu shows "Full Screen" (synthetic click) | | yes |
| `scripts/drag-bench.sh` idle | 0.06 redraws/s, 0.00% CPU | 0.06 redraws/s, 0.00% CPU |
| `scripts/drag-bench.sh` drag frame p50 / p95 / max, CPU | 0.12 / 0.28 / 0.69 ms, 2.7% | 0.15 / 0.27 / 0.67 ms, 2.8% |
| RSS over 10 minutes (`baseline-nested.sh`) | 283 MB (step 0) | 283 -> 284 MB, flat |
| `scripts/lock-cycle-test.sh` | | 20/20, fds 33 -> 33 |
| Tests / clippy / protocol-check | 45 | 46 pass / clean / all PASS |

Known limits: a fullscreen window does not yet silence notifications (that
comes with Focus, feature 5); with several monitors, fullscreen uses the
monitor holding most of the window. Real-session behaviour, including direct
scanout, is **UNVERIFIED**: in Terra, play a video fullscreen in a browser
and check that the bar is hidden and Esc / F11 leaves fullscreen.

## Feature 2: volume, brightness and media keys (#55, 2026-11-30)

`meridian-comp/src/media_keys.rs` (worker thread), `meridian-bar/src/osd.rs`
(display). Design change from the plan: the compositor does the work, not
the bar. `watch_compositor` in the shell programs treats any line that is
not a `State` as a broken connection, so a new event type would have cut
off every running shell program; instead the result travels as an optional
`osd` field in `State` (ignored by older programs), and the keys work even
without the bar.

- Volume/mute/mic: `wpctl` (5% steps, capped at 100%); brightness: sysfs
  for the current value, logind `Session.SetBrightness` on `session/auto`
  (5% steps, never 0); play/pause/next/previous: MPRIS on the playing player.
- Built-in bindings (`MEDIA_KEYS`), kept even when `[keybindings]` replaces
  the defaults, unless the user binds the key. They work while locked.
- The bar shows icon, level bar and the percentage as text, for 1.5 s.
  Created once, shown and hidden, never animated.

| Check | Result |
|---|---|
| Unit tests (brightness steps, backlight, player, built-in bindings, OSD text, first-press rule) | 6 new, pass |
| `scripts/osd-test.sh` (nested, private D-Bus, fake `wpctl`; your audio untouched) | ALL PASS: +5% with the 100% cap asked; level in the state; mute works while locked; play/pause without a player does nothing |
| Screenshots | display at the bottom with "55%"; gone 3 s later |
| Idle (drag-bench) before / after | 0.06 redraws/s both; 0.07% / 0.00% CPU |
| Drag (drag-bench) before / after | **pending**: during these runs the nested window was not visible on the host, so no frames were drawn (the "before" build failed the same way then) |
| `lock-cycle-test.sh` | 20/20, fds 34 -> 34 (one fd more than before this feature: the worker's channel) |
| Tests / clippy / protocol-check | 46 -> 52 pass / clean / all PASS |

**UNVERIFIED** (would change your real volume, brightness or players, so not
run from here): in a Terra session press the volume keys (`wpctl get-volume
@DEFAULT_AUDIO_SINK@` changes by 0.05), the brightness keys
(`cat /sys/class/backlight/*/brightness` changes), and play/pause with a
video playing in a browser.

## Feature 3: XDG autostart (#57, 2026-11-30)

`meridian-comp/src/xdg_autostart.rs`: the freedesktop.org autostart rules
(user folder overrides system folder by file name; `Hidden`,
`X-GNOME-Autostart-enabled=false`, `OnlyShowIn`/`NotShowIn` with
`Meridian`, `TryExec`, field codes and quoting in `Exec`). Folders are read
on a worker thread; in a systemd session each app starts in its own scope
(`systemd-run --user --scope`). Real session only (development builds can
opt in nested with `MERIDIAN_TEST_XDG_AUTOSTART=1`, for the test).
`[session] xdg-autostart`, `xdg-autostart-skip` (default skips
`xapp-sn-watcher.desktop`, which competes with the bar's tray watcher).

On the test laptop 14 of 34 entries in `/etc/xdg/autostart` would start
(the rest are limited to GNOME or KDE), among them `kdeconnectd`, the GNOME
Calls and Chatty daemons, the Evolution alarm notifier and fcitx5.

| Check | Result |
|---|---|
| Unit tests (parsing, every skip rule, quoting, user over system) | 5 new, pass |
| `scripts/autostart-test.sh` (fixture folders, 11 entries) | PASS: exactly the 3 expected start; nested without the switch starts nothing |
| Drag, back to back with its base (media keys) | p50/p95/max 0.18/0.37/0.89 -> 0.20/0.33/0.81 ms; CPU 4.4 -> 4.0% (both higher than this morning's runs: host load) |
| Idle | 0.06 redraws/s, 0.00% CPU |
| `lock-cycle-test.sh` / protocol-check | 20/20, fds 34 -> 34 / all PASS |
| Tests / clippy | 52 -> 57 pass / clean |

**UNVERIFIED**: a real session. Log in to Terra, then
`grep autostart: ~/.local/state/meridian/session.log` lists what started,
and `systemctl --user list-units 'run-*.scope'` shows one scope per app.

## Feature 4: apps follow the mood (#59, 2026-11-30)

New crate `meridian-portal`: an xdg-desktop-portal backend for
`org.freedesktop.impl.portal.Settings`, namespace `org.freedesktop.appearance`
(`color-scheme`, `accent-color`, `contrast`). The mood comes from the
compositor's IPC state; the scheme is dark when the mood's surface colour
has a relative luminance below 0.5 (built in: Morning light, Dusk and Night
dark). `SettingChanged` on every change. D-Bus activated
(`org.freedesktop.impl.portal.desktop.meridian`), ends when the compositor's
socket closes. Packaging: `meridian.portal`, the D-Bus service file, and
`org.freedesktop.impl.portal.Settings=meridian;gtk` in `meridian-portals.conf`;
terra-doctor checks it. Config: `[appearance] app-color-scheme`.

| Check | Result |
|---|---|
| Unit tests (mood to scheme, config choice, luminance) | 3 new, pass |
| `scripts/portal-test.sh` (real xdg-desktop-portal, private D-Bus, nested) | ALL PASS: Night -> color-scheme 1, accent published, Morning -> 2, `SettingChanged` sent, backend ends with the compositor |
| GNOME Text Editor, Night then Morning (screenshots) | dark, then light, live |
| Backend cost | RSS 5.6 MB; 0 CPU ticks over the run |
| Compositor | unchanged apart from the config key |
| Tests / clippy | 57 -> 60 pass / clean |

**UNVERIFIED** (needs the installed package in a real session): with Terra
in Night, `gdbus call --session --dest org.freedesktop.portal.Desktop
--object-path /org/freedesktop/portal/desktop --method
org.freedesktop.portal.Settings.ReadOne org.freedesktop.appearance
color-scheme` prints `uint32 1`, and Firefox / GNOME apps are dark.

## Feature 5: notification list and Focus (#61, 2026-11-30)

`meridian-notify` keeps the most recent notifications (`history.rs`, in
memory only, newest first, a replacement takes its id's place) and the Focus
flag; its own D-Bus interface `org.meridian.Notifications` gains
`GetHistory`, `Dismiss`, `ClearHistory`, `GetFocus`, `SetFocus` and the
signals `HistoryChanged`, `FocusChanged`. With Focus on only critical
notifications pop up; the rest count as unread. `SetFocus` from the bar is
written to the config (`write_setting`), and a config change is picked up
through the compositor's `config_generation`. Apps that close a notification
take it out of the list too.

The bar's bell (`meridian-bar/src/notifications.rs`) is now a menu button
with a panel: "Notifications", a Focus switch, the list (app, time, summary,
body, a dismiss button with an accessible name), "Clear all"; "No
notifications" when empty. The bell shows `notifications-disabled-symbolic`
and the tooltip starts "Focus on:" while Focus is on.

Found and fixed while testing: the bell's state object was dropped right
after creation (callbacks only held weak references), so nothing reacted;
the panel took the system GTK theme's colours (light-blue text, a dark
switch on Terra's light surface) until every colour was set from the mood's
tokens.

| Check | Result |
|---|---|
| Unit tests (list limit, replacement, dismiss/clear, history 0, Focus by urgency, tooltip words) | 5 new, pass |
| `scripts/notifications-test.sh` (private D-Bus, nested, bar + notify) | ALL PASS: pops up and listed; Focus saved in the config; with Focus a normal one does not pop up but is listed; a critical one still pops up |
| Bell pixels with Focus off / on | differ (crossed-out bell) |
| Panel screenshot | Terra surface, readable text, accent switch |
| Compositor | unchanged |
| Tests / clippy | 60 -> 65 pass / clean |

Not in this version: action buttons in the list (they stay on the pop-ups).
A critical pop-up (Overlay layer) covers the top of the open panel.
**UNVERIFIED** in a real session: click the bell, switch Focus, then
`grep focus ~/.config/meridian/config.toml` shows `focus = true`.

## Feature 6: window snapping (#63, 2026-12-13)

`meridian-comp/src/snap.rs`. Dragging a window so the pointer comes within
`edge-threshold` (8) pixels of the left or right edge of a monitor gives it
that half; the top edge maximizes; near a corner (a fifth of the edge) gives a
quarter. While dragging, an outline below the dragged window shows the target:
an accent fill at 18 % and a 2 px accent ring (a new ring mode in the shape
shader, so the border does not depend on colour alone). Dragging a snapped or
maximized window more than 6 px takes it out of its zone with its old size,
held at the same point of its title bar. `Mod+Left` / `Mod+Right` snap to a
half, `Mod+Up` maximizes, `Mod+Down` restores. Maximize (title bar button,
double-click, window menu, client request) now goes through the same code and
uses the window's own monitor instead of always the first. Resizing a snapped
window by hand ends the snap. Only in the floating layout; fullscreen windows
are left alone. Config: `[snapping] enabled`, `edge-threshold`, `quarters`.

| Check | Before | After |
|---|---|---|
| Unit tests (zone per pointer position, threshold, quarters off, second monitor, zones tile the area for 500 random sizes, drag-out grab point) | | 6 new, pass |
| `meridian-testclient snap` (synthetic drags + keyboard actions, nested debug build) | no snapping | PASS: left half 640x758, back to 400x300 when dragged out, top-left quarter, top edge maximized, restore keeps the size from before the first snap, snap-left/right/maximize/restore, a click on a snapped title bar leaves it snapped |
| Screenshots mid-drag | | outline on the left half and on the top-left quarter, below the dragged window |
| `scripts/drag-bench.sh` idle | 0.06 redraws/s, 0.00 % CPU | 0.06 redraws/s, 0.07 % CPU (one stray tick in 15 s, no redraw) |
| `scripts/drag-bench.sh` drag frame p50 / p95 / max, CPU | 0.28 / 0.53 / 0.80 ms, 4.9 % | 0.22 / 0.37 / 0.74 ms, 4.5 % |
| `scripts/lock-cycle-test.sh` | 20/20, fds 34 -> 34 | 20/20, fds 34 -> 34 |
| RSS over 10 minutes (`baseline-nested.sh`) | 283 -> 284 MB (feature 1) | 278 -> 277 MB over 10 minutes, flat; locked 0.00 % CPU |
| Tests / clippy / shellcheck | 65 | 71 pass / clean / clean |

Found and fixed while testing: a window dragged from a quarter straight to the
top edge forgot its size from before the first snap (the client had not yet
redrawn at the old size, so the quarter size was saved). The drag now keeps
the size it took the window out of the zone with.

Known limits: no animation into the zone; dragging to an edge between two
monitors snaps on the monitor under the pointer; keyboard snapping does not
move a window to the next monitor. Clients that ignore the configured size
(the bench's test window) keep their own size at the zone's corner.
**UNVERIFIED** in a real session: drag a terminal's title bar to the left
edge; the outline must appear and the terminal fill the left half on release.

## Still broken (running list)

Ranked by expected user impact; re-ranked as measurements come in.

1. The real session has never run on hardware. Its render loop, the systemd
   session, every session unit and the logout path are unverified.
2. No screenshot or screencast portal (step 3).
3. Occasional 18 to 23 ms frames when windows open (step 2). Step 6 fixed
   a missing first-frame callback for new windows that may be the cause; unmeasured.
4. Lock screen unlock path never tested with a real password.
5. Popup grabs, activation, pointer lock, shortcut inhibit and input
   methods are written but untested by hand (step 6). Screen capture,
   output management and fractional scaling are still missing.
6. Tray menus, notification action clicks and the polkit agent are untested.
7. Idle, sleep and lock-before-suspend are written but never run in a real session (step 5).
