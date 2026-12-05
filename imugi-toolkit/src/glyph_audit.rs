use crate::schema::MasterDocument;
use serde::Serialize;
use std::fs;
use std::path::Path;

#[derive(Serialize, Clone, Debug, Default)]
pub struct GlyphAuditSummary {
    pub font_path: String,
    pub px_size: f32,
    pub checked_entries: usize,
    pub px_over_budget: usize,
    pub missing_glyphs: usize,
    pub samples: Vec<String>,
}

/// Returns true for zero-width Thai combining marks (above/below vowels, tone marks, and TMP PUA forms).
#[inline]
pub fn is_zero_width_thai_mark(ch: char) -> bool {
    let cp = ch as u32;
    matches!(
        cp,
        0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E | 0xF700..=0xF71A | 0x200B | 0xFEFF
    )
}

/// Strips RichText tags (`<...>`) so only visible characters are measured.
fn strip_richtext_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for ch in s.chars() {
        match ch {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out
}

/// Measures the rendered pixel width of `text` using real TTF glyph advances,
/// ignoring 0-width Thai combining marks and RichText markup tags.
pub fn measure_px(face: &ttf_parser::Face<'_>, text: &str, px_size: f32) -> (f32, usize) {
    let upem = face.units_per_em().max(1) as f32;
    let scale = px_size / upem;
    let plain = strip_richtext_tags(text);
    let mut width = 0.0f32;
    let mut missing = 0usize;

    for ch in plain.chars() {
        if ch == '\n' || ch == '\r' || is_zero_width_thai_mark(ch) {
            continue;
        }
        if let Some(gid) = face.glyph_index(ch) {
            if let Some(adv) = face.glyph_hor_advance(gid) {
                width += (adv as f32) * scale;
            }
        } else if !ch.is_whitespace() {
            missing += 1;
            width += px_size * 0.5;
        }
    }
    (width, missing)
}

pub fn audit_pixel_budget(
    master_path: &Path,
    ttf_path: &Path,
    px_size: f32,
) -> Result<GlyphAuditSummary, String> {
    if !ttf_path.is_file() {
        return Err(format!("TTF font not found: {}", ttf_path.display()));
    }
    let font_bytes = fs::read(ttf_path)
        .map_err(|e| format!("Failed reading TTF {}: {e}", ttf_path.display()))?;
    let face = ttf_parser::Face::parse(&font_bytes, 0)
        .map_err(|e| format!("Failed parsing TTF {}: {e}", ttf_path.display()))?;

    let raw = fs::read_to_string(master_path)
        .map_err(|e| format!("Read master {}: {e}", master_path.display()))?;
    let doc: MasterDocument = serde_json::from_str(raw.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("Parse master {}: {e}", master_path.display()))?;

    let mut summary = GlyphAuditSummary {
        font_path: ttf_path.display().to_string(),
        px_size,
        ..GlyphAuditSummary::default()
    };

    for (k, e) in &doc.entries {
        if e.target.trim().is_empty() {
            continue;
        }
        let is_budgeted = k.starts_with("static_ui:") || e.max_bytes.is_some();
        if !is_budgeted {
            continue;
        }
        summary.checked_entries += 1;
        let (tgt_px, missing) = measure_px(&face, &e.target, px_size);
        if missing > 0 {
            summary.missing_glyphs += missing;
            if summary.samples.len() < 20 {
                summary.samples.push(format!("missing_glyphs [{k}]: {missing} glyph(s)"));
            }
        }
        let (src_px, src_missing) = measure_px(&face, &e.source, px_size);
        let budget_px = if src_missing == 0 && src_px > 0.0 {
            src_px * 1.35
        } else if let Some(mb) = e.max_bytes {
            (mb as f32) * px_size * 0.5
        } else {
            (e.source.chars().count().max(1) as f32) * px_size * 1.35
        };
        if tgt_px > budget_px && tgt_px > px_size * 4.0 {
            summary.px_over_budget += 1;
            if summary.samples.len() < 20 {
                summary.samples.push(format!(
                    "px_over_budget [{k}]: {:.1}px > {:.1}px",
                    tgt_px, budget_px
                ));
            }
        }
    }
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_width_thai_marks_are_classified_correctly() {
        assert!(is_zero_width_thai_mark('\u{0E31}')); // ั
        assert!(is_zero_width_thai_mark('\u{0E34}')); // ิ
        assert!(is_zero_width_thai_mark('\u{0E48}')); // ่
        assert!(is_zero_width_thai_mark('\u{0E4C}')); // ์
        assert!(is_zero_width_thai_mark('\u{F70A}')); // PUA tone mark
        assert!(is_zero_width_thai_mark('\u{200B}')); // ZWSP
        assert!(!is_zero_width_thai_mark('ก'));
        assert!(!is_zero_width_thai_mark('า'));
        assert!(!is_zero_width_thai_mark('A'));
    }

    #[test]
    fn measures_real_ttf_width_ignoring_combining_marks_when_system_font_available() {
        let cand = Path::new(r"C:\Windows\Fonts\tahoma.ttf");
        if !cand.is_file() {
            return;
        }
        let bytes = fs::read(cand).unwrap();
        let face = ttf_parser::Face::parse(&bytes, 0).unwrap();
        let (w_base, m1) = measure_px(&face, "ก", 24.0);
        let (w_marked, m2) = measure_px(&face, "กิ่", 24.0);
        assert_eq!(m1, 0);
        assert_eq!(m2, 0);
        assert!((w_base - w_marked).abs() < 0.01, "combining marks must add 0px: {w_base} vs {w_marked}");
    }
}
