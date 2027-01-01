//! Low-end optimisation: resolution ladder + hardware gating, tune
//! commands, per-game profiles, bottleneck ranking, translator choice.
//! Pure logic + exact command generation; everything dry-runnable and
//! stored per-game; light engines own their windows. No payloads
//! bundled: engines are user-triggered pinned downloads only.

use crate::{config_dir, valid_package, Host};
use std::fs;
use std::path::PathBuf;

// ---------- resolution ladder 180p..8K, hardware-gated ----------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Resolution {
    pub label: &'static str,
    pub width: u32,
    pub height: u32,
    pub density: u32, // sane dpi for the rung
}

pub const LADDER: &[Resolution] = &[
    Resolution { label: "180p", width: 320, height: 180, density: 120 },
    Resolution { label: "240p", width: 426, height: 240, density: 120 },
    Resolution { label: "360p", width: 640, height: 360, density: 140 },
    Resolution { label: "480p", width: 854, height: 480, density: 160 },
    Resolution { label: "540p", width: 960, height: 540, density: 180 },
    Resolution { label: "720p", width: 1280, height: 720, density: 213 },
    Resolution { label: "900p", width: 1600, height: 900, density: 240 },
    Resolution { label: "1080p", width: 1920, height: 1080, density: 280 },
    Resolution { label: "1440p", width: 2560, height: 1440, density: 320 },
    Resolution { label: "4K", width: 3840, height: 2160, density: 400 },
    Resolution { label: "8K", width: 7680, height: 4320, density: 560 },
];

/// Android/CDD ceiling: no larger than 8K in either orientation, and
/// SurfaceFlinger caps surfaces at min(maxTextureSize, maxViewportDims).
pub const ANDROID_MAX_W: u32 = 7680;
pub const ANDROID_MAX_H: u32 = 4320;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HwCaps {
    pub display_max: Option<(u32, u32)>, // native panel max, if detected
    pub gpu_max_texture: Option<u32>,    // GL_MAX_TEXTURE_SIZE if known
    pub ram_mb: u64,
    pub gpu: bool,
}

impl HwCaps {
    pub fn from_host(h: &Host) -> HwCaps {
        HwCaps {
            display_max: h.display_max,
            // No GL context in the shell: use a conservative vendor-free
            // assumption only when a GPU exists; doctor says "assumed".
            gpu_max_texture: if h.gpu_vendor.is_some() { Some(8192) } else { Some(4096) },
            ram_mb: h.ram_mb,
            gpu: h.gpu_vendor.is_some(),
        }
    }
    /// RAM sanity cap: framebuffers + game textures scale with pixels.
    fn ram_cap(&self) -> (u32, u32) {
        match self.ram_mb {
            0..=4096 => (1280, 720),
            4097..=8192 => (1920, 1080),
            8193..=16384 => (2560, 1440),
            16385..=32768 => (3840, 2160),
            _ => (7680, 4320),
        }
    }
    /// Unlocked ceiling = min(display, GPU texture, RAM cap, Android 8K).
    pub fn ceiling(&self) -> (u32, u32) {
        let (mut w, mut h) = (ANDROID_MAX_W, ANDROID_MAX_H);
        if let Some((dw, dh)) = self.display_max {
            // Allow portrait panels: compare long/short edges.
            let (dl, ds) = (dw.max(dh), dw.min(dh));
            w = w.min(dl);
            h = h.min(ds.max(180));
            // A 720p panel unlocks 720p landscape, not 1280x1280.
            if dl <= 1280 { h = h.min(720); }
            if dl <= 1920 && dl > 1280 { h = h.min(1080); }
            if dl <= 2560 && dl > 1920 { h = h.min(1440); }
            if dl <= 3840 && dl > 2560 { h = h.min(2160); }
        }
        if let Some(t) = self.gpu_max_texture {
            w = w.min(t);
            h = h.min(t);
        }
        let (rw, rh) = self.ram_cap();
        w = w.min(rw);
        h = h.min(rh);
        (w, h)
    }
    pub fn unlocked(&self, r: &Resolution) -> bool {
        let (cw, ch) = self.ceiling();
        r.width <= cw && r.height <= ch
    }
    pub fn lock_reason(&self, r: &Resolution) -> String {
        if self.unlocked(r) {
            return "unlocked".into();
        }
        if let Some((dw, dh)) = self.display_max {
            if r.width > dw.max(dh) {
                return format!("locked: needs a {} display (yours max {}x{})", r.label, dw, dh);
            }
        }
        if let Some(t) = self.gpu_max_texture {
            if r.width > t || r.height > t {
                return format!("locked: GPU max texture {t}px is below {}", r.label);
            }
        }
        let (rw, rh) = self.ram_cap();
        if r.width > rw || r.height > rh {
            return format!("locked: {} MB RAM sanity cap is {}x{} (framebuffers+textures)", self.ram_mb, rw, rh);
        }
        format!("locked: above hardware ceiling {:?}", self.ceiling())
    }
    pub fn unlocked_labels(&self) -> Vec<&'static str> {
        LADDER.iter().filter(|r| self.unlocked(r)).map(|r| r.label).collect()
    }
}

pub fn parse_resolution(s: &str) -> Result<(u32, u32, u32), String> {
    // Returns (width, height, density). Ladder label or custom WxH.
    let lower = s.to_ascii_lowercase();
    if let Some(r) = LADDER.iter().find(|r| r.label.to_ascii_lowercase() == lower) {
        return Ok((r.width, r.height, r.density));
    }
    if let Some((w, h)) = lower.split_once('x') {
        let w: u32 = w.parse().map_err(|_| format!("bad resolution '{s}' (use 720p or 1280x720)"))?;
        let h: u32 = h.parse().map_err(|_| format!("bad resolution '{s}' (use 720p or 1280x720)"))?;
        if !(320..=ANDROID_MAX_W).contains(&w) || !(180..=ANDROID_MAX_H).contains(&h) {
            return Err(format!("resolution {w}x{h} out of range (320x180 .. 7680x4320, Android 8K ceiling)"));
        }
        // Density scaled from the nearest ladder rung by height.
        let density = LADDER.iter().min_by_key(|r| r.height.abs_diff(h)).map(|r| r.density).unwrap_or(213);
        return Ok((w, h, density));
    }
    Err(format!("unknown resolution '{s}' (180p..8K or WxH like 1280x720)"))
}

pub fn check_unlocked(caps: &HwCaps, w: u32, h: u32) -> Result<(), String> {
    let (cw, ch) = caps.ceiling();
    if w <= cw && h <= ch {
        Ok(())
    } else {
        Err(format!(
            "resolution {w}x{h} is LOCKED on this hardware (ceiling {cw}x{ch}: display {:?}, RAM {} MB). \
             Higher rungs unlock only with a bigger display/GPU/more RAM — no fake unlock.",
            caps.display_max, caps.ram_mb))
    }
}

/// Parse /sys/class/drm/*/modes content ("1920x1080", one per line).
pub fn parse_drm_modes(text: &str) -> Option<(u32, u32)> {
    let mut best: Option<(u32, u32)> = None;
    for line in text.lines() {
        if let Some((w, h)) = line.trim().split_once('x') {
            if let (Ok(w), Ok(h)) = (w.parse::<u32>(), h.parse::<u32>()) {
                if best.map(|(bw, bh)| (w as u64 * h as u64) > (bw as u64 * bh as u64)).unwrap_or(true) {
                    best = Some((w, h));
                }
            }
        }
    }
    best
}

pub fn detect_display_max() -> Option<(u32, u32)> {
    let mut best: Option<(u32, u32)> = None;
    if let Ok(rd) = fs::read_dir("/sys/class/drm") {
        for e in rd.flatten() {
            let modes = e.path().join("modes");
            if let Ok(text) = fs::read_to_string(&modes) {
                if let Some(m) = parse_drm_modes(&text) {
                    if best.map(|(bw, bh)| (m.0 as u64 * m.1 as u64) > (bw as u64 * bh as u64)).unwrap_or(true) {
                        best = Some(m);
                    }
                }
            }
        }
    }
    best
}

// ---------- translator: Digitalis (droiduin) / apklayer arm32 ----------

pub fn translator_lines(detected: Option<&str>) -> Vec<String> {
    vec![
        format!("ARM64 translator detected: {}", detected.unwrap_or("none")),
        "Digitalis (open): Apache-2.0 ARM64-only bridge inside droiduin. No 32-bit ARM.".into(),
        "32-bit ARM games: apklayer compat fallback is the only light route.".into(),
        "No full Android: Play Integrity/banking/anti-cheat apps may refuse — no bypass shipped, ever.".into(),
    ]
}

// ---------- tune commands (exact, dry-runnable, reversible) ----------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TunePreset { Potato, Low, Balanced }

impl TunePreset {
    pub fn parse(s: &str) -> Result<TunePreset, String> {
        match s {
            "potato" => Ok(TunePreset::Potato),
            "low" | "low-end" => Ok(TunePreset::Low),
            "balanced" | "mid" => Ok(TunePreset::Balanced),
            other => Err(format!("unknown tune preset '{other}' (potato|low|balanced)")),
        }
    }
    pub fn resolution(self) -> Resolution {
        match self {
            TunePreset::Potato => LADDER[4],   // 540p
            TunePreset::Low => LADDER[5],      // 720p
            TunePreset::Balanced => LADDER[7], // 1080p
        }
    }
    pub fn fps(self) -> u32 {
        match self { TunePreset::Potato => 30, _ => 60 }
    }
}

/// Tune is guidance + stored profile only now: light engines own
/// their windows, there are no Android props to set (Waydroid removed).
/// Returns no commands; caller prints preset + guidance.
pub fn tune_commands(_preset: TunePreset, _undo: bool) -> Vec<Vec<String>> {
    Vec::new()
}

pub fn tune_guidance(h: &Host) -> Vec<String> {
    let mut out = vec![
        "Light engines only: droiduin default, apklayer fallback, Sober/Cordial for Roblox. No full Android.".into(),
        "Render size: set the game window / in-game resolution to the preset (540p potato, 720p low); lower pixels = biggest low-end win.".into(),
        "FPS cap: gamescope -r <hz> (optional) or the game's own cap; match cap to display refresh.".into(),
        "zram: on <=8GB RAM enable zram swap (distro zram-generator) before disk swap; HDD swap = stutter.".into(),
        "One game at a time on low-end; close browsers/heavy host apps while gaming. RAM budget 2 GB hard cap.".into(),
        "Keymap: built-in host evdev keymap; droiduin also has its own per-app keymap editor.".into(),
    ];
    if h.gamemode {
        out.push("GameMode detected: wrap launch with gamemoderun for performance governor (plugged in).".into());
    } else {
        out.push("GameMode not detected: optional install (gamemode) for CPU governor boost on laptops.".into());
    }
    if !h.wayland && h.cage {
        out.push("X11 session + cage detected: run the light engine inside cage for a Wayland socket.".into());
    } else if !h.wayland {
        out.push("No Wayland detected: install cage (tiny) or log into a Wayland session — light engines need Wayland.".into());
    }
    match h.gpu_vendor {
        Some("NVIDIA") => out.push("NVIDIA: check Vulkan ICD in doctor; software GL = low FPS, use GLES fallback per game.".into()),
        Some(v) => out.push(format!("{v} GPU: Mesa direct rendering expected; hybrid laptops: make sure the dGPU is used.")),
        None => out.push("No GPU detected: software rendering only — potato preset, expect low FPS.".into()),
    }
    out
}

// ---------- per-game profiles ----------

#[derive(Clone, Debug, PartialEq)]
pub struct GameProfile {
    pub package: String,
    pub width: u32,
    pub height: u32,
    pub density: u32,
    pub fps: u32,
    pub potato: bool,
    pub keymap: String,
    pub max_fps: bool,
    pub api: String, // auto|vulkan|gles
    pub hz: u32,     // 0 = panel refresh
}

impl GameProfile {
    pub fn to_conf(&self) -> String {
        format!("package={}\nwidth={}\nheight={}\ndensity={}\nfps={}\npotato={}\nkeymap={}\nmax_fps={}\napi={}\nhz={}\n",
            self.package, self.width, self.height, self.density, self.fps,
            if self.potato { "true" } else { "false" }, self.keymap,
            if self.max_fps { "true" } else { "false" }, self.api, self.hz)
    }
    pub fn from_conf(text: &str) -> Result<GameProfile, String> {
        let mut p = GameProfile { package: String::new(), width: 1280, height: 720,
            density: 213, fps: 60, potato: false, keymap: String::new(),
            max_fps: false, api: "auto".into(), hz: 0 };
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') { continue; }
            let (k, v) = line.split_once('=').ok_or_else(|| format!("bad profile line: {line}"))?;
            match k.trim() {
                "package" => p.package = v.trim().into(),
                "width" => p.width = v.trim().parse().map_err(|_| "bad width")?,
                "height" => p.height = v.trim().parse().map_err(|_| "bad height")?,
                "density" => p.density = v.trim().parse().map_err(|_| "bad density")?,
                "fps" => p.fps = v.trim().parse().map_err(|_| "bad fps")?,
                "potato" => p.potato = v.trim() == "true",
                "keymap" => p.keymap = v.trim().into(),
                "max_fps" => p.max_fps = v.trim() == "true",
                "api" => p.api = crate::fps::GraphicsApi::parse(v.trim())
                    .map(|a| a.label().to_string())?,
                "hz" => p.hz = v.trim().parse().map_err(|_| "bad hz")?,
                other => return Err(format!("unknown profile key '{other}'")),
            }
        }
        if !valid_package(&p.package) {
            return Err(format!("bad package '{}'", p.package));
        }
        Ok(p)
    }
    /// No pre-launch commands: light engines own their windows.
    /// Profile values are guidance/labels (resolution/FPS/API) only.
    pub fn apply_commands(&self) -> Vec<Vec<String>> {
        Vec::new()
    }
}

pub fn game_profile_path(pkg: &str) -> PathBuf {
    config_dir().join("games").join(format!("{pkg}.conf"))
}
pub fn save_game_profile(p: &GameProfile) -> Result<PathBuf, String> {
    let path = game_profile_path(&p.package);
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("cannot create config directory: {e}"))?;
    }
    fs::write(&path, p.to_conf()).map_err(|e| format!("cannot write profile: {e}"))?;
    Ok(path)
}
pub fn load_game_profile(pkg: &str) -> Option<GameProfile> {
    fs::read_to_string(game_profile_path(pkg)).ok()
        .and_then(|t| GameProfile::from_conf(&t).ok())
}

// ---------- doctor bottleneck ranking ----------

pub fn bottleneck_lines(h: &Host) -> Vec<String> {
    let mut scored: Vec<(u32, String)> = Vec::new();
    if !h.droiduin && !h.apklayer {
        scored.push((100, "no light engine installed — plan: rustdroid runtime droiduin (biggest blocker)".into()));
    }
    if h.gpu_vendor.is_none() {
        scored.push((90, "no GPU — software rendering; potato 540p/30 or lower, expect low FPS".into()));
    }
    if h.ram_mb < 4096 {
        scored.push((85, format!("RAM {} MB — potato preset, zram on, one game at a time, droiduin first", h.ram_mb)));
    } else if h.ram_mb < 8192 {
        scored.push((60, format!("RAM {} MB — 720p cap, close host apps, zram recommended", h.ram_mb)));
    }
    if h.cores <= 2 {
        scored.push((80, format!("{} cores — 540p/30, ARM translation will hurt; prefer x86_64 games", h.cores)));
    } else if h.cores <= 4 {
        scored.push((50, format!("{} cores — 720p sweet spot; CPU pinning optional", h.cores)));
    }
    if h.storage_rotational == Some(true) {
        scored.push((70, "HDD storage — game loads/installs slow, swap stutters; SSD is the single best upgrade".into()));
    }
    if h.swap_mb == 0 && h.ram_mb < 8192 {
        scored.push((55, "no swap — enable zram so games do not get OOM-killed".into()));
    }
    if h.arm_translation.is_none() {
        scored.push((65, "no ARM64 translator detected — install droiduin (Digitalis) or apklayer for ARM games".into()));
    }
    if !h.wayland {
        scored.push((75, "no Wayland session — cage kiosk or Wayland login needed".into()));
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0));
    if scored.is_empty() {
        return vec!["Bottlenecks: none major — GPU+RAM+CPU look healthy for 1080p+".into()];
    }
    let mut out = vec!["Bottlenecks (biggest first):".into()];
    for (_, line) in scored {
        out.push(format!("  - {line}"));
    }
    out
}

/// Parse SurfaceFlinger renderer readback (doctor-verifies GPU accel).
/// Returns Some(true)=hardware renderer, Some(false)=software, None=unknown.
pub fn parse_surfaceflinger_renderer(text: &str) -> Option<bool> {
    let lower = text.to_ascii_lowercase();
    if lower.contains("swiftshader") || lower.contains("llvmpipe") || lower.contains("software") {
        return Some(false);
    }
    if lower.contains("renderer") || lower.contains("opengl") || lower.contains("vulkan")
        || lower.contains("mesa") || lower.contains("adreno") || lower.contains("mali") {
        return Some(true);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caps(display: Option<(u32, u32)>, tex: Option<u32>, ram: u64) -> HwCaps {
        HwCaps { display_max: display, gpu_max_texture: tex, ram_mb: ram, gpu: tex.is_some() }
    }

    #[test]
    fn ladder_ordering_and_density() {
        for w in LADDER.windows(2) {
            assert!(w[1].width > w[0].width && w[1].height > w[0].height);
            assert!(w[1].density >= w[0].density);
        }
        assert_eq!(LADDER.first().unwrap().label, "180p");
        assert_eq!(LADDER.last().unwrap().label, "8K");
        assert_eq!(parse_resolution("720p").unwrap(), (1280, 720, 213));
        assert_eq!(parse_resolution("8K").unwrap(), (7680, 4320, 560));
        assert_eq!(parse_resolution("1024x600").unwrap().0, 1024);
        assert!(parse_resolution("9999x9999").is_err());
        assert!(parse_resolution("banana").is_err());
    }

    #[test]
    fn gating_mock_hardware() {
        // 720p laptop, 4GB: ceiling 720p.
        let c = caps(Some((1280, 720)), Some(4096), 4096);
        assert_eq!(c.unlocked_labels().last(), Some(&"720p"));
        assert!(!c.unlocked(&LADDER[7])); // 1080p locked
        assert!(c.lock_reason(&LADDER[7]).contains("locked"));
        // 1080p + iGPU + 8GB.
        let c = caps(Some((1920, 1080)), Some(8192), 8192);
        assert_eq!(c.unlocked_labels().last(), Some(&"1080p"));
        // 4K + dGPU + 32GB.
        let c = caps(Some((3840, 2160)), Some(16384), 32768);
        assert_eq!(c.unlocked_labels().last(), Some(&"4K"));
        assert!(!c.unlocked(&LADDER[10])); // 8K still locked (display)
        // 8K display + big GPU + 64GB: full ladder.
        let c = caps(Some((7680, 4320)), Some(16384), 65536);
        assert_eq!(c.unlocked_labels().len(), LADDER.len());
        // 8K display but small GPU texture: locked by GPU.
        let c = caps(Some((7680, 4320)), Some(4096), 65536);
        assert!(!c.unlocked(&LADDER[10]));
        assert!(c.lock_reason(&LADDER[10]).contains("GPU"));
        assert!(check_unlocked(&c, 7680, 4320).is_err());
        assert!(check_unlocked(&c, 1280, 720).is_ok());
    }

    #[test]
    fn drm_modes_parse() {
        assert_eq!(parse_drm_modes("1920x1080\n1280x720\n"), Some((1920, 1080)));
        assert_eq!(parse_drm_modes(""), None);
        assert_eq!(parse_drm_modes("garbage\n"), None);
    }

    #[test]
    fn tune_commands_guidance_only() {
        assert!(tune_commands(TunePreset::Potato, false).is_empty());
        assert!(tune_commands(TunePreset::Potato, true).is_empty());
        assert_eq!(TunePreset::parse("potato").unwrap().fps(), 30);
        assert!(TunePreset::parse("ultra").is_err());
    }

    #[test]
    fn game_profile_round_trip() {
        let p = GameProfile { package: "com.example.game".into(), width: 960, height: 540,
            density: 180, fps: 30, potato: true, keymap: "fps.keymap".into(),
            max_fps: true, api: "vulkan".into(), hz: 144 };
        assert_eq!(GameProfile::from_conf(&p.to_conf()).unwrap(), p);
        assert!(p.apply_commands().is_empty());
        // Old profile without v0.6 keys still loads (defaults).
        let old = GameProfile::from_conf("package=com.example.game\nfps=60\n").unwrap();
        assert!(!old.max_fps && old.api == "auto" && old.hz == 0);
        assert!(GameProfile::from_conf("package=bad\n").is_err());
    }

    #[test]
    fn surfaceflinger_renderer_parse() {
        assert_eq!(parse_surfaceflinger_renderer("GLES: SwiftShader"), Some(false));
        assert_eq!(parse_surfaceflinger_renderer("Renderer: Mesa Intel"), Some(true));
        assert_eq!(parse_surfaceflinger_renderer(""), None);
    }

    #[test]
    fn translator_lines_honest() {
        let lines = translator_lines(Some("Digitalis"));
        assert!(lines.iter().any(|l| l.contains("Digitalis")));
        assert!(lines.iter().any(|l| l.contains("apklayer")));
        assert!(lines.iter().any(|l| l.contains("No full Android")));
    }
}
