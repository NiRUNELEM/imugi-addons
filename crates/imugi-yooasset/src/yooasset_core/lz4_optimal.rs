use super::lz4_codec::{write_last_literals, LAST_LITERALS, MAX_DISTANCE, MF_LIMIT, MIN_MATCH};

#[inline]
fn read_u32_le(s: &[u8], pos: usize) -> u32 {
    u32::from_le_bytes(s[pos..pos + 4].try_into().unwrap())
}

#[inline]
fn read_u64_le(s: &[u8], pos: usize) -> u64 {
    u64::from_le_bytes(s[pos..pos + 8].try_into().unwrap())
}

pub fn compress_block_optimal(src: &[u8]) -> Vec<u8> {
    let n = src.len();
    if n == 0 {
        return Vec::new();
    }
    if n < MF_LIMIT {
        let mut small = vec![0u8; n + 2];
        let sop = write_last_literals(src, 0, n, &mut small, 0);
        small.truncate(sop);
        return small;
    }

    const OPT_HASH_BITS: usize = 16;
    const OPT_HASH_SIZE: usize = 1 << OPT_HASH_BITS;
    const OPT_MAX_CHAIN4: usize = 1024;
    const OPT_MAX_CHAIN8: usize = 2048;
    const OPT_MAX_CHAIN16: usize = 2048;

    let mut head4 = vec![-1i32; OPT_HASH_SIZE];
    let mut head8 = vec![-1i32; OPT_HASH_SIZE];
    let mut head16 = vec![-1i32; OPT_HASH_SIZE];
    let mut prev4 = vec![-1i32; n];
    let mut prev8 = vec![-1i32; n];
    let mut prev16 = vec![-1i32; n];

    let hash4_opt = |s: &[u8], pos: usize| -> usize {
        ((read_u32_le(s, pos).wrapping_mul(2654435761)) >> (32 - OPT_HASH_BITS)) as usize
    };
    let hash8_opt = |s: &[u8], pos: usize| -> usize {
        ((read_u64_le(s, pos).wrapping_mul(11400714819323198485)) >> (64 - OPT_HASH_BITS)) as usize
    };
    let hash16_opt = |s: &[u8], pos: usize| -> usize {
        let lo = read_u64_le(s, pos);
        let hi = read_u64_le(s, pos + 8);
        (((lo.wrapping_mul(11400714819323198485)) ^ (hi.wrapping_mul(14029467366897019727)))
            >> (64 - OPT_HASH_BITS)) as usize
    };
    let measure_match = |s: &[u8], a: usize, b: usize, max_l: usize| -> usize {
        let mut l = 0usize;
        while l + 8 <= max_l && read_u64_le(s, a + l) == read_u64_le(s, b + l) {
            l += 8;
        }
        while l < max_l && s[a + l] == s[b + l] {
            l += 1;
        }
        l
    };

    let match_limit = n - LAST_LITERALS;
    let mf_limit = n - MF_LIMIT;
    let mut best_len = vec![0u32; n];
    let mut best_off = vec![0u16; n];

    for i in 0..=mf_limit {
        let min_pos = i.saturating_sub(MAX_DISTANCE) as i32;
        let max_l = match_limit - i;
        let mut b_len = 0usize;
        let mut b_pos = -1i32;

        let h4 = hash4_opt(src, i);
        let cur4 = head4[h4];
        prev4[i] = cur4;
        head4[h4] = i as i32;

        let mut cur8 = -1i32;
        if i + 8 <= match_limit {
            let h8 = hash8_opt(src, i);
            cur8 = head8[h8];
            prev8[i] = cur8;
            head8[h8] = i as i32;
        }

        let mut cur16 = -1i32;
        if i + 16 <= match_limit {
            let h16 = hash16_opt(src, i);
            cur16 = head16[h16];
            prev16[i] = cur16;
            head16[h16] = i as i32;
        }

        if cur16 >= min_pos {
            let t_lo = read_u64_le(src, i);
            let t_hi = read_u64_le(src, i + 8);
            let mut steps = 0usize;
            let mut cur = cur16;
            while cur >= min_pos && steps < OPT_MAX_CHAIN16 && b_len < max_l {
                let cu = cur as usize;
                if read_u64_le(src, cu) == t_lo && read_u64_le(src, cu + 8) == t_hi {
                    let l = 16 + measure_match(src, cu + 16, i + 16, max_l - 16);
                    if l > b_len {
                        b_len = l;
                        b_pos = cur;
                    }
                }
                cur = prev16[cu];
                steps += 1;
            }
        }

        if cur8 >= min_pos && b_len < max_l {
            let t8 = read_u64_le(src, i);
            let mut steps = 0usize;
            let mut cur = cur8;
            while cur >= min_pos && steps < OPT_MAX_CHAIN8 && b_len < max_l {
                let cu = cur as usize;
                if read_u64_le(src, cu) == t8 {
                    let l = 8 + measure_match(src, cu + 8, i + 8, max_l - 8);
                    if l > b_len {
                        b_len = l;
                        b_pos = cur;
                    }
                }
                cur = prev8[cu];
                steps += 1;
            }
        }

        if cur4 >= min_pos && b_len < max_l {
            let t4 = read_u32_le(src, i);
            let mut steps = 0usize;
            let mut cur = cur4;
            while cur >= min_pos && steps < OPT_MAX_CHAIN4 && b_len < max_l {
                let cu = cur as usize;
                if read_u32_le(src, cu) == t4 {
                    let l = MIN_MATCH
                        + measure_match(src, cu + MIN_MATCH, i + MIN_MATCH, max_l - MIN_MATCH);
                    if l > b_len {
                        b_len = l;
                        b_pos = cur;
                    }
                }
                cur = prev4[cu];
                steps += 1;
            }
        }

        if b_len >= MIN_MATCH {
            best_len[i] = b_len as u32;
            best_off[i] = (i - (b_pos as usize)) as u16;
        }
    }
    // Release hash chains (12*n bytes) BEFORE allocating DP tables!
    drop(head4);
    drop(head8);
    drop(head16);
    drop(prev4);
    drop(prev8);
    drop(prev16);

    let extra_bytes = |v: usize| -> usize {
        if v < 15 {
            0
        } else {
            1 + (v - 15) / 255
        }
    };

    const INF: u32 = u32::MAX / 4;
    let mut cost_seq = vec![0u32; n + 1];
    let mut cost_match = vec![INF; n + 1];
    let mut pick_ml = vec![0u32; n + 1];
    let mut pick_lit = vec![0u32; n + 1];

    let mut global_best_m: isize = -1;
    let mut global_best_val = INF as usize;

    for i in (0..n).rev() {
        let bl = best_len[i] as usize;
        if bl >= MIN_MATCH {
            let mut bm_cost = INF as usize;
            let mut bm_len = 0usize;
            let dense_limit = bl.min(274);
            for ml in MIN_MATCH..=dense_limit {
                let c = 2 + extra_bytes(ml - MIN_MATCH) + (cost_seq[i + ml] as usize);
                if c < bm_cost {
                    bm_cost = c;
                    bm_len = ml;
                }
            }
            if bl > dense_limit {
                let tail_start = (dense_limit + 1).max(bl.saturating_sub(16));
                for ml in tail_start..=bl {
                    let c = 2 + extra_bytes(ml - MIN_MATCH) + (cost_seq[i + ml] as usize);
                    if c < bm_cost {
                        bm_cost = c;
                        bm_len = ml;
                    }
                }
            }
            cost_match[i] = bm_cost as u32;
            pick_ml[i] = bm_len as u32;
            let val = bm_cost + i;
            if val < global_best_val {
                global_best_val = val;
                global_best_m = i as isize;
            }
        }

        let rem = n - i;
        let mut best_c = 1 + extra_bytes(rem) + rem;
        let mut best_l = rem;

        let m_max = mf_limit.min(i + 270);
        if let Some(window) = cost_match.get(i..=m_max) {
            for (lit, &cm) in window.iter().enumerate() {
                if cm >= INF / 2 {
                    continue;
                }
                let c = 1 + extra_bytes(lit) + lit + (cm as usize);
                if c < best_c {
                    best_c = c;
                    best_l = lit;
                }
            }
        }

        if global_best_m > m_max as isize {
            let gm = global_best_m as usize;
            let lit = gm - i;
            let c = 1 + extra_bytes(lit) + lit + (cost_match[gm] as usize);
            if c < best_c {
                best_c = c;
                best_l = lit;
            }
        }

        cost_seq[i] = best_c as u32;
        pick_lit[i] = best_l as u32;
    }

    let out_cap = (cost_seq[0] as usize) + 16;
    drop(best_len);
    drop(cost_seq);
    drop(cost_match);

    let mut dst = vec![0u8; out_cap];
    let mut pos = 0usize;
    let mut op = 0usize;
    while pos < n {
        let lit = pick_lit[pos] as usize;
        let is_last = pos + lit == n;
        let ml = if is_last { 0 } else { pick_ml[pos + lit] as usize };
        let mc = if ml > 0 { ml - MIN_MATCH } else { 0 };

        dst[op] = ((lit.min(15) << 4) | mc.min(15)) as u8;
        op += 1;
        if lit >= 15 {
            let mut r = lit - 15;
            while r >= 255 {
                dst[op] = 255;
                op += 1;
                r -= 255;
            }
            dst[op] = r as u8;
            op += 1;
        }

        dst[op..op + lit].copy_from_slice(&src[pos..pos + lit]);
        op += lit;
        pos += lit;

        if !is_last {
            let off = best_off[pos];
            dst[op] = (off & 0xFF) as u8;
            dst[op + 1] = (off >> 8) as u8;
            op += 2;
            if mc >= 15 {
                let mut r = mc - 15;
                while r >= 255 {
                    dst[op] = 255;
                    op += 1;
                    r -= 255;
                }
                dst[op] = r as u8;
                op += 1;
            }
            pos += ml;
        }
    }

    dst.truncate(op);
    dst
}
