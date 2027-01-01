//! Real game logo extraction from a downloaded/installed APK, std only.
//!
//! Route: AndroidManifest.xml <application android:icon> resource id
//! -> resources.arsc entry values (best density) -> file path ->
//! PNG decode (pure Rust) or adaptive-icon XML layers composited
//! (background + foreground, each PNG or colour). Bundles
//! (.apks/.xapk/.apkm) resolve through their base APK. Extracted
//! RGBA is cached per package under ~/.cache/rustdroid/icons/.
//!
//! Honest fallbacks (caller labels them, never fakes a logo):
//! WebP-only icons (no pure-Rust WebP decoder yet), vector-drawable
//! adaptive layers, interlaced PNGs, zip64 archives.

use crate::axml::{parse_drawable_layers, parse_manifest, LayerValue};
use crate::zipx::{inflate, zip_entries, zip_extract, ZipEntry};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct IconImage {
    pub w: u32,
    pub h: u32,
    /// RGBA8, row-major, w*h*4 bytes.
    pub rgba: Vec<u8>,
    pub package: String,
    /// Real app label from manifest/resources ("" if unknown).
    pub label: String,
    /// Where the pixels came from, e.g. "adaptive res/BW.xml:
    /// res/Gx.png + res/as.png" — shown in UI/CLI for honesty.
    pub source: String,
}

const MAX_DIM: u32 = 256;

// ---------- APK entry access (bytes or seek-only file) ----------

enum ApkSource<'a> {
    Bytes(&'a [u8]),
    File(PathBuf),
}

struct Apk<'a> {
    src: ApkSource<'a>,
    entries: Vec<ZipEntry>,
}

impl<'a> Apk<'a> {
    fn from_bytes(data: &'a [u8]) -> Result<Apk<'a>, String> {
        Ok(Apk { src: ApkSource::Bytes(data), entries: zip_entries(data)? })
    }
    fn from_file(path: &Path) -> Result<Apk<'static>, String> {
        // Seek-only: read EOCD tail + central directory, never the
        // whole (possibly multi-GB) game file into RAM.
        let mut f = fs::File::open(path)
            .map_err(|e| format!("cannot open {}: {e}", path.display()))?;
        let len = f.metadata().map_err(|e| e.to_string())?.len();
        if len < 22 { return Err("file too small to be an APK".into()); }
        let tail_len = len.min(65557);
        f.seek(SeekFrom::Start(len - tail_len)).map_err(|e| e.to_string())?;
        let mut tail = vec![0u8; tail_len as usize];
        f.read_exact(&mut tail).map_err(|e| e.to_string())?;
        let mut eocd = None;
        for i in (0..=tail.len() - 22).rev() {
            if &tail[i..i + 4] == b"PK\x05\x06" { eocd = Some(i); break; }
        }
        let eocd = eocd.ok_or("not an APK/zip (no central directory)")?;
        let count = u16::from_le_bytes([tail[eocd + 10], tail[eocd + 11]]) as usize;
        let cd_size = u32::from_le_bytes(tail[eocd + 12..eocd + 16].try_into().unwrap()) as usize;
        let cd_off = u32::from_le_bytes(tail[eocd + 16..eocd + 20].try_into().unwrap()) as u64;
        if count == 0xffff || cd_off == 0xffff_ffff {
            return Err("zip64 APK not supported for icon extraction yet".into());
        }
        // Reuse the bytes parser on a synthetic buffer: central
        // directory + EOCD placed so offsets line up via a fake prefix
        // is wasteful; parse entries directly instead.
        f.seek(SeekFrom::Start(cd_off)).map_err(|e| e.to_string())?;
        let mut cd = vec![0u8; cd_size];
        f.read_exact(&mut cd).map_err(|e| e.to_string())?;
        let entries = parse_central(&cd, count)?;
        Ok(Apk { src: ApkSource::File(path.to_path_buf()), entries })
    }
    fn get(&self, name: &str) -> Option<Vec<u8>> {
        let e = self.entries.iter().find(|e| e.name == name)?;
        self.extract(e).ok()
    }
    fn extract(&self, e: &ZipEntry) -> Result<Vec<u8>, String> {
        match &self.src {
            ApkSource::Bytes(data) => zip_extract(data, e),
            ApkSource::File(path) => {
                let mut f = fs::File::open(path).map_err(|e| e.to_string())?;
                f.seek(SeekFrom::Start(e.local_off as u64)).map_err(|e| e.to_string())?;
                let mut head = [0u8; 30];
                f.read_exact(&mut head).map_err(|e| e.to_string())?;
                if &head[0..4] != b"PK\x03\x04" {
                    return Err(format!("corrupt local header for {}", e.name));
                }
                let name_len = u16::from_le_bytes([head[26], head[27]]) as u64;
                let extra_len = u16::from_le_bytes([head[28], head[29]]) as u64;
                f.seek(SeekFrom::Start(e.local_off as u64 + 30 + name_len + extra_len))
                    .map_err(|e| e.to_string())?;
                let mut comp = vec![0u8; e.comp_size];
                f.read_exact(&mut comp).map_err(|e| e.to_string())?;
                let out = match e.method {
                    0 => comp,
                    8 => inflate(&comp)?,
                    m => return Err(format!("unsupported zip method {m} for {}", e.name)),
                };
                if out.len() != e.size {
                    return Err(format!("entry {} size mismatch", e.name));
                }
                Ok(out)
            }
        }
    }
    fn has(&self, name: &str) -> bool { self.entries.iter().any(|e| e.name == name) }
}

fn parse_central(cd: &[u8], count: usize) -> Result<Vec<ZipEntry>, String> {
    let u16le = |o: usize| u16::from_le_bytes([cd[o], cd[o + 1]]) as usize;
    let u32le = |o: usize| u32::from_le_bytes([cd[o], cd[o + 1], cd[o + 2], cd[o + 3]]) as usize;
    let mut out = Vec::with_capacity(count);
    let mut off = 0usize;
    for _ in 0..count {
        if off + 46 > cd.len() || &cd[off..off + 4] != b"PK\x01\x02" {
            return Err("corrupt zip central directory".into());
        }
        let method = u16le(off + 10) as u16;
        let comp_size = u32le(off + 20);
        let size = u32le(off + 24);
        let name_len = u16le(off + 28);
        let extra_len = u16le(off + 30);
        let comment_len = u16le(off + 32);
        let local_off = u32le(off + 42);
        let name = String::from_utf8_lossy(
            &cd[off + 46..(off + 46 + name_len).min(cd.len())]).to_string();
        out.push(ZipEntry { name, method, comp_size, size, local_off });
        off += 46 + name_len + extra_len + comment_len;
    }
    Ok(out)
}

// ---------- resources.arsc ----------

#[derive(Clone, Debug)]
enum ResValue {
    File(String),
    Ref(u32),
    Color(u32),
}

#[derive(Clone, Debug)]
struct Candidate {
    density: u16, // 0 default, 0xfffe anydpi, else dpi
    value: ResValue,
}

fn u16le(d: &[u8], o: usize) -> Option<usize> {
    Some(u16::from_le_bytes([*d.get(o)?, *d.get(o + 1)?]) as usize)
}
fn u32le(d: &[u8], o: usize) -> Option<usize> {
    Some(u32::from_le_bytes([*d.get(o)?, *d.get(o + 1)?, *d.get(o + 2)?, *d.get(o + 3)?]) as usize)
}

/// String pool inside resources.arsc (same format as AXML pools).
fn arsc_string_pool(d: &[u8], off: usize) -> Option<Vec<String>> {
    let header_size = u16le(d, off + 2)?;
    let count = u32le(d, off + 8)?;
    let flags = u32le(d, off + 16)?;
    let strings_start = u32le(d, off + 20)?;
    let utf8 = flags & (1 << 8) != 0;
    let mut out = Vec::with_capacity(count.min(1_000_000));
    for i in 0..count {
        let rel = u32le(d, off + header_size + i * 4)?;
        let mut p = off + strings_start + rel;
        if utf8 {
            let read_len = |d: &[u8], p: &mut usize| -> Option<usize> {
                let first = *d.get(*p)?;
                *p += 1;
                if first & 0x80 != 0 {
                    let second = *d.get(*p)?;
                    *p += 1;
                    Some(((first as usize & 0x7f) << 8) | second as usize)
                } else { Some(first as usize) }
            };
            let _chars = read_len(d, &mut p)?;
            let bytes = read_len(d, &mut p)?;
            let end = (p + bytes).min(d.len());
            out.push(String::from_utf8_lossy(&d[p..end]).to_string());
        } else {
            let mut len = u16le(d, p)?;
            p += 2;
            if len & 0x8000 != 0 {
                let hi = len & 0x7fff;
                len = (hi << 16) | u16le(d, p)?;
                p += 2;
            }
            let mut units = Vec::with_capacity(len);
            for k in 0..len { units.push(u16le(d, p + k * 2)? as u16); }
            out.push(String::from_utf16_lossy(&units));
        }
    }
    Some(out)
}

/// All values for one resource id across configs/packages.
fn arsc_candidates(arsc: &[u8], want_id: u32) -> Vec<Candidate> {
    let mut out = Vec::new();
    if arsc.len() < 12 || u16le(arsc, 0) != Some(0x0002) { return out; }
    let header_size = u16le(arsc, 2).unwrap_or(12);
    let mut global: Vec<String> = Vec::new();
    let mut off = header_size;
    while off + 8 <= arsc.len() {
        let ctype = match u16le(arsc, off) { Some(v) => v, None => break };
        let size = match u32le(arsc, off + 4) { Some(v) if v >= 8 => v, _ => break };
        match ctype {
            0x0001 => {
                if let Some(pool) = arsc_string_pool(arsc, off) { global = pool; }
            }
            0x0200 => {
                // ResTable_package: header, id, name[128] UTF-16,
                // typeStrings, lastPublicType, keyStrings, ...
                let pkg_id = u32le(arsc, off + 8).unwrap_or(0x7f) as u32;
                if pkg_id != want_id >> 24 { off += size; continue; }
                let pkg_header = u16le(arsc, off + 2).unwrap_or(288);
                let mut sub = off + pkg_header;
                let pkg_end = (off + size).min(arsc.len());
                while sub + 8 <= pkg_end {
                    let stype = match u16le(arsc, sub) { Some(v) => v, None => break };
                    let ssize = match u32le(arsc, sub + 4) { Some(v) if v >= 8 => v, _ => break };
                    if stype == 0x0201 {
                        collect_type(arsc, sub, pkg_id, want_id, &global, &mut out);
                    }
                    sub += ssize;
                }
            }
            _ => {}
        }
        off += size;
    }
    out
}

fn collect_type(d: &[u8], off: usize, pkg_id: u32, want_id: u32,
                global: &[String], out: &mut Vec<Candidate>) {
    // ResTable_type: chunk header(8) id(1) flags(1) reserved(2)
    // entryCount(4) entriesStart(4) config(size,...)
    let header_size = match u16le(d, off + 2) { Some(v) => v, None => return };
    let type_id = match d.get(off + 8) { Some(v) => *v as u32, None => return };
    if type_id != (want_id >> 16) & 0xff { return; }
    let flags = d.get(off + 9).copied().unwrap_or(0);
    let entry_count = match u32le(d, off + 12) { Some(v) => v, None => return };
    let entries_start = match u32le(d, off + 16) { Some(v) => v, None => return };
    // config starts at off+20; density u16 at config+14.
    let density = u16le(d, off + 20 + 14).unwrap_or(0) as u16;
    let want_entry = (want_id & 0xffff) as usize;
    let _ = pkg_id;
    // Entry offsets follow the header (sparse entries use
    // ResTable_sparseTypeEntry idx/offset pairs).
    let entry_off = if flags & 0x01 != 0 {
        let mut found = None;
        for i in 0..entry_count {
            let p = off + header_size + i * 4;
            let idx = match u16le(d, p) { Some(v) => v, None => break };
            if idx == want_entry {
                found = u16le(d, p + 2).map(|v| v * 4);
                break;
            }
        }
        match found { Some(v) => v, None => return }
    } else {
        if want_entry >= entry_count { return; }
        match u32le(d, off + header_size + want_entry * 4) {
            Some(v) if v != 0xffff_ffff => v,
            _ => return,
        }
    };
    let e = off + entries_start + entry_off;
    // ResTable_entry: size(2) flags(2) key(4); complex flag = map.
    let eflags = u16le(d, e + 2).unwrap_or(0);
    if eflags & 0x0001 != 0 { return; } // bag/map value, not an icon file
    let esize = u16le(d, e).unwrap_or(8);
    let v = e + esize;
    // Res_value: size(2) res0(1) dataType(1) data(4)
    let dtype = match d.get(v + 3) { Some(t) => *t, None => return };
    let dval = u32le(d, v + 4).unwrap_or(0) as u32;
    let value = match dtype {
        0x03 => match global.get(dval as usize) {
            Some(s) => ResValue::File(s.clone()),
            None => return,
        },
        0x01 => ResValue::Ref(dval),
        0x1c..=0x1f => ResValue::Color(dval),
        _ => return,
    };
    out.push(Candidate { density, value });
}

/// Best-first: anydpi XML / highest density raster, default last.
fn sort_candidates(c: &mut [Candidate]) {
    let score = |d: u16| match d {
        0xfffe => 10_000, // anydpi (adaptive XML)
        0 => 100,
        v => v as i32,
    };
    c.sort_by_key(|cand| -score(cand.density));
}

// ---------- PNG decode (pure Rust, non-interlaced) ----------

pub fn decode_png(data: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    if data.len() < 8 || &data[0..8] != b"\x89PNG\r\n\x1a\n" {
        return Err("not a PNG".into());
    }
    let (mut w, mut h, mut depth, mut ctype, mut interlace) = (0u32, 0u32, 0u8, 0u8, 0u8);
    let mut palette: Vec<[u8; 3]> = Vec::new();
    let mut trns: Vec<u8> = Vec::new();
    let mut idat: Vec<u8> = Vec::new();
    let mut off = 8usize;
    while off + 12 <= data.len() {
        let len = u32::from_be_bytes(data[off..off + 4].try_into().unwrap()) as usize;
        let kind = &data[off + 4..off + 8];
        let body = &data[off + 8..(off + 8 + len).min(data.len())];
        match kind {
            b"IHDR" if body.len() >= 13 => {
                w = u32::from_be_bytes(body[0..4].try_into().unwrap());
                h = u32::from_be_bytes(body[4..8].try_into().unwrap());
                depth = body[8]; ctype = body[9]; interlace = body[12];
            }
            b"PLTE" => palette = body.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect(),
            b"tRNS" => trns = body.to_vec(),
            b"IDAT" => idat.extend_from_slice(body),
            b"IEND" => break,
            _ => {}
        }
        off += 12 + len;
    }
    if w == 0 || h == 0 || w > 4096 || h > 4096 {
        return Err(format!("bad PNG size {w}x{h}"));
    }
    if interlace != 0 {
        return Err("interlaced PNG icon not supported yet".into());
    }
    let channels = match ctype {
        0 => 1, 2 => 3, 3 => 1, 4 => 2, 6 => 4,
        t => return Err(format!("unsupported PNG colour type {t}")),
    };
    if !matches!(depth, 1 | 2 | 4 | 8 | 16) {
        return Err(format!("unsupported PNG bit depth {depth}"));
    }
    if depth < 8 && channels != 1 {
        return Err("sub-byte PNG only supported for grey/palette".into());
    }
    // IDAT is a zlib stream: 2-byte header + deflate + adler32.
    if idat.len() < 6 { return Err("PNG has no image data".into()); }
    let raw = inflate(&idat[2..idat.len() - 4])
        .map_err(|e| format!("PNG inflate failed: {e}"))?;
    let bpp_bits = channels * depth as usize;
    let row_bytes = (w as usize * bpp_bits + 7) / 8;
    let filter_bpp = ((bpp_bits + 7) / 8).max(1);
    if raw.len() < h as usize * (row_bytes + 1) {
        return Err("PNG data truncated".into());
    }
    // Unfilter.
    let mut rows: Vec<Vec<u8>> = Vec::with_capacity(h as usize);
    let mut prev = vec![0u8; row_bytes];
    for y in 0..h as usize {
        let start = y * (row_bytes + 1);
        let filter = raw[start];
        let mut row = raw[start + 1..start + 1 + row_bytes].to_vec();
        for i in 0..row_bytes {
            let left = if i >= filter_bpp { row[i - filter_bpp] } else { 0 };
            let up = prev[i];
            let up_left = if i >= filter_bpp { prev[i - filter_bpp] } else { 0 };
            row[i] = match filter {
                0 => row[i],
                1 => row[i].wrapping_add(left),
                2 => row[i].wrapping_add(up),
                3 => row[i].wrapping_add(((left as u16 + up as u16) / 2) as u8),
                4 => {
                    let p = left as i32 + up as i32 - up_left as i32;
                    let (pa, pb, pc) = ((p - left as i32).abs(), (p - up as i32).abs(),
                                        (p - up_left as i32).abs());
                    let pred = if pa <= pb && pa <= pc { left }
                        else if pb <= pc { up } else { up_left };
                    row[i].wrapping_add(pred)
                }
                f => return Err(format!("bad PNG filter {f}")),
            };
        }
        prev = row.clone();
        rows.push(row);
    }
    // Expand samples to RGBA8.
    let sample = |row: &[u8], idx: usize| -> u32 {
        match depth {
            16 => ((row[idx * 2] as u32) << 8) | row[idx * 2 + 1] as u32,
            8 => row[idx] as u32,
            d => {
                let per_byte = 8 / d as usize;
                let byte = row[idx / per_byte];
                let shift = 8 - d as usize * (idx % per_byte + 1);
                ((byte >> shift) & ((1u16 << d) - 1) as u8) as u32
            }
        }
    };
    let scale = |v: u32| -> u8 {
        match depth {
            16 => (v >> 8) as u8,
            8 => v as u8,
            d => (v * 255 / ((1u32 << d) - 1)) as u8,
        }
    };
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    for y in 0..h as usize {
        for x in 0..w as usize {
            let base = x * channels;
            let (r, g, b, a) = match ctype {
                0 => { let v = scale(sample(&rows[y], base)); (v, v, v, 255) }
                2 => (scale(sample(&rows[y], base)), scale(sample(&rows[y], base + 1)),
                      scale(sample(&rows[y], base + 2)), 255),
                3 => {
                    let idx = sample(&rows[y], base) as usize;
                    let c = palette.get(idx).copied().unwrap_or([0, 0, 0]);
                    (c[0], c[1], c[2], trns.get(idx).copied().unwrap_or(255))
                }
                4 => { let v = scale(sample(&rows[y], base));
                       (v, v, v, scale(sample(&rows[y], base + 1))) }
                _ => (scale(sample(&rows[y], base)), scale(sample(&rows[y], base + 1)),
                      scale(sample(&rows[y], base + 2)), scale(sample(&rows[y], base + 3))),
            };
            let o = (y * w as usize + x) * 4;
            rgba[o..o + 4].copy_from_slice(&[r, g, b, a]);
        }
    }
    Ok((w, h, rgba))
}

/// Bilinear-ish resize (box sample) to fit max_dim, aspect kept.
fn resize_fit(w: u32, h: u32, rgba: &[u8], max_dim: u32) -> (u32, u32, Vec<u8>) {
    if w <= max_dim && h <= max_dim { return (w, h, rgba.to_vec()); }
    let scale = max_dim as f32 / w.max(h) as f32;
    let nw = ((w as f32 * scale).round() as u32).max(1);
    let nh = ((h as f32 * scale).round() as u32).max(1);
    let mut out = vec![0u8; (nw * nh * 4) as usize];
    for y in 0..nh {
        for x in 0..nw {
            // Average the source box this pixel covers.
            let x0 = x * w / nw; let x1 = ((x + 1) * w / nw).max(x0 + 1).min(w);
            let y0 = y * h / nh; let y1 = ((y + 1) * h / nh).max(y0 + 1).min(h);
            let mut sum = [0u64; 4];
            let mut n = 0u64;
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let o = ((sy * w + sx) * 4) as usize;
                    for c in 0..4 { sum[c] += rgba[o + c] as u64; }
                    n += 1;
                }
            }
            let o = ((y * nw + x) * 4) as usize;
            for c in 0..4 { out[o + c] = (sum[c] / n.max(1)) as u8; }
        }
    }
    (nw, nh, out)
}

/// Draw src over dst scaled to fill dst (adaptive-icon layers share
/// one canvas; nearest sampling is fine at icon sizes, alpha over).
fn composite_over(dst_w: u32, dst_h: u32, dst: &mut [u8],
                  sw: u32, sh: u32, src: &[u8]) {
    for y in 0..dst_h {
        for x in 0..dst_w {
            let sx = (x * sw / dst_w.max(1)).min(sw - 1);
            let sy = (y * sh / dst_h.max(1)).min(sh - 1);
            let so = ((sy * sw + sx) * 4) as usize;
            let dof = ((y * dst_w + x) * 4) as usize;
            let sa = src[so + 3] as u32;
            if sa == 0 { continue; }
            if sa == 255 {
                dst[dof..dof + 4].copy_from_slice(&src[so..so + 4]);
            } else {
                let da = dst[dof + 3] as u32;
                let out_a = sa + da * (255 - sa) / 255;
                for c in 0..3 {
                    let s = src[so + c] as u32;
                    let d = dst[dof + c] as u32;
                    dst[dof + c] = if out_a == 0 { 0 } else {
                        ((s * sa + d * da * (255 - sa) / 255) / out_a) as u8
                    };
                }
                dst[dof + 3] = out_a as u8;
            }
        }
    }
}

fn argb_to_rgba(argb: u32) -> [u8; 4] {
    [(argb >> 16) as u8, (argb >> 8) as u8, argb as u8, (argb >> 24) as u8]
}

// ---------- resolve resource -> pixels ----------

fn resolve_file(apk: &Apk, arsc: &[u8], path: &str, depth: u32)
    -> Result<(u32, u32, Vec<u8>, String), String> {
    if depth > 4 { return Err("icon resource chain too deep".into()); }
    let lower = path.to_lowercase();
    if lower.ends_with(".png") {
        let data = apk.get(path).ok_or_else(|| format!("icon file {path} missing in APK"))?;
        let (w, h, rgba) = decode_png(&data)?;
        Ok((w, h, rgba, path.to_string()))
    } else if lower.ends_with(".webp") {
        Err(format!("icon is WebP ({path}); pure-Rust WebP decode not yet — initials fallback"))
    } else if lower.ends_with(".xml") {
        let data = apk.get(path).ok_or_else(|| format!("icon XML {path} missing in APK"))?;
        let (root, layers) = parse_drawable_layers(&data)?;
        if root == "vector" {
            return Err(format!("icon is a vector drawable ({path}) — initials fallback"));
        }
        if layers.is_empty() {
            return Err(format!("icon XML {path} has no drawable layers"));
        }
        // Canvas from the largest raster layer, else 192.
        let mut resolved: Vec<(String, Option<(u32, u32, Vec<u8>)>, Option<u32>, String)> =
            Vec::new();
        let mut canvas = 192u32;
        for (name, value) in &layers {
            if name == "monochrome" { continue; }
            match value {
                LayerValue::Color(c) => resolved.push(
                    (name.clone(), None, Some(*c), format!("colour #{c:08x}"))),
                LayerValue::Ref(id) => {
                    let (w, h, rgba, src) = resolve_res(apk, arsc, *id, depth + 1)?;
                    canvas = canvas.max(w.max(h));
                    resolved.push((name.clone(), Some((w, h, rgba)), None, src));
                }
            }
        }
        if resolved.is_empty() {
            return Err(format!("icon XML {path} layers unsupported"));
        }
        let canvas = canvas.min(512);
        let mut rgba = vec![0u8; (canvas * canvas * 4) as usize];
        let mut srcs = Vec::new();
        for (_name, img, color, src) in &resolved {
            srcs.push(src.clone());
            if let Some(c) = color {
                let px = argb_to_rgba(*c);
                for chunk in rgba.chunks_exact_mut(4) { chunk.copy_from_slice(&px); }
            } else if let Some((w, h, layer)) = img {
                composite_over(canvas, canvas, &mut rgba, *w, *h, layer);
            }
        }
        Ok((canvas, canvas, rgba,
            format!("adaptive {path}: {}", srcs.join(" + "))))
    } else {
        Err(format!("unsupported icon file type {path}"))
    }
}

fn resolve_res(apk: &Apk, arsc: &[u8], res_id: u32, depth: u32)
    -> Result<(u32, u32, Vec<u8>, String), String> {
    if depth > 4 { return Err("icon resource chain too deep".into()); }
    let mut candidates = arsc_candidates(arsc, res_id);
    if candidates.is_empty() {
        return Err(format!("icon resource 0x{res_id:08x} not in resources.arsc"));
    }
    sort_candidates(&mut candidates);
    let mut last_err = String::new();
    for cand in &candidates {
        let attempt = match &cand.value {
            ResValue::File(path) => resolve_file(apk, arsc, path, depth),
            ResValue::Ref(id) => resolve_res(apk, arsc, *id, depth + 1),
            ResValue::Color(c) => {
                let px = argb_to_rgba(*c);
                let mut rgba = vec![0u8; 192 * 192 * 4];
                for chunk in rgba.chunks_exact_mut(4) { chunk.copy_from_slice(&px); }
                Ok((192, 192, rgba, format!("colour #{c:08x}")))
            }
        };
        match attempt {
            Ok(v) => return Ok(v),
            Err(e) => last_err = e,
        }
    }
    Err(last_err)
}

fn extract_from_apk(apk: &Apk) -> Result<IconImage, String> {
    let manifest_data = apk.get("AndroidManifest.xml")
        .ok_or("no AndroidManifest.xml in APK")?;
    let manifest = parse_manifest(&manifest_data)?;
    let package = manifest.package.clone().unwrap_or_else(|| "unknown".into());
    let arsc = apk.get("resources.arsc").unwrap_or_default();
    let label = manifest.label.clone().or_else(|| {
        manifest.label_res.and_then(|id| {
            let mut cands = arsc_candidates(&arsc, id);
            sort_candidates(&mut cands);
            cands.into_iter().find_map(|c| match c.value {
                ResValue::File(t) if !t.contains('/') && !t.ends_with(".xml") => Some(t),
                _ => None,
            })
        })
    }).unwrap_or_default();
    let mut errors = Vec::new();
    for res_id in [manifest.icon_res, manifest.round_icon_res].into_iter().flatten() {
        match resolve_res(apk, &arsc, res_id, 0) {
            Ok((w, h, rgba, source)) => {
                let (w, h, rgba) = resize_fit(w, h, &rgba, MAX_DIM);
                return Ok(IconImage { w, h, rgba, package, label, source });
            }
            Err(e) => errors.push(e),
        }
    }
    // Heuristic fallback: obvious launcher PNG names (unobfuscated APKs).
    let mut named: Vec<&ZipEntry> = apk.entries.iter()
        .filter(|e| {
            let n = e.name.to_lowercase();
            n.ends_with(".png") && (n.contains("ic_launcher") || n.contains("mipmap")
                || n.contains("app_icon") || n.contains("icon.png"))
        })
        .collect();
    named.sort_by_key(|e| -(e.size as i64));
    for e in named {
        if let Ok(data) = apk.extract(e) {
            if let Ok((w, h, rgba)) = decode_png(&data) {
                let (w, h, rgba) = resize_fit(w, h, &rgba, MAX_DIM);
                return Ok(IconImage { w, h, rgba, package, label,
                    source: format!("named file {}", e.name) });
            }
        }
    }
    if errors.is_empty() {
        Err("APK declares no android:icon and no launcher PNG found".into())
    } else {
        Err(errors.join("; "))
    }
}

/// Extract from APK bytes (tests, nested bundle base).
pub fn extract_icon_bytes(data: &[u8]) -> Result<IconImage, String> {
    extract_from_apk(&Apk::from_bytes(data)?)
}

/// Extract from a game file on disk: .apk directly (seek-only),
/// .apks/.xapk/.apkm through the base APK inside.
pub fn extract_icon_file(path: &Path) -> Result<IconImage, String> {
    let apk = Apk::from_file(path)?;
    if apk.has("AndroidManifest.xml") {
        return extract_from_apk(&apk);
    }
    // Bundle: pick base.apk / master.apk / largest .apk inside.
    let mut inners: Vec<&ZipEntry> = apk.entries.iter()
        .filter(|e| e.name.to_lowercase().ends_with(".apk"))
        .collect();
    inners.sort_by_key(|e| {
        let n = e.name.to_lowercase();
        let base = n.ends_with("base.apk") || n.ends_with("master.apk");
        (!base, -(e.size as i64))
    });
    let inner = inners.first()
        .ok_or("bundle has no base APK for icon extraction")?;
    let bytes = apk.extract(inner)?;
    let mut icon = extract_icon_bytes(&bytes)?;
    icon.source = format!("{} inside {}", icon.source, inner.name);
    Ok(icon)
}

// ---------- per-package cache ----------

pub fn icon_cache_dir() -> PathBuf {
    if let Ok(x) = std::env::var("XDG_CACHE_HOME") {
        if !x.is_empty() { return PathBuf::from(x).join("rustdroid/icons"); }
    }
    let home = std::env::var("HOME").unwrap_or_default();
    PathBuf::from(home).join(".cache/rustdroid/icons")
}

fn cache_path(package: &str) -> PathBuf {
    let safe: String = package.chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '_' { c } else { '_' })
        .collect();
    icon_cache_dir().join(format!("{safe}.rgba"))
}

fn write_cache(icon: &IconImage) {
    let path = cache_path(&icon.package);
    if let Some(dir) = path.parent() { let _ = fs::create_dir_all(dir); }
    let mut buf = Vec::with_capacity(16 + icon.source.len() + icon.rgba.len());
    buf.extend_from_slice(b"RDICON02");
    buf.extend_from_slice(&icon.w.to_le_bytes());
    buf.extend_from_slice(&icon.h.to_le_bytes());
    buf.extend_from_slice(&(icon.source.len() as u32).to_le_bytes());
    buf.extend_from_slice(&(icon.label.len() as u32).to_le_bytes());
    buf.extend_from_slice(icon.source.as_bytes());
    buf.extend_from_slice(icon.label.as_bytes());
    buf.extend_from_slice(&icon.rgba);
    let tmp = path.with_extension("tmp");
    if fs::write(&tmp, &buf).is_ok() {
        let _ = fs::rename(&tmp, &path);
    }
}

fn read_cache(package: &str) -> Option<IconImage> {
    let data = fs::read(cache_path(package)).ok()?;
    if data.len() < 24 || &data[0..8] != b"RDICON02" { return None; }
    let w = u32::from_le_bytes(data[8..12].try_into().ok()?);
    let h = u32::from_le_bytes(data[12..16].try_into().ok()?);
    let slen = u32::from_le_bytes(data[16..20].try_into().ok()?) as usize;
    let llen = u32::from_le_bytes(data[20..24].try_into().ok()?) as usize;
    if w == 0 || h == 0 || w > 1024 || h > 1024 { return None; }
    let src_end = 24 + slen;
    let label_end = src_end + llen;
    if data.len() != label_end + (w * h * 4) as usize { return None; }
    Some(IconImage {
        w, h,
        rgba: data[label_end..].to_vec(),
        package: package.to_string(),
        label: String::from_utf8_lossy(&data[src_end..label_end]).to_string(),
        source: String::from_utf8_lossy(&data[24..src_end]).to_string(),
    })
}

/// Package name without full extraction (manifest only, seek-only).
fn package_of(path: &Path) -> Option<String> {
    let apk = Apk::from_file(path).ok()?;
    if let Some(m) = apk.get("AndroidManifest.xml") {
        return parse_manifest(&m).ok()?.package;
    }
    let inner = apk.entries.iter()
        .filter(|e| e.name.to_lowercase().ends_with("base.apk")
            || e.name.to_lowercase().ends_with("master.apk"))
        .next()
        .or_else(|| apk.entries.iter()
            .filter(|e| e.name.to_lowercase().ends_with(".apk"))
            .max_by_key(|e| e.size))?;
    let bytes = apk.extract(inner).ok()?;
    let inner_apk = Apk::from_bytes(&bytes).ok()?;
    let m = inner_apk.get("AndroidManifest.xml")?;
    parse_manifest(&m).ok()?.package
}

/// Cached per package: cache hit (newer than the game file) wins,
/// else extract + cache. Errors are returned for labelled fallback.
pub fn load_or_extract_icon(path: &Path) -> Result<IconImage, String> {
    if let Some(package) = package_of(path) {
        if let Some(icon) = read_cache(&package) {
            let cache_newer = match (fs::metadata(cache_path(&package)),
                                     fs::metadata(path)) {
                (Ok(c), Ok(a)) => match (c.modified(), a.modified()) {
                    (Ok(ct), Ok(at)) => ct >= at,
                    _ => true,
                },
                _ => true,
            };
            if cache_newer { return Ok(icon); }
        }
    }
    let icon = extract_icon_file(path)?;
    write_cache(&icon);
    Ok(icon)
}

#[cfg(test)]
mod tests {
    use super::*;

    // 2x2 RGBA PNG fixture (red, green / blue, transparent),
    // generated with Python zlib + manual chunks.
    fn png_fixture() -> Vec<u8> {
        fn chunk(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
            let mut out = Vec::new();
            out.extend_from_slice(&(body.len() as u32).to_be_bytes());
            out.extend_from_slice(kind);
            out.extend_from_slice(body);
            out.extend_from_slice(&[0, 0, 0, 0]); // CRC ignored by decoder
            out
        }
        // zlib stored block: filter 0 rows.
        let raw: &[u8] = &[0, 255,0,0,255, 0,255,0,255,
                           0, 0,0,255,255, 0,0,0,0];
        let mut zlib = vec![0x78, 0x01, 0x01];
        zlib.extend_from_slice(&(raw.len() as u16).to_le_bytes());
        zlib.extend_from_slice(&(!(raw.len() as u16)).to_le_bytes());
        zlib.extend_from_slice(raw);
        zlib.extend_from_slice(&[0, 0, 0, 0]); // adler ignored
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&2u32.to_be_bytes());
        ihdr.extend_from_slice(&2u32.to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
        png.extend(chunk(b"IHDR", &ihdr));
        png.extend(chunk(b"IDAT", &zlib));
        png.extend(chunk(b"IEND", &[]));
        png
    }

    #[test]
    fn png_decode_rgba() {
        let (w, h, rgba) = decode_png(&png_fixture()).unwrap();
        assert_eq!((w, h), (2, 2));
        assert_eq!(&rgba[0..4], &[255, 0, 0, 255]);
        assert_eq!(&rgba[4..8], &[0, 255, 0, 255]);
        assert_eq!(&rgba[12..16], &[0, 0, 0, 0]);
        assert!(decode_png(b"junk").is_err());
    }

    #[test]
    fn composite_and_resize() {
        let mut dst = vec![0u8; 4 * 4 * 4];
        for c in dst.chunks_exact_mut(4) { c.copy_from_slice(&[10, 20, 30, 255]); }
        let src = [200u8, 100, 50, 128];
        composite_over(4, 4, &mut dst, 1, 1, &src);
        assert!(dst[0] > 10 && dst[0] < 200, "alpha blended: {}", dst[0]);
        assert_eq!(dst[3], 255);
        let big = vec![9u8; 512 * 256 * 4];
        let (w, h, _) = resize_fit(512, 256, &big, 256);
        assert_eq!((w, h), (256, 128));
    }

    #[test]
    fn cache_round_trip() {
        let dir = std::env::temp_dir().join("rustdroid-icon-test");
        std::env::set_var("XDG_CACHE_HOME", &dir);
        let icon = IconImage { w: 1, h: 1, rgba: vec![1, 2, 3, 4],
            package: "com.example.game".into(), label: "Example".into(),
            source: "res/icon.png".into() };
        write_cache(&icon);
        assert_eq!(read_cache("com.example.game").unwrap(), icon);
        assert!(read_cache("com.missing").is_none());
    }
}
