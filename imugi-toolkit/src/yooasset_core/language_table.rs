use super::mmap_codec;
use std::collections::BTreeMap;

const TABLE_MAGIC: &[u8; 8] = b"LRGB1001";

#[derive(Debug, Clone)]
pub struct LanguageTableRow {
    pub id: i64,
    pub vstring_key: u32,
    pub value_offset_in_plain: usize,
}

#[derive(Debug)]
pub struct TableIndex {
    pub base_tables: BTreeMap<String, u32>,
    pub lang_tables: BTreeMap<String, BTreeMap<String, u32>>,
}

#[inline]
fn read_u32_le(buf: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(buf[off..off + 4].try_into().unwrap())
}

#[inline]
fn read_u32_be(buf: &[u8], off: usize) -> u32 {
    u32::from_be_bytes(buf[off..off + 4].try_into().unwrap())
}

#[inline]
fn read_i64_le(buf: &[u8], off: usize) -> i64 {
    i64::from_le_bytes(buf[off..off + 8].try_into().unwrap())
}

pub fn read_index(plain: &[u8]) -> Result<TableIndex, String> {
    let mut i = 0usize;
    let read_u32 = |pos: &mut usize| -> Result<u32, String> {
        let s = plain
            .get(*pos..*pos + 4)
            .ok_or_else(|| "EOF reading u32 in table index".to_string())?;
        *pos += 4;
        Ok(u32::from_le_bytes(s.try_into().unwrap()))
    };
    let read_str = |pos: &mut usize| -> Result<String, String> {
        let n = read_u32(pos)? as usize;
        let s = plain
            .get(*pos..*pos + n)
            .ok_or_else(|| "EOF reading string in table index".to_string())?;
        *pos += n;
        String::from_utf8(s.to_vec()).map_err(|e| format!("Invalid UTF-8 in table index: {e}"))
    };

    let base_count = read_u32(&mut i)?;
    let mut base_tables = BTreeMap::new();
    for _ in 0..base_count {
        let name = read_str(&mut i)?;
        let off = read_u32(&mut i)?;
        base_tables.insert(name, off);
    }

    let lang_count = read_u32(&mut i)?;
    let mut lang_tables = BTreeMap::new();
    for _ in 0..lang_count {
        let lang = read_str(&mut i)?;
        let tbl_count = read_u32(&mut i)?;
        let mut dict = BTreeMap::new();
        for _ in 0..tbl_count {
            let tbl_name = read_str(&mut i)?;
            let off = read_u32(&mut i)?;
            dict.insert(tbl_name, off);
        }
        lang_tables.insert(lang, dict);
    }

    Ok(TableIndex {
        base_tables,
        lang_tables,
    })
}

pub fn read_rows(plain: &[u8], physical_offset: u32) -> Result<Vec<LanguageTableRow>, String> {
    let off = (physical_offset as usize)
        .checked_sub(mmap_codec::HEADER_SIZE)
        .ok_or_else(|| format!("Invalid physical offset: {physical_offset}"))?;
    let payload_len = read_u32_le(plain, off) as usize;
    let start = off + 4;
    let t = plain
        .get(start..start + payload_len)
        .ok_or_else(|| format!("Table payload out of bounds at offset {physical_offset}"))?;

    if &t[..8] != TABLE_MAGIC {
        return Err(format!("Invalid LRGB1001 magic at offset {physical_offset}"));
    }

    let col = read_u32_be(t, 8);
    let row = read_u32_be(t, 12);
    if col != 2 {
        return Err(format!("Unexpected column count: {col}"));
    }

    let mut sum_lens = 0usize;
    for k in 0..4 {
        sum_lens += read_u32_be(t, 16 + k * 4) as usize;
    }

    let mut pos = 36 + sum_lens;
    let stride = read_u32_le(t, pos);
    let id_bytes = read_u32_le(t, pos + 4) as usize;
    if stride != 12 && row != 3 {
        return Err(format!("Unexpected row stride={stride}, row={row}"));
    }

    pos += 8 + id_bytes;
    let data_row_count = row.saturating_sub(3) as usize;
    let mut rows = Vec::with_capacity(data_row_count);
    for _ in 0..data_row_count {
        let id = read_i64_le(t, pos);
        let vstring_key = read_u32_le(t, pos + 8);
        rows.push(LanguageTableRow {
            id,
            vstring_key,
            value_offset_in_plain: start + pos + 8,
        });
        pos += 12;
    }
    if pos != payload_len {
        return Err(format!("LanguageTable end mismatch: {pos} != {payload_len}"));
    }
    Ok(rows)
}

#[allow(dead_code)]
pub struct TablePatchResult {
    pub encrypted_bytes: Vec<u8>,
    pub total_rows: usize,
    pub replaced_rows: usize,
    pub entry_pair_swaps: usize,
    pub permutation_rank: usize,
    pub original_crc32: u32,
}

pub fn patch_table_with_crc(
    original_encrypted: &[u8],
    source_plain: &[u8],
    key_replacements: &std::collections::HashMap<String, std::collections::HashMap<i64, u32>>,
    target_lang: &str,
) -> Result<TablePatchResult, String> {
    let orig_crc = super::crc32::compute(original_encrypted);
    let mut plain = source_plain.to_vec();
    let orig_index = read_index(source_plain)?;
    let lang_dict = orig_index
        .lang_tables
        .get(target_lang)
        .ok_or_else(|| format!("Language '{target_lang}' not found in table_data.bytes"))?;

    let mut total_rows = 0usize;
    let mut replaced_rows = 0usize;
    for (table_name, &phys_off) in lang_dict {
        let rows = read_rows(&plain, phys_off)?;
        total_rows += rows.len();
        let Some(row_map) = key_replacements.get(table_name) else {
            continue;
        };
        for r in rows {
            if let Some(&new_key) = row_map.get(&r.id) {
                if new_key != r.vstring_key {
                    plain[r.value_offset_in_plain..r.value_offset_in_plain + 4]
                        .copy_from_slice(&new_key.to_le_bytes());
                    replaced_rows += 1;
                }
            }
        }
    }

    let base_entry_count = read_u32_le(&plain, 0) as usize;
    let mut pos = 4usize;
    let mut entries = Vec::with_capacity(base_entry_count);
    for _ in 0..base_entry_count {
        let start = pos;
        let str_len = read_u32_le(&plain, pos) as usize;
        pos += 4 + str_len + 4;
        entries.push((start, pos));
    }

    let swap_limit = 192.min(entries.len().saturating_sub(1));
    let mut swaps = Vec::with_capacity(swap_limit / 2);
    let mut i = 0usize;
    while i + 1 < swap_limit {
        let a = entries[i].0;
        let m = entries[i].1;
        let b = entries[i + 1].1;
        let mut repl = vec![0u8; b - a];
        repl[..b - m].copy_from_slice(&plain[m..b]);
        repl[b - m..].copy_from_slice(&plain[a..m]);
        swaps.push((a, b, repl));
        i += 2;
    }

    let mut candidate =
        mmap_codec::encode(&plain, &original_encrypted[..mmap_codec::HEADER_SIZE])?;
    let base_crc = super::crc32::compute(&candidate);
    let mut cols = Vec::with_capacity(swaps.len());
    for (a, b, repl) in &swaps {
        let mut diff = vec![0u8; b - a];
        for k in 0..diff.len() {
            diff[k] = plain[a + k] ^ repl[k];
        }
        let tail_len = (candidate.len() - (mmap_codec::HEADER_SIZE + b)) as u64;
        cols.push(super::crc32::compute_delta(&diff, tail_len));
    }

    let (mask, rank) = super::crc32::solve_columns(&cols, orig_crc ^ base_crc)?;
    let mut swapped_count = 0usize;
    for (idx, (a, _, repl)) in swaps.iter().enumerate() {
        if ((mask >> idx) & 1) != 0 {
            plain[*a..*a + repl.len()].copy_from_slice(repl);
            swapped_count += 1;
        }
    }

    let after_index = read_index(&plain)?;
    if after_index.base_tables != orig_index.base_tables {
        return Err("LanguageTable index verification failed after CRC swaps".to_string());
    }

    candidate = mmap_codec::encode(&plain, &original_encrypted[..mmap_codec::HEADER_SIZE])?;
    if candidate.len() != original_encrypted.len() || super::crc32::compute(&candidate) != orig_crc {
        return Err("LanguageTable final CRC32 verification failed".to_string());
    }

    Ok(TablePatchResult {
        encrypted_bytes: candidate,
        total_rows,
        replaced_rows,
        entry_pair_swaps: swapped_count,
        permutation_rank: rank,
        original_crc32: orig_crc,
    })
}
