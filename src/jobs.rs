//! Long operations (setup download/install, game install) run on a
//! worker thread with stage + percent progress and cancellation.
//! Rusty rule: a loading bar always shows - never frozen/silent.

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

pub type Progress<'a> = &'a mut dyn FnMut(&str, Option<f32>);

fn cancelled(cancel: &AtomicBool) -> bool { cancel.load(Ordering::SeqCst) }

/// Run a command, polling for cancellation; output captured to a temp
/// file (no pipe deadlock, bounded read-back). Err = plain message.
pub fn run_cancellable(argv: &[String], cancel: &AtomicBool) -> Result<String, String> {
    if argv.is_empty() { return Err("empty command".into()); }
    let tmp = std::env::temp_dir().join(format!("rustdroid-job-{}.log", std::process::id()));
    let out_file = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
    let err_file = out_file.try_clone().map_err(|e| e.to_string())?;
    let mut child = Command::new(&argv[0]).args(&argv[1..])
        .stdin(Stdio::null()).stdout(out_file).stderr(err_file)
        .spawn().map_err(|e| format!("could not start {}: {e}", argv[0]))?;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) => {
                if cancelled(cancel) {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = std::fs::remove_file(&tmp);
                    return Err("cancelled by you - nothing more was started".into());
                }
                std::thread::sleep(Duration::from_millis(80));
            }
            Err(e) => return Err(format!("{} failed to run: {e}", argv[0])),
        }
    };
    let mut text = String::new();
    if let Ok(mut f) = std::fs::File::open(&tmp) {
        let _ = f.read_to_string(&mut text);
    }
    let _ = std::fs::remove_file(&tmp);
    let tail: Vec<&str> = text.lines().rev().take(8).collect();
    let tail = tail.into_iter().rev().collect::<Vec<_>>().join("\n");
    if status.success() {
        Ok(tail)
    } else {
        Err(format!("{} exited with {}: {}", argv[0],
            status.code().map(|c| c.to_string()).unwrap_or_else(|| "signal".into()),
            if tail.is_empty() { "no output" } else { &tail }))
    }
}

pub fn download(url: &str, dest: &Path, label: &str,
            progress: Progress, cancel: &AtomicBool) -> Result<(), String> {
    // curl preferred (progress % on stderr), wget fallback.
    let part = dest.with_extension("part");
    let _ = std::fs::remove_file(&part);
    if crate::in_path("curl") {
        // No -f: capture HTTP status + error body so failures are plain
        // (e.g. GitHub 403 rate limit), never a swallowed generic error.
        let code_path = part.with_extension("httpcode");
        let code_file = std::fs::File::create(&code_path)
            .map_err(|e| format!("could not start download: {e}"))?;
        let mut child = Command::new("curl")
            .args(["-L", "--progress-bar", "-w", "%{http_code}", "-o"])
            .arg(&part).arg(url)
            .stdin(Stdio::null()).stdout(code_file).stderr(Stdio::piped())
            .spawn().map_err(|e| format!("could not start curl: {e}"))?;
        let mut stderr = child.stderr.take().unwrap();
        let (tx, rx) = std::sync::mpsc::channel::<f32>();
        let err_tail = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let err_tail2 = err_tail.clone();
        std::thread::spawn(move || {
            let mut buf = [0u8; 256];
            let mut acc = String::new();
            let mut last = -1.0f32;
            loop {
                match stderr.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        acc.push_str(&String::from_utf8_lossy(&buf[..n]));
                        for tok in acc.split(|c: char| c == '\r' || c == '\n' || c == ' ') {
                            if let Some(p) = tok.strip_suffix('%') {
                                if let Ok(v) = p.parse::<f32>() {
                                    if v > last { last = v; let _ = tx.send(v); }
                                }
                            }
                        }
                        if acc.len() > 512 { let keep = acc.split_off(acc.len() - 128); acc = keep; }
                    }
                }
            }
            if let Ok(mut tail) = err_tail2.lock() { *tail = acc; }
        });
        let status = loop {
            while let Ok(p) = rx.try_recv() {
                progress(&format!("Downloading {label}"), Some(p.clamp(0.0, 100.0)));
            }
            match child.try_wait() {
                Ok(Some(s)) => break s,
                Ok(None) => {
                    if cancelled(cancel) {
                        let _ = child.kill(); let _ = child.wait();
                        let _ = std::fs::remove_file(&part);
                        let _ = std::fs::remove_file(&code_path);
                        return Err("download cancelled - partial file deleted".into());
                    }
                    std::thread::sleep(Duration::from_millis(80));
                }
                Err(e) => return Err(format!("curl failed: {e}")),
            }
        };
        // Give the stderr reader a moment to publish its tail.
        std::thread::sleep(Duration::from_millis(30));
        let http_code: u32 = std::fs::read_to_string(&code_path)
            .unwrap_or_default().trim().parse().unwrap_or(0);
        let _ = std::fs::remove_file(&code_path);
        if http_code >= 400 {
            let body = std::fs::read_to_string(&part).unwrap_or_default();
            let _ = std::fs::remove_file(&part);
            let lower = body.to_lowercase();
            if http_code == 429 || lower.contains("rate limit") {
                return Err(format!(
                    "GitHub rate limit hit (HTTP {http_code}) - wait a few minutes, then press Retry update check"));
            }
            let detail = body.lines().next().unwrap_or("").trim();
            let detail: String = detail.chars().take(90).collect();
            return Err(if detail.is_empty() {
                format!("server said HTTP {http_code} ({label}) - press Retry update check")
            } else {
                format!("server said HTTP {http_code} ({label}): {detail}")
            });
        }
        if !status.success() {
            let _ = std::fs::remove_file(&part);
            let tail = err_tail.lock().map(|t| t.clone()).unwrap_or_default();
            let detail = tail.lines().rev()
                .find(|l| l.contains("curl:")).unwrap_or("").trim();
            return Err(if detail.is_empty() {
                format!("download failed ({label}) - check internet, then retry")
            } else {
                format!("download failed ({label}): {detail} - check internet, then retry")
            });
        }
    } else if crate::in_path("wget") {
        progress(&format!("Downloading {label}"), None);
        run_cancellable(&["wget".into(), "-q".into(), "-O".into(),
            part.to_string_lossy().into_owned(), url.into()], cancel)
            .map_err(|e| format!("download failed ({label}): {e}"))?;
    } else {
        return Err("no downloader found - install curl (sudo apt install curl), then try setup again".into());
    }
    std::fs::rename(&part, dest).map_err(|e| format!("could not save download: {e}"))?;
    Ok(())
}

/// Real setup: pinned droiduin download -> hard-coded SHA-256 verify ->
/// system install prompt (pkexec). User-click triggered only; the
/// engine stays external (Apache-2.0, never bundled).
pub fn run_droiduin_setup(progress: Progress, cancel: &AtomicBool)
    -> Result<String, String> {
    use crate::runtimes::*;
    progress("Checking this PC", Some(2.0));
    if detect_external().droiduin {
        progress("droiduin already installed", Some(100.0));
        return Ok("droiduin already installed - ready to install games".into());
    }
    if std::env::consts::ARCH != "x86_64" {
        return Err(format!("droiduin pinned package is x86_64 only; this PC is {}",
            std::env::consts::ARCH));
    }
    let dir = crate::config_dir().join("setup");
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let deb = dir.join("droiduin_0.5.1_amd64.deb");
    let sums = dir.join("SHA256SUMS");
    download(DROIDUIN_SHA256SUMS_URL, &sums, "checksums", progress, cancel)?;
    // Cross-check upstream sums against our hard-coded hash.
    let sums_text = std::fs::read_to_string(&sums).unwrap_or_default();
    if !sums_text.lines().any(|l| l.starts_with(DROIDUIN_DEB_SHA256)
        && l.contains("droiduin_0.5.1_amd64.deb")) {
        return Err("upstream checksums do not match the pinned hash - refusing to install".into());
    }
    let have = std::fs::metadata(&deb).map(|m| m.len()).unwrap_or(0);
    if have == DROIDUIN_DEB_BYTES
        && crate::install::sha256_file(&deb).ok().as_deref() == Some(DROIDUIN_DEB_SHA256) {
        progress("Download already here and verified", Some(70.0));
    } else {
        download(DROIDUIN_DEB_URL, &deb, "droiduin (103 MB)", progress, cancel)?;
    }
    if cancelled(cancel) { return Err("cancelled before install - download kept for next time".into()); }
    progress("Verifying SHA-256", Some(78.0));
    let actual = crate::install::sha256_file(&deb)?;
    if actual != DROIDUIN_DEB_SHA256 {
        let _ = std::fs::remove_file(&deb);
        return Err("SHA-256 mismatch - download deleted, refusing to install. Try setup again.".into());
    }
    progress("Installing droiduin - approve the system password prompt", None);
    if crate::in_path("pkexec") {
        run_cancellable(&["pkexec".into(), "apt-get".into(), "install".into(),
            "-y".into(), deb.to_string_lossy().into_owned()], cancel)
            .map_err(|e| format!("install did not finish: {e}. You can run it yourself: sudo apt install {}", deb.display()))?;
    } else {
        return Err(format!(
            "download verified and saved. No pkexec for the password prompt - run: sudo apt install {}",
            deb.display()));
    }
    progress("Checking install", Some(95.0));
    if detect_external().droiduin {
        progress("Setup done", Some(100.0));
        Ok("droiduin installed and verified - now install a game".into())
    } else {
        Err("installer finished but droiduin not detected - restart RustDroid, or run: rustdroid doctor".into())
    }
}

pub struct InstallOutcome {
    pub message: String,
    pub package: Option<String>,
    pub log: Vec<String>,
    pub preview: bool,
}

pub fn arm64_only(abis: &[String]) -> bool {
    !abis.is_empty() && abis.iter().all(|a| a == "arm64-v8a")
}
pub fn arm32_only(abis: &[String]) -> bool {
    !abis.is_empty() && abis.iter().all(|a| a == "armeabi-v7a" || a == "armeabi")
}

/// Install droiduin's ARM64 translation component (Digitalis bridge)
/// if missing: pinned download (~4 MB) -> SHA-256 verify ->
/// `droiduin component install arm64-bridge <archive>`. Loading bar
/// throughout. This is the missing piece behind "native code
/// arm64-v8a only, not x86_64" on a fresh droiduin install.
pub fn ensure_arm_bridge(progress: Progress, cancel: &AtomicBool)
    -> Result<String, String> {
    ensure_arm_bridge_from(crate::runtimes::DROIDUIN_ARM_BRIDGE_URL,
        crate::runtimes::DROIDUIN_ARM_BRIDGE_SHA256, progress, cancel)
}

pub fn ensure_arm_bridge_from(url: &str, sha256: &str,
    progress: Progress, cancel: &AtomicBool) -> Result<String, String> {
    if crate::detect_arm_translation().is_some() {
        return Ok("ARM64 translation component already installed".into());
    }
    if !crate::runtimes::detect_external().droiduin {
        return Err("droiduin not installed - run Set up RustDroid first".into());
    }
    progress("ARM64 game: downloading ARM translation component (~4 MB)", Some(25.0));
    let dir = crate::config_dir().join("setup");
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let archive = dir.join(crate::runtimes::DROIDUIN_ARM_BRIDGE_FILE);
    let have = archive.is_file()
        && crate::install::sha256_file(&archive).ok().as_deref() == Some(sha256);
    if !have {
        download(url, &archive, "ARM translation component (~4 MB)", progress, cancel)?;
    }
    if cancelled(cancel) { return Err("cancelled before ARM component install - download kept".into()); }
    progress("Verifying ARM translation component", Some(45.0));
    let actual = crate::install::sha256_file(&archive)?;
    if actual != sha256 {
        let _ = std::fs::remove_file(&archive);
        return Err("ARM component SHA-256 mismatch - download deleted, refusing to install".into());
    }
    progress("Installing ARM translation component into droiduin", None);
    run_cancellable(&["droiduin".into(), "component".into(), "install".into(),
        "arm64-bridge".into(), archive.to_string_lossy().into_owned()], cancel)
        .map_err(|e| format!("ARM component install failed: {e}"))?;
    if crate::detect_arm_translation().is_some() {
        progress("ARM translation ready", Some(55.0));
        Ok("ARM64 translation component installed (Digitalis bridge)".into())
    } else {
        Err("ARM component installed but not detected - restart RustDroid, or open Droiduin Hub > Components > ARM translation".into())
    }
}

fn apklayer_install(file: &str, plan: &crate::install::InstallPlan,
    progress: Progress, cancel: &AtomicBool, log: &mut Vec<String>)
    -> Result<(), String> {
    // apklayer takes single .apk only: bundles get their base extracted.
    let apk = if plan.kind == crate::install::InstallKind::Bundle {
        progress("Fallback apklayer: extracting base APK from bundle", Some(60.0));
        let dir = crate::install::extract_dir_for(file);
        let written = crate::install::extract_bundle(file, &dir)?;
        written.iter().find(|p| {
            let n = p.file_name().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
            n == "base.apk" || n == "base-master.apk"
                || (!n.starts_with("split") && !n.starts_with("config."))
        }).cloned().ok_or("bundle has no base APK for apklayer fallback")?
    } else {
        std::path::PathBuf::from(file)
    };
    progress("Fallback: installing into apklayer (compat engine, heavier)", None);
    let out = run_cancellable(&["apklayer".into(), "install".into(),
        apk.to_string_lossy().into_owned()], cancel)?;
    if !out.is_empty() { log.push(out); }
    Ok(())
}

/// Game install end-to-end with progress: ABI detect -> ARM bridge
/// auto-install for arm64-only -> droiduin -> labelled apklayer /
/// Bifrost fallback -> plain error naming every route tried.
pub fn run_install_job(file: &str, dry_run: bool,
                       progress: Progress, cancel: &AtomicBool)
    -> Result<InstallOutcome, String> {
    progress("Reading game file", Some(8.0));
    if crate::install::install_kind(file).is_none() {
        return Err("choose a game file: .apk .apks .xapk .apkm".into());
    }
    let plan = crate::install::plan_install_sdk(
        file, crate::detect_arm_translation(), Some(35))?;
    if !Path::new(file).is_file() {
        return Err(format!("file not found: {file}"));
    }
    progress("Game file read", Some(15.0));
    let mut log = plan.notes.clone();
    if dry_run {
        progress("Preview only - nothing installed", Some(100.0));
        for c in &plan.commands { log.push(format!("would run: {}", c.join(" "))); }
        if arm64_only(&plan.abis) {
            log.push("arm64-v8a only: real install first ensures droiduin ARM translation component (pinned ~4 MB download + SHA-256), then droiduin; fallback apklayer/Bifrost labelled".into());
        }
        return Ok(InstallOutcome {
            message: "Preview only - nothing installed. Turn Preview only OFF to really install".into(),
            package: plan.package, log, preview: true });
    }
    progress("Checking engine", Some(20.0));
    let rt = crate::runtimes::detect_external();
    if !rt.droiduin && !rt.apklayer && !rt.bifrost {
        return Err(if rt.ahl {
            "AHL detected but it has no documented install command RustDroid can drive - open AHL and add the game there, or press Set up RustDroid (droiduin) first".into()
        } else {
            "no light engine installed - press Set up RustDroid first, then install again".into()
        });
    }
    if let Some(dir) = &plan.extract_dir {
        progress("Preparing game file", Some(35.0));
        let files = crate::install::extract_bundle(file, dir)?;
        log.push(format!("extracted {} file(s)", files.len()));
    }
    if cancelled(cancel) { return Err("cancelled before install".into()); }

    let mut errors: Vec<String> = Vec::new();
    let mut installed_via: Option<&str> = None;

    // 32-bit ARM: droiduin can never run it, apklayer first.
    if arm32_only(&plan.abis) {
        log.push("armeabi-v7a only: droiduin cannot run 32-bit ARM - apklayer route".into());
        if rt.apklayer {
            match apklayer_install(file, &plan, progress, cancel, &mut log) {
                Ok(()) => installed_via = Some("apklayer"),
                Err(e) => errors.push(format!("apklayer: {e}")),
            }
        } else {
            errors.push("apklayer not installed (only light route for 32-bit ARM)".into());
        }
    } else if rt.droiduin {
        if arm64_only(&plan.abis) {
            progress("ARM64-only game detected - checking ARM translation", Some(22.0));
            match ensure_arm_bridge(progress, cancel) {
                Ok(msg) => log.push(msg),
                Err(e) => {
                    log.push(format!("ARM translation component: {e}"));
                    errors.push(format!("ARM translation component: {e}"));
                }
            }
        }
        if cancelled(cancel) { return Err("cancelled before install".into()); }
        progress("Installing into droiduin - keep this window open", None);
        let mut ok = true;
        for cmd in &plan.commands {
            match run_cancellable(cmd, cancel) {
                Ok(out) => { if !out.is_empty() { log.push(out); } }
                Err(e) => { ok = false; errors.push(format!("droiduin: {e}")); break; }
            }
        }
        if ok { installed_via = Some("droiduin"); }
    }

    // Labelled fallback: apklayer, then Bifrost (installs + starts).
    if installed_via.is_none() && !arm32_only(&plan.abis) || installed_via.is_none() && arm32_only(&plan.abis) && !rt.apklayer {
        if rt.apklayer && !arm32_only(&plan.abis) {
            log.push("droiduin route did not install it - trying apklayer fallback (labelled, heavier)".into());
            match apklayer_install(file, &plan, progress, cancel, &mut log) {
                Ok(()) => installed_via = Some("apklayer (fallback)"),
                Err(e) => errors.push(format!("apklayer fallback: {e}")),
            }
        }
        if installed_via.is_none() && rt.bifrost && arm64_only(&plan.abis) {
            log.push("trying Bifrost/Asgard fallback (experimental ARM64 games engine; installs and starts the game)".into());
            progress("Fallback: Bifrost/Asgard installing + starting game", None);
            let budget = crate::ram_budget_mb(crate::detect_host().ram_mb);
            let base = vec!["bifrost-emu".into(), file.into()];
            let cmd = crate::memory_capped(base.clone(), budget).unwrap_or(base);
            match run_cancellable(&cmd, cancel) {
                Ok(out) => { if !out.is_empty() { log.push(out); } installed_via = Some("Bifrost/Asgard (fallback)"); }
                Err(e) => errors.push(format!("Bifrost fallback: {e}")),
            }
        }
    }

    match installed_via {
        Some(engine) => {
            progress("Installed", Some(100.0));
            crate::install::record_recent_install(file);
            if let Some(pkg) = &plan.package {
                let _ = crate::router::remember_engine(pkg,
                    if engine.starts_with("apklayer") { "apklayer" } else { "droiduin" });
            }
            Ok(InstallOutcome {
                message: match &plan.package {
                    Some(pkg) => format!("Installed {pkg} via {engine} - it is in your Library, press START"),
                    None => format!("Installed via {engine} - it is in your Library"),
                },
                package: plan.package, log, preview: false })
        }
        None => Err(format!(
            "could not install this game. Tried: {}. {}",
            if errors.is_empty() { "no engine route".into() } else { errors.join(" | ") },
            if arm64_only(&plan.abis) {
                "This game is arm64-v8a only: it needs droiduin ARM translation (auto-install tried above), apklayer, or Bifrost/Asgard installed."
            } else { "Check the game file is complete, then try again." })),
    }
}

/// File picker as a job (never blocks the GUI silently).
pub fn run_picker_job(progress: Progress, cancel: &AtomicBool)
    -> Result<Option<String>, String> {
    progress("Opening file picker - choose your game file", None);
    let argv = crate::install::file_picker_command().ok_or(
        "no file picker found - install zenity (sudo apt install zenity), or type the file path")?;
    match run_cancellable(&argv, cancel) {
        Ok(out) => {
            let path = out.lines().last().unwrap_or("").trim().to_string();
            if path.is_empty() { Ok(None) } else { Ok(Some(path)) }
        }
        Err(e) if e.contains("cancelled by you") => Err(e),
        Err(_) => Ok(None), // picker closed without choosing
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zipx::tests::make_zip;
    use std::os::unix::fs::PermissionsExt;

    fn write_exe(path: &Path, body: &str) {
        std::fs::write(path, body).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn arm64_only_bridge_autoinstall_then_fallback() {
        let dir = std::env::temp_dir().join(format!("rustdroid-arm64-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let bin = dir.join("bin"); std::fs::create_dir_all(&bin).unwrap();
        let root = dir.join(".droiduin");
        // Fake droiduin: component install creates bridge; install only
        // succeeds once bridge present (the real 0.5.1 behaviour), and
        // fails when FAIL_INSTALL marker exists (fallback scenario).
        write_exe(&bin.join("droiduin"), &format!(r#"#!/bin/sh
if [ "$1" = component ] && [ "$2" = install ]; then
  mkdir -p "{root}/components/arm64-bridge/0.4.9/lib"
  touch "{root}/components/arm64-bridge/0.4.9/lib/libdroiduin_arm64_bridge.so"
  printf '0.4.9\n' > "{root}/components/arm64-bridge/current"
  echo "Installed component arm64-bridge 0.4.9"; exit 0
fi
if [ -f "{dir}/FAIL_INSTALL" ]; then echo "native code arm64-v8a only" >&2; exit 1; fi
if [ -f "{root}/components/arm64-bridge/current" ]; then echo installed; exit 0; fi
echo "droiduin: native code arm64-v8a only, not x86_64" >&2; exit 1
"#, root = root.display(), dir = dir.display()));
        write_exe(&bin.join("apklayer"), "#!/bin/sh\necho apklayer-installed\nexit 0\n");
        let apk = make_zip(&[
            ("AndroidManifest.xml", 0, b"x", b"x"),
            ("classes.dex", 0, b"y", b"y"),
            ("lib/arm64-v8a/libgame.so", 0, b"z", b"z"),
        ]);
        let apk_path = dir.join("Delta-like-arm64.apk");
        std::fs::write(&apk_path, &apk).unwrap();
        let archive = dir.join("bridge.tar.zst");
        std::fs::write(&archive, b"fake-bridge-archive").unwrap();
        let hash = crate::install::sha256_hex(b"fake-bridge-archive");

        let old_home = std::env::var("HOME").unwrap_or_default();
        let old_path = std::env::var("PATH").unwrap_or_default();
        let old_root = std::env::var("DROIDUIN_ROOT").ok();
        std::env::set_var("HOME", &dir);
        std::env::set_var("DROIDUIN_ROOT", &root);
        std::env::set_var("PATH", format!("{}:{old_path}", bin.display()));
        std::env::remove_var("DROIDUIN_ARM64_BRIDGE");

        let cancel = AtomicBool::new(false);
        let mut stages: Vec<String> = Vec::new();
        // Bridge missing at start: detection must NOT claim Digitalis.
        assert!(crate::detect_arm_translation().is_none(),
            "droiduin present alone is not ARM translation");
        let msg = ensure_arm_bridge_from(
            &format!("file://{}", archive.display()), &hash,
            &mut |s, _| stages.push(s.to_string()), &cancel).unwrap();
        assert!(msg.contains("installed"), "{msg}");
        assert!(crate::detect_arm_translation().is_some());
        assert!(stages.iter().any(|s| s.contains("ARM translation")),
            "loading stages labelled: {stages:?}");

        // Install succeeds via droiduin now bridge exists.
        let out = run_install_job(apk_path.to_str().unwrap(), false,
            &mut |_, _| {}, &cancel).unwrap();
        assert!(out.message.contains("via droiduin"), "{}", out.message);

        // droiduin install fails -> labelled apklayer fallback succeeds.
        std::fs::write(dir.join("FAIL_INSTALL"), "x").unwrap();
        let out = run_install_job(apk_path.to_str().unwrap(), false,
            &mut |_, _| {}, &cancel).unwrap();
        assert!(out.message.contains("apklayer (fallback)"), "{}", out.message);
        assert!(out.log.iter().any(|l| l.contains("fallback")), "{:?}", out.log);

        std::env::set_var("HOME", old_home);
        std::env::set_var("PATH", old_path);
        match old_root { Some(v) => std::env::set_var("DROIDUIN_ROOT", v),
                         None => std::env::remove_var("DROIDUIN_ROOT") }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
