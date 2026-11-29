# Licenses

Facts about the licenses of every component Terra uses or may use, and how we
use each one. This is not legal advice; if distribution terms matter for a
release, check with someone qualified.

Sources: Arch `extra` package metadata (`pacman -Si`, 2026-11-29) and each
upstream repository's license as reported by GitHub. Sub-crates without their
own `license` field (for example `cosmic-panel-config`, `cosmic-comp-config`)
fall under their repository's license.

## Terra's own code

| Component | License | Notes |
|---|---|---|
| This repository (all `meridian-*` crates today, future `terra/`) | MIT | Chosen as a default in phase 1; never confirmed by the owner |

## Upstream components (candidate A, COSMIC)

How we use them: **linked** = our code is compiled against it; **depended**
= installed as a separate Arch package and run as its own program, our code
does not link it; **modified** = we build it with patches from `patches/`;
**bundled** = we ship its files inside our package.

| Component | License | Planned use |
|---|---|---|
| cosmic-comp | GPL-3.0-only | depended |
| cosmic-session | GPL-3.0-only | depended |
| cosmic-panel (incl. `cosmic-panel-config`) | GPL-3.0-only | depended; we write its config files, we do not link the config crate |
| cosmic-applets | GPL-3.0-only | depended |
| cosmic-launcher | GPL-3.0-only | depended |
| pop-launcher | MPL-2.0 | depended; possibly a plugin of ours (separate process, talks over stdin/stdout) |
| cosmic-greeter (lock screen and greeter) | GPL-3.0-only | depended |
| greetd | GPL-3.0-only | depended |
| cosmic-notifications | GPL-3.0-only | depended |
| cosmic-osd | GPL-3.0-only | depended |
| cosmic-bg | MPL-2.0 | depended |
| cosmic-idle | GPL-3.0-only | depended |
| cosmic-settings | GPL-3.0-only | depended |
| cosmic-settings-daemon | GPL-3.0-only | depended |
| cosmic-randr | MPL-2.0 | depended |
| cosmic-screenshot | GPL-3.0-only | depended |
| cosmic-workspaces | GPL-3.0-only | depended |
| cosmic-app-library | GPL-3.0-only | depended |
| cosmic-files (desktop icons) | GPL-3.0-only | depended |
| xdg-desktop-portal-cosmic | GPL-3.0-only | depended |
| libcosmic, cosmic-config, cosmic-theme | MPL-2.0 | linked, only if we write `terra-mood` or an applet in Rust against them |
| cosmic-wallpapers | `LicenseRef-unknown` in Arch | not used; do not bundle |
| cosmic-sound-theme | CC-BY-SA-4.0 | depended (pulled in by COSMIC), not bundled |

## Upstream components (candidate B, niri), for comparison

| Component | License |
|---|---|
| niri | GPL-3.0-or-later |
| xwayland-satellite | MPL-2.0 |
| wayle | MIT |
| ironbar | MIT |
| ashell | GPL-3.0 |
| swayosd | GPL-3.0-only |
| nwg-drawer | MIT (Arch); GitHub reports NOASSERTION |
| fuzzel, mako, swayidle, swaylock | MIT |
| hypridle, hyprlock | BSD-3-Clause |
| swaync, gtklock | GPL-3.0-only |
| xdg-desktop-portal-gnome | LGPL-2.1-or-later |

## Fonts

DM Sans, Fraunces and JetBrains Mono are published under the SIL Open Font
License 1.1 by their authors. UNVERIFIED for the exact versions we would
ship: check the `OFL.txt` in each font release before bundling. Prefer
depending on Arch font packages over bundling.

## What restricts distribution

Facts, not advice:

1. **Most of COSMIC is GPL-3.0-only.** As long as Terra only depends on the
   unmodified Arch packages, Arch distributes those binaries, not us, and our
   meta-package contains none of their code.
2. **If we distribute a patched build** of any GPL-3.0 component (anything
   built from `patches/`, in a package repository or an ISO), the GPL-3.0
   requires us to offer the complete corresponding source, including our
   patches, under GPL-3.0 to everyone who receives the binary. "-only" means
   the code cannot be taken under a later GPL version or relicensed.
3. **If Terra code links a GPL-3.0 crate** (for example `cosmic-panel-config`
   or `cosmic-comp-config` to write config), a distributed binary of that
   Terra program is a combined work that must be distributed under GPL-3.0
   terms. MIT code can be part of such a work, but the binary is then GPL.
   Writing the RON config files directly, or using the MPL-2.0
   `cosmic-config` / `cosmic-theme` crates, avoids this.
4. **MPL-2.0 (libcosmic, cosmic-bg, cosmic-randr, pop-launcher) is file-level
   copyleft.** Linking it from MIT code is allowed; files of theirs that we
   modify stay MPL-2.0 and their source must be made available.
5. **greetd and cosmic-greeter are GPL-3.0-only**, same as point 1 and 2.
6. **cosmic-wallpapers has no identified license** in Arch; do not ship those
   images.
7. Not a license matter, but related: "COSMIC" and "Pop!_OS" are System76
   names. Terra should not present itself under those names. UNVERIFIED which
   names are registered trademarks.
