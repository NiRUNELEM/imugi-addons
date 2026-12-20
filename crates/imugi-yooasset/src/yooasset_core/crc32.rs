use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::OnceLock;

const POLY: u32 = 0xEDB88320;

struct Tables {
    t: [[u32; 256]; 8],
    step_matrix: GF2Mat,
    base_cols: [u32; 32],
}

#[derive(Clone, Copy)]
struct GF2Mat {
    cols: [u32; 32],
}

impl GF2Mat {
    fn identity() -> Self {
        let mut cols = [0u32; 32];
        for (i, col) in cols.iter_mut().enumerate() {
            *col = 1u32 << i;
        }
        Self { cols }
    }

    fn apply(&self, mut v: u32) -> u32 {
        let mut r = 0u32;
        while v != 0 {
            let bit = v.trailing_zeros() as usize;
            r ^= self.cols[bit];
            v &= v - 1;
        }
        r
    }

    fn mul(&self, other: &Self) -> Self {
        let mut cols = [0u32; 32];
        for i in 0..32 {
            cols[i] = self.apply(other.cols[i]);
        }
        Self { cols }
    }

    fn power(&self, mut n: u64) -> Self {
        let mut r = Self::identity();
        let mut b = *self;
        while n > 0 {
            if (n & 1) != 0 {
                r = r.mul(&b);
            }
            n >>= 1;
            if n > 0 {
                b = b.mul(&b);
            }
        }
        r
    }
}

fn tables() -> &'static Tables {
    static TABLES: OnceLock<Tables> = OnceLock::new();
    TABLES.get_or_init(|| {
        let mut t = [[0u32; 256]; 8];
        for (i, slot) in t[0].iter_mut().enumerate() {
            let mut c = i as u32;
            for _ in 0..8 {
                c = (c >> 1) ^ if (c & 1) != 0 { POLY } else { 0 };
            }
            *slot = c;
        }
        for s in 1..8 {
            for i in 0..256 {
                let prev = t[s - 1][i];
                t[s][i] = (prev >> 8) ^ t[0][(prev & 0xFF) as usize];
            }
        }

        let mut step_cols = [0u32; 32];
        for (i, slot) in step_cols.iter_mut().enumerate() {
            let state = 1u32 << i;
            *slot = (state >> 8) ^ t[0][(state & 0xFF) as usize];
        }
        let step_matrix = GF2Mat { cols: step_cols };

        let t1 = step_matrix;
        let t2 = t1.mul(&t1);
        let t3 = t2.mul(&t1);
        let pows = [t3, t2, t1, GF2Mat::identity()];
        let mut base_cols = [0u32; 32];
        for i in 0..32 {
            base_cols[i] = pows[i / 8].apply(t[0][1usize << (i % 8)]);
        }

        Tables {
            t,
            step_matrix,
            base_cols,
        }
    })
}

pub fn update(mut crc: u32, data: &[u8]) -> u32 {
    let t = &tables().t;
    let t0 = &t[0];
    let mut p = 0;
    let len = data.len();
    while p + 8 <= len {
        let lo = u32::from_le_bytes(data[p..p + 4].try_into().unwrap());
        let hi = u32::from_le_bytes(data[p + 4..p + 8].try_into().unwrap());
        crc ^= lo;
        crc = t[7][(crc & 0xFF) as usize]
            ^ t[6][((crc >> 8) & 0xFF) as usize]
            ^ t[5][((crc >> 16) & 0xFF) as usize]
            ^ t[4][((crc >> 24) & 0xFF) as usize]
            ^ t[3][(hi & 0xFF) as usize]
            ^ t[2][((hi >> 8) & 0xFF) as usize]
            ^ t[1][((hi >> 16) & 0xFF) as usize]
            ^ t[0][((hi >> 24) & 0xFF) as usize];
        p += 8;
    }
    while p < len {
        crc = t0[((crc ^ data[p] as u32) & 0xFF) as usize] ^ (crc >> 8);
        p += 1;
    }
    crc
}

pub fn compute(data: &[u8]) -> u32 {
    update(0xFFFFFFFF, data) ^ 0xFFFFFFFF
}

pub fn compute_raw(data: &[u8]) -> u32 {
    update(0, data)
}

pub fn compute_delta(diff_bytes: &[u8], tail_len: u64) -> u32 {
    let raw = compute_raw(diff_bytes);
    if tail_len == 0 {
        raw
    } else {
        tables().step_matrix.power(tail_len).apply(raw)
    }
}

pub fn compute_range(path: &Path, offset: u64, mut length: u64) -> Result<u32, String> {
    let f = File::open(path).map_err(|e| format!("Failed to open {}: {e}", path.display()))?;
    let file_len = f
        .metadata()
        .map_err(|e| format!("Failed to stat {}: {e}", path.display()))?
        .len();
    if offset > file_len || length > file_len - offset {
        return Err("CRC32 range out of bounds".to_string());
    }
    let mut reader = BufReader::with_capacity(1024 * 1024, f);
    reader
        .seek(SeekFrom::Start(offset))
        .map_err(|e| format!("Seek error: {e}"))?;
    let mut buf = vec![0u8; 1024 * 1024];
    let mut c = 0xFFFFFFFFu32;
    while length > 0 {
        let to_read = (buf.len() as u64).min(length) as usize;
        let n = reader
            .read(&mut buf[..to_read])
            .map_err(|e| format!("Read error: {e}"))?;
        if n == 0 {
            return Err("Unexpected EOF while computing CRC32".to_string());
        }
        c = update(c, &buf[..n]);
        length -= n as u64;
    }
    Ok(c ^ 0xFFFFFFFF)
}

pub fn compute_file(path: &Path) -> Result<u32, String> {
    let len = path
        .metadata()
        .map_err(|e| format!("Failed to stat {}: {e}", path.display()))?
        .len();
    compute_range(path, 0, len)
}

fn apply_cols(cols: &[u32; 32], mut v: u32) -> u32 {
    let mut r = 0u32;
    while v != 0 {
        let bit = v.trailing_zeros() as usize;
        r ^= cols[bit];
        v &= v - 1;
    }
    r
}

pub fn solve_linear32(mat_cols: &[u32; 32], rhs: u32) -> Option<u32> {
    let mut rows = [0u64; 32];
    for (r, row_slot) in rows.iter_mut().enumerate() {
        let mut mask = 0u64;
        for (c, &col_val) in mat_cols.iter().enumerate() {
            if ((col_val >> r) & 1) != 0 {
                mask |= 1u64 << c;
            }
        }
        if ((rhs >> r) & 1) != 0 {
            mask |= 1u64 << 32;
        }
        *row_slot = mask;
    }

    let mut where_col = [-1i32; 32];
    let mut row = 0usize;
    for (col, where_slot) in where_col.iter_mut().enumerate() {
        let bit = 1u64 << col;
        let piv = rows[row..]
            .iter()
            .position(|&rw| (rw & bit) != 0)
            .map(|rel| row + rel);
        let Some(piv_r) = piv else { continue };
        rows.swap(row, piv_r);
        let piv_row = rows[row];
        for (r, rw) in rows.iter_mut().enumerate() {
            if r != row && (*rw & bit) != 0 {
                *rw ^= piv_row;
            }
        }
        *where_slot = row as i32;
        row += 1;
    }

    let mut x = 0u32;
    for (col, &w) in where_col.iter().enumerate() {
        if w >= 0 && ((rows[w as usize] >> 32) & 1) != 0 {
            x |= 1u32 << col;
        }
    }

    if apply_cols(mat_cols, x) == rhs {
        Some(x)
    } else {
        None
    }
}

pub fn patch_crc32(data: &mut [u8], target_crc: u32, pos: usize) -> Result<bool, String> {
    if pos + 4 > data.len() {
        return Err(format!("patch_crc32 pos {} out of bounds (len={})", pos, data.len()));
    }
    let tbl = tables();
    let tail_len = (data.len() - pos - 4) as u64;
    let t_tail = tbl.step_matrix.power(tail_len);
    let mut cols = [0u32; 32];
    for i in 0..32 {
        cols[i] = t_tail.apply(tbl.base_cols[i]);
    }

    let cur_crc = compute(data);
    let saved = u32::from_le_bytes(data[pos..pos + 4].try_into().unwrap());
    let rhs = target_crc ^ cur_crc;
    let Some(delta) = solve_linear32(&cols, rhs) else {
        return Ok(false);
    };
    data[pos..pos + 4].copy_from_slice(&(saved ^ delta).to_le_bytes());
    Ok(compute(data) == target_crc)
}

pub fn solve_columns(cols: &[u32], mut rhs: u32) -> Result<(u128, usize), String> {
    if cols.len() > 128 {
        return Err("solve_columns supports at most 128 candidate columns".to_string());
    }
    let mut basis_val = [0u32; 32];
    let mut basis_mask = [0u128; 32];
    let mut rank = 0usize;

    for (i, &c) in cols.iter().enumerate() {
        let mut val = c;
        let mut mask = 1u128 << i;
        while val != 0 {
            let bit = 31 - val.leading_zeros() as usize;
            if basis_val[bit] == 0 {
                basis_val[bit] = val;
                basis_mask[bit] = mask;
                rank += 1;
                break;
            }
            val ^= basis_val[bit];
            mask ^= basis_mask[bit];
        }
    }

    let mut result = 0u128;
    while rhs != 0 {
        let bit = 31 - rhs.leading_zeros() as usize;
        if basis_val[bit] == 0 {
            return Err("CRC32 linear basis is not full rank; cannot balance".to_string());
        }
        rhs ^= basis_val[bit];
        result ^= basis_mask[bit];
    }
    Ok((result, rank))
}
