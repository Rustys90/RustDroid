# RustDroid benchmarks — measured only

> v0.6.10: Waydroid removed; light engines only (droiduin default, apklayer fallback). Historical Waydroid-era measurements below stay labelled as history.

Method: same VM, release builds, median of 20 for startup. No real-PC FPS
claim: no Waydroid host here; game FPS depends on host GPU/CPU + translation.

## Before (v0.3.0, opt-level 3) -> After (v0.4.0, opt-level s)

| Metric | v0.3.0 before | v0.4.0 after | Note |
|---|---|---|---|
| CLI binary | 684,272 B | 665,048 B | despite tune/resolution/profile/translator/doctor-json |
| GUI binary | 677,136 B | 652,864 B | despite 4-tab redesign, icons, states |
| .deb | 390,480 B | 394,128 B | budget: added <1 MB |
| CLI --help median | 1.30 ms | 1.26 ms | 20 runs |
| CLI doctor median | 1.67 ms | 2.03 ms | does more checks (ladder/bottlenecks) |
| GUI --help median | 1.22 ms | 1.21 ms | 20 runs |
| Engine synthetic | 30.7M ev/s (opt3 run) | 63.3M ev/s | noisy single runs; coalescing+buffer reuse |
| Tests | 48 | 64 | |
| Idle CPU | blocking reads | blocking reads + motion hover repaint-on-change only | no timers |

opt-level experiment on v0.3 code: s = 618,960/617,184 B, z = 591,768/597,976 B,
help medians within noise of opt3; chose `s` (size win, no measured slowdown).
Rejected: opt z (smaller but throughput run worse than s), per-tap adb spawn,
host uinput, gamescope default-on (composite cost), bundling any payload.

## Expected gameplay effects (ESTIMATES, not measured FPS)

- 540p vs 1080p = 1/4 the pixels: biggest low-end win, GPU-bound games.
- Animations off + bloat disabled: less background CPU/RAM in guest.
- One window + suspend: one surface to composite.
- Mouse-look coalescing cap 240 Hz: fewer injection syscalls, same total turn.
- Shell overhead near-zero is measured above; in-game FPS is NOT claimed.

## v0.5.0 (one-click setup + UI redesign + Q1-Q3 runtimes)

| Metric | v0.4.0 | v0.5.0 | Note |
|---|---|---|---|
| CLI binary | 665,048 B | 714,184 B | setup wizard + runtimes detect |
| GUI binary | 652,864 B | 708,912 B | wizard + home grid + strip |
| .deb | 394,128 B | 430,814 B | still <0.5 MB, 0 crates |
| CLI --help median | 1.26 ms | 3.11 ms (min 1.43) | noisy VM, 20 runs |
| GUI --help median | 1.21 ms | 1.94 ms (min 1.46) | noisy VM |
| Doctor median | 2.03 ms | 2.84 ms | +3 external-runtime rows |
| Setup --dry-run median | n/a | 91.5 ms | one-time; apt-cache policy probe |
| Tests | 64 | 78 | setup mock/failure-injection, runtimes, GUI |
| Idle CPU | blocking | blocking | no timers added |

## v0.6.0 (Max FPS + Vulkan-first)

| Metric | v0.5.0 | v0.6.0 | Note |
|---|---|---|---|
| CLI binary | 714,184 B | 745,080 B | fps module + Vulkan/EDID detect |
| GUI binary | 708,912 B | 720,344 B | Max FPS toggle + API selector |
| Tests | 78 | 84 | fps/icd/edid/cap/profile/gui |
| Idle CPU | blocking | blocking | no timers added |

## v0.6.1 (real fullscreen + centred layout)

Tests 84 -> 85. No new timers/polling; fullscreen is one ClientMessage
per toggle. Binary/.deb sizes in the release report.

Gameplay FPS: NOT measured (no Waydroid host/GPU here). Expected
effects are estimates: refresh unlock up to panel Hz vs 60 cap,
Vulkan lower CPU overhead vs GLES (game-dependent), render-scale
2-4x GPU-bound. Sober 150-200 FPS is a single-app native runtime;
full-Android Waydroid overhead is higher — no parity claimed.

## v0.6.2 (shared folder)

| Metric | v0.6.1 | v0.6.2 | Note |
|---|---|---|---|
| CLI binary | 745,080 B | 758,088 B | share module |
| GUI binary | 722,072 B | 726,192 B | doctor shared-folder row |
| .deb | 449,272 B | 453,920 B | still <0.5 MB, 0 crates |
| Tests | 85 | 91 | real-fs share tests |

Shared folder cost: zero at runtime (no daemon/mount/polling); setup is
one mkdir + one symlink. Android-side visibility unproven here.

## v0.6.3 (Q4 Droidloom + Q5 WayTouch detect/info)

| Metric | v0.6.2 | v0.6.3 | Note |
|---|---|---|---|
| CLI binary | 758,088 B | 761,624 B | +2 detect/info modules lines |
| GUI binary | 726,192 B | 729,568 B | shared lib |
| .deb | 453,920 B | 455,234 B | still <0.5 MB, 0 crates |
| Tests | 91 | 92 | Q4/Q5 both-states |

Detect cost: a few PATH/desktop-file checks in doctor/runtime only;
no daemon/polling. Neither tool live-tested here (not installed).

## v0.6.4 (Q6 apklayer experimental engine profile)

| Metric | v0.6.3 | v0.6.4 | Note |
|---|---|---|---|
| CLI binary | 761,624 B | 767,304 B | apklayer plan + command builder |
| GUI binary | 729,568 B | 730,576 B | shared lib |
| .deb | 455,234 B | 457,890 B | still <0.5 MB, 0 crates |
| Tests | 92 | 93 | Q6 plan/refusal/validation |

apklayer figures quoted in-app are our 2026-12-31 CI measurements
(SPD rendered; 663 MB runtime, 2.8 GB disk, ~1.6 GiB extra RAM);
FPS not measured there or here. No daemon/polling added.

## v0.6.5 (batch install)

| Metric | v0.6.4 | v0.6.5 | Note |
|---|---|---|---|
| CLI binary | 767,304 B | 771,624 B | batch preflight + summary |
| GUI binary | 730,576 B | 731,352 B | shared lib |
| .deb | 457,890 B | 460,042 B | still <0.5 MB, 0 crates |
| Tests | 93 | 96 | batch normalise/preflight/extract-dir |

Batch cost: planning only, sequential installs, no daemon/polling.
Preflight reads each file once (same as single install did).

## v0.6.6 (app management)

| Metric | v0.6.5 | v0.6.6 | Note |
|---|---|---|---|
| CLI binary | 771,624 B | 777,424 B | app list/remove/clear/stop + guards |
| GUI binary | 731,352 B | 731,352 B | unchanged (dead-code stripped) |
| .deb | 460,042 B | 462,874 B | still <0.5 MB, 0 crates |
| Tests | 96 | 98 | exact commands + protected list |

App commands are one-shot subprocesses; no daemon/polling added.
Live remove/clear/stop unproven here (no Waydroid host).

## v0.6.7 (screenshot) + v0.6.8 (engine router + RAM budget)

| Metric | v0.6.6 | v0.6.8 | Note |
|---|---|---|---|
| CLI binary | 777,424 B | 800,192 B | capture + router + RAM budget |
| GUI binary | 731,352 B | 738,184 B | shared lib |
| .deb | 462,874 B | 474,110 B | still <0.5 MB, 0 crates |
| Tests | 98 | 109 | capture/router/RAM-budget |
| RAM cap | preset-dependent (mid 4 GB, high 8 GB) | 2048 MB all presets, 1536 MB on <=4 GB hosts | explicit --ram-mb only override |

Engine labels are measured CI numbers (droiduin +~190 MiB vs apklayer
+~1.6 GiB RAM, same 2D game); recommend itself is analysis-only, no
daemon/polling. Gameplay FPS still NOT measured here.

## v0.6.9 (Q7 droiduin engine profile + RAM-capped runs)

| Metric | v0.6.8 | v0.6.9 | Note |
|---|---|---|---|
| CLI binary | 800,192 B | 807,440 B | droiduin plan + command builder |
| GUI binary | 738,184 B | 740,216 B | shared lib |
| .deb | 474,110 B | 475,922 B | still <0.5 MB, 0 crates |
| Tests | 109 | 110 | Q7 plan/refusal/RAM-cap |

droiduin figures quoted in-app are our 2027-01-01 CI measurements
(SPD rendered; 103 MB download, ~393 MB disk, +~190 MiB RAM, install
2.2 s); FPS not measured there or here. Runs carry
DROIDUIN_MEMORY_LIMIT=2048 (1536 on <=4 GB hosts). No daemon/polling.

## v0.6.10 -> v0.6.11 (Q10 launch wiring + auto-fallback)

| Metric | v0.6.10 | v0.6.11 | Note |
|---|---|---|---|
| CLI binary | 689,744 B | 697,720 B | launch order/fallback/memory |
| GUI binary | 605,320 B | 605,320 B | unchanged |
| .deb | 401,972 B | 405,510 B | still <0.5 MB, 0 crates |
| Tests | 84 | 86 | launch order + remember validation |

Fallback cost: one extra subprocess only after a failed launch; no
daemon/polling. Winner remembered in engine-memory.conf (atomic write).
Real-engine launch/FPS unproven here (fake-engine run proven).

## v0.7.0 premium UI (pure Rust, 0 crates)
- GUI binary: 605,320 B (v0.6.11) -> 653,104 B (+47,784 B, +7.9%:
  embedded DejaVu glyph bitmaps ~17.5 KB + gradient/glass/hover
  renderer). CLI unchanged class. No WebView/Electron/assets.
- Idle RAM measured Xvfb demo home: VmRSS 2,608 kB. Event-driven
  repaint only (motion throttled >=4px), batched X11 rect fills.

## v0.7.1 (Q16 Quadra/Nightcap detect-info)

Tests 87 -> 88. Detect cost: 2 PATH + 2 desktop-file checks in
doctor/runtime only; no daemon/polling. Neither tool live-tested
here (not installed); RAM/FPS unmeasured, labelled as such.

## v0.7.2 Botclash-style UI (pure Rust, 0 crates)
- GUI binary: 653,104 B (v0.7.0) -> 663,416 B (+10,312 B, +1.6%:
  polygon/clipped-tile/emblem/stat-bar renderer, roster layout;
  gradient/glass/glow code removed). CLI 700,248 B.
- Idle RAM measured Xvfb demo home: VmRSS 2,616 kB (v0.7.0:
  2,608 kB). Event-driven repaint only (hover change, no timer,
  no mouse-reactive glow), batched X11 rect fills.
- Tests 88/88 clean-HOME. Screenshots screenshots/v072-* eye-read.
- .deb 435,856 B (sha256 972088f1...), extracted smoke: both
  --version 0.7.2 + GUI demo screenshot from extracted binary.

## v0.7.3 Botclash composition matched (pure Rust, 0 crates)
- Prompt gate: Botclash free:false / License Premium / Go Unlimited;
  preview matched side-by-side (screenshots/v073-side-by-side.png),
  own shaded robot drawn in code, no copied assets/code.
- GUI binary 664,472 B, idle VmRSS 2,992 kB Xvfb demo home.
- Tests 88/88. .deb 435,850 B sha256 d46d6c33…b15567, extracted
  smoke CLI+GUI --version 0.7.3.

## v0.7.4 Kicklab zoned UI (pure Rust, 0 crates)
- GUI binary: 664,472 B (v0.7.3) -> 674,544 B (+10,072 B, +1.5%:
  zoned layout, dynamic logo stage, telemetry/shelf renderer;
  robot renderer removed). CLI 700,248 B.
- Idle RAM measured Xvfb demo home: VmRSS 3,096 kB. Event-driven
  repaint only, batched X11 rect fills, no assets/WebView.
- Tests 88/88 clean-HOME. Screenshots screenshots/v074-* eye-read
  incl. side-by-side vs kicklab-demo-v3.
- .deb 439,810 B (sha256 57f48d6e...f508), extracted smoke:
  CLI+GUI --version 0.7.4 + GUI screenshot from extracted binary.

## v0.7.9 (Q18 AHL detect/info)
- Tests 93/93 clean-HOME. Detect cost: 1 PATH + 1 desktop-file check
  in doctor/runtime only; no daemon/polling.
- .deb 513,224 B sha256 697424fc...b09c; extracted smoke CLI+GUI
  0.7.9, fake-`ahl` PATH detect + doctor JSON `"ahl":true` + WARN row.
- GUI idle VmRSS 2,824 kB Xvfb (screenshots/v079-home.png eye-read).
- AHL RAM/FPS unmeasured by us; no launch wiring until SPD measured.

## v0.7.10 (logo/widgets/animation)
- GUI binary 838,552 B before dirty-path trim; idle RSS 3,576 kB Xvfb.
- Idle CPU 0 ticks/5s (blocked event loop, no timer).
- Animating (constant synthetic Dock sweep + 2 transitions, 5s):
  288 CPU ticks full-redraw -> 125 dirty fast path -> 90 with 30fps
  hover cap (~18% of one shared VM core; transitions/loading 60fps).

## v0.7.11 (crisp rendering)
- GUI binary ~1.11 MB (3x grayscale glyph atlas); idle RSS ~6.1 MB
  Xvfb (software framebuffer 960x640x4 + atlas).
- Idle CPU 0 ticks/5s. Busy loading animation 18 ticks/5s with
  overlay-region redraw at 30fps (310 ticks full-frame 60fps).
- Tests 97/97 clean-HOME; zoom compare screenshots/v0711-zoom-compare.png.

## v0.7.12 (GUI START auto-fallback + remembered winner, Q10 GUI)
- Tests 97 -> 99 clean-HOME. .deb 594,418 B sha256 204e23a2...c9a9
  (v0.7.11: 589,828 B; +4,590 B for fallback worker/order logic).
- CLI 792,808 B, GUI 1,121,848 B. GUI idle VmRSS 6,024 kB Xvfb
  (extracted .deb binary, screenshots/v0712-home.png eye-read).
- Fallback cost: one extra subprocess only after a failed launch;
  no daemon/polling/timers added. Fake-engine smoke proven
  (fail -> labelled fallback -> remembered -> winner first);
  real-engine launch/FPS unproven here.
