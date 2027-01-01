//! rustdroid CLI — thin wrapper over the rustdroid lib (shared with GUI).
use rustdroid::*;
use std::env;
use std::fs;
use std::path::Path;
use std::process::{exit, Command};


// ---------- CLI ----------

const HELP: &str = "\
RustDroid — light Rust shell for Android gaming on Linux
Light engines only: droiduin default, apklayer compat fallback,
Sober/Cordial external for Roblox. No full Android (Waydroid removed:
too heavy for low-end PCs). No Play Store/Google sign-in — downloads
via microG + Aurora Store + F-Droid, or install APK files directly.

USAGE:
  rustdroid setup [--plan|--dry-run]  (plan only; bare setup really installs droiduin,
                                 apklayer fallback; nothing auto-installed)
  rustdroid doctor [--json]
  rustdroid tune [--preset potato|low|balanced]  (guidance + profile only)
  rustdroid fps [--max] [--hz 144] [--api auto|vulkan|gles]
                [--package com.roblox.client]  (Max FPS guidance;
                Roblox cap-file edit)
  rustdroid resolution list
  rustdroid profile set|show <package> [--resolution 540p] [--fps 30] [--potato]
                                        [--max-fps] [--api auto|vulkan|gles] [--hz 144]
  rustdroid translator
  rustdroid engine recommend <game.apk>
                                            (lightest first: droiduin ->
                                             apklayer, measured labels)
  rustdroid runtime            (light engines: droiduin/apklayer/AHL-experimental + Roblox routes Sober/Cordial/Quadra/Nightcap-Mac/Nightcap-Android info)
  rustdroid runtime verify <file> <sha256>  (hash-check a user download; mismatch refused)
  rustdroid runtime droiduin [status|list|install <game.apk>|run <pkg>|stop <pkg>] [--dry-run]
                                            (DEFAULT light engine, RAM-capped run;
                                             no args = pinned install plan)
  rustdroid runtime apklayer [status|list|install <game.apk>|run <pkg>|stop <pkg>] [--dry-run]
                                            (compat fallback, heavy;
                                             no args = pinned install plan)
  rustdroid instance create <name> [--preset potato|low-end|mid|high] [--resolution 720p]
                                   [--width N] [--height N] [--fps 30|60|..]
                                   [--ram-mb N] [--cpus N] [--gpu host|software]
  rustdroid instance list
  rustdroid instance show <name>
  rustdroid start  [--dry-run]  (droiduin doctor)
  rustdroid stop   [--dry-run]  (list apps; stop by package: app stop <pkg>)
  rustdroid status [--dry-run]
  rustdroid install <game.apk|.apks|.xapk|.apkm> [more files...] [--dry-run]
                                             (batch: all files checked first,
                                              nothing installs if one is bad)
  rustdroid launch <package.name> [--engine droiduin|apklayer] [--no-fallback] [--dry-run]
                                            (remembered engine first, else droiduin
                                             RAM-capped -> apklayer; fallback labelled,
                                             winner remembered; --engine pins one)
  rustdroid app list [--dry-run]
  rustdroid app stop <package> [--dry-run]     (droiduin stop)
  rustdroid share status|setup|undo [--dry-run]  (host folder ~/RustDroid-Shared)
  rustdroid screenshot [file.png] [--dry-run]  (host screen -> PNG, never overwrites)
  rustdroid icon <game.apk|.apks|.xapk|.apkm> [--out file.ppm]
                                             (extract the game's real logo
                                              from the APK, cached per package;
                                              WebP/vector icons fall back labelled)
  rustdroid update check|apply|status|auto on|off [--manifest URL] [--dry-run]
                                             (auto-updater: check manifest,
                                              download .deb + loading bar,
                                              SHA-256 verify, install in place
                                              via pkexec, restart prompt)
  rustdroid google status|setup  (honest limits + microG/Aurora/F-Droid route)
  rustdroid keymap validate <file.keymap>
  rustdroid keymap show <file.keymap>
  rustdroid keymap run <file.keymap> [--dry-run] [--mock events.txt]
                         [--device /dev/input/eventX ...] [--via adb]
                         [--touch-device /dev/input/eventN] [--touch-max 32767x32767]
  rustdroid-gui          (separate GUI binary)
  rustdroid --help | --version
";

fn flag(args: &[String], name: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == name).map(|w| w[1].clone())
}

fn main() {
    // Broken pipe (e.g. `rustdroid doctor | head`) must exit quietly,
    // not panic. SIGPIPE=13, SIG_DFL=0 via libc signal (std-only).
    unsafe {
        extern "C" { fn signal(signum: i32, handler: usize) -> usize; }
        signal(13, 0);
    }
    let args: Vec<String> = env::args().skip(1).collect();
    let code = real_main(&args);
    exit(code);
}

fn real_main(args: &[String]) -> i32 {
    let dry = args.iter().any(|a| a == "--dry-run");
    match args.first().map(|s| s.as_str()) {
        None | Some("--help") | Some("-h") | Some("help") => {
            print!("{HELP}");
            0
        }
        Some("--version") | Some("-V") => {
            println!("rustdroid {}", env!("CARGO_PKG_VERSION"));
            0
        }
        Some("setup") => setup_cmd(args),
        Some("doctor") => {
            let host = detect_host();
            if args.iter().any(|a| a == "--json") {
                println!("{}", doctor_json(&host));
                if host.wayland && (host.droiduin || host.apklayer) { 0 } else { 1 }
            } else {
                doctor(&host)
            }
        }
        Some("tune") => tune_cmd(args),
        Some("fps") => fps_cmd(args),
        Some("resolution") => resolution_cmd(),
        Some("profile") => profile_cmd(args),
        Some("runtime") => runtime_cmd(args),
        Some("engine") => engine_cmd(args),
        Some("translator") => {
            for l in tune::translator_lines(detect_arm_translation()) { println!("{l}"); }
            0
        }
        Some("instance") | Some("init") => instance_cmd(args),
        Some("start") => {
            let name = flag(args, "--instance").unwrap_or_else(|| "default".into());
            match load_profile(&name) {
                Ok(p) => {
                    println!("instance {}: {}x{} @{}fps, {} MB, {} cpus, gpu={} (single instance recommended on low-end)",
                        p.name, p.width, p.height, p.fps, p.ram_mb, p.cpus, p.gpu);
                    run_cmds(&cmd_start(&p), dry)
                }
                Err(e) => err(&e),
            }
        }
        Some("stop") => run_cmds(&cmd_stop(), dry),
        Some("status") => run_cmds(&cmd_status(), dry),
        Some("install") => install_cmd(args, dry),
        Some("share") => share_cmd(args, dry),
        Some("google") => google_cmd(args),
        Some("update") => update_cmd(args, dry),
        Some("launch") => launch_cmd(args, dry),
        Some("app") => app_cmd(args, dry),
        Some("screenshot") => screenshot_cmd(args, dry),
        Some("icon") => icon_cmd(args),
        Some("keymap") => keymap_cmd(args),
        Some(other) => err(&format!("unknown command '{other}'\n{HELP}")),
    }
}

/// Real logo extraction: manifest icon -> resources.arsc -> PNG /
/// adaptive layers, cached per package. --out writes a PPM proof
/// (alpha composited on cream) without overwriting.
fn icon_cmd(args: &[String]) -> i32 {
    let file = match args.get(1) {
        Some(f) => f.clone(),
        None => return err("usage: rustdroid icon <game.apk|.apks|.xapk|.apkm> [--out file.ppm]"),
    };
    match icon::load_or_extract_icon(Path::new(&file)) {
        Ok(img) => {
            println!("package: {}", img.package);
            if !img.label.is_empty() { println!("label: {}", img.label); }
            println!("logo: {}x{} RGBA from {}", img.w, img.h, img.source);
            println!("cache: {}", icon::icon_cache_dir().display());
            if let Some(out) = flag(args, "--out") {
                if Path::new(&out).exists() {
                    return err(&format!("{out} already exists, not overwriting"));
                }
                let mut ppm = format!("P6\n{} {}\n255\n", img.w, img.h).into_bytes();
                for px in img.rgba.chunks_exact(4) {
                    let a = px[3] as u32;
                    for c in 0..3 {
                        ppm.push(((px[c] as u32 * a + 246 * (255 - a)) / 255) as u8);
                    }
                }
                match fs::write(&out, &ppm) {
                    Ok(()) => println!("wrote {out}"),
                    Err(e) => return err(&format!("cannot write {out}: {e}")),
                }
            }
            0
        }
        Err(e) => err(&format!("no real logo extracted: {e} (GUI shows labelled initials fallback)")),
    }
}

/// Q10 launch wiring: remembered engine first, else droiduin (RAM-capped)
/// -> apklayer. Fallback is labelled, never silent, one step only, and the
/// winning engine is remembered for next time. --engine pins one engine;
/// --no-fallback tries only the first. Dry-run executes/writes nothing.
fn launch_cmd(args: &[String], dry: bool) -> i32 {
    let usage = "usage: rustdroid launch <package.name> [--engine droiduin|apklayer] [--no-fallback] [--dry-run]  (e.g. com.example.game)";
    let pkg = match args.get(1) {
        Some(p) if valid_package(p) => p.clone(),
        _ => return err(usage),
    };
    let mut pinned: Option<String> = None;
    let mut no_fallback = false;
    let mut i = 2;
    while i < args.len() {
        match args[i].as_str() {
            "--dry-run" => {}
            "--no-fallback" => no_fallback = true,
            "--engine" => match args.get(i + 1).map(|s| s.as_str()) {
                Some(e @ ("droiduin" | "apklayer")) => { pinned = Some(e.to_string()); i += 1; }
                _ => return err(usage),
            },
            other => return err(&format!("unknown flag '{other}'\n{usage}")),
        }
        i += 1;
    }
    let remembered = router::load_memory().get(&pkg).cloned();
    let order: Vec<&str> = match &pinned {
        Some(e) => vec![if e == "apklayer" { "apklayer" } else { "droiduin" }],
        None => {
            let mut o = router::launch_order(remembered.as_deref());
            if no_fallback { o.truncate(1); }
            o
        }
    };
    if let Some(gp) = tune::load_game_profile(&pkg) {
        println!("per-game profile: {}x{} {}dpi {}fps{}",
            gp.width, gp.height, gp.density, gp.fps,
            if gp.potato { " potato" } else { "" });
        let rc = run_cmds(&gp.apply_commands(), dry);
        if rc != 0 { return rc; }
    }
    println!("launch {pkg}: engine order {}{}",
        order.join(" -> "),
        if pinned.is_some() { " (pinned by --engine)" }
        else if remembered.is_some() { " (remembered winner first)" } else { "" });
    if dry {
        for (n, e) in order.iter().enumerate() {
            if n > 0 { println!("fallback if {} fails (labelled, winner remembered):", order[n - 1]); }
            run_cmds(&cmd_launch_engine(e, &pkg), true);
        }
        return 0;
    }
    if let Err(e) = light_engine_ready() { return err(&e); }
    for (n, e) in order.iter().enumerate() {
        if *e == "apklayer" && !rustdroid::in_path("systemd-run") {
            eprintln!("apklayer launch refused: no systemd-run to enforce the RAM cap (2 GB budget). Install systemd or use droiduin.");
            continue;
        }
        if n > 0 {
            println!("{} failed — falling back to {} (--no-fallback to disable)",
                order[n - 1], e);
        }
        let rc = run_cmds(&cmd_launch_engine(e, &pkg), false);
        if rc == 0 {
            // Winner always remembered (same rule as GUI START).
            match router::remember_engine(&pkg, e) {
                Ok(()) => println!("remembered {e} for {pkg} (next launch tries it first)"),
                Err(m) => eprintln!("warning: could not remember engine: {m}"),
            }
            return 0;
        }
    }
    err(&format!("launch failed on every engine tried ({}) — see: rustdroid doctor", order.join(", ")))
}

fn app_cmd(args: &[String], dry: bool) -> i32 {
    let usage = "usage: rustdroid app list | stop <package>  [--dry-run]";
    for a in &args[1..] {
        if a.starts_with('-') && a != "--dry-run" {
            return err(&format!("unknown flag '{a}'
{usage}"));
        }
    }
    match args.get(1).map(|s| s.as_str()) {
        Some("list") => run_cmds(&cmd_app_list(), dry),
        Some("stop") | Some("force-stop") => {
            let pkg = match args.get(2) {
                Some(p) if valid_package(p) => p.as_str(),
                _ => return err(&format!("{usage}  (e.g. com.example.game)")),
            };
            if is_protected_package(pkg) {
                return err(&format!("'{pkg}' is a protected system app — RustDroid will not stop it."));
            }
            if !dry {
                if let Err(e) = light_engine_ready() { return err(&e); }
            }
            println!("stop: {pkg}");
            run_cmds(&cmd_app_force_stop(pkg), dry)
        }
        Some("remove") | Some("uninstall") | Some("clear") => err(
            "remove/clear have no light-engine command yet (droiduin upstream: list/stop only) — \
             remove the app from inside the engine or delete its data folder; nothing ran"),
        _ => err(usage),
    }
}

fn screenshot_cmd(args: &[String], dry: bool) -> i32 {
    let usage = "usage: rustdroid screenshot [file.png] [--dry-run]";
    let mut dest_arg: Option<String> = None;
    for a in &args[1..] {
        if a == "--dry-run" { continue; }
        else if a.starts_with('-') { return err(&format!("unknown flag '{a}'
{usage}")); }
        else if dest_arg.is_none() { dest_arg = Some(a.clone()); }
        else { return err(usage); }
    }
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_default();
    let dest = match dest_arg {
        Some(d) => std::path::PathBuf::from(d),
        None => {
            let secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            home.join("Pictures/RustDroid").join(format!("rustdroid-{secs}.png"))
        }
    };
    if dest.extension().map(|e| e != "png").unwrap_or(true) {
        return err("screenshot destination must end in .png");
    }
    if dest.exists() {
        return err(&format!("refusing to overwrite {}", dest.display()));
    }
    // Host screen only (light engines are normal windows).
    let tools: Vec<Vec<String>> = vec![
        vec!["grim".into(), dest.to_string_lossy().to_string()],
        vec!["scrot".into(), dest.to_string_lossy().to_string()],
        vec!["import".into(), "-window".into(), "root".into(), dest.to_string_lossy().to_string()],
        vec!["gnome-screenshot".into(), "-f".into(), dest.to_string_lossy().to_string()],
    ];
    if dry {
        println!("$ {}", tools[0].join(" "));
        println!("would save host screenshot to: {} (never overwrites)", dest.display());
        println!("(dry-run: nothing executed)");
        return 0;
    }
    if let Some(dir) = dest.parent() {
        if fs::create_dir_all(dir).is_err() { return err("cannot create screenshot directory"); }
    }
    for t in &tools {
        if let Ok(st) = Command::new(&t[0]).args(&t[1..]).status() {
            if st.success() && dest.is_file() {
                let bytes = fs::metadata(&dest).map(|m| m.len()).unwrap_or(0);
                println!("screenshot saved: {} ({bytes} bytes)", dest.display());
                return 0;
            }
        }
    }
    err("no host screenshot tool worked (install grim on Wayland or scrot on X11)")
}

fn setup_cmd(args: &[String]) -> i32 {
    for a in args.iter().skip(1) {
        if !matches!(a.as_str(), "--undo" | "--plan" | "--dry-run") {
            return err(&format!("unknown setup flag '{a}' - usage: rustdroid setup [--plan|--dry-run|--undo]"));
        }
    }
    if args.iter().any(|a| a == "--undo") {
        println!("Undo light setup: remove droiduin package + ~/.droiduin; remove apklayer package + ~/.local/share/apklayer. RustDroid config stays in ~/.config/rustdroid.");
        return 0;
    }
    if args.iter().any(|a| a == "--plan" || a == "--dry-run") {
        let rt = runtimes::detect_external();
        println!("RustDroid light setup plan (--plan: nothing downloaded or installed).");
        println!("Stack: droiduin default -> apklayer compat fallback -> Sober/Cordial for Roblox (unofficial, ban risk).");
        println!("RAM budget: 2 GB hard cap (1536 MB on <=4 GB PCs).");
        println!();
        for l in runtimes::droiduin_plan(rt.droiduin) { println!("{l}"); }
        println!();
        for l in runtimes::apklayer_plan(rt.apklayer) { println!("{l}"); }
        println!();
        println!("Downloads: no Play Store/Google sign-in. Use microG + Aurora Store + F-Droid inside the engine, or install APK files: rustdroid install <game.apk>");
        return 0;
    }
    // Real setup: pinned download + hard-coded SHA-256 verify + system
    // install prompt, with a loading bar (stage + percent) throughout.
    println!("RustDroid setup - installing droiduin (light default, Apache-2.0 external).");
    println!("RAM budget: 2 GB hard cap (1536 MB on <=4 GB PCs). Ctrl+C cancels.");
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let mut last = String::new();
    let mut progress = |stage: &str, pct: Option<f32>| {
        let bar = match pct {
            Some(p) => {
                let filled = (p.clamp(0.0, 100.0) / 5.0) as usize;
                format!("[{}{}] {p:.0}%", "#".repeat(filled), "-".repeat(20 - filled))
            }
            None => "[working...]".to_string(),
        };
        let line = format!("{bar} {stage}");
        if line != last {
            print!("
{line:<90}");
            use std::io::Write;
            let _ = std::io::stdout().flush();
            last = line;
        }
    };
    match rustdroid::jobs::run_droiduin_setup(&mut progress, &cancel) {
        Ok(msg) => { println!("
{msg}"); println!("Next: rustdroid install <game.apk>"); 0 }
        Err(e) => { println!(); err(&e) }
    }
}

fn update_cmd(args: &[String], dry: bool) -> i32 {
    let mut cfg = rustdroid::update::load_config();
    if let Some(u) = flag(args, "--manifest") { cfg.url = u; }
    match args.get(1).map(|s| s.as_str()) {
        Some("status") | None => {
            for l in rustdroid::update::status_lines() { println!("{l}"); }
            0
        }
        Some("auto") => {
            match args.get(2).map(|s| s.as_str()) {
                Some("on") => cfg.auto_check = true,
                Some("off") => cfg.auto_check = false,
                _ => return err("usage: rustdroid update auto on|off"),
            }
            match rustdroid::update::save_config(&cfg) {
                Ok(()) => { println!("auto-check {}", if cfg.auto_check { "ON" } else { "OFF" }); 0 }
                Err(e) => err(&e),
            }
        }
        Some("check") | Some("apply") => {
            let apply = args.get(1).map(|s| s.as_str()) == Some("apply");
            if dry {
                println!("would check {} (current {}){}",
                    cfg.url, rustdroid::update::CURRENT_VERSION,
                    if apply { ", then download .deb, verify SHA-256, pkexec apt install in place" } else { "" });
                return 0;
            }
            let cancel = std::sync::atomic::AtomicBool::new(false);
            let mut progress = |stage: &str, pct: Option<f32>| {
                match pct {
                    Some(p) => println!("[{p:3.0}%] {stage}"),
                    None => println!("[...] {stage}"),
                }
            };
            match rustdroid::update::check(&cfg.url, &mut progress, &cancel) {
                Ok(None) => { println!("RustDroid {} is up to date", rustdroid::update::CURRENT_VERSION); 0 }
                Ok(Some(m)) => {
                    println!("update {} available: {}", m.version, m.deb_url);
                    if !apply {
                        println!("install in place (no uninstall): rustdroid update apply");
                        return 0;
                    }
                    match rustdroid::update::apply(&m, &mut progress, &cancel) {
                        Ok(msg) => { println!("{msg}"); 0 }
                        Err(e) => err(&e),
                    }
                }
                Err(e) => err(&e),
            }
        }
        _ => err("usage: rustdroid update check|apply|status|auto on|off [--manifest URL]"),
    }
}

fn google_cmd(args: &[String]) -> i32 {
    match args.get(1).map(|s| s.as_str()) {
        Some("status") | Some("setup") | None => {
            println!("Google / Play Store: NOT available — RustDroid has no full Android (Waydroid removed, too heavy for low-end PCs).");
            println!("No Google sign-in, no Play Store, no Play Integrity. Banking/anti-cheat apps may refuse.");
            println!("Download route instead: microG (Play Services reimplementation) + Aurora Store + F-Droid, installed as APKs in droiduin/apklayer.");
            println!("Or install game files directly: rustdroid install <game.apk|.apks|.xapk|.apkm>");
            println!("Check engines: rustdroid doctor   Light setup: rustdroid setup");
            0
        }
        _ => err("usage: rustdroid google status | setup  (honest limits + download route)"),
    }
}

fn install_cmd(args: &[String], dry: bool) -> i32 {
    let files = match install::batch_files(&args[1..]) {
        Ok(f) => f,
        Err(e) => return err(&e),
    };
    if !dry {
        for f in &files {
            if !Path::new(f).is_file() {
                return err(&format!("file not found: {f} (nothing installed)"));
            }
        }
    }
    // droiduin targets Android 15 / API 35 (minSdk freshness warning).
    let container_sdk = Some(35);
    // All-or-nothing preflight: plan every file before installing any.
    let plans = match install::plan_batch(&files, detect_arm_translation(), container_sdk) {
        Ok(p) => p,
        Err(errors) => {
            for e in &errors { eprintln!("error: {e}"); }
            return err(&format!(
                "batch refused: {} of {} file(s) bad — nothing installed",
                errors.len(), files.len()));
        }
    };
    if !dry {
        if let Err(e) = light_engine_ready() { return err(&e); }
    }
    let total = files.len();
    let mut ok = 0usize;
    for (i, (file, plan)) in files.iter().zip(plans.iter()).enumerate() {
        if total > 1 { println!("[{}/{}] {file}", i + 1, total); }
        for n in &plan.notes { println!("{n}"); }
        if !dry {
            if let Some(dir) = &plan.extract_dir {
                match install::extract_bundle(file, dir) {
                    Ok(written) => println!("extracted {} file(s) to {}", written.len(), dir.display()),
                    Err(e) => { eprintln!("error: {file}: {e}"); continue; }
                }
            }
        }
        let code = run_cmds(&plan.commands, dry);
        if code == 0 {
            ok += 1;
            if !dry {
                install::record_recent_install(file);
                if let Some(pkg) = &plan.package {
                    println!("installed {pkg} — launch: rustdroid launch {pkg}");
                }
            }
        } else if total > 1 {
            eprintln!("error: {file} failed (exit {code}) — continuing with the rest");
        }
    }
    if total > 1 {
        println!("batch: {ok}/{total} {}",
            if dry { "planned (dry-run, nothing installed)" } else { "installed" });
    }
    if ok == total { 0 } else { 1 }
}

fn err(msg: &str) -> i32 {
    eprintln!("error: {msg}");
    2
}

fn instance_cmd(args: &[String]) -> i32 {
    // `init` = create the default instance with the host-recommended preset.
    if args[0] == "init" {
        let host = detect_host();
        let preset = classify(host.ram_mb, host.cores, host.gpu_vendor.is_some()).preset();
        let mut a = vec!["instance".into(), "create".into(), "default".into(), "--preset".into(), preset.into()];
        a.extend_from_slice(&args[1..]);
        return instance_cmd(&a);
    }
    match args.get(1).map(|s| s.as_str()) {
        Some("create") => {
            let Some(name) = args.get(2) else { return err("usage: rustdroid instance create <name> [--preset low-end|mid|high]"); };
            let host = detect_host();
            let preset = flag(args, "--preset")
                .unwrap_or_else(|| classify(host.ram_mb, host.cores, host.gpu_vendor.is_some()).preset().into());
            let mut p = match Profile::preset(&preset, name, &host) {
                Ok(p) => p,
                Err(e) => return err(&e),
            };
            let num = |n: &str| flag(args, n).and_then(|v| v.parse::<u64>().ok());
            if let Some(v) = num("--width") { p.width = v as u32; }
            if let Some(v) = num("--height") { p.height = v as u32; }
            if let Some(v) = num("--fps") { p.fps = v as u32; }
            if let Some(v) = num("--ram-mb") {
                if v > rustdroid::RAM_BUDGET_MB {
                    return err(&format!("--ram-mb {v} exceeds the 2 GB hard budget (2048 MB max)"));
                }
                p.ram_mb = v;
            }
            if let Some(v) = num("--cpus") { p.cpus = v as usize; }
            if let Some(v) = flag(args, "--gpu") { p.gpu = v; }
            if let Some(v) = flag(args, "--resolution") {
                match tune::parse_resolution(&v)
                    .and_then(|(w, h, d)| tune::check_unlocked(&tune::HwCaps::from_host(&host), w, h).map(|()| (w, h, d))) {
                    Ok((w, h, _)) => { p.width = w; p.height = h; }
                    Err(e) => return err(&e),
                }
            }
            if let Err(e) = p.validate(Some(&host)) {
                return err(&e);
            }
            let path = instance_path(name);
            if let Some(dir) = path.parent() {
                if fs::create_dir_all(dir).is_err() {
                    return err("cannot create config directory");
                }
            }
            match fs::write(&path, p.to_conf()) {
                Ok(()) => {
                    println!("created instance '{}' preset={} {}x{} @{}fps ram={}MB cpus={} gpu={}",
                        p.name, p.preset, p.width, p.height, p.fps, p.ram_mb, p.cpus, p.gpu);
                    println!("config: {}", path.display());
                    if p.preset == "low-end" {
                        println!("low-end notes: one game at a time, droiduin first, lower in-game graphics first if FPS drops");
                    }
                    0
                }
                Err(e) => err(&format!("cannot write config: {e}")),
            }
        }
        Some("list") => {
            let dir = config_dir().join("instances");
            let mut names: Vec<String> = fs::read_dir(&dir)
                .map(|rd| rd.flatten().filter_map(|e| {
                    e.file_name().to_string_lossy().strip_suffix(".conf").map(|s| s.to_string())
                }).collect())
                .unwrap_or_default();
            names.sort();
            if names.is_empty() {
                println!("no instances yet — create one: rustdroid init");
            } else {
                for n in names {
                    match load_profile(&n) {
                        Ok(p) => println!("{:<16} preset={:<8} {}x{} @{}fps ram={}MB cpus={} gpu={}",
                            p.name, p.preset, p.width, p.height, p.fps, p.ram_mb, p.cpus, p.gpu),
                        Err(e) => println!("{n:<16} (broken config: {e})"),
                    }
                }
            }
            0
        }
        Some("show") => match args.get(2) {
            Some(name) => match load_profile(name) {
                Ok(p) => {
                    print!("{}", p.to_conf());
                    0
                }
                Err(e) => err(&e),
            },
            None => err("usage: rustdroid instance show <name>"),
        },
        _ => err("usage: rustdroid instance create|list|show ..."),
    }
}

fn keymap_cmd(args: &[String]) -> i32 {
    if args.get(1).map(|s| s.as_str()) == Some("run") {
        return keymap_run(args);
    }
    let (Some(sub), Some(file)) = (args.get(1), args.get(2)) else {
        return err("usage: rustdroid keymap validate|show|run <file.keymap>");
    };
    let text = match fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) => return err(&format!("cannot read {file}: {e}")),
    };
    match parse_keymap(&text) {
        Ok(bindings) => {
            if sub == "show" {
                for b in &bindings {
                    println!("{:<10} {:<12} x={:.2} y={:.2}{}", b.action, b.key, b.x, b.y,
                        b.radius.map(|r| format!(" radius={r:.2}")).unwrap_or_default());
                }
            }
            // Conflict warn: same key bound twice (bindings-as-data).
            for (i, a) in bindings.iter().enumerate() {
                for b in &bindings[i + 1..] {
                    if a.key == b.key {
                        println!("warning: key {} bound to both {} and {}", a.key, a.action, b.action);
                    }
                }
            }
            println!("keymap OK: {} bindings", bindings.len());
            0
        }
        Err(e) => err(&format!("invalid keymap: {e}")),
    }
}


fn doctor_json(host: &Host) -> String {
    let caps = tune::HwCaps::from_host(host);
    let rt = runtimes::detect_external();
    format!("{{\"wayland\":{},\"gpu\":{},\"droiduin\":{},\"apklayer\":{},\"sober\":{},\"cordial\":{},\"quadra\":{},\"nightcap\":{},\"nightcap_android\":{},\"ahl\":{},\"adb\":{},\"kvm\":{},\"ram_mb\":{},\"cores\":{},\"tier\":\"{}\",\"display_max\":{},\"unlocked\":[{}],\"translator\":{},\"vulkan_driver\":\"{}\",\"vulkan_hardware\":{},\"refresh_hz\":{},\"recommended_api\":\"{}\",\"ram_budget_mb\":{},\"low_ram\":{}}}",
        host.wayland, host.gpu_vendor.is_some(), rt.droiduin, rt.apklayer, rt.sober, rt.cordial, rt.quadra, rt.nightcap, rt.nightcap_android, rt.ahl,
        host.adb, host.kvm,
        host.ram_mb, host.cores, classify(host.ram_mb, host.cores, host.gpu_vendor.is_some()).preset(),
        caps.display_max.map(|(w, h)| format!("[{w},{h}]")).unwrap_or_else(|| "null".into()),
        caps.unlocked_labels().iter().map(|l| format!("\"{l}\"")).collect::<Vec<_>>().join(","),
        detect_arm_translation().map(|t| format!("\"{t}\"")).unwrap_or_else(|| "null".into()),
        host.vulkan.driver, host.vulkan.hardware,
        host.refresh_hz.map(|h| h.to_string()).unwrap_or_else(|| "null".into()),
        fps::recommended_api(host).0.label(),
        ram_budget_mb(host.ram_mb), host.ram_mb < 4096)
}

fn share_cmd(args: &[String], dry: bool) -> i32 {
    // Host folder only now (no Android /sdcard without full Android).
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_default();
    let dir = home.join("RustDroid-Shared");
    match args.get(1).map(|s| s.as_str()) {
        None | Some("status") => {
            println!("shared folder: {} ({})", dir.display(),
                if dir.is_dir() { "exists" } else { "not created yet" });
            println!("host-only folder for game files; light engines read APKs from anywhere.");
            if dir.is_dir() { 0 } else { 1 }
        }
        Some("setup") => {
            if dry {
                println!("$ mkdir -p {}", dir.display());
                println!("(dry-run: nothing executed)");
                return 0;
            }
            match fs::create_dir_all(&dir) {
                Ok(()) => { println!("shared folder ready: {}", dir.display()); 0 }
                Err(e) => err(&format!("cannot create {}: {e}", dir.display())),
            }
        }
        Some("undo") => {
            println!("undo keeps files: remove {} yourself if you want it gone (RustDroid never deletes your files).", dir.display());
            0
        }
        Some(other) => err(&format!("unknown share command '{other}' (status|setup|undo)")),
    }
}

fn engine_cmd(args: &[String]) -> i32 {
    match (args.get(1).map(|s| s.as_str()), args.get(2)) {
        (Some("recommend"), Some(path)) => {
            match router::analyze_apk_file(std::path::Path::new(path)) {
                Ok(facts) => {
                    let rec = router::recommend(&facts);
                    let memory = router::load_memory();
                    let remembered = facts.package.as_deref()
                        .and_then(|p| memory.get(p).map(|s| s.as_str()));
                    let mut rec = rec;
                    if remembered.is_some() {
                        rec.order = router::apply_memory(&rec, remembered);
                        rec.reasons.push(format!(
                            "remembered engine for this game: {} (per-game memory wins)",
                            remembered.unwrap()));
                    }
                    for l in router::recommend_lines(path, &facts, &rec) {
                        println!("{l}");
                    }
                    0
                }
                Err(e) => err(&e),
            }
        }
        _ => err("usage: rustdroid engine recommend <game.apk>"),
    }
}

fn runtime_cmd(args: &[String]) -> i32 {
    match args.get(1).map(|s| s.as_str()) {
        Some("verify") => match (args.get(2), args.get(3)) {
            (Some(file), Some(hash)) => match runtimes::verify_download(file, hash) {
                Ok(actual) => {
                    println!("SHA-256 OK: {file} = {actual}");
                    0
                }
                Err(e) => err(&e),
            },
            _ => err("usage: rustdroid runtime verify <file> <sha256-from-upstream>"),
        },
        Some("apklayer") => {
            let detected = runtimes::detect_external().apklayer;
            match args.get(2).map(|s| s.as_str()) {
                None => {
                    for l in runtimes::apklayer_plan(detected) { println!("{l}"); }
                    0
                }
                Some(action) => {
                    let dry = args.iter().any(|a| a == "--dry-run");
                    match runtimes::apklayer_command(action, args.get(3).map(|s| s.as_str()), detected) {
                        Ok(cmds) => run_cmds(&cmds, dry),
                        Err(e) => err(&e),
                    }
                }
            }
        }
        Some("droiduin") => {
            let detected = runtimes::detect_external().droiduin;
            match args.get(2).map(|s| s.as_str()) {
                None => {
                    for l in runtimes::droiduin_plan(detected) { println!("{l}"); }
                    0
                }
                Some(action) => {
                    let dry = args.iter().any(|a| a == "--dry-run");
                    let budget = ram_budget_mb(detect_host().ram_mb);
                    match runtimes::droiduin_command(action, args.get(3).map(|s| s.as_str()), detected, budget) {
                        Ok(cmds) => run_cmds(&cmds, dry),
                        Err(e) => err(&e),
                    }
                }
            }
        }
        Some("ahl") => {
            // Q18 info only: no launch wiring until same-game measured.
            for l in runtimes::ahl_lines(runtimes::detect_external().ahl) { println!("{l}"); }
            0
        }
        None => {
            for l in runtimes::runtime_lines(&runtimes::detect_external()) {
                println!("{l}");
            }
            0
        }
        Some(other) => err(&format!("unknown runtime command '{other}' (verify|apklayer|droiduin|ahl)")),
    }
}

fn fps_cmd(args: &[String]) -> i32 {
    let host = detect_host();
    let hz = match flag(args, "--hz") {
        Some(v) => match v.parse::<u32>() {
            Ok(h) if (30..=500).contains(&h) => h,
            _ => return err("--hz must be 30..500"),
        },
        None => host.refresh_hz.unwrap_or(60),
    };
    let choice = match flag(args, "--api") {
        Some(v) => match fps::GraphicsApi::parse(&v) {
            Ok(a) => a,
            Err(e) => return err(&e),
        },
        None => fps::GraphicsApi::Auto,
    };
    let api = fps::resolve_api(choice, &host);
    let undo = args.iter().any(|a| a == "--undo");
    let apply = args.iter().any(|a| a == "--apply");
    let (rec_api, why) = fps::recommended_api(&host);
    println!("RustDroid Max FPS: {} Hz target, {} renderer (recommended: {} — {})",
        hz, api.label(), rec_api.label(), why);
    println!("Vulkan driver: {} (ICDs: {}){}",
        host.vulkan.driver,
        if host.vulkan.icd_files.is_empty() { "none".into() } else { host.vulkan.icd_files.join(", ") },
        if host.vulkan.vulkaninfo { ", vulkaninfo present" } else { "" });
    println!("Panel refresh: {}", host.refresh_hz
        .map(|h| format!("{h} Hz (EDID)"))
        .unwrap_or_else(|| "unknown — assuming 60 Hz, override --hz".into()));
    for l in fps::fps_checklist(&host) { println!("{l}"); }
    for l in fps::fps_guidance(&host, hz, api) { println!("  {l}"); }
    // Roblox: raise the game's own framerate cap file (legit setting,
    // no FastFlag bypass — allowlist respected).
    if let Some(pkg) = flag(args, "--package") {
        if pkg == fps::ROBLOX_PKG {
            let home = env::var("HOME").unwrap_or_default();
            let candidates = fps::roblox_settings_candidates(&home);
            match candidates.first() {
                Some(path) => {
                    let cap = if hz >= 240 { 999 } else { hz.max(240) };
                    println!("Roblox cap file: {} -> FramerateCap={cap} (backup .bak; close Roblox first, it rewrites on exit)",
                        path.display());
                    if apply && !undo {
                        match fps::apply_roblox_cap(path, cap) {
                            Ok(old) => println!("Roblox FramerateCap {old} -> {cap} done"),
                            Err(e) => return err(&e),
                        }
                    }
                }
                None => println!("Roblox cap file not found yet — launch Roblox once (creates GlobalBasicSettings_13.xml), close it, re-run. In-game alternative: Settings > Max Frame Rate up to 240."),
            }
        } else {
            println!("Per-game cap: set {pkg} profile instead: rustdroid profile set {pkg} --max-fps --api {} --hz {hz}", api.label());
        }
    }
    let code = run_cmds(&fps::max_fps_commands(hz, api, undo), !apply);
    println!("guidance only: no guest props on light engines; set caps in-game / profile.");
    println!("Honest limit: light-engine FPS unproven until real-PC measured. Max FPS removes caps, it cannot create GPU power.");
    code
}

fn tune_cmd(args: &[String]) -> i32 {
    let name = flag(args, "--preset").unwrap_or_else(|| "potato".into());
    let preset = match tune::TunePreset::parse(&name) {
        Ok(p) => p,
        Err(e) => return err(&e),
    };
    let undo = args.iter().any(|a| a == "--undo");
    let apply = args.iter().any(|a| a == "--apply");
    let host = detect_host();
    let r = preset.resolution();
    println!("RustDroid tune: {} ({}x{} {}dpi {}fps cap){}", name, r.width, r.height, r.density, preset.fps(),
        if undo { " UNDO" } else { "" });
    println!("guidance only: set game window/in-game resolution to preset; one game at a time.");
    println!("No full Android: Play Integrity/banking/anti-cheat may refuse.");
    for l in tune::tune_guidance(&host) { println!("  {l}"); }
    let code = run_cmds(&tune::tune_commands(preset, undo), !apply);
    let _ = apply;
    code
}

fn resolution_cmd() -> i32 {
    let host = detect_host();
    let caps = tune::HwCaps::from_host(&host);
    println!("Display max: {}", caps.display_max
        .map(|(w, h)| format!("{w}x{h}")).unwrap_or_else(|| "unknown (assuming 1080p)".into()));
    for r in tune::LADDER {
        if caps.unlocked(r) {
            println!("  {:<6} {}x{}  {} dpi  unlocked", r.label, r.width, r.height, r.density);
        } else {
            println!("  {:<6} {}x{}  {} dpi  LOCKED - {}", r.label, r.width, r.height, r.density, caps.lock_reason(r));
        }
    }
    println!("Custom WxH 320x180..7680x4320 within the same hardware lock. Portrait swaps W/H.");
    println!("Android ceiling: 8K either orientation, 120-640 dpi; SurfaceFlinger caps at GPU max texture.");
    0
}

fn profile_cmd(args: &[String]) -> i32 {
    let (Some(sub), Some(package)) = (args.get(1).map(|s| s.as_str()), args.get(2)) else {
        return err("usage: rustdroid profile set|show <package>");
    };
    if !valid_package(package) {
        return err(&format!("'{package}' is not a package name (like com.example.game)"));
    }
    match sub {
        "show" => {
            match tune::load_game_profile(package) {
                Some(gp) => {
                    println!("{}: {}x{} {}dpi {}fps potato={} keymap={} max_fps={} api={} hz={}",
                        gp.package, gp.width, gp.height, gp.density, gp.fps, gp.potato,
                        if gp.keymap.is_empty() { "-" } else { &gp.keymap },
                        gp.max_fps, gp.api, gp.hz);
                    for c in gp.apply_commands() { println!("  $ {}", c.join(" ")); }
                }
                None => println!("no per-game profile for {package} (instance settings apply)"),
            }
            0
        }
        "set" => {
            let host = detect_host();
            let caps = tune::HwCaps::from_host(&host);
            let mut gp = tune::load_game_profile(package).unwrap_or(tune::GameProfile {
                package: package.clone(), width: 1280, height: 720, density: 213,
                fps: 60, potato: false, keymap: String::new(),
                max_fps: false, api: "auto".into(), hz: 0 });
            if args.iter().any(|a| a == "--potato") {
                gp.potato = true; gp.width = 960; gp.height = 540; gp.density = 180; gp.fps = 30;
            }
            if let Some(v) = flag(args, "--resolution") {
                match tune::parse_resolution(&v)
                    .and_then(|(w, h, d)| tune::check_unlocked(&caps, w, h).map(|()| (w, h, d))) {
                    Ok((w, h, d)) => { gp.width = w; gp.height = h; gp.density = d; }
                    Err(e) => return err(&e),
                }
            }
            if let Some(v) = flag(args, "--fps") {
                match v.parse::<u32>() {
                    Ok(f) if (15..=240).contains(&f) => gp.fps = f,
                    _ => return err("--fps must be 15..240"),
                }
            }
            if let Some(v) = flag(args, "--keymap") { gp.keymap = v; }
            if args.iter().any(|a| a == "--max-fps") { gp.max_fps = true; }
            if args.iter().any(|a| a == "--no-max-fps") { gp.max_fps = false; }
            if let Some(v) = flag(args, "--api") {
                match fps::GraphicsApi::parse(&v) {
                    Ok(a) => gp.api = a.label().into(),
                    Err(e) => return err(&e),
                }
            }
            if let Some(v) = flag(args, "--hz") {
                match v.parse::<u32>() {
                    Ok(h) if (30..=500).contains(&h) => gp.hz = h,
                    _ => return err("--hz must be 30..500"),
                }
            }
            match tune::save_game_profile(&gp) {
                Ok(path) => {
                    println!("saved {} ({}x{} {}dpi {}fps) -> {}", gp.package,
                        gp.width, gp.height, gp.density, gp.fps, path.display());
                    println!("applied automatically on: rustdroid launch {}", gp.package);
                    0
                }
                Err(e) => err(&e),
            }
        }
        other => err(&format!("unknown profile command '{other}' (set|show)")),
    }
}

// ---------- live keymap runner ----------

use rustdroid::engine::{
    parse_evdev, parse_getevent, parse_mock, DryRunInjector, Engine,
    Injector, Input, ShellInjector, Touch,
};
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Instant;

static STOP: AtomicBool = AtomicBool::new(false);
extern "C" fn on_signal(_sig: i32) {
    STOP.store(true, Ordering::SeqCst);
}

fn keymap_run(args: &[String]) -> i32 {
    let Some(file) = args.get(2) else {
        return err("usage: rustdroid keymap run <file.keymap> [--dry-run] [--mock events.txt] [--device /dev/input/eventX ...] [--via adb] [--touch-device /dev/input/eventN] [--touch-max 32767x32767]");
    };
    let dry = args.iter().any(|a| a == "--dry-run");
    let text = match fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) => return err(&format!("cannot read {file}: {e}")),
    };
    let bindings = match parse_keymap(&text) {
        Ok(b) => b,
        Err(e) => return err(&format!("invalid keymap: {e}")),
    };
    let mut engine = match Engine::from_bindings(&bindings) {
        Ok(e) => e,
        Err(e) => return err(&format!("keymap engine: {e}")),
    };
    let touch_dev = flag(args, "--touch-device").unwrap_or_else(|| "/dev/input/event2".into());
    let (mut max_x, mut max_y) = (32767, 32767);
    if let Some(m) = flag(args, "--touch-max") {
        if let Some((x, y)) = m.split_once('x') {
            max_x = x.parse().unwrap_or(max_x);
            max_y = y.parse().unwrap_or(max_y);
        }
    }

    // Mock source: synthetic events, exact sendevent output. Used by tests
    // and by --dry-run demos on machines with no input devices.
    if let Some(mock_file) = flag(args, "--mock") {
        let mock_text = match fs::read_to_string(&mock_file) {
            Ok(t) => t,
            Err(e) => return err(&format!("cannot read {mock_file}: {e}")),
        };
        let events = match parse_mock(&mock_text) {
            Ok(e) => e,
            Err(e) => return err(&e),
        };
        let mut inj = DryRunInjector::new(touch_dev, max_x, max_y, std::io::stdout());
        let mut out: Vec<Touch> = Vec::with_capacity(8);
        for (ev, now) in &events {
            out.clear();
            engine.handle(*ev, *now, &mut out);
            if !out.is_empty() {
                if let Err(e) = inj.send(&out) { return err(&format!("inject: {e}")); }
            }
        }
        out.clear();
        engine.release_all(&mut out);
        if !out.is_empty() {
            let _ = inj.send(&out);
        }
        eprintln!("mock run: {} input events, all touches released", events.len());
        return 0;
    }

    // Input devices: explicit --device (repeatable) or all /dev/input/event*.
    let mut devices: Vec<String> = Vec::new();
    for w in args.windows(2) {
        if w[0] == "--device" { devices.push(w[1].clone()); }
    }
    if devices.is_empty() {
        if let Ok(rd) = fs::read_dir("/dev/input") {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if name.starts_with("event") {
                    devices.push(format!("/dev/input/{name}"));
                }
            }
            devices.sort();
        }
    }
    if devices.is_empty() {
        return err("no input devices found (/dev/input/event*). On a real PC check permissions: user must be in the 'input' group (sudo usermod -aG input $USER, then re-login), or pass --device. For a dry demo: --mock events.txt");
    }

    // Injector: persistent shell, never per-tap spawn.
    let mut injector: Box<dyn Injector> = if dry {
        Box::new(DryRunInjector::new(touch_dev.clone(), max_x, max_y, std::io::stdout()))
    } else {
        let via = flag(args, "--via").unwrap_or_else(|| "adb".into());
        let cmd: Vec<String> = match via.as_str() {
            "adb" => vec!["adb".into(), "shell".into()],
            other => return err(&format!("--via must be adb, got {other} (light engines: use droiduin keymap editor or adb target)")),
        };
        // Best-effort touch-device discovery via adb getevent when the
        // user did not pin one; failure keeps the default + warning.
        let (dev, mx, my) = if flag(args, "--touch-device").is_none() {
            match Command::new("adb").args(["shell", "getevent", "-pl"]).output() {
                Ok(o) => parse_getevent(&String::from_utf8_lossy(&o.stdout))
                    .unwrap_or_else(|| {
                        eprintln!("warning: touch device not discovered, using {touch_dev} max {max_x}x{max_y} (override with --touch-device/--touch-max)");
                        (touch_dev.clone(), max_x, max_y)
                    }),
                Err(_) => {
                    eprintln!("warning: adb not available for discovery, using {touch_dev} max {max_x}x{max_y}");
                    (touch_dev.clone(), max_x, max_y)
                }
            }
        } else {
            (touch_dev.clone(), max_x, max_y)
        };
        eprintln!("injecting via persistent '{}' -> {dev} (max {mx}x{my})", cmd.join(" "));
        match ShellInjector::spawn(&cmd, dev, mx, my) {
            Ok(i) => Box::new(i),
            Err(e) => return err(&format!("cannot spawn {}: {e}", cmd.join(" "))),
        }
    };

    // One blocking reader thread per device; engine runs on this thread.
    // Idle = threads blocked in read(), main blocked on channel. No polling
    // except a 200 ms shutdown-flag check so Ctrl-C releases all touches.
    unsafe {
        libc_signal(2, on_signal as *const () as usize);  // SIGINT
        libc_signal(15, on_signal as *const () as usize); // SIGTERM
    }
    let (tx, rx) = mpsc::channel::<(Input, u64)>();
    let start = Instant::now();
    let mut opened = 0;
    for dev in &devices {
        match fs::File::open(dev) {
            Ok(mut f) => {
                opened += 1;
                let tx = tx.clone();
                std::thread::spawn(move || {
                    // REL_X/REL_Y accumulate until SYN_REPORT, then one move.
                    let mut buf = [0u8; 24 * 64];
                    let (mut dx, mut dy) = (0i32, 0i32);
                    loop {
                        match f.read(&mut buf) {
                            Ok(0) => break,
                            Ok(n) => {
                                let now = start.elapsed().as_millis() as u64;
                                for chunk in buf[..n].chunks_exact(24) {
                                    let Some((ty, code, value)) = parse_evdev(chunk) else { continue };
                                    match ty {
                                        1 if value == 0 || value == 1 => {
                                            if tx.send((Input::Key { code, down: value == 1 }, now)).is_err() { return; }
                                        }
                                        2 if code == 0 => dx += value,
                                        2 if code == 1 => dy += value,
                                        0 => {
                                            if dx != 0 || dy != 0 {
                                                if tx.send((Input::MouseMove { dx, dy }, now)).is_err() { return; }
                                                dx = 0; dy = 0;
                                            }
                                        }
                                        _ => {}
                                    }
                                }
                            }
                            Err(_) => break,
                        }
                    }
                });
            }
            Err(e) => eprintln!("warning: cannot open {dev}: {e} (input group?)"),
        }
    }
    drop(tx);
    if opened == 0 {
        return err("could not open any input device — check 'input' group membership / permissions");
    }
    eprintln!("keymap live on {opened} device(s){}. Ctrl-C stops and releases all touches.",
        if dry { " (dry-run: printing sendevent lines)" } else { "" });
    let mut out: Vec<Touch> = Vec::with_capacity(8);
    loop {
        if STOP.load(Ordering::SeqCst) { break; }
        match rx.recv_timeout(std::time::Duration::from_millis(200)) {
            Ok((ev, now)) => {
                out.clear();
                engine.handle(ev, now, &mut out);
                if !out.is_empty() {
                    if let Err(e) = injector.send(&out) {
                        eprintln!("injector error: {e}");
                        break;
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    out.clear();
    engine.release_all(&mut out);
    if !out.is_empty() {
        let _ = injector.send(&out);
    }
    eprintln!("stopped, all touches released");
    0
}

// Minimal libc signal() binding — std-only, no signal-hook crate.
unsafe fn libc_signal(sig: i32, handler: usize) {
    extern "C" { fn signal(signum: i32, handler: usize) -> usize; }
    signal(sig, handler);
}
