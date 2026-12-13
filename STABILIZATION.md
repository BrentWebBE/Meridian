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

## Audit fixes (P0/P1, 2026-11-30)

The audit (issue #40) found two P0 and five P1 problems. They are fixed
before any new feature.

### Lock ownership, isolation, fail closed (#20, #21, #22)

One cause: the lock had no owner and no single "enter locked mode" step.
`meridian-comp/src/lock.rs` now has both:

- **One owner.** While a lock program holds the lock, another client's lock
  request is answered with `finished`. A new lock is accepted only when the
  owner is gone, and then only from a `meridian-lock` process the
  compositor started (checked by process id). While we wait for our own lock
  screen (idle, sleep, `loginctl`), other programs cannot lock first.
- **Entering the lock** closes menus and their grabs, ends keyboard and
  pointer grabs, releases pointer locks, and moves pointer focus to the lock
  surface (or nothing). Layer surfaces cannot take the keyboard while locked,
  and pointer constraints are ignored.
- **Fails closed** (owner's decision): if the lock program crashes or does
  not start within 5 s, the session stays locked and blank, one watchdog
  restarts it with growing pauses (1, 2, 4 ... 30 s), and a message in the
  mood's colours says to use Ctrl+Alt+F3. Before sleep the compositor still
  waits at most 3 s, then sleeps with the screen blank and locked.

| Check | Before (main) | After |
|---|---|---|
| `meridian-testclient lock-takeover` | FAIL: a second client got the lock and its unlock ended the session lock | PASS |
| `meridian-testclient lock-isolation` (debug build) | FAIL: the window kept pointer focus; a layer surface got the keyboard | PASS: only the lock surface gets input, a click lands on it |
| `scripts/lock-fail-closed-test.sh` (no `meridian-lock` anywhere) | FAIL: unlocked after 12 s | PASS: locked after 12 s, 3 restart attempts, hint on screen |
| `scripts/lock-cycle-test.sh` | | 20/20; PSS 79.0 -> 79.3 MB; fds 33 -> 33; no lock program left |
| Idle, 60 s, `baseline-nested.sh` (QUICK) | 0.04% CPU, 0.06 redraws/s | 0.00% CPU, 0.02 redraws/s |
| Tests / clippy | 45 pass / clean | 47 pass / clean |

Not verified: a real crash of `meridian-lock` in a real session
(**UNVERIFIED**: in a Terra session press Super+L, then from another
console `pkill -9 meridian-lock`; the screen must stay locked and the lock
screen must come back within a few seconds).

### Keyboard layout typo (#26)

An unknown `[keyboard]` layout, variant or option made `meridian-comp` exit
with status 1 before its socket existed (from a login manager: straight back
to the greeter). Now it logs the error and tries the system default keymap,
then plain US (`keymap_candidates` in `meridian-comp/src/state.rs`).

| Check | Before (main) | After |
|---|---|---|
| `scripts/keyboard-fallback-test.sh` (`layout = "zz-not-a-layout"`) | FAIL: exit status 1, no socket | PASS: socket up, error logged |
| Unit test `a_broken_keymap_falls_back...` | | pass |
| Idle 60 s (QUICK baseline, seconds without input) | 0.04% CPU | 0.04% CPU (startup-only change) |

Known limitation: the error is only in the session log; nothing on screen
says the layout fell back yet.

### Lock screen PAM handling (#24)

- PAM's messages for the user are shown on the lock screen (never logged),
  and the outcome is classified: wrong password, locked out by pam_faillock,
  password expired (`NEW_AUTHTOK_REQD`), account expired.
- One "checking" flag shared by every monitor's window: only one PAM check
  at a time.
- Power buttons (owner's decision: keep them) call logind's `Suspend`,
  `Reboot`, `PowerOff` over D-Bus with `interactive=false`, so polkit rules
  apply, instead of running `systemctl`.

| Check | Result |
|---|---|
| Unit tests for the outcome classification and texts | 5 pass |
| `scripts/lock-cycle-test.sh` | 20/20, PSS 64.5 -> 66.6 MB, fds 33 -> 33 |
| `sudo scripts/pam-test.sh` on the test laptop (owner ran it, 2026-11-30) | PASS: right password Accepted; with a faillock lockout the right password gives LockedOut and PAM's "The account is locked due to 3 failed logins. (10 minutes left to unlock)" is shown; expired password gives PasswordExpired with PAM's "You are required to change your password immediately" |

Finding from the hardware run: the lock screen runs as the user, so
pam_faillock can only count its failures when `/run/faillock/<user>`
already exists (the folder is root's). For a brand-new account the first
run counted nothing; on the owner's account the file exists (owned by the
user), so three typos at the lock screen do lock the account for 10 minutes,
as the audit said. The lock screen now says so instead of "password not
right".

Not fixed: `PasswordEntry::text()` returns a GLib string copy of the
password that we cannot wipe (our own copy is zeroized; GTK keeps the entry
text in its secure buffer).

### Session script and other sessions (#23)

`packaging/session/meridian-session` stopped `graphical-session.target` and
unset `WAYLAND_DISPLAY` and the `XDG_*` variables in the user's systemd
manager, which every session of that user shares. Now:

- if another graphical session is already running (its
  `graphical-session.target` is active and ours is not), Terra runs without
  `--session` and changes nothing in systemd;
- on exit it stops only `meridian-session.target`;
- it unsets its variables only while the manager still says
  `XDG_CURRENT_DESKTOP=Meridian`.

| Check | Before (main) | After |
|---|---|---|
| `scripts/session-script-test.sh` (fake systemctl, 10 checks) | 5 FAIL | 10 PASS |
| `shellcheck` | | clean |
| Two real sessions (GNOME on VT2, Terra on VT3, log out of Terra) | | **UNVERIFIED**: on VT2 afterwards, `systemctl --user is-active graphical-session.target` must say `active` and `systemctl --user show-environment \| grep WAYLAND_DISPLAY` must show GNOME's value |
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

### Notification daemon limits (#28)

`meridian-notify` opened an icon path given by any app with
`gtk::Image::from_file` on the GTK thread, and nothing an app sent was
bounded. Now:

- icon files are read on a worker thread, only if the opened file is a
  regular file of at most 8 MB (`O_NONBLOCK`, so a FIFO does not block);
- PNG and JPEG are decoded with the `image` crate, which reads the pixel
  size first: more than 4096 px a side, or more than 64 MB decoded, is
  refused. SVG is drawn by gdk-pixbuf straight at 64 px. Other formats keep
  the default icon. Not gdk-pixbuf for raster images: version 2.44 (glycin)
  **aborts the process** on a 30000 x 30000 PNG ("GBytes is too small to fit
  the pixbuf's declared width and height"), found while testing this;
- summary 256, body 2048, app name 64 characters, at most 6 actions;
- `replaces_id` and `CloseNotification` work only on the app's own
  notifications: the same D-Bus connection, or the same app name once the
  original sender has left the bus (so `notify-send -r ID` scripts still
  work). Other ids get a new number;
- the event channel to the GTK thread is bounded (256); when it is full,
  new events are dropped with a log line instead of piling up.

`scripts/notify-abuse-test.sh` (nested, debug, private bus), same session:

| Check | Before (main) | After |
|---|---|---|
| Icon `/dev/zero` | daemon RSS grows to **49 GB** (stopped by the script) | ignored, default icon |
| Icon FIFO, 30000 x 30000 PNG, 1 MB body, 100 actions | (daemon already stuck) | ignored or cut, daemon running |
| `notify-send -t 1000` afterwards expires | no (GTK thread stuck) | yes, after 1038 ms |
| Another app replaces notification 5 | yes (id 5) | refused, new id 6 |
| Peak RSS growth over one ordinary notification | 48.8 GB | 2.7 MB |

The daemon's RSS is about 320 MB (debug build) once its first window shows,
with or without this change: that is GTK's renderer, like the bar's 307 MB.
Do not run the script against an old build on a machine with little memory.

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
