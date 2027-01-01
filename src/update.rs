//! Auto-updater: check a release manifest, download the .deb with a
//! loading bar, SHA-256 verify, install in place (pkexec apt), prompt
//! restart. Pure Rust std-only, 0 crates; HTTPS via system curl/wget
//! (no TLS stack bundled). Manifest formats:
//!  1. Simple: {"version":"0.7.13","deb_url":"https://.../rustdroid_0.7.13_amd64.deb","sha256":"<hex>","notes":"..."}
//!  2. GitHub Releases API latest: tag_name + assets[] (.deb asset,
//!     browser_download_url, optional digest "sha256:<hex>").
//! Default source is the raw update.json manifest in the public
//! Rustys90/RustDroid repo (not the GitHub Releases API, whose
//! unauthenticated 60/hour/IP rate limit can block update checks).
//! The manifest points at the release .deb + its SHA-256. Override
//! any time: RUSTDROID_UPDATE_URL env or url= in
//! ~/.config/rustdroid/update.conf. A saved config still holding the
//! old API default is migrated to the raw manifest automatically.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

pub const DEFAULT_MANIFEST_URL: &str =
    "https://raw.githubusercontent.com/Rustys90/RustDroid/main/update.json";
/// Pre-0.7.16 default; migrated on load, never used as a source again
/// unless explicitly passed via env/--manifest.
const OLD_API_MANIFEST_URL: &str =
    "https://api.github.com/repos/Rustys90/RustDroid/releases/latest";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Debug, PartialEq)]
pub struct Manifest {
    pub version: String,
    pub deb_url: String,
    pub sha256: Option<String>,
    pub notes: String,
}

#[derive(Clone, Debug)]
pub struct UpdateConfig {
    pub url: String,
    pub auto_check: bool,
}

pub fn config_path() -> PathBuf { crate::config_dir().join("update.conf") }

pub fn load_config() -> UpdateConfig {
    let mut cfg = UpdateConfig { url: DEFAULT_MANIFEST_URL.into(), auto_check: true };
    if let Ok(text) = std::fs::read_to_string(config_path()) {
        for line in text.lines() {
            if let Some((k, v)) = line.split_once('=') {
                match k.trim() {
                    // Migrate a saved old-API default to the raw manifest;
                    // any other saved URL is a real user override, kept.
                    "url" if !v.trim().is_empty() && v.trim() != OLD_API_MANIFEST_URL =>
                        cfg.url = v.trim().into(),
                    "auto_check" => cfg.auto_check = matches!(v.trim(), "1" | "true" | "on" | "yes"),
                    _ => {}
                }
            }
        }
    }
    if let Ok(u) = std::env::var("RUSTDROID_UPDATE_URL") {
        if !u.trim().is_empty() { cfg.url = u.trim().into(); }
    }
    cfg
}

pub fn save_config(cfg: &UpdateConfig) -> Result<(), String> {
    let dir = crate::config_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    std::fs::write(config_path(), format!(
        "url={}\nauto_check={}\n", cfg.url, if cfg.auto_check { 1 } else { 0 }))
        .map_err(|e| e.to_string())
}

pub fn parse_version(v: &str) -> Vec<u64> {
    v.trim().trim_start_matches('v').split(|c: char| c == '.' || c == '-' || c == '+')
        .map(|p| p.chars().take_while(|c| c.is_ascii_digit()).collect::<String>()
            .parse().unwrap_or(0)).collect()
}

/// true if `candidate` is newer than `current`.
pub fn is_newer(candidate: &str, current: &str) -> bool {
    let (a, b) = (parse_version(candidate), parse_version(current));
    for i in 0..a.len().max(b.len()) {
        let (x, y) = (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0));
        if x != y { return x > y; }
    }
    false
}

fn json_str(text: &str, key: &str) -> Option<String> {
    let pat = format!("\"{key}\"");
    let mut from = 0;
    while let Some(pos) = text[from..].find(&pat) {
        let rest = &text[from + pos + pat.len()..];
        if let Some(rest) = rest.trim_start().strip_prefix(':') {
            let rest = rest.trim_start();
            if let Some(rest) = rest.strip_prefix('"') {
                let mut out = String::new();
                let mut chars = rest.chars();
                while let Some(c) = chars.next() {
                    match c {
                        '"' => return Some(out),
                        '\\' => match chars.next() {
                            Some('n') => out.push('\n'),
                            Some('t') => out.push('\t'),
                            Some(other) => out.push(other),
                            None => break,
                        },
                        c => out.push(c),
                    }
                }
                return None;
            }
        }
        from += pos + pat.len();
    }
    None
}

/// Parse simple manifest or GitHub Releases API JSON.
pub fn parse_manifest(text: &str) -> Result<Manifest, String> {
    if let (Some(version), Some(url)) = (json_str(text, "version"),
        json_str(text, "deb_url").or_else(|| json_str(text, "url"))) {
        if url.ends_with(".deb") || url.contains(".deb") {
            return Ok(Manifest { version: version.trim_start_matches('v').into(),
                deb_url: url,
                sha256: json_str(text, "sha256").map(|s| s.to_lowercase()),
                notes: json_str(text, "notes").unwrap_or_default() });
        }
    }
    // GitHub: tag_name + first .deb asset.
    let version = json_str(text, "tag_name")
        .ok_or("update manifest has no version/tag_name")?;
    let mut search = text;
    loop {
        let url = json_str(search, "browser_download_url")
            .ok_or("release has no .deb asset to download")?;
        if url.contains(".deb") {
            // digest for this asset appears near it in the JSON.
            let sha = json_str(search, "digest")
                .and_then(|d| d.strip_prefix("sha256:").map(|s| s.to_lowercase()));
            return Ok(Manifest { version: version.trim_start_matches('v').into(),
                deb_url: url, sha256: sha,
                notes: json_str(text, "name").unwrap_or_default() });
        }
        let pos = search.find("browser_download_url").unwrap_or(0) + 20;
        if pos >= search.len() { return Err("release has no .deb asset".into()); }
        search = &search[pos..];
    }
}

fn fetch_text(url: &str, progress: crate::jobs::Progress,
              cancel: &AtomicBool) -> Result<String, String> {
    let dir = crate::config_dir().join("updates");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let dest = dir.join("manifest.json");
    crate::jobs::download(url, &dest, "update info", progress, cancel)
        .map_err(|e| format!("could not reach the update server: {e}"))?;
    std::fs::read_to_string(&dest)
        .map_err(|e| format!("could not read update info: {e}"))
}

/// Check only. Ok(Some) = newer available, Ok(None) = up to date.
pub fn check(url: &str, progress: crate::jobs::Progress,
             cancel: &AtomicBool) -> Result<Option<Manifest>, String> {
    progress("Checking for updates", Some(10.0));
    let text = fetch_text(url, progress, cancel)?;
    let m = parse_manifest(&text).map_err(|e| {
        let lower = text.to_lowercase();
        if lower.contains("rate limit") {
            "GitHub rate limit hit - wait a few minutes, then press Retry update check".to_string()
        } else {
            format!("bad update info from server ({e}) - press Retry update check")
        }
    })?;
    progress("Checking for updates", Some(100.0));
    if is_newer(&m.version, CURRENT_VERSION) { Ok(Some(m)) } else { Ok(None) }
}

/// Download + verify + install in place. Returns restart prompt.
/// Rollback: on any failure nothing is installed; the verified .deb
/// is kept and the manual command is shown. apt keeps the old package
/// until the new one installs successfully.
pub fn apply(m: &Manifest, progress: crate::jobs::Progress,
             cancel: &AtomicBool) -> Result<String, String> {
    let dir = crate::config_dir().join("updates");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let deb = dir.join(format!("rustdroid_{}_amd64.deb", m.version));
    crate::jobs::download(&m.deb_url, &deb,
        &format!("RustDroid {} update", m.version), progress, cancel)?;
    progress("Verifying SHA-256", Some(85.0));
    match &m.sha256 {
        Some(expected) => {
            let actual = crate::install::sha256_file(&deb)?;
            if &actual != expected {
                let _ = std::fs::remove_file(&deb);
                return Err("SHA-256 mismatch - update deleted, nothing installed. \
                            Try Check for Updates again.".into());
            }
        }
        None => return Err(format!(
            "update has no SHA-256 in its manifest - refusing to install unverified. \
             File kept at {} if you want to check it yourself.", deb.display())),
    }
    if cancel.load(std::sync::atomic::Ordering::SeqCst) {
        return Err(format!("cancelled before install - verified update kept at {}",
            deb.display()));
    }
    progress("Installing update - approve the system password prompt", None);
    if !crate::in_path("pkexec") {
        return Err(format!("update downloaded + verified. No pkexec for the password \
            prompt - install in place yourself: sudo apt install {}", deb.display()));
    }
    crate::jobs::run_cancellable(&["pkexec".into(), "apt-get".into(), "install".into(),
        "-y".into(), deb.to_string_lossy().into_owned()], cancel)
        .map_err(|e| format!("update install did not finish: {e}. Nothing was \
            uninstalled; old version still works. Manual: sudo apt install {}",
            deb.display()))?;
    progress("Update installed", Some(100.0));
    Ok(format!("Updated to {} in place - restart RustDroid to use it \
                (close and reopen; no uninstall needed)", m.version))
}

pub fn status_lines() -> Vec<String> {
    let cfg = load_config();
    vec![
        format!("RustDroid {CURRENT_VERSION}"),
        format!("Update source: {}", cfg.url),
        format!("Auto-check on start: {}", if cfg.auto_check { "ON" } else { "OFF" }),
        "Check: rustdroid update check   Install: rustdroid update apply".into(),
    ]
}

pub fn deb_filename(m: &Manifest) -> String {
    Path::new(&m.deb_url).file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| format!("rustdroid_{}_amd64.deb", m.version))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_compare() {
        assert!(is_newer("0.7.13", "0.7.12"));
        assert!(is_newer("v1.0.0", "0.9.9"));
        assert!(!is_newer("0.7.12", "0.7.12"));
        assert!(!is_newer("0.7.11", "0.7.12"));
    }

    #[test]
    fn parse_simple_manifest() {
        let m = parse_manifest(r#"{"version":"0.7.13","deb_url":"https://x/rustdroid_0.7.13_amd64.deb","sha256":"ABC123","notes":"hi"}"#).unwrap();
        assert_eq!(m.version, "0.7.13");
        assert_eq!(m.sha256.as_deref(), Some("abc123"));
    }

    #[test]
    fn parse_github_release() {
        let m = parse_manifest(r#"{"tag_name":"v0.8.0","name":"RustDroid 0.8.0","assets":[{"name":"notes.txt","browser_download_url":"https://x/notes.txt"},{"name":"rustdroid_0.8.0_amd64.deb","digest":"sha256:DEADBEEF","browser_download_url":"https://x/rustdroid_0.8.0_amd64.deb"}]}"#).unwrap();
        assert_eq!(m.version, "0.8.0");
        assert!(m.deb_url.ends_with(".deb"));
    }

    #[test]
    fn fake_manifest_file_check() {
        // Fake server = file:// manifest via curl, like the real route.
        let dir = std::env::temp_dir().join(format!("rd-upd-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let manifest = dir.join("manifest.json");
        std::fs::write(&manifest, r#"{"version":"99.0.0","deb_url":"https://x/rustdroid_99.0.0_amd64.deb","sha256":"00"}"#).unwrap();
        std::env::set_var("RUSTDROID_HOME", &dir);
        let cancel = AtomicBool::new(false);
        let mut progress = |_: &str, _: Option<f32>| {};
        let found = check(&format!("file://{}", manifest.display()),
            &mut progress, &cancel).unwrap();
        assert_eq!(found.unwrap().version, "99.0.0");
        // No-update outcome is a plain Ok(None), not silence.
        std::fs::write(&manifest, format!(
            r#"{{"version":"{}","deb_url":"https://x/rustdroid_{}_amd64.deb","sha256":"00"}}"#,
            CURRENT_VERSION, CURRENT_VERSION)).unwrap();
        assert!(check(&format!("file://{}", manifest.display()),
            &mut progress, &cancel).unwrap().is_none());
        // Rate-limit body is named plainly, with Retry guidance.
        std::fs::write(&manifest,
            r#"{"message":"API rate limit exceeded for 1.2.3.4."}"#).unwrap();
        let err = check(&format!("file://{}", manifest.display()),
            &mut progress, &cancel).unwrap_err();
        assert!(err.contains("rate limit") && err.contains("Retry"), "{err}");
        // Missing/unreachable source is a plain error, never swallowed.
        let err = check("file:///definitely/missing-rustdroid-manifest.json",
            &mut progress, &cancel).unwrap_err();
        assert!(err.contains("could not reach"), "{err}");
        // Config roundtrip.
        let cfg = UpdateConfig { url: "https://example/m.json".into(), auto_check: false };
        save_config(&cfg).unwrap();
        let loaded = load_config();
        assert!(!loaded.auto_check);
        // Default source is the raw manifest, never the rate-limited API.
        assert_eq!(DEFAULT_MANIFEST_URL,
            "https://raw.githubusercontent.com/Rustys90/RustDroid/main/update.json");
        // A saved old-API default migrates to the raw manifest.
        std::env::remove_var("RUSTDROID_UPDATE_URL");
        std::fs::write(config_path(),
            format!("url={OLD_API_MANIFEST_URL}\nauto_check=1\n")).unwrap();
        assert_eq!(load_config().url, DEFAULT_MANIFEST_URL);
        std::env::remove_var("RUSTDROID_HOME");
    }
}
