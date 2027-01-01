//! Max FPS mode + Vulkan-first renderer choice (v0.6.0).
//!
//! Mechanics studied from Sober (vinegarhq/sober, Roblox on Linux) and
//! for light engines — no Sober code/assets used
//! (its runtime core is closed-source). Why Sober hits 150-200 FPS:
//! single-app native x86_64 runtime (no full Android OS), Vulkan by
//! default, framerate cap raised in the game's own settings file, no
//! compositor refresh lock. RustDroid equivalents implemented here:
//! Vulkan-first where GPU+game support it, refresh-rate unlock (the
//! host refresh + game cap settings),
//! per-game cap-file edit for Roblox, render-scale via profiles,
//! vsync/present-mode guidance, governor/GameMode, animations off.
//! Honest limit: light-engine FPS unproven until real-PC measured.
//! estimate until measured on a real PC.

use crate::Host;
use std::fs;
use std::path::{Path, PathBuf};

// ---------- graphics API choice ----------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GraphicsApi { Auto, Vulkan, Gles }

impl GraphicsApi {
    pub fn parse(s: &str) -> Result<GraphicsApi, String> {
        match s.to_ascii_lowercase().as_str() {
            "auto" => Ok(GraphicsApi::Auto),
            "vulkan" | "vk" => Ok(GraphicsApi::Vulkan),
            "gles" | "gl" | "opengl" => Ok(GraphicsApi::Gles),
            other => Err(format!("unknown graphics API '{other}' (auto|vulkan|gles)")),
        }
    }
    pub fn label(self) -> &'static str {
        match self { GraphicsApi::Auto => "auto", GraphicsApi::Vulkan => "vulkan", GraphicsApi::Gles => "gles" }
    }
    /// Android HWUI renderer name for `debug.hwui.renderer`.
    pub fn hwui_renderer(self) -> &'static str {
        match self { GraphicsApi::Vulkan => "skiavk", _ => "skiagl" }
    }
}

// ---------- Vulkan detection (ICD files, no subprocess) ----------

#[derive(Clone, Debug, PartialEq)]
pub struct VulkanInfo {
    pub icd_files: Vec<String>,
    pub driver: &'static str, // RADV / ANV / NVK / NVIDIA proprietary / lavapipe (software) / none / unknown
    pub hardware: bool,       // a real GPU ICD, not lavapipe software
    pub vulkaninfo: bool,     // vulkaninfo tool present (doctor detail)
}

impl Default for VulkanInfo {
    fn default() -> Self {
        VulkanInfo { icd_files: Vec::new(), driver: "none", hardware: false, vulkaninfo: false }
    }
}

/// Classify driver from ICD filenames (pure, testable). Mesa ICDs:
/// radeon_icd = RADV (AMD), intel_icd = ANV (Intel), nouveau_icd = NVK,
/// nvidia_icd = proprietary NVIDIA, lvp_icd = lavapipe (CPU software).
pub fn classify_vulkan_icds(files: &[String]) -> (&'static str, bool) {
    let has = |needle: &str| files.iter().any(|f| f.to_ascii_lowercase().contains(needle));
    if has("radeon") { return ("RADV (Mesa, AMD)", true); }
    if has("intel") { return ("ANV (Mesa, Intel)", true); }
    if has("nouveau") { return ("NVK (Mesa, NVIDIA open)", true); }
    if has("nvidia") { return ("NVIDIA proprietary", true); }
    if has("virtio") || has("gfxstream") { return ("virtio-gpu (VM)", true); }
    if has("lvp") || has("lavapipe") { return ("lavapipe (software CPU)", false); }
    if files.is_empty() { ("none", false) } else { ("unknown ICD", true) }
}

pub fn detect_vulkan() -> VulkanInfo {
    let mut files = Vec::new();
    for dir in ["/usr/share/vulkan/icd.d", "/etc/vulkan/icd.d",
                "/usr/local/share/vulkan/icd.d"] {
        if let Ok(rd) = fs::read_dir(dir) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if name.ends_with(".json") && !files.contains(&name) {
                    files.push(name);
                }
            }
        }
    }
    files.sort();
    let (driver, hardware) = classify_vulkan_icds(&files);
    let vulkaninfo = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).any(|d| d.join("vulkaninfo").is_file()))
        .unwrap_or(false);
    VulkanInfo { icd_files: files, driver, hardware, vulkaninfo }
}

/// Vulkan-first recommendation with honest warnings.
pub fn recommended_api(h: &Host) -> (GraphicsApi, String) {
    let vk = &h.vulkan;
    if !vk.hardware {
        if vk.driver.starts_with("lavapipe") {
            return (GraphicsApi::Gles,
                "only lavapipe (CPU software Vulkan) found — GLES on the real GPU is faster".into());
        }
        return (GraphicsApi::Gles,
            "no Vulkan driver (ICD) found — install mesa-vulkan-drivers (AMD/Intel) or NVIDIA driver; GLES until then".into());
    }
    match h.gpu_vendor {
        Some("AMD") => (GraphicsApi::Vulkan,
            "RADV Vulkan first (Sober's path): lower CPU overhead, best FPS on AMD".into()),
        Some("Intel") => (GraphicsApi::Vulkan,
            "ANV Vulkan first; very old Intel iGPU (pre-Gen9) can be slower/buggier — GLES fallback per game".into()),
        Some("NVIDIA") => (GraphicsApi::Vulkan,
            "NVIDIA Vulkan works, but check Vulkan ICD in doctor; GLES fallback per game if Vulkan glitches".into()),
        _ => (GraphicsApi::Vulkan, "Vulkan first where the game supports it, GLES fallback per game".into()),
    }
}

pub fn resolve_api(choice: GraphicsApi, h: &Host) -> GraphicsApi {
    match choice {
        GraphicsApi::Auto => recommended_api(h).0,
        other => other,
    }
}

// ---------- display refresh rate (EDID detailed timing) ----------

/// Parse first detailed-timing descriptor refresh from EDID bytes.
/// Pure + testable. Returns rounded Hz.
pub fn parse_edid_refresh(edid: &[u8]) -> Option<u32> {
    if edid.len() < 128 { return None; }
    for base in [54usize, 72, 90, 108] {
        if base + 18 > edid.len() { break; }
        let d = &edid[base..base + 18];
        let pclk_10khz = u16::from_le_bytes([d[0], d[1]]) as u64;
        if pclk_10khz == 0 { continue; } // not a timing descriptor
        let h_active = d[2] as u64 | (((d[4] >> 4) as u64) << 8);
        let h_blank = d[3] as u64 | (((d[4] & 0x0f) as u64) << 8);
        let v_active = d[5] as u64 | (((d[7] >> 4) as u64) << 8);
        let v_blank = d[6] as u64 | (((d[7] & 0x0f) as u64) << 8);
        let h_total = h_active + h_blank;
        let v_total = v_active + v_blank;
        if h_total == 0 || v_total == 0 { continue; }
        let hz = (pclk_10khz * 10_000) as f64 / (h_total * v_total) as f64;
        if (24.0..=500.0).contains(&hz) {
            return Some(hz.round() as u32);
        }
    }
    None
}

pub fn detect_refresh_hz() -> Option<u32> {
    let mut best: Option<u32> = None;
    if let Ok(rd) = fs::read_dir("/sys/class/drm") {
        for e in rd.flatten() {
            if let Ok(bytes) = fs::read(e.path().join("edid")) {
                if let Some(hz) = parse_edid_refresh(&bytes) {
                    best = Some(best.map(|b| b.max(hz)).unwrap_or(hz));
                }
            }
        }
    }
    best
}

// ---------- Max FPS commands (exact, dry-runnable, reversible) ----------

/// Max FPS: no guest props to set on light engines (Waydroid removed).
/// Guidance + Roblox cap-file edit only; returns no commands.
pub fn max_fps_commands(_hz: u32, _api: GraphicsApi, _undo: bool) -> Vec<Vec<String>> {
    Vec::new()
}

pub fn fps_guidance(h: &Host, hz: u32, api: GraphicsApi) -> Vec<String> {
    let mut out = vec![
        format!("Target: {hz} Hz, {} renderer. FPS cannot exceed your panel refresh for visible frames; uncapped rendering only cuts input latency and heats the PC.", api.label()),
        "Host refresh: native Wayland session on a high-Hz panel, or gamescope -r <hz>, so the compositor reports the real rate.".into(),
        "Vulkan first (Sober's mechanic): lower driver CPU overhead than GLES, especially AMD RADV / Intel ANV. Per-game fallback: profile --api gles if a game glitches or runs slower.".into(),
        "Render scale beats everything on low-end: 540p/720p internal + upscale (gamescope FSR) >> native 1080p. Per-game: profile --resolution 720p.".into(),
        "Vsync/present mode (host, tearing warning): MESA_VK_WSI_PRESENT_MODE=mailbox for Vulkan, vblank_mode=0 for GL, __GL_SYNC_TO_VBLANK=0 for NVIDIA. Mailbox = uncapped + low latency without tearing where supported.".into(),
        "CPU governor: gamemoderun wrap (performance governor while playing, plugged in). GameMode detected = use it; else optional install gamemode.".into(),
        "In-game settings still rule: graphics quality low/manual, FPS cap in the game set to your Hz or uncapped, shadows/textures down first.".into(),
        "Measure honestly: in-game FPS counter / MangoHud on the host window; label estimates.".into(),
    ];
    if h.gamemode {
        out.push("GameMode detected on this PC: launch wrap = gamemoderun rustdroid launch <pkg>.".into());
    }
    if h.gamescope {
        out.push(format!("gamescope detected: uncapped/high-Hz session = gamescope -r {hz} -f -- rustdroid launch <pkg> (win is FSR from lower internal res)."));
    }
    if !h.vulkan.hardware {
        out.push("No hardware Vulkan here: install mesa-vulkan-drivers (AMD/Intel) — without it Vulkan mode is CPU software and slower than GLES.".into());
    }
    out
}

/// Doctor FPS bottleneck checklist, ordered by impact, gains labelled.
pub fn fps_checklist(h: &Host) -> Vec<String> {
    let (api, why) = recommended_api(h);
    let hz = h.refresh_hz.unwrap_or(60);
    let mut out = vec![
        "FPS checklist (biggest first, gains are estimates until real-PC measured):".into(),
        format!("  1. Refresh unlock: panel {} Hz{} — compositor must report it (est. up to panel Hz vs 60 cap)",
            hz, if h.refresh_hz.is_some() { "" } else { " (assumed, EDID unread)" }),
        format!("  2. Renderer: {} — {why} (est. lower CPU overhead, game-dependent)", api.label()),
        "  3. Render resolution: 720p/540p internal is the biggest low-end win (est. 2-4x GPU-bound)".into(),
        "  4. Game's own FPS cap + graphics quality (Roblox: FramerateCap file, rustdroid fps --package com.roblox.client)".into(),
        "  5. One game at a time + close host apps (rustdroid tune guidance)".into(),
        "  6. CPU governor performance (gamemoderun) + plugged in + close host apps".into(),
        "  7. ARM translation: x86_64-native games fastest; Digitalis/apklayer cost varies per game".into(),
        "  8. Vsync present mode mailbox / vblank off (latency, tearing warning)".into(),
    ];
    if h.gpu_vendor.is_none() {
        out.insert(1, "  0. No GPU detected — software rendering caps everything; potato 540p/30.".into());
    }
    out
}

// ---------- Roblox framerate cap (game's own settings file) ----------

pub const ROBLOX_PKG: &str = "com.roblox.client";

/// Set <int name="FramerateCap">N</int> in GlobalBasicSettings XML.
/// Pure. Inserts inside <Properties> if absent. 999 = effectively
/// uncapped (Sober community guidance; avoid 0, breaks renderer).
/// This edits the game's own user setting — no flags, no bypass:
/// Roblox's FastFlag allowlist (Sep 2025) is respected, we ship no
/// non-allowlisted flags and no allowlist bypass (ban risk).
pub fn set_framerate_cap(xml: &str, cap: u32) -> Option<String> {
    let needle = "<int name=\"FramerateCap\">";
    if let Some(start) = xml.find(needle) {
        let val_start = start + needle.len();
        let end = xml[val_start..].find("</int>")? + val_start;
        return Some(format!("{}{}{}", &xml[..val_start], cap, &xml[end..]));
    }
    let props = xml.find("<Properties>")? + "<Properties>".len();
    Some(format!("{}\n\t\t<int name=\"FramerateCap\">{}</int>{}",
        &xml[..props], cap, &xml[props..]))
}

pub fn framerate_cap(xml: &str) -> Option<u32> {
    let needle = "<int name=\"FramerateCap\">";
    let start = xml.find(needle)? + needle.len();
    let end = xml[start..].find("</int>")? + start;
    xml[start..end].trim().parse().ok()
}

/// Candidate GlobalBasicSettings_*.xml locations in light-engine /
/// Sober / Cordial data dirs. Highest schema version wins.
pub fn roblox_settings_candidates(home: &str) -> Vec<PathBuf> {
    let roots = [
        format!("{home}/.var/app/org.vinegarhq.Sober/data/sober"),
        format!("{home}/.local/share/cordial"),
        format!("{home}/.droiduin"),
        format!("{home}/.local/share/apklayer"),
    ];
    let mut found: Vec<(u32, PathBuf)> = Vec::new();
    fn scan(dir: &Path, depth: u32, found: &mut Vec<(u32, PathBuf)>) {
        if depth > 4 { return; }
        if let Ok(rd) = fs::read_dir(dir) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if e.path().is_dir() {
                    scan(&e.path(), depth + 1, found);
                } else if let Some(v) = name.strip_prefix("GlobalBasicSettings_")
                    .and_then(|s| s.strip_suffix(".xml"))
                    .and_then(|s| s.parse::<u32>().ok()) {
                    found.push((v, e.path()));
                }
            }
        }
    }
    for root in &roots {
        scan(Path::new(root), 0, &mut found);
    }
    found.sort_by(|a, b| b.0.cmp(&a.0));
    found.into_iter().map(|(_, p)| p).collect()
}

/// Edit cap with backup. Refuses when file missing (launch game once
/// first so Roblox creates it). Caller must close Roblox first —
/// the client rewrites the file on exit.
pub fn apply_roblox_cap(path: &Path, cap: u32) -> Result<u32, String> {
    let xml = fs::read_to_string(path)
        .map_err(|e| format!("cannot read {}: {e} (launch Roblox once first, then close it)", path.display()))?;
    let old = framerate_cap(&xml).unwrap_or(60);
    let new = set_framerate_cap(&xml, cap)
        .ok_or_else(|| "no <Properties> in settings file — not editing blind".to_string())?;
    let backup = path.with_extension("xml.bak");
    fs::write(&backup, &xml).map_err(|e| format!("backup failed: {e}"))?;
    fs::write(path, new).map_err(|e| format!("write failed: {e}"))?;
    Ok(old)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_parse_and_renderer() {
        assert_eq!(GraphicsApi::parse("vulkan").unwrap(), GraphicsApi::Vulkan);
        assert_eq!(GraphicsApi::parse("VK").unwrap(), GraphicsApi::Vulkan);
        assert_eq!(GraphicsApi::parse("gles").unwrap().hwui_renderer(), "skiagl");
        assert_eq!(GraphicsApi::Vulkan.hwui_renderer(), "skiavk");
        assert!(GraphicsApi::parse("metal").is_err());
    }

    #[test]
    fn icd_classify() {
        assert_eq!(classify_vulkan_icds(&["radeon_icd.x86_64.json".into()]).0, "RADV (Mesa, AMD)");
        assert!(classify_vulkan_icds(&["intel_icd.x86_64.json".into()]).1);
        assert!(classify_vulkan_icds(&["nouveau_icd.x86_64.json".into()]).1);
        assert!(classify_vulkan_icds(&["nvidia_icd.json".into()]).1);
        let (d, hw) = classify_vulkan_icds(&["lvp_icd.x86_64.json".into()]);
        assert!(d.contains("lavapipe") && !hw);
        // Hardware ICD wins over lavapipe also present.
        assert!(classify_vulkan_icds(&["lvp_icd.json".into(), "radeon_icd.json".into()]).1);
        assert_eq!(classify_vulkan_icds(&[]).0, "none");
    }

    #[test]
    fn edid_refresh_parse() {
        // 1920x1080@144 DTD: pclk 356.40 MHz, h 1920+280, v 1080+45.
        let mut edid = vec![0u8; 128];
        let pclk = 35640u16; // 10 kHz units
        edid[54..56].copy_from_slice(&pclk.to_le_bytes());
        edid[56] = (1920 & 0xff) as u8;
        edid[57] = (280 & 0xff) as u8;
        edid[58] = (((1920 >> 8) as u8) << 4) | ((280 >> 8) as u8);
        edid[59] = (1080 & 0xff) as u8;
        edid[60] = 45;
        edid[61] = (((1080 >> 8) as u8) << 4) | 0;
        assert_eq!(parse_edid_refresh(&edid), Some(144));
        assert_eq!(parse_edid_refresh(&[0u8; 128]), None);
        assert_eq!(parse_edid_refresh(&[]), None);
    }

    #[test]
    fn max_fps_commands_guidance_only() {
        assert!(max_fps_commands(144, GraphicsApi::Vulkan, false).is_empty());
        assert!(max_fps_commands(144, GraphicsApi::Vulkan, true).is_empty());
    }

    #[test]
    fn roblox_cap_edit() {
        let xml = "<roblox><Item class=\"UserGameSettings\"><Properties>\n<int name=\"FramerateCap\">60</int>\n</Properties></Item></roblox>";
        assert_eq!(framerate_cap(xml), Some(60));
        let out = set_framerate_cap(xml, 999).unwrap();
        assert_eq!(framerate_cap(&out), Some(999));
        let xml2 = "<Properties>\n<int name=\"SavedQualityLevel\">5</int></Properties>";
        let out2 = set_framerate_cap(xml2, 240).unwrap();
        assert_eq!(framerate_cap(&out2), Some(240));
        assert!(out2.contains("SavedQualityLevel"));
        assert_eq!(set_framerate_cap("<nothing/>", 999), None);
    }
}
