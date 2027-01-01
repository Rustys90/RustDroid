//! Binary AndroidManifest.xml (AXML) mini-parser, std only.
//! Extracts package, minSdkVersion, targetSdkVersion from the
//! <manifest> and <uses-sdk> elements so install can warn
//! "game needs newer Android" instead of a cryptic failure.
//! Handles UTF-8 and UTF-16 string pools, typed int attributes.

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ManifestInfo {
    pub package: Option<String>,
    pub min_sdk: Option<u32>,
    pub target_sdk: Option<u32>,
    pub permissions: Vec<String>,
    /// android:icon resource id on <application> (0x01 reference).
    pub icon_res: Option<u32>,
    /// android:roundIcon resource id on <application>.
    pub round_icon_res: Option<u32>,
    /// android:label string if inline.
    pub label: Option<String>,
    /// android:label resource id if a reference.
    pub label_res: Option<u32>,
}

fn u16le(d: &[u8], o: usize) -> Option<usize> {
    Some(u16::from_le_bytes([*d.get(o)?, *d.get(o + 1)?]) as usize)
}
fn u32le(d: &[u8], o: usize) -> Option<usize> {
    Some(u32::from_le_bytes([*d.get(o)?, *d.get(o + 1)?, *d.get(o + 2)?, *d.get(o + 3)?]) as usize)
}

fn read_utf8_len(d: &[u8], o: &mut usize) -> Option<usize> {
    let first = *d.get(*o)?;
    *o += 1;
    if first & 0x80 != 0 {
        let second = *d.get(*o)?;
        *o += 1;
        Some(((first as usize & 0x7f) << 8) | second as usize)
    } else {
        Some(first as usize)
    }
}

fn string_pool(d: &[u8], chunk_off: usize) -> Option<Vec<String>> {
    // ResStringPool_header: type(2) headerSize(2) size(4) stringCount(4)
    // styleCount(4) flags(4) stringsStart(4) stylesStart(4)
    let header_size = u16le(d, chunk_off + 2)?;
    let count = u32le(d, chunk_off + 8)?;
    let flags = u32le(d, chunk_off + 16)?;
    let strings_start = u32le(d, chunk_off + 20)?;
    let utf8 = flags & (1 << 8) != 0;
    let offsets_off = chunk_off + header_size;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let rel = u32le(d, offsets_off + i * 4)?;
        let mut p = chunk_off + strings_start + rel;
        if utf8 {
            let _chars = read_utf8_len(d, &mut p)?;
            let bytes = read_utf8_len(d, &mut p)?;
            let end = (p + bytes).min(d.len());
            out.push(String::from_utf8_lossy(&d[p..end]).to_string());
        } else {
            let mut len = u16le(d, p)?;
            p += 2;
            if len & 0x8000 != 0 {
                let hi = len & 0x7fff;
                let lo = u16le(d, p)?;
                p += 2;
                len = (hi << 16) | lo;
            }
            let mut units = Vec::with_capacity(len);
            for k in 0..len {
                units.push(u16le(d, p + k * 2)? as u16);
            }
            out.push(String::from_utf16_lossy(&units));
        }
    }
    Some(out)
}

pub fn parse_manifest(data: &[u8]) -> Result<ManifestInfo, String> {
    // File header: type 0x0003, headerSize 8, size.
    if data.len() < 8 || u16le(data, 0) != Some(0x0003) {
        return Err("not binary AndroidManifest.xml".into());
    }
    let mut strings: Vec<String> = Vec::new();
    let mut info = ManifestInfo::default();
    let mut off = u16le(data, 2).unwrap_or(8);
    while off + 8 <= data.len() {
        let ctype = u16le(data, off).ok_or("truncated manifest")?;
        let header_size = u16le(data, off + 2).ok_or("truncated manifest")?;
        let size = u32le(data, off + 4).ok_or("truncated manifest")?;
        if size < 8 || off + size > data.len() + 8 {
            break;
        }
        match ctype {
            0x0001 => {
                // String pool
                strings = string_pool(data, off).ok_or("bad manifest string pool")?;
            }
            0x0102 => {
                // Start element: header(16) ns(4) name(4) attrStart(2)
                // attrSize(2) attrCount(2) idIndex(2) classIndex(2) styleIndex(2)
                let name_idx = u32le(data, off + 20).ok_or("truncated element")?;
                let elem = strings.get(name_idx).cloned().unwrap_or_default();
                if elem == "manifest" || elem == "uses-sdk" || elem == "uses-permission"
                    || elem == "application" {
                    let attr_start = u16le(data, off + 24).ok_or("truncated element")?;
                    let attr_size = u16le(data, off + 26).unwrap_or(20);
                    let attr_count = u16le(data, off + 28).ok_or("truncated element")?;
                    // Attributes begin after the 16-byte node header +
                    // 20-byte attrExt, offset by attrStart from attrExt.
                    let attrs_off = off + 16 + attr_start;
                    for i in 0..attr_count {
                        let a = attrs_off + i * attr_size;
                        if a + 20 > data.len() {
                            break;
                        }
                        let aname_idx = u32le(data, a + 4).unwrap_or(usize::MAX);
                        let aname = strings.get(aname_idx).map(|s| s.as_str()).unwrap_or("");
                        let raw_idx = u32le(data, a + 8).unwrap_or(0xffffffff);
                        // Typed value: size(2) res0(1) dataType(1) data(4)
                        let dtype = data[a + 15];
                        let dval = u32le(data, a + 16).unwrap_or(0);
                        match (elem.as_str(), aname) {
                            ("manifest", "package") => {
                                if raw_idx != 0xffffffff {
                                    info.package = strings.get(raw_idx).cloned();
                                } else if dtype == 0x03 {
                                    info.package = strings.get(dval).cloned();
                                }
                            }
                            ("uses-sdk", "minSdkVersion") => {
                                info.min_sdk = Some(dval as u32);
                            }
                            ("uses-sdk", "targetSdkVersion") => {
                                info.target_sdk = Some(dval as u32);
                            }
                            ("uses-permission", "name") => {
                                let idx = if raw_idx != 0xffffffff { raw_idx } else { dval };
                                if let Some(perm) = strings.get(idx) {
                                    if !info.permissions.contains(perm) {
                                        info.permissions.push(perm.clone());
                                    }
                                }
                            }
                            ("application", "icon") if dtype == 0x01 => {
                                info.icon_res = Some(dval as u32);
                            }
                            ("application", "roundIcon") if dtype == 0x01 => {
                                info.round_icon_res = Some(dval as u32);
                            }
                            ("application", "label") if dtype == 0x01 => {
                                info.label_res = Some(dval as u32);
                            }
                            ("application", "label") => {
                                let idx = if raw_idx != 0xffffffff { raw_idx }
                                    else if dtype == 0x03 { dval } else { usize::MAX };
                                if idx != usize::MAX {
                                    info.label = strings.get(idx).cloned();
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
            _ => {}
        }
        if size == 0 {
            break;
        }
        off += size;
        let _ = header_size;
    }
    Ok(info)
}

/// One layer of an adaptive-icon / layer-list drawable XML.
#[derive(Clone, Debug, PartialEq)]
pub enum LayerValue {
    Ref(u32),
    Color(u32),
}

/// Parse a binary drawable XML (adaptive-icon): returns
/// (root element, [(layer element, drawable ref/color)]).
/// Vector drawables return root "vector" with no raster layers —
/// caller falls back (labelled), never fakes the logo.
pub fn parse_drawable_layers(data: &[u8]) -> Result<(String, Vec<(String, LayerValue)>), String> {
    if data.len() < 8 || u16le(data, 0) != Some(0x0003) {
        return Err("not binary drawable XML".into());
    }
    let mut strings: Vec<String> = Vec::new();
    let mut root = String::new();
    let mut layers = Vec::new();
    let mut off = u16le(data, 2).unwrap_or(8);
    while off + 8 <= data.len() {
        let ctype = u16le(data, off).ok_or("truncated drawable XML")?;
        let size = u32le(data, off + 4).ok_or("truncated drawable XML")?;
        if size < 8 || off + size > data.len() + 8 { break; }
        match ctype {
            0x0001 => strings = string_pool(data, off).ok_or("bad drawable string pool")?,
            0x0102 => {
                let name_idx = u32le(data, off + 20).ok_or("truncated element")?;
                let elem = strings.get(name_idx).cloned().unwrap_or_default();
                if root.is_empty() { root = elem.clone(); }
                if ["background", "foreground", "monochrome", "item"].contains(&elem.as_str()) {
                    let attr_start = u16le(data, off + 24).ok_or("truncated element")?;
                    let attr_size = u16le(data, off + 26).unwrap_or(20).max(20);
                    let attr_count = u16le(data, off + 28).ok_or("truncated element")?;
                    let attrs_off = off + 16 + attr_start;
                    for i in 0..attr_count {
                        let a = attrs_off + i * attr_size;
                        if a + 20 > data.len() { break; }
                        let aname = strings.get(u32le(data, a + 4).unwrap_or(usize::MAX))
                            .map(|s| s.as_str()).unwrap_or("");
                        if aname != "drawable" { continue; }
                        let dtype = data[a + 15];
                        let dval = u32le(data, a + 16).unwrap_or(0) as u32;
                        match dtype {
                            0x01 => layers.push((elem.clone(), LayerValue::Ref(dval))),
                            0x1c..=0x1f => layers.push((elem.clone(), LayerValue::Color(dval))),
                            _ => {}
                        }
                    }
                }
            }
            _ => {}
        }
        if size == 0 { break; }
        off += size;
    }
    Ok((root, layers))
}

/// Android version name for an API level (for warnings).
pub fn android_name(api: u32) -> String {
    match api {
        21 | 22 => "Android 5".into(),
        23 => "Android 6".into(),
        24 | 25 => "Android 7".into(),
        26 | 27 => "Android 8".into(),
        28 => "Android 9".into(),
        29 => "Android 10".into(),
        30 => "Android 11".into(),
        31 | 32 => "Android 12".into(),
        33 => "Android 13".into(),
        34 => "Android 14".into(),
        35 => "Android 15".into(),
        36 => "Android 16".into(),
        37 => "Android 17".into(),
        n => format!("API {n}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Build a minimal AXML: string pool (UTF-8) + manifest + uses-sdk.
    fn build_axml() -> Vec<u8> {
        let strings = ["manifest", "package", "com.example.game", "uses-sdk",
                       "minSdkVersion", "targetSdkVersion"];
        // String pool chunk
        let mut pool_data = Vec::new();
        let mut offsets = Vec::new();
        for s in &strings {
            offsets.push(pool_data.len() as u32);
            pool_data.push(s.len() as u8); // char len
            pool_data.push(s.len() as u8); // byte len
            pool_data.extend_from_slice(s.as_bytes());
            pool_data.push(0);
        }
        while pool_data.len() % 4 != 0 { pool_data.push(0); }
        let header_size = 28usize;
        let strings_start = header_size + strings.len() * 4;
        let pool_size = strings_start + pool_data.len();
        let mut pool = Vec::new();
        pool.extend_from_slice(&0x0001u16.to_le_bytes());
        pool.extend_from_slice(&(header_size as u16).to_le_bytes());
        pool.extend_from_slice(&(pool_size as u32).to_le_bytes());
        pool.extend_from_slice(&(strings.len() as u32).to_le_bytes());
        pool.extend_from_slice(&0u32.to_le_bytes()); // styles
        pool.extend_from_slice(&(1u32 << 8).to_le_bytes()); // UTF-8 flag
        pool.extend_from_slice(&(strings_start as u32).to_le_bytes());
        pool.extend_from_slice(&0u32.to_le_bytes());
        for o in &offsets { pool.extend_from_slice(&o.to_le_bytes()); }
        pool.extend_from_slice(&pool_data);

        fn element(name_idx: u32, attrs: &[(u32, u32, u8, u32)]) -> Vec<u8> {
            // attrs: (name_idx, raw_idx, data_type, data)
            let size = 16 + 20 + attrs.len() * 20;
            let mut e = Vec::new();
            e.extend_from_slice(&0x0102u16.to_le_bytes());
            e.extend_from_slice(&16u16.to_le_bytes());
            e.extend_from_slice(&(size as u32).to_le_bytes());
            e.extend_from_slice(&0u32.to_le_bytes()); // line
            e.extend_from_slice(&0xffffffffu32.to_le_bytes()); // comment
            e.extend_from_slice(&0xffffffffu32.to_le_bytes()); // ns
            e.extend_from_slice(&name_idx.to_le_bytes());
            e.extend_from_slice(&20u16.to_le_bytes()); // attrStart
            e.extend_from_slice(&20u16.to_le_bytes()); // attrSize
            e.extend_from_slice(&(attrs.len() as u16).to_le_bytes());
            e.extend_from_slice(&0u16.to_le_bytes());
            e.extend_from_slice(&0u16.to_le_bytes());
            e.extend_from_slice(&0u16.to_le_bytes());
            for (aname, raw, dtype, dval) in attrs {
                e.extend_from_slice(&0xffffffffu32.to_le_bytes()); // ns
                e.extend_from_slice(&aname.to_le_bytes());
                e.extend_from_slice(&raw.to_le_bytes());
                e.extend_from_slice(&8u16.to_le_bytes()); // typed size
                e.push(0);
                e.push(*dtype);
                e.extend_from_slice(&dval.to_le_bytes());
            }
            e
        }
        let manifest = element(0, &[(1, 2, 0x03, 2)]);
        let uses_sdk = element(3, &[(4, 0xffffffff, 0x10, 26), (5, 0xffffffff, 0x10, 36)]);

        let total = 8 + pool.len() + manifest.len() + uses_sdk.len();
        let mut out = Vec::new();
        out.extend_from_slice(&0x0003u16.to_le_bytes());
        out.extend_from_slice(&8u16.to_le_bytes());
        out.extend_from_slice(&(total as u32).to_le_bytes());
        out.extend_from_slice(&pool);
        out.extend_from_slice(&manifest);
        out.extend_from_slice(&uses_sdk);
        out
    }

    #[test]
    fn manifest_parse() {
        let info = parse_manifest(&build_axml()).unwrap();
        assert_eq!(info.package.as_deref(), Some("com.example.game"));
        assert_eq!(info.min_sdk, Some(26));
        assert_eq!(info.target_sdk, Some(36));
        assert!(parse_manifest(b"junk").is_err());
        assert_eq!(android_name(33), "Android 13");
        assert_eq!(android_name(36), "Android 16");
    }
}
