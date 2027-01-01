//! Light engines only (v0.6.10: Waydroid/full Android removed — too
//! heavy for Rusty's 3.2 GB PC). Stack: droiduin default (lightest
//! measured), apklayer compat fallback, Sober/Cordial external for
//! Roblox. Nothing bundled/auto-installed; honesty labels on every
//! line: experimental / unmeasured / ban-risk where true.

use std::path::Path;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExternalRuntimes {
    pub apklayer: bool,
    pub cordial: bool,
    pub sober: bool,
    pub droiduin: bool,
    pub quadra: bool,
    pub nightcap: bool, // Nightcap-Mac (macOS client)
    pub nightcap_android: bool,
    pub ahl: bool, // Q18 experimental native engine, info only
    pub bifrost: bool, // Q19 experimental ARM64 games engine
}

fn in_path(bin: &str) -> bool {
    std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).any(|d| d.join(bin).is_file()))
        .unwrap_or(false)
}

/// Q17: Nightcap-Mac and Nightcap-Android both ship /usr/bin/nightcap,
/// so the Android edition is told apart by its mocktail engine binary /
/// app id (measured in roblox-native-test: executable=/usr/bin/mocktail,
/// io.github.CoderDayton.nightcap). Returns (mac, android); a lone
/// nightcap binary with no Android marker counts as the Mac edition.
pub fn classify_nightcap(nightcap_bin: bool, mocktail_bin: bool, android_desktop: bool)
    -> (bool, bool) {
    let android = mocktail_bin || android_desktop;
    (nightcap_bin && !android, android)
}

pub fn detect_external() -> ExternalRuntimes {
    let home = std::env::var("HOME").unwrap_or_default();
    let (nightcap, nightcap_android) = classify_nightcap(
        in_path("nightcap")
            || Path::new("/usr/share/applications/nightcap.desktop").exists(),
        in_path("mocktail"),
        Path::new("/usr/share/applications/io.github.CoderDayton.nightcap.desktop").exists());
    ExternalRuntimes {
        apklayer: in_path("apklayer")
            || Path::new("/usr/share/applications/apklayer.desktop").exists(),
        cordial: in_path("cordial")
            || Path::new("/usr/share/applications/cordial.desktop").exists(),
        sober: in_path("sober")
            || Path::new("/usr/share/applications/org.vinegarhq.Sober.desktop").exists()
            || Path::new(&format!("{home}/.local/share/flatpak/app/org.vinegarhq.Sober")).exists()
            || Path::new("/var/lib/flatpak/app/org.vinegarhq.Sober").exists(),
        droiduin: in_path("droiduin")
            || Path::new("/usr/share/applications/droiduin.desktop").exists()
            || Path::new("/usr/lib/droiduin").exists(),
        quadra: in_path("quadra")
            || Path::new("/usr/share/applications/quadra.desktop").exists(),
        nightcap,
        nightcap_android,
        ahl: in_path("ahl")
            || Path::new("/usr/share/applications/ahl.desktop").exists(),
        bifrost: in_path("bifrost-emu")
            || Path::new(&format!("{home}/.local/bin/bifrost-emu")).exists(),
    }
}

pub const APKLAYER_UPSTREAM: &str = "https://github.com/erfanoabdi/apklayer";
pub const APKLAYER_PINNED_TAG: &str = "v0.5.32";
pub const APKLAYER_RELEASES: &str = "https://github.com/erfanoabdi/apklayer/releases";
pub const CORDIAL_UPSTREAM: &str = "https://github.com/luohoa97/cordial";
pub const SOBER_UPSTREAM: &str = "https://sober.vinegarhq.org";
pub const DROIDUIN_UPSTREAM: &str = "https://github.com/allenguarnes/droiduin";
pub const DROIDUIN_PINNED_TAG: &str = "v0.5.1";
pub const DROIDUIN_RELEASES: &str =
    "https://github.com/allenguarnes/droiduin/releases/tag/v0.5.1";
pub const DROIDUIN_DEB_URL: &str =
    "https://github.com/allenguarnes/droiduin/releases/download/v0.5.1/droiduin_0.5.1_amd64.deb";
pub const DROIDUIN_SHA256SUMS_URL: &str =
    "https://github.com/allenguarnes/droiduin/releases/download/v0.5.1/SHA256SUMS";
/// Hard-coded from upstream SHA256SUMS (fetched 2027-01-01): setup
/// refuses any download that does not match this exact hash.
pub const DROIDUIN_DEB_SHA256: &str =
    "74312a592710a53b8b6d8ea2789c24d2b884b8afc8803f59ceb2c1118f4cdc01";
pub const DROIDUIN_DEB_BYTES: u64 = 102_626_732;
/// ARM64 translation component for droiduin 0.5.1 (Digitalis bridge,
/// ~4 MB, separate download - base package alone refuses arm64-only
/// APKs). Pinned from upstream v0.5.1 SHA256SUMS, fetched 2027-01-01.
pub const DROIDUIN_ARM_BRIDGE_FILE: &str =
    "droiduin-arm64-bridge-0.4.9_digitalis.8d41ecf7-x86_64.tar.zst";
pub const DROIDUIN_ARM_BRIDGE_URL: &str =
    "https://github.com/allenguarnes/droiduin/releases/download/v0.5.1/droiduin-arm64-bridge-0.4.9_digitalis.8d41ecf7-x86_64.tar.zst";
pub const DROIDUIN_ARM_BRIDGE_SHA256: &str =
    "6cd0e09dc3fec674f26a376b30b65ef939bbfd1bcf2ffcd83702980d21b4db9c";
pub const QUADRA_UPSTREAM: &str = "https://github.com/QuadraHQ/Quadra";
pub const QUADRA_PINNED_TAG: &str = "v0.55.1";
pub const NIGHTCAP_UPSTREAM: &str = "https://github.com/CoderDayton/nightcap-mac";
pub const NIGHTCAP_PINNED_TAG: &str = "v0.3.4";
pub const NIGHTCAP_ANDROID_UPSTREAM: &str = "https://github.com/CoderDayton/nightcap";
pub const NIGHTCAP_ANDROID_PINNED_TAG: &str = "v0.7.4";
pub const AHL_UPSTREAM: &str = "https://github.com/Jimbambuli/ahl";
pub const AHL_PINNED_TAG: &str = "v2026.12.31-0003";

pub fn apklayer_lines(detected: bool) -> Vec<String> {
    vec![
        format!("apklayer (compat fallback engine): {} - native APK runtime (external)",
            if detected { "detected" } else { "not installed" }),
        "Engine profile: lighter, fewer games may work. apklayer is the compat fallback; droiduin is the light default.".into(),
        "Measured by us (2026-12-31, CI runner, no binder/KVM): Shattered Pixel Dungeon installed + rendered; ~663 MB runtime download, 2.8 GB on disk, ~1.6 GiB extra RAM with that light 2D game. FPS not measured; Roblox/heavy games unproven.".into(),
        "Needs a real Wayland session + PipeWire + dbus + GPU node access; headless/software sessions failed setup in our test. amd64 is experimental upstream.".into(),
        "AGPL-3.0 external-only: never bundled, never auto-installed. No Google account setup with Google apps (microG only upstream).".into(),
        format!("Plan: rustdroid runtime apklayer   (pinned {APKLAYER_PINNED_TAG}, user-triggered download + SHA-256 verify)"),
        format!("Upstream: {APKLAYER_UPSTREAM}"),
    ]
}

/// Q6 promotion plan: exact user-triggered steps, nothing auto-run.
pub fn apklayer_plan(detected: bool) -> Vec<String> {
    let mut out = apklayer_lines(detected);
    if detected {
        out.push("Already detected. Next: rustdroid runtime apklayer status | install <game.apk> | run <package> | stop <package>  (add --dry-run to preview)".into());
    } else {
        out.push(format!("1. Download the pinned {APKLAYER_PINNED_TAG} .deb for YOUR distro codename + SHA256SUMS from {APKLAYER_RELEASES} (pick apklayer_<version>.<codename>_amd64.deb - not the -dev package, not another codename)."));
        out.push("2. Verify before installing: rustdroid runtime verify <file.deb> <sha256-from-SHA256SUMS>  (mismatch = refused, delete and re-download).".into());
        out.push("3. Install it yourself: sudo apt install ./<file.deb>   (RustDroid never runs admin commands for external engines).".into());
        out.push("4. First-run runtime download (~663 MB, ~2.8 GB disk): apklayer setup   (needs Wayland + PipeWire + dbus + GPU access).".into());
        out.push("5. Then: rustdroid runtime apklayer status | install <game.apk> | run <package>".into());
        out.push("Undo: remove the apklayer package + ~/.local/share/apklayer.".into());
    }
    out
}

/// Pure command builder for the promoted engine. Refuses when the
/// external engine is absent (guidance instead of a spawn failure)
/// and validates package/apk inputs before any command exists.
pub fn apklayer_command(action: &str, arg: Option<&str>, detected: bool)
    -> Result<Vec<Vec<String>>, String> {
    if !detected {
        return Err(format!("apklayer not installed - see the pinned {APKLAYER_PINNED_TAG} plan: rustdroid runtime apklayer (droiduin is the light default)"));
    }
    let cmd = |parts: &[&str]| vec![parts.iter().map(|s| s.to_string()).collect::<Vec<_>>()];
    match action {
        "status" => Ok(cmd(&["apklayer", "status"])),
        "list" => Ok(cmd(&["apklayer", "list"])),
        "install" => match arg {
            Some(f) if f.to_lowercase().ends_with(".apk") && std::path::Path::new(f).is_file() =>
                Ok(cmd(&["apklayer", "install", f])),
            Some(f) if f.to_lowercase().ends_with(".apk") =>
                Err(format!("apk file not found: {f}")),
            _ => Err("usage: rustdroid runtime apklayer install <game.apk> [--dry-run] (single .apk only; bundles go to droiduin)".into()),
        },
        "run" => match arg {
            Some(pkg) if crate::valid_package(pkg) => {
                let base = vec!["apklayer".into(), "run".into(), pkg.into()];
                let budget = crate::ram_budget_mb(crate::detect_host().ram_mb);
                match crate::memory_capped(base, budget) {
                    Some(capped) => Ok(vec![capped]),
                    None => Err("apklayer run refused: no systemd-run to enforce the RAM cap (2 GB budget)".into()),
                }
            }
            _ => Err(format!("usage: rustdroid runtime apklayer {action} <package.name> [--dry-run]")),
        },
        "stop" => match arg {
            Some(pkg) if crate::valid_package(pkg) => Ok(cmd(&["apklayer", action, pkg])),
            _ => Err(format!("usage: rustdroid runtime apklayer {action} <package.name> [--dry-run]")),
        },
        other => Err(format!("unknown apklayer action '{other}' (status|list|install|run|stop)")),
    }
}

pub fn droiduin_lines(detected: bool) -> Vec<String> {
    vec![
        format!("droiduin (DEFAULT light engine): {} - lightest measured native APK runtime (external)",
            if detected { "detected" } else { "not installed" }),
        "Engine profile: lighter native engine, fewer games may work. droiduin is the light default engine (Waydroid removed: full Android too heavy for low-end PCs).".into(),
        "Measured by us (2027-01-01, CI runner, same game as apklayer): Shattered Pixel Dungeon rendered; 103 MB download, ~393 MB disk, +~190 MiB RAM, install 2.2 s, no setup download. FPS not measured; Roblox/heavy games unproven.".into(),
        "Needs a Wayland session. ARM64-only apps via optional Digitalis bridge; 32-bit ARM unsupported. Android 15 / API 35 target.".into(),
        "Apache-2.0 external-only: never bundled; installed only by user-triggered RustDroid setup (pinned + SHA-256). Runs are capped to the RustDroid RAM budget (2048 MB, 1536 MB on <=4 GB hosts) via DROIDUIN_MEMORY_LIMIT.".into(),
        format!("Plan: rustdroid runtime droiduin   (pinned {DROIDUIN_PINNED_TAG}, user-triggered download + SHA-256 verify)"),
        format!("Upstream: {DROIDUIN_UPSTREAM}"),
    ]
}

/// Q7 promotion plan: exact user-triggered steps, nothing auto-run.
pub fn droiduin_plan(detected: bool) -> Vec<String> {
    let mut out = droiduin_lines(detected);
    if detected {
        out.push("Already detected. Next: rustdroid runtime droiduin status | install <game.apk> | run <package> | stop <package>  (add --dry-run to preview)".into());
    } else {
        out.push(format!("1. Run: rustdroid setup   (downloads pinned {DROIDUIN_PINNED_TAG} .deb 102,626,732 B, verifies hard-coded SHA-256, then system install prompt; loading bar + Cancel)."));
        out.push("2. Manual alternative: download + SHA256SUMS from the pinned release, verify with rustdroid runtime verify, sudo apt install ./<file.deb>.".into());
        out.push("3. Preview only: rustdroid setup --plan   (nothing downloaded or installed).".into());
        out.push("4. No setup download. Check it: rustdroid runtime droiduin status   (needs a Wayland session to run games).".into());
        out.push("5. Then: rustdroid runtime droiduin install <game.apk> | run <package>".into());
        out.push("Undo: remove the droiduin package + ~/.droiduin.".into());
    }
    out
}

/// Pure command builder (Q7). Refuses when absent; validates inputs.
/// `run` is wrapped in `env DROIDUIN_MEMORY_LIMIT=<budget>` so a game
/// can never take more than the RustDroid RAM budget (Q8/Q9 no-fork).
pub fn droiduin_command(action: &str, arg: Option<&str>, detected: bool, ram_budget_mb: u64)
    -> Result<Vec<Vec<String>>, String> {
    if !detected {
        return Err(format!("droiduin not installed - see the pinned {DROIDUIN_PINNED_TAG} plan: rustdroid runtime droiduin (droiduin is the light default)"));
    }
    let cmd = |parts: &[&str]| vec![parts.iter().map(|s| s.to_string()).collect::<Vec<_>>()];
    match action {
        "status" => Ok(cmd(&["droiduin", "doctor"])),
        "list" => Ok(cmd(&["droiduin", "list"])),
        "install" => match arg {
            Some(f) if [".apk", ".apkm", ".apks", ".xapk"].iter()
                    .any(|e| f.to_lowercase().ends_with(e))
                    && std::path::Path::new(f).is_file() =>
                Ok(cmd(&["droiduin", "install", f])),
            Some(f) if [".apk", ".apkm", ".apks", ".xapk"].iter()
                    .any(|e| f.to_lowercase().ends_with(e)) =>
                Err(format!("game file not found: {f}")),
            _ => Err("usage: rustdroid runtime droiduin install <game.apk|.apkm|.apks|.xapk> [--dry-run]".into()),
        },
        "run" => match arg {
            Some(pkg) if crate::valid_package(pkg) => Ok(vec![vec![
                "env".into(), format!("DROIDUIN_MEMORY_LIMIT={ram_budget_mb}"),
                "droiduin".into(), "run".into(), pkg.into()]]),
            _ => Err("usage: rustdroid runtime droiduin run <package.name> [--dry-run]".into()),
        },
        "stop" => match arg {
            Some(pkg) if crate::valid_package(pkg) => Ok(cmd(&["droiduin", "stop", pkg])),
            _ => Err("usage: rustdroid runtime droiduin stop <package.name> [--dry-run]".into()),
        },
        other => Err(format!("unknown droiduin action '{other}' (status|list|install|run|stop)")),
    }
}

pub fn sober_lines(detected: bool) -> Vec<String> {
    vec![
        format!("Sober: {} - native Roblox on Linux, lightest proven Roblox route (external)",
            if detected { "detected" } else { "not installed" }),
        "WARNING: unofficial third-party Roblox client - ban risk (account action possible), like Cordial/Quadra/Nightcap. Measured (Cordial maintainers, strong PC): 1.29 GB RAM, ~217 FPS avg. Closed-source, personal use; RustDroid never bundles it. Get it yourself from upstream (Flatpak org.vinegarhq.Sober).".into(),
        format!("Upstream: {SOBER_UPSTREAM}"),
    ]
}

pub fn cordial_lines(detected: bool) -> Vec<String> {
    vec![
        format!("Cordial: {} - native Roblox on Linux (external, no emulator)",
            if detected { "detected" } else { "not installed" }),
        "WARNING: unofficial third-party Roblox client - upstream itself warns of some ban risk. Not bundled, not default; do not use a main account you cannot lose.".into(),
        format!("Upstream releases: {CORDIAL_UPSTREAM}"),
    ]
}

/// Q16: extra native Roblox routes, detect/info only. Both run the
/// desktop (macOS) Roblox client, not Android; low-end RAM/FPS is
/// unmeasured by us, so Sober stays the only recommended route.
pub fn quadra_lines(detected: bool) -> Vec<String> {
    vec![
        format!("Quadra: {} - native Roblox via macOS client layer (external, info only)",
            if detected { "detected" } else { "not installed" }),
        format!("WARNING: unofficial third-party Roblox client - ban risk like Cordial/Sober; login measured by us on a software-render runner (+1,536 MiB system RAM, ~1.37 GB disk, login screen eye-verified); gameplay FPS unmeasured, not default. MIT; if you try it, pinned {QUADRA_PINNED_TAG} release asset + SHA256SUMS verify (rustdroid runtime verify), never a curl|bash script. It downloads the Roblox client itself; RustDroid ships no client."),
        format!("Upstream: {QUADRA_UPSTREAM}"),
    ]
}

pub fn nightcap_lines(detected: bool) -> Vec<String> {
    vec![
        format!("Nightcap-Mac: {} - native Roblox via Darwin/Metal-to-Vulkan layer (external, info only)",
            if detected { "detected" } else { "not installed" }),
        format!("WARNING: unofficial third-party Roblox client - ban risk like Cordial/Sober; login window NOT proven in our test (client ran, +345 MiB system RAM, no visible window); gameplay FPS unmeasured, not default. GPL-3.0 external-only; if you try it, pinned {NIGHTCAP_PINNED_TAG} release asset + SHA256SUMS verify (rustdroid runtime verify), never a curl|bash script. It downloads the Roblox client itself; RustDroid ships no client."),
        format!("Upstream: {NIGHTCAP_UPSTREAM}"),
    ]
}

/// Q17: Nightcap-Android (Mocktail fork, Android x86_64 client via
/// SDL3+Vulkan/OpenGL) - distinct from Nightcap-Mac above.
pub fn nightcap_android_lines(detected: bool) -> Vec<String> {
    vec![
        format!("Nightcap-Android: {} - native Roblox via Android client layer (external, info only)",
            if detected { "detected" } else { "not installed" }),
        format!("WARNING: unofficial third-party Roblox client - ban risk like Cordial/Sober; measured by us on a software-render runner: login screen eye-verified, +764 MiB system RAM to login, ~463 MB share disk, .deb 11,017,300 B; gameplay FPS unmeasured, not default (Sober stays recommended). Apache-2.0 external-only; if you try it, pinned {NIGHTCAP_ANDROID_PINNED_TAG} release asset + SHA256SUMS verify (rustdroid runtime verify), never a curl|bash script. It downloads the Roblox client itself; RustDroid ships no client."),
        format!("Upstream: {NIGHTCAP_ANDROID_UPSTREAM}"),
    ]
}

/// Q18: AHL native Android runtime - experimental external engine
/// option, detect/info only until same-game measured vs droiduin.
pub fn ahl_lines(detected: bool) -> Vec<String> {
    vec![
        format!("AHL (experimental native, external): {} - Android apps natively on Linux, per-app Wayland window + sandbox, no root/VM (info only)",
            if detected { "detected" } else { "not installed" }),
        format!("Honesty: brand new (4 stars, Dec 2026); upstream game screenshots (Asphalt/Angry Birds 2) are not our test; low-end RAM/FPS unmeasured by us, not default (droiduin stays light default, apklayer fallback). GPL-3.0 external-only: never bundled, never auto-installed, no code copied into this MIT shell. If you try it, pinned {AHL_PINNED_TAG} .deb/AppImage + upstream .sha256/.sig verify (rustdroid runtime verify), never a curl|bash script."),
        format!("Upstream: {AHL_UPSTREAM}"),
    ]
}

pub fn runtime_lines(rt: &ExternalRuntimes) -> Vec<String> {
    let mut out = vec!["Light engines (no full Android — Waydroid removed)".to_string(),
        "Stack: droiduin default -> apklayer compat fallback -> Sober/Cordial for Roblox.".into(),
        "Downloads: no Play Store/Google sign-in; use microG + Aurora Store + F-Droid, or install APK files directly.".into()];
    out.extend(droiduin_lines(rt.droiduin));
    out.extend(apklayer_lines(rt.apklayer));
    out.extend(ahl_lines(rt.ahl));
    out.extend(sober_lines(rt.sober));
    out.extend(cordial_lines(rt.cordial));
    out.extend(quadra_lines(rt.quadra));
    out.extend(nightcap_android_lines(rt.nightcap_android));
    out.extend(nightcap_lines(rt.nightcap));
    out
}

/// Doctor rows for light engines (droiduin/apklayer gate READY via
/// doctor_lines; Sober/Cordial info-only).
pub fn doctor_rows(rt: &ExternalRuntimes) -> Vec<String> {
    vec![
        format!("[{}] {:<22} {}",
            "WARN", "AHL engine",
            if rt.ahl { "detected - experimental native engine, RAM/FPS unmeasured by us, not default" }
            else { "not installed - experimental native engine option, RAM/FPS unmeasured, not default" }),
        format!("[{}] {:<22} {}",
            "WARN", "Sober Roblox",
            if rt.sober { "detected - lightest proven Roblox route (1.29 GB RAM measured, external), unofficial - ban risk" }
            else { "not installed - external Roblox route, unofficial - ban risk, get it yourself upstream" }),
        format!("[{}] {:<22} {}",
            "WARN", "Cordial Roblox",
            if rt.cordial { "detected - unofficial client, upstream ban-risk warning" }
            else { "not installed - unofficial, ban-risk warning, not default" }),
        format!("[{}] {:<22} {}",
            "WARN", "Quadra Roblox",
            if rt.quadra { "detected - unofficial, ban-risk, login +1,536 MiB measured, FPS unmeasured" }
            else { "not installed - unofficial, ban-risk, login +1,536 MiB measured, not default" }),
        format!("[{}] {:<22} {}",
            "WARN", "Nightcap-Android",
            if rt.nightcap_android { "detected - unofficial, ban-risk, login +764 MiB measured, FPS unmeasured" }
            else { "not installed - unofficial, ban-risk, login +764 MiB measured, not default" }),
        format!("[{}] {:<22} {}",
            "WARN", "Nightcap-Mac",
            if rt.nightcap { "detected - unofficial, ban-risk, login window unproven, FPS unmeasured" }
            else { "not installed - unofficial, ban-risk, login window unproven, not default" }),
    ]
}

/// Verify a user-downloaded file against the upstream-published hash.
/// Mismatch = refusal (never install). Returns computed hash.
pub fn verify_download(path: &str, expected_sha256: &str) -> Result<String, String> {
    let expected = expected_sha256.trim().to_lowercase();
    if expected.len() != 64 || !expected.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("expected SHA-256 must be 64 hex characters (copy it from upstream)".into());
    }
    let actual = crate::install::sha256_file(std::path::Path::new(path))?;
    if actual != expected {
        return Err(format!(
            "SHA-256 MISMATCH for {path}: expected {expected}, got {actual}. Refusing - delete it and download again from upstream."));
    }
    Ok(actual)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_honest_light_stack() {
        let rt = ExternalRuntimes::default();
        let text = runtime_lines(&rt).join("
");
        assert!(text.contains("droiduin (DEFAULT light engine)"));
        assert!(text.contains("apklayer (compat fallback engine)"));
        assert!(text.contains("Sober"));
        assert!(text.contains("ban risk"));
        assert!(text.contains("no Play Store"));
        assert!(!text.contains("Waydroid Android 16 stays"));
        let rows = doctor_rows(&rt).join("
");
        assert!(!rows.contains("droiduin (default)"), "no duplicate doctor rows");
        assert!(rows.contains("Sober Roblox") && rows.contains("ban risk"));
        assert!(rows.contains("Cordial Roblox"));
    }

    #[test]
    fn q6_apklayer_engine_plan_and_commands() {
        let plan = apklayer_plan(false).join("\n");
        assert!(plan.contains(APKLAYER_PINNED_TAG) && plan.contains("SHA256SUMS"));
        assert!(plan.contains("compat fallback"));
        assert!(plan.contains("2.8 GB") && plan.contains("FPS not measured"));
        assert!(plan.contains("never bundled") && plan.contains("not the -dev package"));
        assert!(apklayer_plan(true).join("\n").contains("Already detected"));
        // absent engine: every action refused with guidance, no command built
        for a in ["status", "list", "install", "run", "stop"] {
            assert!(apklayer_command(a, Some("com.example.game"), false).is_err());
        }
        assert_eq!(apklayer_command("status", None, true).unwrap(),
                   vec![vec!["apklayer".to_string(), "status".to_string()]]);
        let run = apklayer_command("run", Some("com.example.game"), true);
        if crate::in_path("systemd-run") {
            let run = run.unwrap();
            assert!(run[0].iter().any(|a| a.starts_with("-pMemoryMax=")), "apklayer RAM-capped");
            assert_eq!(run[0][run[0].len() - 2], "run");
        } else {
            assert!(run.is_err(), "uncapped apklayer refused without systemd-run");
        }
        assert!(apklayer_command("run", Some("not a package"), true).is_err());
        assert!(apklayer_command("install", Some("game.xapk"), true).is_err());
        assert!(apklayer_command("install", Some("/nonexistent/game.apk"), true).is_err());
        assert!(apklayer_command("wipe", None, true).is_err());
        let rows = doctor_rows(&ExternalRuntimes { apklayer: true, ..Default::default() }).join("\n");
        assert!(!rows.contains("apklayer (fallback)"), "doctor_rows deduped");
    }


    #[test]
    fn q7_droiduin_engine_plan_and_commands() {
        let plan = droiduin_plan(false).join("\n");
        assert!(plan.contains(DROIDUIN_PINNED_TAG) && plan.contains("SHA256SUMS"));
        assert!(plan.contains("light default"));
        assert!(plan.contains("+~190 MiB") && plan.contains("FPS not measured"));
        assert!(plan.contains("never bundled") && plan.contains("102,626,732"));
        assert!(droiduin_plan(true).join("\n").contains("Already detected"));
        for a in ["status", "list", "install", "run", "stop"] {
            assert!(droiduin_command(a, Some("com.example.game"), false, 1536).is_err());
        }
        assert_eq!(droiduin_command("status", None, true, 1536).unwrap(),
                   vec![vec!["droiduin".to_string(), "doctor".to_string()]]);
        // run carries the RAM budget cap (1536 on <=4 GB hosts, 2048 else)
        let run = droiduin_command("run", Some("com.example.game"), true, 1536).unwrap();
        assert_eq!(run[0][1], "DROIDUIN_MEMORY_LIMIT=1536");
        assert_eq!(run[0][3], "run");
        assert!(droiduin_command("run", Some("not a package"), true, 2048).is_err());
        assert!(droiduin_command("install", Some("game.obb"), true, 2048).is_err());
        assert!(droiduin_command("install", Some("/nonexistent/game.apk"), true, 2048).is_err());
        assert!(droiduin_command("wipe", None, true, 2048).is_err());
        let rows = doctor_rows(&ExternalRuntimes { droiduin: true, ..Default::default() }).join("\n");
        assert!(!rows.contains("droiduin (default)"), "doctor_rows deduped");
        let text = runtime_lines(&ExternalRuntimes::default()).join("\n");
        assert!(text.contains("droiduin (DEFAULT light engine)"));
    }

    #[test]
    fn q16_quadra_nightcap_detect_info_only() {
        for (lines, tag) in [(quadra_lines(false), QUADRA_PINNED_TAG),
                             (nightcap_lines(true), NIGHTCAP_PINNED_TAG)] {
            let text = lines.join("\n");
            assert!(text.contains(tag) && text.contains("SHA256SUMS"));
            assert!(text.contains("ban risk") && text.contains("FPS unmeasured"));
            assert!(text.contains("not default") && text.contains("never a curl|bash"));
        }
        assert!(quadra_lines(false)[0].contains("not installed"));
        assert!(nightcap_lines(true)[0].contains("detected"));
        let rows = doctor_rows(&ExternalRuntimes { quadra: true, ..Default::default() }).join("\n");
        // never PASS: unmeasured unofficial routes stay WARN even detected
        assert!(rows.contains("[WARN] Quadra Roblox"));
        assert!(rows.contains("[WARN] Nightcap-Mac"));
        assert!(runtime_lines(&ExternalRuntimes::default()).join("\n").contains("Quadra:"));
    }

    #[test]
    fn q17_nightcap_android_distinct_from_mac() {
        // both ship /usr/bin/nightcap; mocktail/app-id marks Android
        assert_eq!(classify_nightcap(true, false, false), (true, false));
        assert_eq!(classify_nightcap(true, true, false), (false, true));
        assert_eq!(classify_nightcap(true, false, true), (false, true));
        assert_eq!(classify_nightcap(false, false, false), (false, false));
        let text = nightcap_android_lines(true).join("\n");
        assert!(text.contains(NIGHTCAP_ANDROID_PINNED_TAG) && text.contains("SHA256SUMS"));
        assert!(text.contains("ban risk") && text.contains("+764 MiB"));
        assert!(text.contains("FPS unmeasured") && text.contains("not default"));
        assert!(text.contains("Apache-2.0") && text.contains("never a curl|bash"));
        let rows = doctor_rows(&ExternalRuntimes { nightcap_android: true, ..Default::default() }).join("\n");
        assert!(rows.contains("[WARN] Nightcap-Android"));
        assert!(rows.contains("[WARN] Nightcap-Mac"));
        let all = runtime_lines(&ExternalRuntimes::default()).join("\n");
        assert!(all.contains("Nightcap-Android:") && all.contains("Nightcap-Mac:"));
    }

    #[test]
    fn verify_hash_mismatch_refused() {
        let path = std::env::temp_dir().join("rustdroid-verify-test.bin");
        std::fs::write(&path, b"abc").unwrap();
        let good = crate::install::sha256_hex(b"abc");
        assert_eq!(verify_download(path.to_str().unwrap(), &good).unwrap(), good);
        let err = verify_download(path.to_str().unwrap(), &"0".repeat(64)).unwrap_err();
        assert!(err.contains("MISMATCH") && err.contains("Refusing"));
        assert!(verify_download(path.to_str().unwrap(), "xyz").is_err());
        let _ = std::fs::remove_file(&path);
    }
    #[test]
    fn q18_ahl_detect_info_only() {
        let text = ahl_lines(false).join("\n");
        assert!(text.contains(AHL_PINNED_TAG) && text.contains(".sha256"));
        assert!(text.contains("experimental") && text.contains("unmeasured"));
        assert!(text.contains("not default") && text.contains("GPL-3.0"));
        assert!(text.contains("never bundled") && text.contains("not our test"));
        assert!(ahl_lines(true)[0].contains("detected"));
        let rows = doctor_rows(&ExternalRuntimes { ahl: true, ..Default::default() }).join("\n");
        assert!(rows.contains("[WARN] AHL engine"), "never PASS unmeasured");
        assert!(runtime_lines(&ExternalRuntimes::default()).join("\n").contains("AHL (experimental"));
    }
}
