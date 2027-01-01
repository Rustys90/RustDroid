//! Engine router (Q10): pick the lightest engine that can run a game.
//!
//! Licence architecture: RustDroid (MIT) only *talks* to engines as
//! separate processes via their public CLIs — droiduin (Apache-2.0,
//! our fork allowed), apklayer (AGPL-3.0, external only, never linked
//! or bundled). No engine code is copied
//! or linked into this shell, so each licence stays with its program.
//! Design: optimisation/ENGINE_ROUTER.md.
//!
//! Order (v0.6.10, Waydroid removed — Rusty's PC cannot handle full
//! Android): droiduin default (measured lightest), apklayer compat
//! fallback (broadest native compat, only open armeabi-v7a route).
//! No full-Android engine remains. Roblox gets the Sober/Cordial note.

use crate::install::{manifest_of_apk, manifest_of_apk_file};
use crate::zipx::{zip_entries, zip_entries_file};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Measured labels (same game, same CI runner class; see
/// droiduin-test/RESULTS.md and apklayer-test/RESULTS.md).
pub const DROIDUIN_LABEL: &str =
    "droiduin — lightest measured: 103 MB download, ~393 MB disk, +~190 MiB RAM (2D test game)";
pub const APPLAYER_LABEL: &str =
    "apklayer — broadest native compat, heavy: ~663 MB runtime download, 2.8 GB disk, +~1.6 GiB RAM (measured), launch RAM-capped via systemd scope";
pub const NO_LIGHT_ENGINE_LABEL: &str =
    "no light engine guaranteed — try apklayer; if it fails, this game needs full Android (not in RustDroid)";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ApkFacts {
    pub package: Option<String>,
    pub min_sdk: Option<u32>,
    pub target_sdk: Option<u32>,
    pub abis: Vec<String>,
    pub native_libs: Vec<String>,
    pub dex_count: usize,
}

impl ApkFacts {
    pub fn has_abi(&self, abi: &str) -> bool {
        self.abis.iter().any(|a| a == abi)
    }
    pub fn pure_dex(&self) -> bool {
        self.abis.is_empty()
    }
    pub fn arm32_only(&self) -> bool {
        !self.abis.is_empty()
            && self.abis.iter().all(|a| a == "armeabi-v7a" || a == "armeabi")
    }
    pub fn unity(&self) -> bool {
        self.native_libs.iter().any(|l| {
            l.contains("libunity") || l.contains("libil2cpp") || l.contains("libmain.so")
        })
    }
    pub fn unreal(&self) -> bool {
        self.native_libs.iter().any(|l| l.contains("libUnreal") || l.contains("libUE"))
    }
}

/// Analyse raw APK bytes: manifest + native ABIs/libs + dex count.
/// Zip central directory only — no extraction of game code.
pub fn analyze_apk(data: &[u8]) -> Result<ApkFacts, String> {
    let entries = zip_entries(data)?;
    if !entries.iter().any(|e| e.name == "AndroidManifest.xml") {
        return Err("not a single APK (no AndroidManifest.xml) — bundles: extract base APK first".into());
    }
    let mut f = ApkFacts::default();
    if let Some(m) = manifest_of_apk(data) {
        f.package = m.package;
        f.min_sdk = m.min_sdk;
        f.target_sdk = m.target_sdk;
    }
    for e in &entries {
        if e.name.ends_with(".dex") && !e.name.contains('/') {
            f.dex_count += 1;
        }
        if let Some(rest) = e.name.strip_prefix("lib/") {
            let mut parts = rest.splitn(2, '/');
            if let (Some(abi), Some(lib)) = (parts.next(), parts.next()) {
                if !abi.is_empty() && !f.abis.iter().any(|a| a == abi) {
                    f.abis.push(abi.to_string());
                }
                if !lib.is_empty() && !f.native_libs.iter().any(|l| l == lib) {
                    f.native_libs.push(lib.to_string());
                }
            }
        }
    }
    Ok(f)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Recommendation {
    /// Engine ids in try-order: "droiduin" | "apklayer".
    pub order: Vec<&'static str>,
    pub reasons: Vec<String>,
    pub warnings: Vec<String>,
}

pub fn recommend(f: &ApkFacts) -> Recommendation {
    let mut reasons = Vec::new();
    let mut warnings = Vec::new();

    if f.package.as_deref() == Some("com.roblox.client") {
        warnings.push(
            "Roblox: lightest proven route is Sober/Cordial (1.29 GB RAM measured, external, \
             unofficial - ban risk); droiduin/apklayer Roblox unproven"
                .into(),
        );
    }
    if f.unity() || f.unreal() {
        warnings.push(
            "heavy native engine (Unity/Unreal class): droiduin compat unproven, \
             apklayer claims Unity games (unverified by us); expect fallback"
                .into(),
        );
    }

    // 32-bit ARM only: droiduin cannot run it at all (Digitalis is
    // ARM64-only). apklayer's Dynarmic path is the only open route.
    if f.arm32_only() {
        reasons.push("armeabi-v7a only: droiduin cannot run 32-bit ARM (Digitalis ARM64-only)".into());
        reasons.push("apklayer first: only open arm32 translation (Dynarmic)".into());
        return Recommendation { order: vec!["apklayer"], reasons, warnings };
    }

    // Needs newer Android than droiduin targets (API 35 / Android 15).
    // No full-Android engine remains: apklayer is the only try, honestly
    // labelled as not guaranteed.
    if let Some(min) = f.min_sdk {
        if min > 35 {
            reasons.push(format!(
                "needs API {min} (newer than droiduin's Android 15 / API 35 target)"));
            warnings.push(NO_LIGHT_ENGINE_LABEL.into());
            return Recommendation { order: vec!["apklayer"], reasons, warnings };
        }
    }

    if f.pure_dex() {
        reasons.push("pure Java/Kotlin (no native libs): lightest engine first".into());
    } else if f.has_abi("x86_64") || f.has_abi("x86") {
        reasons.push("has x86 native libs: runs native on droiduin, no translation".into());
    } else if f.has_abi("arm64-v8a") {
        reasons.push("arm64-v8a only: droiduin via Digitalis bridge (~4 MB) first".into());
    }
    reasons.push("droiduin default; fallback apklayer on crash/missing API".into());
    Recommendation { order: vec!["droiduin", "apklayer"], reasons, warnings }
}

pub fn label(engine: &str) -> &'static str {
    match engine {
        "droiduin" => DROIDUIN_LABEL,
        _ => APPLAYER_LABEL,
    }
}

pub fn recommend_lines(path: &str, f: &ApkFacts, r: &Recommendation) -> Vec<String> {
    let mut out = vec![format!("engine recommend: {path}")];
    out.push(format!(
        "  package: {}  min API: {}  target API: {}  dex: {}",
        f.package.as_deref().unwrap_or("unknown"),
        f.min_sdk.map(|n| n.to_string()).unwrap_or_else(|| "?".into()),
        f.target_sdk.map(|n| n.to_string()).unwrap_or_else(|| "?".into()),
        f.dex_count));
    out.push(format!(
        "  native ABIs: {}",
        if f.abis.is_empty() { "none (pure Java/Kotlin)".into() } else { f.abis.join(", ") }));
    for (i, e) in r.order.iter().enumerate() {
        out.push(format!("  {}. {}", i + 1, label(e)));
    }
    for why in &r.reasons {
        out.push(format!("  why: {why}"));
    }
    for w in &r.warnings {
        out.push(format!("  WARNING: {w}"));
    }
    out.push("  RAM budget: 2 GB hard cap default; auto-fallback is labelled, never silent".into());
    out
}

// ---------- per-game engine memory (package = engine) ----------

pub fn memory_path() -> PathBuf {
    crate::config_dir().join("engine-memory.conf")
}

pub fn parse_memory(text: &str) -> BTreeMap<String, String> {
    let mut m = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((pkg, eng)) = line.split_once('=') {
            let (pkg, eng) = (pkg.trim(), eng.trim());
            if crate::valid_package(pkg)
                && matches!(eng, "droiduin" | "apklayer")
            {
                m.insert(pkg.to_string(), eng.to_string());
            }
        }
    }
    m
}

pub fn serialize_memory(m: &BTreeMap<String, String>) -> String {
    let mut s = String::from("# RustDroid per-game engine memory (Q10)\n");
    for (pkg, eng) in m {
        s.push_str(&format!("{pkg}={eng}\n"));
    }
    s
}

pub fn load_memory() -> BTreeMap<String, String> {
    std::fs::read_to_string(memory_path())
        .map(|t| parse_memory(&t))
        .unwrap_or_default()
}

/// Remembered engine wins over the recommendation (user/fallback proven).
pub fn apply_memory(r: &Recommendation, remembered: Option<&str>) -> Vec<&'static str> {
    match remembered {
        Some(e) => {
            let first: &'static str = match e {
                "apklayer" => "apklayer",
                _ => "droiduin",
            };
            let mut order = vec![first];
            for e in &r.order {
                if *e != first {
                    order.push(e);
                }
            }
            order
        }
        None => r.order.clone(),
    }
}


/// Try-order for launching an already-installed package: remembered
/// engine first (proven winner), else droiduin -> apklayer. An explicit
/// user choice pins that engine only when `pin` is set by the caller.
pub fn launch_order(remembered: Option<&str>) -> Vec<&'static str> {
    match remembered {
        Some("apklayer") => vec!["apklayer", "droiduin"],
        _ => vec!["droiduin", "apklayer"],
    }
}

/// GUI try-order: an explicit segment click (`pinned`) wins first;
/// otherwise the remembered winner for this game goes first; otherwise
/// the selected engine. The other engine is always the labelled
/// one-step fallback — never silent, never more than two tries.
pub fn gui_launch_order(selected_idx: usize, pinned: bool,
                        remembered: Option<&str>) -> Vec<&'static str> {
    if pinned {
        return if selected_idx == 1 {
            vec!["apklayer", "droiduin"]
        } else {
            vec!["droiduin", "apklayer"]
        };
    }
    match remembered {
        Some("apklayer") => vec!["apklayer", "droiduin"],
        Some("droiduin") => vec!["droiduin", "apklayer"],
        _ if selected_idx == 1 => vec!["apklayer", "droiduin"],
        _ => vec!["droiduin", "apklayer"],
    }
}

/// Persist the winning engine for a package (atomic-ish: write temp in
/// same dir, rename). Invalid package/engine refused, nothing written.
pub fn remember_engine(pkg: &str, engine: &str) -> Result<(), String> {
    if !crate::valid_package(pkg) {
        return Err(format!("invalid package '{pkg}'"));
    }
    if !matches!(engine, "droiduin" | "apklayer") {
        return Err(format!("unknown engine '{engine}'"));
    }
    let mut m = load_memory();
    m.insert(pkg.to_string(), engine.to_string());
    let path = memory_path();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("conf.tmp");
    std::fs::write(&tmp, serialize_memory(&m)).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(abis: &[&str]) -> ApkFacts {
        ApkFacts {
            abis: abis.iter().map(|s| s.to_string()).collect(),
            dex_count: 1,
            ..Default::default()
        }
    }

    #[test]
    fn pure_dex_and_x86_go_droiduin_first() {
        assert_eq!(recommend(&facts(&[])).order[0], "droiduin");
        assert_eq!(recommend(&facts(&["x86_64"])).order,
                   vec!["droiduin", "apklayer"]);
    }

    #[test]
    fn arm64_goes_droiduin_first_via_digitalis() {
        let r = recommend(&facts(&["arm64-v8a"]));
        assert_eq!(r.order[0], "droiduin");
        assert!(r.reasons.iter().any(|s| s.contains("Digitalis")));
    }

    #[test]
    fn arm32_only_skips_droiduin() {
        let r = recommend(&facts(&["armeabi-v7a"]));
        assert_eq!(r.order, vec!["apklayer"]);
    }

    #[test]
    fn newer_than_api35_apklayer_try_no_light_engine() {
        let mut f = facts(&["arm64-v8a"]);
        f.min_sdk = Some(36);
        let r = recommend(&f);
        assert_eq!(r.order, vec!["apklayer"]);
        assert!(r.warnings.iter().any(|w| w.contains("no light engine guaranteed")));
    }

    #[test]
    fn roblox_and_unity_warn() {
        let mut f = facts(&["arm64-v8a"]);
        f.package = Some("com.roblox.client".into());
        f.native_libs = vec!["libunity.so".into()];
        let r = recommend(&f);
        assert_eq!(r.warnings.len(), 2);
    }

    #[test]
    fn memory_roundtrip_and_override() {
        let text = "# c\ncom.example.game=apklayer\nbad line\ncom.x.y=bogus\n";
        let m = parse_memory(text);
        assert_eq!(m.len(), 1);
        assert_eq!(parse_memory(&serialize_memory(&m)), m);
        let r = recommend(&facts(&[]));
        assert_eq!(apply_memory(&r, Some("apklayer"))[0], "apklayer");
        assert_eq!(apply_memory(&r, None), r.order);
    }

    #[test]
    fn launch_order_remembered_first() {
        assert_eq!(launch_order(None), vec!["droiduin", "apklayer"]);
        assert_eq!(launch_order(Some("apklayer")), vec!["apklayer", "droiduin"]);
        assert_eq!(launch_order(Some("droiduin")), vec!["droiduin", "apklayer"]);
        assert_eq!(launch_order(Some("bogus")), vec!["droiduin", "apklayer"]);
    }

    #[test]
    fn gui_launch_order_pin_beats_memory() {
        // No memory: selected engine first, other is fallback.
        assert_eq!(gui_launch_order(0, false, None),
                   vec!["droiduin", "apklayer"]);
        assert_eq!(gui_launch_order(1, false, None),
                   vec!["apklayer", "droiduin"]);
        // Remembered winner first when user has not pinned a choice.
        assert_eq!(gui_launch_order(0, false, Some("apklayer")),
                   vec!["apklayer", "droiduin"]);
        assert_eq!(gui_launch_order(1, false, Some("droiduin")),
                   vec!["droiduin", "apklayer"]);
        // Explicit click beats memory, both ways.
        assert_eq!(gui_launch_order(0, true, Some("apklayer")),
                   vec!["droiduin", "apklayer"]);
        assert_eq!(gui_launch_order(1, true, Some("droiduin")),
                   vec!["apklayer", "droiduin"]);
        // Bogus memory ignored.
        assert_eq!(gui_launch_order(0, false, Some("bogus")),
                   vec!["droiduin", "apklayer"]);
    }

    #[test]
    fn remember_engine_validates() {
        assert!(remember_engine("not a package", "droiduin").is_err());
        assert!(remember_engine("com.example.game", "bogus").is_err());
    }
}

/// Seek-only analysis of an APK on disk (never loads the whole file).
pub fn analyze_apk_file(path: &std::path::Path) -> Result<ApkFacts, String> {
    let entries = zip_entries_file(path)?;
    if !entries.iter().any(|e| e.name == "AndroidManifest.xml") {
        return Err("not a single APK (no AndroidManifest.xml) — bundles: extract base APK first".into());
    }
    let mut f = ApkFacts::default();
    if let Some(m) = manifest_of_apk_file(path) {
        f.package = m.package; f.min_sdk = m.min_sdk; f.target_sdk = m.target_sdk;
    }
    for e in &entries {
        if e.name.ends_with(".dex") && !e.name.contains('/') { f.dex_count += 1; }
        if let Some(rest) = e.name.strip_prefix("lib/") {
            let mut parts = rest.splitn(2, '/');
            if let (Some(abi), Some(lib)) = (parts.next(), parts.next()) {
                if !abi.is_empty() && !f.abis.iter().any(|a| a == abi) { f.abis.push(abi.to_string()); }
                if !lib.is_empty() && !f.native_libs.iter().any(|l| l == lib) {
                    f.native_libs.push(lib.to_string());
                }
            }
        }
    }
    Ok(f)
}
