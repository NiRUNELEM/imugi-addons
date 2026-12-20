use super::vstring_pool::VStringPool;
use std::fs;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

fn is_single_normal_segment(seg: &str) -> bool {
    if seg.is_empty()
        || seg.contains('/')
        || seg.contains('\\')
        || seg.contains(':')
        || seg.contains('\0')
        || seg == "."
        || seg == ".."
    {
        return false;
    }
    let mut comps = Path::new(seg).components();
    matches!((comps.next(), comps.next()), (Some(Component::Normal(_)), None))
}

const MAGIC: u32 = 0x0059_4F4F; // "OOY\0"
const BASE38_ALPHA: &[u8] = b" 0123456789abcdefghijklmnopqrstuvwxyz.";

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct YooAssetEntry {
    pub bundle_index: i32,
    pub path_key: i32,
    pub depend_start: i32,
    pub depend_count: i32,
    pub tags: i32,
    pub index: i32,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct YooBundleEntry {
    pub size: i64,
    pub crc: u32,
    pub name_index: i32,
    pub depend_count: i32,
    pub ref_offset: i32,
    pub ref_count: i32,
    pub asset_count: i32,
    pub pack_id: i32,
    pub offset: i64,
    pub tags: u32,
    pub index: i32,
    pub encrypted: u8,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct YooPackEntry {
    pub name0: u64,
    pub name1: u64,
    pub hash0: u64,
    pub hash1: u64,
    pub size: i64,
    pub uid: u32,
    pub crc: u32,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YooManifestHeader {
    pub format: String,
    pub pipeline: String,
    pub package_name: String,
    pub version: String,
    pub note: String,
}

#[allow(dead_code)]
#[derive(Debug)]
pub struct YooManifest {
    pub format: String,
    pub pipeline: String,
    pub package_name: String,
    pub version: String,
    pub note: String,
    pub assets: Vec<YooAssetEntry>,
    pub bundles: Vec<YooBundleEntry>,
    pub packs: Vec<YooPackEntry>,
    pub bundles_offset: usize,
    pub packs_offset: usize,
}

#[derive(Debug, Clone)]
pub struct BundleManifestUpdate {
    pub bundle_index: usize,
    pub offset: i64,
    pub size: i64,
    pub crc: u32,
}

#[derive(Debug, Clone)]
pub struct PackManifestUpdate {
    pub pack_name: String,
    pub size: i64,
    pub crc: u32,
    pub hash0: Option<u64>,
    pub hash1: Option<u64>,
    pub bundles: Vec<BundleManifestUpdate>,
}

pub fn decode_base38(mut n: u64) -> String {
    if n == 0 {
        return String::new();
    }
    let mut buf = Vec::with_capacity(16);
    while n > 0 {
        buf.push(BASE38_ALPHA[(n % 38) as usize]);
        n /= 38;
    }
    buf.reverse();
    String::from_utf8(buf).unwrap_or_default()
}

struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    fn read_u16(&mut self) -> Result<u16, String> {
        let end = self.pos.checked_add(2).ok_or_else(|| "Manifest offset overflow".to_string())?;
        let s = self
            .data
            .get(self.pos..end)
            .ok_or_else(|| "Unexpected EOF reading u16".to_string())?;
        self.pos = end;
        Ok(u16::from_le_bytes([s[0], s[1]]))
    }

    fn read_u32(&mut self) -> Result<u32, String> {
        let end = self.pos.checked_add(4).ok_or_else(|| "Manifest offset overflow".to_string())?;
        let s = self
            .data
            .get(self.pos..end)
            .ok_or_else(|| "Unexpected EOF reading u32".to_string())?;
        self.pos = end;
        Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }

    fn read_i32(&mut self) -> Result<i32, String> {
        Ok(self.read_u32()? as i32)
    }

    fn read_count(&mut self, label: &str, item_size: usize) -> Result<usize, String> {
        let raw_cnt = self.read_i32()?;
        if raw_cnt < 0 {
            return Err(format!("Negative {label} count in YooAsset manifest: {raw_cnt}"));
        }
        let cnt = raw_cnt as usize;
        let needed = cnt
            .checked_mul(item_size)
            .ok_or_else(|| format!("{label} count overflow in YooAsset manifest: {cnt}"))?;
        if needed > self.remaining() {
            return Err(format!(
                "{label} count {cnt} exceeds remaining manifest bytes ({})",
                self.remaining()
            ));
        }
        Ok(cnt)
    }

    fn read_u64(&mut self) -> Result<u64, String> {
        let end = self.pos.checked_add(8).ok_or_else(|| "Manifest offset overflow".to_string())?;
        let s = self
            .data
            .get(self.pos..end)
            .ok_or_else(|| "Unexpected EOF reading u64".to_string())?;
        self.pos = end;
        Ok(u64::from_le_bytes([
            s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
        ]))
    }

    fn read_i64(&mut self) -> Result<i64, String> {
        Ok(self.read_u64()? as i64)
    }

    fn read_str(&mut self) -> Result<String, String> {
        let len = self.read_u16()? as usize;
        let end = self.pos.checked_add(len).ok_or_else(|| "Manifest string offset overflow".to_string())?;
        let s = self
            .data
            .get(self.pos..end)
            .ok_or_else(|| "Unexpected EOF reading string".to_string())?;
        self.pos = end;
        String::from_utf8(s.to_vec()).map_err(|e| format!("Invalid UTF-8 in manifest: {e}"))
    }

    fn skip(&mut self, n: usize) -> Result<(), String> {
        let end = self.pos.checked_add(n).ok_or_else(|| "Manifest skip overflow".to_string())?;
        if end > self.data.len() {
            return Err("Unexpected EOF skipping bytes".to_string());
        }
        self.pos = end;
        Ok(())
    }
}

fn parse_header_from_cursor(c: &mut Cursor<'_>) -> Result<YooManifestHeader, String> {
    let magic = c.read_u32()?;
    if magic != MAGIC {
        return Err(format!("Invalid YooAsset manifest magic: 0x{magic:08x}"));
    }

    let format = c.read_str()?;
    c.skip(3)?; // flags
    c.skip(8)?; // name_style + bundle_type
    let pipeline = c.read_str()?;
    let package_name = c.read_str()?;
    let version = c.read_str()?;
    let note = c.read_str()?;

    Ok(YooManifestHeader {
        format,
        pipeline,
        package_name,
        version,
        note,
    })
}

pub fn parse_manifest_header(raw: &[u8]) -> Result<YooManifestHeader, String> {
    let mut c = Cursor::new(raw);
    parse_header_from_cursor(&mut c)
}

fn read_up_to(file: &mut fs::File, buf: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0usize;
    while filled < buf.len() {
        match file.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(filled)
}

/// Fast (<1 ms) OOY0 header-only reader: reads ~256 bytes from the front of a `.bytes`
/// manifest instead of loading multi-megabyte manifest bodies into memory.
pub fn read_manifest_header_only(path: &Path) -> Result<YooManifestHeader, String> {
    let mut file = fs::File::open(path)
        .map_err(|e| format!("Failed to open {}: {e}", path.display()))?;
    let mut stack_buf = [0u8; 256];
    let n = read_up_to(&mut file, &mut stack_buf)
        .map_err(|e| format!("Failed to read header of {}: {e}", path.display()))?;
    match parse_manifest_header(&stack_buf[..n]) {
        Ok(hdr) => Ok(hdr),
        Err(first_err) if n == stack_buf.len() => {
            // Bounded 4 KiB fallback for unusually long header strings.
            let mut ext = Vec::with_capacity(4096);
            ext.extend_from_slice(&stack_buf[..n]);
            let mut rest = [0u8; 4096 - 256];
            let m = read_up_to(&mut file, &mut rest)
                .map_err(|e| format!("Failed to read extended header of {}: {e}", path.display()))?;
            ext.extend_from_slice(&rest[..m]);
            parse_manifest_header(&ext).map_err(|_| first_err)
        }
        Err(err) => Err(err),
    }
}

fn is_leap_year(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || (y % 400 == 0)
}

fn days_in_month(y: i64, m: u8) -> u8 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(y) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

fn days_from_civil(y: i64, m: u8, d: u8) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400) as u64;
    let mp = if m > 2 { (m - 3) as u64 } else { (m + 9) as u64 };
    let doy = (153 * mp + 2) / 5 + (d as u64) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + (doe as i64) - 719_468
}

fn civil_from_days(z: i64) -> (i64, u8, u8) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m as u8, d as u8)
}

/// Parses a YooAsset header `note` timestamp (`YYYY/MM/DD HH:MM:SS` or ISO-like
/// `YYYY-MM-DD[T ]HH:MM:SS[Z]`) into Unix epoch seconds (UTC).
pub fn parse_note_timestamp_secs(note: &str) -> Option<u64> {
    let trimmed = note.trim().trim_end_matches(['Z', 'z']);
    let (date_str, time_str) = trimmed
        .split_once(' ')
        .or_else(|| trimmed.split_once('T'))
        .or_else(|| trimmed.split_once('t'))?;
    let date_parts: Vec<&str> = date_str.split(['/', '-']).collect();
    let time_parts: Vec<&str> = time_str.trim().split(':').collect();
    if date_parts.len() != 3 || time_parts.len() != 3 {
        return None;
    }
    let year: i64 = date_parts[0].parse().ok()?;
    let month: u8 = date_parts[1].parse().ok()?;
    let day: u8 = date_parts[2].parse().ok()?;
    let hour: u8 = time_parts[0].parse().ok()?;
    let minute: u8 = time_parts[1].parse().ok()?;
    let sec_str = time_parts[2].split('.').next()?;
    let second: u8 = sec_str.parse().ok()?;

    if !(1970..=9999).contains(&year)
        || !(1..=12).contains(&month)
        || day == 0
        || day > days_in_month(year, month)
        || hour > 23
        || minute > 59
        || second > 59
    {
        return None;
    }

    let days = days_from_civil(year, month, day);
    let secs = days
        .checked_mul(86_400)?
        .checked_add(i64::from(hour) * 3600 + i64::from(minute) * 60 + i64::from(second))?;
    u64::try_from(secs).ok()
}

pub fn format_unix_secs_iso8601(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hour = rem / 3600;
    let minute = (rem % 3600) / 60;
    let second = rem % 60;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

fn file_mtime_key(path: &Path) -> Option<(u64, u32)> {
    let dur = fs::metadata(path)
        .ok()?
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?;
    Some((dur.as_secs(), dur.subsec_nanos()))
}

/// Returns `(from_note, epoch_secs, iso8601_utc)` preferring the parsed OOY0 header note
/// timestamp and falling back to the file's modification time.
pub fn manifest_build_time_utc(note: &str, path: &Path) -> Option<(bool, u64, String)> {
    if let Some(secs) = parse_note_timestamp_secs(note) {
        return Some((true, secs, format_unix_secs_iso8601(secs)));
    }
    let (secs, _) = file_mtime_key(path)?;
    Some((false, secs, format_unix_secs_iso8601(secs)))
}

impl YooManifest {
    pub fn parse_file(path: &Path) -> Result<Self, String> {
        let raw = fs::read(path).map_err(|e| format!("Failed to read {}: {e}", path.display()))?;
        Self::parse(&raw)
    }

    pub fn parse(raw: &[u8]) -> Result<Self, String> {
        let mut c = Cursor::new(raw);
        let hdr = parse_header_from_cursor(&mut c)?;
        let YooManifestHeader {
            format,
            pipeline,
            package_name,
            version,
            note,
        } = hdr;

        let asset_count = c.read_count("asset", 24)?;
        let mut assets = Vec::with_capacity(asset_count);
        for _ in 0..asset_count {
            assets.push(YooAssetEntry {
                bundle_index: c.read_i32()?,
                path_key: c.read_i32()?,
                depend_start: c.read_i32()?,
                depend_count: c.read_i32()?,
                tags: c.read_i32()?,
                index: c.read_i32()?,
            });
        }

        let dep_count = c.read_count("dependency", 4)?;
        c.skip(dep_count * 4)?;

        let bundle_count = c.read_count("bundle", 56)?;
        let bundles_offset = c.pos;
        let mut bundles = Vec::with_capacity(bundle_count);
        for _ in 0..bundle_count {
            let size = c.read_i64()?;
            let crc = c.read_u32()?;
            let name_index = c.read_i32()?;
            let depend_count = c.read_i32()?;
            let ref_offset = c.read_i32()?;
            let ref_count = c.read_i32()?;
            let asset_count = c.read_i32()?;
            let pack_id = c.read_i32()?;
            let offset = c.read_i64()?;
            let tags = c.read_u32()?;
            let index = c.read_i32()?;
            let encrypted = *c
                .data
                .get(c.pos)
                .ok_or_else(|| "Unexpected EOF reading bundle encrypted flag".to_string())?;
            c.skip(4)?;
            bundles.push(YooBundleEntry {
                size,
                crc,
                name_index,
                depend_count,
                ref_offset,
                ref_count,
                asset_count,
                pack_id,
                offset,
                tags,
                index,
                encrypted,
            });
        }

        let ref_pool_count = c.read_count("ref_pool", 4)?;
        c.skip(ref_pool_count * 4)?;

        let hash_count = c.read_count("hash", 16)?;
        c.skip(hash_count * 16)?;

        let pack_count = c.read_count("pack", 48)?;
        let packs_offset = c.pos;
        let mut packs = Vec::with_capacity(pack_count);
        for _ in 0..pack_count {
            let n0 = c.read_u64()?;
            let n1 = c.read_u64()?;
            let h0 = c.read_u64()?;
            let h1 = c.read_u64()?;
            let size = c.read_i64()?;
            let uid = c.read_u32()?;
            let crc = c.read_u32()?;
            let name = format!("{}{}", decode_base38(n0), decode_base38(n1));
            packs.push(YooPackEntry {
                name0: n0,
                name1: n1,
                hash0: h0,
                hash1: h1,
                size,
                uid,
                crc,
                name,
            });
        }

        if c.pos != raw.len() {
            return Err(format!(
                "Trailing bytes in YooAsset manifest: {} != {}",
                c.pos,
                raw.len()
            ));
        }

        Ok(Self {
            format,
            pipeline,
            package_name,
            version,
            note,
            assets,
            bundles,
            packs,
            bundles_offset,
            packs_offset,
        })
    }

    /// Semantically patches ONLY the modified `PackageBundle` and pack entries in-place
    /// inside a YooAsset 2.3.1 manifest `.bytes` buffer, returning `(patched_bytes, md5_hex)`
    /// for the companion `.hash` file.
    pub fn patch_manifest_in_place(
        raw: &[u8],
        updates: &[PackManifestUpdate],
    ) -> Result<(Vec<u8>, String), String> {
        let mf = Self::parse(raw)?;
        let mut out = raw.to_vec();
        const BUNDLE_STRIDE: usize = 56;
        const PACK_STRIDE: usize = 48;

        for upd in updates {
            let Some(pack_idx) = mf
                .packs
                .iter()
                .position(|p| p.name.eq_ignore_ascii_case(&upd.pack_name))
            else {
                continue;
            };
            let p_off = pack_idx
                .checked_mul(PACK_STRIDE)
                .and_then(|v| mf.packs_offset.checked_add(v))
                .ok_or_else(|| format!("Pack entry offset overflow for {}", upd.pack_name))?;
            let p_end = p_off
                .checked_add(PACK_STRIDE)
                .ok_or_else(|| format!("Pack entry end overflow for {}", upd.pack_name))?;
            if p_end > out.len() {
                return Err(format!("Pack entry offset out of bounds for {}", upd.pack_name));
            }
            if let Some(h0) = upd.hash0 {
                out[p_off + 16..p_off + 24].copy_from_slice(&h0.to_le_bytes());
            }
            if let Some(h1) = upd.hash1 {
                out[p_off + 24..p_off + 32].copy_from_slice(&h1.to_le_bytes());
            }
            out[p_off + 32..p_off + 40].copy_from_slice(&upd.size.to_le_bytes());
            out[p_off + 44..p_off + 48].copy_from_slice(&upd.crc.to_le_bytes());

            for bu in &upd.bundles {
                let bundle = mf
                    .bundles
                    .get(bu.bundle_index)
                    .ok_or_else(|| format!("Bundle index {} out of bounds", bu.bundle_index))?;
                if usize::try_from(bundle.pack_id).ok() != Some(pack_idx) {
                    return Err(format!(
                        "Bundle {} does not belong to pack {} (pack_id={})",
                        bu.bundle_index, upd.pack_name, bundle.pack_id
                    ));
                }
                let b_off = bu
                    .bundle_index
                    .checked_mul(BUNDLE_STRIDE)
                    .and_then(|v| mf.bundles_offset.checked_add(v))
                    .ok_or_else(|| format!("Bundle entry offset overflow for {}", bu.bundle_index))?;
                let b_end = b_off
                    .checked_add(BUNDLE_STRIDE)
                    .ok_or_else(|| format!("Bundle entry end overflow for {}", bu.bundle_index))?;
                if b_end > out.len() {
                    return Err(format!("Bundle entry offset out of bounds for {}", bu.bundle_index));
                }
                out[b_off..b_off + 8].copy_from_slice(&bu.size.to_le_bytes());
                out[b_off + 8..b_off + 12].copy_from_slice(&bu.crc.to_le_bytes());
                out[b_off + 36..b_off + 44].copy_from_slice(&bu.offset.to_le_bytes());
            }
        }

        // Verify structural roundtrip of the patched manifest before returning
        let _ = Self::parse(&out)?;
        let md5 = md5_hex(&out);
        Ok((out, md5))
    }

    pub fn find_asset_by_path(
        &self,
        pool: &VStringPool,
        exact_path: &str,
    ) -> Option<(&YooBundleEntry, &YooPackEntry)> {
        for a in &self.assets {
            if let Some(path) = pool.get_string(a.path_key) {
                if path.eq_ignore_ascii_case(exact_path) {
                    let b = usize::try_from(a.bundle_index).ok().and_then(|i| self.bundles.get(i))?;
                    let p = usize::try_from(b.pack_id).ok().and_then(|i| self.packs.get(i))?;
                    return Some((b, p));
                }
            }
        }
        None
    }

    pub fn find_assets_by_paths<'a>(
        &'a self,
        pool: &VStringPool,
        target_paths: &[&str],
    ) -> Vec<(String, &'a YooBundleEntry, &'a YooPackEntry)> {
        let mut results = Vec::new();
        for a in &self.assets {
            if let Some(path) = pool.get_string(a.path_key) {
                if let Some(&matched) = target_paths.iter().find(|t| path.eq_ignore_ascii_case(t)) {
                    if let Some(b) = usize::try_from(a.bundle_index).ok().and_then(|i| self.bundles.get(i)) {
                        if let Some(p) = usize::try_from(b.pack_id).ok().and_then(|i| self.packs.get(i)) {
                            results.push((matched.to_string(), b, p));
                        }
                    }
                }
            }
        }
        results
    }

    pub fn verify_pack_file(&self, pack_path: &Path) -> Result<Vec<String>, String> {
        let file_name = pack_path
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(|| format!("Invalid pack path: {}", pack_path.display()))?;
        let Some((pack_idx_u, pack)) = self
            .packs
            .iter()
            .enumerate()
            .find(|(_, p)| p.name.eq_ignore_ascii_case(file_name))
        else {
            return Ok(vec![format!("Pack {file_name} not found in manifest")]);
        };
        let pack_idx = pack_idx_u as i32;

        let mut errs = Vec::new();
        let actual_size = pack_path
            .metadata()
            .map_err(|e| format!("Stat failed for {}: {e}", pack_path.display()))?
            .len() as i64;
        if actual_size != pack.size {
            errs.push(format!(
                "Size mismatch for {file_name}: {actual_size} != {}",
                pack.size
            ));
            return Ok(errs);
        }

        let actual_crc = super::crc32::compute_file(pack_path)?;
        if actual_crc != pack.crc {
            errs.push(format!(
                "Pack CRC32 mismatch for {file_name}: {actual_crc:08x} != {:08x}",
                pack.crc
            ));
        }

        let mut seg_reader: Option<(std::io::BufReader<fs::File>, Vec<u8>)> = None;
        for b in self.bundles.iter().filter(|b| b.pack_id == pack_idx) {
            // Fast-path: single-bundle pack covering [0..actual_size] already verified by `actual_crc` (saves re-reading 134 MB!)
            let seg_crc = if b.offset == 0 && b.size == actual_size {
                actual_crc
            } else {
                use std::io::{Read, Seek, SeekFrom};
                let (reader, buf) = match seg_reader.as_mut() {
                    Some(pair) => pair,
                    None => {
                        let f = fs::File::open(pack_path)
                            .map_err(|e| format!("Failed to open {}: {e}", pack_path.display()))?;
                        seg_reader.insert((std::io::BufReader::with_capacity(512 * 1024, f), vec![0u8; 512 * 1024]))
                    }
                };
                if actual_size < 0
                    || b.offset < 0
                    || b.size < 0
                    || (b.offset as u64)
                        .checked_add(b.size as u64)
                        .is_none_or(|end| end > actual_size as u64)
                {
                    return Err(format!("Segment out of bounds in {file_name}"));
                }
                reader.seek(SeekFrom::Start(b.offset as u64)).map_err(|e| format!("Seek error: {e}"))?;
                let mut rem = b.size as u64;
                let mut c = 0xFFFF_FFFFu32;
                while rem > 0 {
                    let want = (rem as usize).min(buf.len());
                    let n = reader.read(&mut buf[..want]).map_err(|e| format!("Read error: {e}"))?;
                    if n == 0 { return Err(format!("Unexpected EOF verifying segment in {file_name}")); }
                    c = super::crc32::update(c, &buf[..n]);
                    rem -= n as u64;
                }
                c ^ 0xFFFF_FFFF
            };
            if seg_crc != b.crc {
                errs.push(format!(
                    "Segment CRC32 mismatch in {file_name} at off={}: {seg_crc:08x} != {:08x}",
                    b.offset, b.crc
                ));
            }
        }
        Ok(errs)
    }

    pub fn find_latest_update_manifest_path(data_dir: &Path, package_name: &str) -> Option<PathBuf> {
        if !is_single_normal_segment(package_name) {
            return None;
        }
        let dir = data_dir.join(".res").join(package_name).join("ManifestFiles");
        find_highest_version_manifest(&dir, package_name)
    }

    pub fn find_builtin_manifest_path(data_dir: &Path, package_name: &str) -> Option<PathBuf> {
        if !is_single_normal_segment(package_name) {
            return None;
        }
        let dir = data_dir
            .join("StreamingAssets")
            .join(".res")
            .join(package_name);
        find_highest_version_manifest(&dir, package_name)
    }

    pub fn resolve_pack_file_path(
        data_dir: &Path,
        package_name: &str,
        pack_file_name: &str,
        prefer_update: bool,
    ) -> Option<PathBuf> {
        if !is_single_normal_segment(package_name) || !is_single_normal_segment(pack_file_name) {
            return None;
        }
        let update_path = data_dir
            .join(".res")
            .join(package_name)
            .join("BundleFiles")
            .join(pack_file_name);
        let builtin_path = data_dir
            .join("StreamingAssets")
            .join(".res")
            .join(package_name)
            .join(pack_file_name);

        if prefer_update {
            if update_path.is_file() {
                return Some(update_path);
            }
            if builtin_path.is_file() {
                return Some(builtin_path);
            }
        } else {
            if builtin_path.is_file() {
                return Some(builtin_path);
            }
            if update_path.is_file() {
                return Some(update_path);
            }
        }
        None
    }
}

fn find_highest_version_manifest(dir: &Path, package_name: &str) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    let prefix = format!("0release_{package_name}_");
    let mut candidates: Vec<(PathBuf, u64)> = Vec::new();

    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if let Some(rest) = name.strip_prefix(&prefix) {
            if let Some(ver_str) = rest.strip_suffix(".bytes") {
                if let Ok(ver) = ver_str.parse::<u64>() {
                    candidates.push((path, ver));
                }
            }
        }
    }

    if candidates.len() <= 1 {
        return candidates.into_iter().next().map(|(p, _)| p);
    }

    // Rank candidates by OOY0 header note build timestamp -> file mtime -> numeric u64 fallback.
    // Prevents an older 8-digit hotfix (e.g. 35381908) from outranking a newer 7-digit build (3540000).
    candidates
        .into_iter()
        .max_by_key(|(path, ver)| {
            let note_ts = read_manifest_header_only(path)
                .ok()
                .and_then(|h| parse_note_timestamp_secs(&h.note));
            let mtime = file_mtime_key(path);
            (note_ts, mtime, *ver)
        })
        .map(|(p, _)| p)
}

/// Self-contained RFC 1321 MD5 returning lowercase 32-char hex (used for YooAsset `.hash` files).
pub fn md5_hex(data: &[u8]) -> String {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22,
        5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20,
        4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23,
        6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    const K: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613, 0xfd469501,
        0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821,
        0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d, 0x02441453, 0xd8a1e681, 0xe7d3fbc8,
        0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed, 0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a,
        0xfffa3942, 0x8771f681, 0x6d9d6122, 0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70,
        0x289b7ec6, 0xeaa127fa, 0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665,
        0xf4292244, 0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
        0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb, 0xeb86d391,
    ];

    let mut a0: u32 = 0x6745_2301;
    let mut b0: u32 = 0xefcd_ab89;
    let mut c0: u32 = 0x98ba_dcfe;
    let mut d0: u32 = 0x1032_5476;

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity(data.len() + 72);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_le_bytes());

    for chunk in padded.as_chunks::<64>().0 {
        let mut m = [0u32; 16];
        for (j, word) in chunk.as_chunks::<4>().0.iter().enumerate() {
            m[j] = u32::from_le_bytes(*word);
        }
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i {
                0..=15 => ((b & c) | ((!b) & d), i),
                16..=31 => ((d & b) | ((!d) & c), (5 * i + 1) % 16),
                32..=47 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | (!d)), (7 * i) % 16),
            };
            let f = f.wrapping_add(a).wrapping_add(K[i]).wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(f.rotate_left(S[i]));
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }

    let mut digest = [0u8; 16];
    digest[0..4].copy_from_slice(&a0.to_le_bytes());
    digest[4..8].copy_from_slice(&b0.to_le_bytes());
    digest[8..12].copy_from_slice(&c0.to_le_bytes());
    digest[12..16].copy_from_slice(&d0.to_le_bytes());
    let mut out = String::with_capacity(32);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn md5_hex_matches_rfc1321_vectors() {
        assert_eq!(md5_hex(b""), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(md5_hex(b"abc"), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(md5_hex(b"message digest"), "f96b697d7cb7938d525a2f31aaf161d0");
    }

    #[test]
    fn patch_manifest_in_place_updates_only_target_pack_and_bundles() {
        fn push_str(buf: &mut Vec<u8>, s: &str) {
            buf.extend_from_slice(&(s.len() as u16).to_le_bytes());
            buf.extend_from_slice(s.as_bytes());
        }
        let mut raw = Vec::new();
        raw.extend_from_slice(&MAGIC.to_le_bytes());
        push_str(&mut raw, "2.3.1");
        raw.extend_from_slice(&[0u8; 11]);
        push_str(&mut raw, "Builtin");
        push_str(&mut raw, "default_package");
        push_str(&mut raw, "3330236");
        push_str(&mut raw, "");
        raw.extend_from_slice(&0i32.to_le_bytes()); // assets
        raw.extend_from_slice(&0i32.to_le_bytes()); // deps
        raw.extend_from_slice(&2i32.to_le_bytes()); // 2 bundles
        for i in 0..2i32 {
            raw.extend_from_slice(&100i64.to_le_bytes()); // size
            raw.extend_from_slice(&0x1111_1111u32.to_le_bytes()); // crc
            raw.extend_from_slice(&i.to_le_bytes()); // name_index
            raw.extend_from_slice(&0i32.to_le_bytes()); // depend_count
            raw.extend_from_slice(&0i32.to_le_bytes()); // ref_offset
            raw.extend_from_slice(&0i32.to_le_bytes()); // ref_count
            raw.extend_from_slice(&1i32.to_le_bytes()); // asset_count
            raw.extend_from_slice(&0i32.to_le_bytes()); // pack_id
            raw.extend_from_slice(&((i as i64) * 100).to_le_bytes()); // offset
            raw.extend_from_slice(&0u32.to_le_bytes()); // tags
            raw.extend_from_slice(&i.to_le_bytes()); // index
            raw.extend_from_slice(&[0u8; 4]); // encrypted + pad
        }
        raw.extend_from_slice(&0i32.to_le_bytes()); // ref_pool
        raw.extend_from_slice(&0i32.to_le_bytes()); // hashes
        raw.extend_from_slice(&1i32.to_le_bytes()); // 1 pack
        let n0 = 1u64; // base38 -> "0"
        let n1 = 37u64; // base38 -> "."
        raw.extend_from_slice(&n0.to_le_bytes());
        raw.extend_from_slice(&n1.to_le_bytes());
        raw.extend_from_slice(&0xAAu64.to_le_bytes());
        raw.extend_from_slice(&0xBBu64.to_le_bytes());
        raw.extend_from_slice(&200i64.to_le_bytes());
        raw.extend_from_slice(&0u32.to_le_bytes());
        raw.extend_from_slice(&0x2222_2222u32.to_le_bytes());

        let mf_before = YooManifest::parse(&raw).unwrap();
        let pack_name = mf_before.packs[0].name.clone();
        let (patched, md5) = YooManifest::patch_manifest_in_place(
            &raw,
            &[PackManifestUpdate {
                pack_name,
                size: 260,
                crc: 0xDEAD_BEEF,
                hash0: None,
                hash1: None,
                bundles: vec![
                    BundleManifestUpdate { bundle_index: 0, offset: 0, size: 160, crc: 0xCAFE_BABE },
                    BundleManifestUpdate { bundle_index: 1, offset: 160, size: 100, crc: 0x1111_1111 },
                ],
            }],
        )
        .unwrap();

        assert_eq!(md5, md5_hex(&patched));
        assert_eq!(patched.len(), raw.len());
        let mf_after = YooManifest::parse(&patched).unwrap();
        assert_eq!(mf_after.packs[0].size, 260);
        assert_eq!(mf_after.packs[0].crc, 0xDEAD_BEEF);
        assert_eq!(mf_after.packs[0].hash0, 0xAA);
        assert_eq!(mf_after.bundles[0].size, 160);
        assert_eq!(mf_after.bundles[0].crc, 0xCAFE_BABE);
        assert_eq!(mf_after.bundles[1].offset, 160);
        assert_eq!(mf_after.bundles[1].size, 100);
    }

    #[test]
    fn parse_rejects_truncated_negative_and_oob_manifest_buffers_without_panic() {
        fn header_prefix() -> Vec<u8> {
            fn push_str(buf: &mut Vec<u8>, s: &str) {
                buf.extend_from_slice(&(s.len() as u16).to_le_bytes());
                buf.extend_from_slice(s.as_bytes());
            }
            let mut raw = Vec::new();
            raw.extend_from_slice(&MAGIC.to_le_bytes());
            push_str(&mut raw, "2.3.1");
            raw.extend_from_slice(&[0u8; 11]);
            push_str(&mut raw, "Builtin");
            push_str(&mut raw, "default_package");
            push_str(&mut raw, "1");
            push_str(&mut raw, "");
            raw
        }

        // Empty and truncated headers
        assert!(YooManifest::parse(&[]).is_err());
        assert!(YooManifest::parse(&MAGIC.to_le_bytes()).is_err());

        // Negative asset_count (-1 would cast to huge usize without guard)
        let mut neg_assets = header_prefix();
        neg_assets.extend_from_slice(&(-1i32).to_le_bytes());
        assert!(YooManifest::parse(&neg_assets).is_err());

        // Huge asset_count exceeding buffer (prevents OOM Vec::with_capacity)
        let mut huge_assets = header_prefix();
        huge_assets.extend_from_slice(&i32::MAX.to_le_bytes());
        assert!(YooManifest::parse(&huge_assets).is_err());

        // Negative bundle_count
        let mut neg_bundles = header_prefix();
        neg_bundles.extend_from_slice(&0i32.to_le_bytes()); // assets
        neg_bundles.extend_from_slice(&0i32.to_le_bytes()); // deps
        neg_bundles.extend_from_slice(&(-5i32).to_le_bytes()); // bundles
        assert!(YooManifest::parse(&neg_bundles).is_err());

        // Huge pack_count exceeding buffer
        let mut huge_packs = header_prefix();
        huge_packs.extend_from_slice(&0i32.to_le_bytes()); // assets
        huge_packs.extend_from_slice(&0i32.to_le_bytes()); // deps
        huge_packs.extend_from_slice(&0i32.to_le_bytes()); // bundles
        huge_packs.extend_from_slice(&0i32.to_le_bytes()); // ref_pool
        huge_packs.extend_from_slice(&0i32.to_le_bytes()); // hashes
        huge_packs.extend_from_slice(&1_000_000i32.to_le_bytes()); // packs
        assert!(YooManifest::parse(&huge_packs).is_err());

        // Unsafe package/pack names rejected by path helpers
        let dummy_dir = Path::new("dummy_data");
        assert!(YooManifest::find_latest_update_manifest_path(dummy_dir, r"..\escape").is_none());
        assert!(YooManifest::find_builtin_manifest_path(dummy_dir, r"C:\Windows\foo").is_none());
        assert!(YooManifest::resolve_pack_file_path(dummy_dir, "pkg", r"..\evil.r", true).is_none());
    }

    fn build_ooy0_header(package_name: &str, version: &str, note: &str) -> Vec<u8> {
        fn push_str(buf: &mut Vec<u8>, s: &str) {
            buf.extend_from_slice(&(s.len() as u16).to_le_bytes());
            buf.extend_from_slice(s.as_bytes());
        }
        let mut raw = Vec::new();
        raw.extend_from_slice(&MAGIC.to_le_bytes());
        push_str(&mut raw, "2.3.1");
        raw.extend_from_slice(&[0u8; 11]);
        push_str(&mut raw, "RawFileBuildPipeline");
        push_str(&mut raw, package_name);
        push_str(&mut raw, version);
        push_str(&mut raw, note);
        raw
    }

    #[test]
    fn read_manifest_header_only_parses_prefix_without_reading_body() {
        let ns = std::time::SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let tmp = std::env::temp_dir().join(format!("imugi_yoo_hdr_{ns}"));
        fs::create_dir_all(&tmp).unwrap();

        let mf_path = tmp.join("0release_default_package_3538223.bytes");
        let mut bytes = build_ooy0_header("default_package", "3538223", "2026/12/17 22:22:39");
        // Append large garbage body (would fail full YooManifest::parse, proving header-only read).
        bytes.extend(std::iter::repeat_n(0xFFu8, 64 * 1024));
        fs::write(&mf_path, &bytes).unwrap();

        let hdr = read_manifest_header_only(&mf_path).unwrap();
        assert_eq!(hdr.format, "2.3.1");
        assert_eq!(hdr.pipeline, "RawFileBuildPipeline");
        assert_eq!(hdr.package_name, "default_package");
        assert_eq!(hdr.version, "3538223");
        assert_eq!(hdr.note, "2026/12/17 22:22:39");

        let secs = parse_note_timestamp_secs(&hdr.note).unwrap();
        assert_eq!(format_unix_secs_iso8601(secs), "2026-12-17T22:22:39Z");

        // Leap year validation and invalid date rejection
        let leap = parse_note_timestamp_secs("2024/02/29 12:34:56").unwrap();
        assert_eq!(format_unix_secs_iso8601(leap), "2024-02-29T12:34:56Z");
        assert!(parse_note_timestamp_secs("2025/02/29 12:34:56").is_none());
        assert!(parse_note_timestamp_secs("").is_none());

        // Bad magic rejected cleanly
        let bad_path = tmp.join("bad.bytes");
        fs::write(&bad_path, b"NOPE1234").unwrap();
        assert!(read_manifest_header_only(&bad_path).is_err());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn find_highest_version_manifest_prefers_newer_7digit_over_older_8digit_by_note_timestamp() {
        let ns = std::time::SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let tmp = std::env::temp_dir().join(format!("imugi_yoo_rank_{ns}"));
        fs::create_dir_all(&tmp).unwrap();

        // Older 8-digit hotfix (35381908) vs newer 7-digit mainline build (3540000).
        // Write 3540000 first so even filesystem mtime favors 35381908; OOY0 note must still win.
        let newer_7digit = tmp.join("0release_raw_base_package_3540000.bytes");
        let older_8digit = tmp.join("0release_raw_base_package_35381908.bytes");
        fs::write(
            &newer_7digit,
            build_ooy0_header("raw_base_package", "3540000", "2026/12/18 10:00:00"),
        )
        .unwrap();
        fs::write(
            &older_8digit,
            build_ooy0_header("raw_base_package", "35381908", "2026/12/17 23:34:23"),
        )
        .unwrap();

        let best = find_highest_version_manifest(&tmp, "raw_base_package").unwrap();
        assert_eq!(best, newer_7digit);

        // When notes are empty and timestamps are absent, numeric fallback still works.
        let tmp_num = tmp.join("numeric_fallback");
        fs::create_dir_all(&tmp_num).unwrap();
        let a = tmp_num.join("0release_raw_base_package_35381908.bytes");
        let b = tmp_num.join("0release_raw_base_package_3540000.bytes");
        fs::write(&b, build_ooy0_header("raw_base_package", "3540000", "")).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(25));
        fs::write(&a, build_ooy0_header("raw_base_package", "35381908", "")).unwrap();
        let best_mtime = find_highest_version_manifest(&tmp_num, "raw_base_package").unwrap();
        assert_eq!(best_mtime, a);

        let _ = fs::remove_dir_all(&tmp);
    }
}
