use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

pub const FMT_RGBA32: i32 = 4;
pub const FMT_DXT5: i32 = 12;
pub const FMT_BC7: i32 = 25;

#[derive(Clone, Debug)]
pub struct Texture2DInfo {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub format: i32,
    pub mip_count: i32,
    pub image_data_len: usize,
    pub inline_range: Option<(usize, usize)>,
    pub stream_offset: u64,
    pub stream_size: u32,
    pub stream_path: String,
}

#[inline]
fn read_i32_le(buf: &[u8], off: usize) -> Result<i32, String> {
    let s = buf.get(off..off + 4).ok_or_else(|| "Unexpected EOF reading Texture2D i32".to_string())?;
    Ok(i32::from_le_bytes(s.try_into().unwrap()))
}

#[inline]
fn read_u32_le(buf: &[u8], off: usize) -> Result<u32, String> {
    let s = buf.get(off..off + 4).ok_or_else(|| "Unexpected EOF reading Texture2D u32".to_string())?;
    Ok(u32::from_le_bytes(s.try_into().unwrap()))
}

#[inline]
fn read_u64_le(buf: &[u8], off: usize) -> Result<u64, String> {
    let s = buf.get(off..off + 8).ok_or_else(|| "Unexpected EOF reading Texture2D u64".to_string())?;
    Ok(u64::from_le_bytes(s.try_into().unwrap()))
}

fn read_aligned_string(data: &[u8], p: &mut usize) -> Result<String, String> {
    let len = read_i32_le(data, *p)?;
    if !(0..=16 * 1024 * 1024).contains(&len) {
        return Err(format!("Invalid Texture2D string length: {len}"));
    }
    let len = len as usize;
    *p += 4;
    let slice = data.get(*p..*p + len).ok_or_else(|| "Unexpected EOF reading Texture2D string".to_string())?;
    let s = String::from_utf8_lossy(slice).into_owned();
    *p += (len + 3) & !3;
    Ok(s)
}

pub fn format_name(fmt: i32) -> &'static str {
    match fmt {
        FMT_RGBA32 => "RGBA32",
        FMT_DXT5 => "DXT5",
        FMT_BC7 => "BC7",
        _ => "Unsupported",
    }
}

pub fn expected_mip_chain_bytes(width: u32, height: u32, format: i32, mip_count: i32) -> Result<usize, String> {
    if width == 0 || height == 0 || mip_count <= 0 {
        return Err(format!("Invalid Texture2D dimensions {width}x{height} mips={mip_count}"));
    }
    let mut w = width as usize;
    let mut h = height as usize;
    let mut total = 0usize;
    for _ in 0..mip_count {
        let sz = match format {
            FMT_RGBA32 => w * h * 4,
            FMT_DXT5 | FMT_BC7 => w.div_ceil(4) * h.div_ceil(4) * 16,
            other => return Err(format!("Unsupported Texture2D format {other} (supported: RGBA32=4, DXT5=12, BC7=25)")),
        };
        total = total.checked_add(sz).ok_or_else(|| "Texture2D size overflow".to_string())?;
        w = (w / 2).max(1);
        h = (h / 2).max(1);
    }
    Ok(total)
}

pub fn parse_texture2d(obj: &[u8]) -> Result<Texture2DInfo, String> {
    let mut p = 0usize;
    let name = read_aligned_string(obj, &mut p)?;
    // m_ForcedFallbackFormat(4) + m_DownscaleFallback(1) + m_IsAlphaChannelOptional(1) + pad(2)
    p += 8;
    let width = read_i32_le(obj, p)?;
    let height = read_i32_le(obj, p + 4)?;
    let complete_image_size = read_i32_le(obj, p + 8)?;
    let _mips_stripped = read_i32_le(obj, p + 12)?;
    let format = read_i32_le(obj, p + 16)?;
    let mip_count = read_i32_le(obj, p + 20)?;
    p += 24;
    // flags(4) + streamingMipmapsPriority(4) + imageCount(4) + textureDimension(4) + settings(24) + lightmapFormat(4) + colorSpace(4)
    p += 48;
    // m_PlatformBlob (byte array + align4)
    let blob_len = read_i32_le(obj, p)?;
    if blob_len < 0 {
        return Err(format!("Invalid Texture2D platform blob length: {blob_len}"));
    }
    p += 4 + ((blob_len as usize + 3) & !3);

    // image data (inline byte array + align4)
    let inline_len = read_i32_le(obj, p)?;
    if inline_len < 0 {
        return Err(format!("Invalid Texture2D inline data length: {inline_len}"));
    }
    let inline_len = inline_len as usize;
    p += 4;
    let inline_range = if inline_len > 0 {
        let end = p + inline_len;
        if end > obj.len() {
            return Err("Texture2D inline image data out of bounds".into());
        }
        Some((p, end))
    } else {
        None
    };
    p += (inline_len + 3) & !3;

    // m_StreamData (Unity 2020+: u64 offset, u32 size, aligned string path)
    let (stream_offset, stream_size, stream_path) = if p + 16 <= obj.len() {
        let off = read_u64_le(obj, p)?;
        let sz = read_u32_le(obj, p + 8)?;
        p += 12;
        let path = read_aligned_string(obj, &mut p)?;
        (off, sz, path)
    } else {
        (0, 0, String::new())
    };

    if width <= 0 || height <= 0 || width > 16384 || height > 16384 {
        return Err(format!("Invalid Texture2D dimensions: {width}x{height}"));
    }
    let image_data_len = if inline_len > 0 {
        inline_len
    } else if stream_size > 0 {
        stream_size as usize
    } else if complete_image_size > 0 {
        complete_image_size as usize
    } else {
        0
    };

    Ok(Texture2DInfo {
        name,
        width: width as u32,
        height: height as u32,
        format,
        mip_count: mip_count.max(1),
        image_data_len,
        inline_range,
        stream_offset,
        stream_size,
        stream_path,
    })
}

fn downsample_box2x2(src: &[u8], w: usize, h: usize) -> (usize, usize, Vec<u8>) {
    let nw = (w / 2).max(1);
    let nh = (h / 2).max(1);
    let mut dst = vec![0u8; nw * nh * 4];
    for y in 0..nh {
        let sy0 = (y * 2).min(h - 1);
        let sy1 = (y * 2 + 1).min(h - 1);
        for x in 0..nw {
            let sx0 = (x * 2).min(w - 1);
            let sx1 = (x * 2 + 1).min(w - 1);
            let idxs = [
                (sy0 * w + sx0) * 4,
                (sy0 * w + sx1) * 4,
                (sy1 * w + sx0) * 4,
                (sy1 * w + sx1) * 4,
            ];
            let di = (y * nw + x) * 4;
            for c in 0..4 {
                let sum: u32 = idxs.iter().map(|&i| src[i + c] as u32).sum();
                dst[di + c] = ((sum + 2) / 4) as u8;
            }
        }
    }
    (nw, nh, dst)
}

#[inline]
fn rgb888_to_565(r: u8, g: u8, b: u8) -> u16 {
    (((r as u16) >> 3) << 11) | (((g as u16) >> 2) << 5) | ((b as u16) >> 3)
}

#[inline]
fn rgb565_to_888(c: u16) -> [u8; 3] {
    let r = ((c >> 11) & 31) as u8;
    let g = ((c >> 5) & 63) as u8;
    let b = (c & 31) as u8;
    [(r << 3) | (r >> 2), (g << 2) | (g >> 4), (b << 3) | (b >> 2)]
}

fn encode_dxt5_block(block: &[[u8; 4]; 16]) -> [u8; 16] {
    let mut out = [0u8; 16];
    let mut a_min = 255u8;
    let mut a_max = 0u8;
    for p in block {
        a_min = a_min.min(p[3]);
        a_max = a_max.max(p[3]);
    }
    out[0] = a_max;
    out[1] = a_min;
    let mut a_bits: u64 = 0;
    if a_max == a_min {
        a_bits = 0;
    } else {
        let pal = [
            a_max as i32,
            a_min as i32,
            (6 * a_max as i32 + a_min as i32) / 7,
            (5 * a_max as i32 + 2 * a_min as i32) / 7,
            (4 * a_max as i32 + 3 * a_min as i32) / 7,
            (3 * a_max as i32 + 4 * a_min as i32) / 7,
            (2 * a_max as i32 + 5 * a_min as i32) / 7,
            (a_max as i32 + 6 * a_min as i32) / 7,
        ];
        for (i, p) in block.iter().enumerate() {
            let a = p[3] as i32;
            let mut best = 0u64;
            let mut best_d = i32::MAX;
            for (idx, &v) in pal.iter().enumerate() {
                let d = (a - v).abs();
                if d < best_d {
                    best_d = d;
                    best = idx as u64;
                }
            }
            a_bits |= best << (i * 3);
        }
    }
    for i in 0..6 {
        out[2 + i] = ((a_bits >> (i * 8)) & 0xFF) as u8;
    }

    let mut min_c = [255u8; 3];
    let mut max_c = [0u8; 3];
    for p in block {
        for c in 0..3 {
            min_c[c] = min_c[c].min(p[c]);
            max_c[c] = max_c[c].max(p[c]);
        }
    }
    let mut c0 = rgb888_to_565(max_c[0], max_c[1], max_c[2]);
    let mut c1 = rgb888_to_565(min_c[0], min_c[1], min_c[2]);
    if c0 < c1 {
        std::mem::swap(&mut c0, &mut c1);
    }
    out[8..10].copy_from_slice(&c0.to_le_bytes());
    out[10..12].copy_from_slice(&c1.to_le_bytes());
    let rgb0 = rgb565_to_888(c0);
    let rgb1 = rgb565_to_888(c1);
    let pal = [
        rgb0,
        rgb1,
        [
            ((2 * rgb0[0] as u16 + rgb1[0] as u16) / 3) as u8,
            ((2 * rgb0[1] as u16 + rgb1[1] as u16) / 3) as u8,
            ((2 * rgb0[2] as u16 + rgb1[2] as u16) / 3) as u8,
        ],
        [
            ((rgb0[0] as u16 + 2 * rgb1[0] as u16) / 3) as u8,
            ((rgb0[1] as u16 + 2 * rgb1[1] as u16) / 3) as u8,
            ((rgb0[2] as u16 + 2 * rgb1[2] as u16) / 3) as u8,
        ],
    ];
    let mut c_bits = 0u32;
    for (i, p) in block.iter().enumerate() {
        let mut best = 0u32;
        let mut best_d = u32::MAX;
        for (idx, col) in pal.iter().enumerate() {
            let dr = p[0] as i32 - col[0] as i32;
            let dg = p[1] as i32 - col[1] as i32;
            let db = p[2] as i32 - col[2] as i32;
            let d = (dr * dr + dg * dg + db * db) as u32;
            if d < best_d {
                best_d = d;
                best = idx as u32;
            }
        }
        c_bits |= best << (i * 2);
    }
    out[12..16].copy_from_slice(&c_bits.to_le_bytes());
    out
}

/// BC7 Mode 6 encoder (1 subset, 7-bit RGBA endpoints + 1 p-bit each + 4-bit indices = 128 bits).
fn encode_bc7_mode6_block(block: &[[u8; 4]; 16]) -> [u8; 16] {
    const W4: [u32; 16] = [0, 4, 9, 13, 17, 21, 26, 30, 34, 38, 43, 47, 51, 55, 60, 64];
    let mut ep0 = [255u8; 4];
    let mut ep1 = [0u8; 4];
    for p in block {
        for c in 0..4 {
            ep0[c] = ep0[c].min(p[c]);
            ep1[c] = ep1[c].max(p[c]);
        }
    }
    let mut indices = [0u8; 16];
    let mut pal = [[0u8; 4]; 16];
    for (idx, &w) in W4.iter().enumerate() {
        for c in 0..4 {
            pal[idx][c] = (((64 - w) * ep0[c] as u32 + w * ep1[c] as u32 + 32) >> 6) as u8;
        }
    }
    for (i, p) in block.iter().enumerate() {
        let mut best = 0u8;
        let mut best_d = u32::MAX;
        for (idx, col) in pal.iter().enumerate() {
            let mut d = 0u32;
            for c in 0..4 {
                let diff = p[c] as i32 - col[c] as i32;
                d += (diff * diff) as u32;
            }
            if d < best_d {
                best_d = d;
                best = idx as u8;
            }
        }
        indices[i] = best;
    }
    // Mode 6 anchor pixel 0 must have MSB of index == 0; swap endpoints if needed.
    if (indices[0] & 8) != 0 {
        std::mem::swap(&mut ep0, &mut ep1);
        for idx in &mut indices {
            *idx = 15 - *idx;
        }
    }

    let mut bits: u128 = 0;
    let mut pos = 0u32;
    let mut push = |val: u128, n: u32| {
        bits |= (val & ((1u128 << n) - 1)) << pos;
        pos += n;
    };
    push(0b100_0000, 7); // Mode 6 header: 6 zero bits + 1
    for c in 0..4 {
        push((ep0[c] >> 1) as u128, 7);
        push((ep1[c] >> 1) as u128, 7);
    }
    push((ep0[0] & 1) as u128, 1); // p-bit 0
    push((ep1[0] & 1) as u128, 1); // p-bit 1
    push(indices[0] as u128, 3); // anchor pixel 0: 3 bits
    for &idx in &indices[1..] {
        push(idx as u128, 4);
    }
    debug_assert_eq!(pos, 128);
    bits.to_le_bytes()
}

fn decode_dxt5_block(src: &[u8], out: &mut [[u8; 4]; 16]) {
    let a0 = src[0] as u32;
    let a1 = src[1] as u32;
    let mut a_pal = [0u8; 8];
    a_pal[0] = a0 as u8;
    a_pal[1] = a1 as u8;
    if a0 > a1 {
        for i in 1..=6 {
            a_pal[1 + i] = (((7 - i as u32) * a0 + (i as u32) * a1) / 7) as u8;
        }
    } else {
        for i in 1..=4 {
            a_pal[1 + i] = (((5 - i as u32) * a0 + (i as u32) * a1) / 5) as u8;
        }
        a_pal[6] = 0;
        a_pal[7] = 255;
    }
    let mut a_bits = 0u64;
    for i in 0..6 {
        a_bits |= (src[2 + i] as u64) << (i * 8);
    }
    let c0 = u16::from_le_bytes([src[8], src[9]]);
    let c1 = u16::from_le_bytes([src[10], src[11]]);
    let rgb0 = rgb565_to_888(c0);
    let rgb1 = rgb565_to_888(c1);
    let mut c_pal = [[0u8; 3]; 4];
    c_pal[0] = rgb0;
    c_pal[1] = rgb1;
    if c0 > c1 {
        for ch in 0..3 {
            c_pal[2][ch] = ((2 * rgb0[ch] as u16 + rgb1[ch] as u16) / 3) as u8;
            c_pal[3][ch] = ((rgb0[ch] as u16 + 2 * rgb1[ch] as u16) / 3) as u8;
        }
    } else {
        for ch in 0..3 {
            c_pal[2][ch] = ((rgb0[ch] as u16 + rgb1[ch] as u16) / 2) as u8;
            c_pal[3][ch] = 0;
        }
    }
    let c_bits = u32::from_le_bytes([src[12], src[13], src[14], src[15]]);
    for (i, slot) in out.iter_mut().enumerate() {
        let ci = ((c_bits >> (i * 2)) & 3) as usize;
        let ai = ((a_bits >> (i * 3)) & 7) as usize;
        *slot = [c_pal[ci][0], c_pal[ci][1], c_pal[ci][2], a_pal[ai]];
    }
}

fn decode_bc7_block(src: &[u8], out: &mut [[u8; 4]; 16]) {
    const W4: [u32; 16] = [0, 4, 9, 13, 17, 21, 26, 30, 34, 38, 43, 47, 51, 55, 60, 64];
    let bits = u128::from_le_bytes(src[..16].try_into().unwrap());
    let mode = bits.trailing_zeros();
    if mode == 6 {
        let mut pos = 7u32;
        let mut read = |n: u32| -> u32 {
            let v = ((bits >> pos) & ((1u128 << n) - 1)) as u32;
            pos += n;
            v
        };
        let mut ep0 = [0u32; 4];
        let mut ep1 = [0u32; 4];
        for c in 0..4 {
            ep0[c] = read(7);
            ep1[c] = read(7);
        }
        let p0 = read(1);
        let p1 = read(1);
        for c in 0..4 {
            ep0[c] = (ep0[c] << 1) | p0;
            ep1[c] = (ep1[c] << 1) | p1;
        }
        for (i, slot) in out.iter_mut().enumerate() {
            let idx = if i == 0 { read(3) } else { read(4) } as usize;
            let w = W4[idx];
            for c in 0..4 {
                slot[c] = (((64 - w) * ep0[c] + w * ep1[c] + 32) >> 6) as u8;
            }
        }
    } else {
        // Fallback fill for non-mode-6 BC7 blocks
        for px in out.iter_mut() {
            *px = [128, 128, 128, 255];
        }
    }
}

fn encode_mip(rgba: &[u8], w: usize, h: usize, format: i32) -> Result<Vec<u8>, String> {
    if format == FMT_RGBA32 {
        return Ok(rgba.to_vec());
    }
    if format != FMT_DXT5 && format != FMT_BC7 {
        return Err(format!("Unsupported Texture2D format {format}"));
    }
    let bw = w.div_ceil(4);
    let bh = h.div_ceil(4);
    let mut out = Vec::with_capacity(bw * bh * 16);
    for by in 0..bh {
        for bx in 0..bw {
            let mut blk = [[0u8; 4]; 16];
            for py in 0..4 {
                let sy = (by * 4 + py).min(h - 1);
                for px in 0..4 {
                    let sx = (bx * 4 + px).min(w - 1);
                    let idx = (sy * w + sx) * 4;
                    blk[py * 4 + px] = [rgba[idx], rgba[idx + 1], rgba[idx + 2], rgba[idx + 3]];
                }
            }
            let encoded = if format == FMT_DXT5 {
                encode_dxt5_block(&blk)
            } else {
                encode_bc7_mode6_block(&blk)
            };
            out.extend_from_slice(&encoded);
        }
    }
    Ok(out)
}

pub fn encode_rgba(info: &Texture2DInfo, rgba: &[u8]) -> Result<Vec<u8>, String> {
    let want_rgba = (info.width as usize) * (info.height as usize) * 4;
    if rgba.len() != want_rgba {
        return Err(format!("RGBA buffer length {} != expected {want_rgba}", rgba.len()));
    }
    let expected_len = expected_mip_chain_bytes(info.width, info.height, info.format, info.mip_count)?;
    if info.image_data_len != 0 && expected_len != info.image_data_len {
        return Err(format!(
            "Texture2D '{}' mip-chain byte budget mismatch: computed {expected_len} != live {}",
            info.name, info.image_data_len
        ));
    }
    let mut cur_w = info.width as usize;
    let mut cur_h = info.height as usize;
    let mut cur_rgba = rgba.to_vec();
    let mut out = Vec::with_capacity(expected_len);
    for m in 0..info.mip_count {
        out.extend_from_slice(&encode_mip(&cur_rgba, cur_w, cur_h, info.format)?);
        if m + 1 < info.mip_count {
            let (nw, nh, next) = downsample_box2x2(&cur_rgba, cur_w, cur_h);
            cur_w = nw;
            cur_h = nh;
            cur_rgba = next;
        }
    }
    if info.image_data_len != 0 && out.len() != info.image_data_len {
        return Err(format!("Encoded texture size {} != live {}", out.len(), info.image_data_len));
    }
    Ok(out)
}

pub fn decode_to_rgba(width: u32, height: u32, format: i32, data: &[u8]) -> Result<Vec<u8>, String> {
    let w = width as usize;
    let h = height as usize;
    if format == FMT_RGBA32 {
        let need = w * h * 4;
        if data.len() < need {
            return Err("RGBA32 data too short".into());
        }
        return Ok(data[..need].to_vec());
    }
    if format != FMT_DXT5 && format != FMT_BC7 {
        return Err(format!("Unsupported Texture2D decode format {format}"));
    }
    let bw = w.div_ceil(4);
    let bh = h.div_ceil(4);
    if data.len() < bw * bh * 16 {
        return Err("Compressed texture data too short".into());
    }
    let mut rgba = vec![0u8; w * h * 4];
    for by in 0..bh {
        for bx in 0..bw {
            let off = (by * bw + bx) * 16;
            let mut blk = [[0u8; 4]; 16];
            if format == FMT_DXT5 {
                decode_dxt5_block(&data[off..off + 16], &mut blk);
            } else {
                decode_bc7_block(&data[off..off + 16], &mut blk);
            }
            for py in 0..4 {
                let sy = by * 4 + py;
                if sy >= h { continue; }
                for px in 0..4 {
                    let sx = bx * 4 + px;
                    if sx >= w { continue; }
                    let idx = (sy * w + sx) * 4;
                    rgba[idx..idx + 4].copy_from_slice(&blk[py * 4 + px]);
                }
            }
        }
    }
    Ok(rgba)
}

pub fn load_png_rgba(path: &Path) -> Result<(u32, u32, Vec<u8>), String> {
    let f = File::open(path).map_err(|e| format!("Open PNG {}: {e}", path.display()))?;
    let mut decoder = png::Decoder::new(f);
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|e| format!("Decode PNG {}: {e}", path.display()))?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).map_err(|e| format!("Read PNG frame {}: {e}", path.display()))?;
    let raw = &buf[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => raw.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for px in raw.as_chunks::<3>().0 {
                out.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for &g in raw {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for px in raw.as_chunks::<2>().0 {
                out.extend_from_slice(&[px[0], px[0], px[0], px[1]]);
            }
            out
        }
        other => return Err(format!("Unsupported PNG color type {other:?}")),
    };
    Ok((info.width, info.height, rgba))
}

pub fn save_png_rgba(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p).map_err(|e| format!("Create PNG dir {}: {e}", p.display()))?;
    }
    let f = File::create(path).map_err(|e| format!("Create PNG {}: {e}", path.display()))?;
    let mut enc = png::Encoder::new(BufWriter::new(f), width, height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().map_err(|e| format!("PNG header {}: {e}", path.display()))?;
    writer.write_image_data(rgba).map_err(|e| format!("PNG write {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_texture2d(w: i32, h: i32, fmt: i32, mips: i32, inline_bytes: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let name = b"tex_test";
        out.extend_from_slice(&(name.len() as i32).to_le_bytes());
        out.extend_from_slice(name);
        out.extend_from_slice(&[0u8; 8]); // fallback flags
        out.extend_from_slice(&w.to_le_bytes());
        out.extend_from_slice(&h.to_le_bytes());
        out.extend_from_slice(&(inline_bytes.len() as i32).to_le_bytes());
        out.extend_from_slice(&0i32.to_le_bytes());
        out.extend_from_slice(&fmt.to_le_bytes());
        out.extend_from_slice(&mips.to_le_bytes());
        out.extend_from_slice(&[0u8; 48]);
        out.extend_from_slice(&0i32.to_le_bytes()); // platform blob
        out.extend_from_slice(&(inline_bytes.len() as i32).to_le_bytes());
        out.extend_from_slice(inline_bytes);
        let pad = (4 - (inline_bytes.len() & 3)) & 3;
        out.resize(out.len() + pad, 0);
        out.extend_from_slice(&0u64.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0i32.to_le_bytes());
        out
    }

    #[test]
    fn encodes_and_decodes_rgba32_dxt5_bc7_with_exact_mip_sizes() {
        let (w, h) = (8u32, 8u32);
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                rgba.extend_from_slice(&[(x * 32) as u8, (y * 32) as u8, 180, 255]);
            }
        }
        for fmt in [FMT_RGBA32, FMT_DXT5, FMT_BC7] {
            let expected = expected_mip_chain_bytes(w, h, fmt, 2).unwrap();
            let raw_obj = synthetic_texture2d(w as i32, h as i32, fmt, 2, &vec![0u8; expected]);
            let info = parse_texture2d(&raw_obj).unwrap();
            assert_eq!(info.name, "tex_test");
            assert_eq!(info.image_data_len, expected);
            let enc = encode_rgba(&info, &rgba).unwrap();
            assert_eq!(enc.len(), expected);
            let dec = decode_to_rgba(w, h, fmt, &enc).unwrap();
            assert_eq!(dec.len(), rgba.len());
            let mut sum_err = 0u64;
            for (a, b) in rgba.iter().zip(dec.iter()) {
                sum_err += (*a as i32 - *b as i32).unsigned_abs() as u64;
            }
            let mae = (sum_err as f64) / (rgba.len() as f64);
            if fmt == FMT_RGBA32 {
                assert_eq!(sum_err, 0);
            } else {
                assert!(mae <= 16.0, "fmt={fmt} mae={mae:.2}");
            }
        }
    }
}
