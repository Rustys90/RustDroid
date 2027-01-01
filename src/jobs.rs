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
        let mut child = Command::new("curl")
            .args(["-fL", "--progress-bar", "-o"])
            .arg(&part).arg(url)
            .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped())
            .spawn().map_err(|e| format!("could not start curl: {e}"))?;
        let mut stderr = child.stderr.take().unwrap();
        let (tx, rx) = std::sync::mpsc::channel::<f32>();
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
                        return Err("download cancelled - partial file deleted".into());
                    }
                    std::thread::sleep(Duration::from_millis(80));
                }
                Err(e) => return Err(format!("curl failed: {e}")),
            }
        };
        if !status.success() {
            let _ = std::fs::remove_file(&part);
            return Err(format!("download failed ({label}) - check internet, then try setup again"));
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

/// Game install end-to-end with progress: plan (seek-only) -> extract ->
/// engine install command (cancellable) -> outcome for library refresh.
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
        return Ok(InstallOutcome {
            message: "Preview only - nothing installed. Turn Preview only OFF to really install".into(),
            package: plan.package, log, preview: true });
    }
    progress("Checking engine", Some(20.0));
    crate::light_engine_ready().map_err(|e| format!(
        "{e} Press Set up RustDroid first, then install again."))?;
    if let Some(dir) = &plan.extract_dir {
        progress("Preparing game file", Some(35.0));
        let files = crate::install::extract_bundle(file, dir)?;
        log.push(format!("extracted {} file(s)", files.len()));
    }
    if cancelled(cancel) { return Err("cancelled before install".into()); }
    progress("Installing into engine - keep this window open", None);
    for cmd in &plan.commands {
        let out = run_cancellable(cmd, cancel)?;
        if !out.is_empty() { log.push(out); }
    }
    progress("Installed", Some(100.0));
    crate::install::record_recent_install(file);
    Ok(InstallOutcome {
        message: match &plan.package {
            Some(pkg) => format!("Installed {pkg} - it is in your Library, press START"),
            None => "Installed - it is in your Library".into(),
        },
        package: plan.package, log, preview: false })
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
