//! GUI state + layout, pure and headless-testable. The X11 renderer in
//! rustdroid-gui only draws `widgets()` + `content_lines()` and forwards
//! clicks/keys here. No polling: state changes only on user events.

use crate::engine::Engine;
use crate::icon::{load_or_extract_icon, IconImage};
use crate::install::{install_kind, load_recent_installs};
use crate::{cmd_launch, cmd_start, cmd_status, cmd_stop, detect_arm_translation, detect_host,
            doctor_lines, light_engine_ready, list_instances, load_profile, parse_keymap, run_cmds_capture, SESSION_NOT_RUNNING,
            save_profile, serialize_keymap, valid_package, Binding, Profile, cmd_app_list};

pub fn downloads_lines() -> Vec<String> {
    vec![
        "Downloads: no Play Store / Google sign-in (no full Android).".into(),
        "Use microG + Aurora Store + F-Droid APKs in droiduin/apklayer,".into(),
        "or install game files directly: Install tab / rustdroid install <game.apk>".into(),
        "Roblox: Sober (lightest proven) or Cordial - both unofficial, ban-risk warning, external.".into(),
    ]
}
pub fn light_setup_lines() -> Vec<String> {
    let rt = crate::runtimes::detect_external();
    let mut out = vec![
        "1.   Install droiduin (light default, +~190 MiB RAM measured)".into(),
        "2.   Optional: apklayer compat fallback (heavy, +~1.6 GiB RAM)".into(),
        "3.   Roblox only: Sober or Cordial (external)".into(),
        "4.   Downloads via microG + Aurora Store + F-Droid, or APK files".into(),
        format!("droiduin: {}   apklayer: {}   Sober: {}",
            if rt.droiduin { "detected" } else { "not installed" },
            if rt.apklayer { "detected" } else { "not installed" },
            if rt.sober { "detected" } else { "not installed" }),
    ];
    out.extend(crate::runtimes::droiduin_plan(rt.droiduin));
    out
}
use std::fs;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab { Play, Install, Keymap, Settings }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field { InstanceName, ApkPath, Package, KeymapPath }

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Tab(Tab), RefreshDoctor, Preset(usize), CreateInstance, SelectInstance(usize),
    ToggleDryRun, Start, Stop, Status, Install, Launch, Browse, RecentInstall(usize),
    RefreshGoogle, OpenPlayStore, ShowAndroidId, GoogleSetup, ImageChoiceSel(bool),
    LoadKeymap, ValidateKeymap, SaveKeymap, SelectBinding(usize),
    PlayBig, StopBig, TunePotato, TuneUndo, Resolution(usize), ToggleAdvanced,
    TranslatorInfo, LiteInfo,
    OpenSetup, CloseSetup, RunSetup, ToggleSetupDetails, SetupTranslator(usize),
    CycleResolution, Screenshot, MuteToggle, ToggleFullscreen, RuntimeInfo,
    ToggleMaxFps, ApiSel(usize), CancelJob, AddGame,
    CheckUpdates, ApplyUpdate, ToggleAutoUpdate, ListApps,
    EditX(f32), EditY(f32), EditR(f32), Focus(Field),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect { pub x: i32, pub y: i32, pub w: i32, pub h: i32 }
impl Rect {
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind { Nav, Button, Primary, Card, Tile, Chip, Field, Row, Tool, Pill, Switch, Segment }

#[derive(Clone, Debug)]
pub struct Widget {
    pub rect: Rect,
    pub label: String,
    pub sub: String,   // secondary line on cards/tiles
    pub badge: String, // small pill text (engine, RAM, format)
    pub kind: Kind,
    pub action: Action,
    pub active: bool, // selected tab/preset/row, checkbox on, focused field
    pub icon: &'static str, // drawn vector glyph in renderer
    pub primary: bool,
    pub disabled: bool,
}
impl Widget {
    pub fn new(rect: Rect, label: &str, action: Action) -> Widget {
        Widget { rect, label: label.into(), sub: String::new(), badge: String::new(),
            kind: Kind::Button, action, active: false, icon: "none",
            primary: false, disabled: false }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineStyle { Hero, HeroAccent, Title, Heading, Body, Muted, Small, Pass, Warn, Fail, Mono, Accent }
#[derive(Clone, Debug)]
pub struct ContentLine { pub x: i32, pub y: i32, pub text: String, pub style: LineStyle }
impl ContentLine {
    fn new(x: i32, y: i32, text: String, style: LineStyle) -> Self { Self { x, y, text, style } }
}

pub const PRESETS: [&str; 4] = ["potato", "low-end", "mid", "high"];

pub struct App {
    pub tab: Tab,
    pub doctor: Vec<String>,
    pub ready: bool,
    pub instances: Vec<String>,
    pub selected_instance: Option<usize>,
    pub selected_game: usize, // roster selection (recent installs)
    pub instance_config: String,
    pub new_name: String,
    pub preset_idx: usize,
    pub apk_path: String,
    pub package: String,
    pub dry_run: bool, // Preview only: USER choice, persisted, never auto-flipped
    pub engine_present: bool,
    pub log: Vec<String>,
    pub keymap_path: String,
    pub bindings: Vec<Binding>,
    pub selected_binding: Option<usize>,
    pub focus: Option<Field>,
    pub status: String,
    pub busy: bool,
    pub progress_stage: String,
    pub progress_pct: Option<f32>,
    pub progress_frame: u64,
    pub job_rx: Option<std::sync::mpsc::Receiver<JobMsg>>,
    pub job_cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub jobs_enabled: bool, // false in tests/demo: never download/pick
    pub google_lines: Vec<String>,
    pub recent: Vec<String>,
    /// Real extracted game logos aligned with `recent` (None = labelled initials fallback).
    pub icons: Vec<Option<IconImage>>,
    pub icon_notes: Vec<String>,
    pub advanced: bool,
    pub resolution_idx: usize,
    pub caps: crate::tune::HwCaps,
    pub focus_widget: usize,
    pub focus_visible: bool,
    // v0.5 one-click setup wizard
    pub setup_open: bool,
    pub setup_details: bool,
    pub setup_log: Vec<String>,
    pub setup_phase: SetupPhase,
    pub translator_idx: usize, // setup engine choice 0 droiduin 1 apklayer 2 sober
    pub engine_pinned: bool, // user clicked an engine segment: it goes first
    // v0.6 Max FPS + Vulkan-first
    pub max_fps: bool,
    pub api_idx: usize, // 0 auto, 1 vulkan, 2 gles
    pub refresh_hz: u32,
    pub vulkan_driver: String,
    // v0.6.1 real fullscreen (EWMH _NET_WM_STATE_FULLSCREEN via renderer)
    pub fullscreen: bool,
    // auto-updater
    pub auto_update: bool,
    pub update_available: Option<String>,
    pub update_manifest: Option<crate::update::Manifest>,
    /// Persistent updater outcome shown inside Settings. The generic
    /// status line sits behind the Dock, so update results must never
    /// live only there (Rusty: checking flashed, then disappeared).
    pub update_status: String,
    pub update_failed: bool,
    pub update_in_flight: bool,
    pub update_applying: bool,
    pub pending_install: Option<String>,
    pub muted: bool,
    pub setup_return_tab: Tab,
    pub install_in_flight: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetupPhase { Welcome, Done, Failed }

pub enum JobMsg {
    Progress(String, Option<f32>),
    Done(Result<JobOutcome, String>),
}
#[derive(Default)]
pub struct JobOutcome {
    pub message: String,
    pub log: Vec<String>,
    pub package: Option<String>,
    pub engine: Option<String>, // winning launch engine (selector follows it)
    pub installed_file: Option<String>,
    pub picked_file: Option<String>,
    pub setup_done: bool,
    pub preview: bool,
    pub update_manifest: Option<crate::update::Manifest>,
    pub update_checked: bool,
}

pub fn preview_choice_path() -> std::path::PathBuf {
    crate::config_dir().join("preview.conf")
}
pub fn load_preview_choice() -> bool {
    // Default OFF: Install really installs. Only an explicit saved
    // user choice turns Preview on.
    std::fs::read_to_string(preview_choice_path())
        .map(|t| t.lines().any(|l| l.trim() == "preview=on"))
        .unwrap_or(false)
}
pub fn save_preview_choice(on: bool) {
    let path = preview_choice_path();
    if let Some(dir) = path.parent() { let _ = std::fs::create_dir_all(dir); }
    let _ = std::fs::write(&path, if on { "preview=on\n" } else { "preview=off\n" });
}

pub fn prefs_path() -> std::path::PathBuf { crate::config_dir().join("prefs.conf") }
impl App {
    pub fn save_prefs(&self) {
        let path = prefs_path();
        if let Some(d) = path.parent() { let _ = fs::create_dir_all(d); }
        let _ = fs::write(&path, format!("preset={}\nresolution={}\napi={}\nmax_fps={}\nadvanced={}\n",
            self.preset_idx, self.resolution_idx, self.api_idx,
            if self.max_fps {"on"} else {"off"}, if self.advanced {"on"} else {"off"}));
    }
    pub fn load_prefs(&mut self) {
        if let Ok(t) = fs::read_to_string(prefs_path()) {
            for l in t.lines() {
                let mut it = l.splitn(2, '=');
                match (it.next(), it.next()) {
                    (Some("preset"), Some(v)) => if let Ok(n)=v.parse::<usize>() { self.preset_idx=n.min(3); },
                    (Some("resolution"), Some(v)) => if let Ok(n)=v.parse::<usize>() { if n < crate::tune::LADDER.len() { self.resolution_idx=n; } },
                    (Some("api"), Some(v)) => if let Ok(n)=v.parse::<usize>() { self.api_idx=n.min(2); },
                    (Some("max_fps"), Some(v)) => self.max_fps = v=="on",
                    (Some("advanced"), Some(v)) => self.advanced = v=="on",
                    _ => {}
                }
            }
        }
    }

    /// No filesystem access — for tests and first paint.
    pub fn blank() -> App {
        App {
            tab: Tab::Play, doctor: Vec::new(), ready: false,
            instances: Vec::new(), selected_instance: None, selected_game: 0, instance_config: String::new(),
            new_name: "default".into(), preset_idx: 1,
            apk_path: String::new(), package: String::new(),
            dry_run: false, engine_present: false, log: Vec::new(),
            keymap_path: "keymaps/fps-default.keymap".into(),
            bindings: Vec::new(), selected_binding: None,
            focus: None, status: String::new(),
            busy: false, progress_stage: String::new(), progress_pct: None,
            progress_frame: 0, job_rx: None,
            job_cancel: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            jobs_enabled: false,
            google_lines: downloads_lines(),
            recent: Vec::new(), icons: Vec::new(), icon_notes: Vec::new(), advanced: false,
            resolution_idx: 5, // 720p
            caps: crate::tune::HwCaps { display_max: Some((1920, 1080)),
                gpu_max_texture: Some(8192), ram_mb: 8192, gpu: true },
            focus_widget: 0, focus_visible: false,
            setup_open: false,
            setup_details: false, setup_log: Vec::new(),
            setup_phase: SetupPhase::Welcome, translator_idx: 0, engine_pinned: false,
            max_fps: false, api_idx: 0, refresh_hz: 60,
            vulkan_driver: "unknown".into(), fullscreen: false,
            auto_update: true, update_available: None, update_manifest: None,
            update_status: "Updates: not checked yet".into(),
            update_failed: false, update_in_flight: false, update_applying: false,
            pending_install: None, install_in_flight: false, muted: false, setup_return_tab: Tab::Play,
        }
    }

    pub fn new() -> App {
        let mut app = App::blank();
        app.jobs_enabled = true;
        app.refresh_doctor();
        app.dry_run = load_preview_choice(); app.load_prefs(); // user choice, default OFF (real install)
        app.refresh_instances();
        app.recent = load_recent_installs();
        app.refresh_icons();
        app.load_keymap();
        let host = detect_host();
        app.refresh_hz = host.refresh_hz.unwrap_or(60);
        app.vulkan_driver = host.vulkan.driver.to_string();
        // First run: light setup first if no engine installed.
        app.setup_open = !host.droiduin && !host.apklayer;
        app.auto_update = crate::update::load_config().auto_check;
        if app.auto_update { app.check_updates(); }
        app
    }

    pub fn api_choice(&self) -> crate::fps::GraphicsApi {
        match self.api_idx {
            1 => crate::fps::GraphicsApi::Vulkan,
            2 => crate::fps::GraphicsApi::Gles,
            _ => crate::fps::GraphicsApi::Vulkan, // auto = Vulkan-first
        }
    }

    pub fn engine_choice_label(&self) -> &'static str {
        match self.translator_idx {
            1 => "apklayer compat fallback",
            2 => "Sober/Cordial Roblox",
            _ => "droiduin light default",
        }
    }

    fn run_setup(&mut self) {
        // Real setup (Rusty: instructions-only was a bug): pinned
        // download -> SHA-256 verify -> system install prompt, on a
        // worker thread with a loading bar + cancel.
        if self.busy { self.status = "Already working - wait or Cancel".into(); return; }
        self.setup_details = true;
        if !self.jobs_enabled {
            self.setup_log = light_setup_lines().into_iter().take(16).collect();
            self.status = "Setup ready - press Set up RustDroid to download + install droiduin".into();
            return;
        }
        self.setup_log = vec!["Starting setup...".into()];
        self.start_job("Setting up RustDroid", |progress, cancel| {
            crate::jobs::run_droiduin_setup(progress, cancel).map(|message| JobOutcome {
                message, setup_done: true, ..Default::default() })
        });
    }

    fn start_job<F>(&mut self, label: &str, work: F)
    where F: FnOnce(&mut dyn FnMut(&str, Option<f32>),
                    &std::sync::atomic::AtomicBool)
                    -> Result<JobOutcome, String> + Send + 'static {
        let (tx, rx) = std::sync::mpsc::channel::<JobMsg>();
        self.job_cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let cancel = self.job_cancel.clone();
        self.busy = true;
        self.progress_stage = label.into();
        self.progress_pct = None;
        self.progress_frame = 0;
        self.status = format!("{label}...");
        self.job_rx = Some(rx);
        if !self.jobs_enabled {
            // Tests/demo: run inline (dry-run plans only; setup/picker
            // are guarded by callers) so clicks stay deterministic.
            let tx2 = tx.clone();
            let mut progress = move |stage: &str, pct: Option<f32>| {
                let _ = tx2.send(JobMsg::Progress(stage.to_string(), pct));
            };
            let result = work(&mut progress, &cancel);
            let _ = tx.send(JobMsg::Done(result));
            self.poll_job();
            return;
        }
        std::thread::spawn(move || {
            let tx2 = tx.clone();
            let mut progress = move |stage: &str, pct: Option<f32>| {
                let _ = tx2.send(JobMsg::Progress(stage.to_string(), pct));
            };
            let result = work(&mut progress, &cancel);
            let _ = tx.send(JobMsg::Done(result));
        });
    }

    /// Called by the renderer loop while busy (animated loading bar).
    /// Returns true when a repaint is needed.
    pub fn poll_job(&mut self) -> bool {
        if !self.busy { return false; }
        self.progress_frame = self.progress_frame.wrapping_add(1);
        let mut done: Option<Result<JobOutcome, String>> = None;
        if let Some(rx) = &self.job_rx {
            loop {
                match rx.try_recv() {
                    Ok(JobMsg::Progress(stage, pct)) => {
                        self.progress_stage = stage.clone();
                        self.progress_pct = pct;
                        self.status = match pct {
                            Some(p) => format!("{stage} - {p:.0}%"),
                            None => format!("{stage}..."),
                        };
                    }
                    Ok(JobMsg::Done(r)) => { done = Some(r); break; }
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        done = Some(Err("worker stopped unexpectedly - try again".into()));
                        break;
                    }
                }
            }
        }
        if let Some(result) = done {
            self.busy = false;
            self.job_rx = None;
            self.progress_pct = None;
            match result {
                Ok(out) => {
                    self.status = out.message.clone();
                    if !out.log.is_empty() {
                        self.log = out.log.into_iter().take(14).collect();
                    }
                    if out.update_checked {
                        self.update_manifest = out.update_manifest.clone();
                        self.update_available = out.update_manifest.as_ref().map(|m| m.version.clone());
                        self.update_status = out.message.clone();
                        self.update_failed = false;
                        self.update_in_flight = false;
                        self.update_applying = false;
                    }
                    if out.setup_done {
                        self.setup_phase = SetupPhase::Done;
                        self.setup_log = vec![out.message.clone()];
                        self.refresh_doctor();
                        if crate::light_engine_ready().is_ok() {
                            if let Some(file) = self.pending_install.take() {
                                self.apk_path = file;
                                self.setup_open = false;
                                self.tab = Tab::Install;
                                self.status = "Engine ready - installing your game now".into();
                                self.install_file();
                                return true;
                            }
                        }
                    }
                    if out.preview {
                        // Preview is NOT an install: stay on Install,
                        // never kick home, never refresh library.
                        self.tab = Tab::Install;
                        self.install_in_flight = false;
                    }
                    if let Some(pkg) = out.package {
                        self.package = pkg;
                        // New game: remembered winner goes first again.
                        self.engine_pinned = false;
                        if let Some(e) = crate::router::load_memory().get(&self.package) {
                            self.translator_idx = if e == "apklayer" { 1 } else { 0 };
                        }
                    }
                    if let Some(e) = out.engine {
                        self.translator_idx = if e == "apklayer" { 1 } else { 0 };
                        self.engine_pinned = false; // winner is remembered now
                    }
                    if out.installed_file.is_some() {
                        self.install_in_flight = false;
                        self.recent = load_recent_installs();
                        self.refresh_icons();
                        self.selected_game = 0;
                        self.tab = Tab::Play;
                        self.setup_open = false;
                    }
                    if let Some(file) = out.picked_file {
                        self.apk_path = file;
                        self.install_file();
                    }
                }
                Err(e) => {
                    self.status = e.clone();
                    self.log = vec![e.clone()];
                    if self.update_in_flight {
                        // Plain, persistent, retryable: never let a
                        // failed check vanish with the loading overlay.
                        let what = if self.update_applying { "Update" } else { "Update check" };
                        self.update_status = if e.to_lowercase().contains("cancel") {
                            format!("{what} cancelled - press Retry update check")
                        } else if e.to_lowercase().contains("rate limit") {
                            format!("{what} failed: {e}")
                        } else {
                            format!("{what} failed: {e} Press Retry update check.")
                        };
                        self.update_failed = true;
                        self.update_in_flight = false;
                        self.update_applying = false;
                    }
                    if self.install_in_flight {
                        // Install errors stay visible on Install tab.
                        self.tab = Tab::Install;
                        self.install_in_flight = false;
                    }
                    if self.setup_open {
                        self.setup_phase = SetupPhase::Failed;
                        self.setup_log = vec![e];
                    }
                }
            }
        }
        true
    }

    fn check_updates(&mut self) {
        if self.busy {
            self.update_status = "Working - wait for the loading bar, or Cancel".into();
            return;
        }
        if !self.jobs_enabled {
            self.status = "Check for Updates ready - press it in the real app".into();
            self.update_status = self.status.clone();
            return;
        }
        self.update_in_flight = true;
        self.update_applying = false;
        self.update_failed = false;
        self.update_status = "Checking for updates...".into();
        let url = crate::update::load_config().url;
        self.start_job("Checking for updates", move |progress, cancel| {
            match crate::update::check(&url, progress, cancel)? {
                Some(m) => Ok(JobOutcome {
                    message: format!("Update {} available - press Update now", m.version),
                    update_manifest: Some(m), update_checked: true, ..Default::default() }),
                None => Ok(JobOutcome {
                    message: format!("RustDroid {} is up to date", crate::update::CURRENT_VERSION),
                    update_checked: true, ..Default::default() }),
            }
        });
    }
    fn apply_update(&mut self) {
        if self.busy {
            self.update_status = "Working - wait for the loading bar, or Cancel".into();
            return;
        }
        let Some(m) = self.update_manifest.clone() else {
            self.check_updates();
            return;
        };
        if !self.jobs_enabled {
            self.status = format!("Update {} ready - press Update now in the real app", m.version);
            self.update_status = self.status.clone();
            return;
        }
        self.update_in_flight = true;
        self.update_applying = true;
        self.update_failed = false;
        self.update_status = format!("Downloading RustDroid {} update...", m.version);
        self.start_job("Updating RustDroid", move |progress, cancel| {
            crate::update::apply(&m, progress, cancel).map(|message| JobOutcome {
                message, update_checked: true, ..Default::default() })
        });
    }
    fn cancel_job(&mut self) {
        if self.busy {
            self.job_cancel.store(true, std::sync::atomic::Ordering::SeqCst);
            self.progress_stage = "Cancelling".into();
            self.status = "Cancelling...".into();
        }
    }

    pub fn refresh_doctor(&mut self) {
        let host = detect_host();
        self.caps = crate::tune::HwCaps::from_host(&host);
        self.engine_present = host.droiduin || host.apklayer;
        let (lines, ready) = doctor_lines(&host);
        self.doctor = lines;
        self.ready = ready;
        if self.google_lines.is_empty() {
            self.google_lines = downloads_lines();
        }
    }

    pub fn refresh_google(&mut self) {
        self.google_lines = downloads_lines();
        self.status = "No Play Store/Google sign-in — microG + Aurora + F-Droid route".into();
    }

    pub fn refresh_instances(&mut self) {
        self.instances = list_instances();
        if self.selected_instance.map(|i| i >= self.instances.len()).unwrap_or(false) {
            self.selected_instance = None;
            self.instance_config.clear();
        }
    }

    pub fn load_keymap(&mut self) {
        match fs::read_to_string(&self.keymap_path) {
            Ok(text) => match parse_keymap(&text) {
                Ok(b) => {
                    self.status = format!("keymap loaded: {} bindings", b.len());
                    self.bindings = b;
                    self.selected_binding = if self.bindings.is_empty() { None } else { Some(0) };
                }
                Err(e) => self.status = format!("keymap error: {e}"),
            },
            Err(e) => self.status = format!("cannot read {}: {e}", self.keymap_path),
        }
    }

    fn field_mut(&mut self, f: Field) -> &mut String {
        match f {
            Field::InstanceName => &mut self.new_name,
            Field::ApkPath => &mut self.apk_path,
            Field::Package => &mut self.package,
            Field::KeymapPath => &mut self.keymap_path,
        }
    }

    pub fn type_char(&mut self, c: char) {
        if let Some(f) = self.focus {
            if c.is_ascii_graphic() || c == ' ' {
                self.field_mut(f).push(c);
            }
        }
    }
    pub fn backspace(&mut self) {
        if let Some(f) = self.focus {
            self.field_mut(f).pop();
        }
    }

    /// Full keyboard path: Tab moves visible focus, Enter activates.
    pub fn key_next(&mut self) {
        let n = self.widgets().len();
        if n > 0 { self.focus_widget = (self.focus_widget + 1) % n; }
        self.focus_visible = true;
    }
    pub fn key_activate(&mut self) {
        let widgets = self.widgets();
        if let Some(w) = widgets.get(self.focus_widget) {
            if !w.disabled { self.apply(w.action); }
        }
    }
    /// Renderer watches `fullscreen` and sends the EWMH state change;
    /// state logic stays headless-testable here.
    pub fn toggle_fullscreen(&mut self) {
        self.fullscreen = !self.fullscreen;
        self.status = if self.fullscreen {
            "Full screen ON - press F11 or Esc to leave".into()
        } else {
            "Full screen OFF".into()
        };
    }
    /// Esc leaves fullscreen; returns true if it did.
    pub fn exit_fullscreen(&mut self) -> bool {
        if self.fullscreen {
            self.fullscreen = false;
            self.status = "Full screen OFF".into();
            true
        } else { false }
    }
    pub fn click(&mut self, x: i32, y: i32) {
        self.focus_visible = false;
        let hit = self.widgets().into_iter().rev().find(|w| w.rect.contains(x, y));
        if let Some(w) = hit {
            if w.disabled {
                self.status = format!("{} — not available on this PC", w.label);
            } else {
                self.apply(w.action);
            }
        }
    }

    pub fn apply(&mut self, action: Action) {
        if self.busy && action != Action::CancelJob {
            self.status = "Working - wait for the loading bar, or Cancel".into();
            return;
        }
        match action {
            Action::CancelJob => self.cancel_job(),
            Action::AddGame => {
                // One click: picker opens, chosen file installs itself.
                self.tab = Tab::Install;
                self.browse_file();
            }
            Action::Tab(t) => { self.tab = t; self.focus = None; }
            Action::Focus(f) => self.focus = Some(f),
            Action::RefreshDoctor => {
                self.refresh_doctor();
                self.status = if self.ready { "doctor: READY".into() } else { "doctor: NOT READY - Preview toggle stays your choice".into() };
            }
            Action::Preset(i) => { self.preset_idx = i.min(3); self.save_prefs(); self.status = format!("Preset: {}", PRESETS[self.preset_idx]); }
            Action::CreateInstance => self.create_instance(),
            Action::SelectInstance(i) => {
                self.selected_instance = Some(i);
                if let Some(name) = self.instances.get(i).cloned() {
                    self.instance_config = load_profile(&name)
                        .map(|p| p.to_conf())
                        .unwrap_or_else(|e| e);
                }
            }
            Action::ToggleDryRun => {
                // User control always: never locked, never auto-flipped.
                self.dry_run = !self.dry_run;
                save_preview_choice(self.dry_run);
                self.status = if self.dry_run {
                    "Preview only ON - Install shows the plan, installs nothing".into()
                } else if self.engine_present {
                    "Preview only OFF - Install really installs".into()
                } else {
                    "Preview only OFF - no engine yet, Install asks Set up RustDroid first".into()
                };
            }
            Action::Start => {
                let name = self.selected_instance
                    .and_then(|i| self.instances.get(i).cloned())
                    .unwrap_or_else(|| "default".into());
                match load_profile(&name) {
                    Ok(p) => self.run(cmd_start(&p)),
                    Err(e) => self.log = vec![e],
                }
            }
            Action::Stop => self.run(cmd_stop()),
            Action::Status => self.run(cmd_status()),
            Action::Install => self.install_file(),
            Action::Browse => self.browse_file(),
            Action::RecentInstall(i) => {
                if let Some(path) = self.recent.get(i).cloned() {
                    self.selected_game = i;
                    self.apk_path = path;
                    self.status = "recent install selected — press Install".into();
                }
            }
            Action::RefreshGoogle => self.refresh_google(),
            Action::OpenPlayStore => {
                self.google_lines = downloads_lines();
                self.status = "Downloads: microG + Aurora Store + F-Droid (no Play Store)".into();
            }
            Action::ShowAndroidId => {
                self.google_lines = downloads_lines();
                self.status = "No Android ID / Google registration without full Android".into();
            }
            Action::GoogleSetup => {
                self.google_lines = downloads_lines();
                self.status = "Downloads: microG + Aurora Store + F-Droid (no Play Store)".into();
            }
            Action::ImageChoiceSel(latest) => {
                self.translator_idx = if latest { 0 } else { 1 };
                self.engine_pinned = true;
                self.status = self.engine_choice_label().into();
                self.setup_log = light_setup_lines().into_iter().take(16).collect();
            }
            Action::Launch => {
                if valid_package(&self.package) {
                    if !self.dry_run && !self.session_ok() {
                        self.log = vec![SESSION_NOT_RUNNING.into()];
                        return;
                    }
                    let pkg = self.package.clone();
                    self.run(cmd_launch(&pkg));
                } else {
                    self.log = vec!["enter a package name like com.example.game".into()];
                }
            }
            Action::LoadKeymap => self.load_keymap(),
            Action::ValidateKeymap => {
                self.status = match parse_keymap(&serialize_keymap(&self.bindings))
                    .and_then(|b| Engine::from_bindings(&b).map(|_| b.len()))
                {
                    Ok(n) => format!("keymap valid: {n} bindings, engine accepts it"),
                    Err(e) => format!("keymap invalid: {e}"),
                };
            }
            Action::SaveKeymap => {
                let text = serialize_keymap(&self.bindings);
                self.status = match parse_keymap(&text) {
                    Ok(_) => match fs::write(&self.keymap_path, text) {
                        Ok(()) => format!("saved {}", self.keymap_path),
                        Err(e) => format!("save failed: {e}"),
                    },
                    Err(e) => format!("not saved, invalid: {e}"),
                };
            }
            Action::SelectBinding(i) => {
                self.selected_binding = Some(i);
                self.status = self.bindings.get(i)
                    .map(|b| format!("Selected {} {} - Left/Right/Up/Down move it", b.action, b.key))
                    .unwrap_or_else(|| "Binding no longer exists - press Load".into());
            }
            Action::PlayBig => {
                // One big button: launch package on the first engine;
                // if it fails, the other engine is tried once
                // (labelled, never silent) and the winner is
                // remembered for this game (Q10 GUI part, v0.7.12).
                let name = self.selected_instance
                    .and_then(|i| self.instances.get(i).cloned())
                    .unwrap_or_else(|| "default".into());
                // No legacy instance profile needed: light engines
                // launch directly (cmd_start ignores the profile).
                // Missing profile used to block START into setup.
                if !self.ready && !self.dry_run && self.jobs_enabled {
                    self.status = "Light setup first — install droiduin".into();
                    self.setup_open = true;
                    return;
                }
                {
                    let p = load_profile(&name).unwrap_or(crate::Profile {
                        name: name.clone(), preset: "low-end".into(),
                        width: 1280, height: 720, fps: 60,
                        ram_mb: 2048, cpus: 2, gpu: "host".into(),
                    });
                    {
                        let mut pre = cmd_start(&p);
                        let pkg = self.package.clone();
                        let order: Vec<&'static str> = if valid_package(&pkg) {
                            if let Some(gp) = crate::tune::load_game_profile(&pkg) {
                                pre.extend(gp.apply_commands());
                            }
                            let remembered = crate::router::load_memory()
                                .get(&pkg).cloned();
                            crate::router::gui_launch_order(
                                self.translator_idx, self.engine_pinned,
                                remembered.as_deref())
                        } else { Vec::new() };
                        let first = order.first().copied().unwrap_or("droiduin");
                        let order_label = if order.len() > 1 {
                            format!("{first}, {} fallback", order[1])
                        } else { first.to_string() };
                        if self.dry_run || !self.jobs_enabled {
                            // Preview: show exact order, run nothing.
                            let (_c, mut lines) = run_cmds_capture(&pre, true);
                            for (n, e) in order.iter().enumerate() {
                                if n > 0 {
                                    lines.push(format!(
                                        "fallback if {} fails (labelled, winner remembered):",
                                        order[n - 1]));
                                }
                                let (_c, l) = run_cmds_capture(
                                    &crate::cmd_launch_engine(e, &pkg), true);
                                lines.extend(l);
                            }
                            self.log = lines.into_iter().take(14).collect();
                        } else {
                            // Launch on a worker with loading bar - never freeze UI.
                            self.start_job("Starting game", move |progress, cancel| {
                                progress("Starting game", None);
                                let mut log = Vec::new();
                                for cmd in &pre {
                                    log.push(format!("$ {}", cmd.join(" ")));
                                    let out = crate::jobs::run_cancellable(cmd, cancel)?;
                                    if !out.trim().is_empty() { log.push(out); }
                                }
                                if order.is_empty() {
                                    return Ok(JobOutcome {
                                        message: "Engine checked - type a package, then START".into(),
                                        log, ..Default::default() });
                                }
                                let mut errors = Vec::new();
                                for (n, e) in order.iter().enumerate() {
                                    if *e == "apklayer" && !crate::in_path("systemd-run") {
                                        // RAM cap cannot be enforced: skip
                                        // this engine, still try the other.
                                        log.push("apklayer skipped: no systemd-run to enforce the RAM cap".into());
                                        errors.push("apklayer skipped (no systemd-run RAM cap)".to_string());
                                        continue;
                                    }
                                    if n > 0 {
                                        progress(&format!("Fallback: trying {e}"), None);
                                        log.push(format!(
                                            "{} failed - falling back to {e}", order[n - 1]));
                                    } else {
                                        progress(&format!("Starting game ({e})"), None);
                                    }
                                    let mut failed = None;
                                    for cmd in crate::cmd_launch_engine(e, &pkg) {
                                        log.push(format!("$ {}", cmd.join(" ")));
                                        match crate::jobs::run_cancellable(&cmd, cancel) {
                                            Ok(out) => {
                                                if !out.trim().is_empty() { log.push(out); }
                                            }
                                            Err(m) => { failed = Some(m); break; }
                                        }
                                    }
                                    match failed {
                                        None => {
                                            match crate::router::remember_engine(&pkg, e) {
                                                Ok(()) => log.push(format!(
                                                    "remembered {e} for {pkg} (next launch tries it first)")),
                                                Err(m) => log.push(format!(
                                                    "warning: could not remember engine: {m}")),
                                            }
                                            return Ok(JobOutcome {
                                                message: if n > 0 {
                                                    format!("Game started on {e} (fallback) - remembered for next time")
                                                } else {
                                                    format!("Game started ({e})")
                                                },
                                                log, engine: Some(e.to_string()),
                                                ..Default::default() });
                                        }
                                        Some(m) if m.contains("cancelled by you") => {
                                            return Err(m); // never fall back after Cancel
                                        }
                                        Some(m) => {
                                            log.push(format!("{e} failed: {m}"));
                                            errors.push(format!("{e}: {m}"));
                                        }
                                    }
                                }
                                Err(format!(
                                    "launch failed on every engine tried ({}) - see Doctor",
                                    errors.join("; ")))
                            });
                        }
                        self.status = if self.ready {
                            format!("Starting game ({order_label})...")
                        } else {
                            "Not ready yet - open Settings, fix the first red line".into()
                        };
                    }
                }
            }
            Action::StopBig => self.run(cmd_stop()),
            Action::ListApps => { self.run(cmd_app_list()); self.status = "Installed apps (droiduin list) - see output below".into(); }
            Action::TunePotato => {
                let cmds = crate::tune::tune_commands(crate::tune::TunePreset::Potato, false);
                self.run(cmds);
                self.status = "Potato guidance: 540p window, low in-game graphics, one game at a time".into();
            }
            Action::TuneUndo => {
                let cmds = crate::tune::tune_commands(crate::tune::TunePreset::Potato, true);
                self.run(cmds);
                self.status = "Tune is guidance only on light engines".into();
            }
            Action::Resolution(i) => {
                if let Some(r) = crate::tune::LADDER.get(i) {
                    if self.caps.unlocked(r) {
                        self.resolution_idx = i; self.save_prefs();
                        self.status = format!("Resolution {} ({}x{}, {} dpi)", r.label, r.width, r.height, r.density);
                    } else {
                        self.status = self.caps.lock_reason(r);
                    }
                }
            }
            Action::ToggleMaxFps => {
                self.max_fps = !self.max_fps; self.save_prefs();
                let api = self.api_choice();
                let cmds = crate::fps::max_fps_commands(self.refresh_hz, api, !self.max_fps);
                self.run(cmds);
                self.status = if self.max_fps {
                    format!("Max FPS ON: {} Hz target + {} renderer (set cap in-game)", self.refresh_hz, api.label())
                } else {
                    "Max FPS OFF".into()
                };
            }
            Action::ApiSel(i) => {
                self.api_idx = i.min(2); self.save_prefs();
                self.status = format!("Graphics: {} (Vulkan first where GPU+game support it, GLES fallback)",
                    ["Auto", "Vulkan", "GLES"][self.api_idx]);
                if self.max_fps {
                    let cmds = crate::fps::max_fps_commands(self.refresh_hz, self.api_choice(), false);
                    self.run(cmds);
                }
            }
            Action::CheckUpdates => self.check_updates(),
            Action::ApplyUpdate => self.apply_update(),
            Action::ToggleAutoUpdate => {
                self.auto_update = !self.auto_update;
                let mut cfg = crate::update::load_config();
                cfg.auto_check = self.auto_update;
                let _ = crate::update::save_config(&cfg);
                self.status = format!("Auto-check for updates: {}",
                    if self.auto_update { "ON" } else { "OFF" });
            }
            Action::ToggleAdvanced => { self.advanced = !self.advanced; self.save_prefs(); self.status = if self.advanced { "More settings shown".into() } else { "More settings hidden".into() }; }
            Action::TranslatorInfo => {
                self.log = crate::tune::translator_lines(detect_arm_translation());
            }
            Action::LiteInfo => {
                self.log = downloads_lines();
            }
            Action::OpenSetup => { if !self.setup_open { self.setup_return_tab = self.tab; } self.setup_open = true; self.focus = None; }
            Action::CloseSetup => { self.setup_open = false; self.tab = if self.setup_phase == SetupPhase::Done { Tab::Play } else { self.setup_return_tab }; }
            Action::RunSetup => self.run_setup(),
            Action::ToggleSetupDetails => self.setup_details = !self.setup_details,
            Action::SetupTranslator(i) => {
                self.translator_idx = i.min(2);
                self.engine_pinned = self.translator_idx < 2;
                self.status = self.engine_choice_label().into();
            }
            Action::CycleResolution => {
                // Quick selector: next unlocked rung, wraps.
                let n = crate::tune::LADDER.len();
                for step in 1..=n {
                    let i = (self.resolution_idx + step) % n;
                    if self.caps.unlocked(&crate::tune::LADDER[i]) {
                        self.resolution_idx = i; self.save_prefs();
                        break;
                    }
                }
                let r = crate::tune::LADDER[self.resolution_idx];
                self.status = format!("Screen size {} ({}x{})", r.label, r.width, r.height);
            }
            Action::Screenshot => {
                let home = std::env::var_os("HOME")
                    .map(std::path::PathBuf::from).unwrap_or_default();
                let secs = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
                let dest = home.join("Pictures/RustDroid").join(format!("rustdroid-{secs}-{}.png", std::process::id()));
                if let Some(parent) = dest.parent() { let _ = fs::create_dir_all(parent); }
                let path = dest.to_string_lossy().into_owned();
                let done = [["grim", path.as_str()], ["scrot", path.as_str()],
                            ["import", "-window"], ["gnome-screenshot", "-f"]]
                    .iter().any(|argv| {
                        let args: Vec<&str> = if argv[0] == "import" {
                            vec!["-window", "root", path.as_str()]
                        } else if argv[0] == "gnome-screenshot" {
                            vec!["-f", path.as_str()]
                        } else { vec![argv[1]] };
                        std::process::Command::new(argv[0]).args(&args)
                            .output().map(|o| o.status.success()).unwrap_or(false)
                    });
                let verified = done && fs::metadata(&dest).map(|m| m.len() > 0).unwrap_or(false);
                self.status = if verified {
                    format!("Host screenshot saved: {path}")
                } else {
                    "Screenshot failed: install grim (Wayland) or scrot (X11)".into()
                };
            }
            Action::MuteToggle => {
                let done = std::process::Command::new("pactl")
                    .args(["set-sink-mute", "@DEFAULT_SINK@", "toggle"])
                    .output().map(|o| o.status.success()).unwrap_or(false);
                if done {
                    // Reflect real state, not a guess.
                    let q = std::process::Command::new("pactl")
                        .args(["get-sink-mute", "@DEFAULT_SINK@"]).output();
                    self.muted = q.map(|o| String::from_utf8_lossy(&o.stdout).contains("yes"))
                        .unwrap_or(!self.muted);
                    self.status = if self.muted { "Sound muted".into() } else { "Sound on".into() };
                } else {
                    self.status = "Mute needs pactl (PipeWire/PulseAudio)".into();
                }
            }
            Action::RuntimeInfo => {
                self.log = crate::runtimes::runtime_lines(&crate::runtimes::detect_external());
            }
            Action::ToggleFullscreen => self.toggle_fullscreen(),
            Action::EditX(d) => self.edit_binding(|b| b.x = (b.x + d).clamp(0.0, 1.0)),
            Action::EditY(d) => self.edit_binding(|b| b.y = (b.y + d).clamp(0.0, 1.0)),
            Action::EditR(d) => self.edit_binding(|b| {
                if let Some(r) = b.radius { b.radius = Some((r + d).clamp(0.01, 0.5)); }
            }),
        }
    }


    fn install_file(&mut self) {
        if self.busy { self.status = "Already working - wait or Cancel".into(); return; }
        let file = self.apk_path.trim().to_string();
        if file.is_empty() || install_kind(&file).is_none() {
            // Never silent: say what is missing AND open the picker.
            self.status = "Choose your game file first (.apk .apks .xapk .apkm)".into();
            self.log = vec![self.status.clone()];
            self.tab = Tab::Install;
            self.browse_file();
            return;
        }
        // Root cause of Rusty's kick-home bug: with no engine,
        // dry_run is locked ON, so install was only a preview -
        // but completion treated it as installed and jumped home.
        // Now: no engine -> setup first, game installs after.
        let is_obb = file.to_ascii_lowercase().ends_with(".obb");
        if !is_obb && crate::light_engine_ready().is_err() {
            self.pending_install = Some(file.clone());
            self.tab = Tab::Install;
            self.setup_open = true;
            self.setup_phase = SetupPhase::Welcome;
            self.status = "Engine needed first - press Set up RustDroid, your game installs automatically after".into();
            self.log = vec![self.status.clone(), format!("Chosen game kept: {file}")];
            self.setup_log = vec![format!("Game kept: {file}"),
                "Press Set up RustDroid - it installs automatically after setup.".into()];
            return;
        }
        let dry = self.dry_run;
        self.install_in_flight = true;
        self.log = vec![format!("Installing {file}...")];
        self.start_job("Installing game", move |progress, cancel| {
            crate::jobs::run_install_job(&file, dry, progress, cancel).map(|out| JobOutcome {
                message: out.message, log: out.log, package: out.package,
                preview: out.preview,
                installed_file: if out.preview { None } else { Some(file) },
                ..Default::default() })
        });
    }

    fn browse_file(&mut self) {
        if self.busy { self.status = "Already working - wait or Cancel".into(); return; }
        if !self.jobs_enabled {
            self.status = "Choose your game file first (.apk .apks .xapk .apkm)".into();
            self.focus = Some(Field::ApkPath);
            return;
        }
        self.start_job("Opening file picker", |progress, cancel| {
            match crate::jobs::run_picker_job(progress, cancel)? {
                Some(path) => Ok(JobOutcome {
                    message: format!("Chosen: {path} - installing"),
                    picked_file: Some(path), ..Default::default() }),
                None => Err("file picker closed - no game chosen. Press Add game to try again.".into()),
            }
        });
    }

    fn edit_binding(&mut self, f: impl Fn(&mut Binding)) {
        if self.selected_binding.is_none() {
            self.status = "Select a binding row first, then move it".into();
            return;
        }
        if let Some(i) = self.selected_binding {
            if let Some(b) = self.bindings.get_mut(i) {
                f(b);
                self.status = format!("{} {} x={:.2} y={:.2}{}", b.action, b.key, b.x, b.y,
                    b.radius.map(|r| format!(" r={r:.2}")).unwrap_or_default());
            }
        }
    }

    fn create_instance(&mut self) {
        let host = detect_host();
        let preset = PRESETS[self.preset_idx];
        match Profile::preset(preset, &self.new_name, &host)
            .and_then(|p| p.validate(Some(&host)).map(|_| p))
            .and_then(|p| save_profile(&p).map(|_| p))
        {
            Ok(p) => {
                self.status = format!("created '{}' {} {}x{} @{}fps {}MB {}cpu",
                    p.name, p.preset, p.width, p.height, p.fps, p.ram_mb, p.cpus);
                self.refresh_instances();
            }
            Err(e) => self.status = format!("create failed: {e}"),
        }
    }

    fn session_ok(&self) -> bool {
        light_engine_ready().is_ok()
    }

    fn run(&mut self, cmds: Vec<Vec<String>>) {
        let (_code, lines) = run_cmds_capture(&cmds, self.dry_run);
        self.log = lines.into_iter().take(14).collect();
    }

    // ---------- layout: clean home (demo v2), 960x640 ----------
    // Rusty-approved clean zoned home: dark nav rail, cream field,
    // featured card with the selected game's REAL extracted logo,
    // dark budget panel, library shelf tiles with real logos.
    // Settings/other screens keep the previous orange system.
    pub fn selected_game_name(&self) -> String {
        if let Some(icon) = self.selected_icon() {
            if !icon.label.is_empty() { return icon.label.clone(); }
        }
        match self.recent.get(self.selected_game) {
            Some(path) => {
                let name = path.rsplit('/').next().unwrap_or(path);
                name.rsplit_once('.').map(|(n, _)| n).unwrap_or(name)
                    .replace(['-', '_'], " ")
            }
            None => "Add a game".into(),
        }
    }

    /// Extract/cache real logos for recent game files (first 8;
    /// seek-only APK reads, per-package RGBA cache). Failures keep
    /// None + a note so the renderer labels the initials fallback.
    pub fn refresh_icons(&mut self) {
        self.icons = Vec::new();
        self.icon_notes = Vec::new();
        for path in self.recent.iter().take(8) {
            match load_or_extract_icon(std::path::Path::new(path)) {
                Ok(icon) => {
                    self.icon_notes.push(if icon.source.starts_with("adaptive") {
                        "real logo: adaptive icon from APK".into()
                    } else {
                        format!("real logo: {}", icon.source)
                    });
                    self.icons.push(Some(icon));
                }
                Err(e) => {
                    self.icon_notes.push(format!("initials fallback: {e}"));
                    self.icons.push(None);
                }
            }
        }
    }
    pub fn selected_icon(&self) -> Option<&IconImage> {
        self.icons.get(self.selected_game).and_then(|i| i.as_ref())
    }
    pub fn icon_for(&self, i: usize) -> Option<&IconImage> {
        self.icons.get(i).and_then(|x| x.as_ref())
    }
    pub fn selected_icon_note(&self) -> &str {
        self.icon_notes.get(self.selected_game).map(|s| s.as_str())
            .unwrap_or("initials fallback: no game file yet")
    }

    /// Dynamic selected-game logo identity: initials + palette/shape
    /// seed derived from the game name. Renderer draws this logo in
    /// the centre stage (no fixed character/centrepiece); empty
    /// library falls back to a bolt + "RD".
    pub fn game_logo(&self) -> (String, u32) {
        let name = self.selected_game_name();
        if self.recent.is_empty() { return ("RD".into(), 0); }
        let words: Vec<&str> = name.split_whitespace().collect();
        let initials: String = if words.len() >= 2 {
            words.iter().take(2).filter_map(|w| w.chars().next()).collect::<String>().to_uppercase()
        } else {
            name.chars().filter(|c| c.is_alphanumeric()).take(2).collect::<String>().to_uppercase()
        };
        let seed = name.bytes().fold(2166136261u32, |h, b| (h ^ b as u32).wrapping_mul(16777619));
        (if initials.is_empty() { "RD".into() } else { initials }, seed)
    }

    /// Right-column stat rows: (label, value, bar permille).
    /// Class indicators from measured figures, not live telemetry.
    pub fn stats(&self) -> Vec<(&'static str, String, u32)> {
        let r = crate::tune::LADDER[self.resolution_idx];
        let fps = if self.max_fps { self.refresh_hz }
            else if self.resolution_idx <= 4 { 30 } else { 60 };
        vec![
            ("RAM USE", "+190 MiB".into(), 190 * 1000 / 2048),
            ("FPS TARGET", format!("{fps}"), (fps * 1000 / 144).min(1000)),
            ("SCREEN", r.label.into(), (r.height * 1000 / 2160).min(1000)),
            ("ENGINE LOAD", if self.ready { "LIGHT".into() } else { "SETUP".into() },
                if self.ready { 120 } else { 40 }),
        ]
    }

    pub fn widgets(&self) -> Vec<Widget> {
        // ZONED layout (960x640): left nav rail | top status bar |
        // centre featured-game LOGO stage | right telemetry/engine
        // panel | bottom cartridge library shelf. Distinct panels +
        // separators drawn by renderer; widgets sit inside their zone.
        let mut w: Vec<Widget> = Vec::new();
        fn btn(w: &mut Vec<Widget>, x: i32, y: i32, bw: i32, bh: i32, label: &str,
               action: Action, active: bool) {
            let mut wd = Widget::new(Rect { x, y, w: bw, h: bh }, label, action);
            wd.active = active;
            w.push(wd);
        }
        fn card(w: &mut Vec<Widget>, x: i32, y: i32, bw: i32, bh: i32, label: &str,
                sub: &str, badge: &str, icon: &'static str, action: Action) {
            let mut wd = Widget::new(Rect { x, y, w: bw, h: bh }, label, action);
            wd.kind = Kind::Card; wd.sub = sub.into(); wd.badge = badge.into(); wd.icon = icon;
            w.push(wd);
        }
        // ---- ZONE 1: left nav rail (0..64) ----
        let tabs = [(Tab::Play, "Home", "home", 92), (Tab::Install, "Install", "install", 164),
                    (Tab::Keymap, "Keymap", "key", 236), (Tab::Settings, "Settings", "gear", 308)];
        for (tab, label, icon, y) in tabs {
            let mut wd = Widget::new(Rect { x: 6, y, w: 66, h: 64 },
                label, Action::Tab(tab));
            wd.kind = Kind::Nav; wd.icon = icon;
            wd.active = self.tab == tab && !self.setup_open;
            w.push(wd);
        }
        let mut setup = Widget::new(Rect { x: 6, y: 380, w: 66, h: 64 },
            "Setup", Action::OpenSetup);
        setup.kind = Kind::Nav; setup.icon = "bolt"; setup.active = self.setup_open;
        w.push(setup);
        // ---- ZONE 2: top status bar (64..960, 0..64) ----
        let mut pill = Widget::new(Rect { x: 740, y: 24, w: 104, h: 40 },
            if self.ready { "Ready" } else { "Not ready" }, Action::RefreshDoctor);
        pill.kind = Kind::Pill; pill.active = self.ready;
        w.push(pill);
        let r = crate::tune::LADDER[self.resolution_idx];
        let mut chip = Widget::new(Rect { x: 852, y: 24, w: 92, h: 40 },
            &format!("{} {} fps", r.label,
                if self.max_fps { self.refresh_hz } else if self.resolution_idx <= 4 { 30 } else { 60 }),
            Action::CycleResolution);
        chip.kind = Kind::Pill; chip.icon = "monitor";
        w.push(chip);

        // Dock (macOS-lookalike): same apps as sidebar, bottom centre.
        for (i, (label, icon, action, active)) in [
            ("Dock Home", "home", Action::Tab(Tab::Play), self.tab == Tab::Play && !self.setup_open),
            ("Dock Install", "install", Action::Tab(Tab::Install), self.tab == Tab::Install && !self.setup_open),
            ("Dock Keymap", "key", Action::Tab(Tab::Keymap), self.tab == Tab::Keymap),
            ("Dock Settings", "gear", Action::Tab(Tab::Settings), self.tab == Tab::Settings),
            ("Dock Setup", "bolt", Action::OpenSetup, self.setup_open),
        ].iter().enumerate() {
            let mut wd = Widget::new(Rect { x: 340 + i as i32 * 58, y: 592, w: 48, h: 44 },
                label, *action);
            wd.kind = Kind::Tool; wd.icon = icon; wd.active = *active;
            w.push(wd);
        }
        if self.setup_open {
            btn(&mut w, 84, 84, 112, 40, "Back", Action::CloseSetup, false);
            let engines = [
                ("droiduin (default)", "Lightest measured. Best for low-end PCs.", "+190 MiB RAM", "bolt"),
                ("apklayer (fallback)", "Most compatible. Heavier fallback engine.", "+~1.6 GiB RAM", "layers"),
                ("Roblox", "Sober lightest proven. Both unofficial - ban-risk warning.", "external", "play"),
            ];
            for (i, (label, sub, badge, icon)) in engines.iter().enumerate() {
                let mut wd = Widget::new(Rect { x: 84 + i as i32 * 292, y: 140, w: 280, h: 136 },
                    label, Action::SetupTranslator(i));
                wd.kind = Kind::Card; wd.sub = sub.to_string(); wd.badge = badge.to_string();
                wd.icon = icon; wd.active = self.translator_idx == i;
                w.push(wd);
            }
            let mut cta = Widget::new(Rect { x: 84, y: 492, w: 320, h: 56 },
                match self.setup_phase {
                    SetupPhase::Welcome => "Set up RustDroid",
                    SetupPhase::Done => "Set up again (checks)",
                    SetupPhase::Failed => "Try setup again",
                }, Action::RunSetup);
            cta.kind = Kind::Primary; cta.primary = true; cta.icon = "install";
            w.push(cta);
            btn(&mut w, 420, 492, 176, 56,
                if self.setup_details { "Hide details" } else { "Details" },
                Action::ToggleSetupDetails, self.setup_details);
            if self.setup_phase == SetupPhase::Done {
                let mut play = Widget::new(Rect { x: 728, y: 492, w: 208, h: 56 },
                    "START", Action::CloseSetup);
                play.kind = Kind::Primary; play.primary = true; play.icon = "play";
                w.push(play);
            }
            if self.busy {
                let mut cancel = Widget::new(Rect { x: 848, y: 84, w: 96, h: 36 },
                    "Cancel", Action::CancelJob);
                cancel.kind = Kind::Primary; cancel.primary = true;
                w.push(cancel);
            }
            return w;
        }

        match self.tab {
            Tab::Play => {
                // Clean home (demo v2): header search, featured logo
                // stage + budget panel, library shelf of real-logo tiles.
                let mut field = Widget::new(Rect { x: 492, y: 24, w: 236, h: 40 },
                    &format!("Game: {}", if self.package.is_empty() { "search / type package" } else { &self.package }),
                    Action::Focus(Field::Package));
                field.kind = Kind::Field; field.icon = "search";
                field.active = self.focus == Some(Field::Package);
                w.push(field);
                // Quick tools, icon-only in featured card corner.
                for (i, (icon, label, action, active)) in [
                    ("key", "Keys", Action::Tab(Tab::Keymap), self.tab == Tab::Keymap),
                    ("camera", "Shot", Action::Screenshot, false),
                    ("expand", "Full", Action::ToggleFullscreen, self.fullscreen),
                    ("volume", "Mute", Action::MuteToggle, self.muted),
                ].iter().enumerate() {
                    let mut wd = Widget::new(Rect { x: 464 + i as i32 * 34, y: 116, w: 30, h: 30 },
                        label, *action);
                    wd.kind = Kind::Tool; wd.icon = icon; wd.active = *active;
                    w.push(wd);
                }
                if let Some(v) = &self.update_available {
                    let mut banner = Widget::new(Rect { x: 108, y: 84, w: 400, h: 34 },
                        &format!("Update {v} available - tap to install in place"),
                        Action::ApplyUpdate);
                    banner.kind = Kind::Pill; banner.active = true; banner.icon = "download";
                    w.push(banner);
                }
                // Engine selector inside budget panel.
                for (i, label) in ["droiduin", "apklayer"].iter().enumerate() {
                    let mut seg = Widget::new(Rect { x: 648 + i as i32 * 140, y: 386, w: 132, h: 36 },
                        label, Action::SetupTranslator(i));
                    seg.kind = Kind::Segment; seg.active = self.translator_idx == i;
                    seg.badge = if i == 0 { "+190 MiB".into() } else { "fallback".into() };
                    w.push(seg);
                }
                // START keycap in featured card.
                let (sx, sw) = if self.ready { (452, 140) } else { (392, 200) };
                let mut hero = Widget::new(Rect { x: sx, y: 374, w: sw, h: 48 },
                    if self.ready { "START" } else { "Light setup (droiduin)" },
                    if self.ready { Action::PlayBig } else { Action::OpenSetup });
                hero.kind = Kind::Primary; hero.primary = true; hero.icon = "play";
                w.push(hero);
                // Utility ghost buttons on the library header row.
                card(&mut w, 524, 462, 104, 28, "Downloads",
                    "Aurora, F-Droid, microG", "APK route", "download", Action::OpenPlayStore);
                card(&mut w, 636, 462, 116, 28, "Install a game",
                    "APK, APKS, XAPK, APKM", "custom", "install", Action::AddGame);
                card(&mut w, 760, 462, 88, 28, "Engine",
                    if self.ready { "droiduin ready" } else { "not installed" },
                    "2 GB cap", "bolt", Action::OpenSetup);
                btn(&mut w, 856, 462, 80, 28, "List apps", Action::ListApps, false);
                // Library shelf: up to 3 game tiles + Add APK.
                if self.recent.is_empty() {
                    let mut empty = Widget::new(Rect { x: 108, y: 500, w: 196, h: 84 },
                        "No games yet", Action::AddGame);
                    empty.kind = Kind::Tile;
                    empty.sub = "Install first game".into();
                    empty.badge = "Install".into(); empty.icon = "install";
                    w.push(empty);
                } else {
                    for (i, path) in self.recent.iter().take(3).enumerate() {
                        let name = path.rsplit('/').next().unwrap_or(path);
                        let ext = name.rsplit('.').next().unwrap_or("apk").to_uppercase();
                        let mut tile = Widget::new(
                            Rect { x: 108 + i as i32 * 208, y: 500, w: 196, h: 84 },
                            name, Action::RecentInstall(i));
                        tile.kind = Kind::Tile; tile.icon = "play";
                        tile.sub = if self.translator_idx == 1 { "apklayer".into() } else { "droiduin".into() };
                        tile.badge = ext;
                        tile.active = self.selected_game == i;
                        w.push(tile);
                    }
                }
                let shelf_n = if self.recent.is_empty() { 1 } else { self.recent.len().min(3) };
                let mut add = Widget::new(
                    Rect { x: 108 + shelf_n as i32 * 208, y: 500, w: 196, h: 84 },
                    "Add game", Action::AddGame);
                add.kind = Kind::Tile; add.icon = "plus";
                add.sub = "APK / XAPK".into();
                w.push(add);
            }
            Tab::Install => {
                let mut field = Widget::new(Rect { x: 104, y: 128, w: 600, h: 48 },
                    &format!("Game file: {}", if self.apk_path.is_empty() { "choose a downloaded game file" } else { &self.apk_path }),
                    Action::Focus(Field::ApkPath));
                field.kind = Kind::Field; field.icon = "folder";
                field.active = self.focus == Some(Field::ApkPath);
                w.push(field);
                btn(&mut w, 720, 128, 208, 48, "Browse", Action::Browse, false);
                let mut inst = Widget::new(Rect { x: 104, y: 188, w: 224, h: 52 },
                    "Install game", Action::Install);
                inst.kind = Kind::Primary; inst.primary = true; inst.icon = "install";
                w.push(inst);
                let mut prev = Widget::new(Rect { x: 344, y: 188, w: 264, h: 52 },
                    if self.dry_run { "Preview only: ON" } else { "Preview only: OFF" },
                    Action::ToggleDryRun);
                prev.kind = Kind::Switch; prev.active = self.dry_run;
                prev.sub = if self.dry_run { "plan only".into() }
                    else if self.engine_present { "real install".into() }
                    else { "setup first".into() };
                w.push(prev);
                for (i, path) in self.recent.iter().take(4).enumerate() {
                    let label = path.rsplit('/').next().unwrap_or(path);
                    let mut row = Widget::new(Rect { x: 104, y: 408 + i as i32 * 38, w: 824, h: 34 },
                        &format!("Recent: {label}"), Action::RecentInstall(i));
                    row.kind = Kind::Row; row.icon = "folder";
                    row.active = self.selected_game == i;
                    w.push(row);
                }
            }
            Tab::Keymap => {
                let mut field = Widget::new(Rect { x: 104, y: 84, w: 540, h: 48 },
                    &format!("File: {}", self.keymap_path), Action::Focus(Field::KeymapPath));
                field.kind = Kind::Field; field.icon = "folder";
                field.active = self.focus == Some(Field::KeymapPath);
                w.push(field);
                btn(&mut w, 660, 84, 128, 48, "Load", Action::LoadKeymap, false);
                btn(&mut w, 800, 84, 128, 48, "Check", Action::ValidateKeymap, false);
                let kstart = self.selected_binding.map(|i| i.saturating_sub(7)).unwrap_or(0)
                    .min(self.bindings.len().saturating_sub(8));
                for (i, b) in self.bindings.iter().enumerate().skip(kstart).take(8) {
                    let mut row = Widget::new(Rect { x: 104, y: 156 + (i - kstart) as i32 * 40, w: 824, h: 34 },
                        &format!("{:<10} {:<12} x={:.2} y={:.2}{}", b.action, b.key, b.x, b.y,
                            b.radius.map(|r| format!(" r={r:.2}")).unwrap_or_default()),
                        Action::SelectBinding(i));
                    row.kind = Kind::Row; row.active = self.selected_binding == Some(i);
                    w.push(row);
                }
                for (i, (label, action)) in [
                    ("Left", Action::EditX(-0.01)), ("Right", Action::EditX(0.01)),
                    ("Up", Action::EditY(-0.01)), ("Down", Action::EditY(0.01)),
                    ("Smaller", Action::EditR(-0.01)), ("Bigger", Action::EditR(0.01)),
                    ("Save", Action::SaveKeymap),
                ].iter().enumerate() {
                    btn(&mut w, 104 + i as i32 * 120, 504, 112, 48, label, *action, false);
                }
            }
            Tab::Settings => {
                btn(&mut w, 104, 128, 240, 40, "Make it faster (potato)", Action::TunePotato, false);
                let mut mf = Widget::new(Rect { x: 360, y: 128, w: 216, h: 40 },
                    &format!("Max FPS {}: {}", self.refresh_hz, if self.max_fps { "ON" } else { "OFF" }),
                    Action::ToggleMaxFps);
                mf.kind = Kind::Switch; mf.active = self.max_fps;
                w.push(mf);
                for (i, label) in ["Auto", "Vulkan", "GLES"].iter().enumerate() {
                    let mut seg = Widget::new(Rect { x: 592 + i as i32 * 112, y: 128, w: 104, h: 40 },
                        label, Action::ApiSel(i));
                    seg.kind = Kind::Segment; seg.active = self.api_idx == i;
                    w.push(seg);
                }
                for (i, r) in crate::tune::LADDER.iter().enumerate() {
                    let unlocked = self.caps.unlocked(r);
                    let label = if unlocked { r.label.to_string() } else { format!("{} locked", r.label) };
                    let mut chip = Widget::new(
                        Rect { x: 104 + (i % 6) as i32 * 140, y: 228 + (i / 6) as i32 * 44, w: 132, h: 36 },
                        &label, Action::Resolution(i));
                    chip.kind = Kind::Chip; chip.active = self.resolution_idx == i;
                    chip.disabled = !unlocked;
                    w.push(chip);
                }
                let mut ls = Widget::new(Rect { x: 104, y: 368, w: 264, h: 40 },
                    "Light setup (droiduin)", Action::OpenSetup);
                ls.kind = Kind::Primary; ls.primary = true; ls.icon = "bolt";
                w.push(ls);
                btn(&mut w, 380, 368, 148, 40, "Check my PC", Action::RefreshDoctor, false);
                btn(&mut w, 540, 368, 148, 40, "Downloads", Action::RefreshGoogle, false);
                btn(&mut w, 700, 368, 128, 40,
                    if self.advanced { "Hide" } else { "More" },
                    Action::ToggleAdvanced, self.advanced);
                // Auto-updater row + persistent outcome line below it
                // (always visible in Settings, above the Dock).
                btn(&mut w, 104, 526, 220, 36,
                    if self.update_failed { "Retry update check" }
                    else if self.update_in_flight { "Checking..." }
                    else { "Check for Updates" },
                    Action::CheckUpdates, false);
                let mut au = Widget::new(Rect { x: 336, y: 526, w: 220, h: 36 },
                    &format!("Auto-check: {}", if self.auto_update { "ON" } else { "OFF" }),
                    Action::ToggleAutoUpdate);
                au.kind = Kind::Switch; au.active = self.auto_update;
                w.push(au);
                if let Some(v) = &self.update_available {
                    let mut up = Widget::new(Rect { x: 568, y: 526, w: 260, h: 36 },
                        &format!("Update now to {v}"), Action::ApplyUpdate);
                    up.kind = Kind::Primary; up.primary = true; up.icon = "download";
                    w.push(up);
                }
                if self.advanced {
                    btn(&mut w, 104, 436, 264, 36, "Download route", Action::OpenPlayStore, false);
                    btn(&mut w, 384, 436, 264, 36, "Google limits", Action::ShowAndroidId, false);
                    btn(&mut w, 664, 436, 264, 36, "ARM translator", Action::TranslatorInfo, false);
                    btn(&mut w, 104, 480, 264, 36, "Undo speed", Action::TuneUndo, false);
                    btn(&mut w, 384, 480, 264, 36, "FPS info", Action::RuntimeInfo, false);
                    for (i, p) in PRESETS.iter().enumerate() {
                        let mut seg = Widget::new(Rect { x: 664 + i as i32 * 68, y: 480, w: 62, h: 36 },
                            p, Action::Preset(i));
                        seg.kind = Kind::Segment; seg.active = self.preset_idx == i;
                        w.push(seg);
                    }
                }
            }
        }
        if self.busy {
            let mut cancel = Widget::new(Rect { x: 848, y: 84, w: 96, h: 36 },
                "Cancel", Action::CancelJob);
            cancel.kind = Kind::Primary; cancel.primary = true; cancel.icon = "check";
            w.push(cancel);
        }
        w
    }

    pub fn content_lines(&self) -> Vec<ContentLine> {
        let mut lines: Vec<ContentLine> = Vec::new();
        let push = |lines: &mut Vec<ContentLine>, x: i32, y: i32, text: String, style: LineStyle| {
            lines.push(ContentLine::new(x, y, text, style));
        };
        // Top bar title + micro brand line (logo drawn by renderer).
        let title = if self.setup_open { "Light Setup" } else {
            match self.tab {
                Tab::Play => "Your Games",
                Tab::Install => "Install",
                Tab::Keymap => "Keymap",
                Tab::Settings => "Settings",
            }
        };
        if self.tab == Tab::Play && !self.setup_open {
            push(&mut lines, 108, 38, "RustDroid".into(), LineStyle::Small);
            push(&mut lines, 108, 72, "Your games".into(), LineStyle::Title);
        } else {
            push(&mut lines, 96, 52, title.into(), LineStyle::Title);
            push(&mut lines, 288, 52, "LIGHT LAUNCHER".into(), LineStyle::Small);
        }

        if self.setup_open {
            push(&mut lines, 212, 112,
                "No full Android. No Play Store. Just light engines.".into(),
                LineStyle::Muted);
            push(&mut lines, 104, 324, match self.setup_phase {
                SetupPhase::Welcome => "Three steps to playing".into(),
                SetupPhase::Done => "Ready. Press START, or install a game file.".into(),
                SetupPhase::Failed => "Stopped safely. Fix below, then try again.".into(),
            }, LineStyle::Heading);
            let plan = light_setup_lines();
            let (take, step) = if self.setup_details { (7, 20) } else { (5, 24) };
            let mut y = 352;
            for l in plan.iter().take(take) {
                push(&mut lines, 104, y, l.clone(), LineStyle::Body);
                y += step;
            }
            if let Some(file) = &self.pending_install {
                push(&mut lines, 104, 478,
                    format!("Game kept: {file} - installs automatically after setup"),
                    LineStyle::Accent);
            }
        } else {
            match self.tab {
                Tab::Play => {
                    push(&mut lines, 108, 488, "Library".into(), LineStyle::Heading);
                    if self.recent.len() > 3 {
                        push(&mut lines, 108, 606,
                            format!("+{} more games in Install", self.recent.len() - 3),
                            LineStyle::Muted);
                    }
                    if self.recent.iter().any(|p| p.to_lowercase().contains("roblox"))
                        || self.package.to_lowercase().contains("roblox") {
                        push(&mut lines, 648, 606,
                            "Roblox: Sober/Cordial unofficial - ban-risk.".into(),
                            LineStyle::Warn);
                    }
                }
                Tab::Install => {
                    push(&mut lines, 104, 116, "Drop a game file here, or browse".into(),
                        LineStyle::Heading);
                    push(&mut lines, 104, 268,
                        "Supported:  .apk   .apks   .xapk   .apkm      Engine picks itself: droiduin first.".into(),
                        LineStyle::Muted);
                    push(&mut lines, 104, 308, "OUTPUT".into(), LineStyle::Small);
                    if self.log.is_empty() {
                        push(&mut lines, 104, 334,
                            "Install log appears here. Preview only = dry run, nothing changes.".into(),
                            LineStyle::Muted);
                    }
                    for (i, l) in self.log.iter().take(3).enumerate() {
                        push(&mut lines, 104, 334 + i as i32 * 22, l.clone(), LineStyle::Mono);
                    }
                    if !self.recent.is_empty() {
                        push(&mut lines, 104, 396, "Recent installs".into(), LineStyle::Heading);
                    }
                }
                Tab::Keymap => {
                    if self.bindings.is_empty() {
                        push(&mut lines, 104, 196, "No controls loaded. Press Load.".into(),
                            LineStyle::Muted);
                    }
                    push(&mut lines, 104, 492, "Select a row, nudge it, then Save.".into(),
                        LineStyle::Small);
                }
                Tab::Settings => {
                    push(&mut lines, 104, 112, "Performance".into(), LineStyle::Heading);
                    push(&mut lines, 104, 216, format!("Screen size  -  display max {}",
                        self.caps.display_max.map(|(w, h)| format!("{w}x{h}")).unwrap_or_else(|| "unknown".into())),
                        LineStyle::Heading);
                    push(&mut lines, 104, 356, "Engine and downloads".into(), LineStyle::Heading);
                    if !self.advanced {
                        push(&mut lines, 104, 448, "DOCTOR".into(), LineStyle::Small);
                        let detail: &[String] = if !self.log.is_empty() { &self.log } else { &self.doctor };
                        for (i, l) in detail.iter().take(2).enumerate() {
                            let style = if l.contains("[FAIL]") { LineStyle::Fail }
                                else if l.contains("[PASS]") { LineStyle::Pass }
                                else if l.contains("[WARN]") { LineStyle::Warn }
                                else { LineStyle::Mono };
                            push(&mut lines, 104, 472 + i as i32 * 21, l.clone(), style);
                        }
                    }
                    // Persistent updater outcome: up to date / available /
                    // plain error + Retry. Inside the panel (ends y=588),
                    // never behind the Dock or in invisible status text.
                    let style = if self.update_failed { LineStyle::Fail }
                        else if self.update_available.is_some() { LineStyle::Pass }
                        else { LineStyle::Small };
                    push(&mut lines, 104, 580, self.update_status.clone(), style);
                }
            }
        }
        if !self.status.is_empty() {
            push(&mut lines, 108, 628, self.status.clone(), LineStyle::Small);
        }
        lines
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    fn click_label(app: &mut App, label: &str) {
        let w = app.widgets().into_iter().find(|w| w.label.contains(label))
            .unwrap_or_else(|| panic!("no widget '{label}'"));
        app.click(w.rect.x + 2, w.rect.y + 2);
    }

    #[test]
    fn tab_switching_and_preview_toggle_user_control() {
        // Rusty bug: Preview toggle always ON, turning off auto-on.
        // Now: default OFF, user flips freely even when not READY /
        // no engine, and nothing auto-flips it back.
        let mut app = App::blank(); // ready=false, no engine
        assert!(!app.dry_run, "preview default OFF");
        click_label(&mut app, "Install");
        assert_eq!(app.tab, Tab::Install);
        click_label(&mut app, "Preview only");
        assert!(app.dry_run);
        click_label(&mut app, "Preview only");
        assert!(!app.dry_run, "turning OFF must stay OFF");
        assert!(app.status.contains("no engine yet"), "{}", app.status);
        app.apply(Action::RefreshDoctor);
        assert!(!app.dry_run, "doctor refresh must not auto-flip preview");
    }

    #[test]
    fn text_field_typing() {
        let mut app = App::blank();
        app.tab = Tab::Play;
        click_label(&mut app, "Game:");
        for c in "com.example.game".chars() { app.type_char(c); }
        assert_eq!(app.package, "com.example.game");
        app.backspace();
        assert_eq!(app.package, "com.example.gam");
        // Hero CTA with no engine opens light setup.
        app.package = "com.example.game".into();
        click_label(&mut app, "Light setup (droiduin)");
        assert!(app.setup_open);
    }

    #[test]
    fn actions_dry_run_exact_commands() {
        let mut app = App::blank();
        app.tab = Tab::Install;
        app.apk_path = "main.5.com.example.game.obb".into();
        click_label(&mut app, "Install game");
        assert!(app.log.iter().any(|l| l.contains("no light-engine route")), "{:?}", app.log);
    }

    #[test]
    fn play_home_simple_and_keyboard_path() {
        let mut app = App::blank();
        assert_eq!(app.tab, Tab::Play, "home screen first");
        let widgets = app.widgets();
        let hero = widgets.iter().find(|w| w.label == "Light setup (droiduin)").unwrap();
        assert!(hero.primary && hero.kind == Kind::Primary, "hero CTA");
        app.ready = true;
        assert!(app.widgets().iter().any(|w| w.label == "START" && w.primary));
        app.ready = false;
        assert!(app.content_lines().iter().any(|l| l.text.contains("Library")));
        assert_eq!(app.stats()[0].1, "+190 MiB");
        // Keyboard: Tab cycles focus, Enter activates focused tab.
        app.key_next();
        assert_eq!(app.focus_widget, 1);
        app.key_activate();
        assert_eq!(app.tab, Tab::Install);
    }

    #[test]
    fn resolution_picker_locked_states() {
        let mut app = App::blank();
        app.tab = Tab::Settings;
        app.caps = crate::tune::HwCaps { display_max: Some((1280, 720)),
            gpu_max_texture: Some(4096), ram_mb: 4096, gpu: true };
        let widgets = app.widgets();
        let locked = widgets.iter().find(|w| w.label.contains("1080p")).unwrap();
        assert!(locked.disabled, "1080p locked on 720p laptop");
        let ok = widgets.iter().find(|w| w.label == "720p").unwrap();
        assert!(!ok.disabled);
        app.apply(Action::Resolution(10)); // 8K
        assert!(app.status.contains("locked"), "{}", app.status);
        app.apply(Action::Resolution(4)); // 540p
        assert_eq!(app.resolution_idx, 4);
    }

    #[test]
    fn keymap_edit_and_round_trip() {
        let mut app = App::blank();
        app.tab = Tab::Keymap;
        app.bindings = parse_keymap(include_str!("../keymaps/fps-default.keymap")).unwrap();
        app.selected_binding = Some(2); // fire MOUSE_LEFT 0.85 0.70
        click_label(&mut app, "Right");
        click_label(&mut app, "Up");
        assert!((app.bindings[2].x - 0.86).abs() < 1e-6);
        assert!((app.bindings[2].y - 0.69).abs() < 1e-6);
        let text = serialize_keymap(&app.bindings);
        assert_eq!(parse_keymap(&text).unwrap(), app.bindings);
        click_label(&mut app, "Check");
        assert!(app.status.contains("valid"), "status: {}", app.status);
    }

    #[test]
    fn preset_selection_and_widgets_layout() {
        let mut app = App::blank();
        app.tab = Tab::Settings;
        app.advanced = true;
        click_label(&mut app, "mid");
        assert_eq!(app.preset_idx, 2);
        // Every widget inside the 960x640 design space, no zero-size.
        for tab in [Tab::Play, Tab::Install, Tab::Keymap, Tab::Settings] {
            app.tab = tab;
            for w in app.widgets() {
                assert!(w.rect.w > 0 && w.rect.h > 0);
                assert!(w.rect.x + w.rect.w <= 960 && w.rect.y + w.rect.h <= 640,
                    "widget '{}' out of bounds {:?}", w.label, w.rect);
            }
        }
    }

    #[test]
    fn downloads_tab_honest_limits() {
        let mut app = App::blank();
        click_label(&mut app, "Settings");
        assert_eq!(app.tab, Tab::Settings);
        app.advanced = true;
        click_label(&mut app, "Google limits");
        assert!(app.status.contains("No Android ID"), "{}", app.status);
        click_label(&mut app, "Download route");
        assert!(app.google_lines.iter().any(|l| l.contains("microG")));
        app.apply(Action::GoogleSetup);
        assert!(app.google_lines.iter().any(|l| l.contains("no Play Store")));
    }

    #[test]
    fn actions_install_obb_dry_run() {
        let mut app = App::blank();
        app.tab = Tab::Install;
        app.apk_path = "main.5.com.example.game.obb".into();
        click_label(&mut app, "Install game");
        assert!(app.log.iter().any(|l| l.contains("no light-engine route")), "{:?}", app.log);
        app.apk_path = "game.zip".into();
        click_label(&mut app, "Install game");
        assert!(app.log[0].contains("Choose your game file"), "log={:?} status={} busy={}", app.log, app.status, app.busy);
    }

    #[test]
    fn install_no_engine_gates_to_setup_not_home() {
        // Rusty bug: reading 5% -> kicked home, nothing installed.
        let mut app = App::blank();
        app.tab = Tab::Install;
        app.apk_path = "/tmp/game.apk".into();
        app.install_file();
        if crate::light_engine_ready().is_err() {
            assert_eq!(app.tab, Tab::Install, "must not kick home");
            assert!(app.setup_open);
            assert_eq!(app.pending_install.as_deref(), Some("/tmp/game.apk"));
            assert!(!app.busy);
            assert!(app.status.contains("Engine needed first"), "{}", app.status);
        }
    }

    #[test]
    fn preview_outcome_stays_on_install() {
        let mut app = App::blank();
        app.tab = Tab::Install;
        app.busy = true;
        app.install_in_flight = true;
        let (tx, rx) = std::sync::mpsc::channel();
        app.job_rx = Some(rx);
        tx.send(JobMsg::Done(Ok(JobOutcome {
            message: "Preview only - nothing installed".into(),
            preview: true, ..Default::default() }))).unwrap();
        app.poll_job();
        assert_eq!(app.tab, Tab::Install);
        assert!(!app.busy && !app.install_in_flight);
    }

    #[test]
    fn home_roster_pinned_tiles_and_tools() {
        let mut app = App::blank();
        app.recent = vec!["/x/roblox.apk".into()];
        let widgets = app.widgets();
        let labels: Vec<&str> = widgets.iter().map(|w| w.label.as_str()).collect();
        assert!(labels.contains(&"Downloads"));
        assert!(labels.contains(&"Install a game"));
        assert!(labels.contains(&"Light setup (droiduin)"));
        let tile = widgets.iter().find(|w| w.label == "roblox.apk").unwrap();
        assert_eq!(tile.kind, Kind::Tile);
        assert_eq!(tile.badge, "APK");
        assert!(tile.sub.contains("droiduin"));
        // Status pill + resolution selector + setup in top bar.
        assert!(labels.iter().any(|l| l.contains("Not ready")));
        assert!(labels.iter().any(|l| l.contains("720p")));
        // Roster card selected + ADD GAME card below it.
        assert!(tile.active, "first roster card selected");
        assert!(labels.contains(&"Add game"));
        // Clipped skill tiles: all four real quick tools.
        let tools: Vec<&Widget> = widgets.iter().filter(|w| w.kind == Kind::Tool).collect();
        assert_eq!(tools.len(), 9, "4 quick tools + 5 dock apps");
        assert_eq!(tools.iter().filter(|w| w.disabled).count(), 0);
        // Roblox hint with ban-risk label.
        assert!(app.content_lines().iter().any(|l| l.text.contains("ban-risk")));
    }

    #[test]
    fn max_fps_toggle_and_api_selector() {
        let mut app = App::blank();
        app.tab = Tab::Settings;
        app.refresh_hz = 144;
        click_label(&mut app, "Max FPS 144: OFF");
        assert!(app.max_fps);
        assert!(app.status.contains("144 Hz"), "{}", app.status);
        click_label(&mut app, "GLES");
        assert_eq!(app.api_idx, 2);
        click_label(&mut app, "Max FPS 144: ON");
        assert!(!app.max_fps);
        app.apply(Action::ToggleMaxFps);
        assert!(app.widgets().iter().any(|w| w.label.contains("144 fps")));
    }

    #[test]
    fn fullscreen_toggle_and_esc_exit() {
        let mut app = App::blank();
        assert!(!app.fullscreen);
        assert!(!app.exit_fullscreen(), "Esc no-op when windowed");
        // Click the Full quick-tool in the featured card corner.
        let full = app.widgets().into_iter().find(|w| w.label == "Full").unwrap();
        app.click(full.rect.x + 2, full.rect.y + 2);
        assert!(app.fullscreen);
        assert!(app.status.contains("F11 or Esc"), "{}", app.status);
        let full_tool = app.widgets().into_iter()
            .find(|w| w.label == "Full" && w.kind == Kind::Tool).unwrap();
        assert!(full_tool.active && !full_tool.disabled, "Full shows ON state");
        app.apply(Action::ToggleFullscreen);
        assert!(!app.fullscreen);
        app.toggle_fullscreen();
        assert!(app.exit_fullscreen());
        assert!(!app.fullscreen);
    }

    #[test]
    fn setup_wizard_flow_mock() {
        let mut app = App::blank();
        click_label(&mut app, "Light setup (droiduin)");
        assert!(app.setup_open);
        let lines: Vec<String> = app.content_lines().into_iter().map(|l| l.text).collect();
        assert!(lines.iter().any(|l| l.contains("Install droiduin")), "{lines:?}");
        click_label(&mut app, "apklayer (fallback)");
        assert_eq!(app.translator_idx, 1);
        click_label(&mut app, "apklayer (fallback)");
        assert_eq!(app.translator_idx, 1);
        click_label(&mut app, "Set up RustDroid");
        assert!(app.setup_details);
        assert!(app.setup_log.iter().any(|l| l.contains("droiduin")));
        assert!(app.status.contains("Setup ready"));
        click_label(&mut app, "Back");
        assert!(!app.setup_open);
    }

    #[test]
    fn clean_home_kinds_badges_empty_state() {
        let mut app = App::blank();
        let widgets = app.widgets();
        assert!(widgets.iter().any(|w| w.kind == Kind::Nav && w.active));
        assert!(widgets.iter().any(|w| w.kind == Kind::Card && w.badge == "2 GB cap"));
        assert!(widgets.iter().any(|w| w.kind == Kind::Pill));
        assert!(widgets.iter().any(|w| w.kind == Kind::Tile && w.label == "No games yet"));
        assert!(!app.focus_visible, "focus ring hidden until Tab");
        app.key_next();
        assert!(app.focus_visible);
        app.setup_open = true;
        assert!(app.widgets().iter().any(|w| w.badge == "+190 MiB RAM"));
    }

    #[test]
    fn start_preview_shows_fallback_order() {
        // Dry-run START preview: first engine, labelled fallback,
        // nothing executed. Pinned apklayer goes first.
        let mut app = App::blank();
        app.ready = true;
        app.package = "com.example.game".into();
        app.apply(Action::PlayBig);
        let log = app.log.join("\n");
        assert!(log.contains("droiduin"), "{log}");
        assert!(log.contains("fallback if droiduin fails"), "{log}");
        assert!(log.contains("apklayer"), "{log}");
        assert!(app.status.contains("apklayer fallback"), "{}", app.status);
        // Explicit segment click pins apklayer first.
        app.apply(Action::SetupTranslator(1));
        assert!(app.engine_pinned);
        app.apply(Action::PlayBig);
        let log = app.log.join("\n");
        assert!(log.contains("fallback if apklayer fails"), "{log}");
        assert!(app.status.contains("droiduin fallback"), "{}", app.status);
    }

    #[test]
    fn update_outcomes_stay_visible_in_settings() {
        // Rusty bug: checking flashed, then disappeared with no result.
        // Every outcome must persist inside Settings (y < 588 panel,
        // above Dock), with Retry after an error.
        let mut app = App::blank();
        app.tab = Tab::Settings;
        let finish = |app: &mut App, result: Result<JobOutcome, String>| {
            app.busy = true;
            app.update_in_flight = true;
            let (tx, rx) = std::sync::mpsc::channel();
            app.job_rx = Some(rx);
            tx.send(JobMsg::Done(result)).unwrap();
            app.poll_job();
        };
        // Up to date.
        finish(&mut app, Ok(JobOutcome {
            message: format!("RustDroid {} is up to date", crate::update::CURRENT_VERSION),
            update_checked: true, ..Default::default() }));
        assert!(!app.busy && !app.update_failed);
        assert!(app.content_lines().iter().any(|l|
            l.y < 588 && l.text.contains("is up to date")),
            "{:?}", app.content_lines().iter().map(|l| &l.text).collect::<Vec<_>>());
        // Update available.
        finish(&mut app, Ok(JobOutcome {
            message: "Update 99.0.0 available - press Update now".into(),
            update_manifest: Some(crate::update::Manifest {
                version: "99.0.0".into(),
                deb_url: "https://x/rustdroid_99.0.0_amd64.deb".into(),
                sha256: Some("00".into()), notes: String::new() }),
            update_checked: true, ..Default::default() }));
        assert_eq!(app.update_available.as_deref(), Some("99.0.0"));
        assert!(app.widgets().iter().any(|w| w.label == "Update now to 99.0.0"));
        assert!(app.content_lines().iter().any(|l|
            l.y < 588 && l.text.contains("Update 99.0.0 available")));
        // Error (rate limit): plain, persistent, Retry button.
        finish(&mut app, Err(
            "GitHub rate limit hit (HTTP 403) - wait a few minutes, then press Retry update check".into()));
        assert!(app.update_failed && !app.update_in_flight);
        assert!(app.widgets().iter().any(|w| w.label == "Retry update check"));
        assert!(app.content_lines().iter().any(|l|
            l.y < 588 && l.text.contains("Update check failed")
                && l.text.contains("rate limit")),
            "{}", app.update_status);
    }

    #[test]
    fn doctor_refresh_real_host() {
        let mut app = App::blank();
        app.refresh_doctor();
        assert!(app.doctor.iter().any(|l| l.contains("Tier:")));
        assert!(app.doctor.iter().any(|l| l.contains("Verdict:")));
    }
}
