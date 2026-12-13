# Terra promo videos: HyperFrames prompts and footage

Two prompts for [HyperFrames](https://github.com/heygen-com/hyperframes)
(HTML compositions rendered to MP4): a 30-second **intro** and a two-minute
**explainer**. Both use real footage of the desktop, filmed with
`scripts/record-demo.py`.

The goal is more stars and contributors without asking for them. The videos
show a desktop that is calm, small enough to understand, and built in the
open, then end on the repository. They never say "please star" and never
invent numbers.

## The footage

Filmed in nested mode (the compositor running as a window inside another
desktop) at 1920×1080, 30 fps, H.264. A made-up home folder is used, so no
personal files appear. The bar's "Nested dev mode" label is hidden during
recording; everything else looks as it does in a real session.

To film it again (about 7 minutes; leave the windows that pop up alone):

```sh
RUSTFLAGS="-C debug-assertions=on" cargo build --release --workspace --target-dir target/demo
scripts/record-demo.py ~/Videos/terra-promo                 # every scene
scripts/record-demo.py ~/Videos/terra-promo snap moods      # some scenes
scripts/record-demo.py --fonts DIR ~/Videos/terra-promo     # with DM Sans and Fraunces
```

Copy `~/Videos/terra-promo/clips/` and `~/Videos/terra-promo/screenshots/` into
the HyperFrames project as `assets/clips/` and `assets/screenshots/`.

### Clips (`clips/`, 1920×1080, 30 fps)

Times are seconds into each clip, approximate to about half a second.

| File | Length | Mood | What happens |
|---|---|---|---|
| `open-apps.mp4` | 16 s | Morning | 0–2.5 empty desktop: bar, desktop icons, dock. 3.9 a terminal opens and types commands. 7.4 Text Editor opens. 10.4 Files opens. |
| `moods.mp4` | 14 s | all three | Same three windows. Morning until 3, Dusk from 3, Night from 7.5, Morning again from 12. Wallpaper, bar, dock, title bars and terminal all change together. |
| `find-fuzzy.mp4` | 9 s | Morning | 1.5 Find opens over a dimmed desktop with the query `ffx`: Firefox is the match. Closes at about 7. |
| `find-files.mp4` | 9 s | Dusk | Find with `night`: an app, the "Night mood" setting and three files from the home folder, grouped. |
| `snap.mp4` | 19 s | Morning | 1.2–4.4 Files dragged to the bottom-right corner (accent outline previews a quarter). 5.4–8.5 editor to the top-right corner. 9.5–12.6 terminal to the left edge (left half). About 16 maximize (Mod+Up), about 17.7 back to the left half (Mod+Left). |
| `tiling.mp4` | 10 s | Dusk | 2.0 the layout switches from floating to tiled. |
| `overview.mp4` | 14 s | Night | 1.5 overview opens: live window thumbnails, spaces strip, search field. 5 it closes. 6.5 the focused window goes to space 2, 8 switch to space 2, 10 back to space 1. |
| `notifications.mp4` | 12 s | Morning | Three notifications stack at the top right at 1.5, 3.1 and 4.7, then expire one by one. |
| `lock.mp4` | 9 s | Dusk | 1.5 the lock screen: serif clock and date, avatar, password field, Sleep / Restart / Shut down. |
| `settings.mp4` | 13 s | changes | Settings, Appearance page. 2.7 a click on Dusk turns the whole desktop Dusk, 6.5 Night, 9.8 Morning, 12.3 the "Launching apps" page. |
| `dock-modes.mp4` | 14 s | Morning | 0–2.5 dock. 2.5 auto-hide: the dock slides away, a thin handle stays. 6 the pointer touches the bottom edge and the dock slides up; it hides again at about 8.5. 10.3 "Find only": no dock, a slim "Find apps, files, anything" pill. |

### Stills (`screenshots/`, 1920×1080 PNG)

| File | What it shows |
|---|---|
| `01-morning-apps.png` | Morning desktop with terminal, editor and Files |
| `02-mood-morning.png`, `02-mood-dusk.png`, `02-mood-night.png` | The same desktop in each mood (use for a three-way split) |
| `03-find-fuzzy.png`, `03-find-files.png` | Find: fuzzy app match; grouped apps, settings and files |
| `04-snapped.png` | Left half plus two quarters after snapping |
| `05-tiled.png` | Tiled layout (Dusk) |
| `06-overview.png` | Overview with thumbnails and the spaces strip (Night) |
| `07-notifications.png` | Three stacked notifications |
| `08-lock.png` | Lock screen (Dusk) |
| `09-settings.png`, `09-settings-dusk.png`, `09-settings-launching.png` | Settings: Appearance in Morning and Dusk, Launching apps |
| `10-dock-find-only.png` | "Find only" mode: no dock, just the Find pill |

The made-up user on the lock screen is "Alex". The clips were filmed with DM
Sans and Fraunces installed in the made-up home folder (fetched from
`google/fonts`, OFL); without them the desktop falls back to system fonts.

## Prompt 1: intro (30 seconds)

```text
Make a 30-second intro video with HyperFrames. 1920x1080, 30 fps.
Also make a 1080x1920 vertical version: same scenes, footage cropped or
scaled to fit inside a rounded frame, text re-flowed.
No voiceover. A soft ambient music bed; one quiet chime on the end card.

SUBJECT
"Terra", a Wayland desktop environment for Arch Linux, written in Rust. Its
compositor, Meridian, is built on Smithay. Open source (MIT), installs with
pacman. Repo: github.com/BrentWebBE/Meridian

GOAL (indirect)
Linux and Rust developers should want to open the repo, star it and look at
the issues. Never say "please star", "we need help" or "support us". Show
that it is real, calm, early and hackable, and end on the repo. Never invent
numbers (stars, users, downloads, benchmarks).

ASSETS (real screen recordings of the desktop; do not recreate them in HTML)
assets/clips/open-apps.mp4, moods.mp4, find-fuzzy.mp4, snap.mp4
assets/screenshots/02-mood-morning.png, 02-mood-dusk.png, 02-mood-night.png
Each clip is 1920x1080. Show footage inside a frame with 18px rounded
corners and a soft shadow, at about 86% of the canvas, on the Terra
landscape background, so text can sit around it. A slow push-in of 3–4%
over each shot is fine; no fast zooms.

VISUAL SYSTEM
- Fonts: Fraunces (titles), DM Sans (all other text). Google Fonts.
- Morning: sky #ece8dc, sun #f4d9a8, hills #cfd8bb #b0c09b #8fa683,
  surface #fbf9f3, text #26302a, muted #5e6a60, accent #b85a32.
- Dusk: sky #d8b7a4, sun #f2c48a, hills #9a7283 #6f5570 #4a3b57,
  surface #2d2535, text #f3e9e2, accent #e8a15c.
- Night: sky #141c1b, moon #dfe6d0, hills #1d2b27 #253630 #2d4339,
  surface #1c2623, text #e4ebe3, accent #d9a566.
- Background: flat landscape in SVG: sky, a round sun at about 76% x /
  20% y, three overlapping ellipse hills along the bottom.
- Captions: DM Sans 34px in a pill (surface colour at 92%, 1px border of
  the text colour at 14%), bottom left, fade in 400 ms.
- Motion: calm, 600–900 ms ease-in-out. No glitch, neon, or hacker clichés.

SCENES
0–3 s    Morning landscape builds: sky, then the sun rises slightly, hills
         slide up. Centred title "Terra" (Fraunces 140px, #26302a) and below
         it "a calm desktop for Arch Linux" (DM Sans 36px, #5e6a60).
3–8 s    open-apps.mp4, trimmed 2.5–7.5: the empty desktop, then a terminal
         opens and types. Caption: "Wayland. Rust. Yours."
8–13 s   moods.mp4, two cuts: 2.0–4.5 (Morning turns Dusk) then 6.5–9.0
         (Dusk turns Night). The page background behind the frame
         crossfades to the matching mood colours at the same moment.
         Caption: "follows the time of day".
13–18 s  find-fuzzy.mp4, trimmed 1.0–6.0. Caption: "tap Super. find anything."
18–23 s  snap.mp4, trimmed 9.3–14.3 (the terminal snaps to the left half).
         Caption: "drag to an edge. done."
23–26 s  A Night-coloured code card (not a black hacker terminal) types:
           $ git clone github.com/BrentWebBE/Meridian
           $ cd Meridian/packaging/arch && makepkg -si
         Caption: "one pacman package".
26–30 s  Three stills side by side, slightly tilted: 02-mood-morning.png,
         02-mood-dusk.png, 02-mood-night.png. They slide apart and fade to
         the Morning landscape. Centred: "Terra" (Fraunces), "Built in the
         open." (DM Sans), a five-point star outline in #b85a32 that draws
         itself and then fills, and under it github.com/BrentWebBE/Meridian.
         Hold the last 1.5 s still.

DON'T
- No fake GitHub numbers, fake users or fake quotes.
- Don't call it stable, production-ready, or "the fastest".
- No logos of other projects (Arch, Rust, GNOME, KDE); words only.
```

## Prompt 2: explainer (about 2 minutes)

```text
Make an explainer video of about 2 minutes with HyperFrames. 1920x1080,
30 fps. Calm, friendly voiceover (script below; generate TTS, or leave a
voice track with this timing) and burned-in captions in DM Sans.

SUBJECT AND GOAL
"Terra": an open-source (MIT) Wayland desktop for Arch Linux, written in
Rust. The compositor, Meridian, is built on Smithay. The bar, dock, Find,
notifications, settings and lock screen are small separate Rust programs
(GTK 4 + layer-shell) that talk to the compositor over a small JSON socket.
Repo: github.com/BrentWebBE/Meridian
Goal: show what is different and how it is built, so developers want to try
it, star it and pick up an issue. Never ask for stars; never invent numbers;
be honest that it is early.

ASSETS (real screen recordings; use them, don't redraw the UI)
assets/clips/*.mp4 and assets/screenshots/*.png, as listed in the footage
table: open-apps, moods, find-fuzzy, find-files, snap, tiling, overview,
notifications, lock, settings, dock-modes.
Show footage in a frame with 18px rounded corners and a soft shadow, about
86% of the canvas, on the Terra landscape background. Where the voiceover
names something on screen, a soft accent ring (2px, accent colour at 60%)
may circle that area for a second.

VISUAL SYSTEM
Same as the intro: Fraunces for titles, DM Sans for text; Morning / Dusk /
Night palettes (sky #ece8dc / #d8b7a4 / #141c1b, accent #b85a32 / #e8a15c /
#d9a566, text #26302a on light, #e4ebe3 on Night); flat SVG landscape of
sky, sun and three ellipse hills; 18px window radius, 26px panels, round
pills, soft shadows; calm easing. Captions need at least 4.5:1 contrast in
every mood.

SCENES (voiceover in quotes)

1. Hook (0:00–0:10)
   open-apps.mp4 0.0–2.5 (empty Morning desktop), held with a slow push-in,
   then 2.5–10 as the apps open.
   "Most Linux desktops are either big and polished, or small and bare.
    Terra tries to be calm, friendly, and small enough to understand."
   Title over the first seconds: "Terra" + "a Wayland desktop for Arch
   Linux, in Rust".

2. Moods (0:10–0:24)
   moods.mp4 2.0–13.5. Label each mood as it lands: Morning, Dusk, Night.
   Then 0.5 s of settings.mp4 at 2.3–3.3 (clicking Dusk).
   "Terra has three moods: Morning, Dusk and Night. By default it follows
    the clock. The wallpaper, the panels, the window frames, even apps
    that support dark mode change with it."

3. Find (0:24–0:38)
   find-fuzzy.mp4 1.0–6.0, then find-files.mp4 1.0–6.5.
   "Tap Super and type. Three letters find Firefox. Find also searches
    settings and your files, grouped. The file index runs on a worker
    thread, so typing never waits on the disk."

4. Windows (0:38–0:58)
   snap.mp4 1.0–13.0 (three drags: two quarters and a half), then
   tiling.mp4 1.5–5.0. Small corner tag on the snap shot: "in review".
   "Drag a window to an edge or a corner and it snaps. An outline shows
    where it will land. Prefer tiling? One key switches the whole layout."

5. Spaces and overview (0:58–1:10)
   overview.mp4 1.0–11.0.
   "Four spaces, and an overview with live thumbnails of every window."

6. The rest of the shell (1:10–1:30)
   Quick cuts, 3–5 s each, each with a one-word label:
   notifications.mp4 1.2–6.0 ("Notifications"),
   dock-modes.mp4 2.0–11.5 ("Dock: on, auto-hide, or off"),
   lock.mp4 1.2–5.0 ("Lock screen").
   "Notifications with a Focus mode. A dock you can keep, hide, or turn off.
    And a lock screen that stays locked even if its own program crashes."

7. Under the hood (1:30–1:48)
   A clean diagram that draws itself, nodes as rounded cards:
     [meridian-comp  Rust + Smithay]  <-JSON IPC->  [bar] [dock] [find]
     [notify] [settings] [lock]
     below the shell programs: "systemd user units: restart on crash"
   Then a small stats card with only these two measured numbers
   (nested mode, from the project's own stabilization log):
     "Idle: 0.04 redraws per second (was 119)"
     "Idle CPU: 0.08% (was 3.53%)"
   "Meridian only draws when something changes. Every shell program is its
    own process, restarted if it crashes. It is plain Rust you can read in
    an afternoon."

8. Honest status (1:48–1:56)
   A checklist card on the Morning landscape:
     ✓ runs nested inside another desktop
     ✓ one pacman package
     ○ real-hardware session: being tested
     ○ fractional scaling, screen sharing: on the roadmap
   "It's early. The real-hardware session is still being tested, and the
    roadmap is public."

9. Invitation, indirect (1:56–2:06)
   A GitHub-style issue list scrolls slowly, generic titles only, no issue
   numbers: "Fractional scaling", "Touchpad settings", "Quick settings
   panel", "Screen sharing". One row gets a soft accent highlight, as if
   someone is about to click it.
   "If you've ever wanted to know how a desktop works from the inside,
    this one is small enough to change."

10. End card (2:06–2:14)
   Morning landscape. "Terra", "Built in the open.", a five-point star
   outline that draws itself and fills, github.com/BrentWebBE/Meridian, and
   smaller: "Arch Linux · Rust · Wayland · MIT".

RULES
- No fake star counts, contributor numbers, user numbers or benchmarks
  beyond the two measured figures above.
- Don't call it stable or production-ready.
- No logos of other projects (Arch, Rust, GNOME, KDE): words, not marks.
```

## Before you publish

- **Licence:** the repo is MIT, but issue #39 still lists the licence as
  undecided. Drop "MIT" from both videos if that may change.
- **Numbers:** the two performance figures (0.04 redraws per second idle, was
  119; idle CPU 0.08%, was 3.53%) were measured in nested mode on one laptop
  (`STABILIZATION.md`, step 2). Replace them if a real-session test gives
  different values.
- **Snapping** is in an open pull request (#64), not yet on `main`. The
  explainer labels it "in review".
- **Settings in Dusk:** in `09-settings-dusk.png` and in `settings.mp4`
  from about 3 to 10 seconds, the sidebar labels of Settings are hard to read
  (a contrast bug the footage showed). Prefer `09-settings.png` and the
  Morning part of that clip until it is fixed.
- **Footage is nested mode.** It looks like a real session, but the real
  session has not been tested on hardware yet. Neither video claims it has.
