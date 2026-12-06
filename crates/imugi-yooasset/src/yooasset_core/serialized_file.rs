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
fn read_u32_be(buf: &[u8], off: usize) -> u32 {
    u32::from_be_bytes(buf[off..off + 4].try_into().unwrap())
}

#[inline]
fn read_i64_be(buf: &[u8], off: usize) -> i64 {
    i64::from_be_bytes(buf[off..off + 8].try_into().unwrap())
}

#[inline]
fn read_i32_le(buf: &[u8], off: usize) -> i32 {
    i32::from_le_bytes(buf[off..off + 4].try_into().unwrap())
}

#[inline]
fn read_u32_le(buf: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(buf[off..off + 4].try_into().unwrap())
}

#[inline]
fn read_i64_le(buf: &[u8], off: usize) -> i64 {
    i64::from_le_bytes(buf[off..off + 8].try_into().unwrap())
}

fn try_read_object_name(cls: i32, data: &[u8]) -> String {
    if (cls == 49 || cls == 128) && data.len() >= 4 {
        let nl = read_i32_le(data, 0);
        if nl > 0 && nl < 256 && 4 + (nl as usize) <= data.len() {
            return String::from_utf8_lossy(&data[4..4 + nl as usize]).into_owned();
        }
    } else if cls == 114 && data.len() >= 32 {
        let nl = read_i32_le(data, 28);
        if nl > 0 && nl < 256 && 32 + (nl as usize) <= data.len() {
            return String::from_utf8_lossy(&data[32..32 + nl as usize]).into_owned();
        }
    }
    String::new()
}

fn read_aligned_string(data: &[u8], p: &mut usize) -> String {
    let len = read_i32_le(data, *p) as usize;
    *p += 4;
    let s = if len > 0 {
        String::from_utf8_lossy(&data[*p..*p + len]).into_owned()
    } else {
        String::new()
    };
    *p += (len + 3) & !3;
    s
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
        let ver = read_u32_be(&raw, 8);
        if !(22..=30).contains(&ver) {
            return Err(format!("Unsupported Unity SerializedFile version: {ver}"));
        }
        let meta_sz = read_u32_be(&raw, 20);
        let file_sz = read_i64_be(&raw, 24);
        let data_off = read_i64_be(&raw, 32);
        if file_sz <= 0 || file_sz as usize > raw.len() || data_off < 48 || data_off as usize > raw.len() {
            return Err("Invalid SerializedFile header offsets".to_string());
        }

        let mut p = 48usize;
        while p < raw.len() && raw[p] != 0 {
            p += 1;
        }
        if p + 10 > raw.len() { return Err("Truncated SerializedFile header".into()); }
        p += 1; // unityVersion
        p += 4; // targetPlatform
        let enable_type_tree = raw[p] != 0;
        p += 1;
        let type_count = read_i32_le(&raw, p);
        if type_count < 0 || type_count > 100_000 { return Err("Invalid type_count".into()); }
        let type_count = type_count as usize;
        p += 4;
        let mut class_ids = Vec::with_capacity(type_count);
        for _ in 0..type_count {
            if p + 23 > raw.len() { return Err("Truncated type table".into()); }
            let cls = read_i32_le(&raw, p);
            p += 4;
            class_ids.push(cls);
            p += 3; // isStripped (1) + scriptTypeIndex (2)
            if cls == 114 {
                p += 16; // scriptID
            }
            p += 16; // oldTypeHash
            if p > raw.len() { return Err("Truncated type hash".into()); }
            if enable_type_tree {
                if p + 8 > raw.len() { return Err("Truncated type tree header".into()); }
                let node_count = read_i32_le(&raw, p) as usize;
                p += 4;
                let str_buf_len = read_i32_le(&raw, p) as usize;
                p += 4;
                p = p.saturating_add(node_count.saturating_mul(32)).saturating_add(str_buf_len);
                if p + 4 > raw.len() { return Err("Truncated type tree body".into()); }
                let dep_count = read_i32_le(&raw, p) as usize;
                p = p.saturating_add(4).saturating_add(dep_count.saturating_mul(4));
                if p > raw.len() { return Err("Truncated type tree deps".into()); }
            }
        }

        if p + 4 > raw.len() { return Err("Truncated object count".into()); }
        let obj_count = read_i32_le(&raw, p);
        if obj_count < 0 || obj_count > 500_000 { return Err("Invalid obj_count".into()); }
        let obj_count = obj_count as usize;
        p += 4;
        let mut objs = Vec::with_capacity(obj_count);
        for i in 0..obj_count {
            p = (p + 3) & !3;
            if p + 24 > raw.len() { return Err("Truncated object entry".into()); }
            let entry_off = p;
            let path_id = read_i64_le(&raw, p);
            p += 8;
            let byte_start = read_i64_le(&raw, p);
            p += 8;
            let byte_size = read_u32_le(&raw, p);
            p += 4;
            let type_id = read_i32_le(&raw, p);
            p += 4;
            let Some(&cls) = (type_id >= 0).then(|| class_ids.get(type_id as usize)).flatten() else {
                return Err("Invalid object type_id".into());
            };

            let abs = (data_off + byte_start) as usize;
            let end = abs.checked_add(byte_size as usize).ok_or_else(|| "Object span overflow".to_string())?;
            if byte_start < 0 || end > raw.len() { return Err("Object data out of bounds".into()); }
            let obj_data = raw[abs..end].to_vec();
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
    let name = read_aligned_string(font_obj_data, &mut p);
    if p + 56 > font_obj_data.len() {
        return None;
    }
    p += 52;
    let rect_count = read_i32_le(font_obj_data, p).max(0) as usize;
    p = p.checked_add(4 + rect_count.checked_mul(44)?)?;
    if p + 4 > font_obj_data.len() {
        return None;
    }
    let kern_count = read_i32_le(font_obj_data, p).max(0) as usize;
    p = p.checked_add(4 + kern_count.checked_mul(8)?)?.checked_add(4)?;
    if p + 4 > font_obj_data.len() {
        return None;
    }
    let fd_len = read_i32_le(font_obj_data, p).max(0) as usize;
    if fd_len == 0 || p + 4 + fd_len > font_obj_data.len() {
        return None;
    }
    Some((name, font_obj_data[p + 4..p + 4 + fd_len].to_vec()))
}

pub fn replace_font_data(jp_font_obj_data: &[u8], new_font_bytes: &[u8]) -> Vec<u8> {
    let mut p = 0usize;
    let _ = read_aligned_string(jp_font_obj_data, &mut p); // m_Name
    p += 52;
    let rect_count = read_i32_le(jp_font_obj_data, p) as usize;
    p += 4 + rect_count * 44;
    let kern_count = read_i32_le(jp_font_obj_data, p) as usize;
    p += 4 + kern_count * 8;
    p += 4; // m_PixelScale

    let fd_len_pos = p;
    let old_fd_len = read_i32_le(jp_font_obj_data, p) as usize;
    let after_old_fd = p + 4 + ((old_fd_len + 3) & !3);

    let mut out = Vec::with_capacity(
        fd_len_pos + 4 + new_font_bytes.len() + (jp_font_obj_data.len() - after_old_fd) + 8,
    );
    out.extend_from_slice(&jp_font_obj_data[..fd_len_pos]);
    out.extend_from_slice(&(new_font_bytes.len() as i32).to_le_bytes());
    out.extend_from_slice(new_font_bytes);
    let pad = (4 - (new_font_bytes.len() & 3)) & 3;
    out.resize(out.len() + pad, 0);
    out.extend_from_slice(&jp_font_obj_data[after_old_fd..]);
    out
}

pub fn clear_tmp_character_table(sdf_obj_data: &[u8]) -> Result<Vec<u8>, String> {
    let mut p = 28usize; // m_GameObject(12) + m_Enabled(4) + m_Script(12)
    let _ = read_aligned_string(sdf_obj_data, &mut p); // m_Name
    p += 4; // hashCode
    p += 12; // material
    p += 4; // materialHashCode
    let _ = read_aligned_string(sdf_obj_data, &mut p); // m_Version
    let _ = read_aligned_string(sdf_obj_data, &mut p); // m_SourceFontFileGUID
    p += 12; // m_SourceFontFile
    p += 4; // m_AtlasPopulationMode

    // m_FaceInfo: m_FaceIndex(4) + m_FamilyName(str) + m_StyleName(str) + 18 x 4B fields
    p += 4;
    let _ = read_aligned_string(sdf_obj_data, &mut p); // m_FamilyName
    let _ = read_aligned_string(sdf_obj_data, &mut p); // m_StyleName
    p += 18 * 4;

    // m_GlyphTable
    let glyph_count = read_i32_le(sdf_obj_data, p) as usize;
    p += 4 + glyph_count * 52;

    // m_CharacterTable
    let char_table_pos = p;
    let char_count = read_i32_le(sdf_obj_data, char_table_pos) as usize;
    if char_count == 0 {
        return Ok(sdf_obj_data.to_vec());
    }

    let first_elem_type = read_i32_le(sdf_obj_data, char_table_pos + 4);
    let first_scale = read_u32_le(sdf_obj_data, char_table_pos + 16);
    if first_elem_type != 1 || first_scale != 0x3F800000 {
        return Err(format!(
            "TMP_FontAsset m_CharacterTable offset check failed (pos={char_table_pos}, elem={first_elem_type}, scale=0x{first_scale:08X})"
        ));
    }

    let after_char_table = char_table_pos + 4 + char_count * 16;
    let mut result = vec![0u8; sdf_obj_data.len() - char_count * 16];
    result[..char_table_pos].copy_from_slice(&sdf_obj_data[..char_table_pos]);
    // count = 0 is already zeroed
    result[char_table_pos + 4..].copy_from_slice(&sdf_obj_data[after_char_table..]);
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
    let _ = read_aligned_string(sdf_obj_data, &mut p); // m_Name
    p += 4 + 12 + 4; // hashCode + material + materialHashCode
    let _ = read_aligned_string(sdf_obj_data, &mut p); // m_Version
    let _ = read_aligned_string(sdf_obj_data, &mut p); // m_SourceFontFileGUID
    p += 12 + 4; // m_SourceFontFile + m_AtlasPopulationMode

    // m_FaceInfo: m_FaceIndex(4) + m_FamilyName + m_StyleName + 18 x 4B fields
    p += 4;
    let _ = read_aligned_string(sdf_obj_data, &mut p); // m_FamilyName
    let _ = read_aligned_string(sdf_obj_data, &mut p); // m_StyleName
    if p + 18 * 4 > sdf_obj_data.len() {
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

pub fn read_static_text_pairs(obj_data: &[u8]) -> HashMap<String, String> {
    let mut p = 28usize;
    let _ = read_aligned_string(obj_data, &mut p); // m_Name
    let _ = read_aligned_string(obj_data, &mut p); // version
    let count = read_i32_le(obj_data, p) as usize;
    p += 4;
    let mut dict = HashMap::with_capacity(count);
    for _ in 0..count {
        let k = read_aligned_string(obj_data, &mut p);
        let v = read_aligned_string(obj_data, &mut p);
        dict.insert(k, v);
    }
    dict
}

pub fn patch_static_text_pairs(
    jp_obj_data: &[u8],
    replacements: &HashMap<String, String>,
) -> (Vec<u8>, usize, usize) {
    let mut p = 28usize;
    let _ = read_aligned_string(jp_obj_data, &mut p); // m_Name
    let _ = read_aligned_string(jp_obj_data, &mut p); // version
    let count_pos = p;
    let count = read_i32_le(jp_obj_data, p) as usize;
    p += 4;

    let mut out = Vec::with_capacity(jp_obj_data.len());
    out.extend_from_slice(&jp_obj_data[..count_pos + 4]);

    let mut replaced = 0usize;
    for _ in 0..count {
        let k = read_aligned_string(jp_obj_data, &mut p);
        let mut v = read_aligned_string(jp_obj_data, &mut p);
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
    (out, count, replaced)
}

pub fn read_text_asset_script(obj_data: &[u8]) -> String {
    let mut p = 0usize;
    let _ = read_aligned_string(obj_data, &mut p); // m_Name
    read_aligned_string(obj_data, &mut p) // m_Script
}

pub fn build_text_asset(name: &str, new_script: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(name.len() + new_script.len() + 32);
    write_aligned_string(&mut out, name);
    write_aligned_string(&mut out, new_script);
    out
}
