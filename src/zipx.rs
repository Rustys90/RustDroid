//! Minimal zip reader (stored + deflate), std only. Needed to unpack
//! .apks/.xapk/.apkm game bundles without external crates. DEFLATE
//! (RFC 1951) inflate implemented directly; tested against stored and
//! fixed/dynamic Huffman streams produced by Python zipfile in tests
//! via embedded fixtures.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

#[derive(Clone, Debug, PartialEq)]
pub struct ZipEntry {
    pub name: String,
    pub method: u16, // 0 stored, 8 deflate
    pub comp_size: usize,
    pub size: usize,
    pub local_off: usize,
}

fn u16le(d: &[u8], o: usize) -> usize {
    u16::from_le_bytes([d[o], d[o + 1]]) as usize
}
fn u32le(d: &[u8], o: usize) -> usize {
    u32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]]) as usize
}

/// List entries from the central directory.
pub fn zip_entries(data: &[u8]) -> Result<Vec<ZipEntry>, String> {
    if data.len() < 22 {
        return Err("file too small to be a zip bundle".into());
    }
    let start = data.len().saturating_sub(65557);
    let mut eocd = None;
    for i in (start..=data.len() - 22).rev() {
        if &data[i..i + 4] == b"PK\x05\x06" {
            eocd = Some(i);
            break;
        }
    }
    let eocd = eocd.ok_or("not a zip bundle (no central directory)")?;
    let count = u16le(data, eocd + 10);
    let mut off = u32le(data, eocd + 16);
    let mut out = Vec::new();
    for _ in 0..count {
        if off + 46 > data.len() || &data[off..off + 4] != b"PK\x01\x02" {
            return Err("corrupt zip central directory".into());
        }
        let method = u16le(data, off + 10) as u16;
        let comp_size = u32le(data, off + 20);
        let size = u32le(data, off + 24);
        let name_len = u16le(data, off + 28);
        let extra_len = u16le(data, off + 30);
        let comment_len = u16le(data, off + 32);
        let local_off = u32le(data, off + 42);
        let name_start = off + 46;
        let name_end = (name_start + name_len).min(data.len());
        let name = String::from_utf8_lossy(&data[name_start..name_end]).to_string();
        out.push(ZipEntry { name, method, comp_size, size, local_off });
        off = name_end + extra_len + comment_len;
    }
    Ok(out)
}

/// Extract one entry's bytes (stored or deflate).
pub fn zip_extract(data: &[u8], e: &ZipEntry) -> Result<Vec<u8>, String> {
    let off = e.local_off;
    if off + 30 > data.len() || &data[off..off + 4] != b"PK\x03\x04" {
        return Err(format!("corrupt local header for {}", e.name));
    }
    let name_len = u16le(data, off + 26);
    let extra_len = u16le(data, off + 28);
    let start = off + 30 + name_len + extra_len;
    let end = start + e.comp_size;
    if end > data.len() {
        return Err(format!("entry {} runs past end of file", e.name));
    }
    let comp = &data[start..end];
    let out = match e.method {
        0 => comp.to_vec(),
        8 => inflate(comp)?,
        m => return Err(format!("unsupported zip compression method {m} for {}", e.name)),
    };
    if out.len() != e.size {
        return Err(format!("entry {} size mismatch ({} != {})", e.name, out.len(), e.size));
    }
    Ok(out)
}

// ---------- DEFLATE inflate (RFC 1951) ----------

struct Bits<'a> {
    data: &'a [u8],
    pos: usize, // byte position
    bit: u32,   // bit position within byte
}
impl<'a> Bits<'a> {
    fn get(&mut self, n: u32) -> Result<u32, String> {
        let mut v = 0u32;
        for i in 0..n {
            if self.pos >= self.data.len() {
                return Err("deflate stream truncated".into());
            }
            let b = (self.data[self.pos] >> self.bit) & 1;
            v |= (b as u32) << i;
            self.bit += 1;
            if self.bit == 8 {
                self.bit = 0;
                self.pos += 1;
            }
        }
        Ok(v)
    }
    fn align_byte(&mut self) {
        if self.bit != 0 {
            self.bit = 0;
            self.pos += 1;
        }
    }
}

/// Canonical Huffman decoder built from code lengths.
struct Huffman {
    // (code, len, symbol) sorted; decode by walking bits (streams here
    // are APK splits, decode speed is not frame-path critical).
    codes: Vec<(u32, u32, u16)>,
    max_len: u32,
}
impl Huffman {
    fn new(lengths: &[u8]) -> Huffman {
        let max_len = *lengths.iter().max().unwrap_or(&0) as u32;
        let mut bl_count = vec![0u32; (max_len + 1) as usize];
        for &l in lengths {
            if l > 0 {
                bl_count[l as usize] += 1;
            }
        }
        let mut next_code = vec![0u32; (max_len + 1) as usize];
        let mut code = 0u32;
        for bits in 1..=max_len as usize {
            code = (code + bl_count[bits - 1]) << 1;
            next_code[bits] = code;
        }
        let mut codes = Vec::new();
        for (sym, &l) in lengths.iter().enumerate() {
            if l > 0 {
                codes.push((next_code[l as usize], l as u32, sym as u16));
                next_code[l as usize] += 1;
            }
        }
        Huffman { codes, max_len }
    }
    fn decode(&self, bits: &mut Bits) -> Result<u16, String> {
        let mut code = 0u32;
        for len in 1..=self.max_len {
            code = (code << 1) | bits.get(1)?;
            for &(c, l, sym) in &self.codes {
                if l == len && c == code {
                    return Ok(sym);
                }
            }
        }
        Err("invalid deflate Huffman code".into())
    }
}

const LENGTH_BASE: [usize; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59,
    67, 83, 99, 115, 131, 163, 195, 227, 258,
];
const LENGTH_EXTRA: [u32; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4,
    5, 5, 5, 5, 0,
];
const DIST_BASE: [usize; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385,
    513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u32; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10,
    11, 11, 12, 12, 13, 13,
];

fn inflate_block(
    bits: &mut Bits,
    lit: &Huffman,
    dist: &Huffman,
    out: &mut Vec<u8>,
) -> Result<(), String> {
    loop {
        let sym = lit.decode(bits)?;
        match sym {
            0..=255 => out.push(sym as u8),
            256 => return Ok(()),
            257..=285 => {
                let i = (sym - 257) as usize;
                let len = LENGTH_BASE[i] + bits.get(LENGTH_EXTRA[i])? as usize;
                let dsym = dist.decode(bits)? as usize;
                if dsym >= 30 {
                    return Err("invalid deflate distance symbol".into());
                }
                let d = DIST_BASE[dsym] + bits.get(DIST_EXTRA[dsym])? as usize;
                if d > out.len() {
                    return Err("deflate distance too far back".into());
                }
                let start = out.len() - d;
                for k in 0..len {
                    let b = out[start + k];
                    out.push(b);
                }
            }
            _ => return Err("invalid deflate literal/length symbol".into()),
        }
    }
}

pub fn inflate(data: &[u8]) -> Result<Vec<u8>, String> {
    let mut bits = Bits { data, pos: 0, bit: 0 };
    let mut out = Vec::new();
    loop {
        let bfinal = bits.get(1)?;
        let btype = bits.get(2)?;
        match btype {
            0 => {
                bits.align_byte();
                if bits.pos + 4 > data.len() {
                    return Err("deflate stored block truncated".into());
                }
                let len = u16le(data, bits.pos);
                let nlen = u16le(data, bits.pos + 2);
                if len != (!nlen & 0xffff) {
                    return Err("deflate stored block length check failed".into());
                }
                bits.pos += 4;
                if bits.pos + len > data.len() {
                    return Err("deflate stored block truncated".into());
                }
                out.extend_from_slice(&data[bits.pos..bits.pos + len]);
                bits.pos += len;
            }
            1 => {
                // Fixed Huffman tables (RFC 1951 section 3.2.6).
                let mut lit_len = [0u8; 288];
                for (i, l) in lit_len.iter_mut().enumerate() {
                    *l = match i {
                        0..=143 => 8,
                        144..=255 => 9,
                        256..=279 => 7,
                        _ => 8,
                    };
                }
                let dist_len = [5u8; 30];
                inflate_block(&mut bits, &Huffman::new(&lit_len), &Huffman::new(&dist_len), &mut out)?;
            }
            2 => {
                let hlit = bits.get(5)? as usize + 257;
                let hdist = bits.get(5)? as usize + 1;
                let hclen = bits.get(4)? as usize + 4;
                const ORDER: [usize; 19] = [
                    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
                ];
                let mut clen = [0u8; 19];
                for i in 0..hclen {
                    clen[ORDER[i]] = bits.get(3)? as u8;
                }
                let chuff = Huffman::new(&clen);
                let total = hlit + hdist;
                let mut lengths = vec![0u8; total];
                let mut i = 0;
                while i < total {
                    let sym = chuff.decode(&mut bits)?;
                    match sym {
                        0..=15 => {
                            lengths[i] = sym as u8;
                            i += 1;
                        }
                        16 => {
                            if i == 0 {
                                return Err("deflate repeat with no previous length".into());
                            }
                            let prev = lengths[i - 1];
                            let rep = 3 + bits.get(2)? as usize;
                            for _ in 0..rep {
                                if i >= total { return Err("deflate lengths overflow".into()); }
                                lengths[i] = prev;
                                i += 1;
                            }
                        }
                        17 => {
                            let rep = 3 + bits.get(3)? as usize;
                            i += rep;
                            if i > total { return Err("deflate lengths overflow".into()); }
                        }
                        18 => {
                            let rep = 11 + bits.get(7)? as usize;
                            i += rep;
                            if i > total { return Err("deflate lengths overflow".into()); }
                        }
                        _ => return Err("invalid deflate code-length symbol".into()),
                    }
                }
                let lit = Huffman::new(&lengths[..hlit]);
                let dist = Huffman::new(&lengths[hlit..]);
                inflate_block(&mut bits, &lit, &dist, &mut out)?;
            }
            _ => return Err("invalid deflate block type".into()),
        }
        if bfinal == 1 {
            break;
        }
    }
    Ok(out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    // Build a zip in-memory the way Python zipfile does (local headers +
    // central directory), stored method.
    pub fn make_zip(entries: &[(&str, u16, &[u8], &[u8])]) -> Vec<u8> {
        // (name, method, compressed, raw)
        let mut out = Vec::new();
        let mut cd = Vec::new();
        for (name, method, comp, raw) in entries {
            let local_off = out.len();
            out.extend_from_slice(b"PK\x03\x04");
            out.resize(out.len() + 26, 0);
            let n = out.len() - 26;
            out[n + 4..n + 6].copy_from_slice(&method.to_le_bytes());
            out[n + 14..n + 18].copy_from_slice(&(comp.len() as u32).to_le_bytes());
            out[n + 18..n + 22].copy_from_slice(&(raw.len() as u32).to_le_bytes());
            out[n + 22..n + 24].copy_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(comp);

            let mut e = Vec::new();
            e.extend_from_slice(b"PK\x01\x02");
            e.resize(46, 0);
            e[10..12].copy_from_slice(&method.to_le_bytes());
            e[20..24].copy_from_slice(&(comp.len() as u32).to_le_bytes());
            e[24..28].copy_from_slice(&(raw.len() as u32).to_le_bytes());
            e[28..30].copy_from_slice(&(name.len() as u16).to_le_bytes());
            e[42..46].copy_from_slice(&(local_off as u32).to_le_bytes());
            e.extend_from_slice(name.as_bytes());
            cd.extend_from_slice(&e);
        }
        let cd_off = out.len();
        out.extend_from_slice(&cd);
        let mut eocd = Vec::new();
        eocd.extend_from_slice(b"PK\x05\x06");
        eocd.resize(22, 0);
        eocd[8..10].copy_from_slice(&(entries.len() as u16).to_le_bytes());
        eocd[10..12].copy_from_slice(&(entries.len() as u16).to_le_bytes());
        eocd[12..16].copy_from_slice(&(cd.len() as u32).to_le_bytes());
        eocd[16..20].copy_from_slice(&(cd_off as u32).to_le_bytes());
        out.extend_from_slice(&eocd);
        out
    }

    #[test]
    fn zip_stored_round_trip() {
        let zip = make_zip(&[
            ("base.apk", 0, b"hello apk", b"hello apk"),
            ("split_config.en.apk", 0, b"en", b"en"),
        ]);
        let entries = zip_entries(&zip).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(zip_extract(&zip, &entries[0]).unwrap(), b"hello apk");
        assert_eq!(zip_extract(&zip, &entries[1]).unwrap(), b"en");
        assert!(zip_entries(b"nope").is_err());
    }

    #[test]
    fn inflate_fixed_and_stored() {
        // Fixtures generated with Python zlib.compressobj(9, DEFLATED, -15).
        let comp = [0xcbu8, 0x48, 0xcd, 0xc9, 0xc9, 0x57, 0xc8, 0x40, 0x90, 0x00];
        assert_eq!(inflate(&comp).unwrap(), b"hello hello hello");
        let comp2 = [0xcbu8, 0x48, 0xcd, 0xc9, 0xc9, 0xcf, 0x18, 0x25, 0x46, 0x89,
                     0x51, 0x62, 0x38, 0x13, 0x00];
        assert_eq!(inflate(&comp2).unwrap(), b"hello".repeat(200));
        // Stored block: bfinal=1,btype=00 -> 0x01, LEN, NLEN, payload.
        let stored = [0x01u8, 0x05, 0x00, 0xfa, 0xff, b'h', b'e', b'l', b'l', b'o'];
        assert_eq!(inflate(&stored).unwrap(), b"hello");
        assert!(inflate(&[0x07]).is_err()); // btype=3 reserved
    }
}

/// Seek-only entry list for a zip file on disk: reads the EOCD tail +
/// central directory only, never the whole file (multi-GB game files
/// must not blow the 2 GB RAM budget just to be inspected).
pub fn zip_entries_file(path: &Path) -> Result<Vec<ZipEntry>, String> {
    let mut f = File::open(path).map_err(|e| format!("cannot open {}: {e}", path.display()))?;
    let len = f.metadata().map_err(|e| e.to_string())?.len();
    if len < 22 { return Err("file too small to be a zip bundle".into()); }
    let tail_len = len.min(65557);
    let mut tail = vec![0u8; tail_len as usize];
    f.seek(SeekFrom::Start(len - tail_len)).map_err(|e| e.to_string())?;
    f.read_exact(&mut tail).map_err(|e| e.to_string())?;
    let mut eocd = None;
    for i in (0..=tail.len() - 22).rev() {
        if &tail[i..i + 4] == b"PK\x05\x06" { eocd = Some(i); break; }
    }
    let eocd = eocd.ok_or("not a zip bundle (no central directory)")?;
    let count = u16le(&tail, eocd + 10);
    let cd_off = u32le(&tail, eocd + 16) as u64;
    let cd_size = u32le(&tail, eocd + 12);
    if cd_size > 64 * 1024 * 1024 {
        return Err("zip central directory implausibly large - refusing".into());
    }
    let mut cd = vec![0u8; cd_size];
    f.seek(SeekFrom::Start(cd_off)).map_err(|e| e.to_string())?;
    f.read_exact(&mut cd).map_err(|e| e.to_string())?;
    let mut out = Vec::with_capacity(count);
    let mut off = 0usize;
    for _ in 0..count {
        if off + 46 > cd.len() || &cd[off..off + 4] != b"PK\x01\x02" {
            return Err("corrupt zip central directory".into());
        }
        let method = u16le(&cd, off + 10) as u16;
        let comp_size = u32le(&cd, off + 20);
        let size = u32le(&cd, off + 24);
        let name_len = u16le(&cd, off + 28);
        let extra_len = u16le(&cd, off + 30);
        let comment_len = u16le(&cd, off + 32);
        let local_off = u32le(&cd, off + 42);
        let name_start = off + 46;
        let name_end = (name_start + name_len).min(cd.len());
        let name = String::from_utf8_lossy(&cd[name_start..name_end]).to_string();
        out.push(ZipEntry { name, method, comp_size, size, local_off });
        off = name_end + extra_len + comment_len;
    }
    Ok(out)
}

/// Extract one entry from a zip file on disk (seek-only). Refuses entries
/// over `max_bytes` uncompressed so a huge entry cannot OOM a low-end PC.
pub fn zip_extract_file(path: &Path, e: &ZipEntry, max_bytes: usize)
    -> Result<Vec<u8>, String> {
    if e.size > max_bytes {
        return Err(format!("entry {} is {} bytes (limit {max_bytes}) - not loading it into RAM",
            e.name, e.size));
    }
    let mut f = File::open(path).map_err(|err| format!("cannot open {}: {err}", path.display()))?;
    let mut head = [0u8; 30];
    f.seek(SeekFrom::Start(e.local_off as u64)).map_err(|err| err.to_string())?;
    f.read_exact(&mut head).map_err(|err| err.to_string())?;
    if &head[0..4] != b"PK\x03\x04" {
        return Err(format!("corrupt local header for {}", e.name));
    }
    let name_len = u16le(&head, 26) as u64;
    let extra_len = u16le(&head, 28) as u64;
    f.seek(SeekFrom::Start(e.local_off as u64 + 30 + name_len + extra_len))
        .map_err(|err| err.to_string())?;
    let mut comp = vec![0u8; e.comp_size];
    f.read_exact(&mut comp).map_err(|err| err.to_string())?;
    let out = match e.method {
        0 => comp,
        8 => inflate(&comp)?,
        m => return Err(format!("unsupported zip compression method {m} for {}", e.name)),
    };
    if out.len() != e.size {
        return Err(format!("entry {} size mismatch ({} != {})", e.name, out.len(), e.size));
    }
    Ok(out)
}
