//! Live keymap engine: evdev input -> multi-touch output.
//! Pure state machine (no I/O, no allocation per event when the output
//! buffer is reused), so it is unit-testable with synthetic events and
//! fast enough that input latency is dominated by the injection channel,
//! not by us. Idle = blocking reads in the runner; there is no polling.

use crate::Binding;
use std::io::{self, Write};
use std::process::{Child, ChildStdin, Command, Stdio};

// evdev constants (linux/input-event-codes.h)
pub const EV_SYN: u16 = 0;
pub const EV_KEY: u16 = 1;
pub const EV_REL: u16 = 2;
pub const REL_X: u16 = 0;
pub const REL_Y: u16 = 1;
pub const BTN_LEFT: u16 = 0x110;
pub const BTN_RIGHT: u16 = 0x111;
pub const BTN_MIDDLE: u16 = 0x112;
const KEY_W: u16 = 17;
const KEY_A: u16 = 30;
const KEY_S: u16 = 31;
const KEY_D: u16 = 32;

/// Binding key name -> evdev code.
pub fn key_code(name: &str) -> Option<u16> {
    Some(match name {
        "ESC" => 1, "TAB" => 15, "ENTER" => 28, "CTRL" => 29, "SHIFT" => 42,
        "ALT" => 56, "SPACE" => 57,
        "MOUSE_LEFT" => BTN_LEFT, "MOUSE_RIGHT" => BTN_RIGHT, "MOUSE_MIDDLE" => BTN_MIDDLE,
        "UP" => 103, "LEFT" => 105, "RIGHT" => 106, "DOWN" => 108,
        "1" => 2, "2" => 3, "3" => 4, "4" => 5, "5" => 6,
        "6" => 7, "7" => 8, "8" => 9, "9" => 10, "0" => 11,
        "Q" => 16, "W" => 17, "E" => 18, "R" => 19, "T" => 20, "Y" => 21,
        "U" => 22, "I" => 23, "O" => 24, "P" => 25, "A" => 30, "S" => 31,
        "D" => 32, "F" => 33, "G" => 34, "H" => 35, "J" => 36, "K" => 37,
        "L" => 38, "Z" => 44, "X" => 45, "C" => 46, "V" => 47, "B" => 48,
        "N" => 49, "M" => 50,
        "F1" => 59, "F2" => 60, "F3" => 61, "F4" => 62, "F5" => 63,
        "F6" => 64, "F7" => 65, "F8" => 66, "F9" => 67, "F10" => 68,
        _ => return None,
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Input {
    Key { code: u16, down: bool },
    MouseMove { dx: i32, dy: i32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase { Down, Move, Up }

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Touch {
    pub slot: u8,
    pub id: u32,
    pub phase: Phase,
    pub x: f32, // 0.0..1.0 of screen width
    pub y: f32, // 0.0..1.0 of screen height
}

struct Tap { code: u16, x: f32, y: f32, slot: Option<u8>, id: u32 }
struct Joy { cx: f32, cy: f32, r: f32, keys: [bool; 4], slot: Option<u8>, id: u32 } // W A S D
struct Look { cx: f32, cy: f32, r: f32, x: f32, y: f32, slot: Option<u8>, id: u32, last_ms: u64, pend_dx: i32, pend_dy: i32 }

pub struct Engine {
    joy: Option<Joy>,
    look: Option<Look>,
    taps: Vec<Tap>,
    used: [bool; 16],
    next_id: u32,
    pub look_sens: f32, // normalized units per mouse count
}

impl Engine {
    pub fn from_bindings(bindings: &[Binding]) -> Result<Engine, String> {
        let mut e = Engine { joy: None, look: None, taps: Vec::new(), used: [false; 16], next_id: 1, look_sens: 0.0016 };
        for b in bindings {
            match b.action.as_str() {
                "move" => {
                    if b.key != "WASD" { return Err(format!("move binding key must be WASD, got {}", b.key)); }
                    e.joy = Some(Joy { cx: b.x, cy: b.y, r: b.radius.unwrap_or(0.12), keys: [false; 4], slot: None, id: 0 });
                }
                "look" => {
                    if b.key != "MOUSE" { return Err(format!("look binding key must be MOUSE, got {}", b.key)); }
                    e.look = Some(Look { cx: b.x, cy: b.y, r: b.radius.unwrap_or(0.25), x: b.x, y: b.y, slot: None, id: 0, last_ms: 0, pend_dx: 0, pend_dy: 0 });
                }
                _ => {
                    let code = key_code(&b.key).ok_or_else(|| format!("unknown key '{}' for action {}", b.key, b.action))?;
                    e.taps.push(Tap { code, x: b.x, y: b.y, slot: None, id: 0 });
                }
            }
        }
        Ok(e)
    }

    fn alloc_slot(&mut self) -> Option<u8> {
        let s = self.used.iter().position(|u| !u)? as u8;
        self.used[s as usize] = true;
        Some(s)
    }
    fn free_slot(&mut self, s: u8) { self.used[s as usize] = false; }
    fn new_id(&mut self) -> u32 { let id = self.next_id; self.next_id = self.next_id.wrapping_add(1).max(1); id }

    pub fn active_touches(&self) -> usize { self.used.iter().filter(|u| **u).count() }

    /// Feed one input event; touch events are appended to `out` (cleared by caller).
    pub fn handle(&mut self, ev: Input, now_ms: u64, out: &mut Vec<Touch>) {
        match ev {
            Input::Key { code, down } => {
                if let Some(j) = &mut self.joy {
                    let idx = match code { KEY_W => 0, KEY_A => 1, KEY_S => 2, KEY_D => 3, _ => usize::MAX };
                    if idx != usize::MAX {
                        if j.keys[idx] != down {
                            j.keys[idx] = down;
                            self.joy_update(out);
                        }
                        return;
                    }
                }
                for i in 0..self.taps.len() {
                    if self.taps[i].code == code {
                        if down && self.taps[i].slot.is_none() {
                            if let Some(slot) = self.alloc_slot() {
                                let id = self.new_id();
                                let t = &mut self.taps[i];
                                t.slot = Some(slot); t.id = id;
                                out.push(Touch { slot, id, phase: Phase::Down, x: t.x, y: t.y });
                            }
                        } else if !down {
                            if let Some(slot) = self.taps[i].slot.take() {
                                let t = &self.taps[i];
                                out.push(Touch { slot, id: t.id, phase: Phase::Up, x: t.x, y: t.y });
                                self.free_slot(slot);
                            }
                        }
                        return;
                    }
                }
            }
            Input::MouseMove { dx, dy } => self.look_update(dx, dy, now_ms, out),
        }
    }

    fn joy_update(&mut self, out: &mut Vec<Touch>) {
        // Take joy out to satisfy the borrow checker while allocating slots.
        let Some(mut j) = self.joy.take() else { return };
        let vx = (j.keys[3] as i32 - j.keys[1] as i32) as f32;
        let vy = (j.keys[2] as i32 - j.keys[0] as i32) as f32; // W = up = -y
        if vx == 0.0 && vy == 0.0 {
            if let Some(slot) = j.slot.take() {
                out.push(Touch { slot, id: j.id, phase: Phase::Up, x: j.cx, y: j.cy });
                self.free_slot(slot);
            }
        } else {
            let len = (vx * vx + vy * vy).sqrt();
            let (x, y) = (j.cx + vx / len * j.r, j.cy + vy / len * j.r);
            match j.slot {
                None => {
                    if let Some(slot) = self.alloc_slot() {
                        j.slot = Some(slot);
                        j.id = self.new_id();
                        out.push(Touch { slot, id: j.id, phase: Phase::Down, x, y });
                    }
                }
                Some(slot) => out.push(Touch { slot, id: j.id, phase: Phase::Move, x, y }),
            }
        }
        self.joy = Some(j);
    }

    fn look_update(&mut self, dx: i32, dy: i32, now_ms: u64, out: &mut Vec<Touch>) {
        let Some(mut l) = self.look.take() else { return };
        if dx == 0 && dy == 0 { self.look = Some(l); return; }
        // Mouse-look coalescing: cap injection at ~240 Hz. Sub-4ms
        // deltas accumulate and ride the next batch — same total turn,
        // fewer sendevent lines/flushes on low-end hosts.
        let (dx, dy) = (dx + l.pend_dx, dy + l.pend_dy);
        l.pend_dx = 0; l.pend_dy = 0;
        if l.slot.is_some() && now_ms.saturating_sub(l.last_ms) < 4 {
            l.pend_dx = dx; l.pend_dy = dy;
            self.look = Some(l);
            return;
        }
        let (mut mx, mut my) = (dx as f32 * self.look_sens, dy as f32 * self.look_sens);
        // Cap a single delta at the radius so a fast flick re-grips
        // instead of slamming the finger to the screen edge.
        let dlen = (mx * mx + my * my).sqrt();
        if dlen > l.r { mx *= l.r / dlen; my *= l.r / dlen; }
        // Re-grip after a pause or when the drag would leave the radius:
        // lift, press again at centre, then apply this delta. This is how
        // mouse-look keeps turning without the finger hitting a screen edge.
        let stale = l.slot.is_some() && now_ms.saturating_sub(l.last_ms) > 400;
        let (nx, ny) = (l.x + mx, l.y + my);
        let off = ((nx - l.cx).powi(2) + (ny - l.cy).powi(2)).sqrt();
        if l.slot.is_some() && (stale || off > l.r) {
            let slot = l.slot.take().unwrap();
            out.push(Touch { slot, id: l.id, phase: Phase::Up, x: l.x, y: l.y });
            self.free_slot(slot);
            l.x = l.cx; l.y = l.cy;
        }
        let (nx, ny) = ((l.x + mx).clamp(0.0, 1.0), (l.y + my).clamp(0.0, 1.0));
        match l.slot {
            None => {
                if let Some(slot) = self.alloc_slot() {
                    l.slot = Some(slot);
                    l.id = self.new_id();
                    l.x = nx; l.y = ny;
                    out.push(Touch { slot, id: l.id, phase: Phase::Down, x: nx, y: ny });
                }
            }
            Some(slot) => {
                l.x = nx; l.y = ny;
                out.push(Touch { slot, id: l.id, phase: Phase::Move, x: nx, y: ny });
            }
        }
        l.last_ms = now_ms;
        self.look = Some(l);
    }

    /// Release every active touch (exit / device loss). No stuck fingers.
    pub fn release_all(&mut self, out: &mut Vec<Touch>) {
        if let Some(j) = &mut self.joy {
            j.keys = [false; 4];
            if let Some(slot) = j.slot.take() {
                out.push(Touch { slot, id: j.id, phase: Phase::Up, x: j.cx, y: j.cy });
            }
        }
        if let Some(l) = &mut self.look {
            if let Some(slot) = l.slot.take() {
                out.push(Touch { slot, id: l.id, phase: Phase::Up, x: l.x, y: l.y });
            }
        }
        for t in &mut self.taps {
            if let Some(slot) = t.slot.take() {
                out.push(Touch { slot, id: t.id, phase: Phase::Up, x: t.x, y: t.y });
            }
        }
        self.used = [false; 16];
    }
}

// ---------- evdev decoding (struct input_event, 24 bytes on x86_64) ----------

pub fn parse_evdev(buf: &[u8]) -> Option<(u16, u16, i32)> {
    if buf.len() < 24 { return None; }
    let ty = u16::from_ne_bytes([buf[16], buf[17]]);
    let code = u16::from_ne_bytes([buf[18], buf[19]]);
    let value = i32::from_ne_bytes([buf[20], buf[21], buf[22], buf[23]]);
    Some((ty, code, value))
}

pub fn encode_evdev(ty: u16, code: u16, value: i32) -> [u8; 24] {
    let mut b = [0u8; 24];
    b[16..18].copy_from_slice(&ty.to_ne_bytes());
    b[18..20].copy_from_slice(&code.to_ne_bytes());
    b[20..24].copy_from_slice(&value.to_ne_bytes());
    b
}

/// Accumulates REL_X/REL_Y until SYN_REPORT, then dispatches one move.
/// Key events dispatch immediately. Autorepeat (value=2) is ignored.
#[derive(Default)]
pub struct EvdevDecoder { dx: i32, dy: i32 }

impl EvdevDecoder {
    pub fn feed(&mut self, ty: u16, code: u16, value: i32, now_ms: u64, engine: &mut Engine, out: &mut Vec<Touch>) {
        match ty {
            EV_KEY => {
                if value == 0 || value == 1 {
                    engine.handle(Input::Key { code, down: value == 1 }, now_ms, out);
                }
            }
            EV_REL => match code {
                REL_X => self.dx += value,
                REL_Y => self.dy += value,
                _ => {}
            },
            EV_SYN => {
                if self.dx != 0 || self.dy != 0 {
                    let (dx, dy) = (self.dx, self.dy);
                    self.dx = 0; self.dy = 0;
                    engine.handle(Input::MouseMove { dx, dy }, now_ms, out);
                }
            }
            _ => {}
        }
    }
}

// ---------- mock event files (tests + dry-run demo) ----------

/// Lines: `key W down|up`, `btn left|right|middle down|up`,
/// `move <dx> <dy>`, `wait <ms>`. Returns (event, timestamp_ms) pairs.
pub fn parse_mock(text: &str) -> Result<Vec<(Input, u64)>, String> {
    let mut out = Vec::new();
    let mut now: u64 = 0;
    for (i, raw) in text.lines().enumerate() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() { continue; }
        let f: Vec<&str> = line.split_whitespace().collect();
        let bad = || format!("mock line {}: '{line}'", i + 1);
        match f.as_slice() {
            ["key", name, dir] => {
                let code = key_code(name).ok_or_else(bad)?;
                out.push((Input::Key { code, down: parse_dir(dir).ok_or_else(bad)? }, now));
            }
            ["btn", which, dir] => {
                let code = match *which { "left" => BTN_LEFT, "right" => BTN_RIGHT, "middle" => BTN_MIDDLE, _ => return Err(bad()) };
                out.push((Input::Key { code, down: parse_dir(dir).ok_or_else(bad)? }, now));
            }
            ["move", dx, dy] => {
                out.push((Input::MouseMove {
                    dx: dx.parse().map_err(|_| bad())?,
                    dy: dy.parse().map_err(|_| bad())?,
                }, now));
            }
            ["wait", ms] => now += ms.parse::<u64>().map_err(|_| bad())?,
            _ => return Err(bad()),
        }
        now += 8; // ~125 Hz event spacing by default
    }
    Ok(out)
}
fn parse_dir(s: &str) -> Option<bool> {
    match s { "down" => Some(true), "up" => Some(false), _ => None }
}

// ---------- touch injection ----------

pub trait Injector {
    fn send(&mut self, touches: &[Touch]) -> io::Result<()>;
}

/// Format one batch as Android multi-touch protocol B `sendevent` lines.
/// One SYN_REPORT per batch. Returns (lines, active_touch_count_after).
pub fn format_sendevent(dev: &str, touches: &[Touch], max_x: i32, max_y: i32, active: usize) -> (Vec<String>, usize) {
    let mut buf = String::new();
    let active = format_sendevent_into(&mut buf, dev, touches, max_x, max_y, active);
    (buf.lines().map(|l| l.to_string()).collect(), active)
}

/// Write one batch into a reusable buffer (no per-event allocation
/// once capacity is warm). Returns active_touch_count_after.
pub fn format_sendevent_into(buf: &mut String, dev: &str, touches: &[Touch], max_x: i32, max_y: i32, mut active: usize) -> usize {
    use std::fmt::Write as _;
    buf.clear();
    let mut lines: Vec<String> = Vec::new();
    let _ = &mut lines;
    for t in touches {
        let x = (t.x.clamp(0.0, 1.0) * max_x as f32).round() as i32;
        let y = (t.y.clamp(0.0, 1.0) * max_y as f32).round() as i32;
        let _ = writeln!(buf, "sendevent {dev} 3 47 {}", t.slot); // ABS_MT_SLOT
        match t.phase {
            Phase::Down => {
                let _ = writeln!(buf, "sendevent {dev} 3 57 {}", t.id); // ABS_MT_TRACKING_ID
                let _ = writeln!(buf, "sendevent {dev} 3 53 {x}");      // ABS_MT_POSITION_X
                let _ = writeln!(buf, "sendevent {dev} 3 54 {y}");      // ABS_MT_POSITION_Y
                if active == 0 { let _ = writeln!(buf, "sendevent {dev} 1 330 1"); } // BTN_TOUCH
                active += 1;
            }
            Phase::Move => {
                let _ = writeln!(buf, "sendevent {dev} 3 53 {x}");
                let _ = writeln!(buf, "sendevent {dev} 3 54 {y}");
            }
            Phase::Up => {
                let _ = writeln!(buf, "sendevent {dev} 3 57 -1");
                active = active.saturating_sub(1);
                if active == 0 { let _ = writeln!(buf, "sendevent {dev} 1 330 0"); }
            }
        }
    }
    if !touches.is_empty() {
        let _ = writeln!(buf, "sendevent {dev} 0 0 0"); // SYN_REPORT
    }
    active
}

/// Parse `getevent -pl` output: find the multi-touch device and its
/// ABS_MT_POSITION_X/Y maxima. Best-effort; --touch-device overrides.
pub fn parse_getevent(text: &str) -> Option<(String, i32, i32)> {
    let mut dev: Option<String> = None;
    let (mut max_x, mut max_y) = (None, None);
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("add device") {
            if let (Some(d), Some(x), Some(y)) = (&dev, max_x, max_y) {
                return Some((d.clone(), x, y));
            }
            dev = rest.split_whitespace().last().map(|s| s.to_string());
            max_x = None; max_y = None;
        } else if line.contains("ABS_MT_POSITION_X") {
            max_x = parse_max(line);
        } else if line.contains("ABS_MT_POSITION_Y") {
            max_y = parse_max(line);
        }
    }
    match (dev, max_x, max_y) {
        (Some(d), Some(x), Some(y)) => Some((d, x, y)),
        _ => None,
    }
}
fn parse_max(line: &str) -> Option<i32> {
    // e.g. "ABS_MT_POSITION_X : value 0, min 0, max 32767, fuzz 0, flat 0, resolution 0"
    let after = line.split("max").nth(1)?;
    after.split(',').next()?.trim().parse().ok()
}

/// Dry-run injector: prints the exact sendevent lines, executes nothing.
pub struct DryRunInjector<W: Write> {
    pub dev: String, pub max_x: i32, pub max_y: i32, active: usize, pub out: W,
}
impl<W: Write> DryRunInjector<W> {
    pub fn new(dev: String, max_x: i32, max_y: i32, out: W) -> Self {
        DryRunInjector { dev, max_x, max_y, active: 0, out }
    }
}
impl<W: Write> Injector for DryRunInjector<W> {
    fn send(&mut self, touches: &[Touch]) -> io::Result<()> {
        let (lines, active) = format_sendevent(&self.dev, touches, self.max_x, self.max_y, self.active);
        self.active = active;
        for l in lines { writeln!(self.out, "{l}")?; }
        self.out.flush()
    }
}

/// Live injector: ONE persistent shell process (`adb shell` or
/// `adb shell`), sendevent lines written to its stdin and flushed per
/// batch. No per-tap process spawn — that was the latency killer in the
/// `adb shell input tap` route (also single-pointer only, cannot hold
/// multi-touch; rejected for live mode).
pub struct ShellInjector {
    child: Child,
    stdin: ChildStdin,
    pub dev: String, pub max_x: i32, pub max_y: i32, active: usize, buf: String,
}
impl ShellInjector {
    pub fn spawn(cmd: &[String], dev: String, max_x: i32, max_y: i32) -> io::Result<ShellInjector> {
        let mut child = Command::new(&cmd[0]).args(&cmd[1..])
            .stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null())
            .spawn()?;
        let stdin = child.stdin.take().expect("piped stdin");
        Ok(ShellInjector { child, stdin, dev, max_x, max_y, active: 0, buf: String::with_capacity(1024) })
    }
}
impl Injector for ShellInjector {
    fn send(&mut self, touches: &[Touch]) -> io::Result<()> {
        // One buffer, one write, one flush per batch (latency vs
        // syscall trade-off measured synthetic; see BENCHMARKS.md).
        self.active = format_sendevent_into(&mut self.buf, &self.dev, touches, self.max_x, self.max_y, self.active);
        self.stdin.write_all(self.buf.as_bytes())?;
        self.stdin.flush()
    }
}
impl Drop for ShellInjector {
    fn drop(&mut self) { let _ = self.child.kill(); }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_keymap;

    fn engine() -> Engine {
        let b = parse_keymap(include_str!("../keymaps/fps-default.keymap")).unwrap();
        Engine::from_bindings(&b).unwrap()
    }
    fn key(code: u16, down: bool) -> Input { Input::Key { code, down } }

    #[test]
    fn joystick_wasd_math() {
        let mut e = engine();
        let mut out = Vec::new();
        e.handle(key(KEY_W, true), 0, &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].phase, Phase::Down);
        assert!((out[0].x - 0.20).abs() < 1e-6);
        assert!((out[0].y - (0.75 - 0.12)).abs() < 1e-6, "W = up: y {}", out[0].y);
        out.clear();
        e.handle(key(KEY_D, true), 8, &mut out); // diagonal, normalised
        assert_eq!(out[0].phase, Phase::Move);
        let d = ((out[0].x - 0.20).powi(2) + (out[0].y - 0.75).powi(2)).sqrt();
        assert!((d - 0.12).abs() < 1e-5, "diagonal length {d} must equal radius");
        out.clear();
        e.handle(key(KEY_W, false), 16, &mut out);
        e.handle(key(KEY_D, false), 24, &mut out);
        assert_eq!(out.last().unwrap().phase, Phase::Up);
        assert_eq!(e.active_touches(), 0);
    }

    #[test]
    fn joystick_opposite_keys_cancel() {
        let mut e = engine();
        let mut out = Vec::new();
        e.handle(key(KEY_W, true), 0, &mut out);
        e.handle(key(KEY_S, true), 8, &mut out); // W+S cancel -> lift
        assert_eq!(out.last().unwrap().phase, Phase::Up);
        assert_eq!(e.active_touches(), 0);
    }

    #[test]
    fn tap_hold_release() {
        let mut e = engine();
        let mut out = Vec::new();
        e.handle(key(BTN_LEFT, true), 0, &mut out); // fire
        assert_eq!(out.len(), 1);
        assert_eq!((out[0].phase, out[0].x, out[0].y), (Phase::Down, 0.85, 0.70));
        out.clear();
        e.handle(key(BTN_LEFT, true), 8, &mut out); // repeat press: no double down
        assert!(out.is_empty());
        e.handle(key(BTN_LEFT, false), 16, &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].phase, Phase::Up);
        assert_eq!(e.active_touches(), 0);
    }

    #[test]
    fn look_drag_and_regrip() {
        let mut e = engine();
        let mut out = Vec::new();
        e.handle(Input::MouseMove { dx: 10, dy: 0 }, 0, &mut out);
        assert_eq!(out[0].phase, Phase::Down);
        assert!(out[0].x > 0.70, "moved right from centre");
        out.clear();
        // Huge move leaves radius 0.25 -> lift + re-press near centre.
        e.handle(Input::MouseMove { dx: 1000, dy: 0 }, 8, &mut out);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].phase, Phase::Up);
        assert_eq!(out[1].phase, Phase::Down);
        assert!((out[1].x - 0.70).abs() <= 0.25);
        out.clear();
        // Stale gap >400ms also re-grips.
        e.handle(Input::MouseMove { dx: 5, dy: 0 }, 1000, &mut out);
        assert_eq!(out[0].phase, Phase::Up);
        assert_eq!(out[1].phase, Phase::Down);
    }

    #[test]
    fn multitouch_slots_distinct_and_reused() {
        let mut e = engine();
        let mut out = Vec::new();
        e.handle(key(KEY_W, true), 0, &mut out);       // joystick
        e.handle(key(BTN_LEFT, true), 8, &mut out);    // fire
        e.handle(key(57, true), 16, &mut out);         // jump (SPACE)
        e.handle(Input::MouseMove { dx: 5, dy: 5 }, 24, &mut out); // look
        let slots: Vec<u8> = out.iter().map(|t| t.slot).collect();
        assert_eq!(slots, vec![0, 1, 2, 3], "4 simultaneous touches, distinct slots");
        assert_eq!(e.active_touches(), 4);
        out.clear();
        e.handle(key(BTN_LEFT, false), 32, &mut out);  // free slot 1
        e.handle(key(19, true), 40, &mut out);         // reload (R) reuses lowest free
        assert_eq!(out.last().unwrap().slot, 1);
    }

    #[test]
    fn release_all_no_stuck_touches() {
        let mut e = engine();
        let mut out = Vec::new();
        e.handle(key(KEY_W, true), 0, &mut out);
        e.handle(key(BTN_LEFT, true), 8, &mut out);
        e.handle(Input::MouseMove { dx: 5, dy: 0 }, 16, &mut out);
        assert_eq!(e.active_touches(), 3);
        out.clear();
        e.release_all(&mut out);
        assert_eq!(out.len(), 3);
        assert!(out.iter().all(|t| t.phase == Phase::Up));
        assert_eq!(e.active_touches(), 0);
        out.clear();
        e.release_all(&mut out); // idempotent
        assert!(out.is_empty());
    }

    #[test]
    fn evdev_decode_and_syn_batching() {
        let mut e = engine();
        let mut dec = EvdevDecoder::default();
        let mut out = Vec::new();
        for (ty, code, val) in [(EV_REL, REL_X, 10), (EV_REL, REL_Y, -5)] {
            let buf = encode_evdev(ty, code, val);
            let (t, c, v) = parse_evdev(&buf).unwrap();
            dec.feed(t, c, v, 0, &mut e, &mut out);
        }
        assert!(out.is_empty(), "no dispatch before SYN_REPORT");
        dec.feed(EV_SYN, 0, 0, 0, &mut e, &mut out);
        assert_eq!(out.len(), 1, "one batched look move");
        out.clear();
        dec.feed(EV_KEY, KEY_W, 2, 8, &mut e, &mut out); // autorepeat ignored
        assert!(out.is_empty());
        dec.feed(EV_KEY, KEY_W, 1, 16, &mut e, &mut out);
        assert_eq!(out[0].phase, Phase::Down);
        assert!(parse_evdev(&[0u8; 10]).is_none());
    }

    #[test]
    fn sendevent_format_protocol_b() {
        let touches = vec![
            Touch { slot: 0, id: 7, phase: Phase::Down, x: 0.5, y: 0.5 },
            Touch { slot: 1, id: 8, phase: Phase::Down, x: 1.0, y: 0.0 },
        ];
        let (lines, active) = format_sendevent("/dev/input/event2", &touches, 32767, 32767, 0);
        assert_eq!(active, 2);
        assert!(lines.contains(&"sendevent /dev/input/event2 3 47 0".to_string()));
        assert!(lines.contains(&"sendevent /dev/input/event2 3 57 7".to_string()));
        assert!(lines.contains(&"sendevent /dev/input/event2 3 53 16384".to_string()));
        assert_eq!(lines.iter().filter(|l| l.ends_with("1 330 1")).count(), 1, "BTN_TOUCH once");
        assert_eq!(lines.last().unwrap(), "sendevent /dev/input/event2 0 0 0");
        let ups = vec![
            Touch { slot: 0, id: 7, phase: Phase::Up, x: 0.5, y: 0.5 },
            Touch { slot: 1, id: 8, phase: Phase::Up, x: 1.0, y: 0.0 },
        ];
        let (lines, active) = format_sendevent("/dev/input/event2", &ups, 32767, 32767, active);
        assert_eq!(active, 0);
        assert_eq!(lines.iter().filter(|l| l.ends_with("57 -1")).count(), 2);
        assert_eq!(lines.iter().filter(|l| l.ends_with("1 330 0")).count(), 1);
    }

    #[test]
    fn getevent_parse() {
        let text = "add device 1: /dev/input/event0\n  name: \"Power Button\"\nadd device 2: /dev/input/event2\n  name: \"Touch\"\n    ABS_MT_POSITION_X : value 0, min 0, max 32767, fuzz 0, flat 0, resolution 0\n    ABS_MT_POSITION_Y : value 0, min 0, max 32767, fuzz 0, flat 0, resolution 0\n";
        assert_eq!(parse_getevent(text), Some(("/dev/input/event2".into(), 32767, 32767)));
        assert_eq!(parse_getevent("nothing here"), None);
    }

    #[test]
    fn mock_parse_and_run() {
        let events = parse_mock("key W down\nmove 10 0\nbtn left down\nwait 500\nkey W up\nbtn left up\n").unwrap();
        let mut e = engine();
        let mut out = Vec::new();
        let mut phases = Vec::new();
        for (ev, now) in events {
            out.clear();
            e.handle(ev, now, &mut out);
            phases.extend(out.iter().map(|t| t.phase));
        }
        assert_eq!(phases, vec![Phase::Down, Phase::Down, Phase::Down, Phase::Up, Phase::Up]);
        assert!(parse_mock("key NOPE down").is_err());
        assert!(parse_mock("dance").is_err());
    }

    #[test]
    fn unknown_key_in_keymap_rejected() {
        let b = parse_keymap("jump HYPER 0.5 0.5\n").unwrap();
        assert!(Engine::from_bindings(&b).is_err());
    }

    #[test]
    fn throughput_synthetic() {
        // Event-processing rate of the pure engine (mock source, no I/O).
        let mut e = engine();
        let mut out: Vec<Touch> = Vec::with_capacity(4);
        let n = 1_000_000u64;
        let start = std::time::Instant::now();
        let mut touches = 0usize;
        for i in 0..n {
            out.clear();
            match i % 4 {
                0 => e.handle(key(KEY_W, true), i, &mut out),
                1 => e.handle(Input::MouseMove { dx: 3, dy: -2 }, i, &mut out),
                2 => e.handle(key(BTN_LEFT, i % 8 < 4), i, &mut out),
                _ => e.handle(key(KEY_W, false), i, &mut out),
            }
            touches += out.len();
        }
        let secs = start.elapsed().as_secs_f64();
        let rate = n as f64 / secs;
        println!("engine throughput: {rate:.0} events/sec ({touches} touches from {n} events)");
        assert!(rate > 1_000_000.0, "engine too slow: {rate:.0}/sec");
    }

    #[test]
    fn look_coalescing_caps_injection_rate() {
        let mut e = engine();
        let mut out = Vec::new();
        e.handle(Input::MouseMove { dx: 10, dy: 0 }, 1000, &mut out);
        assert_eq!(out.len(), 1, "first move presses");
        out.clear();
        e.handle(Input::MouseMove { dx: 10, dy: 0 }, 1001, &mut out);
        assert!(out.is_empty(), "sub-4ms move coalesced, not injected");
        e.handle(Input::MouseMove { dx: 10, dy: 0 }, 1010, &mut out);
        assert_eq!(out.len(), 1, "accumulated delta rides next batch");
        // release_all still releases the look touch (no stuck finger).
        out.clear();
        e.release_all(&mut out);
        assert!(out.iter().any(|t| t.phase == Phase::Up));
        assert_eq!(e.active_touches(), 0);
    }

    #[test]
    fn sendevent_into_reuses_buffer() {
        let mut buf = String::with_capacity(1024);
        let touches = [Touch { slot: 0, id: 1, phase: Phase::Down, x: 0.5, y: 0.5 }];
        let active = format_sendevent_into(&mut buf, "/dev/input/event2", &touches, 32767, 32767, 0);
        assert_eq!(active, 1);
        assert!(buf.contains("sendevent /dev/input/event2 3 57 1"));
        let cap = buf.capacity();
        let _ = format_sendevent_into(&mut buf, "/dev/input/event2", &touches, 32767, 32767, 1);
        assert_eq!(buf.capacity(), cap, "buffer capacity reused, no growth");
    }
}
