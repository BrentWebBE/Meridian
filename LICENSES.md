# Licenses

Facts about licenses that matter for Terra. This is not legal advice; if
distribution terms matter for a release, check with someone qualified.

## Terra's own code

| Component | License | Notes |
|---|---|---|
| This repository (`meridian-*` crates, scripts, packaging) | MIT | Chosen as a default in phase 1; never confirmed by the owner |
| `meridian-portal` (our xdg-desktop-portal Settings backend) | MIT | Our own code (zbus, MIT). It runs under `xdg-desktop-portal` (LGPL-2.1-or-later, Arch package, separate process); nothing of it is linked or copied |

Rust crates we depend on are listed in `Cargo.lock`; their licenses can be
listed with `cargo license` (not yet audited). Notable: Smithay (MIT), GTK 4
bindings (MIT), GTK 4 itself (LGPL-2.1-or-later, linked dynamically from the
Arch package), `pam-client` 0.5.0 (**MPL-2.0**, from its `Cargo.toml`; linked
unmodified into `meridian-lock`, which is allowed for MIT code; modifying its
files would keep those files MPL-2.0).

## Reference projects (read, not used)

Terra does not link, bundle or modify these. They are listed because we read
their source (see [REFERENCE.md](REFERENCE.md)).

| Project | License |
|---|---|
| cosmic-comp, cosmic-session, cosmic-panel, cosmic-applets, cosmic-launcher, cosmic-greeter, cosmic-notifications, cosmic-osd, cosmic-idle, cosmic-settings, cosmic-settings-daemon, cosmic-screenshot, cosmic-workspaces, cosmic-files, xdg-desktop-portal-cosmic | GPL-3.0-only |
| libcosmic (incl. cosmic-config, cosmic-theme), cosmic-bg, cosmic-randr, pop-launcher | MPL-2.0 |
| niri | GPL-3.0-or-later |
| xwayland-satellite | MPL-2.0 |

What this means, as facts:

1. Reading GPL code and writing our own implementation of the same idea is
   how this project uses it. Ideas and techniques are not what copyright
   protects; the code text is.
2. Copying GPL-3.0 code into this repository, or translating it line by
   line, would make the result a derived work that must be distributed under
   GPL-3.0, which conflicts with the MIT license. Hence the rule in
   REFERENCE.md: never copy, cite what inspired the code.
3. MPL-2.0 is file-level copyleft: copied MPL files would have to stay
   MPL-2.0. Same rule applies.

## Programs Terra starts but does not ship

Installed from Arch packages and run as separate processes:

| Program | License | Used for |
|---|---|---|
| xwayland-satellite | MPL-2.0 | X11 apps |
| wl-clip-persist | MIT | Clipboard persistence |
| polkit agent (whichever is installed) | varies | Admin prompts |

## Fonts

DM Sans, Fraunces and JetBrains Mono are published under the SIL Open Font
License 1.1 by their authors. UNVERIFIED for the exact versions: check the
`OFL.txt` of each font release before bundling. Prefer depending on Arch font
packages over bundling.
