use super::mmap_codec;
use std::collections::HashMap;

pub const BASE_OFFSET: usize = mmap_codec::HEADER_SIZE; // 4120

#[allow(dead_code)]
#[derive(Debug)]
pub struct VStringPool {
    pub data: Vec<u8>,
    pub hash_size: usize,
    pub string_total: usize,
    pub offset_start: usize,
    pub count: usize,
    pub hash_offset_start: usize,
    pub capacity: usize,
}

#[inline]
fn read_u32_le(buf: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(buf[off..off + 4].try_into().unwrap())
}

#[inline]
fn read_i32_le(buf: &[u8], off: usize) -> i32 {
    i32::from_le_bytes(buf[off..off + 4].try_into().unwrap())
}

#[inline]
fn read_u64_le(buf: &[u8], off: usize) -> u64 {
    u64::from_le_bytes(buf[off..off + 8].try_into().unwrap())
}

impl VStringPool {
    pub fn parse(decoded_data: Vec<u8>) -> Result<Self, String> {
        if decoded_data.len() < 24 {
            return Err("VStringPool data too short".to_string());
        }
        let hash_total = read_u32_le(&decoded_data, 0) as usize;
        let h_start = read_u32_le(&decoded_data, 4) as usize;
        let hash_offset_start = read_u32_le(&decoded_data, 8) as usize;
        let capacity = read_u32_le(&decoded_data, 16) as usize;

        if h_start != BASE_OFFSET {
            return Err(format!(
                "VStringPool base offset mismatch: {h_start} != {BASE_OFFSET}"
            ));
        }
        if hash_total + 20 > decoded_data.len() {
            return Err("VStringPool hash_total out of bounds".to_string());
        }

        let string_total = read_u32_le(&decoded_data, hash_total) as usize;
        let offset_start = read_u32_le(&decoded_data, hash_total + 8) as usize;
        let count = read_u32_le(&decoded_data, hash_total + 16) as usize;

        if hash_total + string_total != decoded_data.len() {
            return Err(format!(
                "VStringPool length check failed: {hash_total} + {string_total} != {}",
                decoded_data.len()
            ));
        }

        Ok(Self {
            data: decoded_data,
            hash_size: hash_total,
            string_total,
            offset_start,
            count,
            hash_offset_start,
            capacity,
        })
    }

    pub fn get_string(&self, key: i32) -> Option<String> {
        if key < 0 || (key as usize) >= self.count {
            return None;
        }
        let off_idx = (self.offset_start - BASE_OFFSET) + (key as usize) * 4;
        let str_off = (read_u32_le(&self.data, off_idx) as usize).checked_sub(BASE_OFFSET)?;
        let byte_len = read_i32_le(&self.data, str_off);
        if byte_len < 0 {
            return None;
        }
        let start = str_off + 4;
        let end = start + (byte_len as usize);
        let bytes = self.data.get(start..end)?;
        Some(String::from_utf8_lossy(bytes).into_owned())
    }

    /// Compact dense lookup table `key -> hash` (8 bytes/key, ~3.6x less RAM & faster than `HashMap<i32, u64>`).
    pub fn build_key_to_hash_vec(&self) -> Vec<u64> {
        let mut vec = vec![0u64; self.count];
        for bi in 0..self.capacity {
            let off_pos = (self.hash_offset_start - BASE_OFFSET) + bi * 4;
            let p = read_u32_le(&self.data, off_pos) as usize;
            if p == 0 {
                continue;
            }
            let mut pos = p - BASE_OFFSET;
            let n = read_u32_le(&self.data, pos);
            pos += 4;
            for _ in 0..n {
                let h = read_u64_le(&self.data, pos);
                let k = read_i32_le(&self.data, pos + 8);
                if k >= 0 && (k as usize) < vec.len() {
                    vec[k as usize] = h;
                }
                pos += 12;
            }
        }
        vec
    }

    #[allow(dead_code)]
    pub fn build_key_to_hash_map(&self) -> HashMap<i32, u64> {
        let mut map = HashMap::with_capacity(self.count);
        for bi in 0..self.capacity {
            let off_pos = (self.hash_offset_start - BASE_OFFSET) + bi * 4;
            let p = read_u32_le(&self.data, off_pos) as usize;
            if p == 0 {
                continue;
            }
            let mut pos = p - BASE_OFFSET;
            let n = read_u32_le(&self.data, pos);
            pos += 4;
            for _ in 0..n {
                let h = read_u64_le(&self.data, pos);
                let k = read_i32_le(&self.data, pos + 8);
                map.insert(k, h);
                pos += 12;
            }
        }
        map
    }

    pub fn lookup(&self, hash: u64, expected_text: Option<&str>) -> Option<i32> {
        let bi = (hash % (self.capacity as u64)) as usize;
        let off_pos = (self.hash_offset_start - BASE_OFFSET) + bi * 4;
        let p = read_u32_le(&self.data, off_pos) as usize;
        if p == 0 {
            return None;
        }
        let mut pos = p - BASE_OFFSET;
        let n = read_u32_le(&self.data, pos);
        pos += 4;
        for _ in 0..n {
            let h = read_u64_le(&self.data, pos);
            let k = read_i32_le(&self.data, pos + 8);
            if h == hash {
                if let Some(exp) = expected_text {
                    if self.get_string(k).as_deref() == Some(exp) {
                        return Some(k);
                    }
                } else {
                    return Some(k);
                }
            }
            pos += 12;
        }
        None
    }

    pub fn enumerate_all_hash_entries(&self) -> Vec<(u64, i32)> {
        let mut items = Vec::with_capacity(self.count);
        for bi in 0..self.capacity {
            let off_pos = (self.hash_offset_start - BASE_OFFSET) + bi * 4;
            let p = read_u32_le(&self.data, off_pos) as usize;
            if p == 0 {
                continue;
            }
            let mut pos = p - BASE_OFFSET;
            let n = read_u32_le(&self.data, pos);
            pos += 4;
            for _ in 0..n {
                let h = read_u64_le(&self.data, pos);
                let k = read_i32_le(&self.data, pos + 8);
                items.push((h, k));
                pos += 12;
            }
        }
        items
    }
}

#[allow(dead_code)]
pub struct PoolRebuildResult {
    pub encrypted_bytes: Vec<u8>,
    pub source_key_count: usize,
    pub target_key_count: usize,
    pub added_string_count: usize,
    pub new_capacity: u32,
    pub hash_padding_bytes: usize,
    pub original_crc32: u32,
}

fn mod_pow(mut base: u128, mut exp: u64, modu: u128) -> u128 {
    let mut res = 1u128;
    base %= modu;
    while exp > 0 {
        if (exp & 1) != 0 {
            res = (res * base) % modu;
        }
        exp >>= 1;
        if exp > 0 {
            base = (base * base) % modu;
        }
    }
    res
}

fn is_prime(n: i64) -> bool {
    if n < 2 {
        return false;
    }
    let small = [2i64, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37];
    for &p in &small {
        if n == p {
            return true;
        }
        if n % p == 0 {
            return false;
        }
    }
    let mut d = (n - 1) as u64;
    let mut s = 0u32;
    while (d & 1) == 0 {
        d >>= 1;
        s += 1;
    }
    let nu = n as u128;
    for &a in &small {
        if a >= n {
            break;
        }
        let mut x = mod_pow(a as u128, d, nu);
        if x == 1 || x == nu - 1 {
            continue;
        }
        let mut witness = true;
        for _ in 0..s.saturating_sub(1) {
            x = (x * x) % nu;
            if x == nu - 1 {
                witness = false;
                break;
            }
        }
        if witness {
            return false;
        }
    }
    true
}

fn choose_max_prime_capacity(
    unique_hashes: &[u64],
    hash_total: i64,
    min_padding: i64,
    min_cap: i64,
) -> Result<u32, String> {
    let entry_count = unique_hashes.len() as i64;
    let limit = hash_total - min_padding;
    let fixed_bytes = 24 + 12 * entry_count;
    let min_occupied = if unique_hashes.is_empty() { 0 } else { 1 };
    if limit < fixed_bytes + 4 * min_cap + 4 * min_occupied {
        return Err(format!(
            "VStringPool hash space insufficient (hash_total={hash_total}, fixed={fixed_bytes})"
        ));
    }

    let hi = (limit - fixed_bytes) / 4 - min_occupied;
    if hi < min_cap {
        return Err("VStringPool cannot find prime capacity".to_string());
    }

    let budget_words = (limit - fixed_bytes) / 4;
    let n_double = unique_hashes.len() as f64;
    let mut lo_est = min_cap;
    let mut hi_est = hi;
    while lo_est < hi_est {
        let mid = (lo_est + hi_est + 1) / 2;
        let est_occ = (mid as f64) * (1.0 - (-n_double / (mid as f64)).exp());
        if (mid as f64) + est_occ <= budget_words as f64 {
            lo_est = mid;
        } else {
            hi_est = mid - 1;
        }
    }
    let start_cand = hi.min(lo_est + 8192);
    let mut bits = vec![0u64; ((start_cand + 64) / 64) as usize];

    let mut fits = |cap: i64| -> bool {
        let allowed_occ = budget_words - cap;
        if allowed_occ <= 0 {
            return unique_hashes.is_empty();
        }
        if allowed_occ >= unique_hashes.len() as i64 {
            return true;
        }
        let words = ((cap + 63) / 64) as usize;
        bits[..words].fill(0);
        let mut occupied_count = 0i64;
        let u_cap = cap as u64;
        for &h in unique_hashes {
            let bi = (h % u_cap) as usize;
            let w = bi >> 6;
            let mask = 1u64 << (bi & 63);
            if (bits[w] & mask) == 0 {
                bits[w] |= mask;
                occupied_count += 1;
                if occupied_count > allowed_occ {
                    return false;
                }
            }
        }
        true
    };

    let mut cand = if (start_cand & 1) != 0 {
        start_cand
    } else {
        start_cand - 1
    };
    while cand >= min_cap {
        if is_prime(cand) && fits(cand) {
            return Ok(cand as u32);
        }
        cand -= 2;
    }
    Err("Failed to find prime capacity fitting VStringPool budget".to_string())
}

/// Low-peak-RAM VStringPool rebuilder: drops `source_pool` & temporary tables phase-by-phase,
/// uses flat counting sort (no 65k BTreeMap Vecs), encodes in-place into one buffer, and verifies
/// header invariants with a 44-byte range decode instead of a 134 MB full-file clone.
pub fn rebuild_fixed_size_owned(
    orig_crc: u32,
    orig_header: &[u8; mmap_codec::HEADER_SIZE],
    source_pool: VStringPool,
    in_place_replacements: &HashMap<i32, String>,
    additions: &[(String, u64)],
) -> Result<PoolRebuildResult, String> {
    mmap_codec::validate_header(orig_header)?;
    let orig_count = source_pool.count;
    let new_count = orig_count + additions.len();
    let desired_plain_len = source_pool.data.len();

    let mut all_entries = source_pool.enumerate_all_hash_entries();
    for (i, &(_, h)) in additions.iter().enumerate() {
        all_entries.push((h, (orig_count + i) as i32));
    }

    let string_start = read_u32_le(&source_pool.data, source_pool.hash_size + 12) as usize;
    let old_str_payload_start = string_start - BASE_OFFSET;
    let old_off_base = source_pool.offset_start - BASE_OFFSET;

    // Phase 1: Build string payload (reclaiming replaced JP bytes) then IMMEDIATELY drop `source_pool`!
    let mut new_str_payload: Vec<u8>;
    let mut orig_rel_offsets: Vec<u32>;
    if in_place_replacements.is_empty() {
        new_str_payload = source_pool.data[old_str_payload_start..].to_vec();
        orig_rel_offsets = Vec::with_capacity(orig_count);
        for i in 0..orig_count {
            let old_off = read_u32_le(&source_pool.data, old_off_base + i * 4) as usize;
            orig_rel_offsets.push((old_off - string_start) as u32);
        }
    } else {
        new_str_payload = Vec::with_capacity(source_pool.data.len() - old_str_payload_start + 4 * 1024 * 1024);
        orig_rel_offsets = Vec::with_capacity(orig_count);
        let mut reused_old_off: HashMap<usize, u32> = HashMap::with_capacity(orig_count);
        for i in 0..orig_count {
            if let Some(new_text) = in_place_replacements.get(&(i as i32)) {
                let rel = new_str_payload.len() as u32;
                let utf8 = new_text.as_bytes();
                new_str_payload.extend_from_slice(&(utf8.len() as i32).to_le_bytes());
                new_str_payload.extend_from_slice(utf8);
                orig_rel_offsets.push(rel);
            } else {
                let old_abs = (read_u32_le(&source_pool.data, old_off_base + i * 4) as usize) - BASE_OFFSET;
                if let Some(&rel) = reused_old_off.get(&old_abs) {
                    orig_rel_offsets.push(rel);
                } else {
                    let rel = new_str_payload.len() as u32;
                    let byte_len = read_i32_le(&source_pool.data, old_abs);
                    new_str_payload.extend_from_slice(&byte_len.to_le_bytes());
                    if byte_len > 0 {
                        let start = old_abs + 4;
                        new_str_payload.extend_from_slice(&source_pool.data[start..start + byte_len as usize]);
                    }
                    reused_old_off.insert(old_abs, rel);
                    orig_rel_offsets.push(rel);
                }
            }
        }
        drop(reused_old_off);
    }
    drop(source_pool);

    let mut added_rel_offsets = Vec::with_capacity(additions.len());
    for (text, _) in additions {
        added_rel_offsets.push(new_str_payload.len() as u32);
        let utf8 = text.as_bytes();
        new_str_payload.extend_from_slice(&(utf8.len() as i32).to_le_bytes());
        new_str_payload.extend_from_slice(utf8);
    }

    let string_total = 20 + 4 * new_count + new_str_payload.len();
    if string_total >= desired_plain_len {
        return Err(format!(
            "VStringPool strings exceed original vstring.bytes size (need {} extra bytes)",
            string_total - desired_plain_len
        ));
    }
    let hash_total = (desired_plain_len - string_total) as i64;

    let mut unique_hashes: Vec<u64> = all_entries.iter().map(|&(h, _)| h).collect();
    unique_hashes.sort_unstable();
    unique_hashes.dedup();
    let dup_entry_bytes = 12 * ((all_entries.len() - unique_hashes.len()) as i64);
    let cap = choose_max_prime_capacity(&unique_hashes, hash_total - dup_entry_bytes, 4, 65521)?;
    drop(unique_hashes);

    // Phase 2: Flat 2-pass counting sort into contiguous hash buckets (zero 65k BTreeMap/Vec allocations!)
    let cap_u = cap as usize;
    let mut counts = vec![0u32; cap_u];
    for &(h, _) in &all_entries {
        counts[(h % (cap as u64)) as usize] += 1;
    }
    let mut non_empty = 0usize;
    let mut starts = vec![0usize; cap_u];
    let mut cursor = 0usize;
    for bi in 0..cap_u {
        starts[bi] = cursor;
        let c = counts[bi] as usize;
        if c > 0 { non_empty += 1; cursor += c; }
    }
    let mut sorted = vec![(0u64, 0i32); all_entries.len()];
    let mut write_pos = starts.clone();
    for &(h, k) in &all_entries {
        let bi = (h % (cap as u64)) as usize;
        sorted[write_pos[bi]] = (h, k);
        write_pos[bi] += 1;
    }
    drop(all_entries);
    drop(write_pos);

    let hash_start = (BASE_OFFSET as u32) + 24 + 4 * cap;
    let mut bucket_offsets = vec![0u32; cap_u];
    let mut hash_payload = Vec::with_capacity(sorted.len() * 12 + non_empty * 4);
    for bi in 0..cap_u {
        let c = counts[bi] as usize;
        if c == 0 { continue; }
        bucket_offsets[bi] = hash_start + (hash_payload.len() as u32);
        hash_payload.extend_from_slice(&(c as u32).to_le_bytes());
        let s0 = starts[bi];
        for &(h, k) in &sorted[s0..s0 + c] {
            hash_payload.extend_from_slice(&h.to_le_bytes());
            hash_payload.extend_from_slice(&k.to_le_bytes());
        }
    }
    drop(sorted);
    drop(counts);
    drop(starts);

    let used_hash_bytes = 24 + 4 * cap_u + hash_payload.len();
    let padding = (hash_total as usize)
        .checked_sub(used_hash_bytes)
        .filter(|&p| p >= 4)
        .ok_or_else(|| "VStringPool hash padding < 4 bytes".to_string())?;

    // Phase 3: Single-buffer assembly + in-place XOR encode (eliminates duplicate 134 MB plain+encrypted copies!)
    let mut candidate = vec![0u8; mmap_codec::HEADER_SIZE + desired_plain_len];
    candidate[..mmap_codec::HEADER_SIZE].copy_from_slice(orig_header);
    {
        let plain = &mut candidate[mmap_codec::HEADER_SIZE..];
        let mut p = 0usize;
        let write_u32 = |v: u32, buf: &mut [u8], pos: &mut usize| {
            buf[*pos..*pos + 4].copy_from_slice(&v.to_le_bytes());
            *pos += 4;
        };

        write_u32(hash_total as u32, plain, &mut p);
        write_u32(BASE_OFFSET as u32, plain, &mut p);
        write_u32((BASE_OFFSET + 24) as u32, plain, &mut p);
        write_u32(hash_start, plain, &mut p);
        write_u32(cap, plain, &mut p);
        write_u32(new_count as u32, plain, &mut p);

        for &off in &bucket_offsets {
            write_u32(off, plain, &mut p);
        }
        plain[p..p + hash_payload.len()].copy_from_slice(&hash_payload);
        p = hash_total as usize;

        let new_string_start = (BASE_OFFSET as u32) + (hash_total as u32) + 20 + 4 * (new_count as u32);

        write_u32(string_total as u32, plain, &mut p);
        write_u32((BASE_OFFSET as u32) + (hash_total as u32), plain, &mut p);
        write_u32((BASE_OFFSET as u32) + (hash_total as u32) + 20, plain, &mut p);
        write_u32(new_string_start, plain, &mut p);
        write_u32(new_count as u32, plain, &mut p);

        for &rel in &orig_rel_offsets {
            write_u32(new_string_start + rel, plain, &mut p);
        }
        for &rel in &added_rel_offsets {
            write_u32(new_string_start + rel, plain, &mut p);
        }
        plain[p..p + new_str_payload.len()].copy_from_slice(&new_str_payload);
        p += new_str_payload.len();

        if p != desired_plain_len {
            return Err(format!(
                "VStringPool rebuild internal length mismatch: {p} != {desired_plain_len}"
            ));
        }
    }
    drop(hash_payload);
    drop(bucket_offsets);
    drop(orig_rel_offsets);
    drop(added_rel_offsets);
    drop(new_str_payload);

    mmap_codec::xor_slice_in_place(&mut candidate[mmap_codec::HEADER_SIZE..], mmap_codec::HEADER_SIZE)?;
    let fixup_offset = mmap_codec::HEADER_SIZE + used_hash_bytes;
    if !super::crc32::patch_crc32(&mut candidate, orig_crc, fixup_offset)? {
        return Err("VStringPool CRC32 balancing failed".to_string());
    }

    // Phase 4: Zero-allocation 44-byte header roundtrip verification (instead of 134 MB decode!)
    let h_hdr = mmap_codec::decode_range(&candidate, 0, 24)?;
    let chk_hash_total = read_u32_le(&h_hdr, 0) as usize;
    let chk_base = read_u32_le(&h_hdr, 4) as usize;
    let chk_cap = read_u32_le(&h_hdr, 16) as usize;
    let s_hdr = mmap_codec::decode_range(&candidate, chk_hash_total, 20)?;
    let chk_str_total = read_u32_le(&s_hdr, 0) as usize;
    let chk_count = read_u32_le(&s_hdr, 16) as usize;
    if chk_base != BASE_OFFSET || chk_hash_total + chk_str_total != desired_plain_len || chk_count != new_count || chk_cap != cap as usize {
        return Err("VStringPool roundtrip verification failed".to_string());
    }

    Ok(PoolRebuildResult {
        encrypted_bytes: candidate,
        source_key_count: orig_count,
        target_key_count: new_count,
        added_string_count: additions.len(),
        new_capacity: cap,
        hash_padding_bytes: padding,
        original_crc32: orig_crc,
    })
}

#[allow(dead_code)]
pub fn rebuild_fixed_size(
    original_encrypted: &[u8],
    source_pool: &VStringPool,
    in_place_replacements: &HashMap<i32, String>,
    additions: &[(String, u64)],
) -> Result<PoolRebuildResult, String> {
    let orig_crc = super::crc32::compute(original_encrypted);
    let orig_header: [u8; mmap_codec::HEADER_SIZE] = original_encrypted
        .get(..mmap_codec::HEADER_SIZE)
        .ok_or_else(|| "VStringPool header too short".to_string())?
        .try_into()
        .map_err(|_| "Invalid header length".to_string())?;
    let cloned = VStringPool::parse(source_pool.data.clone())?;
    rebuild_fixed_size_owned(orig_crc, &orig_header, cloned, in_place_replacements, additions)
}
