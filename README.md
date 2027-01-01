# RustDroid

Display name **RustDroid**; package, binaries and paths stay lowercase
`rustdroid` / `rustdroid-gui` per Linux convention.

A very light Rust shell for Android gaming on low-end Linux PCs.
Clean-room, not a copy of any existing emulator. Rust, std only,
0 crates.

## Status: v0.7.12 — GUI START auto-fallback + remembered engine

START tries the pinned/remembered/selected engine first, falls back
once to the other engine (labelled, never silent), and remembers the
winner per game — same memory as CLI `launch`. START no longer needs
a legacy instance profile file.

## v0.7.11 — crisp text/UI at any display scale

New code-drawn RustDroid robot/play brand logo (sidebar + menu bar),
gradient/gloss macOS widgets everywhere (nav, Dock, START, segmented,
switches, stat tiles, logo stage halo/pedestal), and smooth
interaction-only animation: hover lift/fade, press, Dock proximity
magnification, 240ms screen slide, switch knob, segmented pop,
time-based loading spinner/bar. Animation wakes at 33ms only while
animating/busy; idle stays blocked at 0% CPU. RUSTDROID_REDUCE_MOTION=1
disables it. Q18 AHL detect/info from v0.7.9 unchanged.

AHL shown as experimental external engine option (doctor WARN row,
`doctor --json` ahl, `rustdroid runtime ahl`); never default/bundled,
RAM/FPS unmeasured by us, no launch until same-game measured.

## v0.7.8 — everything macOS (interior + SF-like font)

Full UI restyled after Rusty's macos-lookalike space: wallpaper,
menu bar, frosted window with traffic lights, sidebar, Dock with
working app icons (magnification + running dots). Double-buffered
rendering (offscreen pixmap, dirty-region presents, expose/resize
coalescing) fixes the v0.7.6 screen glitching. Setup actually
starts: pinned droiduin download -> hard-coded SHA-256 verify ->
system install prompt. Add Game opens the picker and installs the
chosen file itself. Every long operation shows an animated loading
bar with stage, percent and Cancel - never frozen/silent. Budget
panel shows this PC's real cap/engine RAM. apklayer launches are
RAM-capped via a systemd user scope (refused uncapped).
Centre stage + library tiles show the selected game's **real logo
extracted from its APK** (manifest android:icon -> resources.arsc
-> PNG / adaptive-icon layers composited, pure Rust std-only,
cached per package in ~/.cache/rustdroid/icons). Real app label
shown too. WebP/vector/interlaced icons fall back to labelled
initials. CLI: `rustdroid icon <game.apk> [--out file.ppm]`.
Verified with Shattered Pixel Dungeon (adaptive icon) + Luanti.

## v0.7.4 — Kicklab zoned UI, pure Rust

Expressive orange/cream/brown launcher built from Rusty's approved
Kicklab demo v3, divided into clear zones: left nav rail, top
status bar, FEATURED title, centre LOGO STAGE (selected game's
dynamic logo emblem drawn in code — no fixed character), right
BUDGET telemetry panel (+190 MiB measured ring, 2 GB cap), bottom
LIBRARY SHELF cartridges, ENGINE + START zone. Install/Keymap/
Settings/Setup same system. Raw X11, std only, 0 crates, idle RAM
~3.1 MB measured (Xvfb). Botclash/dark-glass UIs removed.

## v0.7.1 — Quadra/Nightcap Roblox routes (info only)

Quadra (v0.55.1) + Nightcap (v0.3.4) detected/info beside
Sober/Cordial in doctor/`--json`/runtime. Unofficial, ban-risk,
Login measured (Quadra +1,536 MiB, Nightcap-Android +764 MiB,
Nightcap-Mac window unproven; software-render runner), gameplay
FPS unmeasured, never default. Sober/Cordial also unofficial -
ban-risk warning.

## v0.7.0 — dark UI (superseded by v0.7.2)

## v0.6.11 — launch fallback + remembered engine

`rustdroid launch <pkg>` tries the remembered engine first, else
droiduin (RAM-capped) then apklayer. Fallback is labelled, never
silent, one step only; the winner is remembered per game.
`--engine droiduin|apklayer` pins one, `--no-fallback` tries one.

## v0.6.10 — Waydroid removed, light engines only

Rusty's PC has 3.2 GB usable RAM and RustDroid may take at most 2 GB.
Full Android (Waydroid container) cannot fit that, so it is **removed**
as default, engine and setup path (2027-01-01, Rusty's order).

New stack:

1. **droiduin — light default.** Measured by us (CI, Shattered Pixel
   Dungeon): 103 MB download, ~393 MB disk, +~190 MiB RAM, install
   2.2 s, game rendered. Apache-2.0, external pinned download +
   SHA-256 verify, never bundled. Runs RAM-capped
   (`DROIDUIN_MEMORY_LIMIT`: 2048 MB, 1536 MB on ≤4 GB hosts).
   ARM64 via Digitalis bridge; 32-bit ARM unsupported; Android 15 /
   API 35 target.
2. **apklayer — compat fallback.** Measured: ~663 MB runtime download,
   2.8 GB disk, +~1.6 GiB RAM, same game rendered. Broadest native
   compat, only light 32-bit ARM route. AGPL-3.0 external-only,
   never bundled/linked.
3. **Sober / Cordial — Roblox external.** Sober lightest proven
   Roblox route (1.29 GB RAM measured on a strong PC, closed-source,
   personal use, unofficial - ban-risk warning). Cordial open,
   also unofficial - ban-risk warning.
   Neither bundled.

`rustdroid engine recommend <game.apk>` orders droiduin → apklayer
with measured labels; API >35 or arm32-only gets the honest label
"no light engine guaranteed — try apklayer".

## Honest limits (read this)

- **No full Android.** No container, no binder requirement, no
  Android system image.
- **No Play Store / Google sign-in.** No Google account, no Play
  Integrity. Banking/anti-cheat apps may refuse; no bypass shipped.
- **Downloads:** microG + Aurora Store + F-Droid APKs inside the
  engine, or install game files directly
  (`.apk/.apks/.xapk/.apkm` via droiduin; `.obb`-only has no
  light-engine route yet and is refused honestly).
- **Compatibility = droiduin + apklayer only.** Heavy games/Roblox
  on droiduin/apklayer unproven; real-GPU gameplay FPS unproven
  until a real-PC test. Doctor verdict needs Wayland + an engine.
- App remove/clear have no light-engine command yet (droiduin
  upstream: list/stop only) — refused honestly, nothing invented.
- Tune/FPS/resolution are guidance + stored profiles; light engines
  own their windows, there are no Android props to set.
- Screenshot is host-screen only. Shared folder is host-only
  (`~/RustDroid-Shared`).

## Commands

```
rustdroid setup [--dry-run]      # light setup plan (droiduin first)
rustdroid doctor [--json]        # Wayland/GPU/engines/RAM budget
rustdroid engine recommend <game.apk>
rustdroid runtime                # droiduin/apklayer/Sober/Cordial info
rustdroid runtime droiduin [status|list|install <game.apk>|run <pkg>|stop <pkg>] [--dry-run]
rustdroid runtime apklayer [status|list|install <game.apk>|run <pkg>|stop <pkg>] [--dry-run]
rustdroid runtime verify <file> <sha256>
rustdroid install <game.apk|.apks|.xapk|.apkm> [more...] [--dry-run]
rustdroid launch <package.name> [--engine droiduin|apklayer] [--no-fallback] [--dry-run]
rustdroid app list | app stop <package> [--dry-run]
rustdroid start | status | stop [--dry-run]   # droiduin doctor/list
rustdroid tune [--preset potato|low|balanced] # guidance only
rustdroid fps [--hz 144] [--api auto|vulkan|gles] [--package com.roblox.client]
rustdroid resolution list        # 180p-8K ladder, hardware-locked
rustdroid profile set|show <package> [--resolution 540p] [--fps 30] [--max-fps]
rustdroid translator             # Digitalis/apklayer ARM routes
rustdroid google status|setup    # honest limits + download route
rustdroid share status|setup|undo [--dry-run]
rustdroid screenshot [file.png] [--dry-run]
rustdroid instance create|list|show ...
rustdroid keymap validate|show|run <file.keymap> [--dry-run] [--mock events.txt] [--via adb]
rustdroid-gui
```

## Low-end rules

- RAM budget hard cap 2 GB; ≤4 GB hosts default 1536 MB.
  `--ram-mb` over 2048 is refused, no override.
- Resolution ladder 180p–8K, hardware-locked (display/GPU/RAM).
  Potato 540p/30, low 720p/60.
- Vulkan-first where GPU+game support it, GLES fallback per game.
- One game at a time; close heavy host apps; zram on ≤8 GB RAM.

## Build / install

```
./build-deb.sh    # cargo release + .deb in ../dist/
sudo apt install ../dist/rustdroid_<version>_amd64.deb
rustdroid setup   # downloads pinned droiduin, verifies SHA-256, system install prompt
rustdroid doctor
```

Engines are never bundled. droiduin setup is user-triggered with
pinned SHA-256 verification; apklayer/Roblox routes stay manual.

## History

v0.6.9 droiduin profile + RAM-capped runs; v0.6.8 engine router +
2 GB budget; earlier Waydroid-era releases are in CHANGELOG.md.
Historical Waydroid/Google/setup code was deleted in v0.6.10, not
kept as a hidden path.
