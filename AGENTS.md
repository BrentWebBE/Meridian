# AGENTS.md

Instructions for AI coding agents (Claude Code, Codex, Copilot, Cursor and
others) working in this repository. Human contributors: the same rules apply
to you; see [CONTRIBUTING.md](CONTRIBUTING.md) for the policy on using AI.

## What this is

**Meridian** is a Wayland desktop for Arch Linux, written in Rust. Its
compositor, `meridian-comp`, is built on
[Smithay](https://github.com/Smithay/smithay). The rest of the desktop is a
set of small programs that talk to the compositor.

| Crate | What it is |
|---|---|
| `meridian-comp` | the compositor (Smithay; DRM/KMS on a TTY, or a window when nested) |
| `meridian-common` | config (TOML), theme tokens, and the IPC protocol shared by everything |
| `meridian-bar`, `meridian-dock`, `meridian-launcher`, `meridian-desktop` | shell programs: GTK 4 + gtk4-layer-shell |
| `meridian-notify` | notification daemon (`org.freedesktop.Notifications`, zbus) |
| `meridian-settings` | the Settings app (GTK 4) |
| `meridian-lock` | lock screen (`ext-session-lock-v1`, PAM) |
| `meridian-testclient` | Wayland test client for protocol checks (never packaged) |

The shell programs learn about windows over a JSON-lines Unix socket
(`$MERIDIAN_SOCKET`, protocol in `meridian-common/src/ipc.rs`). Packaging
lives in `packaging/` (Arch PKGBUILD, session script, systemd user units).

Inside `meridian-comp/src`:

| File | Role |
|---|---|
| `state.rs` | the `Meridian` state struct every event callback receives |
| `backend/winit.rs`, `backend/tty.rs` | nested window / real session (DRM, libinput, libseat) |
| `backend/mod.rs` | what is drawn on an output, front to back |
| `handlers/` | Smithay protocol handlers (xdg-shell, layer-shell, ...) |
| `input.rs`, `keys.rs`, `grabs.rs` | input routing, keybindings, move/resize |
| `effects.rs`, `decorations.rs` | rounded corners, shadows, wallpaper, title bars |
| `lock.rs`, `idle.rs`, `logind.rs` | session lock, idle timeouts, sleep |
| `ipc.rs` | the IPC server; `stats.rs` the debug statistics |

## Build and test

Needs Rust stable, plus `gtk4` and `gtk4-layer-shell` from the Arch repos.

```sh
cargo build                       # development build
cargo test --all                  # unit tests (all crates)
cargo clippy --all-targets        # must stay free of warnings
```

`cargo fmt --check` does not pass on `main` yet (issue #35). Format only the
code you change; do not reformat unrelated files in the same change.

Run it **nested** (a window inside your current desktop; `Mod` is Alt there):

```sh
cargo run -p meridian-comp -- alacritty
scripts/nested-session.sh         # nested, with its own D-Bus and config
```

Checks that exercise the running compositor (each prints PASS/FAIL):

| Script | What it checks |
|---|---|
| `scripts/protocol-check.sh` | protocols from the client side (`meridian-testclient`) |
| `scripts/abuse-test.sh` | bad input on the sockets, killed clients and shell programs |
| `scripts/lock-cycle-test.sh` | 20 lock/unlock cycles, no leaks |
| `scripts/baseline-nested.sh` | idle CPU, memory over time (`QUICK=1` for 2 minutes) |

Development builds of the compositor accept **synthetic input** on the IPC
socket, so UI can be tested without a person clicking:
`{"debug-pointer":{"title":"<window title>","x":10,"y":10,"button":272,"pressed":true}}`
(an empty title means screen coordinates). `{"action":"screenshot"}` saves a
PNG to `$XDG_PICTURES_DIR/Screenshots`. Release builds ignore `debug-pointer`.

`MERIDIAN_STATS=1` (or a CSV path) makes the compositor report redraws, frame
times, CPU and memory once per second.

## Rules

**Correctness and performance**

- Never block the compositor's event loop. Disk, D-Bus calls, PAM, image
  decoding and process spawning go to a worker thread; results come back
  through a calloop channel.
- No `unwrap()` or `expect()` in compositor code a client can reach. A
  client must never be able to crash the compositor.
- The compositor draws on demand (`queue_redraw(reason)`). Nothing may redraw
  on a timer while the screen is idle: `MERIDIAN_STATS` should show about 0
  redraws per second.
- Smithay is pinned to a git revision in `Cargo.toml`. Read the API in
  `~/.cargo/git/checkouts/smithay-*/` at that revision, not docs.rs.
- `SeatHandler::focus_changed` runs with the keyboard's lock held: do not
  call keyboard methods from it.
- Shell programs must set every colour from the Meridian theme tokens
  (`meridian-common/src/theme.rs`), never from the system GTK theme. Text
  contrast stays at 4.5:1 or better in all three moods (there is a test).

**Evidence**

- Measure before and after any change that could affect speed or memory,
  and put the numbers in the commit message and in `STABILIZATION.md`.
- Never claim something works without running it. Anything that cannot be
  run where you are (a real TTY session, a real password, hardware) is
  written down as **UNVERIFIED** together with the exact command that
  verifies it.
- Nested mode is a development aid, not the desktop. A nested window opens on
  the host desktop and can take its keyboard; keep runs short, use isolated
  `XDG_CONFIG_HOME` / `XDG_RUNTIME_DIR`-style setups (see the scripts), and
  never import a nested compositor's environment into the host's systemd.

**Licensing**

- This repository is dual licensed, MIT OR Apache-2.0. Other desktops (COSMIC, niri, KDE, GNOME) are
  **reference only**: read them, never copy or line-by-line translate their
  code (much of it is GPL). Cite what shaped a design in a code comment and
  record it in [REFERENCE.md](REFERENCE.md).
- New dependencies go into [LICENSES.md](LICENSES.md) with their license.

**Changes and pull requests**

- One topic per branch and pull request. `main` is protected: changes land
  only through a pull request, merged with a merge commit; no force-pushes.
- Keep diffs small and focused. Unrelated bugs you find go into an issue,
  not into the same change.
- Commit messages say what changed and what was measured.
- Pull requests list what was tested, what was not, and how to verify the
  rest. Say in the description that AI was used (see CONTRIBUTING.md).
- Write for people who are new to Rust and compositors: plain comments where
  a Wayland concept is not obvious, readable code over clever code.

## Where to start

- [README.md](README.md): what Meridian does, keys, configuration.
- [STABILIZATION.md](STABILIZATION.md): measurements, findings and what is
  still broken, ranked.
- Open issues labelled `P0`/`P1` are the most important work.
