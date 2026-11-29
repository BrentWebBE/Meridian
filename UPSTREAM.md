# Upstream map

Terra is moving from a desktop we wrote ourselves (Meridian: our own Smithay
compositor and GTK4 shell clients) to a thin layer on top of mature upstream
components. This file records which upstream components we use, the exact
tags, their licenses, our patches, and what each one replaced.

Rules: depend on upstream instead of copying it; pin release tags, never a
branch; patches go in `patches/` as a numbered series with a one-line reason
each; every component we write ourselves gets a line saying why no upstream
component would do. Licenses are in [LICENSES.md](LICENSES.md).

Status: **Step 0 (map) done, 2026-11-29. No base chosen yet; nothing has been
restructured.** Step 1 (measure the stock upstream sessions) is waiting on the
user's OK to install packages.

## 1. What we have today (v0.15.0, `main` at ae3bdf7)

| Crate or file | Lines | What it does |
|---|---|---|
| `meridian-comp` | 6,313 | Smithay compositor: winit (nested) and TTY/DRM backends, layout, spaces and overview, title bars drawn with cairo/pango, rounded corners and shadows (GLES shaders), procedural wallpaper, `ext-session-lock-v1`, JSON IPC socket, debug stats |
| `meridian-common` | 1,096 | Theme tokens (`resources/themes.toml`, three moods), config file, IPC types, shared GTK helpers |
| `meridian-bar` | 1,113 | Top bar: logo, app name, workspace pebbles, network, volume, battery, bell, clock, StatusNotifier tray with DBusMenu |
| `meridian-launcher` | 1,253 | Find: fuzzy search (nucleo) over apps, actions, files, settings pages; running-apps strip |
| `meridian-dock` | 444 | Dock with three modes: Dock, Auto-hide, Find only (pill) |
| `meridian-notify` | 583 | `org.freedesktop.Notifications` server with actions and urgency; toasts |
| `meridian-settings` | 473 | Settings app: Appearance (moods) and Launching apps (dock mode) |
| `meridian-lock` | 325 | Lock screen UI, PAM check on a worker thread |
| `meridian-desktop` | 141 | Desktop icons (Home, Documents, Projects, Trash) |
| `packaging/session/*` | | `meridian-session` launcher and `meridian.desktop` session entry |
| `packaging/systemd/*` | | `meridian-session.target` and one user unit per shell component, plus wl-clip-persist, xwayland-satellite and polkit agent units |
| `packaging/portals/meridian-portals.conf` | | Portal backend selection |
| `packaging/pam/meridian-lock` | | PAM service file for the lock screen |
| `packaging/bin/terra-doctor` | | Session health check, PASS/FAIL with fix hints |
| `packaging/bin/meridian-polkit-agent` | | Starts an installed polkit agent |
| `packaging/arch/PKGBUILD` | | `meridian-git` package |
| `scripts/*.sh` | | Nested baseline, CPU sampler, client abuse test |
| `docs/design/*` | | Terra and Meridian mockups |

Known state (from `STABILIZATION.md`): the real TTY session has never been
measured on hardware; nested idle CPU is 0.08% after the Step 2 render-loop
fix; lock/unlock with a real password, pointer drag frame times, idle/lock on
suspend, the screenshot portal and multi-GPU are untested or missing.

## 2. Mapping: ours to upstream

Decision key: **REPLACE** = delete ours, use upstream as is (themed through
config). **ADAPT** = use upstream, plus a small piece of our own (config,
theme file, small applet or tool). **KEEP** = ours, because nothing upstream
covers it.

The upstream column names the COSMIC component (candidate A, the default).
Candidate B (niri) equivalents are in section 3. Every decision below is
provisional until the base is approved after Step 1.

| Our component | What it does | Upstream equivalent (repo, license) | Decision | Reason |
|---|---|---|---|---|
| `meridian-comp` core (backends, layout, input, protocols) | Compositing, window management | cosmic-comp (pop-os/cosmic-comp, GPL-3.0-only) | REPLACE | Mature Smithay compositor with multi-GPU support; ours is single-GPU and unmeasured on hardware |
| `meridian-comp/decorations.rs` | 42 px Terra title bars, accent-circle close | cosmic-comp server-side headers drawn with libcosmic (MPL-2.0), styled by cosmic-theme | ADAPT | Colours, radii and header density come from the theme; the exact Terra close-button shape is not a config option. Accept the upstream look unless a measured gap matters |
| `meridian-comp/effects.rs` | Rounded corners, shadows | cosmic-comp: theme `corner_radii`, comp `appearance_settings` (`clip_floating_windows`, `clip_tiled_windows`, `shadow_tiled_windows`), `corner_radius` protocol | REPLACE | Options exist in config at epoch-1.11.0 |
| `meridian-comp/overview.rs`, spaces | Workspace overview | cosmic-workspaces-epoch (GPL-3.0-only) | REPLACE | Upstream equivalent |
| `meridian-comp/lock.rs` + `meridian-lock` + `packaging/pam/meridian-lock` | Session lock, PAM, lock UI | cosmic-greeter's locker (`src/locker.rs`, GPL-3.0-only) started by cosmic-idle (GPL-3.0-only) | REPLACE | Upstream lock with logind and idle integration; ours was never tested with a real password. Themed through cosmic-theme |
| Procedural wallpaper (in `meridian-comp`) | Terra hills, per mood | cosmic-bg (MPL-2.0), `Source::Path` | ADAPT | Small offline tool (`terra-hills`) renders one PNG per mood; cosmic-bg shows it. No per-frame rendering |
| `meridian-comp/ipc.rs`, `stats.rs` | IPC socket, debug stats | cosmic-config (in libcosmic, MPL-2.0) for settings; no stats equivalent in the stock build | REPLACE | Settings go through cosmic-config. Measurement moves to external scripts (Step 1) |
| `meridian-common/theme.rs`, `themes.toml` | Three mood palettes, tokens | cosmic-theme RON palettes (libcosmic, MPL-2.0) | ADAPT | Same hex values expressed as cosmic-theme files; contrast test kept |
| `meridian-common` config, IPC, shell helpers | Shared plumbing | cosmic-config | REPLACE | |
| Mood by time of day | Morning / dusk / night switch | cosmic-settings-daemon auto-switches light/dark at sunrise/sunset (`auto_switch`, `theme.rs`) | ADAPT | Upstream has two modes, Terra has three. Small daemon (`terra-mood`) writes the theme config at the boundaries |
| `meridian-bar` | Top bar | cosmic-panel (GPL-3.0-only) + cosmic-applets: time, workspaces, audio, network, bluetooth, battery, notifications, power, status-area | REPLACE | Configure the "Panel" instance. Gaps to check in Step 4: active app name, Fraunces on clock and workspace numbers (only interface and monospace fonts are configurable), pebble shape |
| `meridian-bar/sni.rs`, `tray.rs` | StatusNotifier tray, DBusMenu | cosmic-applet-status-area | REPLACE | |
| `meridian-dock` (Dock, Auto-hide) | Dock | cosmic-panel "Dock" instance + cosmic-app-list; `autohide` and `autohide_behavior` in `cosmic-panel-config` | REPLACE | Both modes are panel config. Upstream issue #656 (auto-hide fails to unhide on some output layouts) to test |
| `meridian-dock` (Find only) | Slim "Find apps, files, anything" pill | cosmic-panel-launcher-button (icon only) | ADAPT | Closest is a dock panel holding only the launcher button. If the text pill is required, write a small libcosmic applet (MPL-2.0 dependency) |
| `meridian-launcher` (Find) | Super-key search | cosmic-launcher (GPL-3.0-only) + pop-launcher (MPL-2.0; plugins for apps, files, find, calc, windows, web, scripts) | REPLACE | Evaluate in Step 4; restyle via theme, rebind Super. Write a pop-launcher plugin only for something missing (e.g. settings pages) |
| `meridian-notify` | Notification server and toasts | cosmic-notifications (GPL-3.0-only) + notifications applet | REPLACE | |
| (none) | Volume/brightness OSD, polkit prompts | cosmic-osd (GPL-3.0-only; also the polkit agent) | REPLACE | Also replaces `meridian-polkit-agent` |
| `meridian-settings` | Appearance, dock mode | cosmic-settings (GPL-3.0-only) | REPLACE | Mood choice: config written by `terra-mood`; a settings page only if needed later |
| `meridian-desktop` | Desktop icons | cosmic-files desktop mode (`cosmic-files-applet`, started by cosmic-session; GPL-3.0-only) | REPLACE | |
| `packaging/session/*`, `packaging/systemd/*` | Session launcher, target, units | cosmic-session (GPL-3.0-only): `start-cosmic`, `cosmic-session.target`, process supervisor with unlimited restarts and exponential backoff | ADAPT | Reuse upstream supervision. Ours: a `terra.desktop` entry and wrapper that keeps `COSMIC` in `XDG_CURRENT_DESKTOP` (Step 5) |
| `meridian-xwayland.service` | xwayland-satellite | Built into cosmic-comp | REPLACE | |
| `meridian-clipboard.service` | wl-clip-persist | No COSMIC clipboard manager yet (cosmic-applets #1290 open) | KEEP (unit only) | Keep using the Arch package `wl-clip-persist` if clipboard persistence is still wanted; verify cosmic-comp's data-control support first |
| `meridian-portals.conf` | Portal selection | xdg-desktop-portal-cosmic (GPL-3.0-only) + its `cosmic-portals.conf` | REPLACE | |
| (none) | Display configuration | cosmic-randr (MPL-2.0) | REPLACE | |
| (none) | Screenshots | cosmic-screenshot (GPL-3.0-only) | REPLACE | |
| (none) | Login screen | cosmic-greeter on greetd (GPL-3.0-only) | REPLACE | Switching from GDM is a system-wide change; ask first (Step 5) |
| `packaging/bin/terra-doctor` | Health check | none | KEEP | Rewritten for the new stack in Step 7 |
| `packaging/arch/PKGBUILD` | Package | Arch `extra` packages | ADAPT | `terra-desktop` meta-package + small `terra-theme` package |
| `scripts/baseline-nested.sh`, `cpu-sample.sh` | Measurement | none | ADAPT | Rewritten to measure any session from outside |
| `scripts/abuse-test.sh` | Client abuse test against our compositor | none needed | REPLACE (drop) | Tests code we are deleting |
| `docs/design/*` | Mockups | | KEEP | |

What remains ours if A is chosen: theme files, `terra-mood`, `terra-hills`,
possibly a Find-only pill applet, session entry and wrapper, packaging,
`terra-doctor`, measurement scripts. All of it is configuration or small
standalone tools.

## 3. Candidate B (niri) equivalents, for the decision gate

| Role | niri stack | Package on Arch | License |
|---|---|---|---|
| Compositor | niri | `extra/niri` 26.04 | GPL-3.0-or-later |
| X11 apps | xwayland-satellite | `extra` 0.8.3 | MPL-2.0 |
| Bar, notifications, OSD, wallpaper | wayle (wayle-rs/wayle) | not in `extra` | MIT |
| Bar (alternative) | ironbar | `extra` 0.19.1 | MIT |
| Launcher | fuzzel / nwg-drawer | `extra` 1.15.0 / 0.7.6 | MIT / MIT |
| Notifications (alternative) | mako / swaync | `extra` | MIT / GPL-3.0-only |
| OSD (alternative) | swayosd | `extra` 0.3.2 | GPL-3.0-only |
| Idle, lock | swayidle + swaylock / hypridle + hyprlock | `extra` | MIT / BSD-3-Clause |
| Greeter | greetd + tuigreet (or regreet) | `extra` | GPL-3.0-only |
| Portals | xdg-desktop-portal-gnome + -gtk | `extra` | LGPL-2.1-or-later |
| Settings, settings daemon, polkit agent | none from one project; mix of GNOME/others | | |

B is many small projects from different authors with different config
languages; theming Terra across them means one theme per project. A has one
theme system (cosmic-theme) that every component reads.

## 4. Upstream state (checked 2026-11-29)

Arch `extra` ships COSMIC **1.11.0** (built 2026-10-31). Upstream tagged
**epoch-1.12.0** on 2026-11-24, not yet packaged. Because Terra depends on the
Arch packages, the pin should match what Arch ships: `epoch-1.11.0`, moving to
`epoch-1.12.0` when Arch does. libcosmic has no epoch tags; COSMIC apps pin it
by commit (cosmic-applets epoch-1.11.0 uses libcosmic `c0cff4d`), so any
applet of ours would pin that same commit.

| Repo | License | Latest tag (date) | Arch | Last commit | Open issues + PRs |
|---|---|---|---|---|---|
| pop-os/cosmic-comp | GPL-3.0 | epoch-1.12.0 (2026-11-24); epoch-1.11.0 (2026-10-20) | 1.11.0 | 2026-11-20 | 1124 |
| pop-os/cosmic-session | GPL-3.0 | epoch-1.12.0 | 1.11.0 | 2026-11-24 | 71 |
| pop-os/cosmic-panel | GPL-3.0 | epoch-1.12.0 | 1.11.0 | 2026-11-24 | 217 |
| pop-os/cosmic-applets | GPL-3.0 | epoch-1.12.0 | 1.11.0 | 2026-11-24 | 394 |
| pop-os/cosmic-launcher | GPL-3.0 | epoch-1.12.0 | 1.11.0 | 2026-11-24 | 102 |
| pop-os/launcher (pop-launcher) | MPL-2.0 | epoch-1.12.0 | 1.11.0 | 2026-11-06 | 80 |
| pop-os/cosmic-greeter | GPL-3.0 | epoch-1.12.0 | 1.11.0 | 2026-11-24 | 200 |
| pop-os/cosmic-notifications | GPL-3.0 | epoch-1.12.0 | 1.11.0 | 2026-11-24 | 44 |
| pop-os/cosmic-osd | GPL-3.0 | epoch-1.12.0 | 1.11.0 | 2026-11-24 | 37 |
| pop-os/cosmic-bg | MPL-2.0 | epoch-1.12.0 | 1.11.0 | 2026-11-24 | 34 |
| pop-os/cosmic-idle | GPL-3.0 | epoch-1.12.0 | 1.11.0 | 2026-11-24 | 16 |
| pop-os/cosmic-settings | GPL-3.0 | epoch-1.12.0 | 1.11.0 | 2026-11-24 | 556 |
| pop-os/cosmic-settings-daemon | GPL-3.0 | epoch-1.12.0 | 1.11.0 | 2026-11-24 | 32 |
| pop-os/cosmic-randr | MPL-2.0 | epoch-1.12.0 | 1.11.0 | 2026-11-24 | 18 |
| pop-os/cosmic-screenshot | GPL-3.0 | epoch-1.12.0 | 1.11.0 | 2026-11-24 | 72 |
| pop-os/cosmic-workspaces-epoch | GPL-3.0 | epoch-1.12.0 | 1.11.0 (`cosmic-workspaces`) | 2026-11-25 | 70 |
| pop-os/xdg-desktop-portal-cosmic | GPL-3.0 | epoch-1.12.0 | 1.11.0 | 2026-11-24 | 118 |
| pop-os/cosmic-app-library | GPL-3.0 | epoch-1.12.0 | 1.11.0 | 2026-11-24 | 60 |
| pop-os/libcosmic | MPL-2.0 | none (pinned by commit) | built into each app | 2026-11-24 | 228 |
| niri-wm/niri (was YaLTeR/niri) | GPL-3.0-or-later | v26.04 (2026-04-25) | 26.04 | 2026-11-28 | 409 |
| Supreeeme/xwayland-satellite | MPL-2.0 | v0.8.3 | 0.8.3 | 2026-11-16 | 152 |
| wayle-rs/wayle | MIT | v0.7.1 | not packaged | 2026-11-02 | 187 |
| JakeStanger/ironbar | MIT | v0.19.1 | 0.19.1 | 2026-11-28 | 108 |
| MalpenZibo/ashell | GPL-3.0 | no release tags (tags `3`, `4`) | not packaged | 2026-11-28 | 56 |
| ErikReider/SwayOSD | GPL-3.0 | v0.3.2 | 0.3.2 | 2026-06-22 | 40 |
| nwg-piotr/nwg-drawer | MIT (Arch); GitHub reports NOASSERTION | v0.7.6 | 0.7.6 | 2026-11-08 | 34 |
| kennylevinsen/greetd | GPL-3.0 | 0.10.3 | 0.10.3 | 2026-11-26 | 1 |
| Smithay/smithay (our current base) | MIT | v0.7.0 (June 2025) | n/a | 2026-11-29 | 303 |

### Open issues that matter for this machine

The test laptop has an AMD iGPU driving the internal panel, an NVIDIA RTX
5070 (proprietary driver) driving the external DisplayPort output, and runs
kernel 7.2. Open issues found by searching each repo; none of them has been
reproduced here.

COSMIC:
- cosmic-comp #2750: crash loop with "Invalid size for positioner's anchor rectangle" on a hybrid AMD/NVIDIA laptop with an HDMI monitor connected at boot. **Same hardware class.**
- cosmic-comp #2720: regular compositor crashes with kernel 7 on AMD Radeon GPUs. **Same kernel series and iGPU vendor.**
- cosmic-comp #2078: PrepareForSleep not handled, causing NVIDIA suspend failures and a 60 s freeze.
- cosmic-comp #2096: lock screen blank after S3 resume (frame callbacks not delivered).
- cosmic-comp #972: high CPU when idle (open, last updated 2026-08-21).
- cosmic-comp #3143: ~70% CPU in the workspaces overview.
- cosmic-comp #1179: video memory leak.
- cosmic-panel #663: busy loop at 100% CPU after a fatal xdg_popup protocol error; #381 crashes regularly; #467 panel and dock go missing; #656 dock auto-hide fails to unhide on some output layouts.
- cosmic-launcher #419: leak to ~17 GB RSS; #428 and #300: crashes taking down the desktop.
- cosmic-bg #155: spins and floods the journal after a fatal wl_shm_pool error.
- cosmic-applets #1316: audio applet CPU use; #1536: notifications applet panic.
- cosmic-greeter #19: displays do not always go to standby when locked.

niri:
- #3295: video memory/GTT climbs while screens are powered off.
- #2597: flickering on NVIDIA.
- #684: severe freeze on re-entry (resume).
- #3902: blur causes frame drops.

Reading this list: COSMIC has more reported crashes and CPU problems, but
also far more components and users; several COSMIC issues are exactly this
laptop's configuration (hybrid AMD/NVIDIA, kernel 7). This is why Step 1
measures instead of guessing.

## 5. Patches

None yet. `patches/` will be created in Step 2.

## 6. Replaced components

None yet. Removal happens in Step 2, after the base is approved; the old code
will be kept on an `attic` tag.
