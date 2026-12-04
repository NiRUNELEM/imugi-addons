use super::vstring_pool::VStringPool;
use std::fs;
use std::path::{Path, PathBuf};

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

    fn read_u16(&mut self) -> Result<u16, String> {
        let s = self
            .data
            .get(self.pos..self.pos + 2)
            .ok_or_else(|| "Unexpected EOF reading u16".to_string())?;
        self.pos += 2;
        Ok(u16::from_le_bytes(s.try_into().unwrap()))
    }

    fn read_u32(&mut self) -> Result<u32, String> {
        let s = self
            .data
            .get(self.pos..self.pos + 4)
            .ok_or_else(|| "Unexpected EOF reading u32".to_string())?;
        self.pos += 4;
        Ok(u32::from_le_bytes(s.try_into().unwrap()))
    }

    fn read_i32(&mut self) -> Result<i32, String> {
        Ok(self.read_u32()? as i32)
    }

    fn read_u64(&mut self) -> Result<u64, String> {
        let s = self
            .data
            .get(self.pos..self.pos + 8)
            .ok_or_else(|| "Unexpected EOF reading u64".to_string())?;
        self.pos += 8;
        Ok(u64::from_le_bytes(s.try_into().unwrap()))
    }

    fn read_i64(&mut self) -> Result<i64, String> {
        Ok(self.read_u64()? as i64)
    }

    fn read_str(&mut self) -> Result<String, String> {
        let len = self.read_u16()? as usize;
        let s = self
            .data
            .get(self.pos..self.pos + len)
            .ok_or_else(|| "Unexpected EOF reading string".to_string())?;
        self.pos += len;
        String::from_utf8(s.to_vec()).map_err(|e| format!("Invalid UTF-8 in manifest: {e}"))
    }

    fn skip(&mut self, n: usize) -> Result<(), String> {
        if self.pos + n > self.data.len() {
            return Err("Unexpected EOF skipping bytes".to_string());
        }
        self.pos += n;
        Ok(())
    }
}

impl YooManifest {
    pub fn parse_file(path: &Path) -> Result<Self, String> {
        let raw = fs::read(path).map_err(|e| format!("Failed to read {}: {e}", path.display()))?;
        Self::parse(&raw)
    }

    pub fn parse(raw: &[u8]) -> Result<Self, String> {
        let mut c = Cursor::new(raw);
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

        let asset_count = c.read_i32()? as usize;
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

        let dep_count = c.read_i32()? as usize;
        c.skip(dep_count * 4)?;

        let bundle_count = c.read_i32()? as usize;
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

        let ref_pool_count = c.read_i32()? as usize;
        c.skip(ref_pool_count * 4)?;

        let hash_count = c.read_i32()? as usize;
        c.skip(hash_count * 16)?;

        let pack_count = c.read_i32()? as usize;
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
        })
    }

    pub fn find_asset_by_path(
        &self,
        pool: &VStringPool,
        exact_path: &str,
    ) -> Option<(&YooBundleEntry, &YooPackEntry)> {
        for a in &self.assets {
            if let Some(path) = pool.get_string(a.path_key) {
                if path.eq_ignore_ascii_case(exact_path) {
                    let b = &self.bundles[a.bundle_index as usize];
                    let p = &self.packs[b.pack_id as usize];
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
                    let b = &self.bundles[a.bundle_index as usize];
                    let p = &self.packs[b.pack_id as usize];
                    results.push((matched.to_string(), b, p));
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
        let Some(pack) = self.packs.iter().find(|p| p.name.eq_ignore_ascii_case(file_name)) else {
            return Ok(vec![format!("Pack {file_name} not found in manifest")]);
        };
        let pack_idx = self
            .packs
            .iter()
            .position(|p| p.name.eq_ignore_ascii_case(file_name))
            .unwrap() as i32;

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
                if b.offset < 0 || b.size < 0 || (b.offset as u64).saturating_add(b.size as u64) > actual_size as u64 {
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
        let dir = data_dir.join(".res").join(package_name).join("ManifestFiles");
        find_highest_version_manifest(&dir, package_name)
    }

    pub fn find_builtin_manifest_path(data_dir: &Path, package_name: &str) -> Option<PathBuf> {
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
    let mut best_ver: Option<u64> = None;
    let mut best_path: Option<PathBuf> = None;

    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if let Some(rest) = name.strip_prefix(&prefix) {
            if let Some(ver_str) = rest.strip_suffix(".bytes") {
                if let Ok(ver) = ver_str.parse::<u64>() {
                    if best_ver.map_or(true, |b| ver > b) {
                        best_ver = Some(ver);
                        best_path = Some(path);
                    }
                }
            }
        }
    }
    best_path
}
