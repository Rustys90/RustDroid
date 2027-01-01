//! rustdroid core — shared by CLI and GUI. Std only, no polling, no async.
pub mod axml;
pub mod engine;
pub mod fps;
pub mod gui_state;
pub mod icon;
pub mod install;
pub mod jobs;
pub mod router;
pub mod runtimes;
pub mod tune;
pub mod update;
pub mod zipx;

use std::env;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

// ---------- host detection (single pass over /proc, /sys, env) ----------

#[derive(Clone, Debug, PartialEq)]
pub struct Host {
    pub ram_mb: u64,
    pub ram_avail_mb: u64,
    pub cores: usize,
    pub cpu_model: String,
    pub kvm: bool,
    pub wayland: bool,
    pub gpu_vendor: Option<&'static str>,
    pub droiduin: bool,
    pub apklayer: bool,
    pub adb: bool,
    pub arm_translation: Option<&'static str>,
    pub display_max: Option<(u32, u32)>,
    pub storage_rotational: Option<bool>,
    pub swap_mb: u64,
    pub gamemode: bool,
    pub cage: bool,
    pub gamescope: bool,
    pub refresh_hz: Option<u32>,
    pub vulkan: fps::VulkanInfo,
}

fn read_small(path: &str) -> String {
    fs::read_to_string(path).unwrap_or_default()
}

pub fn in_path(bin: &str) -> bool {
    match env::var_os("PATH") {
        Some(p) => env::split_paths(&p).any(|d| d.join(bin).is_file()),
        None => false,
    }
}

fn gpu_vendor() -> Option<&'static str> {
    // /sys/class/drm/card*/device/vendor — no subprocess, no libdrm.
    let entries = fs::read_dir("/sys/class/drm").ok()?;
    for e in entries.flatten() {
        let name = e.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with("card") || name.contains('-') {
            continue;
        }
        let v = read_small(&format!("/sys/class/drm/{name}/device/vendor"));
        return Some(match v.trim() {
            "0x8086" => "Intel",
            "0x1002" => "AMD",
            "0x10de" => "NVIDIA",
            _ => "unknown GPU",
        });
    }
    if Path::new("/dev/dri/card0").exists() {
        return Some("unknown GPU");
    }
    None
}

pub fn detect_host() -> Host {
    let mem = read_small("/proc/meminfo");
    let (mut ram_kb, mut avail_kb) = (0u64, 0u64);
    for line in mem.lines() {
        if let Some(v) = line.strip_prefix("MemTotal:") {
            ram_kb = parse_kb(v);
        } else if let Some(v) = line.strip_prefix("MemAvailable:") {
            avail_kb = parse_kb(v);
        }
        if ram_kb > 0 && avail_kb > 0 {
            break;
        }
    }
    let cpuinfo = read_small("/proc/cpuinfo");
    let cpu_model = cpuinfo
        .lines()
        .find_map(|l| l.strip_prefix("model name"))
        .map(|l| l.trim_start_matches([' ', '\t', ':']).trim().to_string())
        .unwrap_or_else(|| "unknown".into());
    Host {
        ram_mb: ram_kb / 1024,
        ram_avail_mb: avail_kb / 1024,
        cores: std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1),
        cpu_model,
        kvm: Path::new("/dev/kvm").exists(),
        wayland: detect_wayland(),
        gpu_vendor: gpu_vendor(),
        droiduin: in_path("droiduin") || Path::new("/usr/lib/droiduin").exists(),
        apklayer: in_path("apklayer"),
        adb: in_path("adb"),
        arm_translation: detect_arm_translation(),
        display_max: tune::detect_display_max(),
        storage_rotational: detect_storage_rotational(),
        swap_mb: parse_kb(mem.lines().find(|l| l.starts_with("SwapTotal:"))
            .map(|l| l.trim_start_matches("SwapTotal:")).unwrap_or("")) / 1024,
        gamemode: in_path("gamemoderun"),
        cage: in_path("cage"),
        gamescope: in_path("gamescope"),
        refresh_hz: fps::detect_refresh_hz(),
        vulkan: fps::detect_vulkan(),
    }
}

/// Wayland present? Env var alone false-FAILed on cloud (Weston ran,
/// doctor said FAIL). Also check compositor sockets + processes.
pub fn wayland_detected(env_wayland: bool, socket_names: &[String], process_names: &[String]) -> bool {
    if env_wayland { return true; }
    if socket_names.iter().any(|n| n.starts_with("wayland-") && !n.ends_with(".lock")) {
        return true;
    }
    process_names.iter().any(|n| matches!(n.as_str(),
        "weston" | "cage" | "gamescope" | "sway" | "kwin_wayland" | "mutter" | "Hyprland"))
}

fn detect_wayland() -> bool {
    let env_wayland = env::var_os("WAYLAND_DISPLAY").is_some()
        || env::var("XDG_SESSION_TYPE").map(|v| v == "wayland").unwrap_or(false);
    let runtime = env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/run/user/1000".into());
    let sockets: Vec<String> = fs::read_dir(&runtime)
        .map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect())
        .unwrap_or_default();
    let mut procs = Vec::new();
    if let Ok(rd) = fs::read_dir("/proc") {
        for e in rd.flatten() {
            if e.file_name().to_string_lossy().chars().all(|c| c.is_ascii_digit()) {
                let comm = read_small(&format!("/proc/{}/comm", e.file_name().to_string_lossy()));
                let comm = comm.trim().to_string();
                if !comm.is_empty() { procs.push(comm); }
            }
        }
    }
    wayland_detected(env_wayland, &sockets, &procs)
}

fn detect_storage_rotational() -> Option<bool> {
    // Root disk rotational flag: /sys/block/<dev>/queue/rotational (1=HDD).
    let rd = fs::read_dir("/sys/block").ok()?;
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with("loop") || name.starts_with("ram") { continue; }
        let v = read_small(&format!("/sys/block/{name}/queue/rotational"));
        match v.trim() {
            "1" => return Some(true),
            "0" => return Some(false),
            _ => {}
        }
    }
    None
}

/// ARM64 translation: Digitalis bridge inside droiduin (open,
/// ARM64-only). 32-bit ARM goes to apklayer. User-installed; detect only.
pub fn arm_bridge_installed_in(root: &Path) -> bool {
    // droiduin 0.5.1: bridge is a separate ~4 MB component, NOT part of
    // the base package. Active version is named by components/arm64-bridge/current
    // and must contain lib/libdroiduin_arm64_bridge.so. Merely having
    // droiduin installed does not mean ARM64 apps can install (Rusty
    // real-PC bug: Delta arm64-only APK refused by droiduin).
    let comp = root.join("components/arm64-bridge");
    let Ok(current) = fs::read_to_string(comp.join("current")) else { return false };
    let version = current.trim();
    !version.is_empty() && !version.contains('/')
        && comp.join(version).join("lib/libdroiduin_arm64_bridge.so").is_file()
}

pub fn detect_arm_translation() -> Option<&'static str> {
    if env::var("DROIDUIN_ARM64_BRIDGE").map(|v| v == "0").unwrap_or(false) {
        return None;
    }
    let root = env::var("DROIDUIN_ROOT").ok().filter(|v| !v.is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(env::var("HOME").unwrap_or_default()).join(".droiduin"));
    arm_bridge_installed_in(&root).then_some("Digitalis")
}

fn parse_kb(s: &str) -> u64 {
    s.split_whitespace().next().and_then(|n| n.parse().ok()).unwrap_or(0)
}

// ---------- host tier (low-end is a first-class target) ----------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    Potato,
    Low,
    Mid,
    High,
}

impl Tier {
    pub fn preset(self) -> &'static str {
        match self {
            Tier::Potato => "potato",
            Tier::Low => "low-end",
            Tier::Mid => "mid",
            Tier::High => "high",
        }
    }
}
impl fmt::Display for Tier {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Tier::Potato => "potato",
            Tier::Low => "low",
            Tier::Mid => "mid",
            Tier::High => "high",
        })
    }
}

/// Q8 RAM budget (Rusty 2027-01-01, 3.2 GB usable PC): presets never
/// allocate over 2 GB; hosts with <=4 GB default to 1.5 GB max.
/// No override may exceed the 2 GB hard budget.
pub const RAM_BUDGET_MB: u64 = 2048;
pub const LOW_RAM_BUDGET_MB: u64 = 1536;
pub fn ram_budget_mb(host_ram_mb: u64) -> u64 {
    if host_ram_mb <= 4096 { LOW_RAM_BUDGET_MB } else { RAM_BUDGET_MB }
}

pub fn classify(ram_mb: u64, cores: usize, gpu: bool) -> Tier {
    if ram_mb < 4096 || cores <= 2 {
        Tier::Potato
    } else if ram_mb < 8192 || cores <= 4 || !gpu {
        Tier::Low
    } else if ram_mb >= 16384 && cores >= 8 {
        Tier::High
    } else {
        Tier::Mid
    }
}

pub fn doctor_lines(h: &Host) -> (Vec<String>, bool) {
    let mut out: Vec<String> = Vec::new();
    let tier = classify(h.ram_mb, h.cores, h.gpu_vendor.is_some());
    out.push("rustdroid doctor — light engines only (no full Android)".into());
    let mut row = |ok: bool, label: &str, detail: String| {
        out.push(format!("[{}] {:<22} {}", if ok { "PASS" } else { "FAIL" }, label, detail));
    };
    row(h.wayland, "Wayland session", if h.wayland { "active".into() } else { "not detected — light engines need Wayland (or cage)".into() });
    row(h.gpu_vendor.is_some(), "GPU", h.gpu_vendor.map(|v| format!("{v} (direct/host mode)")).unwrap_or_else(|| "none found in /sys/class/drm".into()));
    row(h.droiduin, "droiduin (default)", if h.droiduin { "installed — lightest measured (+~190 MiB RAM)".into() } else { "not installed — plan: rustdroid runtime droiduin".into() });
    row(h.apklayer, "apklayer (fallback)", if h.apklayer { "installed — compat fallback, heavy (+~1.6 GiB RAM measured)".into() } else { "not installed — compat fallback; plan: rustdroid runtime apklayer".into() });
    row(h.adb, "adb (optional)", if h.adb { "installed".into() } else { "not installed".into() });
    {
        let (api, why) = fps::recommended_api(h);
        out.push(format!("[{}] {:<22} {} — recommended renderer: {} ({})",
            if h.vulkan.hardware { "PASS" } else { "WARN" }, "Vulkan",
            h.vulkan.driver, api.label(), why));
        out.push(format!("[{}] {:<22} {}",
            if h.refresh_hz.is_some() { "PASS" } else { "WARN" }, "Display refresh",
            h.refresh_hz.map(|hz| format!("{hz} Hz panel (EDID) — Max FPS target"))
                .unwrap_or_else(|| "unknown (EDID unread) — assuming 60 Hz; rustdroid fps --hz N to override".into())));
    }
    out.push(format!("[{}] {:<22} {}",
        if h.arm_translation.is_some() { "PASS" } else { "WARN" }, "ARM64 translation",
        match h.arm_translation {
            Some(name) => format!("{name} via droiduin — ARM64 games can run; 32-bit ARM -> apklayer"),
            None => "not detected — install droiduin (Digitalis bridge) or apklayer for ARM games".into(),
        }));
    {
        let caps = tune::HwCaps::from_host(h);
        out.push(format!("[{}] {:<22} display max {}, unlocked resolutions: {}",
            if h.display_max.is_some() { "PASS" } else { "WARN" }, "Resolution ladder",
            h.display_max.map(|(w, hh)| format!("{w}x{hh}")).unwrap_or_else(|| "unknown".into()),
            caps.unlocked_labels().join(" ")));
    }
    out.push("[WARN] Downloads              no Play Store/Google sign-in (no full Android) — microG + Aurora Store + F-Droid, or install APK files".into());
    out.extend(runtimes::doctor_rows(&runtimes::detect_external()));
    out.push(format!("CPU: {} ({} cores)", h.cpu_model, h.cores));
    out.push(format!("RAM: {} MB total, {} MB available", h.ram_mb, h.ram_avail_mb));
    out.push(format!("[{}] {:<22} game RAM cap {} MB (2 GB hard budget, no override){}",
        if h.ram_mb < 4096 { "WARN" } else { "PASS" }, "RAM budget", ram_budget_mb(h.ram_mb),
        if h.ram_mb < 4096 { " — low RAM: droiduin first (+~190 MiB measured), Sober/Cordial ~1.29 GB Roblox; run: rustdroid engine recommend <game.apk>" } else { "" }));
    out.push(format!("Tier: {tier}  ->  recommended preset: {}", tier.preset()));
    out.extend(tune::bottleneck_lines(h));
    let ready = h.wayland && (h.droiduin || h.apklayer);
    out.push(format!("Verdict: {}", if ready {
        "READY — light engine can run here"
    } else if h.wayland {
        "NOT READY — install droiduin first: rustdroid runtime droiduin"
    } else {
        "NOT READY — Wayland session needed (see FAIL rows)"
    }));
    (out, ready)
}

pub fn doctor(h: &Host) -> i32 {
    let (lines, ready) = doctor_lines(h);
    for l in lines { println!("{l}"); }
    if ready { 0 } else { 1 }
}

// ---------- instance profiles ----------

#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub name: String,
    pub preset: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub ram_mb: u64,
    pub cpus: usize,
    pub gpu: String, // "host" (direct) or "software"
}

impl Profile {
    /// Presets scaled to the host: never allocate more than it can spare.
    pub fn preset(preset: &str, name: &str, host: &Host) -> Result<Profile, String> {
        let spare_ram = host.ram_mb.saturating_sub(1024).max(512);
        let (width, height, fps, ram_cap, cpu_cap) = match preset {
            "potato" => (960, 540, 30, 1536, 2),
            "low-end" => (1280, 720, 60, 2048, 2),
            "mid" => (1920, 1080, 60, 4096, 4),
            "high" => (2560, 1440, 120, 8192, 8),
            other => return Err(format!("unknown preset '{other}' (potato|low-end|mid|high)")),
        };
        Ok(Profile {
            name: name.into(),
            preset: preset.into(),
            width,
            height,
            fps,
            ram_mb: ram_cap.min(spare_ram).min(ram_budget_mb(host.ram_mb)),
            cpus: cpu_cap.min(host.cores).max(1),
            gpu: "host".into(),
        })
    }

    pub fn validate(&self, host: Option<&Host>) -> Result<(), String> {
        if self.name.is_empty()
            || !self.name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err("instance name: letters, digits, '-' and '_' only".into());
        }
        if !(320..=7680).contains(&self.width) || !(180..=4320).contains(&self.height) {
            return Err("resolution out of range (320x180 .. 7680x4320)".into());
        }
        if !(15..=240).contains(&self.fps) {
            return Err("fps cap out of range (15..240)".into());
        }
        if self.ram_mb < 512 {
            return Err("ram_mb below 512 minimum".into());
        }
        if self.ram_mb > RAM_BUDGET_MB {
            return Err(format!("ram_mb {} exceeds the 2 GB hard budget ({RAM_BUDGET_MB} MB max)",
                self.ram_mb));
        }
        if self.cpus == 0 {
            return Err("cpus must be >= 1".into());
        }
        if self.gpu != "host" && self.gpu != "software" {
            return Err("gpu must be 'host' or 'software'".into());
        }
        if let Some(h) = host {
            if h.ram_mb > 0 && self.ram_mb > h.ram_mb {
                return Err(format!("ram_mb {} exceeds host RAM {} MB", self.ram_mb, h.ram_mb));
            }
            if self.cpus > h.cores {
                return Err(format!("cpus {} exceeds host cores {}", self.cpus, h.cores));
            }
        }
        Ok(())
    }

    pub fn to_conf(&self) -> String {
        format!(
            "# rustdroid instance\nname={}\npreset={}\nwidth={}\nheight={}\nfps={}\nram_mb={}\ncpus={}\ngpu={}\n",
            self.name, self.preset, self.width, self.height, self.fps, self.ram_mb, self.cpus, self.gpu
        )
    }

    pub fn from_conf(text: &str) -> Result<Profile, String> {
        let mut p = Profile {
            name: String::new(), preset: "custom".into(), width: 1280, height: 720,
            fps: 60, ram_mb: 2048, cpus: 2, gpu: "host".into(),
        };
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (k, v) = line.split_once('=').ok_or_else(|| format!("bad config line: {line}"))?;
            match k.trim() {
                "name" => p.name = v.trim().into(),
                "preset" => p.preset = v.trim().into(),
                "width" => p.width = v.trim().parse().map_err(|_| "bad width")?,
                "height" => p.height = v.trim().parse().map_err(|_| "bad height")?,
                "fps" => p.fps = v.trim().parse().map_err(|_| "bad fps")?,
                "ram_mb" => p.ram_mb = v.trim().parse().map_err(|_| "bad ram_mb")?,
                "cpus" => p.cpus = v.trim().parse().map_err(|_| "bad cpus")?,
                "gpu" => p.gpu = v.trim().into(),
                other => return Err(format!("unknown config key '{other}'")),
            }
        }
        Ok(p)
    }
}

pub fn config_dir() -> PathBuf {
    if let Ok(d) = env::var("RUSTDROID_HOME") {
        return PathBuf::from(d);
    }
    let home = env::var("HOME").unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join(".config/rustdroid")
}

pub fn instance_path(name: &str) -> PathBuf {
    config_dir().join("instances").join(format!("{name}.conf"))
}

pub fn load_profile(name: &str) -> Result<Profile, String> {
    let path = instance_path(name);
    let text = fs::read_to_string(&path)
        .map_err(|_| format!("instance '{name}' not found ({}). Create: rustdroid instance create {name}", path.display()))?;
    Profile::from_conf(&text)
}

// ---------- light-engine commands (droiduin default) ----------
// No session/container: start/status = droiduin doctor, install/run
// go to droiduin (RAM-capped at launch by caller where needed).

pub fn cmd_start(_p: &Profile) -> Vec<Vec<String>> {
    vec![vec!["droiduin".into(), "doctor".into()]]
}
pub fn cmd_stop() -> Vec<Vec<String>> {
    // No session to stop; list running apps so user can stop by package.
    vec![vec!["droiduin".into(), "list".into()]]
}
pub fn cmd_status() -> Vec<Vec<String>> {
    vec![vec!["droiduin".into(), "doctor".into()]]
}
pub fn cmd_install(apk: &str) -> Vec<Vec<String>> {
    vec![vec!["droiduin".into(), "install".into(), apk.into()]]
}
pub fn cmd_launch(pkg: &str) -> Vec<Vec<String>> {
    cmd_launch_engine("droiduin", pkg)
}

/// Launch command per engine, both RAM-capped (2 GB hard cap, 1536 MB
/// on <=4 GB hosts): droiduin via its env limit, apklayer via a systemd
/// user scope MemoryMax (no upstream cap env exists). Without
/// systemd-run the apklayer command is still returned but callers that
/// enforce the budget must check `memory_capped` first (CLI launch does).
pub fn cmd_launch_engine(engine: &str, pkg: &str) -> Vec<Vec<String>> {
    let budget = ram_budget_mb(detect_host().ram_mb);
    match engine {
        "apklayer" => {
            let base = vec!["apklayer".into(), "run".into(), pkg.into()];
            vec![memory_capped(base.clone(), budget).unwrap_or(base)]
        }
        _ => vec![vec![
            "env".into(), format!("DROIDUIN_MEMORY_LIMIT={budget}"),
            "droiduin".into(), "run".into(), pkg.into()]],
    }
}

// ---------- app management ----------
// droiduin upstream: list + stop <pkg>. Remove/clear have no upstream
// command — CLI refuses honestly instead of inventing one.

pub fn cmd_app_list() -> Vec<Vec<String>> {
    vec![vec!["droiduin".into(), "list".into()]]
}
pub fn cmd_app_force_stop(pkg: &str) -> Vec<Vec<String>> {
    vec![vec!["droiduin".into(), "stop".into(), pkg.into()]]
}

/// System/Google packages RustDroid refuses to remove or clear: they are not user games; RustDroid refuses to stop them.
/// User games are never on this list.
pub const PROTECTED_PACKAGES: &[&str] = &[
    "android",
    "com.android.systemui",
    "com.android.settings",
    "com.android.vending",
    "com.google.android.gms",
    "com.google.android.gsf",
    "com.android.packageinstaller",
    "com.android.shell",
];

pub fn is_protected_package(pkg: &str) -> bool {
    PROTECTED_PACKAGES.contains(&pkg)
}

pub fn run_cmds(cmds: &[Vec<String>], dry_run: bool) -> i32 {
    for c in cmds {
        println!("$ {}", c.join(" "));
        if dry_run {
            continue;
        }
        match Command::new(&c[0]).args(&c[1..]).status() {
            Ok(s) if s.success() => {}
            Ok(s) => {
                eprintln!("command failed: {} (exit {:?})", c.join(" "), s.code());
                return 1;
            }
            Err(e) => {
                eprintln!("cannot run {}: {e} — is the light engine installed? Run: rustdroid doctor", c[0]);
                return 1;
            }
        }
    }
    if dry_run {
        println!("(dry-run: nothing executed)");
    }
    0
}

pub fn valid_package(pkg: &str) -> bool {
    pkg.contains('.')
        && pkg.split('.').all(|seg| {
            !seg.is_empty()
                && seg.chars().next().map(|c| c.is_ascii_alphabetic()).unwrap_or(false)
                && seg.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
}

// ---------- keymap profiles ----------

#[derive(Clone, Debug, PartialEq)]
pub struct Binding {
    pub action: String,
    pub key: String,
    pub x: f32,
    pub y: f32,
    pub radius: Option<f32>,
}

pub const ACTIONS: &[&str] = &[
    "move", "look", "fire", "aim", "jump", "crouch", "sprint", "reload",
    "interact", "inventory", "map", "weapon1", "weapon2", "grenade", "heal",
];

pub fn parse_keymap(text: &str) -> Result<Vec<Binding>, String> {
    let mut out: Vec<Binding> = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() != 4 && f.len() != 5 {
            return Err(format!("line {}: expected '<action> <key> <x> <y> [radius]'", i + 1));
        }
        let (action, key) = (f[0], f[1]);
        if !ACTIONS.contains(&action) {
            return Err(format!("line {}: unknown action '{action}'", i + 1));
        }
        if out.iter().any(|b| b.key == key) {
            return Err(format!("line {}: duplicate key '{key}'", i + 1));
        }
        let coord = |s: &str| -> Result<f32, String> {
            let v: f32 = s.parse().map_err(|_| format!("line {}: bad number '{s}'", i + 1))?;
            if !(0.0..=1.0).contains(&v) {
                return Err(format!("line {}: coordinate {v} outside 0.0..1.0", i + 1));
            }
            Ok(v)
        };
        let radius = if f.len() == 5 {
            let r: f32 = f[4].parse().map_err(|_| format!("line {}: bad radius", i + 1))?;
            if !(0.01..=0.5).contains(&r) {
                return Err(format!("line {}: radius {r} outside 0.01..0.5", i + 1));
            }
            Some(r)
        } else {
            None
        };
        if (action == "move" || action == "look") && radius.is_none() {
            return Err(format!("line {}: '{action}' needs a radius", i + 1));
        }
        out.push(Binding { action: action.into(), key: key.into(), x: coord(f[2])?, y: coord(f[3])?, radius });
    }
    if out.is_empty() {
        return Err("keymap has no bindings".into());
    }
    Ok(out)
}


// ---------- shared helpers for GUI / keymap ----------

pub fn list_instances() -> Vec<String> {
    let dir = config_dir().join("instances");
    let mut names: Vec<String> = fs::read_dir(&dir)
        .map(|rd| rd.flatten().filter_map(|e| {
            e.file_name().to_string_lossy().strip_suffix(".conf").map(|s| s.to_string())
        }).collect())
        .unwrap_or_default();
    names.sort();
    names
}

pub fn save_profile(p: &Profile) -> Result<PathBuf, String> {
    let path = instance_path(&p.name);
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("cannot create config directory: {e}"))?;
    }
    fs::write(&path, p.to_conf()).map_err(|e| format!("cannot write config: {e}"))?;
    Ok(path)
}

/// Run commands capturing output (GUI). Dry-run returns the exact argv lines.
pub fn run_cmds_capture(cmds: &[Vec<String>], dry_run: bool) -> (i32, Vec<String>) {
    let mut out = Vec::new();
    for c in cmds {
        out.push(format!("$ {}", c.join(" ")));
        if dry_run { continue; }
        match Command::new(&c[0]).args(&c[1..]).output() {
            Ok(o) => {
                for l in String::from_utf8_lossy(&o.stdout).lines() { out.push(l.to_string()); }
                for l in String::from_utf8_lossy(&o.stderr).lines() { out.push(l.to_string()); }
                if !o.status.success() {
                    out.push(format!("command failed (exit {:?})", o.status.code()));
                    return (1, out);
                }
            }
            Err(e) => {
                out.push(format!("cannot run {}: {e} — is the light engine installed? Run doctor.", c[0]));
                return (1, out);
            }
        }
    }
    if dry_run { out.push("(dry-run: nothing executed)".into()); }
    (0, out)
}

pub fn serialize_keymap(bindings: &[Binding]) -> String {
    let mut s = String::from("# rustdroid keymap v1 — coordinates are 0.0..1.0 of screen width/height\n# format: <action> <key> <x> <y> [radius]\n");
    for b in bindings {
        s.push_str(&format!("{} {} {:.2} {:.2}", b.action, b.key, b.x, b.y));
        if let Some(r) = b.radius { s.push_str(&format!(" {r:.2}")); }
        s.push('\n');
    }
    s
}


// ---------- APK ABI check + session preflight (real game flow) ----------

/// Native ABIs inside an APK (zip central directory scan, std only).
/// Empty vec = no native libs (pure Java/Kotlin, runs anywhere).
pub fn apk_abis_from_bytes(data: &[u8]) -> Result<Vec<String>, String> {
    if data.len() < 22 { return Err("file too small to be an APK".into()); }
    // Find End Of Central Directory record (scan last 64KiB + 22).
    let start = data.len().saturating_sub(65557);
    let mut eocd = None;
    for i in (start..=data.len() - 22).rev() {
        if &data[i..i + 4] == b"PK\x05\x06" { eocd = Some(i); break; }
    }
    let eocd = eocd.ok_or("not a zip/APK (no central directory)")?;
    let count = u16::from_le_bytes([data[eocd + 10], data[eocd + 11]]) as usize;
    let mut off = u32::from_le_bytes([data[eocd + 16], data[eocd + 17], data[eocd + 18], data[eocd + 19]]) as usize;
    let mut abis: Vec<String> = Vec::new();
    for _ in 0..count {
        if off + 46 > data.len() || &data[off..off + 4] != b"PK\x01\x02" {
            return Err("corrupt APK central directory".into());
        }
        let name_len = u16::from_le_bytes([data[off + 28], data[off + 29]]) as usize;
        let extra_len = u16::from_le_bytes([data[off + 30], data[off + 31]]) as usize;
        let comment_len = u16::from_le_bytes([data[off + 32], data[off + 33]]) as usize;
        let name_start = off + 46;
        let name_end = (name_start + name_len).min(data.len());
        let name = String::from_utf8_lossy(&data[name_start..name_end]);
        if let Some(rest) = name.strip_prefix("lib/") {
            if let Some(abi) = rest.split('/').next() {
                if !abi.is_empty() && !abis.iter().any(|a| a == abi) {
                    abis.push(abi.to_string());
                }
            }
        }
        off = name_end + extra_len + comment_len;
    }
    Ok(abis)
}

pub fn apk_abis(path: &str) -> Result<Vec<String>, String> {
    // Seek-only: central directory only, never the whole game file.
    let entries = crate::zipx::zip_entries_file(std::path::Path::new(path))?;
    Ok(abis_from_entry_names(entries.iter().map(|e| e.name.as_str())))
}

pub fn abis_from_entry_names<'a>(names: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut abis: Vec<String> = Vec::new();
    for name in names {
        if let Some(rest) = name.strip_prefix("lib/") {
            if let Some(abi) = rest.split('/').next() {
                if !abi.is_empty() && !abis.iter().any(|a| a == abi) {
                    abis.push(abi.to_string());
                }
            }
        }
    }
    abis
}

/// Wrap a command in a systemd user scope with a hard memory cap.
/// Returns None when systemd-run is unavailable (caller must refuse or
/// label uncapped - never silently exceed the 2 GB budget).
pub fn memory_capped(cmd: Vec<String>, budget_mb: u64) -> Option<Vec<String>> {
    if !in_path("systemd-run") { return None; }
    let mut out = vec!["systemd-run".into(), "--user".into(), "--scope".into(),
        "--quiet".into(),
        format!("-pMemoryMax={budget_mb}M"),
        "-pMemorySwapMax=0".into(), "--".into()];
    out.extend(cmd);
    Some(out)
}

/// Warning line if this APK cannot run on light engines as-is.
pub fn abi_warning(abis: &[String], arm_translation: Option<&str>) -> Option<String> {
    if abis.is_empty() || abis.iter().any(|a| a == "x86_64" || a == "x86") {
        return None;
    }
    if abis.iter().all(|a| a == "armeabi-v7a" || a == "armeabi") {
        return Some(format!(
            "WARNING: APK native libs are {} only (32-bit ARM) — droiduin cannot run it; apklayer is the only light route (rustdroid engine recommend).",
            abis.join(", ")));
    }
    match arm_translation {
        Some(_) => None,
        None => Some(format!(
            "WARNING: APK native libs are {} only — install droiduin (Digitalis ARM64 bridge) or apklayer, or this game will not start.",
            abis.join(", "))),
    }
}

/// Is a light engine installed? Err = neither droiduin nor apklayer.
pub fn light_engine_ready() -> Result<bool, String> {
    let h = detect_host();
    if h.droiduin || h.apklayer {
        Ok(true)
    } else {
        Err("no light engine installed — plan: rustdroid runtime droiduin (then retry)".into())
    }
}

pub const SESSION_NOT_RUNNING: &str =
    "no light engine installed — plan: rustdroid runtime droiduin  (then retry)";

#[cfg(test)]
mod tests {
    use super::*;

    fn host(ram_mb: u64, cores: usize, gpu: bool) -> Host {
        Host {
            ram_mb, ram_avail_mb: ram_mb / 2, cores, cpu_model: "test".into(),
            kvm: false, wayland: true,
            gpu_vendor: if gpu { Some("Intel") } else { None },
            droiduin: true, apklayer: false, adb: false, arm_translation: None,
            display_max: Some((1920, 1080)), storage_rotational: Some(false),
            swap_mb: 2048, gamemode: false, cage: false, gamescope: false,
            refresh_hz: Some(144),
            vulkan: fps::VulkanInfo { icd_files: vec!["intel_icd.x86_64.json".into()],
                driver: "ANV (Mesa, Intel)", hardware: true, vulkaninfo: false },
        }
    }

    #[test]
    fn tier_low_end_cases() {
        assert_eq!(classify(4096, 8, true), Tier::Low);   // little RAM
        assert_eq!(classify(2048, 8, true), Tier::Potato);
        assert_eq!(classify(16384, 2, true), Tier::Potato); // few cores = potato
        assert_eq!(classify(16384, 8, false), Tier::Low); // no GPU
        assert_eq!(classify(7800, 4, false), Tier::Low);  // this VM class
    }

    #[test]
    fn tier_mid_and_high() {
        assert_eq!(classify(8192, 6, true), Tier::Mid);
        assert_eq!(classify(16384, 8, true), Tier::High);
        assert_eq!(classify(32768, 16, true), Tier::High);
    }

    #[test]
    fn low_end_preset_values() {
        let p = Profile::preset("low-end", "default", &host(8192, 4, true)).unwrap();
        assert_eq!((p.width, p.height), (1280, 720));
        assert!(p.fps == 30 || p.fps == 60);
        assert_eq!(p.ram_mb, 2048);
        assert_eq!(p.cpus, 2);
        assert_eq!(p.gpu, "host");
        p.validate(Some(&host(8192, 4, true))).unwrap();
    }

    #[test]
    fn low_end_preset_scales_down_on_weak_host() {
        // 2 GB host: allocation must shrink below the 2048 cap, never exceed host.
        let h = host(2048, 2, false);
        let p = Profile::preset("low-end", "default", &h).unwrap();
        assert!(p.ram_mb <= 1024, "ram {} must leave host headroom", p.ram_mb);
        assert_eq!(p.cpus, 2.min(h.cores));
        p.validate(Some(&h)).unwrap();
    }

    #[test]
    fn preset_rejects_unknown() {
        assert!(Profile::preset("ultra", "x", &host(8192, 4, true)).is_err());
    }

    #[test]
    fn validation_rejects_over_allocation() {
        let h = host(4096, 4, true);
        let mut p = Profile::preset("low-end", "default", &h).unwrap();
        p.ram_mb = 8192;
        assert!(p.validate(Some(&h)).is_err());
        p.ram_mb = 2048;
        p.cpus = 16;
        assert!(p.validate(Some(&h)).is_err());
    }

    #[test]
    fn validation_rejects_bad_values() {
        let h = host(16384, 8, true);
        let mut p = Profile::preset("mid", "ok-name_1", &h).unwrap();
        p.width = 100;
        assert!(p.validate(Some(&h)).is_err());
        p.width = 1920;
        p.fps = 500;
        assert!(p.validate(Some(&h)).is_err());
        p.fps = 60;
        p.gpu = "magic".into();
        assert!(p.validate(Some(&h)).is_err());
        p.gpu = "host".into();
        p.name = "bad name!".into();
        assert!(p.validate(Some(&h)).is_err());
    }

    #[test]
    fn conf_round_trip() {
        let p = Profile::preset("mid", "game1", &host(16384, 8, true)).unwrap();
        assert_eq!(Profile::from_conf(&p.to_conf()).unwrap(), p);
        assert!(Profile::from_conf("bogus=1\n").is_err());
        assert!(Profile::from_conf("no-equals\n").is_err());
    }

    #[test]
    fn dry_run_commands_exact() {
        let p = Profile::preset("low-end", "default", &host(8192, 4, true)).unwrap();
        assert_eq!(cmd_start(&p), vec![vec!["droiduin", "doctor"]]);
        assert_eq!(cmd_status(), vec![vec!["droiduin", "doctor"]]);
        assert_eq!(cmd_install("game.apk"), vec![vec!["droiduin", "install", "game.apk"]]);
        let launch = cmd_launch("com.example.game");
        assert_eq!(launch[0][2], "droiduin");
        assert_eq!(launch[0][3], "run");
        assert!(launch[0][1].starts_with("DROIDUIN_MEMORY_LIMIT="));
        let apk = cmd_launch_engine("apklayer", "com.example.game");
        assert_eq!(apk[0][apk[0].len() - 3..], ["apklayer", "run", "com.example.game"]);
        if in_path("systemd-run") {
            assert!(apk[0].iter().any(|a| a.starts_with("-pMemoryMax=")), "apklayer capped");
        }
        assert_eq!(cmd_launch_engine("droiduin", "com.example.game")[0][2], "droiduin");
    }

    #[test]
    fn app_management_commands_exact() {
        assert_eq!(cmd_app_list(), vec![vec!["droiduin", "list"]]);
        assert_eq!(cmd_app_force_stop("com.example.game"),
            vec![vec!["droiduin", "stop", "com.example.game"]]);
    }

    #[test]
    fn protected_packages_refused_games_not() {
        for p in PROTECTED_PACKAGES { assert!(is_protected_package(p), "{p}"); }
        assert!(is_protected_package("com.android.systemui"));
        assert!(is_protected_package("com.android.vending"));
        assert!(!is_protected_package("com.roblox.client"));
        assert!(!is_protected_package("com.example.game"));
        // No prefix tricks: a game that merely starts alike is not protected.
        assert!(!is_protected_package("com.android.systemui.clone"));
    }

    #[test]
    fn package_name_validation() {
        assert!(valid_package("com.example.game"));
        assert!(!valid_package("game"));
        assert!(!valid_package("com..game"));
        assert!(!valid_package("1com.example"));
        assert!(!valid_package("com.example-game"));
    }

    #[test]
    fn keymap_valid_example() {
        let text = include_str!("../keymaps/fps-default.keymap");
        let b = parse_keymap(text).unwrap();
        assert_eq!(b.len(), 8);
        assert_eq!(b[0].action, "move");
        assert_eq!(b[0].radius, Some(0.12));
    }

    #[test]
    fn keymap_rejects_bad_input() {
        assert!(parse_keymap("fly W 0.5 0.5\n").is_err());          // unknown action
        assert!(parse_keymap("jump SPACE 1.5 0.5\n").is_err());     // coord > 1
        assert!(parse_keymap("jump SPACE 0.5 0.5\nfire SPACE 0.6 0.6\n").is_err()); // dup key
        assert!(parse_keymap("move WASD 0.2 0.7\n").is_err());      // move needs radius
        assert!(parse_keymap("move WASD 0.2 0.7 0.9\n").is_err());  // radius too big
        assert!(parse_keymap("# only comments\n").is_err());         // empty
        assert!(parse_keymap("jump SPACE x y\n").is_err());          // bad numbers
    }

    fn make_apk(names: &[&str]) -> Vec<u8> {
        // Minimal zip: local headers omitted; our parser reads central dir.
        let mut cd = Vec::new();
        for name in names {
            let mut e = Vec::new();
            e.extend_from_slice(b"PK\x01\x02");
            e.resize(46, 0);
            e[28..30].copy_from_slice(&(name.len() as u16).to_le_bytes());
            e.extend_from_slice(name.as_bytes());
            cd.extend_from_slice(&e);
        }
        let mut zip = cd.clone();
        let mut eocd = Vec::new();
        eocd.extend_from_slice(b"PK\x05\x06");
        eocd.resize(22, 0);
        eocd[10..12].copy_from_slice(&(names.len() as u16).to_le_bytes());
        eocd[16..20].copy_from_slice(&0u32.to_le_bytes());
        zip.extend_from_slice(&eocd);
        zip
    }

    #[test]
    fn apk_abi_detection() {
        let arm = make_apk(&["classes.dex", "lib/arm64-v8a/libgame.so"]);
        assert_eq!(apk_abis_from_bytes(&arm).unwrap(), vec!["arm64-v8a"]);
        assert!(abi_warning(&["arm64-v8a".into()], None).is_some());
        assert!(abi_warning(&["arm64-v8a".into()], Some("Digitalis")).is_none());
        let x86 = make_apk(&["lib/x86_64/libgame.so", "lib/arm64-v8a/libgame.so"]);
        assert_eq!(apk_abis_from_bytes(&x86).unwrap().len(), 2);
        assert!(abi_warning(&apk_abis_from_bytes(&x86).unwrap(), None).is_none());
        let java = make_apk(&["classes.dex"]);
        assert!(apk_abis_from_bytes(&java).unwrap().is_empty());
        assert!(abi_warning(&[], None).is_none());
        assert!(apk_abis_from_bytes(b"not a zip").is_err());
    }

    #[test]
    fn wayland_socket_and_process_detection() {
        // Bug: Weston ran on cloud but doctor FAILed (env var only).
        assert!(wayland_detected(false, &["wayland-1".into()], &[]));
        assert!(wayland_detected(false, &[], &["weston".into()]));
        assert!(wayland_detected(false, &[], &["cage".into()]));
        assert!(!wayland_detected(false, &["wayland-1.lock".into()], &["bash".into()]));
        assert!(wayland_detected(true, &[], &[]));
    }

    #[test]
    fn potato_tier_and_preset() {
        assert_eq!(classify(2048, 4, true), Tier::Potato);
        assert_eq!(classify(8192, 2, true), Tier::Potato);
        let p = Profile::preset("potato", "default", &host(4096, 4, true)).unwrap();
        assert_eq!((p.width, p.height, p.fps), (960, 540, 30));
        assert!(p.ram_mb <= 1536);
    }

    #[test]
    fn ram_budget_caps_all_presets() {
        // Q8: even mid/high on a big host stay within the 2 GB budget.
        for preset in ["potato", "low-end", "mid", "high"] {
            let p = Profile::preset(preset, "default", &host(32768, 16, true)).unwrap();
            assert!(p.ram_mb <= RAM_BUDGET_MB, "{preset} ram {} over budget", p.ram_mb);
        }
        assert_eq!(ram_budget_mb(32768), 2048);
    }

    #[test]
    fn ram_budget_low_ram_host_defaults_1536() {
        // Rusty's PC class: 3.2 GB usable -> 1.5 GB max by default.
        assert_eq!(ram_budget_mb(3200), 1536);
        assert_eq!(ram_budget_mb(4096), 1536);
        assert_eq!(ram_budget_mb(4097), 2048);
        let p = Profile::preset("low-end", "default", &host(3200, 4, true)).unwrap();
        assert!(p.ram_mb <= 1536, "ram {} over low-RAM budget", p.ram_mb);
        let lines = doctor_lines(&host(3200, 4, true)).0.join("\n");
        assert!(lines.contains("RAM budget") && lines.contains("1536"), "{lines}");
    }

    #[test]
    fn abi_warning_translator_matrix() {
        assert!(abi_warning(&["armeabi-v7a".into()], Some("Digitalis")).unwrap().contains("apklayer"));
        assert!(abi_warning(&["arm64-v8a".into()], Some("Digitalis")).is_none());
        assert!(abi_warning(&["arm64-v8a".into()], None).unwrap().contains("droiduin"));
    }
}
