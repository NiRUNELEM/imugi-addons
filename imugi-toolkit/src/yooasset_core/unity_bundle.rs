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

    let dec_byte = |buf: &mut [u8], pos: usize, idx: &mut usize| -> u8 {
        let b = get_shift(*idx);
        let c = buf[pos] as i32;
        let hi = (((c >> 4) - b) & 15) << 4;
        let lo = ((c & 15) - b) & 15;
        let v = (hi | lo) as u8;
        buf[pos] = v;
        *idx += 1;
        v
    };

    while offset < plain.len() {
        let mut idx = bi;
        let token = dec_byte(&mut plain, offset, &mut idx);
        let mut pos = offset + 1;
        let mut high = (token >> 4) as usize;
        let low = token & 15;
        if high == 15 {
            loop {
                let v = dec_byte(&mut plain, pos, &mut idx);
                pos += 1;
                high += v as usize;
                if v != 255 {
                    break;
                }
            }
        }
        pos += high;
        if pos < plain.len() {
            dec_byte(&mut plain, pos, &mut idx);
            dec_byte(&mut plain, pos + 1, &mut idx);
            pos += 2;
            if low == 15 {
                loop {
                    let v = dec_byte(&mut plain, pos, &mut idx);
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
fn read_u32_be(buf: &[u8], off: usize) -> u32 {
    u32::from_be_bytes(buf[off..off + 4].try_into().unwrap())
}

#[inline]
fn read_i64_be(buf: &[u8], off: usize) -> i64 {
    i64::from_be_bytes(buf[off..off + 8].try_into().unwrap())
}

#[inline]
fn read_u16_be(buf: &[u8], off: usize) -> u16 {
    u16::from_be_bytes(buf[off..off + 2].try_into().unwrap())
}

pub fn unpack(raw: &[u8]) -> Result<UnityBundleData, String> {
    unpack_inner(raw, true)
}

/// Read-only unpack for extract/inspection: skips storing compressed block copies (saves ~58 MB on static_package).
pub fn unpack_readonly(raw: &[u8]) -> Result<UnityBundleData, String> {
    unpack_inner(raw, false)
}

fn unpack_inner(raw: &[u8], keep_orig_blocks: bool) -> Result<UnityBundleData, String> {
    if raw.len() < 48 || &raw[..8] != UNITY_FS_MAGIC {
        return Err("Segment is not a valid UnityFS bundle".to_string());
    }

    let mut p = 8usize;
    p += 4; // format version
    while raw[p] != 0 {
        p += 1;
    }
    p += 1; // unityVersion
    while raw[p] != 0 {
        p += 1;
    }
    p += 1; // unityRevision

    let header_size_pos = p;
    let file_size = read_i64_be(raw, p) as usize;
    p += 8;
    let comp_info_size = read_u32_be(raw, p) as usize;
    p += 4;
    let uncomp_info_size = read_u32_be(raw, p) as usize;
    p += 4;
    let flags = read_u32_be(raw, p);
    p += 4;
    let head_end = p;

    let mut enc_header = Vec::new();
    if (flags & 0x400) != 0 {
        enc_header = raw[p..p + 70].to_vec();
        let hex: String = enc_header.iter().map(|b| format!("{b:02x}")).collect();
        if hex != EXPECTED_ENC_HEADER_HEX {
            return Err("UnityCN encryption header mismatch".to_string());
        }
        p += 70;
    }

    p = (p + 15) & !15;
    let info_start = if (flags & 0x80) != 0 {
        file_size - comp_info_size
    } else {
        p
    };
    let comp_info = &raw[info_start..info_start + comp_info_size];
    let info = match flags & 0x3F {
        0 => comp_info.to_vec(),
        2 | 3 => lz4_codec::decompress_block(comp_info, uncomp_info_size)?,
        other => return Err(format!("Unsupported UnityFS blocksInfo compression: {other}")),
    };

    let mut data_hash = [0u8; 16];
    data_hash.copy_from_slice(&info[..16]);
    let block_count = read_u32_be(&info, 16) as usize;

    let mut data_pos = if (flags & 0x80) != 0 {
        p
    } else {
        p + comp_info_size
    };
    if (flags & 0x200) != 0 {
        data_pos = (data_pos + 15) & !15;
    }

    let mut total_uncomp = 0usize;
    for i in 0..block_count {
        total_uncomp += read_u32_be(&info, 20 + i * 10) as usize;
    }

    let mut all_data = vec![0u8; total_uncomp];
    let mut orig_blocks = Vec::with_capacity(if keep_orig_blocks { block_count } else { 0 });
    let mut out_pos = 0usize;
    let mut cur_pos = data_pos;

    for i in 0..block_count {
        let u = read_u32_be(&info, 20 + i * 10) as usize;
        let c = read_u32_be(&info, 24 + i * 10) as usize;
        let bf = read_u16_be(&info, 28 + i * 10);
        let slice = &raw[cur_pos..cur_pos + c];
        let dec = if (bf & 0x3F) == 0 {
            slice.to_vec()
        } else if (bf & 0x100) != 0 {
            decrypt_unitycn_lz4_block(slice, i, u)?
        } else if (bf & 0x3F) == 2 || (bf & 0x3F) == 3 {
            lz4_codec::decompress_block(slice, u)?
        } else {
            return Err(format!("Unsupported UnityFS block flags: 0x{bf:04X}"));
        };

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
        all_data[out_pos..out_pos + u].copy_from_slice(&dec);
        out_pos += u;
        cur_pos += c;
    }

    let mut dp = 20 + block_count * 10;
    let node_count = read_u32_be(&info, dp) as usize;
    dp += 4;
    let mut nodes = Vec::with_capacity(node_count);
    for _ in 0..node_count {
        let off = read_i64_be(&info, dp) as usize;
        dp += 8;
        let sz = read_i64_be(&info, dp) as usize;
        dp += 8;
        let n_flags = read_u32_be(&info, dp);
        dp += 4;
        let ns = dp;
        while info[dp] != 0 {
            dp += 1;
        }
        let name = String::from_utf8_lossy(&info[ns..dp]).into_owned();
        dp += 1;
        // Zero-copy fast path for single-node bundles covering the whole buffer (saves ~180 MB on static_package!)
        let node_data = if node_count == 1 && off == 0 && sz == all_data.len() {
            std::mem::take(&mut all_data)
        } else {
            all_data[off..off + sz].to_vec()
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
    while raw[p] != 0 { p += 1; }
    p += 1;
    while raw[p] != 0 { p += 1; }
    p += 1;
    let file_size = read_i64_be(raw, p) as usize;
    let comp_info_size = read_u32_be(raw, p + 8) as usize;
    let uncomp_info_size = read_u32_be(raw, p + 12) as usize;
    let flags = read_u32_be(raw, p + 16);
    p += 20;
    if (flags & 0x400) != 0 { p += 70; }
    p = (p + 15) & !15;
    let info_start = if (flags & 0x80) != 0 { file_size - comp_info_size } else { p };
    let comp_info = &raw[info_start..info_start + comp_info_size];
    let info = match flags & 0x3F {
        0 => comp_info.to_vec(),
        2 | 3 => lz4_codec::decompress_block(comp_info, uncomp_info_size)?,
        other => return Err(format!("UnityFS roundtrip unsupported info compression: {other}")),
    };
    let block_count = read_u32_be(&info, 16) as usize;
    let mut data_pos = if (flags & 0x80) != 0 { p } else { p + comp_info_size };
    if (flags & 0x200) != 0 { data_pos = (data_pos + 15) & !15; }

    let mut out_pos = 0usize;
    let mut cur_pos = data_pos;
    for i in 0..block_count {
        let u = read_u32_be(&info, 20 + i * 10) as usize;
        let c = read_u32_be(&info, 24 + i * 10) as usize;
        let bf = read_u16_be(&info, 28 + i * 10);
        let slice = &raw[cur_pos..cur_pos + c];
        let dec = if (bf & 0x3F) == 0 {
            Cow::Borrowed(slice)
        } else if (bf & 0x100) != 0 {
            Cow::Owned(decrypt_unitycn_lz4_block(slice, i, u)?)
        } else if (bf & 0x3F) == 2 || (bf & 0x3F) == 3 {
            Cow::Owned(lz4_codec::decompress_block(slice, u)?)
        } else {
            return Err(format!("UnityFS roundtrip unsupported block flags: 0x{bf:04X}"));
        };
        if out_pos + u > expected_plain.len() || dec.as_ref() != &expected_plain[out_pos..out_pos + u] {
            return Err(format!("UnityFS roundtrip verification failed at block {i}"));
        }
        out_pos += u;
        cur_pos += c;
    }
    if out_pos != expected_plain.len() {
        return Err(format!("UnityFS roundtrip total length mismatch: {out_pos} != {}", expected_plain.len()));
    }
    let mut dp = 20 + block_count * 10;
    let node_count = read_u32_be(&info, dp) as usize;
    dp += 4;
    if node_count != expected_nodes.len() {
        return Err("UnityFS roundtrip verification failed: node count mismatch".into());
    }
    for (exp_off, exp_sz, exp_flags, exp_name) in expected_nodes {
        let off = read_i64_be(&info, dp);
        let sz = read_i64_be(&info, dp + 8);
        let nf = read_u32_be(&info, dp + 16);
        dp += 20;
        let ns = dp;
        while info[dp] != 0 { dp += 1; }
        let name = String::from_utf8_lossy(&info[ns..dp]);
        dp += 1;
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
