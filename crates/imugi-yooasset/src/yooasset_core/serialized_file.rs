use std::collections::HashMap;

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct SerializedObjectEntry {
    pub index: usize,
    pub table_entry_offset: usize,
    pub path_id: i64,
    pub byte_start: i64,
    pub byte_size: u32,
    pub type_index: i32,
    pub class_id: i32,
    pub name: String,
    pub data: Vec<u8>,
}

#[allow(dead_code)]
pub struct SerializedFileDoc {
    pub raw_bytes: Vec<u8>,
    pub version: u32,
    pub metadata_size: u32,
    pub original_file_size: i64,
    pub data_offset: i64,
    pub objects: Vec<SerializedObjectEntry>,
}

#[inline]
fn read_u32_be(buf: &[u8], off: usize) -> Result<u32, String> {
    let end = off.checked_add(4).ok_or_else(|| "SerializedFile u32 offset overflow".to_string())?;
    let s = buf.get(off..end).ok_or_else(|| "Unexpected EOF reading SerializedFile u32".to_string())?;
    Ok(u32::from_be_bytes(s.try_into().unwrap()))
}

#[inline]
fn read_i64_be(buf: &[u8], off: usize) -> Result<i64, String> {
    let end = off.checked_add(8).ok_or_else(|| "SerializedFile i64 offset overflow".to_string())?;
    let s = buf.get(off..end).ok_or_else(|| "Unexpected EOF reading SerializedFile i64".to_string())?;
    Ok(i64::from_be_bytes(s.try_into().unwrap()))
}

#[inline]
fn read_i32_le(buf: &[u8], off: usize) -> Result<i32, String> {
    let end = off.checked_add(4).ok_or_else(|| "SerializedFile i32 offset overflow".to_string())?;
    let s = buf.get(off..end).ok_or_else(|| "Unexpected EOF reading SerializedFile i32".to_string())?;
    Ok(i32::from_le_bytes(s.try_into().unwrap()))
}

#[inline]
fn read_u32_le(buf: &[u8], off: usize) -> Result<u32, String> {
    let end = off.checked_add(4).ok_or_else(|| "SerializedFile u32 offset overflow".to_string())?;
    let s = buf.get(off..end).ok_or_else(|| "Unexpected EOF reading SerializedFile u32".to_string())?;
    Ok(u32::from_le_bytes(s.try_into().unwrap()))
}

#[inline]
fn read_i64_le(buf: &[u8], off: usize) -> Result<i64, String> {
    let end = off.checked_add(8).ok_or_else(|| "SerializedFile i64 offset overflow".to_string())?;
    let s = buf.get(off..end).ok_or_else(|| "Unexpected EOF reading SerializedFile i64".to_string())?;
    Ok(i64::from_le_bytes(s.try_into().unwrap()))
}

fn try_read_object_name(cls: i32, data: &[u8]) -> String {
    if cls == 49 || cls == 128 {
        if let Ok(nl) = read_i32_le(data, 0) {
            if nl > 0 && nl < 256 {
                if let Some(slice) = data.get(4..4 + nl as usize) {
                    return String::from_utf8_lossy(slice).into_owned();
                }
            }
        }
    } else if cls == 114 {
        if let Ok(nl) = read_i32_le(data, 28) {
            if nl > 0 && nl < 256 {
                if let Some(slice) = data.get(32..32 + nl as usize) {
                    return String::from_utf8_lossy(slice).into_owned();
                }
            }
        }
    }
    String::new()
}

fn read_aligned_string(data: &[u8], p: &mut usize) -> Result<String, String> {
    let len_i32 = read_i32_le(data, *p)?;
    if len_i32 < 0 {
        return Err(format!("Negative string length in SerializedFile: {len_i32}"));
    }
    let len = len_i32 as usize;
    let start = p
        .checked_add(4)
        .ok_or_else(|| "SerializedFile string offset overflow".to_string())?;
    let end = start
        .checked_add(len)
        .ok_or_else(|| "SerializedFile string length overflow".to_string())?;
    let slice = data
        .get(start..end)
        .ok_or_else(|| "Unexpected EOF reading SerializedFile aligned string".to_string())?;
    let s = if len > 0 {
        String::from_utf8_lossy(slice).into_owned()
    } else {
        String::new()
    };
    let aligned = len
        .checked_add(3)
        .ok_or_else(|| "SerializedFile string align overflow".to_string())?
        & !3;
    *p = start
        .checked_add(aligned)
        .ok_or_else(|| "SerializedFile string next offset overflow".to_string())?;
    Ok(s)
}

fn write_aligned_string(buf: &mut Vec<u8>, s: &str) {
    let utf8 = s.as_bytes();
    buf.extend_from_slice(&(utf8.len() as i32).to_le_bytes());
    buf.extend_from_slice(utf8);
    let pad = (4 - (utf8.len() & 3)) & 3;
    buf.resize(buf.len() + pad, 0);
}

impl SerializedFileDoc {
    pub fn parse(raw: Vec<u8>) -> Result<Self, String> {
        if raw.len() < 48 {
            return Err("SerializedFile too short".to_string());
        }
        let ver = read_u32_be(&raw, 8)?;
        if !(22..=30).contains(&ver) {
            return Err(format!("Unsupported Unity SerializedFile version: {ver}"));
        }
        let meta_sz = read_u32_be(&raw, 20)?;
        let file_sz = read_i64_be(&raw, 24)?;
        let data_off = read_i64_be(&raw, 32)?;
        let file_sz_u = usize::try_from(file_sz).map_err(|_| "Invalid SerializedFile file_sz".to_string())?;
        let data_off_u = usize::try_from(data_off).map_err(|_| "Invalid SerializedFile data_off".to_string())?;
        if file_sz <= 0 || file_sz_u > raw.len() || data_off < 48 || data_off_u > raw.len() {
            return Err("Invalid SerializedFile header offsets".to_string());
        }

        let mut p = 48usize;
        while p < raw.len() && raw[p] != 0 {
            p += 1;
        }
        if p >= raw.len() || p.checked_add(10).is_none_or(|end| end > raw.len()) {
            return Err("Truncated SerializedFile header".into());
        }
        p += 1; // unityVersion NUL
        p += 4; // targetPlatform
        let enable_type_tree = raw[p] != 0;
        p += 1;
        let type_count = read_i32_le(&raw, p)?;
        if !(0..=100_000).contains(&type_count) {
            return Err("Invalid type_count".into());
        }
        let type_count = type_count as usize;
        p += 4;
        let min_type_bytes = type_count
            .checked_mul(23)
            .ok_or_else(|| "type_count overflow".to_string())?;
        if p.checked_add(min_type_bytes).is_none_or(|end| end > raw.len()) {
            return Err("Truncated type table".into());
        }
        let mut class_ids = Vec::with_capacity(type_count);
        for _ in 0..type_count {
            if p.checked_add(23).is_none_or(|end| end > raw.len()) {
                return Err("Truncated type table".into());
            }
            let cls = read_i32_le(&raw, p)?;
            p += 4;
            class_ids.push(cls);
            p += 3; // isStripped (1) + scriptTypeIndex (2)
            if cls == 114 {
                p = p.checked_add(16).ok_or_else(|| "Type table offset overflow".to_string())?; // scriptID
            }
            p = p.checked_add(16).ok_or_else(|| "Type table offset overflow".to_string())?; // oldTypeHash
            if p > raw.len() {
                return Err("Truncated type hash".into());
            }
            if enable_type_tree {
                let node_count_i32 = read_i32_le(&raw, p)?;
                p += 4;
                let str_buf_len_i32 = read_i32_le(&raw, p)?;
                p += 4;
                if node_count_i32 < 0 || str_buf_len_i32 < 0 {
                    return Err("Negative type tree length".into());
                }
                let nodes_bytes = (node_count_i32 as usize)
                    .checked_mul(32)
                    .ok_or_else(|| "Type tree nodes overflow".to_string())?;
                p = p
                    .checked_add(nodes_bytes)
                    .and_then(|v| v.checked_add(str_buf_len_i32 as usize))
                    .ok_or_else(|| "Type tree body overflow".to_string())?;
                if p.checked_add(4).is_none_or(|end| end > raw.len()) {
                    return Err("Truncated type tree body".into());
                }
                let dep_count_i32 = read_i32_le(&raw, p)?;
                if dep_count_i32 < 0 {
                    return Err("Negative type tree dep count".into());
                }
                let deps_bytes = (dep_count_i32 as usize)
                    .checked_mul(4)
                    .ok_or_else(|| "Type tree deps overflow".to_string())?;
                p = p
                    .checked_add(4)
                    .and_then(|v| v.checked_add(deps_bytes))
                    .ok_or_else(|| "Type tree deps offset overflow".to_string())?;
                if p > raw.len() {
                    return Err("Truncated type tree deps".into());
                }
            }
        }

        let obj_count = read_i32_le(&raw, p)?;
        if !(0..=500_000).contains(&obj_count) {
            return Err("Invalid obj_count".into());
        }
        let obj_count = obj_count as usize;
        p += 4;
        let min_obj_bytes = obj_count
            .checked_mul(24)
            .ok_or_else(|| "obj_count overflow".to_string())?;
        if p.checked_add(min_obj_bytes).is_none_or(|end| end > raw.len()) {
            return Err("Truncated object table".into());
        }
        let mut objs = Vec::with_capacity(obj_count);
        for i in 0..obj_count {
            p = p.checked_add(3).ok_or_else(|| "Object align overflow".to_string())? & !3;
            if p.checked_add(24).is_none_or(|end| end > raw.len()) {
                return Err("Truncated object entry".into());
            }
            let entry_off = p;
            let path_id = read_i64_le(&raw, p)?;
            p += 8;
            let byte_start = read_i64_le(&raw, p)?;
            p += 8;
            let byte_size = read_u32_le(&raw, p)?;
            p += 4;
            let type_id = read_i32_le(&raw, p)?;
            p += 4;
            let Some(&cls) = usize::try_from(type_id).ok().and_then(|idx| class_ids.get(idx)) else {
                return Err("Invalid object type_id".into());
            };

            if byte_start < 0 {
                return Err("Negative object byte_start".into());
            }
            let abs_i64 = data_off
                .checked_add(byte_start)
                .ok_or_else(|| "Object start overflow".to_string())?;
            let abs = usize::try_from(abs_i64).map_err(|_| "Object start invalid".to_string())?;
            let end = abs
                .checked_add(byte_size as usize)
                .ok_or_else(|| "Object span overflow".to_string())?;
            let obj_data = raw
                .get(abs..end)
                .ok_or_else(|| "Object data out of bounds".to_string())?
                .to_vec();
            let name = try_read_object_name(cls, &obj_data);

            objs.push(SerializedObjectEntry {
                index: i,
                table_entry_offset: entry_off,
                path_id,
                byte_start,
                byte_size,
                type_index: type_id,
                class_id: cls,
                name,
                data: obj_data,
            });
        }

        // Retain ONLY the metadata header prefix (`..data_off`, ~200 KB) instead of duplicating the entire 180 MB payload!
        let mut header_prefix = raw;
        header_prefix.truncate(data_off as usize);
        header_prefix.shrink_to_fit();

        Ok(Self {
            raw_bytes: header_prefix,
            version: ver,
            metadata_size: meta_sz,
            original_file_size: file_sz,
            data_offset: data_off,
            objects: objs,
        })
    }

    pub fn save(&self, pad_to_exact_size: Option<usize>) -> Result<Vec<u8>, String> {
        let mut ordered: Vec<&SerializedObjectEntry> = self.objects.iter().collect();
        ordered.sort_by_key(|o| (o.byte_start, o.index));

        let mut cur_rel_offset = 0usize;
        let mut new_offsets = vec![0usize; self.objects.len()];
        for (i, o) in ordered.iter().enumerate() {
            if i > 0 {
                cur_rel_offset = (cur_rel_offset + 7) & !7;
            }
            new_offsets[o.index] = cur_rel_offset;
            cur_rel_offset += o.data.len();
        }

        let data_off = self.data_offset as usize;
        let unpadded_total = data_off + cur_rel_offset;
        let final_total = pad_to_exact_size.unwrap_or(unpadded_total);
        if final_total < unpadded_total {
            return Err(format!(
                "SerializedFile rebuild exceeds target size: {unpadded_total} > {final_total}"
            ));
        }

        let mut out_buf = vec![0u8; final_total];
        out_buf[..data_off].copy_from_slice(&self.raw_bytes[..data_off]);
        out_buf[24..32].copy_from_slice(&(final_total as i64).to_be_bytes());

        for o in ordered {
            let rel_off = new_offsets[o.index];
            let te = o.table_entry_offset;
            out_buf[te + 8..te + 16].copy_from_slice(&(rel_off as i64).to_le_bytes());
            out_buf[te + 16..te + 20].copy_from_slice(&(o.data.len() as u32).to_le_bytes());
            out_buf[data_off + rel_off..data_off + rel_off + o.data.len()]
                .copy_from_slice(&o.data);
        }

        let verify = Self::parse(out_buf.clone())?;
        if verify.objects.len() != self.objects.len() {
            return Err("SerializedFile roundtrip failed: object count mismatch".to_string());
        }
        for (i, o) in self.objects.iter().enumerate() {
            if verify.objects[i].path_id != o.path_id || verify.objects[i].data.len() != o.data.len()
            {
                return Err(format!(
                    "SerializedFile roundtrip failed for PathId={}",
                    o.path_id
                ));
            }
        }

        Ok(out_buf)
    }
}

pub fn extract_font_data(font_obj_data: &[u8]) -> Option<(String, Vec<u8>)> {
    let mut p = 0usize;
    let name = read_aligned_string(font_obj_data, &mut p).ok()?;
    p = p.checked_add(52)?;
    let rect_count = usize::try_from(read_i32_le(font_obj_data, p).ok()?).ok()?;
    p = p.checked_add(4)?.checked_add(rect_count.checked_mul(44)?)?;
    let kern_count = usize::try_from(read_i32_le(font_obj_data, p).ok()?).ok()?;
    p = p.checked_add(4)?.checked_add(kern_count.checked_mul(8)?)?.checked_add(4)?;
    let fd_len = usize::try_from(read_i32_le(font_obj_data, p).ok()?).ok()?;
    if fd_len == 0 {
        return None;
    }
    let start = p.checked_add(4)?;
    let end = start.checked_add(fd_len)?;
    Some((name, font_obj_data.get(start..end)?.to_vec()))
}

pub fn replace_font_data(jp_font_obj_data: &[u8], new_font_bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut p = 0usize;
    let _ = read_aligned_string(jp_font_obj_data, &mut p)?; // m_Name
    p = p.checked_add(52).ok_or_else(|| "Font header offset overflow".to_string())?;
    let rect_count = usize::try_from(read_i32_le(jp_font_obj_data, p)?)
        .map_err(|_| "Negative font rect_count".to_string())?;
    p = p
        .checked_add(4)
        .and_then(|v| v.checked_add(rect_count.checked_mul(44)?))
        .ok_or_else(|| "Font rect table overflow".to_string())?;
    let kern_count = usize::try_from(read_i32_le(jp_font_obj_data, p)?)
        .map_err(|_| "Negative font kern_count".to_string())?;
    p = p
        .checked_add(4)
        .and_then(|v| v.checked_add(kern_count.checked_mul(8)?))
        .and_then(|v| v.checked_add(4)) // m_PixelScale
        .ok_or_else(|| "Font kern table overflow".to_string())?;

    let fd_len_pos = p;
    let old_fd_len = usize::try_from(read_i32_le(jp_font_obj_data, p)?)
        .map_err(|_| "Negative font data length".to_string())?;
    let old_aligned = old_fd_len
        .checked_add(3)
        .ok_or_else(|| "Font data align overflow".to_string())?
        & !3;
    let after_old_fd = p
        .checked_add(4)
        .and_then(|v| v.checked_add(old_aligned))
        .ok_or_else(|| "Font data tail overflow".to_string())?;
    let tail = jp_font_obj_data
        .get(after_old_fd..)
        .ok_or_else(|| "Font object truncated before tail".to_string())?;
    let head = jp_font_obj_data
        .get(..fd_len_pos)
        .ok_or_else(|| "Font object truncated before data".to_string())?;

    let mut out = Vec::with_capacity(
        fd_len_pos + 4 + new_font_bytes.len() + tail.len() + 8,
    );
    out.extend_from_slice(head);
    out.extend_from_slice(&(new_font_bytes.len() as i32).to_le_bytes());
    out.extend_from_slice(new_font_bytes);
    let pad = (4 - (new_font_bytes.len() & 3)) & 3;
    out.resize(out.len() + pad, 0);
    out.extend_from_slice(tail);
    Ok(out)
}

pub fn clear_tmp_character_table(sdf_obj_data: &[u8]) -> Result<Vec<u8>, String> {
    let mut p = 28usize; // m_GameObject(12) + m_Enabled(4) + m_Script(12)
    let _ = read_aligned_string(sdf_obj_data, &mut p)?; // m_Name
    p = p.checked_add(4 + 12 + 4).ok_or_else(|| "TMP SDF offset overflow".to_string())?;
    let _ = read_aligned_string(sdf_obj_data, &mut p)?; // m_Version
    let _ = read_aligned_string(sdf_obj_data, &mut p)?; // m_SourceFontFileGUID
    p = p.checked_add(12 + 4).ok_or_else(|| "TMP SDF offset overflow".to_string())?;

    // m_FaceInfo: m_FaceIndex(4) + m_FamilyName(str) + m_StyleName(str) + 18 x 4B fields
    p = p.checked_add(4).ok_or_else(|| "TMP SDF offset overflow".to_string())?;
    let _ = read_aligned_string(sdf_obj_data, &mut p)?; // m_FamilyName
    let _ = read_aligned_string(sdf_obj_data, &mut p)?; // m_StyleName
    p = p.checked_add(18 * 4).ok_or_else(|| "TMP SDF offset overflow".to_string())?;

    // m_GlyphTable
    let glyph_count = usize::try_from(read_i32_le(sdf_obj_data, p)?)
        .map_err(|_| "Negative TMP glyph_count".to_string())?;
    p = p
        .checked_add(4)
        .and_then(|v| v.checked_add(glyph_count.checked_mul(52)?))
        .ok_or_else(|| "TMP glyph table overflow".to_string())?;

    // m_CharacterTable
    let char_table_pos = p;
    let char_count = usize::try_from(read_i32_le(sdf_obj_data, char_table_pos)?)
        .map_err(|_| "Negative TMP char_count".to_string())?;
    if char_count == 0 {
        return Ok(sdf_obj_data.to_vec());
    }

    let first_elem_type = read_i32_le(sdf_obj_data, char_table_pos.checked_add(4).ok_or_else(|| "TMP offset overflow".to_string())?)?;
    let first_scale = read_u32_le(sdf_obj_data, char_table_pos.checked_add(16).ok_or_else(|| "TMP offset overflow".to_string())?)?;
    if first_elem_type != 1 || first_scale != 0x3F800000 {
        return Err(format!(
            "TMP_FontAsset m_CharacterTable offset check failed (pos={char_table_pos}, elem={first_elem_type}, scale=0x{first_scale:08X})"
        ));
    }

    let char_bytes = char_count
        .checked_mul(16)
        .ok_or_else(|| "TMP character table size overflow".to_string())?;
    let after_char_table = char_table_pos
        .checked_add(4)
        .and_then(|v| v.checked_add(char_bytes))
        .ok_or_else(|| "TMP character table end overflow".to_string())?;
    let tail = sdf_obj_data
        .get(after_char_table..)
        .ok_or_else(|| "TMP_FontAsset truncated in m_CharacterTable".to_string())?;
    let new_len = sdf_obj_data
        .len()
        .checked_sub(char_bytes)
        .ok_or_else(|| "TMP character table underflow".to_string())?;
    let mut result = vec![0u8; new_len];
    result[..char_table_pos].copy_from_slice(&sdf_obj_data[..char_table_pos]);
    // count = 0 is already zeroed
    result[char_table_pos + 4..].copy_from_slice(tail);
    Ok(result)
}

#[derive(serde::Deserialize, Clone, Debug, Default)]
pub struct FontMetricsOverride {
    #[serde(default)]
    pub scale: Option<f32>,
    #[serde(default, alias = "ascentLine")]
    pub ascent_line: Option<f32>,
    #[serde(default, alias = "descentLine")]
    pub descent_line: Option<f32>,
    #[serde(default, alias = "lineHeight")]
    pub line_height: Option<f32>,
}

impl FontMetricsOverride {
    pub fn is_empty(&self) -> bool {
        self.scale.is_none()
            && self.ascent_line.is_none()
            && self.descent_line.is_none()
            && self.line_height.is_none()
    }
}

/// Patches `TMP_FontAsset.m_FaceInfo` (`m_Scale`, `m_LineHeight`, `m_AscentLine`, `m_DescentLine`)
/// in-place without changing object byte length.
pub fn patch_tmp_face_info(
    sdf_obj_data: &[u8],
    metrics: &FontMetricsOverride,
) -> Result<Vec<u8>, String> {
    if metrics.is_empty() {
        return Ok(sdf_obj_data.to_vec());
    }
    let mut p = 28usize; // m_GameObject(12) + m_Enabled(4) + m_Script(12)
    let _ = read_aligned_string(sdf_obj_data, &mut p)?; // m_Name
    p = p.checked_add(4 + 12 + 4).ok_or_else(|| "TMP FaceInfo offset overflow".to_string())?;
    let _ = read_aligned_string(sdf_obj_data, &mut p)?; // m_Version
    let _ = read_aligned_string(sdf_obj_data, &mut p)?; // m_SourceFontFileGUID
    p = p.checked_add(12 + 4).ok_or_else(|| "TMP FaceInfo offset overflow".to_string())?;

    // m_FaceInfo: m_FaceIndex(4) + m_FamilyName + m_StyleName + 18 x 4B fields
    p = p.checked_add(4).ok_or_else(|| "TMP FaceInfo offset overflow".to_string())?;
    let _ = read_aligned_string(sdf_obj_data, &mut p)?; // m_FamilyName
    let _ = read_aligned_string(sdf_obj_data, &mut p)?; // m_StyleName
    if p.checked_add(18 * 4).is_none_or(|end| end > sdf_obj_data.len()) {
        return Err("TMP_FontAsset m_FaceInfo truncated".into());
    }

    // UnityEngine.TextCore.FaceInfo 4B field offsets from `p`:
    // [0] m_PointSize, [1] m_Scale, [2] m_UnitsPerEM, [3] m_LineHeight,
    // [4] m_AscentLine, [5] m_CapLine, [6] m_MeanLine, [7] m_Baseline, [8] m_DescentLine
    let cur_scale = f32::from_le_bytes(sdf_obj_data[p + 4..p + 8].try_into().unwrap());
    if !cur_scale.is_finite() || cur_scale <= 0.0 || cur_scale > 100.0 {
        return Err(format!("TMP_FontAsset m_FaceInfo scale sanity check failed: {cur_scale}"));
    }

    let mut out = sdf_obj_data.to_vec();
    if let Some(v) = metrics.scale {
        out[p + 4..p + 8].copy_from_slice(&v.to_le_bytes());
    }
    if let Some(v) = metrics.line_height {
        out[p + 12..p + 16].copy_from_slice(&v.to_le_bytes());
    }
    if let Some(v) = metrics.ascent_line {
        out[p + 16..p + 20].copy_from_slice(&v.to_le_bytes());
    }
    if let Some(v) = metrics.descent_line {
        out[p + 32..p + 36].copy_from_slice(&v.to_le_bytes());
    }
    Ok(out)
}

pub fn read_static_text_pairs(obj_data: &[u8]) -> Result<HashMap<String, String>, String> {
    let mut p = 28usize;
    let _ = read_aligned_string(obj_data, &mut p)?; // m_Name
    let _ = read_aligned_string(obj_data, &mut p)?; // version
    let count = usize::try_from(read_i32_le(obj_data, p)?)
        .map_err(|_| "Negative StaticText pair count".to_string())?;
    p = p.checked_add(4).ok_or_else(|| "StaticText offset overflow".to_string())?;
    let min_bytes = count.checked_mul(8).ok_or_else(|| "StaticText count overflow".to_string())?;
    if p.checked_add(min_bytes).is_none_or(|end| end > obj_data.len()) {
        return Err("Truncated StaticText pair table".to_string());
    }
    let mut dict = HashMap::with_capacity(count);
    for _ in 0..count {
        let k = read_aligned_string(obj_data, &mut p)?;
        let v = read_aligned_string(obj_data, &mut p)?;
        dict.insert(k, v);
    }
    Ok(dict)
}

pub fn patch_static_text_pairs(
    jp_obj_data: &[u8],
    replacements: &HashMap<String, String>,
) -> Result<(Vec<u8>, usize, usize), String> {
    let mut p = 28usize;
    let _ = read_aligned_string(jp_obj_data, &mut p)?; // m_Name
    let _ = read_aligned_string(jp_obj_data, &mut p)?; // version
    let count = usize::try_from(read_i32_le(jp_obj_data, p)?)
        .map_err(|_| "Negative StaticText pair count".to_string())?;
    p = p.checked_add(4).ok_or_else(|| "StaticText offset overflow".to_string())?;
    let min_bytes = count.checked_mul(8).ok_or_else(|| "StaticText count overflow".to_string())?;
    if p.checked_add(min_bytes).is_none_or(|end| end > jp_obj_data.len()) {
        return Err("Truncated StaticText pair table".to_string());
    }

    let mut out = Vec::with_capacity(jp_obj_data.len());
    out.extend_from_slice(&jp_obj_data[..p]);

    let mut replaced = 0usize;
    for _ in 0..count {
        let k = read_aligned_string(jp_obj_data, &mut p)?;
        let mut v = read_aligned_string(jp_obj_data, &mut p)?;
        if let Some(new_val) = replacements.get(&k) {
            if new_val != &v {
                v = new_val.clone();
                replaced += 1;
            }
        }
        write_aligned_string(&mut out, &k);
        write_aligned_string(&mut out, &v);
    }

    if p < jp_obj_data.len() {
        out.extend_from_slice(&jp_obj_data[p..]);
    }
    Ok((out, count, replaced))
}

pub fn read_text_asset_script(obj_data: &[u8]) -> Result<String, String> {
    let mut p = 0usize;
    let _ = read_aligned_string(obj_data, &mut p)?; // m_Name
    read_aligned_string(obj_data, &mut p) // m_Script
}

pub fn build_text_asset(name: &str, new_script: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(name.len() + new_script.len() + 32);
    write_aligned_string(&mut out, name);
    write_aligned_string(&mut out, new_script);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_sf_header(file_sz: i64, data_off: i64, extra: &[u8]) -> Vec<u8> {
        let mut raw = vec![0u8; 48];
        raw[8..12].copy_from_slice(&22u32.to_be_bytes()); // version 22
        raw[20..24].copy_from_slice(&16u32.to_be_bytes()); // metadata_size
        raw[24..32].copy_from_slice(&file_sz.to_be_bytes());
        raw[32..40].copy_from_slice(&data_off.to_be_bytes());
        raw.extend_from_slice(extra);
        raw
    }

    #[test]
    fn parse_and_helpers_reject_truncated_negative_and_oob_buffers_without_panic() {
        // Too short
        assert!(SerializedFileDoc::parse(Vec::new()).is_err());
        assert!(SerializedFileDoc::parse(vec![0u8; 32]).is_err());

        // Unterminated unityVersion string
        let mut extra_unterm = vec![b'2'; 32];
        let total = (48 + extra_unterm.len()) as i64;
        let unterminated = make_sf_header(total, 48, &extra_unterm);
        assert!(SerializedFileDoc::parse(unterminated).is_err());

        // Negative type_count
        extra_unterm.clear();
        extra_unterm.extend_from_slice(b"2022.3\0");
        extra_unterm.extend_from_slice(&19i32.to_le_bytes()); // targetPlatform
        extra_unterm.push(0); // enable_type_tree = false
        extra_unterm.extend_from_slice(&(-1i32).to_le_bytes()); // type_count = -1
        let total = (48 + extra_unterm.len()) as i64;
        assert!(SerializedFileDoc::parse(make_sf_header(total, 48, &extra_unterm)).is_err());

        // Huge type_count exceeding remaining bytes
        let mut extra_huge = Vec::new();
        extra_huge.extend_from_slice(b"2022.3\0");
        extra_huge.extend_from_slice(&19i32.to_le_bytes());
        extra_huge.push(0);
        extra_huge.extend_from_slice(&50_000i32.to_le_bytes());
        let total = (48 + extra_huge.len()) as i64;
        assert!(SerializedFileDoc::parse(make_sf_header(total, 48, &extra_huge)).is_err());

        // Negative type_tree node_count
        let mut extra_neg_tt = Vec::new();
        extra_neg_tt.extend_from_slice(b"2022.3\0");
        extra_neg_tt.extend_from_slice(&19i32.to_le_bytes());
        extra_neg_tt.push(1); // enable_type_tree = true
        extra_neg_tt.extend_from_slice(&1i32.to_le_bytes()); // 1 type
        extra_neg_tt.extend_from_slice(&49i32.to_le_bytes()); // class_id = 49
        extra_neg_tt.extend_from_slice(&[0u8; 3]); // stripped + scriptTypeIndex
        extra_neg_tt.extend_from_slice(&[0u8; 16]); // oldTypeHash
        extra_neg_tt.extend_from_slice(&(-1i32).to_le_bytes()); // node_count = -1
        extra_neg_tt.extend_from_slice(&0i32.to_le_bytes()); // str_buf_len
        let total = (48 + extra_neg_tt.len()) as i64;
        assert!(SerializedFileDoc::parse(make_sf_header(total, 48, &extra_neg_tt)).is_err());

        // OOB object byte_start/byte_size
        let mut extra_oob_obj = Vec::new();
        extra_oob_obj.extend_from_slice(b"2022.3\0");
        extra_oob_obj.extend_from_slice(&19i32.to_le_bytes());
        extra_oob_obj.push(0);
        extra_oob_obj.extend_from_slice(&1i32.to_le_bytes()); // 1 type
        extra_oob_obj.extend_from_slice(&49i32.to_le_bytes());
        extra_oob_obj.extend_from_slice(&[0u8; 19]);
        extra_oob_obj.extend_from_slice(&1i32.to_le_bytes()); // 1 obj
        while (48 + extra_oob_obj.len()) & 3 != 0 {
            extra_oob_obj.push(0);
        }
        extra_oob_obj.extend_from_slice(&1i64.to_le_bytes()); // path_id
        extra_oob_obj.extend_from_slice(&0i64.to_le_bytes()); // byte_start
        extra_oob_obj.extend_from_slice(&9999u32.to_le_bytes()); // byte_size OOB
        extra_oob_obj.extend_from_slice(&0i32.to_le_bytes()); // type_id
        let total = (48 + extra_oob_obj.len()) as i64;
        assert!(SerializedFileDoc::parse(make_sf_header(total, total, &extra_oob_obj)).is_err());

        // Aligned string / object helpers reject truncated and negative-length inputs
        assert!(read_text_asset_script(&[]).is_err());
        assert!(read_text_asset_script(&(-4i32).to_le_bytes()).is_err());
        assert!(read_static_text_pairs(&[0u8; 16]).is_err());
        assert!(patch_static_text_pairs(&[0u8; 16], &HashMap::new()).is_err());
        assert!(replace_font_data(&[0u8; 16], b"ttf").is_err());
        assert!(clear_tmp_character_table(&[0u8; 16]).is_err());
        assert!(patch_tmp_face_info(&[0u8; 16], &FontMetricsOverride { scale: Some(1.0), ..Default::default() }).is_err());
    }
}
