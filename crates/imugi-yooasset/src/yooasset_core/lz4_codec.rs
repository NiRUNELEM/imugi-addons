pub use super::lz4_optimal::compress_block_optimal;

pub(crate) const MIN_MATCH: usize = 4;
pub(crate) const MF_LIMIT: usize = 12;
pub(crate) const LAST_LITERALS: usize = 5;
pub(crate) const MAX_DISTANCE: usize = 65535;
const HASH_LOG: usize = 15;
const HASH_SIZE: usize = 1 << HASH_LOG;
const MAX_CHAIN_LEN: usize = 32;

pub fn decompress_block(src: &[u8], uncompressed_size: usize) -> Result<Vec<u8>, String> {
    if uncompressed_size == 0 {
        return Ok(Vec::new());
    }
    let mut dst = vec![0u8; uncompressed_size];
    let mut sp = 0usize;
    let mut dp = 0usize;
    let src_len = src.len();

    while sp < src_len {
        let token = src[sp];
        sp += 1;
        let mut lit_len = (token >> 4) as usize;
        if lit_len == 15 {
            loop {
                if sp >= src_len {
                    return Err("LZ4 truncated stream (lit_len)".to_string());
                }
                let b = src[sp];
                sp += 1;
                lit_len += b as usize;
                if b != 255 {
                    break;
                }
            }
        }

        if sp + lit_len > src_len || dp + lit_len > uncompressed_size {
            return Err(format!(
                "LZ4 literal out of bounds: sp={sp}, lit_len={lit_len}, dp={dp}"
            ));
        }
        dst[dp..dp + lit_len].copy_from_slice(&src[sp..sp + lit_len]);
        sp += lit_len;
        dp += lit_len;

        if sp >= src_len {
            break;
        }

        if sp + 2 > src_len {
            return Err("LZ4 truncated stream (offset)".to_string());
        }
        let offset = (src[sp] as usize) | ((src[sp + 1] as usize) << 8);
        sp += 2;
        if offset == 0 || offset > dp {
            return Err(format!("LZ4 invalid offset: {offset} (dp={dp})"));
        }

        let mut match_len = ((token & 15) as usize) + MIN_MATCH;
        if (token & 15) == 15 {
            loop {
                if sp >= src_len {
                    return Err("LZ4 truncated stream (match_len)".to_string());
                }
                let b = src[sp];
                sp += 1;
                match_len += b as usize;
                if b != 255 {
                    break;
                }
            }
        }

        if dp + match_len > uncompressed_size {
            return Err(format!(
                "LZ4 match out of bounds: dp={dp}, match_len={match_len}, max={uncompressed_size}"
            ));
        }

        let mut m_pos = dp - offset;
        if offset >= match_len {
            dst.copy_within(m_pos..m_pos + match_len, dp);
            dp += match_len;
        } else {
            for _ in 0..match_len {
                dst[dp] = dst[m_pos];
                dp += 1;
                m_pos += 1;
            }
        }
    }

    if dp != uncompressed_size {
        return Err(format!(
            "LZ4 decompressed size mismatch: {dp} != {uncompressed_size}"
        ));
    }
    Ok(dst)
}

pub(crate) fn write_last_literals(
    src: &[u8],
    anchor: usize,
    lit_len: usize,
    dst: &mut [u8],
    mut op: usize,
) -> usize {
    dst[op] = ((lit_len.min(15)) << 4) as u8;
    op += 1;
    if lit_len >= 15 {
        let mut rem = lit_len - 15;
        while rem >= 255 {
            dst[op] = 255;
            op += 1;
            rem -= 255;
        }
        dst[op] = rem as u8;
        op += 1;
    }
    dst[op..op + lit_len].copy_from_slice(&src[anchor..anchor + lit_len]);
    op + lit_len
}

#[inline]
fn read_u32_le(s: &[u8], pos: usize) -> u32 {
    u32::from_le_bytes(s[pos..pos + 4].try_into().unwrap())
}

#[inline]
fn read_u64_le(s: &[u8], pos: usize) -> u64 {
    u64::from_le_bytes(s[pos..pos + 8].try_into().unwrap())
}

#[inline]
fn hash4(s: &[u8], pos: usize) -> usize {
    let v = read_u32_le(s, pos);
    ((v.wrapping_mul(2654435761)) >> (32 - HASH_LOG)) as usize
}

#[inline]
fn insert_hash(s: &[u8], head: &mut [i32], chain: &mut [i32], pos: usize) {
    let h = hash4(s, pos);
    chain[pos] = head[h];
    head[h] = pos as i32;
}

fn find_best_match(s: &[u8], head: &[i32], chain: &[i32], match_lim: usize, pos: usize) -> (usize, i32) {
    let h = hash4(s, pos);
    let mut cur = head[h];
    let mut best_len = MIN_MATCH - 1;
    let mut best_pos = -1i32;
    let min_pos = pos.saturating_sub(MAX_DISTANCE) as i32;
    let target4 = read_u32_le(s, pos);
    let mut steps = 0usize;

    while cur >= min_pos && steps < MAX_CHAIN_LEN {
        let cu = cur as usize;
        if read_u32_le(s, cu) == target4 {
            let mut len = MIN_MATCH;
            let max_len = match_lim - pos;
            while len + 8 <= max_len && read_u64_le(s, cu + len) == read_u64_le(s, pos + len) {
                len += 8;
            }
            while len < max_len && s[cu + len] == s[pos + len] {
                len += 1;
            }
            if len > best_len {
                best_len = len;
                best_pos = cur;
                if len >= 128 || pos + len >= match_lim {
                    break;
                }
            }
        }
        cur = chain[cu];
        steps += 1;
    }
    (best_len, best_pos)
}

pub fn compress_block_hc(src: &[u8]) -> Vec<u8> {
    let src_len = src.len();
    if src_len == 0 {
        return Vec::new();
    }
    let max_out = src_len + (src_len / 255) + 16;
    let mut dst = vec![0u8; max_out];
    let mut op = 0usize;

    if src_len < MF_LIMIT {
        op = write_last_literals(src, 0, src_len, &mut dst, op);
        dst.truncate(op);
        return dst;
    }

    let mut head = vec![-1i32; HASH_SIZE];
    let mut chain = vec![-1i32; src_len];
    let mut ip = 0usize;
    let mut anchor = 0usize;
    let mf_limit = src_len - MF_LIMIT;
    let match_limit = src_len - LAST_LITERALS;

    while ip <= mf_limit {
        let (mut best_len, mut best_pos) = find_best_match(src, &head, &chain, match_limit, ip);
        insert_hash(src, &mut head, &mut chain, ip);

        if best_pos < 0 {
            ip += 1;
            continue;
        }

        if ip + 1 <= mf_limit && best_len < 64 {
            let (next_len, next_pos) = find_best_match(src, &head, &chain, match_limit, ip + 1);
            if next_pos >= 0 && next_len > best_len + 1 {
                ip += 1;
                insert_hash(src, &mut head, &mut chain, ip);
                best_len = next_len;
                best_pos = next_pos;
            }
        }

        let lit_len = ip - anchor;
        let match_code = best_len - MIN_MATCH;
        dst[op] = ((lit_len.min(15) << 4) | match_code.min(15)) as u8;
        op += 1;

        if lit_len >= 15 {
            let mut rem = lit_len - 15;
            while rem >= 255 {
                dst[op] = 255;
                op += 1;
                rem -= 255;
            }
            dst[op] = rem as u8;
            op += 1;
        }

        dst[op..op + lit_len].copy_from_slice(&src[anchor..anchor + lit_len]);
        op += lit_len;

        let offset = ip - (best_pos as usize);
        dst[op] = (offset & 0xFF) as u8;
        dst[op + 1] = (offset >> 8) as u8;
        op += 2;

        if match_code >= 15 {
            let mut rem = match_code - 15;
            while rem >= 255 {
                dst[op] = 255;
                op += 1;
                rem -= 255;
            }
            dst[op] = rem as u8;
            op += 1;
        }

        let end_ip = ip + best_len;
        let insert_end = end_ip.min(mf_limit + 1);
        if best_len <= 64 {
            for p in (ip + 1)..insert_end {
                insert_hash(src, &mut head, &mut chain, p);
            }
        } else {
            for p in (ip + 1)..(ip + 8).min(insert_end) {
                insert_hash(src, &mut head, &mut chain, p);
            }
            for p in (ip + 8).max(insert_end.saturating_sub(8))..insert_end {
                insert_hash(src, &mut head, &mut chain, p);
            }
        }

        ip = end_ip;
        anchor = ip;
    }

    op = write_last_literals(src, anchor, src_len - anchor, &mut dst, op);
    dst.truncate(op);
    dst
}
