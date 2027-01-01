//! rustdroid-gui — zero-crate X11 GUI (works on X11 and XWayland).
//! Why not egui/minifb: those pull dozens of crates and megabytes of
//! binary. This speaks the X11 protocol directly over a Unix socket with
//! std only, repaints only on events (expose/click/key — never a timer),
//! and shares all logic with the CLI through the rustdroid lib.
//! State/layout live in rustdroid::gui_state (headless-tested).

use rustdroid::gui_state::App;

#[path = "../font_data.rs"]
mod font_data;
use std::env;
use std::fs;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::collections::VecDeque;
use std::process::exit;
use std::time::{Duration, Instant};

const W: i32 = 960;
const H: i32 = 640;

// Palette: clean home (demo v2) — cream field, white featured card,
// dark rail/budget panel, orange START. Settings/other screens keep
// the previous orange ticket system (Rusty: settings was fine).
const BG: u32 = 0x0a84ff;
const INK: u32 = 0x1d1d1f;
const TEXT: u32 = INK;
const MUTED: u32 = 0x6e6e73;
const FAINT: u32 = 0xaeaeb2;
const RED: u32 = 0xff3b30;
const SHADOW: u32 = 0xc7c7cc;
const TEAL: u32 = 0x30d158;
const GOLD: u32 = 0xff9f0a;
const CREAM: u32 = 0xffffff;
const CREAM_BG: u32 = 0xf2f2f7;
const WHITE: u32 = 0xffffff;
const DARK: u32 = 0x1d1d1f;
const ORANGE: u32 = 0x0a84ff;
const ORANGE_DK: u32 = 0x0a64d8;
const LINE: u32 = 0xd8d8e0;
const GREY: u32 = 0x8e8e93;
const MINT: u32 = 0xe3f7ea;
const TEAL_DK: u32 = 0x248a3d;

fn lerp(c1: u32, c2: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let ch = |sh: u32| {
        let a = ((c1 >> sh) & 0xff) as f32;
        let b = ((c2 >> sh) & 0xff) as f32;
        (a + (b - a) * t).round() as u32
    };
    (ch(16) << 16) | (ch(8) << 8) | ch(0)
}

#[derive(Clone, Copy, PartialEq)]
enum Font { Small, Body, Label, Head, Title, Hero }
impl Font {
    fn data(self) -> (&'static [u32; 95], &'static [u8]) {
        use font_data::*;
        match self {
            Font::Small => (&FONT_SMALL_OFF, FONT_SMALL),
            Font::Body => (&FONT_BODY_OFF, FONT_BODY),
            Font::Label => (&FONT_LABEL_OFF, FONT_LABEL),
            Font::Head => (&FONT_HEAD_OFF, FONT_HEAD),
            Font::Title => (&FONT_TITLE_OFF, FONT_TITLE),
            Font::Hero => (&FONT_HERO_OFF, FONT_HERO),
        }
    }
}
// glyph header: adv, w, h, top(i8 from baseline), left(i8 bearing)
fn glyph(font: Font, c: char) -> (i32, i32, i32, i32, i32, usize) {
    let (off, blob) = font.data();
    let idx = if (' '..='~').contains(&c) { c as usize - 32 } else { '?' as usize - 32 };
    let o = off[idx] as usize;
    (blob[o] as i32, blob[o + 1] as i32, blob[o + 2] as i32,
     blob[o + 3] as i8 as i32, blob[o + 4] as i8 as i32, o + 5)
}
/// Design-space advance: atlas metrics are FONT_SS x design px.
fn adv_design(font: Font, c: char) -> f32 {
    glyph(font, c).0 as f32 / font_data::FONT_SS
}
fn text_width(s: &str, font: Font) -> i32 {
    s.chars().map(|c| adv_design(font, c)).sum::<f32>().round() as i32
}
/// 4-bit coverage sample from a glyph bitmap (row-major, high nibble first).
fn cov_at(blob: &[u8], rows: usize, w: i32, h: i32, x: i32, y: i32) -> f32 {
    if x < 0 || y < 0 || x >= w || y >= h { return 0.0; }
    let idx = (y * w + x) as usize;
    let byte = blob[rows + idx / 2];
    let v = if idx % 2 == 0 { byte >> 4 } else { byte & 0x0f };
    v as f32 / 15.0
}
/// Coverage of the atlas rect [u0,u1]x[v0,v1] for one device pixel:
/// area-average (box filter) when downscaling so no atlas detail is
/// skipped, bilinear when upscaling (HiDPI) so edges stay smooth.
fn cov_rect(blob: &[u8], rows: usize, w: i32, h: i32,
            u0: f32, v0: f32, u1: f32, v1: f32) -> f32 {
    if u1 - u0 >= 1.0 || v1 - v0 >= 1.0 {
        let (mut acc, mut area) = (0.0f32, 0.0f32);
        let mut y = v0.floor() as i32;
        while (y as f32) < v1 {
            let oy = (v1.min(y as f32 + 1.0) - v0.max(y as f32)).max(0.0);
            let mut x = u0.floor() as i32;
            while (x as f32) < u1 {
                let ox = (u1.min(x as f32 + 1.0) - u0.max(x as f32)).max(0.0);
                acc += cov_at(blob, rows, w, h, x, y) * ox * oy;
                area += ox * oy;
                x += 1;
            }
            y += 1;
        }
        if area > 0.0 { acc / area } else { 0.0 }
    } else {
        let (u, v) = ((u0 + u1) / 2.0 - 0.5, (v0 + v1) / 2.0 - 0.5);
        let (x0, y0) = (u.floor() as i32, v.floor() as i32);
        let (tx, ty) = (u - x0 as f32, v - y0 as f32);
        cov_at(blob, rows, w, h, x0, y0) * (1.0 - tx) * (1.0 - ty)
            + cov_at(blob, rows, w, h, x0 + 1, y0) * tx * (1.0 - ty)
            + cov_at(blob, rows, w, h, x0, y0 + 1) * (1.0 - tx) * ty
            + cov_at(blob, rows, w, h, x0 + 1, y0 + 1) * tx * ty
    }
}
/// Gamma-boosted alpha: naive sRGB alpha blending makes AA text look
/// thin/washed; this approximates linear-light blending weight.
fn text_alpha(cov: f32) -> f32 {
    let c = cov.clamp(0.0, 1.0);
    1.0 - (1.0 - c).powf(1.5)
}
fn truncate(s: &str, font: Font, max_w: i32) -> String {
    if text_width(s, font) <= max_w { return s.to_string(); }
    let mut out = String::new();
    for c in s.chars() {
        if text_width(&out, font) + adv_design(font, c).round() as i32 + text_width("...", font) > max_w { break; }
        out.push(c);
    }
    out.push_str("...");
    out
}
fn wrap(s: &str, font: Font, max_w: i32, max_lines: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut cur = String::new();
    for word in s.split_whitespace() {
        let trial = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
        if text_width(&trial, font) <= max_w || cur.is_empty() {
            cur = trial;
        } else {
            lines.push(cur);
            if lines.len() >= max_lines { return lines; }
            cur = word.to_string();
        }
    }
    if !cur.is_empty() && lines.len() < max_lines { lines.push(cur); }
    lines
}

struct X {
    stream: UnixStream,
    rid_base: u32,
    rid_next: u32,
    root: u32,
    root_depth: u8,
    root_visual: u32,
    min_keycode: u8,
    max_keycode: u8,
    window: u32,
    gc: u32,
    font: u32,
    keysyms: Vec<u32>,
    keysyms_per: usize,
    wm_delete: u32,
    net_wm_state: u32,
    net_fullscreen: u32,
    fs_sent: bool,
    true_color: bool,
    hover: Option<usize>,
    hover_prev: Option<usize>,
    hover_t: f32,
    prev_t: f32,
    press_t: f32,
    widget_t: f32,
    bounce_t: f32,
    bounce_idx: Option<usize>,
    frame_no: u64,
    trans_t: f32,
    screen_key: u8,
    mouse: (i32, i32),
    last_tick: Instant,
    clock: Instant,
    reduce_motion: bool,
    pressed: bool,
    masks: (u32, u32, u32), // R,G,B visual masks
    scale: f32,
    ox: f32,
    oy: f32,
    // Software framebuffer (device pixels, 0xRRGGBB): every frame is
    // drawn here with coverage antialiasing (text, shapes, icons) and
    // PutImage'd to the window, so the user never sees intermediate
    // drawing (v0.7.6 glitching) and edges/text blend over whatever is
    // beneath instead of 1-bit thresholding (v0.7.10 unclear UI).
    fb: Vec<u32>,
    fb_w: i32,
    fb_h: i32,
    // Saved pixels under the loading overlay, so busy animation frames
    // redraw only the overlay region instead of the whole frame.
    underlay: Vec<u32>,
    underlay_rect: (i32, i32, i32, i32),
    underlay_key: (i32, i32, u8, u32),
    bg_color: u32,
    pending: VecDeque<Packet>,
    debug: bool,
    renders: u64,
    presents: u64,
    expose_presents: u64,
}

enum Packet {
    Reply(Vec<u8>),
    Event([u8; 32]),
    Error([u8; 32]),
}

fn pad4(n: usize) -> usize { (4 - n % 4) % 4 }

impl X {
    fn new_id(&mut self) -> u32 {
        let id = self.rid_base | self.rid_next;
        self.rid_next += 1;
        id
    }

    fn send(&mut self, opcode: u8, data: u8, payload: &[u8]) -> std::io::Result<()> {
        let total = 4 + payload.len();
        let padded = total + pad4(total);
        let mut buf = Vec::with_capacity(padded);
        buf.push(opcode);
        buf.push(data);
        buf.extend_from_slice(&((padded / 4) as u16).to_le_bytes());
        buf.extend_from_slice(payload);
        buf.resize(total + pad4(total), 0);
        self.stream.write_all(&buf)
    }

    fn read_exact(&mut self, n: usize) -> std::io::Result<Vec<u8>> {
        let mut buf = vec![0u8; n];
        self.stream.read_exact(&mut buf)?;
        Ok(buf)
    }

    fn read_packet(&mut self) -> std::io::Result<Packet> {
        if let Some(p) = self.pending.pop_front() { return Ok(p); }
        self.read_socket_packet()
    }

    fn read_socket_packet(&mut self) -> std::io::Result<Packet> {
        let head = self.read_exact(32)?;
        match head[0] {
            1 => {
                let extra = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize * 4;
                let mut full = head;
                if extra > 0 {
                    full.extend_from_slice(&self.read_exact(extra)?);
                }
                Ok(Packet::Reply(full))
            }
            0 => {
                let mut e = [0u8; 32];
                e.copy_from_slice(&head);
                Ok(Packet::Error(e))
            }
            _ => {
                let mut e = [0u8; 32];
                e.copy_from_slice(&head);
                Ok(Packet::Event(e))
            }
        }
    }


    fn intern_atom(&mut self, name: &str) -> u32 {
        let mut payload = Vec::new();
        payload.extend_from_slice(&(name.len() as u16).to_le_bytes());
        payload.extend_from_slice(&[0, 0]);
        payload.extend_from_slice(name.as_bytes());
        if self.send(16, 0, &payload).is_err() { return 0; }
        loop {
            match self.read_packet() {
                Ok(Packet::Reply(r)) if r.len() >= 12 => {
                    return u32::from_le_bytes([r[8], r[9], r[10], r[11]]);
                }
                Ok(Packet::Error(_)) => return 0,
                Ok(_) => continue,
                Err(_) => return 0,
            }
        }
    }

    fn pixel(&self, color: u32) -> u32 {
        if self.masks == (0xff0000, 0xff00, 0xff) {
            return color; // standard TrueColor: framebuffer is already XRGB
        }
        if self.true_color {
            let conv = |v: u32, mask: u32| {
                if mask == 0 { return 0; }
                let shift = mask.trailing_zeros();
                let bits = mask.count_ones();
                let scaled = if bits >= 8 { v << (bits - 8) } else { v >> (8 - bits) };
                (scaled << shift) & mask
            };
            conv((color >> 16) & 0xff, self.masks.0)
                | conv((color >> 8) & 0xff, self.masks.1)
                | conv(color & 0xff, self.masks.2)
        } else if ((color >> 16) & 0xff) + ((color >> 8) & 0xff) + (color & 0xff) > 384 { 0xffffff } else { 0 }
    }

    /// Blend `color` over one framebuffer pixel with coverage alpha.
    fn blend_px(&mut self, x: i32, y: i32, color: u32, alpha: f32) {
        if x < 0 || y < 0 || x >= self.fb_w || y >= self.fb_h || alpha <= 0.0 {
            return;
        }
        let idx = (y * self.fb_w + x) as usize;
        if alpha >= 0.999 {
            self.fb[idx] = color;
            return;
        }
        let bg = self.fb[idx];
        let ch = |sh: u32| {
            let f = ((color >> sh) & 0xff) as f32;
            let b = ((bg >> sh) & 0xff) as f32;
            (b + (f - b) * alpha).round() as u32
        };
        self.fb[idx] = (ch(16) << 16) | (ch(8) << 8) | ch(0);
    }
    /// Design-space rect (960x640) drawn at real device resolution with
    /// fractional-edge coverage, so shapes/hairlines/icons antialias at
    /// any window scale instead of rounding to uneven 1px steps.
    fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, color: u32) {
        if w <= 0 || h <= 0 || self.fb.is_empty() { return; }
        let mut dx0 = self.ox + x as f32 * self.scale;
        let mut dy0 = self.oy + y as f32 * self.scale;
        let mut dx1 = dx0 + w as f32 * self.scale;
        let mut dy1 = dy0 + h as f32 * self.scale;
        if h <= 2 {
            dy0 = dy0.round();
            dy1 = dy1.round().max(dy0 + 1.0);
        }
        if w <= 2 {
            dx0 = dx0.round();
            dx1 = dx1.round().max(dx0 + 1.0);
        }
        let (px0, py0) = (dx0.floor() as i32, dy0.floor() as i32);
        let (px1, py1) = (dx1.ceil() as i32, dy1.ceil() as i32);
        for py in py0..py1 {
            let oy = (dy1.min(py as f32 + 1.0) - dy0.max(py as f32)).clamp(0.0, 1.0);
            if oy <= 0.0 { continue; }
            // Fast path: fully covered interior row segment.
            let ix0 = dx0.ceil() as i32;
            let ix1 = dx1.floor() as i32;
            if oy >= 0.999 && ix1 > ix0 && py >= 0 && py < self.fb_h {
                let a = ix0.max(0);
                let b = ix1.min(self.fb_w);
                if b > a {
                    let row = (py * self.fb_w) as usize;
                    self.fb[row + a as usize..row + b as usize].fill(color);
                }
            }
            // Edge pixels only; interior already filled above (or, on a
            // partial-coverage row, blended with the row coverage).
            let spans: [(i32, i32); 2] = if oy >= 0.999 {
                [(px0, ix0.min(px1)), (ix1.max(px0), px1)]
            } else {
                [(px0, px1), (px1, px1)]
            };
            for (a, b) in spans {
                for px in a..b {
                    let ox = (dx1.min(px as f32 + 1.0) - dx0.max(px as f32)).clamp(0.0, 1.0);
                    if ox > 0.0 { self.blend_px(px, py, color, ox * oy); }
                }
            }
        }
    }
    fn fill_device(&mut self, x: i32, y: i32, w: i32, h: i32, color: u32) {
        if self.fb.is_empty() { return; }
        let (x0, y0) = (x.max(0), y.max(0));
        let (x1, y1) = ((x + w).min(self.fb_w), (y + h).min(self.fb_h));
        for py in y0..y1 {
            let row = (py * self.fb_w) as usize;
            self.fb[row + x0 as usize..row + x1 as usize].fill(color);
        }
    }
    fn rounded(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, color: u32) {
        let r = r.min(w / 2).min(h / 2).max(0);
        for row in 0..h {
            let inset = if row < r {
                let dy = (r - row) as f32;
                (r as f32 - (r as f32 * r as f32 - dy * dy).max(0.0).sqrt()).round() as i32
            } else if row >= h - r {
                let dy = (row - (h - r - 1)) as f32;
                (r as f32 - (r as f32 * r as f32 - dy * dy).max(0.0).sqrt()).round() as i32
            } else { 0 };
            self.fill_rect(x + inset, y + row, w - inset * 2, 1, color);
        }
    }
    fn panel(&mut self, x: i32, y: i32, w: i32, h: i32, _r: i32, _border: u32) {
        // Frosted macOS panel: layered soft shadow, vertical sheen
        // gradient, hairline border, top highlight.
        self.rounded(x + 3, y + 7, w, h, 14, 0xe2e2ea);
        self.rounded(x + 1, y + 4, w, h, 14, 0xd8d8e2);
        self.rounded(x, y, w, h, 14, 0xd4d4de);
        self.grad_rounded(x + 1, y + 1, w - 2, h - 2, 13, 0xffffff, 0xf4f4f8);
        self.fill_rect(x + 18, y + 1, w - 36, 1, 0xffffff);
    }
    /// Vertical-gradient rounded rect (macOS widget depth, no assets).
    fn grad_rounded(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32,
                    c1: u32, c2: u32) {
        let r = r.min(w / 2).min(h / 2).max(0);
        for row in 0..h {
            let inset = if row < r {
                let dy = (r - row) as f32;
                (r as f32 - (r as f32 * r as f32 - dy * dy).max(0.0).sqrt()).round() as i32
            } else if row >= h - r {
                let dy = (row - (h - r - 1)) as f32;
                (r as f32 - (r as f32 * r as f32 - dy * dy).max(0.0).sqrt()).round() as i32
            } else { 0 };
            let t = if h > 1 { row as f32 / (h - 1) as f32 } else { 0.0 };
            self.fill_rect(x + inset, y + row, w - inset * 2, 1, lerp(c1, c2, t));
        }
    }
    /// Gloss sheen: pale top band + diagonal light streak, clipped by
    /// staying inside the widget's rounded bounds.
    fn gloss(&mut self, x: i32, y: i32, w: i32, h: i32, base: u32) {
        let sheen = lerp(base, WHITE, 0.35);
        self.fill_rect(x + 8, y + 2, w - 16, 2, sheen);
        let streak = lerp(base, WHITE, 0.08);
        self.poly(&[(x + w / 3, y + 3), (x + w / 2, y + 3),
                    (x + w / 4, y + h - 4), (x + w / 6, y + h - 4)], streak);
    }
    /// RustDroid brand mark: gradient squircle, robot head, play mouth.
    /// Drawn in code (no asset), scales from menu-bar mini to sidebar.
    fn brand_logo(&mut self, cx: i32, cy: i32, size: i32) {
        let (x, y) = (cx - size / 2, cy - size / 2);
        let r = size / 4;
        if size >= 28 { self.rounded(x + 2, y + 4, size, size, r, 0xc9c9d8); }
        self.grad_rounded(x, y, size, size, r, 0x2f9bff, 0x7c4dff);
        self.poly(&[(x + 3, y + size - 3), (x + size - 3, y + 3),
                    (x + size - 3, y + size - 3)],
                  lerp(0x7c4dff, 0xff5fa2, 0.45));
        self.gloss(x, y, size, size, 0x2f9bff);
        // Antenna + robot head.
        let hw = size * 58 / 100;
        let hh = size * 46 / 100;
        let hx = cx - hw / 2;
        let hy = cy - hh / 2 + size / 12;
        self.fill_rect(cx - 1, hy - size / 6, 2, size / 6, WHITE);
        self.circle(cx, hy - size / 6, (size / 14).max(2), 0xffd60a);
        self.grad_rounded(hx, hy, hw, hh, size / 8, 0xffffff, 0xdceaff);
        let eye = (size / 11).max(2);
        self.circle(cx - hw / 5, hy + hh / 3, eye, 0x1d1d1f);
        self.circle(cx + hw / 5, hy + hh / 3, eye, 0x1d1d1f);
        self.circle(cx - hw / 5 + 1, hy + hh / 3 - 1, 1, WHITE);
        self.circle(cx + hw / 5 + 1, hy + hh / 3 - 1, 1, WHITE);
        // Play-button mouth.
        self.triangle(cx - size / 14, hy + hh * 58 / 100,
                      size / 7, size / 6, 0x0a64d8);
        // Ear pods.
        self.rounded(hx - size / 12, hy + hh / 3, size / 10, hh / 3, 2, WHITE);
        self.rounded(hx + hw - 1, hy + hh / 3, size / 10, hh / 3, 2, WHITE);
    }
    /// Gradient macOS icon tile with gloss + white glyph.
    fn icon_tile(&mut self, x: i32, y: i32, size: i32, c1: u32, c2: u32,
                 kind: &str) {
        self.rounded(x + 1, y + 3, size, size, size / 4, 0xd8d8e2);
        self.grad_rounded(x, y, size, size, size / 4, c1, c2);
        self.gloss(x, y, size, size, c1);
        self.icon(kind, x + size / 2, y + size / 2, size * 55 / 100, WHITE);
    }
    fn ease(t: f32) -> f32 { let t = t.clamp(0.0, 1.0); 1.0 - (1.0 - t).powi(3) }
    /// Advance interaction animations. Called only from the 16ms wake
    /// while something is animating; idle stays fully blocked (0% CPU).
    fn tick_anim(&mut self, busy: bool) -> bool {
        let now = Instant::now();
        let dt = now.duration_since(self.last_tick).as_secs_f32().min(0.05);
        self.last_tick = now;
        if self.reduce_motion {
            self.hover_t = 1.0; self.prev_t = 0.0;
            self.press_t = if self.pressed { 1.0 } else { 0.0 };
            self.widget_t = 1.0; self.trans_t = 1.0; self.bounce_t = 1.0;
            return busy;
        }
        let approach = |v: f32, target: f32, rate: f32| {
            let nv = v + (target - v) * (dt * rate).min(1.0);
            if (nv - target).abs() < 0.02 { target } else { nv }
        };
        self.hover_t = approach(self.hover_t, 1.0, 16.0);
        self.prev_t = approach(self.prev_t, 0.0, 16.0);
        self.press_t = approach(self.press_t,
            if self.pressed { 1.0 } else { 0.0 }, 22.0);
        self.widget_t = approach(self.widget_t, 1.0, 14.0);
        self.trans_t = (self.trans_t + dt / 0.24).min(1.0);
        self.bounce_t = (self.bounce_t + dt / 0.55).min(1.0);
        busy || self.hover_t < 1.0 || self.prev_t > 0.0
            || (self.pressed && self.press_t < 1.0)
            || (!self.pressed && self.press_t > 0.0)
            || self.widget_t < 1.0 || self.trans_t < 1.0 || self.bounce_t < 1.0
    }
    fn animating(&self, busy: bool) -> bool {
        busy || (!self.reduce_motion && (self.hover_t < 1.0
            || self.prev_t > 0.0 || self.widget_t < 1.0
            || self.trans_t < 1.0 || self.bounce_t < 1.0
            || (self.pressed && self.press_t < 1.0)
            || (!self.pressed && self.press_t > 0.0)))
    }
    fn circle(&mut self, cx: i32, cy: i32, r: i32, color: u32) {
        for row in -r..=r {
            let half = ((r * r - row * row) as f32).sqrt().round() as i32;
            self.fill_rect(cx - half, cy + row, half * 2, 1, color);
        }
    }
    fn ring(&mut self, cx: i32, cy: i32, r: i32, thick: i32, color: u32) {
        for row in -r..=r {
            let half = ((r * r - row * row) as f32).sqrt().round() as i32;
            let inner = if row.abs() < r - thick {
                (((r - thick) * (r - thick) - row * row) as f32).sqrt().round() as i32
            } else { 0 };
            if inner == 0 {
                self.fill_rect(cx - half, cy + row, half * 2, 1, color);
            } else {
                self.fill_rect(cx - half, cy + row, half - inner, 1, color);
                self.fill_rect(cx + inner, cy + row, half - inner, 1, color);
            }
        }
    }
    fn line(&mut self, x1: i32, y1: i32, x2: i32, y2: i32, thick: i32, color: u32) {
        let steps = (x2 - x1).abs().max((y2 - y1).abs()).max(1);
        for i in 0..=steps {
            let x = x1 + (x2 - x1) * i / steps;
            let y = y1 + (y2 - y1) * i / steps;
            self.fill_rect(x - thick / 2, y - thick / 2, thick, thick, color);
        }
    }
    fn triangle(&mut self, x: i32, y: i32, w: i32, h: i32, color: u32) {
        for row in 0..h {
            let t = if row < h / 2 { row * 2 } else { (h - row) * 2 };
            let len = (w * t / h.max(1)).max(1);
            self.fill_rect(x, y + row, len, 1, color);
        }
    }
    /// Scanline polygon fill (emblem, parallelogram logo).
    fn poly(&mut self, pts: &[(i32, i32)], color: u32) {
        if pts.len() < 3 { return; }
        let ymin = pts.iter().map(|p| p.1).min().unwrap();
        let ymax = pts.iter().map(|p| p.1).max().unwrap();
        for y in ymin..ymax {
            let mut xs: Vec<i32> = Vec::new();
            for i in 0..pts.len() {
                let (x1, y1) = pts[i];
                let (x2, y2) = pts[(i + 1) % pts.len()];
                if (y1 <= y && y < y2) || (y2 <= y && y < y1) {
                    xs.push(x1 + (y - y1) * (x2 - x1) / (y2 - y1));
                }
            }
            xs.sort_unstable();
            for pair in xs.chunks_exact(2) {
                self.fill_rect(pair[0], y, (pair[1] - pair[0]).max(1), 1, color);
            }
        }
    }
    /// Rect with clipped corners (skill tiles): cut top-right + bottom-left.
    fn clipped(&mut self, x: i32, y: i32, w: i32, h: i32, cut: i32, color: u32) {
        for row in 0..h {
            let (mut x0, mut x1) = (x, x + w);
            if row < cut { x1 -= cut - row; }
            if row >= h - cut { x0 += row - (h - cut) + 1; }
            self.fill_rect(x0, y + row, (x1 - x0).max(1), 1, color);
        }
    }
    fn text_spaced(&mut self, x: i32, y_baseline: i32, s: &str, font: Font,
                   color: u32, spacing: i32) {
        let mut cx = x as f32;
        for c in s.chars() {
            let one = c.to_string();
            self.text(cx.round() as i32, y_baseline, &one, font, color, 400);
            cx += adv_design(font, c) + spacing as f32;
        }
    }
    fn text_scaled(&mut self, x: i32, y_baseline: i32, s: &str, font: Font,
                   color: u32, scale: i32) -> i32 {
        self.text_impl(x, y_baseline, s, font, color, 4000, scale as f32)
    }
    fn text(&mut self, x: i32, y_baseline: i32, s: &str, font: Font, color: u32, max_w: i32) {
        self.text_impl(x, y_baseline, s, font, color, max_w, 1.0);
    }
    /// Crisp text: glyphs sampled from the 3x grayscale atlas directly
    /// at device resolution (area-averaged when downscaling, bilinear
    /// when upscaling for HiDPI) and alpha-blended over the framebuffer.
    /// Returns design-space width drawn.
    fn text_impl(&mut self, x: i32, y_baseline: i32, s: &str, font: Font,
                 color: u32, max_w: i32, extra: f32) -> i32 {
        let clean: String = s.chars().map(|c| match c {
            '\u{2014}' | '\u{2013}' | '\u{b7}' => '-',
            c if c.is_ascii() => c,
            _ => '-',
        }).collect();
        let s = truncate(&clean, font, (max_w as f32 / extra) as i32);
        let (_, blob) = font.data();
        let ss = font_data::FONT_SS;
        let mut cx = x as f32;
        for c in s.chars() {
            let (adv, gw, gh, top, left, rows) = glyph(font, c);
            if gw > 0 && gh > 0 && !self.fb.is_empty() {
                // Glyph rect in device pixels.
                let gx = self.ox + (cx + left as f32 / ss * extra) * self.scale;
                let gy = self.oy + (y_baseline as f32 - top as f32 / ss * extra) * self.scale;
                let gw_d = gw as f32 / ss * extra * self.scale;
                let gh_d = gh as f32 / ss * extra * self.scale;
                let (px0, py0) = (gx.floor() as i32, gy.floor() as i32);
                let (px1, py1) = ((gx + gw_d).ceil() as i32, (gy + gh_d).ceil() as i32);
                for py in py0..py1 {
                    let v0 = (py as f32 - gy) / gh_d * gh as f32;
                    let v1 = (py as f32 + 1.0 - gy) / gh_d * gh as f32;
                    for px in px0..px1 {
                        let u0 = (px as f32 - gx) / gw_d * gw as f32;
                        let u1 = (px as f32 + 1.0 - gx) / gw_d * gw as f32;
                        let cov = cov_rect(blob, rows, gw, gh, u0, v0, u1, v1);
                        if cov > 0.003 {
                            self.blend_px(px, py, color, text_alpha(cov));
                        }
                    }
                }
            }
            cx += adv as f32 / ss * extra;
        }
        (cx - x as f32).round() as i32
    }
    fn text_center(&mut self, cx: i32, y_baseline: i32, s: &str, font: Font, color: u32, max_w: i32) {
        let s = truncate(s, font, max_w);
        let w = text_width(&s, font);
        self.text(cx - w / 2, y_baseline, &s, font, color, max_w);
    }
    fn badge(&mut self, x: i32, y: i32, s: &str, fg: u32, _bg: u32) -> i32 {
        // macOS capsule badge, uppercase micro label.
        let up = s.to_uppercase();
        let w = text_width(&up, Font::Small) + 16;
        self.rounded(x, y, w, 20, 10, 0xe8f2ff);
        self.text_center(x + w / 2, y + 14, &up, Font::Small, fg, w - 6);
        w
    }
    fn icon(&mut self, kind: &str, cx: i32, cy: i32, size: i32, color: u32) {
        let s = size / 2; let t = (size / 9).max(2);
        match kind {
            "play" => self.triangle(cx - s / 2, cy - s, s + s / 2, size, color),
            "home" => {
                self.line(cx - s, cy, cx, cy - s, t, color);
                self.line(cx, cy - s, cx + s, cy, t, color);
                self.line(cx - s + 2, cy - 1, cx - s + 2, cy + s, t, color);
                self.line(cx + s - 2, cy - 1, cx + s - 2, cy + s, t, color);
                self.line(cx - s + 2, cy + s, cx + s - 2, cy + s, t, color);
                self.fill_rect(cx - 2, cy + 2, 5, s - 1, color);
            }
            "install" | "download" => {
                self.line(cx, cy - s, cx, cy + s / 2, t + 1, color);
                self.line(cx - s / 2, cy, cx, cy + s / 2 + 2, t, color);
                self.line(cx + s / 2, cy, cx, cy + s / 2 + 2, t, color);
                self.line(cx - s, cy + s, cx + s, cy + s, t, color);
                self.line(cx - s, cy + s - 4, cx - s, cy + s, t, color);
                self.line(cx + s, cy + s - 4, cx + s, cy + s, t, color);
            }
            "key" => {
                for row in 0..3 { for col in 0..5 {
                    self.rounded(cx - s + col * (size / 5), cy - s + row * (size / 3),
                        size / 5 - 2, size / 3 - 3, 2, color);
                } }
            }
            "gear" => {
                self.ring(cx, cy, s - 1, t, color);
                self.circle(cx, cy, 3, color);
                for (dx, dy) in [(0, -s), (0, s), (-s, 0), (s, 0),
                                 (-s * 7 / 10, -s * 7 / 10), (s * 7 / 10, s * 7 / 10),
                                 (s * 7 / 10, -s * 7 / 10), (-s * 7 / 10, s * 7 / 10)] {
                    self.line(cx + dx * 3 / 4, cy + dy * 3 / 4, cx + dx, cy + dy, t, color);
                }
            }
            "bolt" => {
                self.line(cx + 2, cy - s, cx - s / 2, cy + 1, t + 2, color);
                self.line(cx - s / 2, cy + 1, cx + 1, cy + 1, t + 2, color);
                self.line(cx + 1, cy + 1, cx - 2, cy + s, t + 2, color);
            }
            "camera" => {
                self.rounded(cx - s, cy - s / 2, size, size * 3 / 4, 3, color);
                self.circle(cx, cy + 1, s / 2, INK);
                self.circle(cx, cy + 1, s / 4, color);
                self.fill_rect(cx - s / 2, cy - s, s, 4, color);
            }
            "expand" => {
                for (dx, dy, hx, _hy) in [(-1, -1, 1, 0), (1, -1, -1, 0), (-1, 1, 1, 0), (1, 1, -1, 0)] {
                    self.line(cx + dx * s, cy + dy * s, cx + dx * s + hx * s, cy + dy * s, t, color);
                    self.line(cx + dx * s, cy + dy * s, cx + dx * s, cy + dy * s - dy * s, t, color);
                }
            }
            "volume" => {
                self.fill_rect(cx - s, cy - 3, 5, 7, color);
                self.triangle(cx - s + 5, cy - s / 2, s / 2, size / 2 + 2, color);
                self.ring(cx + s / 2, cy, s / 2, 2, color);
            }
            "search" => {
                self.ring(cx - 2, cy - 2, s - 2, t, color);
                self.line(cx + s / 3, cy + s / 3, cx + s, cy + s, t + 1, color);
            }
            "folder" => {
                self.rounded(cx - s, cy - s / 2, size, size * 3 / 4, 3, color);
                self.fill_rect(cx - s, cy - s, s, 5, color);
            }
            "monitor" => {
                self.rounded(cx - s, cy - s, size, size * 3 / 4, 3, color);
                self.fill_rect(cx - 1, cy + s / 2, 3, 5, color);
                self.line(cx - s / 2, cy + s, cx + s / 2, cy + s, t, color);
            }
            "layers" => {
                for i in 0..3 {
                    let y = cy - s + i * (size / 3);
                    self.line(cx - s, y + 4, cx, y - 2, t, color);
                    self.line(cx, y - 2, cx + s, y + 4, t, color);
                    self.line(cx - s, y + 4, cx, y + 10, t, color);
                    self.line(cx, y + 10, cx + s, y + 4, t, color);
                }
            }
            "plus" => {
                self.fill_rect(cx - t / 2, cy - s, t, size, color);
                self.fill_rect(cx - s, cy - t / 2, size, t, color);
            }
            "check" => {
                self.line(cx - s, cy, cx - 2, cy + s / 2, t + 1, color);
                self.line(cx - 2, cy + s / 2, cx + s, cy - s, t + 1, color);
            }
            _ => {}
        }
    }
    fn logo_color(seed: u32) -> u32 {
        [0x2f80ed, 0xd92b1f, 0x18a058, 0xffc53d, 0x7c4dff, 0xff7a1a, 0x00a8c8, 0xe84a8a]
            [(seed % 8) as usize]
    }
    /// Real extracted logo: bilinear sample, alpha over bg, rounded
    /// clip, run-length rows (event repaint only, no timer).
    fn draw_image(&mut self, x: i32, y: i32, w: i32, h: i32,
                  img: &rustdroid::icon::IconImage, radius: i32, _bg: u32) {
        if self.fb.is_empty() || w <= 0 || h <= 0 { return; }
        let dx0 = self.ox + x as f32 * self.scale;
        let dy0 = self.oy + y as f32 * self.scale;
        let dw = w as f32 * self.scale;
        let dh = h as f32 * self.scale;
        let r = radius as f32 * self.scale;
        for py in dy0.floor() as i32..(dy0 + dh).ceil() as i32 {
            for px in dx0.floor() as i32..(dx0 + dw).ceil() as i32 {
                let (fx, fy) = (px as f32 + 0.5 - dx0, py as f32 + 0.5 - dy0);
                if fx < 0.0 || fy < 0.0 || fx >= dw || fy >= dh { continue; }
                // Rounded-corner clip with 1px antialiased edge.
                let cx = fx.clamp(r, dw - r);
                let cy = fy.clamp(r, dh - r);
                let dist = ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt();
                let clip = (r - dist + 0.5).clamp(0.0, 1.0);
                if clip <= 0.0 { continue; }
                let sx = fx / dw * img.w as f32 - 0.5;
                let sy = fy / dh * img.h as f32 - 0.5;
                let x0 = sx.floor() as i32; let y0 = sy.floor() as i32;
                let tx = sx - x0 as f32; let ty = sy - y0 as f32;
                let mut acc = [0f32; 4];
                for (ox, oy, weight) in [(0, 0, (1.0 - tx) * (1.0 - ty)),
                                         (1, 0, tx * (1.0 - ty)),
                                         (0, 1, (1.0 - tx) * ty),
                                         (1, 1, tx * ty)] {
                    let ix = (x0 + ox).clamp(0, img.w as i32 - 1) as u32;
                    let iy = (y0 + oy).clamp(0, img.h as i32 - 1) as u32;
                    let o = ((iy * img.w + ix) * 4) as usize;
                    for c in 0..4 { acc[c] += img.rgba[o + c] as f32 * weight; }
                }
                let a = acc[3] / 255.0 * clip;
                if a <= 0.003 { continue; }
                // Un-premultiply-ish: acc rgb already weighted by sample
                // weights; blend as straight colour with alpha a.
                let color = ((acc[0].round() as u32) << 16)
                    | ((acc[1].round() as u32) << 8)
                    | (acc[2].round() as u32);
                self.blend_px(px, py, color, a);
            }
        }
    }
    fn draw_widget(&mut self, app: &App, i: usize, w: &rustdroid::gui_state::Widget) {
        use rustdroid::gui_state::Kind;
        let mut r = w.rect;
        let hover = self.hover == Some(i) && !w.disabled;
        let fading = self.hover_prev == Some(i) && !w.disabled;
        let lift_t = if hover { Self::ease(self.hover_t) }
                     else if fading { Self::ease(self.prev_t) } else { 0.0 };
        if lift_t > 0.0 && matches!(w.kind, Kind::Card | Kind::Tile | Kind::Button
                             | Kind::Primary | Kind::Tool | Kind::Chip | Kind::Segment) {
            self.rounded(r.x + 3, r.y + 5, r.w, r.h, 12,
                lerp(0xececf1, SHADOW, lift_t));
            r.y -= (2.0 * lift_t).round() as i32;
        }
        let pressed = hover && self.pressed;
        if hover { r.y += (2.0 * Self::ease(self.press_t)).round() as i32; }
        let label_color = if w.disabled { FAINT } else { INK };
        match w.kind {
            Kind::Nav => {
                // macOS sidebar item: blue selection pill.
                if w.active {
                    self.grad_rounded(r.x + 2, r.y, r.w - 4, r.h, 12,
                        0x2f9bff, 0x0a64d8);
                    self.gloss(r.x + 2, r.y, r.w - 4, r.h, 0x2f9bff);
                } else if lift_t > 0.0 {
                    self.rounded(r.x + 2, r.y, r.w - 4, r.h, 12,
                        lerp(0xececf1, 0xdcdce4, lift_t));
                }
                let fg = if w.active { WHITE } else { 0x3a3a3c };
                let cols = [(0x2f9bffu32, 0x0a64d8u32), (0x5ee08a, 0x248a3d),
                            (0xffc53d, 0xff7a1a), (0xb8b8c0, 0x6e6e73),
                            (0xd88cff, 0x8e2de2)];
                let ci = ["Home","Install","Keymap","Settings","Setup"].iter()
                    .position(|l| *l == w.label).unwrap_or(0);
                if w.active {
                    self.rounded(r.x + r.w/2 - 14, r.y + 7, 28, 28, 8,
                        lerp(0x0a84ff, WHITE, 0.28));
                    self.icon(w.icon, r.x + r.w/2, r.y + 21, 17, WHITE);
                } else {
                    self.icon_tile(r.x + r.w/2 - 13, r.y + 8, 26,
                        cols[ci].0, cols[ci].1, w.icon);
                }
                self.text_center(r.x + r.w/2, r.y + 56, &w.label, Font::Small, fg, r.w + 8);
            }
            Kind::Primary => {
                if w.label == "START" {
                    // Orange START keycap (demo): depth edge, play disc,
                    // sheen, Enter hint.
                    self.rounded(r.x, r.y + 5, r.w, r.h - 2, 12, 0x084a9e);
                    self.grad_rounded(r.x, r.y, r.w, r.h - 4, 12,
                        0x3aa0ff, 0x0a64d8);
                    self.gloss(r.x, r.y, r.w, r.h - 4, 0x3aa0ff);
                    if hover && self.animating(false) {
                        let sx = r.x + ((self.clock.elapsed().as_secs_f32()
                            * 220.0) as i32 % (r.w + 60)) - 30;
                        if sx > r.x + 8 && sx < r.x + r.w - 24 {
                            self.poly(&[(sx, r.y + 3), (sx + 16, r.y + 3),
                                        (sx + 4, r.y + r.h - 8),
                                        (sx - 12, r.y + r.h - 8)], 0x8ec9ff);
                        }
                    }
                    self.ring(r.x + 30, r.y + r.h/2 - 2, 12, 2, WHITE);
                    self.triangle(r.x + 26, r.y + r.h/2 - 9, 11, 14, WHITE);
                    self.text_spaced(r.x + 52, r.y + r.h/2 + 5, "START", Font::Head, WHITE, 2);
                    self.text(r.x + r.w - 27, r.y + r.h/2 + 4, "<-", Font::Small, 0xd6e9ff, 20);
                } else {
                    // Dark slab primary (setup/settings, unchanged system).
                    self.rounded(r.x, r.y + 3, r.w, r.h, 10, 0xc9d9ee);
                    self.grad_rounded(r.x, r.y, r.w, r.h, 10,
                        0x3aa0ff, 0x0a64d8);
                    self.gloss(r.x, r.y, r.w, r.h, 0x3aa0ff);
                    if w.label == "Cancel" {
                        self.text_center(r.x + r.w/2, r.y + r.h/2 + 6, "Cancel",
                            Font::Label, WHITE, r.w - 12);
                    } else {
                        let f = if text_width(&w.label, Font::Label) > r.w - 56 { Font::Body } else { Font::Label };
                        self.icon(w.icon, r.x + 26, r.y + r.h/2, 18, WHITE);
                        self.text(r.x + 46, r.y + r.h/2 + 6, &w.label, f, WHITE, r.w - 56);
                    }
                }
            }
            Kind::Card => {
                if r.h >= 56 {
                    self.rounded(r.x, r.y, r.w, r.h, 12, if w.active { 0x0a84ff } else { 0xdcdce4 });
                    self.rounded(r.x + 1, r.y + 1, r.w - 2, r.h - 2, 11, WHITE);
                }
                if r.h < 56 {
                    // Home utility ghost button.
                    self.rounded(r.x, r.y, r.w, r.h, 9, LINE);
                    self.rounded(r.x + 1, r.y + 1, r.w - 2, r.h - 2, 8, WHITE);
                    self.icon(w.icon, r.x + 16, r.y + r.h/2, 14, ORANGE_DK);
                    self.text(r.x + 27, r.y + r.h/2 + 4, &w.label, Font::Small, INK, r.w - 30);
                } else {
                    if w.active {
                        self.icon_tile(r.x + 16, r.y + 16, 48, 0x2f9bff, 0x0a64d8, w.icon);
                    } else {
                        self.icon_tile(r.x + 16, r.y + 16, 48, 0xb8b8c0, 0x6e6e73, w.icon);
                    }
                    if !w.badge.is_empty() {
                        let bw = text_width(&w.badge.to_uppercase(), Font::Small) + 16;
                        self.badge(r.x + r.w - bw - 14, r.y + 14, &w.badge, 0xe8f2ff, 0x0a64d8);
                    }
                    let tf = if text_width(&w.label, Font::Head) > r.w - 36 { Font::Label } else { Font::Head };
                    self.text(r.x + 16, r.y + 92, &w.label, tf, label_color, r.w - 32);
                    for (j, line) in wrap(&w.sub, Font::Body, r.w - 32, 2).iter().enumerate() {
                        self.text(r.x + 16, r.y + 112 + j as i32 * 17, line, Font::Body, MUTED, r.w - 32);
                    }
                }
            }
            Kind::Tile => {
                // Library tile (demo): white card, real logo left,
                // name + engine tag, selected orange outline + check.
                let add = w.label == "Add game";
                let empty = w.label == "No games yet";
                if w.active {
                    self.rounded(r.x + 3, r.y + 5, r.w, r.h, 14, 0xd8d8e2);
                    self.rounded(r.x, r.y, r.w, r.h, 14, ORANGE);
                    self.rounded(r.x + 2, r.y + 2, r.w - 4, r.h - 4, 12, WHITE);
                    self.fill_rect(r.x + 2, r.y + 14, 4, r.h - 28, ORANGE);
                    self.circle(r.x + r.w - 16, r.y + 16, 10, ORANGE);
                    self.icon("check", r.x + r.w - 16, r.y + 16, 12, WHITE);
                } else if add || empty {
                    for x in (r.x+8..r.x+r.w-8).step_by(10) {
                        self.fill_rect(x, r.y + 2, 6, 2, 0xc7c7cc);
                        self.fill_rect(x, r.y + r.h - 4, 6, 2, 0xc7c7cc);
                    }
                    for y in (r.y+8..r.y+r.h-8).step_by(10) {
                        self.fill_rect(r.x + 2, y, 2, 6, 0xc7c7cc);
                        self.fill_rect(r.x + r.w - 4, y, 2, 6, 0xc7c7cc);
                    }
                } else {
                    self.rounded(r.x + 2, r.y + 4, r.w, r.h, 14, 0xd8d8e2);
                    self.rounded(r.x, r.y, r.w, r.h, 14, LINE);
                    self.rounded(r.x + 1, r.y + 1, r.w - 2, r.h - 2, 13, WHITE);
                    self.fill_rect(r.x + 1, r.y + 14, 3, r.h - 28, LINE);
                }
                if add || empty {
                    self.rounded(r.x + r.w/2 - 26, r.y + 10, 52, 34, 10, LINE);
                    self.rounded(r.x + r.w/2 - 25, r.y + 11, 50, 32, 9, WHITE);
                    self.icon(if add { "download" } else { "install" },
                        r.x + r.w/2, r.y + 27, 20, ORANGE);
                    self.text_center(r.x + r.w/2, r.y + 60,
                        if add { "Add APK" } else { "No games yet" },
                        Font::Label, INK, r.w - 12);
                    self.text_center(r.x + r.w/2, r.y + 74,
                        if add { ".apk .apks .xapk" } else { &w.sub },
                        Font::Small, GREY, r.w - 12);
                } else {
                    let idx = app.recent.iter().position(|path|
                        path.rsplit('/').next().unwrap_or(path) == w.label);
                    let name = match idx.and_then(|i| app.icon_for(i)) {
                        Some(img) if !img.label.is_empty() => img.label.clone(),
                        _ => w.label.rsplit_once('.').map(|(n, _)| n).unwrap_or(&w.label)
                            .replace(['-', '_'], " "),
                    };
                    // Real logo if extracted, else labelled initials.
                    match idx.and_then(|i| app.icon_for(i)) {
                        Some(img) => {
                            self.rounded(r.x + 16, r.y + 18, 56, 56, 12, 0xd8d8e2);
                            self.draw_image(r.x + 14, r.y + 14, 56, 56, img, 12, WHITE);
                            self.fill_rect(r.x + 22, r.y + 16, 40, 2, 0xf2f2f7);
                        }
                        None => {
                            let (initials, seed) = {
                                let words: Vec<&str> = name.split_whitespace().collect();
                                let ini: String = if words.len() >= 2 {
                                    words.iter().take(2)
                                        .filter_map(|x| x.chars().next()).collect::<String>().to_uppercase()
                                } else {
                                    name.chars().filter(|c| c.is_alphanumeric())
                                        .take(2).collect::<String>().to_uppercase()
                                };
                                (ini, name.bytes().fold(2166136261u32,
                                    |h, b| (h ^ b as u32).wrapping_mul(16777619)))
                            };
                            self.rounded(r.x + 16, r.y + 18, 56, 56, 12, 0xd8d8e2);
                            self.grad_rounded(r.x + 14, r.y + 14, 56, 56, 12,
                                lerp(Self::logo_color(seed), WHITE, 0.25),
                                Self::logo_color(seed));
                            self.gloss(r.x + 14, r.y + 14, 56, 56,
                                Self::logo_color(seed));
                            self.text_center(r.x + 42, r.y + 48, &initials,
                                Font::Head, WHITE, 52);
                        }
                    }
                    let nf = if text_width(&name, Font::Label) > r.w - 92 {
                        Font::Body } else { Font::Label };
                    self.text(r.x + 82, r.y + 32, &name, nf, INK, r.w - 108);
                    // Engine tag pill.
                    let tag = format!("o {}", w.sub);
                    let tw = text_width(&tag, Font::Small) + 14;
                    self.rounded(r.x + 82, r.y + 40, tw, 18, 9, LINE);
                    self.rounded(r.x + 83, r.y + 41, tw - 2, 16, 8, WHITE);
                    self.circle(r.x + 92, r.y + 49, 3, TEAL_DK);
                    self.text(r.x + 100, r.y + 53, &w.sub, Font::Small, GREY, tw);
                    self.text(r.x + 82, r.y + 74,
                        if w.active { "Selected - ready" } else { "Tap to select" },
                        Font::Small, if w.active { ORANGE_DK } else { GREY }, r.w - 90);
                }
            }
            Kind::Pill => {
                if w.icon == "monitor" {
                    // Segmented resolution chip: dark 720p | 60.
                    self.rounded(r.x, r.y, r.w, r.h, r.h/2, LINE);
                    self.rounded(r.x + 1, r.y + 1, r.w - 2, r.h - 2, r.h/2 - 1, WHITE);
                    let parts: Vec<&str> = w.label.split_whitespace().collect();
                    self.circle(r.x + 21, r.y + r.h/2, 17, DARK);
                    self.text_center(r.x + 21, r.y + r.h/2 + 4,
                        parts.first().copied().unwrap_or(""), Font::Small, WHITE, 34);
                    self.text_center(r.x + 62, r.y + r.h/2 + 5,
                        parts.get(1).copied().unwrap_or(""), Font::Label, INK, 34);
                } else {
                    // Ready pill: mint + pulse ring (red tint if not).
                    let (fill, fg, dot) = if w.active {
                        (MINT, TEAL_DK, TEAL_DK)
                    } else { (0xf6e3d9, ORANGE_DK, RED) };
                    self.rounded(r.x, r.y, r.w, r.h, r.h/2, LINE);
                    self.rounded(r.x + 1, r.y + 1, r.w - 2, r.h - 2, r.h/2 - 1, fill);
                    let pulse = if self.animating(false) {
                        (self.clock.elapsed().as_secs_f32() * 6.0).sin() * 0.5 + 0.5
                    } else { 0.5 };
                    self.ring(r.x + 18, r.y + r.h/2,
                        7 + (pulse * 3.0) as i32, 2, lerp(fill, dot, 0.45));
                    self.circle(r.x + 18, r.y + r.h/2, 4, dot);
                    self.circle(r.x + 17, r.y + r.h/2 - 1, 1, WHITE);
                    let pf = if text_width(&w.label, Font::Label) > r.w - 36 {
                        Font::Small } else { Font::Label };
                    self.text(r.x + 32, r.y + r.h/2 + 5, &w.label, pf, fg, r.w - 36);
                }
            }
            Kind::Chip | Kind::Segment => {
                if w.label == "droiduin" || w.label == "apklayer" {
                    // Engine selector on dark budget panel.
                    self.rounded(r.x, r.y, r.w, r.h, 8, 0xe5e5ea);
                    if w.active {
                        let pop = ((1.0 - Self::ease(self.widget_t)) * 2.0) as i32;
                        self.grad_rounded(r.x + 2 - pop, r.y + 2 - pop,
                            r.w - 4 + pop * 2, r.h - 4 + pop * 2, 7,
                            0x3aa0ff, 0x0a64d8);
                        self.gloss(r.x + 2, r.y + 2, r.w - 4, r.h - 4, 0x3aa0ff);
                    } else {
                        self.rounded(r.x + 1, r.y + 1, r.w - 2, r.h - 2, 7, WHITE);
                    }
                    self.circle(r.x + 18, r.y + r.h/2, 4,
                        if w.active { WHITE } else { GREY });
                    self.text_center(r.x + r.w/2 + 8, r.y + r.h/2 + 5, &w.label,
                        Font::Label, if w.active { WHITE } else { INK }, 100);
                } else {
                    // macOS segmented/chip: grey track, white/blue selected.
                    self.rounded(r.x, r.y, r.w, r.h, 8, 0xe5e5ea);
                    if w.active {
                        let pop = ((1.0 - Self::ease(self.widget_t)) * 2.0) as i32;
                        self.grad_rounded(r.x + 2 - pop, r.y + 2 - pop,
                            r.w - 4 + pop * 2, r.h - 4 + pop * 2, 7,
                            0x3aa0ff, 0x0a64d8);
                        self.gloss(r.x + 2, r.y + 2, r.w - 4, r.h - 4, 0x3aa0ff);
                    } else if !w.disabled {
                        self.rounded(r.x + 1, r.y + 1, r.w - 2, r.h - 2, 7, WHITE);
                    }
                    let bf = if text_width(&w.label, Font::Body) > r.w - 14 { Font::Small } else { Font::Body };
                    let fg = if w.active { WHITE } else if w.disabled { 0xaeaeb2 } else { 0x1d1d1f };
                    if w.badge.is_empty() {
                        self.text_center(r.x + r.w/2, r.y + r.h/2 + 5, &w.label, bf, fg, r.w - 10);
                    } else {
                        self.text_center(r.x + r.w/2, r.y + 22, &w.label, bf, fg, r.w - 10);
                        self.text_center(r.x + r.w/2, r.y + 38, &w.badge, Font::Small, fg, r.w - 8);
                    }
                }
            }
            Kind::Field => {
                if w.icon == "search" {
                    // Search well (demo): white pill, magnifier, Ctrl K.
                    self.rounded(r.x, r.y + 3, r.w, r.h, r.h/2, 0xd8d8e2);
                    self.rounded(r.x, r.y, r.w, r.h, r.h/2, LINE);
                    self.rounded(r.x + 1, r.y + 1, r.w - 2, r.h - 2, r.h/2 - 1, WHITE);
                    self.icon("search", r.x + 24, r.y + r.h/2, 17, GREY);
                    let shown = w.label.strip_prefix("Game: ").unwrap_or(&w.label);
                    let placeholder = shown == "search / type package";
                    self.text(r.x + 44, r.y + r.h/2 + 5,
                        if placeholder { "Search games..." } else { shown },
                        Font::Body, if placeholder { GREY } else { INK }, r.w - 110);
                    if placeholder && !w.active {
                        self.rounded(r.x + r.w - 52, r.y + 9, 42, 22, 6, 0xe5e5ea);
                        self.text_center(r.x + r.w - 31, r.y + r.h/2 + 4,
                            "Ctrl K", Font::Small, GREY, 40);
                    }
                    if w.active {
                        let tw = text_width(&truncate(
                            if placeholder { "" } else { shown }, Font::Body, r.w - 110),
                            Font::Body);
                        if (self.clock.elapsed().as_secs_f32() * 1.9) % 2.0 < 1.15 {
                            self.fill_rect(r.x + 48 + tw, r.y + 9, 2, r.h - 18, ORANGE);
                        }
                    }
                } else {
                    // Trapezoid file field (install/keymap, unchanged).
                    self.rounded(r.x, r.y, r.w, r.h, 9, if w.active { 0x0a84ff } else { 0xd8d8e0 });
                    self.rounded(r.x + 1, r.y + 1, r.w - 2, r.h - 2, 8, WHITE);
                    if w.icon != "none" { self.icon(w.icon, r.x + 26, r.y + r.h/2, 16, INK); }
                    self.text(r.x + 46, r.y + r.h/2 + 5, &w.label, Font::Body,
                        if w.active { INK } else { MUTED }, r.w - 62);
                    if w.active {
                        let tw = text_width(&truncate(&w.label, Font::Body, r.w - 62), Font::Body);
                        self.fill_rect(r.x + 50 + tw, r.y + 8, 3, r.h - 16, BG);
                    }
                }
            }
            Kind::Switch => {
                self.rounded(r.x, r.y, r.w, r.h, 9, 0xd8d8e0);
                self.rounded(r.x + 1, r.y + 1, r.w - 2, r.h - 2, 8, WHITE);
                let sl = w.label.split(": ").next().unwrap_or(&w.label).to_string();
                self.text(r.x + 16, r.y + r.h/2 + 5, &sl, Font::Label, label_color, r.w - 84);
                let tx = r.x + r.w - 60;
                let kt = Self::ease(self.widget_t);
                let knob = if w.active { 12.0 + 20.0 * kt }
                           else { 32.0 - 20.0 * kt };
                let track = if w.active {
                    lerp(0xe5e5ea, 0x30d158, kt)
                } else { lerp(0x30d158, 0xe5e5ea, kt) };
                self.rounded(tx, r.y + r.h/2 - 12, 44, 24, 12, track);
                self.circle(tx + knob as i32, r.y + r.h/2 + 2, 9, 0xc7c7cc);
                self.circle(tx + knob as i32, r.y + r.h/2, 9, CREAM);
                self.circle(tx + knob as i32 - 3, r.y + r.h/2 - 3, 3, WHITE);
            }
            Kind::Row => {
                self.rounded(r.x, r.y, r.w, r.h, 8, 0xe5e5ea);
                self.rounded(r.x + 1, r.y + 1, r.w - 2, r.h - 2, 7,
                    if w.active { 0xe8f2ff } else { WHITE });
                if w.active { self.fill_rect(r.x + 2, r.y + 6, 4, r.h - 12, 0x0a84ff); }
                if w.icon != "none" { self.icon(w.icon, r.x + 26, r.y + r.h/2, 15, MUTED); }
                self.text(r.x + if w.icon != "none" { 46 } else { 16 },
                    r.y + r.h/2 + 5, &w.label, Font::Body, label_color, r.w - 62);
            }
            Kind::Tool => {
                if r.h < 40 {
                    // Icon-only quick tool (featured card corner).
                    self.rounded(r.x, r.y, r.w, r.h, 9,
                        if w.active { ORANGE } else { 0xe5e5ea });
                    self.icon(w.icon, r.x + r.w/2, r.y + r.h/2, 16,
                        if w.active { WHITE } else { MUTED });
                } else {
                    // Dock app icon: rounded square, magnification on
                    // hover, running dot under the active app.
                    // macOS Dock magnification: proximity to cursor,
                    // neighbours grow too; eased by hover_t.
                    let dx = (self.mouse.0 - (r.x + r.w/2)) as f32;
                    let near = if self.mouse.1 > 548 {
                        (1.0 - dx.abs() / 110.0).clamp(0.0, 1.0)
                    } else { 0.0 };
                    let mag = Self::ease(near) * Self::ease(self.hover_t.max(near));
                    let grow = (14.0 * mag).round() as i32;
                    let bounce = if self.bounce_idx == Some(i) {
                        (self.bounce_t * std::f32::consts::PI * 2.0).sin().abs()
                            * (1.0 - self.bounce_t) * 16.0
                    } else { 0.0 };
                    let lift = (12.0 * mag + bounce).round() as i32;
                    let colors = [(0x2f9bffu32, 0x0a64d8u32), (0x5ee08a, 0x248a3d),
                                  (0xffc53d, 0xff7a1a), (0xb8b8c0, 0x6e6e73),
                                  (0xd88cff, 0x8e2de2)];
                    let idx = ["Dock Home","Dock Install","Dock Keymap",
                               "Dock Settings","Dock Setup"].iter()
                        .position(|l| *l == w.label).unwrap_or(0);
                    let sz = 40 + grow;
                    self.rounded(r.x + 4 - grow/2 + 1, r.y + 5 - lift,
                        sz, sz, 11, 0xc9c9d8);
                    self.grad_rounded(r.x + 4 - grow/2, r.y + 2 - lift - grow/2,
                        sz, sz, 11, colors[idx].0, colors[idx].1);
                    self.gloss(r.x + 4 - grow/2, r.y + 2 - lift - grow/2,
                        sz, sz, colors[idx].0);
                    self.icon(w.icon, r.x + r.w/2, r.y + 22 - lift - grow/4,
                        20 + grow / 3, WHITE);
                    if w.active { self.circle(r.x + r.w/2, r.y + r.h - 1, 2, 0x3a3a3c); }
                }
            }
            Kind::Button => {
                self.rounded(r.x, r.y, r.w, r.h, 8, 0xd8d8e0);
                self.rounded(r.x + 1, r.y + 1, r.w - 2, r.h - 2, 7,
                    if pressed { 0xdceeff }
                    else if w.active { 0xe8f2ff }
                    else { lerp(WHITE, 0xeef4ff, lift_t) });
                let bf = if text_width(&w.label, Font::Body) > r.w - 14 { Font::Small } else { Font::Body };
                self.text_center(r.x + r.w/2, r.y + r.h/2 + 5, &w.label, bf,
                    if w.active { 0x0a64d8 } else { 0x1d1d1f }, r.w - 10);
                if matches!(w.label.as_str(), "More" | "Downloads" | "Details" | "Hide") {
                    // Disclosure chevron (grouped-list row cue).
                    self.text(r.x + r.w - 20, r.y + r.h/2 + 5, ">", Font::Label, GREY, 12);
                }
            }
        }
        if app.focus_widget == i && app.focus_visible {
            self.fill_rect(r.x - 4, r.y - 4, r.w + 8, 3, 0x0a84ff);
            self.fill_rect(r.x - 4, r.y + r.h + 1, r.w + 8, 3, 0x0a84ff);
            self.fill_rect(r.x - 4, r.y - 4, 3, r.h + 8, 0x0a84ff);
            self.fill_rect(r.x + r.w + 1, r.y - 4, 3, r.h + 8, 0x0a84ff);
        }
    }

    fn zone_frame(&mut self, _x: i32, _y: i32, _w: i32, _h: i32, _label: &str) {
        // macOS window has no zone frames; panels carry the structure.
    }
    fn draw_home(&mut self, app: &App) {
        // Clean home (demo v2): featured white card with the selected
        // game's REAL extracted logo + dark budget panel.
        // ---- Featured card 108,104 500x330 ----
        self.rounded(111, 109, 500, 330, 18, 0xd8d8e2);
        self.rounded(108, 104, 500, 330, 18, LINE);
        self.rounded(109, 105, 498, 328, 17, WHITE);
        self.poly(&[(109,104),(141,104),(109,136)], 0xe8f2ff); // corner fold
        // FEATURED tag
        self.rounded(132, 124, 104, 22, 11, 0xe8f2ff);
        self.circle(146, 135, 3, ORANGE);
        self.text(156, 139, "FEATURED", Font::Small, ORANGE_DK, 78);
        let name = app.selected_game_name();
        let display = if app.recent.is_empty() { "Add a game".to_string() } else {
            let mut c = name.chars();
            match c.next() { Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                             None => name.clone() }
        };
        let nf = if text_width(&display, Font::Title) > 300 { Font::Head } else { Font::Title };
        self.text(132, 182, &display, nf, INK, 320);
        self.text(132, 204, "Light engine - keymap ready", Font::Body, GREY, 260);
        // Halo + dotted orbit rings (rotate during transitions/hover,
        // static at idle so no timer runs) + real logo centre stage.
        self.circle(358, 292, 104, 0xe8f2ff);
        self.circle(358, 292, 96, 0xf4f9ff);
        let spin = if self.animating(false) {
            self.clock.elapsed().as_secs_f32() * 0.9
        } else { 0.0 };
        for (rad, col) in [(104, 0xa8c8f0), (88, 0xc7ddf7)] {
            for i in 0..48 {
                let ang = std::f32::consts::PI * 2.0 * i as f32 / 48.0 + spin;
                let x = 358 + (rad as f32 * ang.cos()) as i32;
                let y = 292 + (rad as f32 * ang.sin()) as i32;
                self.circle(x, y, if i % 8 == 0 { 3 } else { 2 }, col);
            }
        }
        // Glass pedestal under the logo.
        self.rounded(268, 366, 180, 18, 9, 0xd8d8e2);
        self.grad_rounded(270, 364, 176, 16, 8, 0xffffff, 0xe5e5ea);
        for row in 0..10 { // soft ground shadow ellipse
            let half = (62.0 * (1.0 - ((row as f32 - 5.0) / 6.0).powi(2)).max(0.0).sqrt()) as i32;
            self.fill_rect(358 - half, 374 + row, half * 2, 1, 0xe5e5ea);
        }
        match app.selected_icon() {
            Some(img) => {
                let bob = if self.animating(false) {
                    ((self.clock.elapsed().as_secs_f32() * 3.0).sin() * 2.0) as i32
                } else { 0 };
                self.rounded(283, 224 + bob, 160, 160, 24, 0xc9c9d8);
                self.rounded(276, 210 + bob, 164, 164, 26, WHITE);
                self.draw_image(278, 212 + bob, 160, 160, img, 24, WHITE);
            }
            None => {
                let (initials, seed) = app.game_logo();
                self.rounded(283, 224, 160, 160, 24, 0xc9c9d8);
                self.grad_rounded(278, 212, 160, 160, 24,
                    lerp(Self::logo_color(seed), WHITE, 0.30),
                    Self::logo_color(seed));
                self.gloss(278, 212, 160, 160, Self::logo_color(seed));
                let w = text_width(&initials, Font::Hero) * 2;
                self.text_scaled(358 - w/2, 306, &initials, Font::Hero, WHITE, 2);
            }
        }
        // Honest logo source label.
        self.text(132, 428, app.selected_icon_note(), Font::Small, GREY, 308);
        // Meta tags bottom-left.
        let r = rustdroid::tune::LADDER[app.resolution_idx];
        let tags = [(r.label.to_string(), INK), ("Vulkan first".into(), INK),
                    ("+190 MiB measured".into(), TEAL_DK)];
        let mut tx = 132;
        for (tag, fg) in &tags {
            let tw = text_width(tag, Font::Small) + 20;
            self.clipped(tx, 392, tw, 26, 7, LINE);
            self.clipped(tx + 1, 393, tw - 2, 24, 6, 0xf2f2f7);
            self.text_center(tx + tw/2, 409, tag, Font::Small, *fg, tw - 6);
            tx += tw + 8;
        }
        // ---- Budget panel 624,104 312x330 ----
        self.rounded(627, 109, 312, 330, 18, 0xd8d8e2);
        self.rounded(624, 104, 312, 330, 18, 0xdcdce4);
        self.rounded(625, 105, 310, 328, 17, 0xfbfbfd);
        self.text_spaced(648, 132, "BUDGET", Font::Small, GREY, 1);
        self.text(648, 160, "Fits your PC", Font::Head, INK, 220);
        let cap_mb = rustdroid::ram_budget_mb(app.caps.ram_mb);
        let cap_label = if cap_mb >= 2048 { "2 GB".to_string() }
            else { format!("{:.1} GB", cap_mb as f32 / 1024.0) };
        let nw = self.text_scaled(648, 208, &cap_label, Font::Hero, INK, 1);
        self.rounded(648 + nw + 14, 182, 74, 24, 12, 0xe8f2ff);
        self.text_center(648 + nw + 51, 198, "hard cap", Font::Small, 0x0a64d8, 70);
        self.text(648, 230, &format!("{:.1} GB RAM on this PC - cap enforced",
            app.caps.ram_mb as f32 / 1024.0), Font::Small, MUTED, 264);
        let engine_mb = if app.translator_idx == 1 { 1638 } else { 190 };
        let pct = (engine_mb as f32 / cap_mb as f32 * 100.0).min(100.0);
        let filled = (pct / 100.0 * 24.0).round() as i32;
        for i in 0..24 {
            let c = if i < filled {
                lerp(0x5ee08a, 0x0a84ff, i as f32 / 23.0)
            } else { 0xe5e5ea };
            self.rounded(648 + i * 11, 244, 8, 12, 4, c);
        }
        self.circle(648 + filled * 11, 250, 9, WHITE);
        self.circle(648 + filled * 11, 250, 5, ORANGE);
        self.text(648, 276, "Engine measured RAM", Font::Small, MUTED, 160);
        self.rounded(868, 262, 44, 20, 10, 0xe5e5ea);
        self.text_center(890, 276, &format!("{pct:.0}%"), Font::Small, INK, 40);
        // Stat rows with icon discs + value pills.
        let engine = if app.translator_idx == 1 { "apklayer" } else { "droiduin" };
        let ram_label = if app.translator_idx == 1 { "+~1.6 GiB" } else { "+190 MiB" };
        let gfx_label = match app.api_idx { 2 => "GLES", _ => "Vulkan" };
        let rows = [("bolt", "Engine", engine),
                    ("layers", "RAM use", ram_label),
                    ("monitor", "Graphics", gfx_label)];
        for (i, (icon, label, value)) in rows.iter().enumerate() {
            let y = 292 + i as i32 * 32;
            if i > 0 { self.fill_rect(680, y - 6, 232, 1, 0xe5e5ea); }
            let tiles = [(0xffc53du32, 0xff7a1au32), (0xd88cff, 0x8e2de2),
                         (0x2f9bff, 0x0a64d8)];
            self.icon_tile(648, y - 2, 24, tiles[i].0, tiles[i].1, icon);
            self.text(680, y + 13, label, Font::Body, INK, 110);
            let vw = text_width(value, Font::Small) + 22;
            self.rounded(912 - vw, y - 2, vw, 22, 11, 0xf2f2f7);
            self.text_center(912 - vw/2, y + 13, value, Font::Small, MUTED, vw - 6);
        }
    }
    fn ensure_fb(&mut self, win_w: i32, win_h: i32) {
        let (w, h) = (win_w.clamp(1, 8192), win_h.clamp(1, 8192));
        if self.fb_w == w && self.fb_h == h && !self.fb.is_empty() { return; }
        self.fb = vec![0; (w * h) as usize];
        self.fb_w = w; self.fb_h = h;
    }

    /// PutImage one finished framebuffer region to the window (chunked
    /// rows, atomic enough from the user's point of view), then sync so
    /// requests never pile up into a visible backlog on a slow X server.
    fn present(&mut self, rect: (i32, i32, i32, i32)) {
        if self.fb.is_empty() {
            let _ = self.stream.flush();
            return;
        }
        let x = rect.0.clamp(0, self.fb_w);
        let y = rect.1.clamp(0, self.fb_h);
        let w = rect.2.min(self.fb_w - x);
        let h = rect.3.min(self.fb_h - y);
        if w <= 0 || h <= 0 { return; }
        let bpp: usize = match self.root_depth {
            8 => 1, 16 => 2, _ => 4,
        };
        // Keep each PutImage request well under the server max length.
        let rows_per = (200_000 / (w as usize * bpp).max(1)).max(1) as i32;
        let mut cy = y;
        while cy < y + h {
            let ch = rows_per.min(y + h - cy);
            let mut payload = Vec::with_capacity(20 + (w * ch) as usize * bpp);
            payload.extend_from_slice(&self.window.to_le_bytes());
            payload.extend_from_slice(&self.gc.to_le_bytes());
            payload.extend_from_slice(&(w as u16).to_le_bytes());
            payload.extend_from_slice(&(ch as u16).to_le_bytes());
            payload.extend_from_slice(&(x as i16).to_le_bytes());
            payload.extend_from_slice(&(cy as i16).to_le_bytes());
            payload.push(0); // left-pad
            payload.push(self.root_depth);
            payload.extend_from_slice(&[0, 0]);
            for py in cy..cy + ch {
                let row = (py * self.fb_w) as usize;
                for px in x..x + w {
                    let pix = self.pixel(self.fb[row + px as usize]);
                    match bpp {
                        1 => payload.push(pix as u8),
                        2 => payload.extend_from_slice(&(pix as u16).to_le_bytes()),
                        _ => payload.extend_from_slice(&pix.to_le_bytes()),
                    }
                }
            }
            let _ = self.send(72, 2, &payload); // PutImage, ZPixmap
            cy += ch;
        }
        self.presents += 1;
        if self.debug {
            eprintln!("present #{} rect={x},{y} {w}x{h} renders={} expose_presents={}",
                self.presents, self.renders, self.expose_presents);
        }
        self.sync();
    }

    /// Round-trip (GetInputFocus) so a frame is fully processed before the
    /// next one is queued. Events arriving meanwhile are queued, not lost.
    fn sync(&mut self) {
        if self.send(43, 0, &[]).is_err() { return; }
        let _ = self.stream.flush();
        loop {
            match self.read_socket_packet() {
                Ok(Packet::Reply(_)) => break,
                Ok(other) => self.pending.push_back(other),
                Err(_) => break,
            }
        }
    }

    /// Expose damage: the finished frame is already in the framebuffer,
    /// so just PutImage the damaged region back. No redraw at all.
    fn present_expose(&mut self, rect: (i32, i32, i32, i32), win_w: i32, win_h: i32) -> bool {
        if self.fb.is_empty() || self.fb_w != win_w.clamp(1, 8192)
            || self.fb_h != win_h.clamp(1, 8192) {
            return false;
        }
        self.expose_presents += 1;
        self.present(rect);
        true
    }

    fn design_rect_to_device(&self, r: rustdroid::gui_state::Rect) -> (i32, i32, i32, i32) {
        let x = (self.ox + r.x as f32 * self.scale).floor() as i32 - 4;
        let y = (self.oy + r.y as f32 * self.scale).floor() as i32 - 4;
        let w = (r.w as f32 * self.scale).ceil() as i32 + 8;
        let h = (r.h as f32 * self.scale).ceil() as i32 + 8;
        (x, y, w, h)
    }

    /// Wallpaper + menu bar + frosted window frame + traffic lights.
    /// Drawn in device space (scale=base) around the content window.
    fn draw_mac_chrome(&mut self, app: &App, win_w: i32, win_h: i32) {
        let base = (win_w as f32 / W as f32).min(win_h as f32 / H as f32).clamp(0.45, 2.5);
        let (scale, ox, oy) = content_transform(win_w, win_h);
        // Sonoma-style wallpaper: purple -> magenta -> coral bands + blobs.
        let bands = 48;
        for i in 0..bands {
            let t = i as f32 / bands as f32;
            let c = if t < 0.5 { lerp(0x2b1055, 0x8e2a8f, t * 2.0) }
                    else { lerp(0x8e2a8f, 0xe8546d, (t - 0.5) * 2.0) };
            let y = (win_h as f32 * t) as i32;
            let h = (win_h as f32 / bands as f32).ceil() as i32 + 1;
            self.fill_device(0, y, win_w, h, c);
        }
        self.scale = base;
        self.ox = ((win_w as f32 - W as f32 * base) / 2.0).round();
        self.oy = ((win_h as f32 - H as f32 * base) / 2.0).round();
        for (cx, cy, r, c) in [(150, 60, 190, 0x5a3a9e), (830, 90, 170, 0xb84a7e),
                                (480, 640, 220, 0x7a2a6e), (90, 560, 140, 0x3b1470)] {
            self.circle(cx, cy, r, c);
        }
        // Menu bar (frosted light strip).
        self.fill_rect(0, 0, W, 28, 0xf2f2f7);
        self.fill_rect(0, 27, W, 1, 0xd8d8e0);
        self.brand_logo(24, 14, 18);
        self.text(42, 19, "RustDroid", Font::Label, 0x1d1d1f, 90);
        let screen = if app.setup_open { "Setup" } else {
            match app.tab {
                rustdroid::gui_state::Tab::Play => "Games",
                rustdroid::gui_state::Tab::Install => "Install",
                rustdroid::gui_state::Tab::Keymap => "Keymap",
                rustdroid::gui_state::Tab::Settings => "Settings",
            }
        };
        let mut mx = 140;
        for item in [screen, "File", "Edit", "View", "Window", "Help"] {
            self.text(mx, 19, item, Font::Body, 0x3a3a3c, 80);
            mx += text_width(item, Font::Body) + 22;
        }
        let right = if app.busy { "Working..." }
            else if app.ready { "Ready" } else { "Setup needed" };
        self.text(960 - text_width(right, Font::Body) - 18, 19, right,
            Font::Body, 0x3a3a3c, 140);
        // Frosted window frame around content.
        self.scale = scale; self.ox = ox; self.oy = oy;
        self.rounded(-16, -12, W + 32, H + 24, 18, 0x1d1030);
        self.rounded(-14, -10, W + 28, H + 20, 16, 0xe8e8ef);
        self.rounded(-13, -9, W + 26, H + 18, 15, 0xf5f5f7);
        // Traffic lights on the window titlebar edge.
        for (i, c) in [0xff5f57u32, 0xfebc2e, 0x28c840].iter().enumerate() {
            self.circle(20 + i as i32 * 22, 6, 7, *c);
        }
        self.text_center(W / 2, 3, "RustDroid", Font::Small, 0x6e6e73, 160);
    }

    /// Loading bar overlay: always visible during install/setup/long
    /// work - stage text, animated bar, percent when known.
    fn draw_progress(&mut self, app: &App) {
        if !app.busy { return; }
        self.rounded(254, 474, 452, 104, 16, 0xc9c9d4);
        self.rounded(252, 470, 452, 104, 16, WHITE);
        // Animated spinner (12 spokes, frame-driven).
        let phase = self.clock.elapsed().as_secs_f32() * 10.0;
        for i in 0..12 {
            let a = std::f32::consts::PI * 2.0 * i as f32 / 12.0;
            let dist = ((i as f32 - phase % 12.0 + 12.0) % 12.0) / 12.0;
            let c = lerp(0x0a84ff, 0xc7c7cc, dist);
            self.circle(668 + (10.0 * a.cos()) as i32, 492 + (10.0 * a.sin()) as i32,
                if dist < 0.1 { 3 } else { 2 }, c);
        }
        self.text(276, 500, &truncate(&app.progress_stage, Font::Label, 380),
            Font::Label, 0x1d1d1f, 390);
        let (bx, bw) = (276, 404);
        self.rounded(bx, 514, bw, 12, 6, 0xe5e5ea);
        match app.progress_pct {
            Some(p) => {
                let filled = (bw as f32 * p.clamp(0.0, 100.0) / 100.0) as i32;
                if filled > 8 {
                    self.grad_rounded(bx, 514, filled, 12, 6, 0x3aa0ff, 0x0a64d8);
                    let stripe = bx + ((self.clock.elapsed().as_secs_f32()
                        * 140.0) as i32 % (filled + 40)) - 20;
                    if stripe > bx + 6 && stripe < bx + filled - 14 {
                        self.poly(&[(stripe, 515), (stripe + 12, 515),
                                    (stripe + 6, 525), (stripe - 6, 525)],
                                  0x8ec9ff);
                    }
                }
                self.text(bx, 546, &format!("{p:.0}%"), Font::Small, 0x6e6e73, 60);
            }
            None => {
                // Indeterminate: moving segment, animated by poll frame.
                let seg = 110;
                let span = bw - seg;
                let t = (self.clock.elapsed().as_secs_f32() * 1.6).sin()
                    * 0.5 + 0.5;
                let x = bx + (span as f32 * t) as i32;
                self.grad_rounded(x, 514, seg, 12, 6, 0x3aa0ff, 0x0a64d8);
                self.text(bx, 546, "Working - do not close", Font::Small, 0x6e6e73, 200);
            }
        }
    }

    fn render(&mut self, app: &App, win_w: i32, win_h: i32) {
        self.render_dirty(app, win_w, win_h, &[]);
    }

    /// Draw the whole frame offscreen; copy only `dirty` regions (device
    /// coords) to the window, or the full frame when dirty is empty.
    fn render_dirty(&mut self, app: &App, win_w: i32, win_h: i32,
                    dirty: &[(i32, i32, i32, i32)]) {
        use rustdroid::gui_state::{LineStyle, Tab};
        let (scale, ox, oy) = content_transform(win_w, win_h);
        self.scale = scale; self.ox = ox; self.oy = oy;
        let home = app.tab == Tab::Play && !app.setup_open;
        let key = if app.setup_open { 9 } else {
            match app.tab { Tab::Play => 0, Tab::Install => 1,
                            Tab::Keymap => 2, Tab::Settings => 3 }
        };
        if key != self.screen_key {
            if self.screen_key != 255 && !self.reduce_motion {
                self.trans_t = 0.0;
                self.last_tick = Instant::now();
            }
            self.screen_key = key;
        }
        self.renders += 1;
        self.ensure_fb(win_w, win_h);
        // Busy fast path: only the loading overlay changes between
        // frames. Restore its underlay, redraw overlay + Cancel, and
        // PutImage just that region (full-frame software render at
        // 30fps still cost ~40% of a core on this VM).
        if app.busy && dirty.is_empty() && self.trans_t >= 1.0
            && self.underlay_key == (win_w, win_h, key, scale.to_bits())
            && !self.underlay.is_empty() {
            let (ux, uy, uw, uh) = self.underlay_rect;
            for row in 0..uh {
                let dst = ((uy + row) * self.fb_w + ux) as usize;
                let src = (row * uw) as usize;
                self.fb[dst..dst + uw as usize]
                    .copy_from_slice(&self.underlay[src..src + uw as usize]);
            }
            self.scale = scale; self.ox = ox; self.oy = oy;
            self.draw_progress(app);
            for (i, w) in app.widgets().iter().enumerate() {
                if w.label == "Cancel" { self.draw_widget(app, i, w); }
            }
            self.present(self.underlay_rect);
            return;
        }
        if !app.busy { self.underlay.clear(); }
        // Window background matches the screen, so an expose-clear by the
        // server never flashes the wrong colour before our CopyArea lands.
        let want_bg = 0x2b1055; // wallpaper purple, expose-clear matches
        if want_bg != self.bg_color {
            self.bg_color = want_bg;
            let mut payload = Vec::with_capacity(12);
            payload.extend_from_slice(&self.window.to_le_bytes());
            payload.extend_from_slice(&2u32.to_le_bytes()); // CWBackPixel
            payload.extend_from_slice(&self.pixel(want_bg).to_le_bytes());
            let _ = self.send(2, 0, &payload); // ChangeWindowAttributes
        }
        // Dirty-region fast path (animation frames): the finished frame
        // is already in the framebuffer, so skip wallpaper/chrome/panels/
        // logo/text that the dirty rects do not touch. This is what
        // keeps 60fps hover/dock animation light on low-end PCs.
        let partial = !dirty.is_empty() && self.trans_t >= 1.0 && !app.busy;
        let drects: Vec<(i32, i32, i32, i32)> = dirty.iter().map(|d| {
            (((d.0 as f32 - ox) / scale) as i32 - 6,
             ((d.1 as f32 - oy) / scale) as i32 - 6,
             (d.2 as f32 / scale) as i32 + 12,
             (d.3 as f32 / scale) as i32 + 12)
        }).collect();
        let hits = |x: i32, y: i32, w: i32, h: i32| {
            !partial || drects.iter().any(|d|
                d.0 < x + w && x < d.0 + d.2 && d.1 < y + h && y < d.1 + d.3)
        };
        if !partial { self.draw_mac_chrome(app, win_w, win_h); }
        // Screen transition: content slides in with ease-out (chrome
        // stays fixed); 240ms, then fully static again.
        let slide = (1.0 - Self::ease(self.trans_t)) * 16.0 * scale;
        self.scale = scale; self.ox = ox + slide; self.oy = oy;
        // ---- Sidebar (macOS source list) ----
        if partial {
            for d in &drects {
                self.fill_rect(d.0, d.1, d.2, d.3,
                    if d.0 < 78 { 0xececf1 } else { 0xf5f5f7 });
            }
        }
        if hits(0, 0, 78, H) {
            self.fill_rect(0, 0, 78, H, 0xececf1);
            self.fill_rect(77, 0, 1, H, 0xd8d8e0);
            self.brand_logo(39, 38, 46);
            self.text_spaced(16, 74, "RUST", Font::Small, 0x6e6e73, 3);
            self.rounded(14, 596, 50, 22, 11, 0xdcdce4);
            self.text_center(39, 611, &format!("v{}", env!("CARGO_PKG_VERSION")),
                Font::Small, 0x3a3a3c, 48);
        }
        let _ = home;
        if app.setup_open {
            if hits(84, 292, 864, 176) { self.panel(84, 292, 864, 176, 10, INK); }
            self.zone_frame(84, 76, 864, 500, "LIGHT SETUP");
        } else {
            match app.tab {
                Tab::Play => if hits(100, 96, 845, 345) { self.draw_home(app) },
                Tab::Install => {
                    self.zone_frame(84, 76, 864, 500, "INSTALL A GAME");
                    if hits(84, 84, 864, 196) { self.panel(84, 84, 864, 196, 10, INK); }
                    if hits(84, 292, 864, 84) { self.panel(84, 292, 864, 84, 10, INK); }
                }
                Tab::Keymap => {
                    self.zone_frame(84, 76, 864, 500, "KEYMAP");
                    if hits(84, 148, 864, 328) { self.panel(84, 148, 864, 328, 10, INK); }
                }
                Tab::Settings => {
                    self.zone_frame(84, 76, 864, 500, "SETTINGS");
                    if hits(84, 84, 864, 92) { self.panel(84, 84, 864, 92, 10, INK); }
                    if hits(84, 188, 864, 128) { self.panel(84, 188, 864, 128, 10, INK); }
                    if hits(84, 328, 864, 84) { self.panel(84, 328, 864, 84, 10, INK); }
                    if hits(84, 424, 864, 164) { self.panel(84, 424, 864, 164, 10, INK); }
                }
            }
        }
        for (i, w) in app.widgets().iter().enumerate() {
            if hits(w.rect.x - 8, w.rect.y - 14, w.rect.w + 16, w.rect.h + 22) {
                self.draw_widget(app, i, w);
            }
        }
        for line in if partial { Vec::new() } else { app.content_lines() } {
            let (font, color) = match line.style {
                LineStyle::Hero => (Font::Hero, INK),
                LineStyle::HeroAccent => (Font::Hero, RED),
                LineStyle::Title => (Font::Title, INK),
                LineStyle::Heading => (Font::Head, INK),
                LineStyle::Body => (Font::Body, INK),
                LineStyle::Muted => (Font::Body, MUTED),
                LineStyle::Small => (Font::Small, MUTED),
                LineStyle::Pass => (Font::Small, 0x0d7a55),
                LineStyle::Warn => (Font::Small, RED),
                LineStyle::Fail => (Font::Small, RED),
                LineStyle::Mono => (Font::Small, MUTED),
                LineStyle::Accent => (Font::Body, RED),
            };
            let mut text = line.text.as_str();
            let mut x = line.x;
            let mut color = color;
            for (tag, dot) in [("[FAIL] ", RED), ("[PASS] ", TEAL), ("[WARN] ", GOLD)] {
                if let Some(rest) = text.strip_prefix(tag) {
                    self.circle(x + 4, line.y - 4, 5, dot);
                    text = rest;
                    x += 18;
                    color = MUTED;
                    break;
                }
            }
            // Status line sits on the light macOS window: dark text.
            // (White here made outcomes invisible - Rusty updater bug.)
            if line.y >= 620 && !home { color = INK; }
            if matches!(line.style, LineStyle::Heading) && text != "Library" {
                self.text(x, line.y, &text.to_uppercase(), font, color, 936 - x);
            } else {
                self.text(x, line.y, text, font, color, 936 - x);
            }
        }
        // Toolbar hairline + overlay scrollbar cue (macOS interior).
        if !partial {
            self.fill_rect(78, 76, 882, 1, 0xe5e5ea);
            self.rounded(948, 120, 6, 180, 3, 0xc7c7cc);
        }
        // Dock pill behind dock icons + loading overlay on top.
        self.ox = ox;
        if hits(310, 566, 340, 74) {
            self.rounded(326, 588, 308, 52, 16, 0xd8d8e2);
            self.rounded(327, 589, 306, 50, 15, 0xf2f2f7);
            for (i, w) in app.widgets().iter().enumerate() {
                if w.label.starts_with("Dock ") { self.draw_widget(app, i, w); }
            }
        }
        if app.busy {
            // Save pixels under the overlay for busy fast-path frames.
            let ux = (ox + 244.0 * scale).floor() as i32;
            let uy = (oy + 462.0 * scale).floor() as i32;
            let uw = (468.0 * scale).ceil() as i32;
            let uh = (120.0 * scale).ceil() as i32;
            let (ux, uy) = (ux.clamp(0, self.fb_w), uy.clamp(0, self.fb_h));
            let uw = uw.min(self.fb_w - ux);
            let uh = uh.min(self.fb_h - uy);
            self.underlay.clear();
            for row in 0..uh {
                let src = ((uy + row) * self.fb_w + ux) as usize;
                self.underlay.extend_from_slice(&self.fb[src..src + uw as usize]);
            }
            self.underlay_rect = (ux, uy, uw, uh);
            self.underlay_key = (win_w, win_h, key, scale.to_bits());
        }
        self.draw_progress(app);
        if app.busy {
            for (i, w) in app.widgets().iter().enumerate() {
                if w.label == "Cancel" { self.draw_widget(app, i, w); }
            }
        }
        if dirty.is_empty() {
            self.present((0, 0, win_w, win_h));
        } else {
            for rect in dirty { self.present(*rect); }
        }
    }

    fn sync_fullscreen(&mut self, app: &App) {
        if app.fullscreen == self.fs_sent { return; }
        self.fs_sent = app.fullscreen;
        if self.net_wm_state == 0 || self.net_fullscreen == 0 { return; }
        let mut ev = [0u8; 32];
        ev[0] = 33; // ClientMessage
        ev[1] = 32; // format
        ev[4..8].copy_from_slice(&self.window.to_le_bytes());
        ev[8..12].copy_from_slice(&self.net_wm_state.to_le_bytes());
        let data: [u32; 5] = [if app.fullscreen { 1 } else { 0 },
            self.net_fullscreen, 0, 1, 0]; // add/remove, atom, -, source=app
        for (i, v) in data.iter().enumerate() {
            ev[12 + i * 4..16 + i * 4].copy_from_slice(&v.to_le_bytes());
        }
        let mut payload = Vec::with_capacity(40);
        payload.extend_from_slice(&self.root.to_le_bytes());
        payload.extend_from_slice(&((1u32 << 20) | (1u32 << 19)).to_le_bytes());
        payload.extend_from_slice(&ev);
        let _ = self.send(25, 0, &payload); // SendEvent, propagate=false
        let _ = self.stream.flush();
    }

    fn keysym(&self, keycode: u8, shifted: bool) -> u32 {
        let idx = (keycode.saturating_sub(self.min_keycode)) as usize * self.keysyms_per
            + if shifted && self.keysyms_per > 1 { 1 } else { 0 };
        let sym = self.keysyms.get(idx).copied().unwrap_or(0);
        if sym != 0 { return sym; }
        // Fallback: Linux X keycodes are evdev code + 8 on Xorg/XWayland.
        // Covers typing paths/packages even if the server gave no mapping.
        let (base, shifted_sym): (u32, u32) = match keycode {
            9 => (0xff1b, 0xff1b),   // Esc
            95 => (0xffc8, 0xffc8),  // F11
            22 => (0xff08, 0xff08),  // BackSpace
            23 => (0xff09, 0xff09),  // Tab
            36 => (0xff0d, 0xff0d),  // Return
            65 => (0x20, 0x20),      // Space
            10 => (0x31, 0x21), 11 => (0x32, 0x40), 12 => (0x33, 0x23),
            13 => (0x34, 0x24), 14 => (0x35, 0x25), 15 => (0x36, 0x5e),
            16 => (0x37, 0x26), 17 => (0x38, 0x2a), 18 => (0x39, 0x28),
            19 => (0x30, 0x29), 20 => (0x2d, 0x5f), 21 => (0x3d, 0x2b),
            34 => (0x5b, 0x7b), 35 => (0x5d, 0x7d), 47 => (0x3b, 0x3a),
            48 => (0x27, 0x22), 49 => (0x60, 0x7e), 51 => (0x5c, 0x7c),
            59 => (0x2c, 0x3c), 60 => (0x2e, 0x3e), 61 => (0x2f, 0x3f),
            24 => (0x71, 0x51), 25 => (0x77, 0x57), 26 => (0x65, 0x45),
            27 => (0x72, 0x52), 28 => (0x74, 0x54), 29 => (0x79, 0x59),
            30 => (0x75, 0x55), 31 => (0x69, 0x49), 32 => (0x6f, 0x4f),
            33 => (0x70, 0x50), 38 => (0x61, 0x41), 39 => (0x73, 0x53),
            40 => (0x64, 0x44), 41 => (0x66, 0x46), 42 => (0x67, 0x47),
            43 => (0x68, 0x48), 44 => (0x6a, 0x4a), 45 => (0x6b, 0x4b),
            46 => (0x6c, 0x4c), 52 => (0x7a, 0x5a), 53 => (0x78, 0x58),
            54 => (0x63, 0x43), 55 => (0x76, 0x56), 56 => (0x62, 0x42),
            57 => (0x6e, 0x4e), 58 => (0x6d, 0x4d),
            _ => (0, 0),
        };
        if shifted { shifted_sym } else { base }
    }
}

fn xauthority_cookie(display_num: &str) -> Option<Vec<u8>> {
    let path = env::var("XAUTHORITY").unwrap_or_else(|_| {
        format!("{}/.Xauthority", env::var("HOME").unwrap_or_default())
    });
    let data = fs::read(path).ok()?;
    let mut i = 0usize;
    let mut fallback = None;
    while i + 2 <= data.len() {
        let field = |data: &[u8], i: &mut usize| -> Option<Vec<u8>> {
            if *i + 2 > data.len() { return None; }
            let len = u16::from_be_bytes([data[*i], data[*i + 1]]) as usize;
            *i += 2;
            if *i + len > data.len() { return None; }
            let v = data[*i..*i + len].to_vec();
            *i += len;
            Some(v)
        };
        if i + 2 > data.len() { break; }
        i += 2; // family
        let _addr = field(&data, &mut i)?;
        let number = field(&data, &mut i)?;
        let name = field(&data, &mut i)?;
        let cookie = field(&data, &mut i)?;
        if name == b"MIT-MAGIC-COOKIE-1" {
            if number == display_num.as_bytes() {
                return Some(cookie);
            }
            fallback = Some(cookie);
        }
    }
    fallback
}

/// macOS-lookalike layout: menu bar on top, frosted window centred on a
/// wallpaper, Dock below. Content design space (960x640) is scaled into
/// the window; clicks use the exact same transform.
fn content_transform(win_w: i32, win_h: i32) -> (f32, f32, f32) {
    let base = (win_w as f32 / W as f32).min(win_h as f32 / H as f32).clamp(0.45, 2.5);
    // 0.90 (was 0.855): bigger content = bigger device-pixel text.
    // Origin snapped to whole device pixels so text baselines do not
    // sit on a half-pixel and blur (real-display unclear UI, v0.7.10).
    let scale = base * 0.90;
    let ox = ((win_w as f32 - W as f32 * scale) / 2.0).round();
    let oy = ((win_h as f32 - H as f32 * scale) / 2.0 + 14.0 * base).round();
    (scale, ox, oy)
}
fn design_coords(win_w: i32, win_h: i32, px: i32, py: i32) -> (i32, i32) {
    let (scale, ox, oy) = content_transform(win_w, win_h);
    (((px as f32 - ox) / scale) as i32, ((py as f32 - oy) / scale) as i32)
}

fn connect() -> Result<X, String> {
    let display = env::var("DISPLAY").map_err(|_| {
        "no DISPLAY set. rustdroid-gui needs X11 or XWayland (on a Wayland desktop DISPLAY is normally set for XWayland apps). The CLI works without a display: rustdroid doctor".to_string()
    })?;
    // DISPLAY forms: :0, :0.0, host:0.0 — unix socket for local displays.
    let after_colon = display.rsplit(':').next().unwrap_or("0");
    let num = after_colon.split('.').next().unwrap_or("0");
    let path = format!("/tmp/.X11-unix/X{num}");
    let mut stream = UnixStream::connect(&path)
        .map_err(|e| format!("cannot connect to X server at {path} (DISPLAY={display}): {e}"))?;

    let cookie = xauthority_cookie(num);
    let (auth_name, auth_data): (&[u8], &[u8]) = match &cookie {
        Some(c) => (b"MIT-MAGIC-COOKIE-1", c.as_slice()),
        None => (b"", b""),
    };
    let mut hello = Vec::new();
    hello.push(b'l');
    hello.push(0);
    hello.extend_from_slice(&11u16.to_le_bytes());
    hello.extend_from_slice(&0u16.to_le_bytes());
    hello.extend_from_slice(&(auth_name.len() as u16).to_le_bytes());
    hello.extend_from_slice(&(auth_data.len() as u16).to_le_bytes());
    hello.extend_from_slice(&[0, 0]);
    hello.extend_from_slice(auth_name);
    hello.resize(hello.len() + pad4(auth_name.len()), 0);
    hello.extend_from_slice(auth_data);
    hello.resize(hello.len() + pad4(auth_data.len()), 0);
    stream.write_all(&hello).map_err(|e| e.to_string())?;

    let mut head = [0u8; 8];
    stream.read_exact(&mut head).map_err(|e| e.to_string())?;
    if head[0] != 1 {
        let reason_len = head[1] as usize;
        let mut reason = vec![0u8; reason_len + pad4(reason_len)];
        let _ = stream.read_exact(&mut reason);
        return Err(format!("X server refused connection: {}",
            String::from_utf8_lossy(&reason[..reason_len])));
    }
    let extra = u16::from_le_bytes([head[6], head[7]]) as usize * 4;
    let mut setup = vec![0u8; extra];
    stream.read_exact(&mut setup).map_err(|e| e.to_string())?;
    if setup.len() < 32 {
        return Err("short X11 setup reply".into());
    }
    let u32at = |b: &[u8], o: usize| u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
    let rid_base = u32at(&setup, 4);
    let vendor_len = u16::from_le_bytes([setup[16], setup[17]]) as usize;
    let num_roots = setup[20] as usize;
    let num_formats = setup[21] as usize;
    let min_keycode = setup[26];
    let max_keycode = setup[27];
    if num_roots == 0 {
        return Err("X server reported no screens".into());
    }
    let root_off = 32 + vendor_len + pad4(vendor_len) + num_formats * 8;
    if root_off + 40 > setup.len() {
        return Err("short X11 root screen".into());
    }
    let root = u32at(&setup, root_off);
    let root_visual = u32at(&setup, root_off + 32);
    let root_depth = setup[root_off + 38];
    // Visual masks: Xvfb/XWayland may be BGR; convert RGB properly.
    let mut masks = (0xff0000u32, 0xff00u32, 0xffu32);
    {
        let n_depths = setup[root_off + 39] as usize;
        let mut off = root_off + 40;
        for _ in 0..n_depths {
            if off + 8 > setup.len() { break; }
            let n_vis = u16::from_le_bytes([setup[off + 2], setup[off + 3]]) as usize;
            off += 8;
            for _ in 0..n_vis {
                if off + 24 > setup.len() { break; }
                if u32at(&setup, off) == root_visual {
                    masks = (u32at(&setup, off + 8), u32at(&setup, off + 12), u32at(&setup, off + 16));
                }
                off += 24;
            }
        }
    }

    let mut x = X {
        stream, rid_base, rid_next: 0, root, root_depth, root_visual,
        min_keycode, max_keycode, window: 0, gc: 0, font: 0,
        keysyms: Vec::new(), keysyms_per: 0, wm_delete: 0,
        net_wm_state: 0, net_fullscreen: 0, fs_sent: false,
        true_color: root_depth >= 24, hover: None, hover_prev: None,
        hover_t: 1.0, prev_t: 0.0, press_t: 0.0, widget_t: 1.0,
        bounce_t: 1.0, bounce_idx: None, frame_no: 0,
        trans_t: 0.0, screen_key: 255, mouse: (-999, -999),
        last_tick: Instant::now(), clock: Instant::now(),
        reduce_motion: env::var_os("RUSTDROID_REDUCE_MOTION").is_some(),
        pressed: false,
        masks,
        scale: 1.0, ox: 0.0, oy: 0.0,
        fb: Vec::new(), fb_w: 0, fb_h: 0, underlay: Vec::new(),
        underlay_rect: (0, 0, 0, 0), underlay_key: (0, 0, 255, 0), bg_color: CREAM_BG,
        pending: VecDeque::new(),
        debug: env::var_os("RUSTDROID_GUI_DEBUG").is_some(),
        renders: 0, presents: 0, expose_presents: 0,
    };

    // Text uses embedded glyph bitmaps (font_data); no core X font needed.

    // Window
    x.window = x.new_id();
    let event_mask: u32 = (1 << 0) | (1 << 2) | (1 << 3) | (1 << 6) | (1 << 15) | (1 << 17); // Key|BtnPress|BtnRelease|Motion|Exposure|Structure
    let mut payload = Vec::new();
    payload.extend_from_slice(&x.window.to_le_bytes());
    payload.extend_from_slice(&x.root.to_le_bytes());
    payload.extend_from_slice(&0i16.to_le_bytes()); // x
    payload.extend_from_slice(&0i16.to_le_bytes()); // y
    payload.extend_from_slice(&(W as u16).to_le_bytes());
    payload.extend_from_slice(&(H as u16).to_le_bytes());
    payload.extend_from_slice(&0u16.to_le_bytes()); // border
    payload.extend_from_slice(&1u16.to_le_bytes()); // InputOutput
    payload.extend_from_slice(&x.root_visual.to_le_bytes());
    // CWBackPixel|CWBitGravity|CWWinGravity|CWBackingStore|CWEventMask.
    // Backing store + NorthWest gravity: resize/move damage is restored by
    // the server instead of flashing cleared regions at the user.
    payload.extend_from_slice(&((1u32 << 1) | (1u32 << 4) | (1u32 << 5)
        | (1u32 << 6) | (1u32 << 11)).to_le_bytes());
    payload.extend_from_slice(&x.pixel(CREAM_BG).to_le_bytes());
    payload.extend_from_slice(&1u32.to_le_bytes()); // bit gravity NorthWest
    payload.extend_from_slice(&1u32.to_le_bytes()); // win gravity NorthWest
    payload.extend_from_slice(&1u32.to_le_bytes()); // backing store WhenMapped
    payload.extend_from_slice(&event_mask.to_le_bytes());
    x.send(1, x.root_depth, &payload).map_err(|e| e.to_string())?; // CreateWindow

    // GC
    x.gc = x.new_id();
    let mut payload = Vec::new();
    payload.extend_from_slice(&x.gc.to_le_bytes());
    payload.extend_from_slice(&x.window.to_le_bytes());
    let mut mask = 4u32 | 8u32 | (1u32 << 16); // fg|bg|graphics-exposures
    if x.font != 0 { mask |= 1 << 14; }
    payload.extend_from_slice(&mask.to_le_bytes());
    payload.extend_from_slice(&TEXT.to_le_bytes());
    payload.extend_from_slice(&BG.to_le_bytes());
    if x.font != 0 { payload.extend_from_slice(&x.font.to_le_bytes()); }
    payload.extend_from_slice(&0u32.to_le_bytes()); // graphics-exposures = false
    x.send(55, 0, &payload).map_err(|e| e.to_string())?; // CreateGC

    // Title + WM_DELETE
    let wm_protocols = x.intern_atom("WM_PROTOCOLS");
    x.wm_delete = x.intern_atom("WM_DELETE_WINDOW");
    x.net_wm_state = x.intern_atom("_NET_WM_STATE");
    x.net_fullscreen = x.intern_atom("_NET_WM_STATE_FULLSCREEN");
    if wm_protocols != 0 && x.wm_delete != 0 {
        let mut payload = Vec::new();
        payload.extend_from_slice(&x.window.to_le_bytes());
        payload.extend_from_slice(&wm_protocols.to_le_bytes());
        payload.extend_from_slice(&4u32.to_le_bytes()); // XA_ATOM
        payload.push(32); // format
        payload.extend_from_slice(&[0, 0, 0]);
        payload.extend_from_slice(&1u32.to_le_bytes()); // 1 element
        payload.extend_from_slice(&x.wm_delete.to_le_bytes());
        let _ = x.send(18, 0, &payload); // ChangeProperty, mode=Replace
    }
    {
        let title = b"RustDroid";
        let mut payload = Vec::new();
        payload.extend_from_slice(&x.window.to_le_bytes());
        payload.extend_from_slice(&39u32.to_le_bytes()); // XA_WM_NAME
        payload.extend_from_slice(&31u32.to_le_bytes()); // XA_STRING
        payload.push(8); // format
        payload.extend_from_slice(&[0, 0, 0]);
        payload.extend_from_slice(&(title.len() as u32).to_le_bytes());
        payload.extend_from_slice(title);
        let _ = x.send(18, 0, &payload);
    }

    // Keyboard mapping
    {
        let count = (x.max_keycode - x.min_keycode + 1).min(200);
        let mut payload = Vec::new();
        payload.push(count);
        payload.extend_from_slice(&[0, 0, 0]);
        let _ = x.send(101, x.min_keycode, &payload); // GetKeyboardMapping
        loop {
            match x.read_packet() {
                Ok(Packet::Reply(r)) if r.len() >= 32 => {
                    if env::var_os("RUSTDROID_GUI_DEBUG").is_some() {
                        eprintln!("kbd reply len={} per={} lenfield={}", r.len(), r[1],
                            u32::from_le_bytes([r[4], r[5], r[6], r[7]]));
                    }
                    x.keysyms_per = r[1] as usize;
                    for chunk in r[32..].chunks_exact(4) {
                        x.keysyms.push(u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
                    }
                    break;
                }
                Ok(Packet::Error(_)) => break,
                Ok(_) => continue,
                Err(e) => return Err(e.to_string()),
            }
        }
    }

    x.send(8, 0, &x.window.to_le_bytes()).map_err(|e| e.to_string())?; // MapWindow
    // Take keyboard focus (needed where no WM assigns it, e.g. Xvfb).
    let mut payload = Vec::new();
    payload.extend_from_slice(&x.window.to_le_bytes());
    payload.extend_from_slice(&0u32.to_le_bytes()); // CurrentTime
    let _ = x.send(42, 1, &payload); // SetInputFocus, revertTo=PointerRoot
    let _ = x.stream.flush();
    Ok(x)
}

fn main() {
    // Broken pipe (e.g. `rustdroid doctor | head`) must exit quietly,
    // not panic. SIGPIPE=13, SIG_DFL=0 via libc signal (std-only).
    unsafe {
        extern "C" { fn signal(signum: i32, handler: usize) -> usize; }
        signal(13, 0);
    }
    let args: Vec<String> = env::args().skip(1).collect();
    match args.first().map(|s| s.as_str()) {
        Some("--help") | Some("-h") => {
            println!("RustDroid GUI (rustdroid-gui) — Android gaming shell for Linux\n\
                      Screens: Home, Install (.apk/.apks/.xapk/.apkm), Keymap, Settings, light Setup (droiduin).\n\
                      Full screen: expand button or F11, Esc leaves. Needs X11 or XWayland (DISPLAY). Zero crates, event-driven repaint only.");
            return;
        }
        Some("--version") | Some("-V") => {
            println!("rustdroid-gui {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        Some("--demo") => {}
        Some(other) => {
            eprintln!("unknown argument '{other}' (try --help)");
            exit(2);
        }
        None => {}
    }

    let mut x = match connect() {
        Ok(x) => x,
        Err(e) => {
            eprintln!("rustdroid-gui: {e}");
            exit(2);
        }
    };
    let mut app = App::new();
    if args.first().map(|s| s.as_str()) == Some("--demo") {
        // Deterministic states for screenshot verification (no execution).
        use rustdroid::gui_state::{SetupPhase, Tab};
        app = App::blank();
        // Optional real game files after the demo state name:
        // --demo home /path/spd.apk /path/luanti.apk (real logos).
        let demo_files: Vec<String> = args.iter().skip(2)
            .filter(|a| [".apk", ".apks", ".xapk", ".apkm"].iter()
                .any(|e| a.to_lowercase().ends_with(e)))
            .cloned().collect();
        if demo_files.is_empty() {
            app.recent = vec!["/home/user/Downloads/roblox.apk".into(),
                              "/home/user/Downloads/subway-surfers.xapk".into()];
        } else {
            app.recent = demo_files;
        }
        app.refresh_icons();
        match args.get(1).map(|s| s.as_str()) {
            Some("home") => { app.ready = true; }
            Some("home-hover") => { app.ready = true; }
            Some("fullscreen") => {
                app.ready = true; app.fullscreen = true;
                app.status = "Full screen ON - press F11 or Esc to leave".into();
            }
            Some("install") => { app.tab = Tab::Install; }
            Some("install-gate") => { app.tab = Tab::Install; app.setup_open = true;
                app.pending_install = Some("/home/user/Downloads/game.apk".into());
                app.status = "Engine needed first - press Set up RustDroid, your game installs automatically after".into();
                app.log = vec![app.status.clone()];
                app.setup_log = vec!["Game kept: /home/user/Downloads/game.apk".into(),
                    "Press Set up RustDroid - it installs automatically after setup.".into()]; }
            Some("keymap") => {
                app.tab = Tab::Keymap;
                app.load_keymap();
            }
            Some("settings") => { app.tab = Tab::Settings; app.refresh_doctor(); }
            Some("update") => { app.tab = Tab::Settings; app.refresh_doctor();
                app.update_available = Some("0.7.19".into());
                app.update_status = "Update 0.7.19 available - press Update now".into();
                app.status = app.update_status.clone(); }
            Some("update-error") => { app.tab = Tab::Settings; app.refresh_doctor();
                app.update_failed = true;
                app.update_status = "Update check failed: GitHub rate limit hit (HTTP 403) - wait, then Retry".into();
                app.status = app.update_status.clone(); }
            Some("update-current") => { app.tab = Tab::Settings; app.refresh_doctor();
                app.update_status = format!("RustDroid {} is up to date",
                    env!("CARGO_PKG_VERSION"));
                app.status = app.update_status.clone(); }
            Some("settings-advanced") => {
                app.tab = Tab::Settings; app.advanced = true; app.refresh_doctor();
            }
            Some("setup-welcome") => { app.setup_open = true; }
            Some("setup-details") => { app.setup_open = true; app.setup_details = true; }
            Some("setup-done") => {
                app.setup_open = true; app.setup_phase = SetupPhase::Done; app.ready = true;
                app.setup_log = vec!["[done] Install droiduin (light default)".into(),
                                     "[done] Downloads via microG/Aurora/F-Droid".into()];
            }
            Some("progress") => {
                app.ready = true; app.busy = true;
                app.progress_stage = "Installing game".into();
                app.progress_pct = Some(62.0);
                app.status = "Installing game - 62%".into();
            }
            Some("setup-failed") => {
                app.setup_open = true; app.setup_phase = SetupPhase::Failed;
                app.setup_log = vec!["[STOP] Check this PC".into(),
                    "Fix: install droiduin (rustdroid runtime droiduin), then run setup again.".into()];
            }
            _ => {}
        }
    }
    let (mut win_w, mut win_h) = (W, H);
    if args.get(1).map(|s| s.as_str()) == Some("home-hover") {
        x.hover = app.widgets().iter().position(|w| w.label.contains("roblox"));
    }
    x.render(&app, win_w, win_h);

    // Blocking event loop: 0% CPU idle, repaint only on events.
    // Expose sub-rectangles are coalesced (count field) and answered from
    // the framebuffer; resize bursts are coalesced to one frame; hover copies
    // only the changed widget region. No full redraw loop anywhere.
    let mut expose_union: Option<(i32, i32, i32, i32)> = None;
    loop {
        // While a job runs, wake every 80ms to animate the loading bar
        // and collect progress - never a frozen silent window.
        let _ = x.stream.set_read_timeout(
            if x.animating(app.busy || app.focus.is_some()) {
                Some(Duration::from_millis(16))
            } else { None });
        match x.read_packet() {
            Ok(Packet::Event(e)) => {
                if env::var_os("RUSTDROID_GUI_DEBUG").is_some() {
                    eprintln!("event type={} detail={}", e[0], e[1]);
                }
                match e[0] & 0x7f {
                    12 => {
                        // Expose: x/y/w/h at 8/10/12/14, count (more coming) at 16.
                        let ex = u16::from_le_bytes([e[8], e[9]]) as i32;
                        let ey = u16::from_le_bytes([e[10], e[11]]) as i32;
                        let ew = u16::from_le_bytes([e[12], e[13]]) as i32;
                        let eh = u16::from_le_bytes([e[14], e[15]]) as i32;
                        let count = u16::from_le_bytes([e[16], e[17]]);
                        expose_union = Some(match expose_union {
                            None => (ex, ey, ew, eh),
                            Some((ux, uy, uw, uh)) => {
                                let x0 = ux.min(ex); let y0 = uy.min(ey);
                                let x1 = (ux + uw).max(ex + ew);
                                let y1 = (uy + uh).max(ey + eh);
                                (x0, y0, x1 - x0, y1 - y0)
                            }
                        });
                        if count == 0 {
                            let rect = expose_union.take().unwrap();
                            if !x.present_expose(rect, win_w, win_h) {
                                x.render(&app, win_w, win_h);
                            }
                        }
                    }
                    6 => { // Motion: hover easing + Dock magnification
                        let (cx, cy) = design_coords(win_w, win_h,
                            i16::from_le_bytes([e[24], e[25]]) as i32,
                            i16::from_le_bytes([e[26], e[27]]) as i32);
                        let widgets = app.widgets();
                        let hover = widgets.iter().position(|w| w.rect.contains(cx, cy));
                        let dock_move = cy > 548 || x.mouse.1 > 548;
                        let moved = (cx - x.mouse.0).abs() > 3
                            || (cy - x.mouse.1).abs() > 3;
                        x.mouse = (cx, cy);
                        if hover != x.hover {
                            x.hover_prev = x.hover;
                            x.prev_t = x.hover_t;
                            x.hover = hover;
                            x.hover_t = 0.0;
                            x.last_tick = Instant::now();
                            let mut dirty: Vec<(i32, i32, i32, i32)> = Vec::new();
                            for idx in [x.hover_prev, hover].into_iter().flatten() {
                                if let Some(w) = widgets.get(idx) {
                                    dirty.push(x.design_rect_to_device(w.rect));
                                }
                            }
                            if dock_move {
                                dirty.push(x.design_rect_to_device(
                                    rustdroid::gui_state::Rect {
                                        x: 310, y: 566, w: 340, h: 74 }));
                            }
                            x.render_dirty(&app, win_w, win_h, &dirty);
                        } else if dock_move && moved {
                            x.hover_t = 1.0;
                            let dirty = vec![x.design_rect_to_device(
                                rustdroid::gui_state::Rect {
                                    x: 310, y: 566, w: 340, h: 74 })];
                            x.render_dirty(&app, win_w, win_h, &dirty);
                        }
                    }
                    5 => { // ButtonRelease: only if a press visual is showing
                        if x.pressed {
                            x.pressed = false;
                            let widgets = app.widgets();
                            let dirty: Vec<(i32, i32, i32, i32)> = x.hover
                                .and_then(|i| widgets.get(i))
                                .map(|w| x.design_rect_to_device(w.rect))
                                .into_iter().collect();
                            x.render_dirty(&app, win_w, win_h, &dirty);
                        }
                    }
                    4 => {
                        // ButtonPress: detail=button, event-x/y at 24/26
                        if e[1] == 1 {
                            x.pressed = true;
                            x.widget_t = 0.0;
                            x.bounce_idx = x.hover;
                            x.bounce_t = 0.0;
                            x.last_tick = Instant::now();
                            let mut payload = Vec::new();
                            payload.extend_from_slice(&x.window.to_le_bytes());
                            payload.extend_from_slice(&0u32.to_le_bytes());
                            let _ = x.send(42, 1, &payload); // SetInputFocus
                            let (cx, cy) = design_coords(win_w, win_h,
                                i16::from_le_bytes([e[24], e[25]]) as i32,
                                i16::from_le_bytes([e[26], e[27]]) as i32);
                            app.click(cx, cy);
                            x.sync_fullscreen(&app);
                            x.render(&app, win_w, win_h);
                        }
                    }
                    2 => {
                        // KeyPress: detail=keycode, state at 28
                        let state = u16::from_le_bytes([e[28], e[29]]);
                        let sym = x.keysym(e[1], state & 1 != 0);
                        if env::var_os("RUSTDROID_GUI_DEBUG").is_some() {
                            eprintln!("key code={} sym={sym:#x} focus={:?} per={} n={} min={}",
                                e[1], app.focus, x.keysyms_per, x.keysyms.len(), x.min_keycode);
                        }
                        let handled = match sym {
                            0xff09 => { app.key_next(); true } // Tab focus path
                            0xff0d if app.focus.is_none() => { app.key_activate(); true }
                            0xff08 => { app.backspace(); true }
                            0xffc8 => { app.toggle_fullscreen(); true } // F11
                            0xff1b => { if !app.exit_fullscreen() { app.focus = None; } true }
                            0x20..=0x7e => {
                                if let Some(c) = char::from_u32(sym) {
                                    app.type_char(c);
                                }
                                true
                            }
                            _ => false, // unhandled key: no repaint at all
                        };
                        if handled {
                            x.sync_fullscreen(&app);
                            x.render(&app, win_w, win_h);
                        }
                    }
                    22 => {
                        // ConfigureNotify: width/height at 20/22. A drag-resize
                        // sends a burst; drain until 8ms quiet, render once.
                        let mut nw = u16::from_le_bytes([e[20], e[21]]) as i32;
                        let mut nh = u16::from_le_bytes([e[22], e[23]]) as i32;
                        let _ = x.stream.set_read_timeout(Some(Duration::from_millis(12)));
                        loop {
                            match x.read_socket_packet() {
                                Ok(Packet::Event(ev)) if ev[0] & 0x7f == 22 => {
                                    nw = u16::from_le_bytes([ev[20], ev[21]]) as i32;
                                    nh = u16::from_le_bytes([ev[22], ev[23]]) as i32;
                                }
                                // Exposes interleaved with a resize burst are
                                // covered by the one full frame at the end.
                                Ok(Packet::Event(ev)) if ev[0] & 0x7f == 12 => {}
                                Ok(other) => { x.pending.push_back(other); break; }
                                Err(_) => break, // quiet: burst over
                            }
                        }
                        let _ = x.stream.set_read_timeout(None);
                        if nw != win_w || nh != win_h {
                            win_w = nw; win_h = nh;
                            x.render(&app, win_w, win_h);
                        }
                    }
                    33 => {
                        // ClientMessage: data[0] atom at 12
                        let atom = u32::from_le_bytes([e[12], e[13], e[14], e[15]]);
                        if atom == x.wm_delete && x.wm_delete != 0 {
                            break;
                        }
                    }
                    _ => {}
                }
            }
            Ok(Packet::Error(e)) => eprintln!("x11 error: code={} major={}", e[1], e[10]),
            Ok(Packet::Reply(_)) => {}
            Err(e) if matches!(e.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {
                // 16ms animation tick (only while animating/busy).
                let was_busy = app.busy;
                if was_busy { app.poll_job(); }
                let still = x.tick_anim(app.busy);
                x.frame_no += 1;
                // Hover/dock-only animation renders at 30fps (plenty
                // smooth, half the CPU); transitions + loading at 60.
                if !was_busy && x.trans_t >= 1.0 && x.frame_no % 2 == 1
                    && x.animating(false) {
                    continue;
                }
                // Loading animation at 30fps: full-frame software render
                // + PutImage at 60fps costs too much on low-end PCs;
                // the bar/spinner stay smooth at 30.
                if was_busy && app.busy && x.frame_no % 2 == 1 {
                    continue;
                }
                if was_busy || x.trans_t < 1.0 {
                    x.render(&app, win_w, win_h);
                } else {
                    let widgets = app.widgets();
                    let mut dirty: Vec<(i32, i32, i32, i32)> = Vec::new();
                    for idx in [x.hover_prev, x.hover].into_iter().flatten() {
                        if let Some(w) = widgets.get(idx) {
                            dirty.push(x.design_rect_to_device(w.rect));
                        }
                    }
                    if x.mouse.1 > 548 {
                        dirty.push(x.design_rect_to_device(
                            rustdroid::gui_state::Rect {
                                x: 310, y: 566, w: 340, h: 74 }));
                    }
                    if dirty.is_empty() { x.render(&app, win_w, win_h); }
                    else { x.render_dirty(&app, win_w, win_h, &dirty); }
                }
                let _ = still;
            }
            Err(_) => break, // X server gone
        }
    }
}

#[cfg(test)]
mod crisp_tests {
    use super::*;
    #[test]
    fn atlas_has_grayscale_coverage_not_1bit() {
        // v0.7.10 bug: glyphs thresholded to 1 bit. Atlas must carry
        // intermediate coverage levels for antialiasing.
        let (_, blob) = Font::Body.data();
        let (_, gw, gh, _, _, rows) = glyph(Font::Body, 'a');
        let mut levels = std::collections::HashSet::new();
        for y in 0..gh { for x in 0..gw {
            levels.insert((cov_at(blob, rows, gw, gh, x, y) * 15.0) as i32);
        } }
        assert!(levels.len() > 4, "coverage levels: {levels:?}");
        assert!(levels.iter().any(|v| *v > 0 && *v < 15));
    }
    #[test]
    fn atlas_is_supersampled_and_metrics_sane() {
        assert_eq!(font_data::FONT_SS, 3.0);
        let w = text_width("RustDroid", Font::Body);
        assert!((55..=75).contains(&w), "width {w}");
        assert!(text_width("Your games", Font::Title) > 90);
    }
    #[test]
    fn content_origin_snapped_and_scale_up() {
        let (scale, ox, oy) = content_transform(960, 640);
        assert!((scale - 0.90).abs() < 0.001);
        assert_eq!(ox.fract(), 0.0);
        assert_eq!(oy.fract(), 0.0);
        // HiDPI/fullscreen: scale grows with window, atlas covers it.
        let (s2, _, _) = content_transform(1920, 1280);
        assert!(s2 > 1.7 && s2 < font_data::FONT_SS);
    }
    #[test]
    fn coverage_rect_area_averages() {
        let (_, blob) = Font::Body.data();
        let (_, gw, gh, _, _, rows) = glyph(Font::Body, 'H');
        let full = cov_rect(blob, rows, gw, gh, 0.0, 0.0, gw as f32, gh as f32);
        assert!(full > 0.05 && full < 0.95, "mean coverage {full}");
        assert_eq!(text_alpha(0.0), 0.0);
        assert_eq!(text_alpha(1.0), 1.0);
        assert!(text_alpha(0.5) > 0.5); // gamma boost
    }
}
