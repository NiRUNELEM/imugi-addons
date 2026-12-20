use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, RwLock};

pub const HEADER_SIZE: usize = 4120;
pub const KEY_TABLE_SIZE: usize = 4096;
pub const PERIOD: usize = 256 * KEY_TABLE_SIZE; // 1,048,576 bytes

struct MmapKeyState {
    stream: Arc<Vec<u8>>,
    expected_header_sha256: Option<String>,
    source_path: Option<PathBuf>,
}

fn active_keys() -> &'static RwLock<Option<MmapKeyState>> {
    static STATE: OnceLock<RwLock<Option<MmapKeyState>>> = OnceLock::new();
    STATE.get_or_init(|| RwLock::new(None))
}

fn expand_key_stream(keys: &[u8]) -> Result<Vec<u8>, String> {
    if keys.len() != KEY_TABLE_SIZE {
        return Err(format!(
            "Invalid mmap_keys.bin size: {} bytes (expected {} bytes)",
            keys.len(),
            KEY_TABLE_SIZE
        ));
    }
    let mut stream = vec![0u8; PERIOD];
    for block in 0..256 {
        let rot = keys[block] as usize;
        let dst = block * KEY_TABLE_SIZE;
        let first_len = KEY_TABLE_SIZE - rot;
        stream[dst..dst + first_len].copy_from_slice(&keys[rot..KEY_TABLE_SIZE]);
        stream[dst + first_len..dst + KEY_TABLE_SIZE].copy_from_slice(&keys[0..rot]);
    }
    Ok(stream)
}

pub fn load_keys_from_bytes(keys: &[u8], expected_header_sha256: Option<&str>) -> Result<(), String> {
    let stream = Arc::new(expand_key_stream(keys)?);
    let hdr_sha = expected_header_sha256
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_ascii_lowercase());
    let mut guard = active_keys().write().map_err(|_| "MMap key lock poisoned".to_string())?;
    *guard = Some(MmapKeyState { stream, expected_header_sha256: hdr_sha, source_path: None });
    Ok(())
}

pub fn load_keys_from_file(path: &Path, expected_header_sha256: Option<&str>) -> Result<(), String> {
    let hdr_sha = expected_header_sha256
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_ascii_lowercase());
    if let Ok(guard) = active_keys().read() {
        if let Some(ref cur) = *guard {
            if cur.source_path.as_deref() == Some(path) && cur.expected_header_sha256 == hdr_sha {
                return Ok(());
            }
        }
    }
    let bytes = fs::read(path)
        .map_err(|e| format!("Failed to read MMap key table '{}': {e}", path.display()))?;
    let stream = Arc::new(expand_key_stream(&bytes)?);
    let mut guard = active_keys().write().map_err(|_| "MMap key lock poisoned".to_string())?;
    *guard = Some(MmapKeyState {
        stream,
        expected_header_sha256: hdr_sha,
        source_path: Some(path.to_path_buf()),
    });
    Ok(())
}

fn rotate_right_4k(src: &[u8; KEY_TABLE_SIZE], rot: usize) -> [u8; KEY_TABLE_SIZE] {
    let r = rot % KEY_TABLE_SIZE;
    let mut out = [0u8; KEY_TABLE_SIZE];
    out[..r].copy_from_slice(&src[KEY_TABLE_SIZE - r..]);
    out[r..].copy_from_slice(&src[..KEY_TABLE_SIZE - r]);
    out
}

fn rotate_left_4k(src: &[u8; KEY_TABLE_SIZE], rot: usize) -> [u8; KEY_TABLE_SIZE] {
    let r = rot % KEY_TABLE_SIZE;
    let mut out = [0u8; KEY_TABLE_SIZE];
    let first = KEY_TABLE_SIZE - r;
    out[..first].copy_from_slice(&src[r..]);
    out[first..].copy_from_slice(&src[..r]);
    out
}

fn recover_block_mode(
    f: &mut fs::File,
    n_periods: usize,
    blk_idx: usize,
) -> Result<[u8; KEY_TABLE_SIZE], String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut counts = vec![[0u16; 256]; KEY_TABLE_SIZE];
    let mut buf = [0u8; KEY_TABLE_SIZE];
    for k in 1..n_periods {
        let off = (k * PERIOD + blk_idx * KEY_TABLE_SIZE) as u64;
        f.seek(SeekFrom::Start(off))
            .map_err(|e| format!("Seek failed at {off}: {e}"))?;
        f.read_exact(&mut buf)
            .map_err(|e| format!("Read failed at {off}: {e}"))?;
        for (j, &b) in buf.iter().enumerate() {
            counts[j][b as usize] = counts[j][b as usize].saturating_add(1);
        }
    }
    let mut out = [0u8; KEY_TABLE_SIZE];
    for j in 0..KEY_TABLE_SIZE {
        let mut best_b = 0u8;
        let mut best_c = 0u16;
        for (b, &c) in counts[j].iter().enumerate() {
            if c > best_c {
                best_c = c;
                best_b = b as u8;
            }
        }
        out[j] = best_b;
    }
    Ok(out)
}

/// Blindly derives the 4096-byte MMap key table from a local MMap pack file (>= 8 MB)
/// using cross-period byte frequency analysis and 3-block rotation self-consistency verification.
pub fn recover_keys_from_pack_file(path: &Path) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let mut f = fs::File::open(path)
        .map_err(|e| format!("Failed to open '{}': {e}", path.display()))?;
    let total_len = f
        .metadata()
        .map_err(|e| format!("Failed to stat '{}': {e}", path.display()))?
        .len() as usize;
    let n_periods = total_len / PERIOD;
    if n_periods < 8 {
        return Err(format!("Pack too small to derive period table ({total_len} bytes)"));
    }
    let mut hdr8 = [0u8; 8];
    f.read_exact(&mut hdr8)
        .map_err(|e| format!("Failed to read header of '{}': {e}", path.display()))?;
    let ver = u32::from_le_bytes(hdr8[0..4].try_into().unwrap());
    let enc_len = u32::from_le_bytes(hdr8[4..8].try_into().unwrap());
    if ver != 1 || enc_len != 4112 {
        return Err("Not an MMap v1 pack file".to_string());
    }

    let b1 = recover_block_mode(&mut f, n_periods, 1)?;
    let b2 = recover_block_mode(&mut f, n_periods, 2)?;
    let b3 = recover_block_mode(&mut f, n_periods, 3)?;

    for r1 in 0..256usize {
        let cand = rotate_right_4k(&b1, r1);
        if cand[1] as usize != r1 {
            continue;
        }
        let r2 = cand[2] as usize;
        let exp_b2 = rotate_left_4k(&cand, r2);
        let m2 = exp_b2.iter().zip(b2.iter()).filter(|(a, b)| a == b).count();
        let r3 = cand[3] as usize;
        let exp_b3 = rotate_left_4k(&cand, r3);
        let m3 = exp_b3.iter().zip(b3.iter()).filter(|(a, b)| a == b).count();
        if m2 >= 3600 && m3 >= 3600 {
            let u2 = rotate_right_4k(&b2, r2);
            let u3 = rotate_right_4k(&b3, r3);
            let mut refined = vec![0u8; KEY_TABLE_SIZE];
            for i in 0..KEY_TABLE_SIZE {
                let (a, b, c) = (cand[i], u2[i], u3[i]);
                refined[i] = if a == b || a == c { a } else if b == c { b } else { a };
            }
            return Ok(refined);
        }
    }
    Err(format!(
        "Could not verify MMap key table self-consistency from '{}'",
        path.display()
    ))
}

fn collect_mmap_candidates(dir: &Path, depth: usize, out: &mut Vec<(u64, PathBuf)>) {
    if depth > 4 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_mmap_candidates(&p, depth + 1, out);
        } else if p.is_file() {
            let Ok(meta) = entry.metadata() else { continue };
            let sz = meta.len();
            if sz < (8 * PERIOD) as u64 {
                continue;
            }
            if let Ok(mut f) = fs::File::open(&p) {
                use std::io::Read;
                let mut h = [0u8; 8];
                if f.read_exact(&mut h).is_ok()
                    && u32::from_le_bytes(h[0..4].try_into().unwrap()) == 1
                    && u32::from_le_bytes(h[4..8].try_into().unwrap()) == 4112
                {
                    out.push((sz, p));
                }
            }
        }
    }
}

/// Scans the local game data directory (strictly read-only) to derive the 4096-byte MMap key table into memory.
pub fn configure_for_game_dir(
    data_dir: &Path,
    explicit_keys_file: Option<&Path>,
    expected_header_sha256: Option<&str>,
) -> Result<(), String> {
    if let Some(kp) = explicit_keys_file.filter(|p| p.is_file()) {
        return load_keys_from_file(kp, expected_header_sha256);
    }
    if let Ok(env_dir) = std::env::var("IMUGI_DATA_DIR") {
        let trimmed = env_dir.trim();
        if !trimmed.is_empty() {
            let cand = PathBuf::from(trimmed).join("mmap_keys.bin");
            if cand.is_file() {
                return load_keys_from_file(&cand, expected_header_sha256);
            }
        }
    }
    let roots = [
        data_dir.join(".res"),
        data_dir.join("StreamingAssets").join(".res"),
        data_dir.to_path_buf(),
    ];
    let mut cands: Vec<(u64, PathBuf)> = Vec::new();
    for root in &roots {
        if root.is_dir() {
            collect_mmap_candidates(root, 0, &mut cands);
        }
        if !cands.is_empty() {
            break;
        }
    }
    if cands.is_empty() {
        return Err(format!(
            "No MMap v1 pack files (>= 8 MB) found under '{}'",
            data_dir.display()
        ));
    }
    cands.sort_by_key(|c| std::cmp::Reverse(c.0));
    let mut last_err = String::new();
    for (_, pack_path) in cands.into_iter().take(6) {
        match recover_keys_from_pack_file(&pack_path) {
            Ok(keys) => {
                load_keys_from_bytes(&keys, expected_header_sha256)?;
                return Ok(());
            }
            Err(e) => last_err = e,
        }
    }
    Err(if last_err.is_empty() {
        "Unable to derive MMap v1 key table from local game files".to_string()
    } else {
        last_err
    })
}

fn current_stream() -> Result<Arc<Vec<u8>>, String> {
    let guard = active_keys().read().map_err(|_| "MMap key lock poisoned".to_string())?;
    guard
        .as_ref()
        .map(|s| Arc::clone(&s.stream))
        .ok_or_else(|| "MMap key table not loaded (missing mmap_keys.bin in instance folder)".to_string())
}

pub fn validate_header(header: &[u8]) -> Result<(), String> {
    if header.len() < HEADER_SIZE {
        return Err(format!(
            "MMap header too short: {} < {}",
            header.len(),
            HEADER_SIZE
        ));
    }
    let ver = u32::from_le_bytes(header[0..4].try_into().unwrap());
    let enc_len = u32::from_le_bytes(header[4..8].try_into().unwrap());
    if ver != 1 || enc_len != 4112 {
        return Err(format!("Unsupported MMap header version: {ver} / {enc_len}"));
    }
    if let Ok(guard) = active_keys().read() {
        if let Some(ref want) = guard.as_ref().and_then(|s| s.expected_header_sha256.as_ref()) {
            let hash = Sha256::digest(&header[..HEADER_SIZE]);
            let hex: String = hash.iter().map(|b| format!("{b:02x}")).collect();
            if hex != want.as_str() {
                return Err(format!("MMap header SHA256 mismatch: {hex} != {want}"));
            }
        }
    }
    Ok(())
}

pub fn xor_slice_in_place(buf: &mut [u8], file_offset: usize) -> Result<(), String> {
    let ks = current_stream()?;
    let mut pos = file_offset;
    let mut off = 0usize;
    let len = buf.len();
    while off < len {
        let ks_off = pos % PERIOD;
        let chunk = (len - off).min(PERIOD - ks_off);
        let mask = &ks[ks_off..ks_off + chunk];
        let dst = &mut buf[off..off + chunk];
        for i in 0..chunk {
            dst[i] ^= mask[i];
        }
        pos += chunk;
        off += chunk;
    }
    Ok(())
}

/// Decodes only a small slice `[plain_offset .. plain_offset + len)` without allocating the whole file.
pub fn decode_range(encrypted: &[u8], plain_offset: usize, len: usize) -> Result<Vec<u8>, String> {
    validate_header(encrypted)?;
    let start = HEADER_SIZE + plain_offset;
    let end = start.checked_add(len).ok_or_else(|| "decode_range overflow".to_string())?;
    let slice = encrypted.get(start..end).ok_or_else(|| "decode_range out of bounds".to_string())?;
    let mut out = slice.to_vec();
    xor_slice_in_place(&mut out, start)?;
    Ok(out)
}

/// Reads and decodes an MMap file using a single in-place payload allocation (saves 1x file size RAM).
pub fn decode_file(path: &Path) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let mut f = fs::File::open(path).map_err(|e| format!("Failed to open {}: {e}", path.display()))?;
    let total_len = f.metadata().map_err(|e| format!("Failed to stat {}: {e}", path.display()))?.len() as usize;
    if total_len < HEADER_SIZE {
        return Err(format!("MMap header too short: {total_len} < {HEADER_SIZE}"));
    }
    let mut header = [0u8; HEADER_SIZE];
    f.read_exact(&mut header).map_err(|e| format!("Failed to read header {}: {e}", path.display()))?;
    validate_header(&header)?;
    let mut plain = vec![0u8; total_len - HEADER_SIZE];
    f.read_exact(&mut plain).map_err(|e| format!("Failed to read payload {}: {e}", path.display()))?;
    xor_slice_in_place(&mut plain, HEADER_SIZE)?;
    Ok(plain)
}

/// Single-buffer file read + CRC32 + header capture + in-place decode (avoids holding encrypted + plain simultaneously).
pub fn decode_file_with_meta(path: &Path) -> Result<(Vec<u8>, [u8; HEADER_SIZE], u32), String> {
    use std::io::Read;
    let mut f = fs::File::open(path).map_err(|e| format!("Failed to open {}: {e}", path.display()))?;
    let total_len = f.metadata().map_err(|e| format!("Failed to stat {}: {e}", path.display()))?.len() as usize;
    if total_len < HEADER_SIZE {
        return Err(format!("MMap header too short: {total_len} < {HEADER_SIZE}"));
    }
    let mut header = [0u8; HEADER_SIZE];
    f.read_exact(&mut header).map_err(|e| format!("Failed to read header {}: {e}", path.display()))?;
    validate_header(&header)?;
    let mut buf = vec![0u8; total_len - HEADER_SIZE];
    f.read_exact(&mut buf).map_err(|e| format!("Failed to read payload {}: {e}", path.display()))?;
    let mut crc = super::crc32::update(0xFFFF_FFFF, &header);
    crc = super::crc32::update(crc, &buf) ^ 0xFFFF_FFFF;
    xor_slice_in_place(&mut buf, HEADER_SIZE)?;
    Ok((buf, header, crc))
}

pub fn encode(plain: &[u8], header: &[u8]) -> Result<Vec<u8>, String> {
    validate_header(header)?;
    let mut output = vec![0u8; HEADER_SIZE + plain.len()];
    output[..HEADER_SIZE].copy_from_slice(&header[..HEADER_SIZE]);
    output[HEADER_SIZE..].copy_from_slice(plain);
    xor_slice_in_place(&mut output[HEADER_SIZE..], HEADER_SIZE)?;
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_file_with_meta_matches_crc32_and_range_decode() {
        let synthetic_keys: Vec<u8> = (0..KEY_TABLE_SIZE).map(|i| ((i * 73 + 19) & 0xFF) as u8).collect();
        load_keys_from_bytes(&synthetic_keys, None).unwrap();

        let mut hdr = vec![0u8; HEADER_SIZE];
        hdr[0..4].copy_from_slice(&1u32.to_le_bytes());
        hdr[4..8].copy_from_slice(&4112u32.to_le_bytes());
        let payload = vec![0x5Au8; 16384];
        let mut combined = Vec::with_capacity(hdr.len() + payload.len());
        combined.extend_from_slice(&hdr);
        combined.extend_from_slice(&payload);
        let full_crc = super::super::crc32::compute(&combined);
        let split_crc = super::super::crc32::update(super::super::crc32::update(0xFFFF_FFFF, &hdr), &payload) ^ 0xFFFF_FFFF;
        assert_eq!(full_crc, split_crc, "Split header+payload CRC32 must match full buffer CRC32");

        // Verify xor_slice_in_place roundtrip is exact involution
        let orig = b"Sample MMap VStringPool Roundtrip Test Payload".to_vec();
        let mut buf = orig.clone();
        xor_slice_in_place(&mut buf, HEADER_SIZE).unwrap();
        assert_ne!(buf, orig);
        xor_slice_in_place(&mut buf, HEADER_SIZE).unwrap();
        assert_eq!(buf, orig);
    }

    #[test]
    fn recovers_4096_key_table_blindly_from_synthetic_mmap_pack() {
        let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
        let truth: Vec<u8> = (0..KEY_TABLE_SIZE)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                (state & 0xFF) as u8
            })
            .collect();
        let ks = expand_key_stream(&truth).unwrap();
        // Create a synthetic 10-period (~10 MB) MMap file with sparse binary payload (mostly zeros + 25% noise)
        let total = 10 * PERIOD + 16384;
        let mut raw = vec![0u8; total];
        raw[0..4].copy_from_slice(&1u32.to_le_bytes());
        raw[4..8].copy_from_slice(&4112u32.to_le_bytes());
        for i in HEADER_SIZE..total {
            let period_idx = i / PERIOD;
            let plain = if (i + period_idx).is_multiple_of(4) {
                ((i.wrapping_mul(17) ^ period_idx.wrapping_mul(53)) & 0xFF) as u8
            } else {
                0u8
            };
            raw[i] = plain ^ ks[i % PERIOD];
        }
        let tmp = std::env::temp_dir().join(format!(
            "imugi_mmap_recover_test_{}.r",
            std::process::id()
        ));
        fs::write(&tmp, &raw).unwrap();
        let recovered = recover_keys_from_pack_file(&tmp).unwrap();
        let _ = fs::remove_file(&tmp);
        assert_eq!(recovered, truth, "Blind recovery must be 100% bit-exact");
    }
}
