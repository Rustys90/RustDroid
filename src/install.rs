//! Custom game file install, phone-style sideload: .apk, split bundles
//! (.apks/.xapk/.apkm), and .obb expansion files. Light engines only:
/// droiduin installs .apk/.apkm/.apks/.xapk directly; .obb has no
/// light-engine route yet and is refused honestly.

use crate::axml::{android_name, parse_manifest, ManifestInfo};
use crate::zipx::{zip_entries, zip_entries_file, zip_extract, zip_extract_file};

/// Manifest info from raw APK bytes (AndroidManifest.xml entry).
pub fn manifest_of_apk(data: &[u8]) -> Option<ManifestInfo> {
    let entries = zip_entries(data).ok()?;
    let e = entries.iter().find(|e| e.name == "AndroidManifest.xml")?;
    let bytes = zip_extract(data, e).ok()?;
    parse_manifest(&bytes).ok()
}

/// Manifest info from an APK on disk (seek-only, entry capped).
pub fn manifest_of_apk_file(path: &Path) -> Option<ManifestInfo> {
    let entries = zip_entries_file(path).ok()?;
    let e = entries.iter().find(|e| e.name == "AndroidManifest.xml")?;
    let bytes = zip_extract_file(path, e, 16 * 1024 * 1024).ok()?;
    parse_manifest(&bytes).ok()
}

/// Freshness notes for a game vs droiduin's Android 15 / API 35 target.
pub fn sdk_notes(info: &ManifestInfo, container_sdk: Option<u32>) -> Vec<String> {
    let mut notes = Vec::new();
    if let (Some(min), Some(target)) = (info.min_sdk, info.target_sdk) {
        notes.push(format!(
            "game needs {} (API {min}) or newer, targets {} (API {target})",
            android_name(min), android_name(target)));
    } else if let Some(min) = info.min_sdk {
        notes.push(format!("game needs {} (API {min}) or newer", android_name(min)));
    }
    if let Some(min) = info.min_sdk {
        let engine_api = container_sdk.unwrap_or(35);
        if min > engine_api {
            notes.push(format!(
                "WARNING: game needs {} (API {min}) but droiduin targets Android 15 (API 35) — \
                 no light engine guaranteed; try apklayer (rustdroid engine recommend)",
                android_name(min)));
        }
    }
    notes
}
use crate::{abi_warning, abis_from_entry_names, apk_abis_from_bytes, config_dir, valid_package};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallKind {
    Apk,
    Bundle, // .apks / .xapk / .apkm
    Obb,
}

/// Sniff zip contents, never trust the extension alone (bug: a
/// universal APK served as .xapk broke adb install in the GH test).
/// Root AndroidManifest.xml + no nested .apk entries = single APK.
/// Nested .apk entries = split bundle, whatever the extension says.
pub fn sniff_kind(data: &[u8], ext_kind: Option<InstallKind>) -> Option<InstallKind> {
    if ext_kind == Some(InstallKind::Obb) { return ext_kind; }
    let entries = zip_entries(data).ok()?;
    let has_manifest = entries.iter().any(|e| e.name == "AndroidManifest.xml");
    let nested_apks = entries.iter().filter(|e| e.name.to_ascii_lowercase().ends_with(".apk")).count();
    if nested_apks > 0 { return Some(InstallKind::Bundle); }
    if has_manifest { return Some(InstallKind::Apk); }
    ext_kind
}

/// SHA-256 (std-only, incremental: hashing a 663 MB download or a
/// multi-GB game file must never load it whole into RAM).
pub struct Sha256 {
    h: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total: u64,
}
const SHA_K: [u32; 64] = [
    0x428a2f98,0x71374491,0xb5c0fbcf,0xe9b5dba5,0x3956c25b,0x59f111f1,0x923f82a4,0xab1c5ed5,
    0xd807aa98,0x12835b01,0x243185be,0x550c7dc3,0x72be5d74,0x80deb1fe,0x9bdc06a7,0xc19bf174,
    0xe49b69c1,0xefbe4786,0x0fc19dc6,0x240ca1cc,0x2de92c6f,0x4a7484aa,0x5cb0a9dc,0x76f988da,
    0x983e5152,0xa831c66d,0xb00327c8,0xbf597fc7,0xc6e00bf3,0xd5a79147,0x06ca6351,0x14292967,
    0x27b70a85,0x2e1b2138,0x4d2c6dfc,0x53380d13,0x650a7354,0x766a0abb,0x81c2c92e,0x92722c85,
    0xa2bfe8a1,0xa81a664b,0xc24b8b70,0xc76c51a3,0xd192e819,0xd6990624,0xf40e3585,0x106aa070,
    0x19a4c116,0x1e376c08,0x2748774c,0x34b0bcb5,0x391c0cb3,0x4ed8aa4a,0x5b9cca4f,0x682e6ff3,
    0x748f82ee,0x78a5636f,0x84c87814,0x8cc70208,0x90befffa,0xa4506ceb,0xbef9a3f7,0xc67178f2];
impl Sha256 {
    pub fn new() -> Self {
        Sha256 { h: [0x6a09e667,0xbb67ae85,0x3c6ef372,0xa54ff53a,
                     0x510e527f,0x9b05688c,0x1f83d9ab,0x5be0cd19],
                 buf: [0; 64], buf_len: 0, total: 0 }
    }
    fn block(&mut self, chunk: &[u8]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([chunk[i*4], chunk[i*4+1], chunk[i*4+2], chunk[i*4+3]]);
        }
        for i in 16..64 {
            let s0 = w[i-15].rotate_right(7) ^ w[i-15].rotate_right(18) ^ (w[i-15] >> 3);
            let s1 = w[i-2].rotate_right(17) ^ w[i-2].rotate_right(19) ^ (w[i-2] >> 10);
            w[i] = w[i-16].wrapping_add(s0).wrapping_add(w[i-7]).wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (self.h[0], self.h[1], self.h[2], self.h[3],
             self.h[4], self.h[5], self.h[6], self.h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(SHA_K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g; g = f; f = e; e = d.wrapping_add(t1);
            d = c; c = b; b = a; a = t1.wrapping_add(t2);
        }
        for (i, v) in [a, b, c, d, e, f, g, hh].iter().enumerate() {
            self.h[i] = self.h[i].wrapping_add(*v);
        }
    }
    pub fn update(&mut self, mut data: &[u8]) {
        self.total = self.total.wrapping_add(data.len() as u64);
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                self.block(&block);
                self.buf_len = 0;
            }
        }
        while data.len() >= 64 {
            self.block(&data[..64]);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }
    pub fn finalize_hex(mut self) -> String {
        let bitlen = self.total.wrapping_mul(8);
        self.update(&[0x80]);
        while self.buf_len != 56 { self.update(&[0]); }
        // Append length without counting it in total (update() already ran;
        // feed the 8 length bytes through the block buffer directly).
        self.buf[56..64].copy_from_slice(&bitlen.to_be_bytes());
        let block = self.buf;
        self.block(&block);
        self.h.iter().map(|v| format!("{v:08x}")).collect()
    }
}
impl Default for Sha256 { fn default() -> Self { Self::new() } }

pub fn sha256_hex(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    h.finalize_hex()
}

/// Streaming file hash: 64 KiB chunks, constant RAM.
pub fn sha256_file(path: &Path) -> Result<String, String> {
    use std::io::Read;
    let mut f = fs::File::open(path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let mut h = Sha256::new();
    let mut chunk = [0u8; 65536];
    loop {
        let n = f.read(&mut chunk)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        if n == 0 { break; }
        h.update(&chunk[..n]);
    }
    Ok(h.finalize_hex())
}

pub fn install_kind(path: &str) -> Option<InstallKind> {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".apk") {
        Some(InstallKind::Apk)
    } else if lower.ends_with(".apks") || lower.ends_with(".xapk") || lower.ends_with(".apkm") {
        Some(InstallKind::Bundle)
    } else if lower.ends_with(".obb") {
        Some(InstallKind::Obb)
    } else {
        None
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BundleInfo {
    pub splits: Vec<String>,      // entry names of .apk files, base first
    pub obbs: Vec<String>,        // entry names of .obb files
    pub package: Option<String>,  // from manifest.json/info.json/obb name
    pub abis: Vec<String>,        // union across splits
    pub has_base: bool,
}

/// Parse `main.<version>.<package>.obb` / `patch.<version>.<package>.obb`.
pub fn obb_package(filename: &str) -> Option<String> {
    let base = Path::new(filename).file_name()?.to_string_lossy().to_string();
    let stem = base.strip_suffix(".obb")?;
    let mut parts = stem.splitn(3, '.');
    let kind = parts.next()?;
    if kind != "main" && kind != "patch" {
        return None;
    }
    let _version = parts.next()?;
    let pkg = parts.next()?;
    if valid_package(pkg) {
        Some(pkg.to_string())
    } else {
        None
    }
}

/// Extract "package_name" / "packageName" / "package" from bundle JSON
/// (xapk manifest.json, apkm info.json) without a JSON crate.
pub fn package_from_json(text: &str) -> Option<String> {
    for key in ["\"package_name\"", "\"packageName\"", "\"package\""] {
        if let Some(pos) = text.find(key) {
            let rest = &text[pos + key.len()..];
            if let Some(colon) = rest.find(':') {
                let rest = rest[colon + 1..].trim_start();
                if let Some(stripped) = rest.strip_prefix('"') {
                    if let Some(end) = stripped.find('"') {
                        let pkg = &stripped[..end];
                        if valid_package(pkg) {
                            return Some(pkg.to_string());
                        }
                    }
                }
            }
        }
    }
    None
}

fn is_base_apk(name: &str) -> bool {
    let base = Path::new(name).file_name().map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    base == "base.apk" || base == "base-master.apk"
        || (!base.starts_with("split") && !base.starts_with("config."))
}

/// Inspect a bundle's bytes: splits, obbs, package, ABI union.
pub fn inspect_bundle(data: &[u8]) -> Result<BundleInfo, String> {
    let entries = zip_entries(data)?;
    let mut splits: Vec<String> = Vec::new();
    let mut obbs: Vec<String> = Vec::new();
    let mut package: Option<String> = None;
    let mut abis: Vec<String> = Vec::new();
    for e in &entries {
        let lower = e.name.to_ascii_lowercase();
        if lower.ends_with(".apk") {
            splits.push(e.name.clone());
            // ABI union: read the split's own central directory.
            if let Ok(apk) = zip_extract(data, e) {
                if let Ok(found) = apk_abis_from_bytes(&apk) {
                    for a in found {
                        if !abis.contains(&a) {
                            abis.push(a);
                        }
                    }
                }
            }
        } else if lower.ends_with(".obb") {
            if package.is_none() {
                package = obb_package(&e.name);
            }
            obbs.push(e.name.clone());
        } else if lower.ends_with("manifest.json") || lower.ends_with("info.json") {
            if package.is_none() {
                if let Ok(bytes) = zip_extract(data, e) {
                    package = package_from_json(&String::from_utf8_lossy(&bytes));
                }
            }
        }
    }
    if splits.is_empty() {
        return Err("bundle contains no .apk files — not a game bundle?".into());
    }
    // Base first, then the rest sorted (install-multiple order is safe).
    splits.sort();
    splits.sort_by_key(|s| if is_base_apk(s) { 0 } else { 1 });
    let has_base = splits.iter().any(|s| is_base_apk(s));
    Ok(BundleInfo { splits, obbs, package, abis, has_base })
}

/// Seek-only bundle inspection (central directory + small JSON only;
/// split ABIs inferred from split names, never by loading splits).
pub fn inspect_bundle_file(path: &Path) -> Result<BundleInfo, String> {
    let entries = zip_entries_file(path)?;
    let mut splits = Vec::new();
    let mut obbs = Vec::new();
    let mut package: Option<String> = None;
    let mut abis: Vec<String> = Vec::new();
    for e in &entries {
        let lower = e.name.to_ascii_lowercase();
        if lower.ends_with(".apk") {
            splits.push(e.name.clone());
            for abi in ["arm64-v8a", "armeabi-v7a", "x86_64", "x86"] {
                let tag = abi.replace('-', "_");
                if lower.contains(&tag) && !abis.iter().any(|a| a == abi) {
                    abis.push(abi.to_string());
                }
            }
        } else if lower.ends_with(".obb") {
            if package.is_none() { package = obb_package(&e.name); }
            obbs.push(e.name.clone());
        } else if lower.ends_with("manifest.json") || lower.ends_with("info.json") {
            if package.is_none() {
                if let Ok(bytes) = zip_extract_file(path, e, 1024 * 1024) {
                    package = package_from_json(&String::from_utf8_lossy(&bytes));
                }
            }
        }
    }
    if splits.is_empty() {
        return Err("bundle contains no .apk files — not a game bundle?".into());
    }
    splits.sort();
    splits.sort_by_key(|s| if is_base_apk(s) { 0 } else { 1 });
    let has_base = splits.iter().any(|s| is_base_apk(s));
    Ok(BundleInfo { splits, obbs, package, abis, has_base })
}

#[derive(Clone, Debug)]
pub struct InstallPlan {
    pub kind: InstallKind,
    pub notes: Vec<String>,
    /// Exact commands to run (dry-run prints these).
    pub commands: Vec<Vec<String>>,
    /// Bundle: extract splits/obbs here before running commands.
    pub extract_dir: Option<PathBuf>,
    pub package: Option<String>,
    pub abis: Vec<String>,
}

fn stem_of(path: &str) -> String {
    Path::new(path).file_stem().map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "game".into())
        .chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect()
}

pub fn extract_dir_for(path: &str) -> PathBuf {
    // Suffix = short hash of the FULL path: two bundles with the same file
    // name in different folders (common in a batch install) must not share
    // one extract dir and overwrite each other's splits.
    let canon = fs::canonicalize(path).map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|_| path.to_string());
    let tag = &sha256_hex(canon.as_bytes())[..8];
    std::env::temp_dir().join(format!("rustdroid-install-{}-{tag}", stem_of(path)))
}

const BUNDLE_NOTE: &str = "bundle installs via droiduin directly (light default); \
if it fails, apklayer takes single .apk only — extract base APK first.";

/// Build the install plan for any supported file. Reads the file when it
/// exists (ABI/bundle inspection); in dry-run with a missing file it
/// still produces the command shape for .apk/.obb.
pub fn plan_install(path: &str, arm_translation: Option<&str>) -> Result<InstallPlan, String> {
    plan_install_sdk(path, arm_translation, None)
}

pub fn plan_install_sdk(
    path: &str,
    arm_translation: Option<&str>,
    container_sdk: Option<u32>,
) -> Result<InstallPlan, String> {
    let ext_kind = install_kind(path)
        .ok_or_else(|| format!("unsupported file type: {path} (use .apk, .apks, .xapk, .apkm or .obb)"))?;
    let mut notes = Vec::new();
    // Contents beat extension (universal APK named .xapk bug).
    let kind = if ext_kind != InstallKind::Obb && Path::new(path).is_file() {
        // Seek-only sniff: central directory names decide, file never
        // loaded whole (multi-GB games, 2 GB budget).
        match zip_entries_file(Path::new(path)) {
            Ok(entries) => {
                let has_manifest = entries.iter().any(|e| e.name == "AndroidManifest.xml");
                let nested = entries.iter()
                    .filter(|e| e.name.to_ascii_lowercase().ends_with(".apk")).count();
                let sniffed = if nested > 0 { InstallKind::Bundle }
                    else if has_manifest { InstallKind::Apk } else { ext_kind };
                if sniffed != ext_kind {
                    notes.push(format!(
                        "note: file extension says {:?} but contents are {:?} — installing by contents",
                        ext_kind, sniffed));
                }
                sniffed
            }
            Err(_) => ext_kind,
        }
    } else { ext_kind };
    match kind {
        InstallKind::Apk => {
            if Path::new(path).is_file() {
                let entries = zip_entries_file(Path::new(path))
                    .map_err(|e| format!("cannot read {path}: {e}"))?;
                let abis = abis_from_entry_names(entries.iter().map(|e| e.name.as_str()));
                notes.push(format!("APK native ABIs: {}",
                    if abis.is_empty() { "none (pure Java/Kotlin)".into() } else { abis.join(", ") }));
                if let Some(w) = abi_warning(&abis, arm_translation) {
                    notes.push(w);
                }
                if abis.iter().all(|a| a == "armeabi-v7a" || a == "x86") && !abis.is_empty() {
                    notes.push("note: 32-bit-only native libs — modern games are 64-bit; \
                                32-bit builds may be dropped by the publisher".into());
                }
                let size = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
                notes.push(format!("size {} bytes, sha256 {}", size,
                    sha256_file(Path::new(path))?));
                if let Some(info) = manifest_of_apk_file(Path::new(path)) {
                    if let Some(pkg) = &info.package {
                        notes.push(format!("package {pkg}"));
                    }
                    if !info.permissions.is_empty() {
                        notes.push(format!("permissions ({}): {}", info.permissions.len(),
                            info.permissions.join(", ")));
                    }
                    notes.extend(sdk_notes(&info, container_sdk));
                }
            }
            // Normalise: installers key off .apk extension; a universal
            // APK named .xapk must be copied to a .apk name first.
            let needs_rename = !path.to_ascii_lowercase().ends_with(".apk");
            let (commands, extract_dir) = if needs_rename {
                let dir = extract_dir_for(path);
                let dest = dir.join("game.apk").to_string_lossy().to_string();
                (vec![
                    vec!["mkdir".into(), "-p".into(), dir.to_string_lossy().to_string()],
                    vec!["cp".into(), path.into(), dest.clone()],
                    vec!["droiduin".into(), "install".into(), dest],
                ], Some(dir))
            } else {
                (crate::cmd_install(path), None)
            };
            let package = manifest_of_apk_file(Path::new(path))
                .and_then(|i| i.package);
            Ok(InstallPlan { kind, notes, commands, extract_dir, package, abis: if Path::new(path).is_file() { zip_entries_file(Path::new(path)).map(|e| abis_from_entry_names(e.iter().map(|x| x.name.as_str()))).unwrap_or_default() } else { Vec::new() } })
        }
        InstallKind::Bundle => {
            let info = inspect_bundle_file(Path::new(path))
                .map_err(|e| format!("cannot read bundle {path}: {e}"))?;
            if !info.has_base {
                return Err("bundle has no base APK (only config splits?) — incomplete download?".into());
            }
            notes.push(format!("bundle: {} split APK(s), {} OBB file(s){}",
                info.splits.len(), info.obbs.len(),
                info.package.as_ref().map(|p| format!(", package {p}")).unwrap_or_default()));
            notes.push(format!("split ABIs: {}",
                if info.abis.is_empty() { "none (pure Java/Kotlin)".into() } else { info.abis.join(", ") }));
            if let Some(w) = abi_warning(&info.abis, arm_translation) {
                notes.push(w);
            }
            notes.push(BUNDLE_NOTE.into());
            if !info.obbs.is_empty() {
                notes.push("OBB inside bundle: light engines may not place it — game may ask to download data on first launch".into());
            }
            Ok(InstallPlan {
                kind, notes,
                commands: crate::cmd_install(path),
                extract_dir: None, package: info.package, abis: info.abis.clone(),
            })
        }
        InstallKind::Obb => {
            let pkg = obb_package(path).unwrap_or_else(|| "unknown package".into());
            Err(format!(
                "OBB-only install has no light-engine route yet ({pkg}): install the game's APK/bundle via droiduin first; \
                 if the game still needs the OBB, it must download its data on first launch. No full Android in RustDroid."))
        }
    }
}

/// Extract bundle splits/obbs into the plan's extract dir (real install).
pub fn extract_bundle(path: &str, dir: &Path) -> Result<Vec<PathBuf>, String> {
    let entries = zip_entries_file(Path::new(path))
        .map_err(|e| format!("cannot read bundle {path}: {e}"))?;
    fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let mut written = Vec::new();
    for e in &entries {
        let lower = e.name.to_ascii_lowercase();
        if !(lower.ends_with(".apk") || lower.ends_with(".obb")) {
            continue;
        }
        // Flatten to basename: no path traversal from crafted bundles.
        let Some(base) = Path::new(&e.name).file_name() else { continue };
        let bytes = zip_extract_file(Path::new(path), e, 512 * 1024 * 1024)?;
        let dest = dir.join(base);
        fs::write(&dest, &bytes).map_err(|err| format!("cannot write {}: {err}", dest.display()))?;
        written.push(dest);
    }
    Ok(written)
}

// ---------- recent installs (GUI list, persisted) ----------

pub fn recent_installs_path() -> PathBuf {
    config_dir().join("recent-installs.txt")
}

pub fn load_recent_installs() -> Vec<String> {
    fs::read_to_string(recent_installs_path())
        .map(|t| t.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect())
        .unwrap_or_default()
}

/// Max files in one batch install (guards an accidental huge glob).
pub const MAX_BATCH: usize = 32;

/// Normalise raw `install` args into a batch file list: drops --dry-run,
/// rejects unknown flags, removes exact duplicates (order kept), caps size.
pub fn batch_files(args: &[String]) -> Result<Vec<String>, String> {
    let mut files: Vec<String> = Vec::new();
    for a in args {
        if a == "--dry-run" { continue; }
        if a.starts_with("--") {
            return Err(format!("unknown install option: {a} (only --dry-run)"));
        }
        if !files.contains(a) { files.push(a.clone()); }
    }
    if files.is_empty() {
        return Err("usage: rustdroid install <game.apk|.apks|.xapk|.apkm|.obb> [more files...] [--dry-run]".into());
    }
    if files.len() > MAX_BATCH {
        return Err(format!("too many files: {} (max {MAX_BATCH} per batch; split it up)", files.len()));
    }
    Ok(files)
}

/// Plan a whole batch BEFORE installing anything (all-or-nothing
/// preflight): every file is kind-checked and planned first, so one bad
/// file in a batch never leaves a half-installed set behind. On failure
/// returns every file's error, not just the first.
pub fn plan_batch(
    files: &[String],
    arm_translation: Option<&str>,
    container_sdk: Option<u32>,
) -> Result<Vec<InstallPlan>, Vec<String>> {
    let mut plans = Vec::with_capacity(files.len());
    let mut errors = Vec::new();
    for f in files {
        match plan_install_sdk(f, arm_translation, container_sdk) {
            Ok(plan) => plans.push(plan),
            Err(e) => errors.push(format!("{f}: {e}")),
        }
    }
    if errors.is_empty() { Ok(plans) } else { Err(errors) }
}

pub fn record_recent_install(path: &str) {
    let mut list = load_recent_installs();
    list.retain(|p| p != path);
    list.insert(0, path.to_string());
    list.truncate(8);
    let file = recent_installs_path();
    if let Some(dir) = file.parent() {
        let _ = fs::create_dir_all(dir);
    }
    let _ = fs::write(&file, list.join("\n") + "\n");
}

/// File-picker command for the GUI (BlueStacks-style Browse button).
/// Returns argv for the first picker found, None if none installed.
pub fn file_picker_command() -> Option<Vec<String>> {
    for (bin, args) in [
        ("zenity", vec!["--file-selection", "--title=Choose game file",
                        "--file-filter=Games | *.apk *.apks *.xapk *.apkm *.obb"]),
        ("kdialog", vec!["--getopenfilename", ".", "*.apk *.apks *.xapk *.apkm *.obb"]),
        ("yad", vec!["--file", "--title=Choose game file"]),
    ] {
        let found = std::env::var_os("PATH")
            .map(|p| std::env::split_paths(&p).any(|d| d.join(bin).is_file()))
            .unwrap_or(false);
        if found {
            let mut argv = vec![bin.to_string()];
            argv.extend(args.iter().map(|s| s.to_string()));
            return Some(argv);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zipx::tests::make_zip;

    fn fake_apk(abi: &str) -> Vec<u8> {
        // Central-directory-only zip is enough for apk_abis_from_bytes.
        let name = format!("lib/{abi}/libgame.so");
        let mut cd = Vec::new();
        let mut e = Vec::new();
        e.extend_from_slice(b"PK\x01\x02");
        e.resize(46, 0);
        e[28..30].copy_from_slice(&(name.len() as u16).to_le_bytes());
        e.extend_from_slice(name.as_bytes());
        cd.extend_from_slice(&e);
        let mut zip = cd;
        let mut eocd = Vec::new();
        eocd.extend_from_slice(b"PK\x05\x06");
        eocd.resize(22, 0);
        eocd[10..12].copy_from_slice(&1u16.to_le_bytes());
        zip.extend_from_slice(&eocd);
        zip
    }

    #[test]
    fn kind_detection() {
        assert_eq!(install_kind("game.apk"), Some(InstallKind::Apk));
        assert_eq!(install_kind("game.APKS"), Some(InstallKind::Bundle));
        assert_eq!(install_kind("game.xapk"), Some(InstallKind::Bundle));
        assert_eq!(install_kind("game.apkm"), Some(InstallKind::Bundle));
        assert_eq!(install_kind("main.1.com.example.game.obb"), Some(InstallKind::Obb));
        assert_eq!(install_kind("game.zip"), None);
    }

    #[test]
    fn obb_package_parse() {
        assert_eq!(obb_package("main.12.com.example.game.obb").as_deref(), Some("com.example.game"));
        assert_eq!(obb_package("/tmp/patch.3.com.example.game.obb").as_deref(), Some("com.example.game"));
        assert_eq!(obb_package("game.obb"), None);
        assert_eq!(obb_package("main.12.notapackage.obb"), None);
    }

    #[test]
    fn bundle_inspect_and_plan() {
        let base = fake_apk("arm64-v8a");
        let split = fake_apk("arm64-v8a");
        let manifest = br#"{"package_name":"com.example.game","name":"Game"}"#;
        let bundle = make_zip(&[
            ("split_config.arm64_v8a.apk", 0, &split, &split),
            ("base.apk", 0, &base, &base),
            ("manifest.json", 0, manifest, manifest),
            ("Android/obb/com.example.game/main.5.com.example.game.obb", 0, b"obbdata", b"obbdata"),
        ]);
        let info = inspect_bundle(&bundle).unwrap();
        assert!(info.has_base);
        assert_eq!(info.splits[0], "base.apk", "base must install first");
        assert_eq!(info.splits.len(), 2);
        assert_eq!(info.obbs.len(), 1);
        assert_eq!(info.package.as_deref(), Some("com.example.game"));
        assert_eq!(info.abis, vec!["arm64-v8a"]);

        // Plan from a real temp file.
        let dir = std::env::temp_dir().join("rustdroid-test-bundle");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("game.xapk");
        fs::write(&path, &bundle).unwrap();
        let plan = plan_install(path.to_str().unwrap(), None).unwrap();
        assert_eq!(plan.kind, InstallKind::Bundle);
        assert_eq!(plan.commands[0][0..2], ["droiduin", "install"]);
        assert!(plan.commands[0][2].ends_with("game.xapk"));
        assert!(plan.notes.iter().any(|n| n.contains("OBB inside bundle")));
        assert!(plan.notes.iter().any(|n| n.contains("WARNING")), "ARM-only must warn: {:?}", plan.notes);
        // With translation layer, no warning.
        let plan2 = plan_install(path.to_str().unwrap(), Some("Digitalis")).unwrap();
        assert!(!plan2.notes.iter().any(|n| n.contains("WARNING")));
        // Extraction flattens paths.
        let out = dir.join("extracted");
        let written = extract_bundle(path.to_str().unwrap(), &out).unwrap();
        assert_eq!(written.len(), 3);
        assert!(out.join("main.5.com.example.game.obb").is_file());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn bundle_without_base_rejected() {
        let split = fake_apk("x86_64");
        let bundle = make_zip(&[("split_config.en.apk", 0, &split, &split)]);
        let dir = std::env::temp_dir().join("rustdroid-test-nobase");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("bad.apks");
        fs::write(&path, &bundle).unwrap();
        assert!(plan_install(path.to_str().unwrap(), None).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn obb_refused_no_light_route() {
        let err = plan_install("main.5.com.example.game.obb", None).unwrap_err();
        assert!(err.contains("no light-engine route"), "{err}");
        assert!(plan_install("random.obb", None).is_err());
        assert!(plan_install("game.zip", None).is_err());
    }

    #[test]
    fn package_from_json_variants() {
        assert_eq!(package_from_json(r#"{"packageName": "com.a.b"}"#).as_deref(), Some("com.a.b"));
        assert_eq!(package_from_json(r#"{"name":"x"}"#), None);
    }

    #[test]
    fn sniff_contents_beat_extension() {
        // Universal APK (root manifest, no nested apks) named .xapk.
        let apk = make_zip(&[("AndroidManifest.xml", 0, b"x", b"x"), ("classes.dex", 0, b"y", b"y")]);
        assert_eq!(sniff_kind(&apk, Some(InstallKind::Bundle)), Some(InstallKind::Apk));
        // Split bundle named .apk.
        let bundle = make_zip(&[("base.apk", 0, b"x", b"x")]);
        assert_eq!(sniff_kind(&bundle, Some(InstallKind::Apk)), Some(InstallKind::Bundle));
        // Plan: universal APK with .xapk name gets rename-normalised.
        let dir = std::env::temp_dir().join("rustdroid-test-sniff");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("game.xapk");
        fs::write(&path, &apk).unwrap();
        let plan = plan_install(path.to_str().unwrap(), None).unwrap();
        assert_eq!(plan.kind, InstallKind::Apk);
        assert!(plan.commands.iter().any(|c| c[0] == "cp" && c[2].ends_with("game.apk")));
        assert!(plan.notes.iter().any(|n| n.contains("installing by contents")));
        assert!(plan.notes.iter().any(|n| n.contains("sha256")));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn batch_files_normalise() {
        let args: Vec<String> = ["a.apk", "b.obb", "--dry-run", "a.apk"].iter().map(|s| s.to_string()).collect();
        assert_eq!(batch_files(&args).unwrap(), vec!["a.apk", "b.obb"], "dedupe, order kept");
        assert!(batch_files(&[]).is_err());
        assert!(batch_files(&["--force".to_string()]).is_err(), "unknown flag refused");
        let many: Vec<String> = (0..=MAX_BATCH).map(|i| format!("g{i}.apk")).collect();
        assert!(batch_files(&many).is_err(), "over cap refused");
    }

    #[test]
    fn batch_preflight_all_or_nothing() {
        // One good + one bad file: whole batch refused, error names the bad
        // file; two good files plan in order.
        let good = "game.apk".to_string();
        let bad = "random.obb".to_string();
        let errs = plan_batch(&[good.clone(), bad], None, None).unwrap_err();
        assert_eq!(errs.len(), 1);
        assert!(errs[0].contains("random.obb"), "{errs:?}");
        let plans = plan_batch(&[good.clone(), "other.apk".into()], None, None).unwrap();
        assert_eq!(plans.len(), 2);
    }

    #[test]
    fn extract_dirs_unique_per_path() {
        let a = extract_dir_for("/home/u/Downloads/game.xapk");
        let b = extract_dir_for("/home/u/Games/game.xapk");
        assert_ne!(a, b, "same stem, different folders must not share a dir");
        assert_eq!(a, extract_dir_for("/home/u/Downloads/game.xapk"), "stable for same path");
    }

    #[test]
    fn sha256_known_vectors() {
        assert_eq!(sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
