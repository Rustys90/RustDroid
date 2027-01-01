# Changelog

## 0.7.18 — 2027-01-01
- **Updater result no longer disappears (Rusty real PC).** Root
  cause: check outcomes were written only to the generic status
  line, rendered white-on-light behind the Dock; a failed check
  (e.g. old GitHub API rate limit) vanished with the loading
  overlay. Now Settings keeps a persistent outcome line inside the
  panel: checking / up to date / update available / plain error,
  with a Retry update check button after any failure or cancel.
  Download errors name the HTTP status; GitHub 403/429 rate limits
  are called out plainly with wait + Retry guidance. Loading bar
  unchanged. Includes 0.7.17 ARM64 install + Preview toggle fixes.

## 0.7.17 — 2027-01-01
- **ARM64-only game install fix (Rusty real PC, Delta APK).** Root
  cause: droiduin base package alone refuses arm64-v8a-only APKs;
  ARM translation is a separate ~4 MB Digitalis bridge component,
  and RustDroid wrongly reported it present whenever droiduin was
  installed. Now: ABI detected before install; arm64-only games
  auto-download the pinned bridge component (SHA-256 verified,
  loading bar) and install it via `droiduin component install
  arm64-bridge`, then install into droiduin. If that route fails,
  labelled fallback to apklayer, then Bifrost/Asgard (experimental,
  installs + starts); AHL detected-but-no-CLI and no-route cases
  fail plainly naming every route tried. 32-bit ARM goes apklayer
  first. CLI install shares the same job as GUI. Generic APK
  compatibility only.
- **Preview only toggle fix (Rusty bug).** Toggle was locked ON
  whenever doctor was NOT READY (even with engine present), so
  turning it off auto-turned back on. Now user-controlled, default
  OFF, persisted in ~/.config/rustdroid/preview.conf, never
  auto-flipped by doctor/setup/install; no-engine Install still
  plainly asks setup first and keeps the chosen game.
- Verified: arm64 fixture test (bridge missing -> auto-install ->
  droiduin success; droiduin failure -> labelled apklayer fallback).

## 0.7.16 — 2027-01-01
- **Update source: raw manifest, no GitHub API rate limit.** Default
  updater source switched from api.github.com releases/latest
  (unauthenticated 60/hour/IP limit can block checks) to
  raw.githubusercontent.com/Rustys90/RustDroid/main/update.json,
  which points at the release .deb + SHA-256. A saved update.conf
  still holding the old API default migrates automatically; real
  user overrides (env/config/--manifest) are kept, and the GitHub
  Releases API manifest format still parses if explicitly given.

## 0.7.15 — 2027-01-01
- **Video font everywhere (Rusty order).** All app text now uses the
  Comic History paper-cutout video fonts on every screen/widget:
  Inter Tight (small/body/label/head), JetBrains Mono Bold (titles,
  the video big word), Kaushan Script (hero/lead). Replaces the
  Liberation Sans SF-like atlas; same 3x supersampled 4-bit grayscale
  crisp-AA pipeline. All three fonts SIL OFL 1.1; font files +
  FONT-LICENSES.txt in tools/fonts/, licence shipped in .deb docs.
  Verified: tests 105/105 clean-HOME, extracted .deb CLI+GUI 0.7.15,
  home/settings/keymap screenshots eye-read (v0715-*.png).

## 0.7.14 — 2027-01-01
- **Install kick-home bug fix (Rusty real PC).** Root cause: no
  engine -> Preview only locked ON -> install was a dry preview,
  but completion treated it as installed and jumped Home with
  nothing downloaded. Now: choosing a game with no engine opens
  setup, keeps the chosen file, installs automatically after
  setup; preview outcomes stay on Install and say nothing was
  installed; install errors stay visible on Install tab.

## 0.7.13 — 2027-01-01
- **Auto-updater (Rusty: no constant uninstall/install).** Settings
  Check for Updates + Auto-check toggle, Play banner when a newer
  version exists, CLI `rustdroid update check|apply|status|auto`.
  Flow: manifest check -> .deb download with loading bar -> SHA-256
  verify (refuses unverified/mismatch) -> pkexec apt install in
  place -> restart prompt. Failure keeps old version + verified file
  + manual command (rollback-safe). Manifest: simple JSON or GitHub
  Releases API; source override RUSTDROID_UPDATE_URL / update.conf.
- Hosting blocker: default source github.com/Rustys90/RustDroid
  releases does not exist publicly yet (404 checked 2027-01-01);
  checks fail plainly until a public release repo is approved.
  Private repo would need a token in the app - not shipped.
- Verified: tests 103/103 clean-HOME (4 new updater tests incl.
  fake file:// manifest), fake HTTP manifest check smoke, extracted
  .deb smoke below.

## 0.7.12 — 2027-01-01
- **GUI START auto-fallback + remembered winner (Q10 GUI part).**
  START now tries one engine, and if it fails tries the other once
  — labelled in progress/log, never silent — then remembers the
  winner for that game (same engine-memory.conf as CLI). Order:
  explicit engine-segment click first, else remembered winner,
  else selected engine. Selector follows the winner after launch;
  picking a new game restores its remembered engine. Cancel never
  falls back. apklayer without systemd-run is skipped (RAM cap
  cannot be enforced) and the other engine still gets its try,
  instead of aborting the whole launch.
- **Bug fix:** START no longer requires a legacy instance profile
  file — light engines launch directly; a missing profile used to
  bounce START into setup even with an engine ready.
- CLI `launch` now remembers the winner on every success (was:
  only after fallback/pin), same rule as GUI.
- Verified: tests 99/99 clean-HOME (2 new: gui_launch_order
  pin/memory, START preview order); fake-engine smoke: droiduin
  exit 3 -> labelled apklayer fallback -> remembered -> next
  launch apklayer first; pinned droiduin success remembered.
  GUI worker path itself not fake-engine driven (dry preview +
  pure order tested; worker mirrors CLI logic). Real-engine
  launch/FPS still unproven here.

## 0.7.11 — 2027-01-01
- **Crisp UI fix (Rusty: unclear on real PC, not just screenshot).**
  Root cause: glyphs were 1-bit thresholded bitmaps (no antialiasing)
  drawn as 1px rects through a 0.855 fractional content scale, so
  11px caption text landed at ~9.4 device px with uneven merged
  strokes at every window size.
- Fix, pure Rust std-only 0 crates: 3x supersampled 4-bit grayscale
  glyph atlas (Liberation Sans, SIL OFL), text sampled at real device
  resolution (area-averaged downscale, bilinear upscale for
  HiDPI/fullscreen) with gamma-boosted alpha blending over a new
  software framebuffer; shapes/icons/hairlines coverage-antialiased;
  game logos bilinear in device space with AA rounded clip; content
  scale 0.855 -> 0.90, origin snapped to whole device pixels, caption
  11 -> 12px. No subpixel rendering (panel order unknown; grayscale
  AA is the safe crisp choice).
- Framebuffer replaces X pixmap/CopyArea with chunked PutImage;
  expose answered from framebuffer, dirty-region presents kept.
  Busy/loading frames redraw only the overlay region over a saved
  underlay at 30fps: measured 18 CPU ticks/5s Xvfb (full-frame was
  310), idle 0 ticks/5s, idle RSS ~6.1 MB (framebuffer + atlas).
- Verified: tests 97/97 clean-HOME (4 new crisp-render tests),
  screenshots home/settings/progress + zoom compare vs v0.7.10
  eye-read, extracted .deb smoke below.

## 0.7.10 — 2027-01-01
- **Logo + widgets better (Rusty).** New bespoke RustDroid brand mark
  drawn in code: gradient squircle (blue->purple->pink), robot head,
  antenna, play-button mouth; sidebar + menu bar + .deb SVG icon.
  Game logo stage: halo, rotating orbit dots (interaction only),
  glass pedestal, white frame, soft shadow. Widgets: gradient +
  gloss icon tiles (nav/Dock/stat/card), gradient START/primary/
  segmented/engine selector, layered panel shadows + sheen, budget
  bar green->blue gradient, library logo frames.
- **Animation here and there (Rusty), low-end safe.** Ease-out hover
  lift/shadow + fade-out, press dip, Dock proximity magnification
  (neighbours grow), 240ms screen slide-in, switch knob slide,
  segmented pop, Ready pulse, time-based loading spinner + bar
  stripe. 33ms wake only while animating or busy, dirty-region
  presents, double buffer kept (no flicker/glitch), idle fully
  blocked. RUSTDROID_REDUCE_MOTION=1 turns it all off.
- Max animation, still light: 16ms (60fps) wake for transitions/
  loading, 30fps cap for hover/dock-only frames, dirty-region fast
  path (skip wallpaper/chrome/panels/logo/text untouched by the
  dirty rect), Dock bounce on click, START shine sweep, search caret
  blink, launch entrance slide. Measured Xvfb synthetic sweep:
  idle 0 CPU ticks/5s, constant dock sweep + 2 screen transitions
  90 ticks/5s (~18% of one shared core), RSS 3,576 kB. Before the
  dirty fast path the same sweep cost 288 ticks.
- Verified: screenshots home/settings/progress/dock-hover eye-read,
  synthetic mouse dock magnification + screen transition, idle
  presents frozen (no timer), tests + extracted .deb smoke below.

## 0.7.9 — 2027-01-01
- **Q18 AHL detect/info (integration queue).** AHL (Jimbambuli/ahl,
  GPL-3.0, pinned v2026.12.31-0003) shown as experimental external
  native engine option beside droiduin default / apklayer fallback:
  doctor `[WARN] AHL engine` row (never PASS), `doctor --json`
  `ahl` field, `rustdroid runtime` lines + `rustdroid runtime ahl`
  info command. Detect via `ahl` in PATH or ahl.desktop.
- Honesty: brand new (4 stars, Dec 2026), upstream game screenshots
  are not our test, low-end RAM/FPS unmeasured by us, never
  bundled/auto-installed/default, no GPL code in this MIT shell;
  pinned release + upstream .sha256/.sig verify route only. No
  launch wiring until same-game (SPD) measured vs droiduin.
- Note: AHL code landed during concurrent 0.7.7/0.7.8 UI work and
  was counted in their 93 tests; this release formalises + verifies
  it as its own slice. Tests 93/93 clean-HOME (Q18 test included).

## 0.7.8 — 2027-01-01
- **Everything macOS, inside too (Rusty final).** Interior Finder/
  System Settings style: source-list sidebar with coloured icon
  squares, toolbar hairline, grouped inset lists (white panels,
  hairline separators), segmented controls, green toggles, search
  field, capsule badges, disclosure chevrons, overlay scrollbar,
  blue focus ring, sheet-style progress dialog with animated
  spinner + loading bar + Cancel, Dock magnification/running dots,
  menu bar, traffic lights, frosted window on wallpaper. Orange/
  cream/dark-budget system removed; blue/grey mac palette, soft
  shadows, 8-18px corners. Generic layout patterns only, no Apple
  assets/trade dress.
- **SF-like font.** Embedded glyphs regenerated from Liberation Sans
  Regular/Bold (Helvetica-metric open font, SIL OFL 1.1; no Apple
  font bundled) at macOS hierarchy sizes: caption 11 / body 13 /
  label 13 / headline 15 / title 22 / hero 28.
- Verified: tests 93/93, screenshots home/settings/install/setup/
  keymap/progress eye-read. Menu/traffic-light clicks and draggable
  windows still visual-only (one window, screens as apps).
## 0.7.7 — 2027-01-01
- **Glitch fix (Rusty real PC: "screen is just glitching").** Root
  cause: frames drawn direct to the visible window (thousands of
  PolyFillRectangle requests visible mid-frame) + a full redraw per
  Expose sub-rectangle and per ConfigureNotify resize step. Now:
  offscreen pixmap double buffer, one CopyArea present per frame,
  expose damage answered from the pixmap (no redraw), resize bursts
  coalesced (exposes swallowed), hover copies only changed widget
  rects, window backing-store + matching background, sync per frame.
  Measured (Xvfb stress): 30 expose damages -> 0 redraws, rect-only
  copies; 20-step resize burst -> 2 frames; after-stress screenshot
  pixel-identical; idle VmRSS 3,256 kB.
- **macOS-lookalike UI (Rusty pivot, from his macos-lookalike
  space).** Wallpaper, menu bar, frosted window + traffic lights,
  sidebar, Dock with working app icons (magnification, running
  dots), mac segmented controls/switches/buttons. Real game logos
  kept. Pure Rust std-only, 0 crates, raw X11.
- **Setup actually starts + loading bars everywhere (Rusty rules).**
  Set up RustDroid / `rustdroid setup` downloads pinned droiduin
  v0.5.1, verifies hard-coded SHA-256
  74312a59...dc01 (cross-checked vs upstream SHA256SUMS), then the
  system pkexec install prompt. `--plan` shows the old plan only.
  Add Game / Install a game opens the file picker and installs the
  chosen file itself (was: click did nothing visible). Install,
  setup and picker run on worker threads with an animated loading
  bar: stage text, percent when known, Cancel, plain errors, game
  appears in Library with real logo on success.
- **Full audit fixes (3 passes + verify).** apklayer launches
  RAM-capped via systemd user scope MemoryMax (refused uncapped;
  GUI engine selector now honoured); seek-only APK/bundle
  inspection + streaming SHA-256 (no whole-file RAM); Sober
  ban-risk labelled everywhere; doctor duplicate rows removed;
  --ram-mb/profile over 2048 refused (2 GB hard budget); budget
  panel shows this PC's real cap/engine RAM; LICENSE + DejaVu
  NOTICE shipped; .deb Depends/copyright/changelog/desktop Icon;
  broken-pipe panic fixed.
- Verified: tests 93/93 clean-HOME; fake-engine + real Shattered
  Pixel Dungeon APK install end-to-end (package + recent + real
  logo); setup download 103 MB + hash verified on this VM (no
  pkexec here, plain error with exact sudo command); screenshots
  home/install/settings/setup/progress eye-read.
- Honest limits: real-PC glitch/install/setup-prompt still to be
  confirmed by Rusty; gameplay FPS unproven; WebP/vector icons
  fall back to labelled initials.

## 0.7.6 — 2027-01-01
- **Clean home (demo v2) in Rust + real game logos.** Rusty: v0.7.4
  home "very mangled", settings fine. Home rebuilt zoned/clean:
  cream field, dark nav rail (active inset tile + orange edge),
  search well + Ctrl K, mint Ready pill, segmented 720p|60 chip,
  featured white card (FEATURED tag, real game name, dotted orbit
  rings, meta tags, orange START keycap, icon-only quick tools),
  dark budget panel (2 GB hard cap, segmented bar + knob, stat
  rows, droiduin/apklayer selector), library shelf tiles + dashed
  Add APK, utility ghost buttons. Settings/Install/Keymap/Setup
  keep the orange ticket system.
- **Actual logo from the downloaded APK** (`src/icon.rs`, pure Rust
  std-only, 0 crates): manifest `android:icon`/`roundIcon` resource
  id -> `resources.arsc` values (best density/anydpi, sparse +
  complex entries handled) -> PNG decode (palette/grey/RGB/RGBA,
  filters, bit depths 1-16) or adaptive-icon XML background +
  foreground layers composited (PNG or colour). Bundles resolve via
  base APK; `.apk` reads are seek-only (never whole file in RAM).
  Real app label resolved from manifest/resources. RGBA cached per
  package in `~/.cache/rustdroid/icons/<package>.rgba` (invalidated
  when the game file is newer). Centre stage + library tiles show
  the real logo; source labelled on the featured card.
- CLI `rustdroid icon <game file> [--out file.ppm]` prints package,
  label, size, source; PPM proof never overwrites.
- Verified: Shattered Pixel Dungeon adaptive icon
  (res/BW.xml: res/Gx.png + res/as.png, 256x256, label resolved)
  and Luanti (res/GX.png 96x96) eye-verified in GUI screenshots
  (screenshots/v076-home.png) + extracted PPM vs reference layers;
  tests 89 -> 92 clean-HOME; extracted .deb smoke CLI+GUI 0.7.6 +
  icon command; GUI binary 738,744 B, idle VmRSS 3,452 kB Xvfb
  with real logos loaded. .deb 471,664 B sha256 80ac2c75...ab35.
- Honest limits: WebP-only icons, vector-drawable adaptive layers,
  interlaced PNGs and zip64 archives fall back to labelled
  initials (no pure-Rust WebP decoder yet); gameplay FPS / real-PC
  test still unproven.

## 0.7.5 — 2027-01-01
- **Q17 Nightcap-Android detect/info, distinct from Nightcap-Mac.**
  Doctor row + `--json` `nightcap_android` + runtime lines (pinned
  v0.7.4, Apache-2.0, SHA256SUMS verify route, never bundled/default).
  Both editions ship /usr/bin/nightcap, so Android is told apart by
  its mocktail engine binary / io.github.CoderDayton.nightcap app id
  (pure `classify_nightcap`, unit + fake-binary PATH tested).
- Measured labels replace "unmeasured" per roblox-native-test
  (software-render runner, login only): Nightcap-Android login
  eye-verified +764 MiB / ~463 MB disk; Quadra login eye-verified
  +1,536 MiB / ~1.37 GB; Nightcap-Mac login window unproven +345 MiB.
  Gameplay FPS unmeasured all; ban-risk WARN always; Sober stays
  the recommended Roblox route.
- Tests 88 -> 89 (clean-HOME).

## 0.7.4 — 2027-01-01
- **UI: Kicklab demo v3 built in Rust, zoned layout.** Rusty approved
  the expressive demo, then ordered: selected game's LOGO in the
  centre (dynamic per game, initials/shield/disc/starburst drawn in
  code, RD fallback — no fixed character/centrepiece) and clear
  divided parts. Zones with distinct panels/separators + tab labels:
  left nav rail, top status bar (search + Ready + resolution),
  FEATURED title block, LOGO STAGE cover card (bricks/arch/banners/
  torches/stamp/barcode), right BUDGET telemetry panel (segmented
  +190 MiB ring, 2 GB cap, memory segments, frame-pacing graph,
  tool row), bottom LIBRARY SHELF cartridges + ADD APK, ENGINE +
  START zone (droiduin/apklayer selector, 3D START keycap).
  Install/Keymap/Settings/Setup in same orange/cream/brown system.
  Pure Rust std-only, 0 crates, raw X11, event-driven repaint.
- All actions preserved (nav, install/browse, keymap edit/save,
  settings/resolution/Max FPS, setup engine cards, tools, START,
  Downloads/Install/Engine/List apps, package field).
- Verified: tests 88/88 clean-HOME, Xvfb screenshots eye-read
  home/install/keymap/settings/setup + side-by-side vs demo
  (screenshots/v074-*), extracted .deb smoke CLI+GUI 0.7.4 +
  extracted GUI screenshot. GUI binary 674,544 B, idle VmRSS
  3,096 kB Xvfb demo home. .deb 439,810 B sha256 57f48d6e...f508.
- Honest limits: logo is drawn initials emblem, not real game icon
  art; frame-pacing graph is illustrative target shape, RAM ring is
  measured +190 MiB class figure, not live telemetry; gameplay FPS
  / real-PC test still unproven.

## 0.7.3 — 2027-01-01
- **UI redo: Botclash composition matched at high fidelity.**
  Rusty rejected v0.7.2 ("terrible") and ordered the MotionSites
  template used. Prompt gate checked exactly: Botclash page data
  says free:false, "License Premium", "Includes Prompt, HTML code",
  "Go Unlimited" — prompt/code are NOT free, no payment/login
  bypass attempted. Public preview image downloaded for reference
  and matched side-by-side; own robot redrawn in code (no copied
  character/assets/code), pure Rust std-only 0 crates raw X11.
- Home now mirrors template: huge shaded robot centrepiece filling
  the arena (gradient helmet dome, panel seams, black eye sockets,
  red ring eyes, muzzle/chin plates, layered black scarf folds,
  faceted shoulder armour), translucent roster cards left with
  mini-robot thumbs (selected solid white + wider, ADD GAME),
  right big "2 GB" + RAM CAP chip + game name/Class Light + thin
  stat bars, grey clipped skill tiles, dark double-outline
  letterspaced START bottom-right, slim bottom strip (package
  field/List apps/Downloads/Install/Engine). Bottom card clutter
  and tiny emblem deleted.

## 0.7.2 — 2027-01-01
- **UI redesign: Botclash (Game UI) template, recreated in Rust.**
  Rusty sent motionsites.ai/templates/3d and ordered a niche
  template used fully, its code replaced with very light Rust
  (v0.6.10 "VERY avg", v0.7.0 dark glass/glow "ai slop" — both gone).
  Chosen: Botclash, https://motionsites.ai/design/robot-battle-arena
  (game screen for picking a fighting robot).
- Licence basis: MotionSites terms (motionsites.ai/terms) allow
  copying prompt/source into own projects and publishing/selling
  apps created, but not reselling/redistributing the prompt or
  source itself. We have NO paid access and did NOT obtain the
  prompt, code, assets or character: the design language/layout was
  recreated from the public preview only, in pure Rust std-only
  raw X11 (0 crates, no WebView/assets). Centre emblem is our own
  abstract geometric drawing in code.
- Adapted elements: light studio background, sharp white roster
  cards left (thumb + UPPERCASE name + engine sub + format badge,
  selected brightest with red bar, ADD GAME card), huge centre
  emblem + selected game name, right big "2 GB / RAM CAP" number
  (level slot) + ENGINE stat rows (RAM USE +190 MiB / FPS TARGET /
  SCREEN / ENGINE LOAD, thin black bars), clipped-corner dark
  skill tiles (Keys/Shot/Full/Mute), black letterspaced START
  button bottom-right, top bar black parallelogram logo + title +
  uppercase nav (HOME INSTALL KEYMAP SETTINGS SETUP) + white
  status/resolution pills, red accent only (selected bar, emblem
  eyes, focus). No gradients/glow/glass/emerald.
- Install/Keymap/Settings/Setup/Downloads in the same system:
  full-width white sharp panels, black primary buttons, white
  bordered buttons, uppercase headings, hover = border darken +
  slight lift/shadow, pressed invert, red focus ring. All existing
  actions/labels preserved (Downloads, Install a game, Light setup
  (droiduin), No games yet, roblox APK/droiduin, Not ready, 720p,
  ban-risk line, +190 MiB RAM badge); PLAY -> START and old
  geometry tests updated to the new layout.
- Verified: tests 88/88 (clean HOME), Xvfb screenshots eye-read
  (home/home-hover/install/keymap/settings/setup-welcome,
  screenshots/v072-*). GUI binary/RAM in BENCHMARKS.md.
- Honest limits: stat bars are class indicators from measured
  figures, not live telemetry; emblem is abstract geometry, not
  game cover art; live gameplay FPS still unproven.

## 0.7.1 — 2027-01-01
- Q16 Quadra + Nightcap native Roblox routes: detect/info only beside
  Sober/Cordial. Doctor rows + --json `quadra`/`nightcap`, runtime
  lines with pinned tags (Quadra v0.55.1 MIT, Nightcap v0.3.4
  GPL-3.0 external-only), SHA256SUMS verify route, no curl|bash.
- Honesty: unofficial clients, ban-risk warning, low-end RAM/FPS
  UNMEASURED by us, desktop macOS client not Android — rows stay
  WARN even when detected, never default, Sober stays the only
  recommended Roblox route. Nothing bundled/auto-installed.
- Tests 87 -> 88 (clean-HOME run; real-HOME GUI tests can fail from
  leftover ~/.config/rustdroid/games state — pre-existing, noted).
- Honest limit: neither installed here; detected-state is
  unit-tested + fake-binary PATH smoke. Live use unproven.

## 0.7.0 — 2027-01-01
- **Premium UI redesign** (Rusty: v0.6.10 home "looks VERY avg";
  design language: layered depth, glass panels, gradient glow,
  3D-feel tiles, mouse-reactive hero — inspiration only, no copied
  templates/assets/code). Pure Rust std-only, 0 crates, raw X11,
  no WebView/Electron/heavy assets.
- Embedded DejaVu glyph bitmaps (6 sizes, tools/gen_font.py) replace
  the single core X font: real type scale (hero/title/heading/body/
  small), batched PolyFillRectangle rendering, correct visual-mask
  colour conversion (BGR visuals included).
- New layout: clean sidebar with logo/engine card/RAM bar, page
  title + status pill + resolution chip top bar, gradient hero with
  mouse-reactive glow rings + parallax, glass section cards with
  shadows/top-light, cover-art game tiles with engine/format badges,
  engine choice cards with measured RAM badges, switches, segmented
  controls, dashed empty state, labelled tool rail, doctor status
  dots. Hover = lift + deeper shadow + highlight; pressed/hover/
  disabled/focus-visible states; responsive scaling to window size
  with inverse click mapping; repaint only on events (motion
  throttled), 0% idle CPU.
- Verified: tests 86 -> 87, Xvfb screenshots eye-verified
  (home/hover/install/keymap/settings/setup, screenshots/v070-*).
  GUI binary and idle RAM measured in BENCHMARKS.md.
- Honest limits: no true alpha/blur (fake glass via gradients),
  motion is hover/mouse-reactive only (no timer animation, by
  design for low-end), live gameplay FPS still unproven.

## 0.6.11 — 2027-01-01
- Q10 launch wiring + auto-fallback runner: `rustdroid launch <pkg>`
  tries the remembered engine first, else droiduin (RAM-capped
  DROIDUIN_MEMORY_LIMIT) -> apklayer. Fallback is labelled, never
  silent, one step only; the winning engine is remembered per game
  (engine-memory.conf, atomic write) so next launch tries it first.
  `--engine droiduin|apklayer` pins one engine (remembered on success),
  `--no-fallback` tries only the first, unknown flags refused (were
  silently ignored). Dry-run prints the full order, writes nothing.
- apklayer launch has no invented RAM cap (no known upstream env);
  labelled heavy (+~1.6 GiB measured) in router/doctor as before.
- Tests 84 -> 86. Proven: unit tests + dry-run orders (default /
  pinned / remembered / no-fallback / bad flag rc=2) + fake-engine
  run (droiduin exit 3 -> labelled apklayer fallback -> remembered).
- Honest limit: real engines not installed here; a game that exits
  nonzero on quit would trigger one labelled fallback (--no-fallback
  avoids it). Live game/FPS still unproven.

## 0.6.10 — 2027-01-01
- **Waydroid removed** (Rusty: "Remove waydroid dawg my pc can't
  handle it"; 3.2 GB usable RAM, 2 GB max). Deleted google.rs,
  setup.rs, share.rs, capture.rs (GAPPS/Android-16 init, one-click
  container setup wizard, /sdcard share, Android screencap) and all
  Waydroid commands/props/doctor rows/router route. No hidden path.
- New stack: **droiduin light default** (measured 103 MB / ~393 MB /
  +~190 MiB RAM), **apklayer compat fallback** (~691 MB / 2.8 GB /
  +~1.6 GiB), **Sober/Cordial external for Roblox** (Sober detect
  added). Lepton/Droidloom/WayTouch detect removed with the
  container stack.
- CLI/GUI retargeted: setup = light plan, google = honest limits +
  microG/Aurora/F-Droid route, install/launch/app via droiduin
  (RAM-capped), bundle install via droiduin, .obb-only refused
  honestly, tune/fps guidance-only, host screenshot, host shared
  folder, keymap --via adb only, doctor READY = Wayland + engine.
- Router: droiduin -> apklayer only; API>35/arm32 = "no light
  engine guaranteed — try apklayer". Per-game memory drops waydroid.
- Honest limits: no full Android, no Play Store/Google sign-in,
  compat = droiduin+apklayer only, heavy-game/FPS unproven.
  Tests 110 -> 84 (deleted-module tests removed with their code).

## 0.6.9 — 2027-01-01
- Q7 droiduin promoted to optional experimental engine (like apklayer
  Q6): `rustdroid runtime droiduin` = pinned v0.5.1 user-triggered
  plan (.deb 102,626,732 B, SHA256SUMS verify, own apt install, undo);
  subcommands status|list|install <game.apk|.apkm|.apks|.xapk>|run|stop
  <pkg> [--dry-run] refuse cleanly when droiduin is absent and validate
  package/file first. Commands verified against upstream docs/usage.md
  (status = `droiduin doctor`).
- RAM-capped runs (Q8/Q9 no-fork lever): `run` launches via
  `env DROIDUIN_MEMORY_LIMIT=<budget>` — 2048 MB, or 1536 MB on
  <=4 GB hosts — so a game can never exceed Rusty's 2 GB budget.
- Doctor row + --json `droiduin`; runtime list includes droiduin with
  measured label (103 MB / ~393 MB disk / +~190 MiB RAM, SPD in CI,
  FPS not measured). Apache-2.0 external-only, never bundled/default;
  Waydroid Android 16 stays default. Tests 109 -> 110.
- Honest limit: droiduin not installed here, so detected-state command
  building is unit-tested; live engine use, Roblox/heavy games and
  real-GPU FPS still unproven.

## 0.6.8 — 2027-01-01
- Engine router shipped (Q10, code was in tree unshipped):
  `rustdroid engine recommend <game.apk>` analyses the APK (ABIs,
  native libs, minSdk, package) and orders engines lightest-first —
  droiduin (measured 103 MB / ~393 MB disk / +~190 MiB RAM) ->
  apklayer (measured ~691 MB / 2.8 GB / +~1.6 GiB) -> Waydroid
  (full Android, heaviest). arm32-only skips droiduin, API>35 goes
  Waydroid, Roblox/Unity warnings, per-game remembered engine wins.
  Engines stay separate programs (licences never merge).
- RAM budget hard cap (Q8): presets never allocate over 2048 MB;
  hosts <=4096 MB cap at 1536 MB (Rusty's 3.2 GB PC class). Only
  explicit `--ram-mb` exceeds 2 GB, with a printed warning.
  Doctor row + --json `ram_budget_mb`/`low_ram`; under 4 GB doctor
  recommends light engines first. Tests 107 -> 109.
- Honest limit: recommend is analysis only — auto-fallback runner,
  droiduin engine profile (Q7) and live engine launches not in this
  slice; gameplay FPS still unproven here (no Waydroid host).

## 0.6.7 — 2027-01-01
- Screenshot: `rustdroid screenshot [file.png] [--dry-run]` captures the
  Android screen (the game) via `waydroid shell screencap -p` into
  /sdcard/RustDroid, verifies PNG magic + non-empty, moves it to the
  destination (default ~/Pictures/RustDroid/rustdroid-<time>.png).
  Never overwrites, .png only, unknown flags refused, session check.
- GUI camera button fixed: it only captured the host desktop and always
  overwrote ~/Pictures/rustdroid-screenshot.png. Now Android first,
  host (grim/scrot/import/gnome-screenshot) fallback, unique name each
  time, status says which screen was captured. Tests 98 -> 101.
- Honest limit: capture/finalize proven by unit tests + dry-run here;
  live screencap on a real Waydroid host still unproven (no host here).
  Some games with secure surfaces may capture black (Android rule).

## 0.6.6 — 2027-01-01
- App management: `rustdroid app list|remove <pkg>|clear <pkg>|stop <pkg>
  [--dry-run]`. Uses Waydroid's real `app list`/`app remove` (verified
  against man waydroid(1) — there is no `app uninstall`); clear/stop via
  Android shell `pm clear` / `am force-stop`, no root for user apps.
- Safety: remove/clear refuse without `--yes` (print what would happen,
  nothing runs); protected system/Google packages (SystemUI, Settings,
  Play Store/Services, package installer, shell) refused for all three;
  unknown flags refused; session-running check before real runs.
  Tests 96 -> 98.
- Honest limit: proven by unit tests + dry-run here; live remove/clear/
  stop on a real Waydroid host still unproven (no host here).

## 0.6.5 — 2027-01-01
- Batch install: `rustdroid install a.apk b.xapk c.obb [--dry-run]`.
  All files are checked/planned first (all-or-nothing preflight) — one
  bad file refuses the whole batch with every error listed, nothing
  half-installs. Then installs in order, continues past a runtime
  failure, ends with `batch: X/Y installed`, exit 1 if any failed.
  Duplicates dropped, unknown flags refused, max 32 files per batch.
- Bug fix found by batch: bundle extract dir now hashes the full path,
  so two same-named bundles in different folders no longer share one
  extract dir and overwrite each other's splits. Tests 93 -> 96.
- Honest limit: batch proven by unit tests + dry-run here; live
  multi-install on a real Waydroid host still unproven (no host here).

## 0.6.4 — 2027-01-01
- Q6 apklayer promotion: optional experimental engine profile
  ("lighter, fewer games may work", Waydroid Android 16 stays default).
  `rustdroid runtime apklayer` = pinned v0.5.32 user-triggered plan
  (right-codename .deb, SHA256SUMS verify, own apt install, setup
  prerequisites Wayland/PipeWire/dbus/GPU, undo); subcommands
  status|list|install <game.apk>|run|stop <pkg> [--dry-run] refuse
  cleanly when apklayer is absent and validate package/apk first.
  Measured labels from our 2026-12-31 CI test (SPD rendered, 663 MB
  runtime, 2.8 GB disk, ~1.6 GiB extra RAM, FPS unmeasured).
  AGPL external-only, never bundled/auto-installed. Tests 92 -> 93.
- Honest limit: apklayer not installed here, so detected-state command
  building is unit-tested; live engine use unproven on this machine.
  Roblox/heavy games on apklayer still unproven.

## 0.6.3 — 2026-12-31
- Q4 Droidloom + Q5 WayTouch (community queue): detect/info only.
  Doctor rows + --json `droidloom`/`waytouch`, `rustdroid runtime`
  lines with honesty labels (experimental preview / unmeasured /
  NOASSERTION link-out only; WayTouch young/unproven, repeat-tap
  anti-cheat caution, pinned v2.4.0 + SHA256SUMS verify route).
  Never default, nothing bundled/auto-installed; built-in keymap
  and Android 16 Waydroid stay default. Tests 91 -> 92.
- Honest limit: neither tool installed here, so detected-state is
  unit-tested, live use unproven. Q6 apklayer promotion still queued.

## 0.6.2 — 2026-12-31
- Shared folder: `rustdroid share status|setup|undo [--dry-run]`.
  Real folder in Android storage (/sdcard/RustDroid), host shortcut
  ~/RustDroid-Shared -> it. No root/mount/daemon; undo removes only the
  shortcut, never files; setup refuses to replace a real folder or
  foreign symlink at either path; media-missing gives start-Waydroid
  guidance. Doctor row + --json `shared_folder`. Tests 85 -> 91
  (real-filesystem temp tests: both-ways visibility, idempotent setup,
  undo keeps files, refusal cases, dry-run changes nothing).
- Honest limit: Android-side visibility unproven here (no Waydroid
  host); host filesystem behaviour is measured. Some apps need storage
  permission for /sdcard; media apps may lag on media scan.

## 0.6.1 — 2026-12-31
- Real fullscreen (was disabled-labelled): expand strip button + F11
  toggle, Esc leaves. EWMH _NET_WM_STATE_FULLSCREEN explicit add/remove
  ClientMessage to root (state can't drift); no-WM = ignored, no crash.
- Layout centres in windows bigger than 960x640 (fullscreen/resize):
  panel border, clicks/hover subtract the same offset — verified by
  Xvfb screenshot + offset click toggling state. Tests 84 -> 85.
- Honest limit: actual WM fullscreen unproven here (Xvfb has no WM);
  Android surface itself is Waydroid's window, not resized by this.

## 0.6.0 — 2026-12-31
- Max FPS mode + Vulkan-first (Sober mechanics studied clean-room,
  proprietary runtime not copied): doctor Vulkan driver (RADV/ANV/NVK/
  NVIDIA/lavapipe via ICD files) + panel refresh (EDID) rows and
  --json fields, recommended renderer with GLES fallback warnings.
- `rustdroid fps [--max] [--hz N] [--api auto|vulkan|gles] [--apply]
  [--undo] [--package com.roblox.client]`: refresh unlock (Android
  peak/min/user refresh settings), one window, no suspend, animations
  off, HWUI skiavk/skiagl, FPS bottleneck checklist ordered by impact
  with estimate labels, host 60 Hz compositor-lock guidance
  (gamescope -r / cage-xtmapper --refresh-mhz), present-mode/GameMode
  guidance. Dry-run default, reversible.
- Roblox FramerateCap edit in the game's own GlobalBasicSettings XML
  (backup, close-game-first); no FastFlag allowlist bypass.
- Per-game profiles: --max-fps --api --hz, applied on launch, old
  profiles still load. GUI Settings Max FPS toggle + Auto/Vulkan/GLES
  selector, top bar shows panel Hz when on.
- Honest limit: Sober 150-200 FPS = single-app native runtime;
  Waydroid full-Android overhead higher, gameplay FPS unproven here.

## 0.5.0 — 2026-12-31
- One-click auto-setup: GUI wizard + `rustdroid setup [--dry-run] [--yes]
  [--image latest|official] [--translator libndk|digitalis|none] [--undo]`.
  Detects distro/binder/Wayland/GPU/tier/existing state, skips done steps,
  resumes after failure. apt first-class (official repo added explicitly,
  never curl|bash), pkexec preferred/sudo fallback, every admin command
  listed before any password prompt, no credentials handled/logged.
- UI redesign (familiar emulator layout patterns only, no copied assets):
  left icon sidebar, home game-library grid (Play Store + Install pinned
  first), top status/resolution bar, right quick-tools strip (real
  functions only; fullscreen disabled-labelled).
- Q1-Q3 community queue: Lepton A14 experimental profile detect/info
  (licence gate NOASSERTION = link-out only, pinned tag, hash verify
  command, never default), apklayer detect/info, Cordial detect/info
  with ban-risk warning. Doctor + --json rows for all three.

## 0.4.0 — 2026-12-31
- Heavy low-end optimisation: potato preset/tier, `tune` (dry-run/apply/undo),
  per-game profiles, doctor bottleneck ranking + `--json`, opt-level s.
- Resolution ladder 180p..8K hardware-locked (GUI locked states, CLI rejects).
- Translator: libndk default + Digitalis open experimental; libhoudini dead warning.
- Simple professional UI: Play/Install/Keymap/Settings, big PLAY, advanced
  hidden, icons/states/keyboard path, contrast >=4.5:1 measured.
- Bug fixes: Wayland socket/process detection, install contents sniffing +
  rename normalise + SHA-256/permissions, SurfaceFlinger FPS guidance,
  keymap coalescing + release-all tests, keymap conflict warning.
- Packaging: icon + AppStream metainfo in .deb.

## 0.3.0 — 2026-12-31
- Google auth status/setup, custom APK/bundle/OBB install, Android 16
  community default + official fallback, RustDroid branding.
