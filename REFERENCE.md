# Reference projects

Terra is built from our own code. Mature open-source desktops are used as
**reference**: before writing or fixing a component we read how they solved
the same problem, and record the lesson here. We do not depend on them and do
not copy their code.

Decision history: on 2026-11-29 a plan to rebase Terra on COSMIC was mapped
(this file was `UPSTREAM.md`, PR #15). The same day the owner decided against
depending on upstream: "build everything yourself, the github is just
reference or inspiration". The component map below is kept because it says
where to look.

## Rules

- Read, understand, write our own. **Never copy or line-by-line translate**
  code from a reference project. Most of COSMIC and niri is GPL-3.0; our code
  is MIT (see [LICENSES.md](LICENSES.md)). Copying would put GPL code in an
  MIT repository.
- When a reference shaped our code, cite it in a comment: project, version,
  file or issue number, and what we took (the idea, not the text).
- Reference versions are pinned so citations stay valid: COSMIC
  **epoch-1.11.0** (the version Arch ships), niri **v26.04**.
- Reference source is cloned into a scratch folder (`git clone --depth 1
  --branch <tag>`); nothing is vendored into this repository.

## Where to look, per component

| Our component | COSMIC reference (epoch-1.11.0) | niri reference (v26.04) | Lessons taken so far |
|---|---|---|---|
| Render loop (`meridian-comp/src/backend/tty.rs`) | `cosmic-comp/src/backend/kms/surface/mod.rs` | `niri/src/backend/tty.rs`, frame clock | Step 2 predates this file |
| Multi-GPU (external monitor on NVIDIA) | `cosmic-comp/src/backend/kms/` (GPU manager, render node choice) | `niri/src/backend/tty.rs` (primary render node, ignored nodes) | Not started; both render on one GPU and copy to outputs on others |
| Screens off / on | — | `Tty::set_monitors_active`, `Niri::deactivate_monitors` | Clear DRM surfaces; next frame powers on atomically; keep new monitors dark while off (Step 5) |
| Idle notify / inhibit | `cosmic-comp/src/wayland/handlers/idle_notify.rs`, `idle_inhibit.rs`; `cosmic-idle` (separate client) | `Niri::notify_activity`, `input/mod.rs::should_notify_activity` | Notify activity once per loop pass; device add/remove is not activity (Step 5) |
| Lock before sleep | not handled (issue #2078) | not handled (left to swayidle) | We do it in the compositor with a logind delay inhibitor (Step 5) |
| Resume after sleep | issue #2096 (frame callbacks stop after resume) | `on_session_event` | Reset every output's draw cycle on wake (Step 5) |
| Session lock | `cosmic-comp/src/wayland/handlers/session_lock.rs`; `cosmic-greeter/src/locker.rs` | `niri/src/niri.rs` lock state | Blank the screen from the moment a lock is requested (Step 5) |
| Session and supervision (`packaging/session`, units) | `cosmic-session` (process supervisor, unlimited restarts, exponential backoff, `cosmic-session.target`) | `niri-session`, `resources/niri.service` | Candidate for Step 7 review |
| Popup grabs | `cosmic-comp/src/wayland/handlers/xdg_shell/popup.rs` | `handlers/xdg_shell.rs` (`grab`) | Grab only for the focused window or a shell surface, otherwise dismiss; never while locked; do not override another grab (Step 6) |
| xdg-activation | `cosmic-comp/src/wayland/handlers/xdg_activation.rs` | `handlers/mod.rs` (`token_created`, `request_activation`) | Serial no older than last focus; 10 s token lifetime (Step 6) |
| Security context | `cosmic-comp/src/wayland/handlers/security_context.rs` | `handlers/mod.rs`, privileged global filters | Tag clients per socket; hide privileged globals (Step 6) |
| Top bar, tray | `cosmic-panel`, `cosmic-applets/cosmic-applet-status-area` | — | |
| Dock auto-hide | `cosmic-panel-config` `AutoHide`, `AutoHideBehavior`; issue #656 | — | |
| Find | `cosmic-launcher` + `pop-launcher` plugins (apps, files, calc, windows) | — | |
| Notifications | `cosmic-notifications` | — | |
| Theme and moods | `libcosmic/cosmic-theme` (palettes, `corner_radii`); `cosmic-settings-daemon/src/theme.rs` (sunrise/sunset switch) | — | |
| Apps' dark/light (`meridian-portal`) | `xdg-desktop-portal-cosmic` (Settings backend) — not read for this; written from the portal specification (`org.freedesktop.impl.portal.Settings`, `org.freedesktop.appearance`) | — | Colour scheme from the surface colour's luminance, not the mood's name, so custom themes work (#59) |
| Window decorations, corners, shadows | cosmic-comp `appearance_settings`, `corner_radius` protocol | niri `layout/` decorations, shadows | |

## Reference benchmark

Built from source at the tags above and run nested with
`scripts/bench-nested.sh` (one alacritty window, 60 s idle, compositor
process only). One run each on 2026-11-29; details and caveats in
`STABILIZATION.md`, Step 5.

| Compositor | CPU | Wakeups/s | PSS |
|---|---|---|---|
| meridian-comp `main` (ae3bdf7) | 0.05% | 3.1 | 59 MB |
| niri v26.04 | 0.17% | 17.1 | 74 MB |
| cosmic-comp epoch-1.11.0 | 0.13% | 10.3 | 82 MB |

Not measured for any of them: the real (TTY) session, dragging a window,
lock/unlock in the real session.

## Upstream state when checked (2026-11-29)

Arch `extra` ships COSMIC 1.11.0; upstream tagged epoch-1.12.0 on
2026-11-24. niri v26.04 (2026-04-25), active (last commit 2026-11-28). Smithay,
our one real dependency here, last released v0.7.0 (June 2025); we pin a
master commit (`a38bb709`).

Open issues worth knowing because they match the test laptop (hybrid AMD +
NVIDIA, kernel 7.2), useful as a list of traps to avoid:

- cosmic-comp #2750: crash loop on hybrid AMD/NVIDIA with an external monitor at boot.
- cosmic-comp #2720: crashes with kernel 7 on AMD GPUs.
- cosmic-comp #2078: `PrepareForSleep` not handled; NVIDIA suspend failures.
- cosmic-comp #2096: blank lock screen after resume.
- cosmic-comp #972: high CPU when idle.
- cosmic-panel #663: 100% CPU busy loop after a fatal protocol error.
- cosmic-bg #155: spins and floods the journal after a fatal protocol error.
- niri #3295: video memory climbs while screens are off.
- niri #2597: flicker on NVIDIA.

Lesson from the last two COSMIC items: a shell program that loses its
Wayland connection must exit, not retry in a loop; the session restarts it.
