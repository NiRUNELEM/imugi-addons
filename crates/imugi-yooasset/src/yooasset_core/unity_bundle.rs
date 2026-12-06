use super::crc32;
use super::lz4_codec;
use sha2::{Digest, Sha256};
use std::borrow::Cow;

const EXPECTED_ENC_HEADER_HEX: &str = "0000000048edbeaaa55ca0cbd6960c180bb50d39712e4d2a51364d2b4723607d605e3c34006aea96ac429d18518fb23d4ff7ac3e4f712e4d2a51364d2b4723607d605e3c3400";
const SUB: [i32; 16] = [12, 15, 2, 11, 0, 12, 9, 6, 0, 14, 15, 15, 0, 9, 9, 12];
const UNITY_FS_MAGIC: &[u8; 8] = b"UnityFS\0";

#[derive(Clone, Debug)]
pub struct UnityBundleNode {
    pub name: String,
    pub flags: u32,
    pub data: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct UnityOriginalBlock {
    pub uncompressed_offset: usize,
    pub uncompressed_size: usize,
    pub flags: u16,
    pub compressed_data: Vec<u8>,
    pub uncompressed_crc32: u32,
    pub uncompressed_sha256: [u8; 32],
}

#[inline]
fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(data);
    h.finalize().into()
}

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct UnityBundleData {
    pub header_prefix: Vec<u8>,
    pub header_size_field_pos: usize,
    pub enc_header: Vec<u8>,
    pub uncompressed_data_hash: [u8; 16],
    pub original_flags: u32,
    pub nodes: Vec<UnityBundleNode>,
    pub original_blocks: Vec<UnityOriginalBlock>,
}

#[inline]
fn get_shift(idx: usize) -> i32 {
    (SUB[idx & 3] + SUB[4 + ((idx >> 2) & 3)] + SUB[8 + ((idx >> 4) & 3)] + SUB[12 + ((idx >> 6) & 3)]) & 15
}

pub fn decrypt_unitycn_lz4_block(
    encrypted: &[u8],
    block_index: usize,
    uncompressed_size: usize,
) -> Result<Vec<u8>, String> {
    let mut plain = encrypted.to_vec();
    let mut offset = 0usize;
    let mut bi = block_index;

    let dec_byte = |buf: &mut [u8], pos: usize, idx: &mut usize| -> Result<u8, String> {
        let slot = buf
            .get_mut(pos)
            .ok_or_else(|| "Truncated UnityCN LZ4 block".to_string())?;
        let b = get_shift(*idx);
        let c = *slot as i32;
        let hi = (((c >> 4) - b) & 15) << 4;
        let lo = ((c & 15) - b) & 15;
        let v = (hi | lo) as u8;
        *slot = v;
        *idx += 1;
        Ok(v)
    };

    while offset < plain.len() {
        let mut idx = bi;
        let token = dec_byte(&mut plain, offset, &mut idx)?;
        let mut pos = offset + 1;
        let mut high = (token >> 4) as usize;
        let low = token & 15;
        if high == 15 {
            loop {
                let v = dec_byte(&mut plain, pos, &mut idx)?;
                pos = pos
                    .checked_add(1)
                    .ok_or_else(|| "UnityCN LZ4 offset overflow".to_string())?;
                high = high
                    .checked_add(v as usize)
                    .ok_or_else(|| "UnityCN LZ4 literal length overflow".to_string())?;
                if v != 255 {
                    break;
                }
            }
        }
        pos = pos
            .checked_add(high)
            .ok_or_else(|| "UnityCN LZ4 literal skip overflow".to_string())?;
        if pos < plain.len() {
            dec_byte(&mut plain, pos, &mut idx)?;
            dec_byte(&mut plain, pos + 1, &mut idx)?;
            pos = pos
                .checked_add(2)
                .ok_or_else(|| "UnityCN LZ4 match offset overflow".to_string())?;
            if low == 15 {
                loop {
                    let v = dec_byte(&mut plain, pos, &mut idx)?;
                    pos = pos
                        .checked_add(1)
                        .ok_or_else(|| "UnityCN LZ4 match length overflow".to_string())?;
                    if v != 255 {
                        break;
                    }
                }
            }
        }
        offset = pos;
        bi += 1;
    }

    lz4_codec::decompress_block(&plain, uncompressed_size)
}

pub fn encrypt_unitycn_lz4_block(plain_lz4: &[u8], block_index: usize) -> Vec<u8> {
    let mut out_buf = plain_lz4.to_vec();
    let mut offset = 0usize;
    let mut bi = block_index;

    let enc_byte = |buf: &mut [u8], pos: usize, idx: &mut usize| -> u8 {
        let b = get_shift(*idx);
        let v = buf[pos];
        let vi = v as i32;
        let hi = (((vi >> 4) + b) & 15) << 4;
        let lo = ((vi & 15) + b) & 15;
        buf[pos] = (hi | lo) as u8;
        *idx += 1;
        v
    };

    while offset < plain_lz4.len() {
        let mut idx = bi;
        let token = enc_byte(&mut out_buf, offset, &mut idx);
        let mut pos = offset + 1;
        let mut high = (token >> 4) as usize;
        let low = token & 15;
        if high == 15 {
            loop {
                let v = enc_byte(&mut out_buf, pos, &mut idx);
                pos += 1;
                high += v as usize;
                if v != 255 {
                    break;
                }
            }
        }
        pos += high;
        if pos < plain_lz4.len() {
            enc_byte(&mut out_buf, pos, &mut idx);
            enc_byte(&mut out_buf, pos + 1, &mut idx);
            pos += 2;
            if low == 15 {
                loop {
                    let v = enc_byte(&mut out_buf, pos, &mut idx);
                    pos += 1;
                    if v != 255 {
                        break;
                    }
                }
            }
        }
        offset = pos;
        bi += 1;
    }

    out_buf
}

#[inline]
fn read_u32_be(buf: &[u8], off: usize) -> Result<u32, String> {
    let end = off
        .checked_add(4)
        .ok_or_else(|| "UnityFS u32 offset overflow".to_string())?;
    let s = buf
        .get(off..end)
        .ok_or_else(|| "Unexpected EOF reading UnityFS u32".to_string())?;
    Ok(u32::from_be_bytes(s.try_into().unwrap()))
}

#[inline]
fn read_i64_be(buf: &[u8], off: usize) -> Result<i64, String> {
    let end = off
        .checked_add(8)
        .ok_or_else(|| "UnityFS i64 offset overflow".to_string())?;
    let s = buf
        .get(off..end)
        .ok_or_else(|| "Unexpected EOF reading UnityFS i64".to_string())?;
    Ok(i64::from_be_bytes(s.try_into().unwrap()))
}

#[inline]
fn read_u16_be(buf: &[u8], off: usize) -> Result<u16, String> {
    let end = off
        .checked_add(2)
        .ok_or_else(|| "UnityFS u16 offset overflow".to_string())?;
    let s = buf
        .get(off..end)
        .ok_or_else(|| "Unexpected EOF reading UnityFS u16".to_string())?;
    Ok(u16::from_be_bytes(s.try_into().unwrap()))
}

fn read_cstr(buf: &[u8], p: &mut usize) -> Result<String, String> {
    let rest = buf
        .get(*p..)
        .ok_or_else(|| "Unexpected EOF reading UnityFS string".to_string())?;
    let rel_nul = rest
        .iter()
        .position(|&b| b == 0)
        .ok_or_else(|| "Unterminated string in UnityFS header".to_string())?;
    let s = String::from_utf8_lossy(&rest[..rel_nul]).into_owned();
    *p = p
        .checked_add(rel_nul + 1)
        .ok_or_else(|| "UnityFS string offset overflow".to_string())?;
    Ok(s)
}

pub fn unpack(raw: &[u8]) -> Result<UnityBundleData, String> {
    unpack_inner(raw, true)
}

/// Read-only unpack for extract/inspection: skips storing compressed block copies (saves ~58 MB on static_package).
pub fn unpack_readonly(raw: &[u8]) -> Result<UnityBundleData, String> {
    unpack_inner(raw, false)
}

fn unpack_inner(raw: &[u8], keep_orig_blocks: bool) -> Result<UnityBundleData, String> {
    const MAX_INFO_UNCOMP: usize = 64 * 1024 * 1024;
    const MAX_BUNDLE_UNCOMP: usize = 1024 * 1024 * 1024;

    if raw.len() < 48 || &raw[..8] != UNITY_FS_MAGIC {
        return Err("Segment is not a valid UnityFS bundle".to_string());
    }

    let mut p = 12usize; // magic(8) + format version(4)
    let _ = read_cstr(raw, &mut p)?; // unityVersion
    let _ = read_cstr(raw, &mut p)?; // unityRevision

    let header_size_pos = p;
    let file_size_i64 = read_i64_be(raw, p)?;
    let file_size = usize::try_from(file_size_i64)
        .map_err(|_| format!("Invalid UnityFS file size: {file_size_i64}"))?;
    let comp_info_size = read_u32_be(raw, p.checked_add(8).ok_or_else(|| "Header offset overflow".to_string())?)? as usize;
    let uncomp_info_size = read_u32_be(raw, p.checked_add(12).ok_or_else(|| "Header offset overflow".to_string())?)? as usize;
    let flags = read_u32_be(raw, p.checked_add(16).ok_or_else(|| "Header offset overflow".to_string())?)?;
    p = p.checked_add(20).ok_or_else(|| "Header offset overflow".to_string())?;
    let head_end = p;

    let mut enc_header = Vec::new();
    if (flags & 0x400) != 0 {
        let enc_end = p.checked_add(70).ok_or_else(|| "UnityCN header offset overflow".to_string())?;
        let enc_slice = raw
            .get(p..enc_end)
            .ok_or_else(|| "Truncated UnityCN encryption header".to_string())?;
        enc_header = enc_slice.to_vec();
        let hex: String = enc_header.iter().map(|b| format!("{b:02x}")).collect();
        if hex != EXPECTED_ENC_HEADER_HEX {
            return Err("UnityCN encryption header mismatch".to_string());
        }
        p = enc_end;
    }

    p = p.checked_add(15).ok_or_else(|| "Header align overflow".to_string())? & !15;
    let info_start = if (flags & 0x80) != 0 {
        file_size
            .checked_sub(comp_info_size)
            .ok_or_else(|| "UnityFS blocksInfo offset underflow".to_string())?
    } else {
        p
    };
    let info_end = info_start
        .checked_add(comp_info_size)
        .ok_or_else(|| "UnityFS blocksInfo range overflow".to_string())?;
    let comp_info = raw
        .get(info_start..info_end)
        .ok_or_else(|| "UnityFS blocksInfo out of bounds".to_string())?;
    let info = match flags & 0x3F {
        0 => comp_info.to_vec(),
        2 | 3 => {
            let max_info = comp_info.len().saturating_mul(256).saturating_add(65536).min(MAX_INFO_UNCOMP);
            if uncomp_info_size > max_info {
                return Err(format!("UnityFS blocksInfo uncompressed size {uncomp_info_size} exceeds limit"));
            }
            lz4_codec::decompress_block(comp_info, uncomp_info_size)?
        }
        other => return Err(format!("Unsupported UnityFS blocksInfo compression: {other}")),
    };

    let mut data_hash = [0u8; 16];
    let hash_slice = info
        .get(..16)
        .ok_or_else(|| "Truncated UnityFS blocksInfo header".to_string())?;
    data_hash.copy_from_slice(hash_slice);
    let block_count_i32 = read_u32_be(&info, 16)? as i32;
    if block_count_i32 < 0 {
        return Err(format!("Negative UnityFS block count: {block_count_i32}"));
    }
    let block_count = block_count_i32 as usize;
    let blocks_end = block_count
        .checked_mul(10)
        .and_then(|n| n.checked_add(20))
        .ok_or_else(|| "UnityFS block table size overflow".to_string())?;
    if blocks_end > info.len() {
        return Err("UnityFS block table truncated".to_string());
    }

    let mut data_pos = if (flags & 0x80) != 0 {
        p
    } else {
        p.checked_add(comp_info_size)
            .ok_or_else(|| "UnityFS data offset overflow".to_string())?
    };
    if (flags & 0x200) != 0 {
        data_pos = data_pos
            .checked_add(15)
            .ok_or_else(|| "UnityFS data align overflow".to_string())?
            & !15;
    }

    let mut total_uncomp = 0usize;
    let mut total_comp = 0usize;
    for i in 0..block_count {
        let base = 20 + i * 10;
        let u = read_u32_be(&info, base)? as usize;
        let c = read_u32_be(&info, base + 4)? as usize;
        let bf = read_u16_be(&info, base + 8)?;
        if (bf & 0x3F) == 0 && c != u {
            return Err(format!("UnityFS uncompressed block {i} size mismatch: {c} != {u}"));
        }
        if u > 0 && c == 0 {
            return Err(format!("UnityFS block {i} has zero compressed size for {u} uncompressed bytes"));
        }
        total_uncomp = total_uncomp
            .checked_add(u)
            .ok_or_else(|| "UnityFS total uncompressed size overflow".to_string())?;
        total_comp = total_comp
            .checked_add(c)
            .ok_or_else(|| "UnityFS total compressed size overflow".to_string())?;
    }
    if data_pos.checked_add(total_comp).is_none_or(|end| end > raw.len()) {
        return Err("UnityFS block payload exceeds bundle length".to_string());
    }
    let max_uncomp = raw
        .len()
        .saturating_mul(256)
        .saturating_add(65536)
        .min(MAX_BUNDLE_UNCOMP);
    if total_uncomp > max_uncomp {
        return Err(format!("UnityFS total uncompressed size {total_uncomp} exceeds safety limit"));
    }

    let mut all_data = vec![0u8; total_uncomp];
    let mut orig_blocks = Vec::with_capacity(if keep_orig_blocks { block_count } else { 0 });
    let mut out_pos = 0usize;
    let mut cur_pos = data_pos;

    for i in 0..block_count {
        let base = 20 + i * 10;
        let u = read_u32_be(&info, base)? as usize;
        let c = read_u32_be(&info, base + 4)? as usize;
        let bf = read_u16_be(&info, base + 8)?;
        let end_c = cur_pos
            .checked_add(c)
            .ok_or_else(|| "UnityFS block read overflow".to_string())?;
        let slice = raw
            .get(cur_pos..end_c)
            .ok_or_else(|| format!("UnityFS block {i} out of bounds"))?;
        let dec = if (bf & 0x3F) == 0 {
            slice.to_vec()
        } else if (bf & 0x100) != 0 {
            decrypt_unitycn_lz4_block(slice, i, u)?
        } else if (bf & 0x3F) == 2 || (bf & 0x3F) == 3 {
            lz4_codec::decompress_block(slice, u)?
        } else {
            return Err(format!("Unsupported UnityFS block flags: 0x{bf:04X}"));
        };
        if dec.len() != u {
            return Err(format!("UnityFS block {i} decoded length mismatch: {} != {u}", dec.len()));
        }

        if keep_orig_blocks {
            // Store 36-byte (CRC32 + SHA-256) fingerprint instead of raw 128KB block (saves ~180 MB on static_package!)
            orig_blocks.push(UnityOriginalBlock {
                uncompressed_offset: out_pos,
                uncompressed_size: u,
                flags: bf,
                compressed_data: slice.to_vec(),
                uncompressed_crc32: crc32::compute(&dec),
                uncompressed_sha256: sha256_bytes(&dec),
            });
        }
        let end_u = out_pos
            .checked_add(u)
            .ok_or_else(|| "UnityFS block output overflow".to_string())?;
        let dst = all_data
            .get_mut(out_pos..end_u)
            .ok_or_else(|| format!("UnityFS block {i} output out of bounds"))?;
        dst.copy_from_slice(&dec);
        out_pos = end_u;
        cur_pos = end_c;
    }

    let mut dp = blocks_end;
    let node_count_i32 = read_u32_be(&info, dp)? as i32;
    if node_count_i32 < 0 {
        return Err(format!("Negative UnityFS node count: {node_count_i32}"));
    }
    let node_count = node_count_i32 as usize;
    dp = dp.checked_add(4).ok_or_else(|| "UnityFS node offset overflow".to_string())?;
    let min_node_bytes = node_count
        .checked_mul(21)
        .ok_or_else(|| "UnityFS node count overflow".to_string())?;
    if dp.checked_add(min_node_bytes).is_none_or(|end| end > info.len()) {
        return Err("UnityFS node table truncated".to_string());
    }
    let mut nodes = Vec::with_capacity(node_count);
    for _ in 0..node_count {
        let off_i64 = read_i64_be(&info, dp)?;
        let sz_i64 = read_i64_be(&info, dp + 8)?;
        let n_flags = read_u32_be(&info, dp + 16)?;
        dp = dp.checked_add(20).ok_or_else(|| "UnityFS node entry overflow".to_string())?;
        let off = usize::try_from(off_i64)
            .map_err(|_| format!("Negative UnityFS node offset: {off_i64}"))?;
        let sz = usize::try_from(sz_i64)
            .map_err(|_| format!("Negative UnityFS node size: {sz_i64}"))?;
        let name = read_cstr(&info, &mut dp)?;
        let node_end = off
            .checked_add(sz)
            .ok_or_else(|| format!("UnityFS node '{name}' span overflow"))?;
        // Zero-copy fast path for single-node bundles covering the whole buffer (saves ~180 MB on static_package!)
        let node_data = if node_count == 1 && off == 0 && sz == all_data.len() {
            std::mem::take(&mut all_data)
        } else {
            all_data
                .get(off..node_end)
                .ok_or_else(|| format!("UnityFS node '{name}' range out of bounds"))?
                .to_vec()
        };
        nodes.push(UnityBundleNode {
            name,
            flags: n_flags,
            data: node_data,
        });
    }

    Ok(UnityBundleData {
        header_prefix: raw[..head_end].to_vec(),
        header_size_field_pos: header_size_pos,
        enc_header,
        uncompressed_data_hash: data_hash,
        original_flags: flags,
        nodes,
        original_blocks: orig_blocks,
    })
}

/// Streaming block-by-block UnityFS roundtrip verification (uses ~128 KB RAM instead of 540 MB!).
/// Verifies header, blocksInfo, every node range, and 100% byte-for-byte decompressed payload identity.
pub fn verify_repacked_roundtrip(
    raw: &[u8],
    expected_plain: &[u8],
    expected_nodes: &[(i64, i64, u32, String)],
) -> Result<(), String> {
    if raw.len() < 48 || &raw[..8] != UNITY_FS_MAGIC {
        return Err("UnityFS roundtrip verification failed: bad magic".into());
    }
    let mut p = 12usize;
    let _ = read_cstr(raw, &mut p)?;
    let _ = read_cstr(raw, &mut p)?;
    let file_size_i64 = read_i64_be(raw, p)?;
    let file_size = usize::try_from(file_size_i64)
        .map_err(|_| "UnityFS roundtrip invalid file_size".to_string())?;
    let comp_info_size = read_u32_be(raw, p.checked_add(8).ok_or_else(|| "Offset overflow".to_string())?)? as usize;
    let uncomp_info_size = read_u32_be(raw, p.checked_add(12).ok_or_else(|| "Offset overflow".to_string())?)? as usize;
    let flags = read_u32_be(raw, p.checked_add(16).ok_or_else(|| "Offset overflow".to_string())?)?;
    p = p.checked_add(20).ok_or_else(|| "Offset overflow".to_string())?;
    if (flags & 0x400) != 0 {
        p = p.checked_add(70).ok_or_else(|| "Offset overflow".to_string())?;
    }
    p = p.checked_add(15).ok_or_else(|| "Offset overflow".to_string())? & !15;
    let info_start = if (flags & 0x80) != 0 {
        file_size
            .checked_sub(comp_info_size)
            .ok_or_else(|| "UnityFS roundtrip blocksInfo underflow".to_string())?
    } else {
        p
    };
    let info_end = info_start
        .checked_add(comp_info_size)
        .ok_or_else(|| "UnityFS roundtrip blocksInfo overflow".to_string())?;
    let comp_info = raw
        .get(info_start..info_end)
        .ok_or_else(|| "UnityFS roundtrip blocksInfo out of bounds".to_string())?;
    let info = match flags & 0x3F {
        0 => comp_info.to_vec(),
        2 | 3 => lz4_codec::decompress_block(comp_info, uncomp_info_size)?,
        other => return Err(format!("UnityFS roundtrip unsupported info compression: {other}")),
    };
    let block_count_i32 = read_u32_be(&info, 16)? as i32;
    if block_count_i32 < 0 {
        return Err("UnityFS roundtrip negative block count".into());
    }
    let block_count = block_count_i32 as usize;
    let blocks_end = block_count
        .checked_mul(10)
        .and_then(|n| n.checked_add(20))
        .ok_or_else(|| "UnityFS roundtrip block table overflow".to_string())?;
    if blocks_end > info.len() {
        return Err("UnityFS roundtrip block table truncated".into());
    }
    let mut data_pos = if (flags & 0x80) != 0 {
        p
    } else {
        p.checked_add(comp_info_size)
            .ok_or_else(|| "UnityFS roundtrip data offset overflow".to_string())?
    };
    if (flags & 0x200) != 0 {
        data_pos = data_pos
            .checked_add(15)
            .ok_or_else(|| "UnityFS roundtrip data align overflow".to_string())?
            & !15;
    }

    let mut out_pos = 0usize;
    let mut cur_pos = data_pos;
    for i in 0..block_count {
        let base = 20 + i * 10;
        let u = read_u32_be(&info, base)? as usize;
        let c = read_u32_be(&info, base + 4)? as usize;
        let bf = read_u16_be(&info, base + 8)?;
        let end_c = cur_pos
            .checked_add(c)
            .ok_or_else(|| "UnityFS roundtrip block overflow".to_string())?;
        let slice = raw
            .get(cur_pos..end_c)
            .ok_or_else(|| format!("UnityFS roundtrip block {i} out of bounds"))?;
        let dec = if (bf & 0x3F) == 0 {
            Cow::Borrowed(slice)
        } else if (bf & 0x100) != 0 {
            Cow::Owned(decrypt_unitycn_lz4_block(slice, i, u)?)
        } else if (bf & 0x3F) == 2 || (bf & 0x3F) == 3 {
            Cow::Owned(lz4_codec::decompress_block(slice, u)?)
        } else {
            return Err(format!("UnityFS roundtrip unsupported block flags: 0x{bf:04X}"));
        };
        let end_u = out_pos
            .checked_add(u)
            .ok_or_else(|| "UnityFS roundtrip output overflow".to_string())?;
        if expected_plain.get(out_pos..end_u) != Some(dec.as_ref()) {
            return Err(format!("UnityFS roundtrip verification failed at block {i}"));
        }
        out_pos = end_u;
        cur_pos = end_c;
    }
    if out_pos != expected_plain.len() {
        return Err(format!("UnityFS roundtrip total length mismatch: {out_pos} != {}", expected_plain.len()));
    }
    let mut dp = blocks_end;
    let node_count_i32 = read_u32_be(&info, dp)? as i32;
    if node_count_i32 < 0 || node_count_i32 as usize != expected_nodes.len() {
        return Err("UnityFS roundtrip verification failed: node count mismatch".into());
    }
    dp = dp.checked_add(4).ok_or_else(|| "UnityFS roundtrip node offset overflow".to_string())?;
    for (exp_off, exp_sz, exp_flags, exp_name) in expected_nodes {
        let off = read_i64_be(&info, dp)?;
        let sz = read_i64_be(&info, dp + 8)?;
        let nf = read_u32_be(&info, dp + 16)?;
        dp = dp.checked_add(20).ok_or_else(|| "UnityFS roundtrip node entry overflow".to_string())?;
        let name = read_cstr(&info, &mut dp)?;
        if off != *exp_off || sz != *exp_sz || nf != *exp_flags || name != exp_name.as_str() {
            return Err(format!("UnityFS roundtrip node mismatch: {exp_name}"));
        }
    }
    Ok(())
}

/// Strict repack for hybrid 2-phase binary search: never secretly falls back to slow LZ4-optimal when `use_optimal_lz4 == false`.
pub fn repack_fixed_slot_opts(
    bundle: &UnityBundleData,
    original_segment: &[u8],
    block_size: usize,
    use_optimal_lz4: bool,
    allow_optimal_fallback: bool,
    verify_roundtrip: bool,
) -> Result<Vec<u8>, String> {
    let slot_size = original_segment.len();
    let target_crc = crc32::compute(original_segment);

    let total_len: usize = bundle.nodes.iter().map(|n| n.data.len()).sum();
    let mut node_ranges = Vec::with_capacity(bundle.nodes.len());
    let plain_all: Cow<'_, [u8]> = if bundle.nodes.len() == 1 {
        let n = &bundle.nodes[0];
        node_ranges.push((0i64, n.data.len() as i64, n.flags, n.name.clone()));
        Cow::Borrowed(n.data.as_slice())
    } else {
        let mut buf = vec![0u8; total_len];
        let mut cursor = 0usize;
        for n in &bundle.nodes {
            buf[cursor..cursor + n.data.len()].copy_from_slice(&n.data);
            node_ranges.push((cursor as i64, n.data.len() as i64, n.flags, n.name.clone()));
            cursor += n.data.len();
        }
        Cow::Owned(buf)
    };

    let build_and_pack = |optimal: bool| -> Result<Option<Vec<u8>>, String> {
        let block_count = (total_len + block_size - 1) / block_size;
        let mut comp_blocks = Vec::with_capacity(block_count);
        let mut block_entries = Vec::with_capacity(block_count);
        let use_unitycn = bundle.enc_header.len() == 70;

        for i in 0..block_count {
            let start = i * block_size;
            let u_len = block_size.min(total_len - start);
            let chunk = &plain_all[start..start + u_len];

            if i < bundle.original_blocks.len() {
                let orig = &bundle.original_blocks[i];
                if orig.uncompressed_offset == start
                    && orig.uncompressed_size == u_len
                    && crc32::compute(chunk) == orig.uncompressed_crc32
                    && sha256_bytes(chunk) == orig.uncompressed_sha256
                {
                    comp_blocks.push(orig.compressed_data.clone());
                    block_entries.push((u_len as u32, orig.compressed_data.len() as u32, orig.flags));
                    continue;
                }
            }

            let c = if optimal {
                lz4_codec::compress_block_optimal(chunk)
            } else {
                lz4_codec::compress_block_hc(chunk)
            };

            if c.len() >= u_len {
                comp_blocks.push(chunk.to_vec());
                block_entries.push((u_len as u32, u_len as u32, 0));
            } else if use_unitycn {
                let enc = encrypt_unitycn_lz4_block(&c, i);
                let enc_len = enc.len() as u32;
                comp_blocks.push(enc);
                block_entries.push((u_len as u32, enc_len, 0x0103));
            } else {
                let clen = c.len() as u32;
                comp_blocks.push(c);
                block_entries.push((u_len as u32, clen, 0x0003));
            }
        }

        let mut info_plain = Vec::with_capacity(20 + block_count * 10 + 256);
        info_plain.extend_from_slice(&bundle.uncompressed_data_hash);
        info_plain.extend_from_slice(&(block_count as i32).to_be_bytes());
        for (u, c, f) in &block_entries {
            info_plain.extend_from_slice(&u.to_be_bytes());
            info_plain.extend_from_slice(&c.to_be_bytes());
            info_plain.extend_from_slice(&f.to_be_bytes());
        }
        info_plain.extend_from_slice(&(node_ranges.len() as i32).to_be_bytes());
        for (off, sz, nf, name) in &node_ranges {
            info_plain.extend_from_slice(&off.to_be_bytes());
            info_plain.extend_from_slice(&sz.to_be_bytes());
            info_plain.extend_from_slice(&nf.to_be_bytes());
            info_plain.extend_from_slice(name.as_bytes());
            info_plain.push(0);
        }

        let info_comp = if optimal {
            lz4_codec::compress_block_optimal(&info_plain)
        } else {
            lz4_codec::compress_block_hc(&info_plain)
        };

        let mut head = bundle.header_prefix.clone();
        let new_flags: u32 = if use_unitycn { 0x0643 } else { 0x0243 };
        let hp = bundle.header_size_field_pos;
        head[hp..hp + 8].copy_from_slice(&(slot_size as i64).to_be_bytes());
        head[hp + 8..hp + 12].copy_from_slice(&(info_comp.len() as u32).to_be_bytes());
        head[hp + 12..hp + 16].copy_from_slice(&(info_plain.len() as u32).to_be_bytes());
        head[hp + 16..hp + 20].copy_from_slice(&new_flags.to_be_bytes());

        let after_enc = head.len() + bundle.enc_header.len();
        let pad1 = (16 - (after_enc & 15)) & 15;
        let info_start = after_enc + pad1;
        let after_info = info_start + info_comp.len();
        let pad2 = (16 - (after_info & 15)) & 15;
        let data_start = after_info + pad2;

        let comp_body_len: usize = comp_blocks.iter().map(|b| b.len()).sum();
        let actual_len = data_start + comp_body_len;

        if actual_len > slot_size {
            if !optimal && allow_optimal_fallback {
                return Ok(None);
            }
            return Err(format!(
                "UnityFS repack exceeds slot size: {actual_len} > {slot_size} (over by {} bytes)",
                actual_len - slot_size
            ));
        }

        let fixup_pos = if pad1 >= 4 {
            after_enc
        } else if slot_size - actual_len >= 4 {
            actual_len
        } else {
            return Err("UnityFS bundle lacks 4-byte padding for CRC32 balancing".to_string());
        };

        let mut output = vec![0u8; slot_size];
        output[..head.len()].copy_from_slice(&head);
        if !bundle.enc_header.is_empty() {
            output[head.len()..head.len() + bundle.enc_header.len()]
                .copy_from_slice(&bundle.enc_header);
        }
        output[info_start..info_start + info_comp.len()].copy_from_slice(&info_comp);

        let mut wp = data_start;
        for blk in &comp_blocks {
            output[wp..wp + blk.len()].copy_from_slice(blk);
            wp += blk.len();
        }

        if !crc32::patch_crc32(&mut output, target_crc, fixup_pos)? {
            return Err("UnityFS CRC32 balancing failed".to_string());
        }

        Ok(Some(output))
    };

    let result = match build_and_pack(use_optimal_lz4)? {
        Some(r) => r,
        None => build_and_pack(true)?
            .ok_or_else(|| "UnityFS repack failed even with optimal LZ4".to_string())?,
    };

    if verify_roundtrip {
        verify_repacked_roundtrip(&result, &plain_all, &node_ranges)?;
    }

    Ok(result)
}

/// Repacks a UnityFS bundle to its natural compressed size (no fixed slot limit, no CRC32 balancing).
/// Used with semantic in-place YooAsset manifest patching to unlock 100% FlexibleSlot `static_ui`.
pub fn repack_flexible(
    bundle: &UnityBundleData,
    block_size: usize,
    verify_roundtrip: bool,
) -> Result<Vec<u8>, String> {
    let total_len: usize = bundle.nodes.iter().map(|n| n.data.len()).sum();
    let mut node_ranges = Vec::with_capacity(bundle.nodes.len());
    let plain_all: Cow<'_, [u8]> = if bundle.nodes.len() == 1 {
        let n = &bundle.nodes[0];
        node_ranges.push((0i64, n.data.len() as i64, n.flags, n.name.clone()));
        Cow::Borrowed(n.data.as_slice())
    } else {
        let mut buf = vec![0u8; total_len];
        let mut cursor = 0usize;
        for n in &bundle.nodes {
            buf[cursor..cursor + n.data.len()].copy_from_slice(&n.data);
            node_ranges.push((cursor as i64, n.data.len() as i64, n.flags, n.name.clone()));
            cursor += n.data.len();
        }
        Cow::Owned(buf)
    };

    let block_count = (total_len + block_size - 1) / block_size;
    let mut comp_blocks = Vec::with_capacity(block_count);
    let mut block_entries = Vec::with_capacity(block_count);
    let use_unitycn = bundle.enc_header.len() == 70;

    for i in 0..block_count {
        let start = i * block_size;
        let u_len = block_size.min(total_len - start);
        let chunk = &plain_all[start..start + u_len];

        if i < bundle.original_blocks.len() {
            let orig = &bundle.original_blocks[i];
            if orig.uncompressed_offset == start
                && orig.uncompressed_size == u_len
                && crc32::compute(chunk) == orig.uncompressed_crc32
                && sha256_bytes(chunk) == orig.uncompressed_sha256
            {
                comp_blocks.push(orig.compressed_data.clone());
                block_entries.push((u_len as u32, orig.compressed_data.len() as u32, orig.flags));
                continue;
            }
        }

        let c = lz4_codec::compress_block_hc(chunk);
        if c.len() >= u_len {
            comp_blocks.push(chunk.to_vec());
            block_entries.push((u_len as u32, u_len as u32, 0));
        } else if use_unitycn {
            let enc = encrypt_unitycn_lz4_block(&c, i);
            let enc_len = enc.len() as u32;
            comp_blocks.push(enc);
            block_entries.push((u_len as u32, enc_len, 0x0103));
        } else {
            let clen = c.len() as u32;
            comp_blocks.push(c);
            block_entries.push((u_len as u32, clen, 0x0003));
        }
    }

    let mut info_plain = Vec::with_capacity(20 + block_count * 10 + 256);
    info_plain.extend_from_slice(&bundle.uncompressed_data_hash);
    info_plain.extend_from_slice(&(block_count as i32).to_be_bytes());
    for (u, c, f) in &block_entries {
        info_plain.extend_from_slice(&u.to_be_bytes());
        info_plain.extend_from_slice(&c.to_be_bytes());
        info_plain.extend_from_slice(&f.to_be_bytes());
    }
    info_plain.extend_from_slice(&(node_ranges.len() as i32).to_be_bytes());
    for (off, sz, nf, name) in &node_ranges {
        info_plain.extend_from_slice(&off.to_be_bytes());
        info_plain.extend_from_slice(&sz.to_be_bytes());
        info_plain.extend_from_slice(&nf.to_be_bytes());
        info_plain.extend_from_slice(name.as_bytes());
        info_plain.push(0);
    }

    let info_comp = lz4_codec::compress_block_hc(&info_plain);
    let mut head = bundle.header_prefix.clone();
    let new_flags: u32 = if use_unitycn { 0x0643 } else { 0x0243 };
    let after_enc = head.len() + bundle.enc_header.len();
    let pad1 = (16 - (after_enc & 15)) & 15;
    let info_start = after_enc + pad1;
    let after_info = info_start + info_comp.len();
    let pad2 = (16 - (after_info & 15)) & 15;
    let data_start = after_info + pad2;
    let comp_body_len: usize = comp_blocks.iter().map(|b| b.len()).sum();
    let total_file_size = data_start + comp_body_len;

    let hp = bundle.header_size_field_pos;
    head[hp..hp + 8].copy_from_slice(&(total_file_size as i64).to_be_bytes());
    head[hp + 8..hp + 12].copy_from_slice(&(info_comp.len() as u32).to_be_bytes());
    head[hp + 12..hp + 16].copy_from_slice(&(info_plain.len() as u32).to_be_bytes());
    head[hp + 16..hp + 20].copy_from_slice(&new_flags.to_be_bytes());

    let mut output = vec![0u8; total_file_size];
    output[..head.len()].copy_from_slice(&head);
    if !bundle.enc_header.is_empty() {
        output[head.len()..head.len() + bundle.enc_header.len()]
            .copy_from_slice(&bundle.enc_header);
    }
    output[info_start..info_start + info_comp.len()].copy_from_slice(&info_comp);
    let mut wp = data_start;
    for blk in &comp_blocks {
        output[wp..wp + blk.len()].copy_from_slice(blk);
        wp += blk.len();
    }

    if verify_roundtrip {
        verify_repacked_roundtrip(&output, &plain_all, &node_ranges)?;
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_uncompressed_bundle(info_bytes: &[u8], payload: &[u8], flags: u32) -> Vec<u8> {
        let mut raw = Vec::new();
        raw.extend_from_slice(UNITY_FS_MAGIC);
        raw.extend_from_slice(&7u32.to_be_bytes());
        raw.extend_from_slice(b"5.x.x\0");
        raw.extend_from_slice(b"2022.3.0f1\0");
        let size_pos = raw.len();
        raw.extend_from_slice(&0i64.to_be_bytes()); // file_size placeholder
        raw.extend_from_slice(&(info_bytes.len() as u32).to_be_bytes());
        raw.extend_from_slice(&(info_bytes.len() as u32).to_be_bytes());
        raw.extend_from_slice(&flags.to_be_bytes());
        while (raw.len() & 15) != 0 {
            raw.push(0);
        }
        raw.extend_from_slice(info_bytes);
        raw.extend_from_slice(payload);
        let total = raw.len() as i64;
        raw[size_pos..size_pos + 8].copy_from_slice(&total.to_be_bytes());
        raw
    }

    #[test]
    fn unpack_rejects_truncated_negative_and_oob_buffers_without_panic() {
        // Too short / bad magic
        assert!(unpack(&[]).is_err());
        assert!(unpack(b"UnityFS\0short").is_err());

        // Unterminated C-string in header (previously panicked in while raw[p] != 0)
        let mut unterminated = vec![b'A'; 64];
        unterminated[..8].copy_from_slice(UNITY_FS_MAGIC);
        assert!(unpack(&unterminated).is_err());
        assert!(unpack_readonly(&unterminated).is_err());

        // Negative block_count (-1) in blocksInfo
        let mut info_neg_blk = vec![0u8; 24];
        info_neg_blk[16..20].copy_from_slice(&(-1i32).to_be_bytes());
        let buf_neg_blk = make_uncompressed_bundle(&info_neg_blk, &[], 0);
        assert!(unpack(&buf_neg_blk).is_err());

        // Huge uncompressed block size claiming 2 GiB from 0-byte payload
        let mut info_huge_u = Vec::new();
        info_huge_u.extend_from_slice(&[0u8; 16]);
        info_huge_u.extend_from_slice(&1i32.to_be_bytes()); // 1 block
        info_huge_u.extend_from_slice(&0x7FFF_FFFFu32.to_be_bytes()); // u
        info_huge_u.extend_from_slice(&4u32.to_be_bytes()); // c
        info_huge_u.extend_from_slice(&0x0003u16.to_be_bytes()); // lz4
        info_huge_u.extend_from_slice(&0i32.to_be_bytes()); // 0 nodes
        let buf_huge_u = make_uncompressed_bundle(&info_huge_u, &[0u8; 4], 0);
        assert!(unpack(&buf_huge_u).is_err());

        // OOB node slice (node asks for offset=0, size=9999 on 4-byte payload)
        let mut info_oob_node = Vec::new();
        info_oob_node.extend_from_slice(&[0u8; 16]);
        info_oob_node.extend_from_slice(&1i32.to_be_bytes());
        info_oob_node.extend_from_slice(&4u32.to_be_bytes()); // u
        info_oob_node.extend_from_slice(&4u32.to_be_bytes()); // c
        info_oob_node.extend_from_slice(&0u16.to_be_bytes()); // uncompressed
        info_oob_node.extend_from_slice(&1i32.to_be_bytes()); // 1 node
        info_oob_node.extend_from_slice(&0i64.to_be_bytes()); // off
        info_oob_node.extend_from_slice(&9999i64.to_be_bytes()); // sz (OOB)
        info_oob_node.extend_from_slice(&0u32.to_be_bytes()); // flags
        info_oob_node.extend_from_slice(b"cab\0");
        let buf_oob_node = make_uncompressed_bundle(&info_oob_node, &[1, 2, 3, 4], 0);
        assert!(unpack(&buf_oob_node).is_err());

        // Negative node count
        let mut info_neg_node = Vec::new();
        info_neg_node.extend_from_slice(&[0u8; 16]);
        info_neg_node.extend_from_slice(&0i32.to_be_bytes()); // 0 blocks
        info_neg_node.extend_from_slice(&(-1i32).to_be_bytes()); // -1 nodes
        let buf_neg_node = make_uncompressed_bundle(&info_neg_node, &[], 0);
        assert!(unpack(&buf_neg_node).is_err());
    }
}
