//! Build-time Thai Unicode normalization, context-aware word wrapping (`U+200B`),
//! non-breaking space (`U+00A0`) insertion, and Unity TextMeshPro PUA (`U+F700..U+F71A`)
//! mark shaping.
//!
//! Architectural discipline:
//! - `translation_master.json` remains 100% pure Unicode (no PUA codepoints and no
//!   build-time `U+200B` pollution). All passes in this module execute at `build-patch`
//!   or `build-pack` time.
//! - Dual-mode shaping:
//!   - `ShapingMode::FixedSlot` (`static_ui`): strips `U+200B`, normalizes invalid
//!     sequences without expanding byte length, and applies strict 1:1 UTF-8 byte-preserving
//!     PUA mapping (`U+0E00..U+0E7F` and `U+F700..U+F71A` are both 3 bytes in UTF-8).
//!   - `ShapingMode::FlexibleSlot` (`VStringPool`, `table_data`, CSV, RPG Maker, Godot):
//!     full Thai Unicode normalization, `NBSP` before `ๆ` and short numeric units,
//!     context-aware `U+200B` word segmentation (`icu_segmenter` + optional `custom_dictionary`),
//!     and optional TMP PUA shaping including `ำ` decomposition after tall-stem `ป`/`ฝ`/`ฟ`.
//! - SIL OFL 1.1 multi-role font slot pairing:
//!   - UI Sans slots (e.g. `a00` Regular / `b00` Medium): Noto Sans Thai Looped (SIL OFL 1.1),
//!     carrying full PUA `U+F700..U+F71A` glyphs for crisp HUD/menu readability.
//!   - Title / Story Display slot (e.g. `c00` Bold or Serif): Noto Sans Thai Looped Bold or
//!     Noto Serif Thai (SIL OFL 1.1), paired via `driver_config.font_slots` with matching PUA
//!     glyph coverage so titles, headers, and narrative passages stay legible without mark clash.

use icu_segmenter::options::{LineBreakOptions, WordBreakInvariantOptions};
use icu_segmenter::{LineSegmenter, WordSegmenter};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShapingMode {
    FixedSlot,
    FlexibleSlot,
}

impl Default for ShapingMode {
    fn default() -> Self {
        Self::FlexibleSlot
    }
}

#[derive(Clone, Debug)]
pub struct ThaiShaperOptions<'a> {
    pub mode: ShapingMode,
    /// Map combining marks and tailless bases into Unity TMP PUA `U+F700..U+F71A`.
    /// Enabled for Unity TMP (`yooasset_v231`); disabled for native HarfBuzz/Chromium engines.
    pub apply_tmp_pua: bool,
    /// Insert context-aware `U+200B` break points in `FlexibleSlot` mode.
    pub word_wrap: bool,
    /// Minimum character count before inserting `U+200B` (0 wraps all multi-word Thai strings).
    pub min_wrap_chars: usize,
    /// Optional glossary terms that must never be split by `U+200B`.
    pub custom_dictionary: &'a [String],
}

impl Default for ThaiShaperOptions<'_> {
    fn default() -> Self {
        Self {
            mode: ShapingMode::FlexibleSlot,
            apply_tmp_pua: true,
            word_wrap: true,
            min_wrap_chars: 0,
            custom_dictionary: &[],
        }
    }
}

/// Unified entry point for build-time Thai text processing.
pub fn process_thai(input: &str, opts: &ThaiShaperOptions<'_>) -> String {
    if !contains_thai(input) {
        return match opts.mode {
            ShapingMode::FixedSlot => input.replace('\u{200B}', ""),
            ShapingMode::FlexibleSlot => input.to_string(),
        };
    }

    match opts.mode {
        ShapingMode::FixedSlot => {
            let no_zwsp = input.replace('\u{200B}', "");
            let normalized = normalize_thai_unicode(&no_zwsp);
            if opts.apply_tmp_pua {
                shape_thai_pua_inner(&normalized, false)
            } else {
                normalized
            }
        }
        ShapingMode::FlexibleSlot => {
            let no_zwsp = input.replace('\u{200B}', "");
            let normalized = normalize_thai_unicode(&no_zwsp);
            let with_nbsp = apply_thai_nbsp(&normalized);
            let wrapped = if opts.word_wrap && with_nbsp.chars().count() >= opts.min_wrap_chars {
                insert_thai_word_wrap(&with_nbsp, opts.custom_dictionary)
            } else {
                with_nbsp
            };
            if opts.apply_tmp_pua {
                shape_thai_pua_inner(&wrapped, true)
            } else {
                wrapped
            }
        }
    }
}

/// Strict 1:1 UTF-8 byte-preserving TMP PUA shaper (`FixedSlot` mode).
/// Normalizes invalid Thai sequences, strips `U+200B`, maps `ญ`/`ฐ` before below-vowels
/// and shifts upper/below/tone marks without expanding `ำ` or inserting `U+200B`.
pub fn shape_thai_for_tmp(input: &str) -> String {
    process_thai(
        input,
        &ThaiShaperOptions {
            mode: ShapingMode::FixedSlot,
            apply_tmp_pua: true,
            word_wrap: false,
            min_wrap_chars: 0,
            custom_dictionary: &[],
        },
    )
}

/// Full `FlexibleSlot` Unity TMP pipeline: normalization + `NBSP` + context-aware
/// `U+200B` word-wrap + PUA shaping with `ำ` decomposition after `ป`/`ฝ`/`ฟ`.
pub fn shape_thai_flexible_tmp(input: &str, custom_dictionary: &[String]) -> String {
    process_thai(
        input,
        &ThaiShaperOptions {
            mode: ShapingMode::FlexibleSlot,
            apply_tmp_pua: true,
            word_wrap: true,
            min_wrap_chars: 0,
            custom_dictionary,
        },
    )
}

/// Pure-Unicode `FlexibleSlot` pipeline for engines with native OpenType GPOS shaping
/// (RPG Maker MV/MZ, Godot CSV/JSON): normalization + `NBSP` + `U+200B` word-wrap on
/// longer phrases without inserting TMP PUA codepoints.
pub fn shape_thai_flexible_unicode(input: &str, custom_dictionary: &[String]) -> String {
    process_thai(
        input,
        &ThaiShaperOptions {
            mode: ShapingMode::FlexibleSlot,
            apply_tmp_pua: false,
            word_wrap: true,
            min_wrap_chars: 16,
            custom_dictionary,
        },
    )
}

/// Normalizes common invalid Thai Unicode sequences without increasing UTF-8 byte length:
/// - `เเ` (`U+0E40 U+0E40`) -> `แ` (`U+0E41`)
/// - `ำ` + tone -> tone + `ำ`
/// - tone/mark before upper/lower vowel -> vowel + tone/mark
/// - duplicate combining marks in the same cluster -> single mark
pub fn normalize_thai_unicode(input: &str) -> String {
    if !contains_thai(input) {
        return input.to_string();
    }
    let raw_chars: Vec<char> = input.chars().collect();
    // Pass 1: collapse double Sara E (เเ) -> Sara Ae (แ)
    let mut chars = Vec::with_capacity(raw_chars.len());
    let mut i = 0usize;
    while i < raw_chars.len() {
        if raw_chars[i] == '\u{0E40}' && raw_chars.get(i + 1) == Some(&'\u{0E40}') {
            chars.push('\u{0E41}');
            i += 2;
        } else {
            chars.push(raw_chars[i]);
            i += 1;
        }
    }

    // Pass 2: normalize combining mark clusters
    let mut out = String::with_capacity(input.len());
    let mut idx = 0usize;
    while idx < chars.len() {
        let ch = chars[idx];
        if !is_cluster_mark(ch) {
            out.push(ch);
            idx += 1;
            continue;
        }
        let mut below: Option<char> = None;
        let mut upper: Option<char> = None;
        let mut tone: Option<char> = None;
        let mut has_sara_am = false;
        while idx < chars.len() {
            let m = chars[idx];
            if is_below_vowel(m) {
                if has_sara_am {
                    break;
                }
                below.get_or_insert(m);
                idx += 1;
            } else if is_upper_vowel(m) {
                if has_sara_am {
                    break;
                }
                upper.get_or_insert(m);
                idx += 1;
            } else if is_tone_or_mark(m) || m == '\u{0E4E}' {
                tone.get_or_insert(m);
                idx += 1;
            } else if m == '\u{0E33}' {
                if has_sara_am {
                    break;
                }
                has_sara_am = true;
                idx += 1;
            } else {
                break;
            }
        }
        if let Some(b) = below {
            out.push(b);
        }
        if let Some(u) = upper {
            out.push(u);
        }
        if let Some(t) = tone {
            out.push(t);
        }
        if has_sara_am {
            out.push('\u{0E33}');
        }
    }
    out
}

/// Returns a short diagnostic code if `input` contains an invalid Thai Unicode sequence
/// or stray PUA codepoints (`U+F700..U+F71A`) that must not appear in `translation_master.json`.
pub fn find_invalid_thai_sequence(input: &str) -> Option<&'static str> {
    if !input
        .chars()
        .any(|c| is_thai(c) || ('\u{F700}'..='\u{F71A}').contains(&c))
    {
        return None;
    }
    let chars: Vec<char> = input.chars().collect();
    let mut seen_upper = false;
    let mut seen_below = false;
    let mut seen_tone = false;

    for (i, &ch) in chars.iter().enumerate() {
        let next = chars.get(i + 1).copied();
        if ('\u{F700}'..='\u{F71A}').contains(&ch) {
            return Some("pua_in_master");
        }
        if ch == '\u{0E40}' && next == Some('\u{0E40}') {
            return Some("double_sara_e");
        }
        if ch == '\u{0E33}' && next.is_some_and(is_tone_only) {
            return Some("sara_am_before_tone");
        }
        if is_tone_or_mark(ch) && next.is_some_and(|n| is_upper_vowel(n) || is_below_vowel(n)) {
            return Some("tone_before_vowel");
        }
        if is_upper_vowel(ch) {
            if seen_upper {
                return Some("duplicate_combining_mark");
            }
            seen_upper = true;
        } else if is_below_vowel(ch) {
            if seen_below {
                return Some("duplicate_combining_mark");
            }
            seen_below = true;
        } else if is_tone_or_mark(ch) || ch == '\u{0E4E}' {
            if seen_tone {
                return Some("duplicate_combining_mark");
            }
            seen_tone = true;
        } else {
            seen_upper = false;
            seen_below = false;
            seen_tone = false;
        }
    }
    None
}

/// Replaces regular ASCII spaces before `ๆ` (`U+0E46`) and between numbers/placeholders
/// and short numeric units with non-breaking space (`U+00A0`), skipping protected tokens.
pub fn apply_thai_nbsp(input: &str) -> String {
    if !input.contains(' ') {
        return input.to_string();
    }
    let spans = split_protected_spans(input);
    let mut out = String::with_capacity(input.len() + 16);
    let mut prev_last_char: Option<char> = None;

    for (span, protected) in spans {
        if protected {
            out.push_str(span);
            prev_last_char = span.chars().next_back();
            continue;
        }
        let bytes = span.as_bytes();
        let mut cursor = 0usize;
        while cursor < bytes.len() {
            let Some(rel_sp) = span[cursor..].find(' ') else {
                out.push_str(&span[cursor..]);
                prev_last_char = span[cursor..].chars().next_back().or(prev_last_char);
                break;
            };
            let sp_idx = cursor + rel_sp;
            if sp_idx > cursor {
                out.push_str(&span[cursor..sp_idx]);
                prev_last_char = span[cursor..sp_idx].chars().next_back();
            }
            let after = &span[sp_idx + 1..];
            let next_ch = after.chars().next();
            let before_mai_yamok = next_ch == Some('\u{0E46}');
            let before_unit = prev_last_char.is_some_and(is_numeric_or_placeholder_end)
                && starts_with_short_unit(after);

            if before_mai_yamok || before_unit {
                out.push('\u{00A0}');
                prev_last_char = Some('\u{00A0}');
            } else {
                out.push(' ');
                prev_last_char = Some(' ');
            }
            cursor = sp_idx + 1;
        }
    }
    out
}

/// Inserts context-aware `U+200B` word-wrap points across Thai text using Pure-Rust
/// `icu_segmenter`, respecting `custom_dictionary` no-break terms and strictly skipping
/// `<...>` RichText tags, `{0}`/`%s`/`\N[1]` placeholders, mid-syllable clusters, and
/// opening/closing punctuation.
pub fn insert_thai_word_wrap(input: &str, custom_dictionary: &[String]) -> String {
    let clean = input.replace('\u{200B}', "");
    if !contains_thai(&clean) {
        return clean;
    }
    let segmenter = LineSegmenter::new_dictionary(LineBreakOptions::default());
    let spans = split_protected_spans(&clean);
    let mut out = String::with_capacity(clean.len() + clean.len() / 6);

    for (span, protected) in spans {
        if protected || !contains_thai(span) {
            out.push_str(span);
            continue;
        }
        let no_break_ranges = find_custom_dictionary_ranges(span, custom_dictionary);
        let mut last = 0usize;
        for b in segmenter.segment_str(span) {
            if b == 0 || b >= span.len() || b <= last {
                continue;
            }
            if !can_insert_zwsp_at(span, b, &no_break_ranges) {
                continue;
            }
            out.push_str(&span[last..b]);
            out.push('\u{200B}');
            last = b;
        }
        out.push_str(&span[last..]);
    }
    out
}

fn find_custom_dictionary_ranges(span: &str, custom_dictionary: &[String]) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    for term in custom_dictionary {
        let t = term.trim();
        if t.is_empty() || t.len() > span.len() {
            continue;
        }
        let mut start = 0usize;
        while let Some(rel) = span[start..].find(t) {
            let s = start + rel;
            let e = s + t.len();
            ranges.push((s, e));
            start = s + t.chars().next().map(char::len_utf8).unwrap_or(1);
        }
    }
    ranges
}

fn can_insert_zwsp_at(span: &str, b: usize, no_break_ranges: &[(usize, usize)]) -> bool {
    if no_break_ranges.iter().any(|&(s, e)| s < b && b < e) {
        return false;
    }
    let Some(prev) = span[..b].chars().next_back() else {
        return false;
    };
    let mut right = span[b..].chars();
    let Some(next) = right.next() else {
        return false;
    };
    if prev.is_whitespace() || next.is_whitespace() {
        return false;
    }
    if !is_thai(prev) && !is_thai(next) {
        return false;
    }
    if is_thai_non_starting(next) || is_thai_leading_vowel(prev) {
        return false;
    }
    // Never isolate a lone trailing Thai consonant (final coda) or silent karan consonant cluster (e.g. ต์)
    if is_thai_consonant(next) && next != 'ณ' {
        match right.next() {
            None => return false,
            Some(c) if c.is_whitespace() || is_closing_punct(c) || c == '\u{0E4C}' => return false,
            _ => {}
        }
    }
    if is_closing_punct(next) || is_opening_punct(prev) {
        return false;
    }
    true
}

/// Splits text into `(slice, is_protected)` spans so RichText tags, `<actionkey>` blocks,
/// `{0}`/`{playerName}` placeholders, `%s`/`%.2f` formatters, RPG Maker `\N[1]` codes,
/// and newlines are never touched by word-wrap or NBSP rules.
fn split_protected_spans(text: &str) -> Vec<(&str, bool)> {
    let mut spans = Vec::new();
    let bytes = text.as_bytes();
    let mut plain_start = 0usize;
    let mut i = 0usize;

    while i < bytes.len() {
        let tok_end = match bytes[i] {
            b'\r' => {
                if bytes.get(i + 1) == Some(&b'\n') { Some(i + 2) } else { Some(i + 1) }
            }
            b'\n' => Some(i + 1),
            b'<' => match_richtext_tag(text, i),
            b'{' => match_brace_placeholder(text, i),
            b'%' => match_printf_placeholder(bytes, i),
            b'\\' => match_rpgmaker_escape(text, i),
            _ => None,
        };
        if let Some(end) = tok_end {
            if i > plain_start {
                spans.push((&text[plain_start..i], false));
            }
            spans.push((&text[i..end], true));
            i = end;
            plain_start = end;
        } else {
            let step = text[i..].chars().next().map(char::len_utf8).unwrap_or(1);
            i += step;
        }
    }
    if plain_start < text.len() {
        spans.push((&text[plain_start..], false));
    }
    spans
}

fn match_richtext_tag(text: &str, start: usize) -> Option<usize> {
    let rest = &text[start..];
    let bytes = rest.as_bytes();
    if bytes.len() < 3 || !(bytes[1].is_ascii_alphabetic() || bytes[1] == b'/') {
        return None;
    }
    let gt = rest.find('>')?;
    if rest[..gt].contains('\n') {
        return None;
    }
    let open = &rest[..gt + 1];
    // Protect <actionkey>...</actionkey> as one atomic block
    if open.eq_ignore_ascii_case("<actionkey>") {
        let lower = rest.to_ascii_lowercase();
        if let Some(close_pos) = lower.find("</actionkey>") {
            return Some(start + close_pos + "</actionkey>".len());
        }
    }
    Some(start + gt + 1)
}

fn match_brace_placeholder(text: &str, start: usize) -> Option<usize> {
    let rest = &text[start..];
    let close = rest.find('}')?;
    let inner = &rest[1..close];
    if !inner.is_empty()
        && inner.len() <= 48
        && inner
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | ':' | '-' | '.'))
    {
        Some(start + close + 1)
    } else {
        None
    }
}

fn match_printf_placeholder(bytes: &[u8], start: usize) -> Option<usize> {
    let mut j = start + 1;
    if j >= bytes.len() {
        return None;
    }
    if bytes[j] == b'%' {
        return Some(j + 1);
    }
    // Optional positional index like %1$s
    let digits_start = j;
    while j < bytes.len() && bytes[j].is_ascii_digit() {
        j += 1;
    }
    if j > digits_start && j < bytes.len() && bytes[j] == b'$' {
        j += 1;
    }
    // Optional width / precision like %.2f or %02d
    while j < bytes.len() && (bytes[j].is_ascii_digit() || matches!(bytes[j], b'.' | b'+' | b'-')) {
        j += 1;
    }
    if j < bytes.len() && matches!(bytes[j], b's' | b'd' | b'f' | b'u' | b'i' | b'x' | b'X' | b'g' | b'G') {
        // Guard against matching words if preceded/followed awkwardly: ensure not followed by ASCII letter
        let end = j + 1;
        if end < bytes.len() && bytes[end].is_ascii_alphabetic() {
            return None;
        }
        return Some(end);
    }
    None
}

fn match_rpgmaker_escape(text: &str, start: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    if start + 2 < bytes.len() && bytes[start + 1].is_ascii_alphabetic() && bytes[start + 2] == b'[' {
        if let Some(rel) = text[start..].find(']') {
            let end = start + rel + 1;
            if !text[start..end].contains('\n') && end - start <= 24 {
                return Some(end);
            }
        }
    }
    if start + 1 < bytes.len() && matches!(bytes[start + 1], b'.' | b'|' | b'!' | b'$' | b'^' | b'<' | b'>' | b'{' | b'}') {
        return Some(start + 2);
    }
    None
}

fn starts_with_short_unit(after: &str) -> bool {
    if after.is_empty() {
        return false;
    }
    const ASCII_UNITS: &[&str] = &[
        "HP", "MP", "SP", "AP", "EP", "EXP", "ATK", "DEF", "CRIT", "Lv.", "Lv", "LV.", "LV",
        "FPS", "Hz", "KB", "MB", "GB", "ms", "km", "cm", "mm", "kg", "ml", "px", "pt",
        "s", "m", "g", "L", "%",
    ];
    for &u in ASCII_UNITS {
        if let Some(rest) = after.strip_prefix(u) {
            let next = rest.chars().next();
            if !next.is_some_and(|c| c.is_ascii_alphanumeric()) {
                return true;
            }
        }
    }
    const THAI_UNITS: &[&str] = &[
        "เปอร์เซ็นต์", "ชั่วโมง", "วินาที", "เหรียญ", "กล่อง", "ระดับ", "ครั้ง", "นาที",
        "เดือน", "กรัม", "ลิตร", "เมตร", "กลุ่ม", "หน่วย", "แผ่น", "ชิ้น", "แต้ม", "บาท",
        "ขวด", "เม็ด", "เล่ม", "ชั้น", "ขั้น", "ช่อง", "หน้า", "เท่า", "อัน", "คน", "ตัว",
        "ใบ", "ชุด", "จุด", "วัน", "ปี", "รอบ", "ดวง", "ลูก", "ต้น", "ดอก", "ผล", "คู่",
        "กอง", "ทีม", "บท", "ตอน", "ข้อ", "ชม.", "กม.", "ซม.", "มม.", "กก.", "ม.", "วิ",
    ];
    let first_ch = after.chars().next().unwrap();
    if !is_thai(first_ch) {
        return false;
    }
    // Check dot-abbreviated Thai units directly first (e.g. กม., ชม., ม.)
    for &u in ["ชม.", "กม.", "ซม.", "มม.", "กก.", "ม."].iter() {
        if after.starts_with(u) {
            return true;
        }
    }
    // Use ICU dictionary word segmenter to read the exact first Thai word so short units like "วิ" do not match "วิธี"
    let seg = WordSegmenter::new_dictionary(WordBreakInvariantOptions::default());
    let mut it = seg.segment_str(after);
    let _ = it.next(); // 0
    let first_end = it.next().unwrap_or(after.len());
    let first_word = &after[..first_end];
    THAI_UNITS.contains(&first_word)
}

fn shape_thai_pua_inner(input: &str, decompose_sara_am: bool) -> String {
    if !contains_thai(input) {
        return input.to_string();
    }
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len() + if decompose_sara_am { 16 } else { 0 });

    let mut base: Option<char> = None;
    let mut has_upper = false;
    let mut sara_am_nikhahit_emitted = false;

    for (idx, &ch) in chars.iter().enumerate() {
        let next = chars.get(idx + 1).copied();

        if is_thai_consonant(ch) {
            base = Some(ch);
            has_upper = false;
            sara_am_nikhahit_emitted = false;
            // Tailless Yo Ying (ญ -> U+F70F) and Tho Than (ฐ -> U+F700) before below-vowels (1:1 UTF-8 bytes)
            let mapped = if next.is_some_and(is_below_vowel) {
                match ch {
                    '\u{0E0D}' => '\u{F70F}',
                    '\u{0E10}' => '\u{F700}',
                    other => other,
                }
            } else {
                ch
            };
            out.push(mapped);
            continue;
        }

        if is_upper_vowel(ch) {
            has_upper = true;
            if base.is_some_and(is_tall_stem) {
                out.push(shift_upper_left(ch));
            } else {
                out.push(ch);
            }
            continue;
        }

        if is_below_vowel(ch) {
            if base.is_some_and(is_low_tail) {
                out.push(shift_below_down(ch));
            } else {
                out.push(ch);
            }
            continue;
        }

        if is_tone_or_mark(ch) {
            // Sara Am (ำ = U+0E33) behaves visually like an upper mark (nikhahit) on the preceding consonant
            let followed_by_sara_am = matches!(next, Some('\u{0E33}'));
            let needs_high = has_upper || followed_by_sara_am;
            let tall = base.is_some_and(is_tall_stem);
            if decompose_sara_am && tall && followed_by_sara_am {
                out.push('\u{F711}');
                out.push(shift_tone_left_high(ch));
                sara_am_nikhahit_emitted = true;
                continue;
            }
            let mapped = match (tall, needs_high) {
                (true, true) => shift_tone_left_high(ch),
                (false, true) => shift_tone_high(ch),
                (true, false) => shift_tone_left_low(ch),
                (false, false) => ch,
            };
            out.push(mapped);
            continue;
        }

        if ch == '\u{0E33}' {
            if decompose_sara_am && base.is_some_and(is_tall_stem) {
                if !sara_am_nikhahit_emitted {
                    out.push('\u{F711}');
                }
                out.push('\u{0E32}');
            } else {
                out.push(ch);
            }
            base = None;
            has_upper = false;
            sara_am_nikhahit_emitted = false;
            continue;
        }

        base = None;
        has_upper = false;
        sara_am_nikhahit_emitted = false;
        out.push(ch);
    }
    out
}

#[inline]
fn contains_thai(s: &str) -> bool {
    s.chars().any(is_thai)
}

#[inline]
fn is_thai(c: char) -> bool {
    ('\u{0E00}'..='\u{0E7F}').contains(&c)
}

#[inline]
fn is_thai_consonant(c: char) -> bool {
    ('\u{0E01}'..='\u{0E2E}').contains(&c)
}

#[inline]
fn is_tall_stem(c: char) -> bool {
    matches!(c, 'ป' | 'ฝ' | 'ฟ')
}

#[inline]
fn is_low_tail(c: char) -> bool {
    matches!(c, 'ฎ' | 'ฏ')
}

#[inline]
fn is_upper_vowel(c: char) -> bool {
    matches!(
        c,
        '\u{0E31}' | '\u{0E34}' | '\u{0E35}' | '\u{0E36}' | '\u{0E37}' | '\u{0E47}' | '\u{0E4D}'
    )
}

#[inline]
fn is_below_vowel(c: char) -> bool {
    matches!(c, '\u{0E38}' | '\u{0E39}' | '\u{0E3A}')
}

#[inline]
fn is_tone_only(c: char) -> bool {
    matches!(c, '\u{0E48}' | '\u{0E49}' | '\u{0E4A}' | '\u{0E4B}')
}

#[inline]
fn is_tone_or_mark(c: char) -> bool {
    matches!(c, '\u{0E48}' | '\u{0E49}' | '\u{0E4A}' | '\u{0E4B}' | '\u{0E4C}')
}

#[inline]
fn is_cluster_mark(c: char) -> bool {
    is_upper_vowel(c) || is_below_vowel(c) || is_tone_or_mark(c) || matches!(c, '\u{0E33}' | '\u{0E4E}')
}

#[inline]
fn is_thai_leading_vowel(c: char) -> bool {
    matches!(c, '\u{0E40}'..='\u{0E44}')
}

#[inline]
fn is_thai_non_starting(c: char) -> bool {
    is_cluster_mark(c) || matches!(c, '\u{0E30}' | '\u{0E32}' | '\u{0E45}' | '\u{0E46}' | '\u{0E2F}')
}

#[inline]
fn is_numeric_or_placeholder_end(c: char) -> bool {
    c.is_ascii_digit() || ('\u{0E50}'..='\u{0E59}').contains(&c) || c == '}'
}

#[inline]
fn is_closing_punct(c: char) -> bool {
    matches!(
        c,
        ')' | ']' | '}' | '”' | '"' | '’' | '\'' | '»' | '›' | '」' | '』' | '】' | '）'
            | 'ๆ' | 'ฯ' | '.' | ',' | '!' | '?' | ':' | ';' | '…' | '—' | '–' | '%' | '°'
    )
}

#[inline]
fn is_opening_punct(c: char) -> bool {
    matches!(c, '(' | '[' | '{' | '“' | '‘' | '«' | '‹' | '「' | '『' | '【' | '（')
}

fn shift_upper_left(c: char) -> char {
    match c {
        '\u{0E34}' => '\u{F701}',
        '\u{0E35}' => '\u{F702}',
        '\u{0E36}' => '\u{F703}',
        '\u{0E37}' => '\u{F704}',
        '\u{0E31}' => '\u{F710}',
        '\u{0E4D}' => '\u{F711}',
        '\u{0E47}' => '\u{F712}',
        other => other,
    }
}

fn shift_below_down(c: char) -> char {
    match c {
        '\u{0E38}' => '\u{F718}',
        '\u{0E39}' => '\u{F719}',
        '\u{0E3A}' => '\u{F71A}',
        other => other,
    }
}

fn shift_tone_high(c: char) -> char {
    match c {
        '\u{0E48}' => '\u{F705}',
        '\u{0E49}' => '\u{F706}',
        '\u{0E4A}' => '\u{F707}',
        '\u{0E4B}' => '\u{F708}',
        '\u{0E4C}' => '\u{F709}',
        other => other,
    }
}

fn shift_tone_left_high(c: char) -> char {
    match c {
        '\u{0E48}' => '\u{F70A}',
        '\u{0E49}' => '\u{F70B}',
        '\u{0E4A}' => '\u{F70C}',
        '\u{0E4B}' => '\u{F70D}',
        '\u{0E4C}' => '\u{F70E}',
        other => other,
    }
}

fn shift_tone_left_low(c: char) -> char {
    match c {
        '\u{0E48}' => '\u{F713}',
        '\u{0E49}' => '\u{F714}',
        '\u{0E4A}' => '\u{F715}',
        '\u{0E4B}' => '\u{F716}',
        '\u{0E4C}' => '\u{F717}',
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lifts_tone_above_upper_vowels_and_preserves_utf8_len() {
        let src = "เพื่อ ที่ นี้ ขึ้น น้ำ ป้า ฟ้า ปิด ฟื้น ฎุ ญุ ฐู TAA";
        let shaped = shape_thai_for_tmp(src);
        assert_eq!(shaped.len(), src.len());
        assert!(shaped.contains("พ\u{0E37}\u{F705}อ")); // เพื่อ
        assert!(shaped.contains("ท\u{0E35}\u{F705}")); // ที่
        assert!(shaped.contains("ป\u{F714}า")); // ป้า
        assert!(shaped.contains("ป\u{F701}ด")); // ปิด
        assert!(shaped.contains("ฟ\u{F704}\u{F70B}น")); // ฟื้น
        assert!(shaped.contains("ฎ\u{F718}")); // ฎุ
        assert!(shaped.contains("\u{F70F}\u{0E38}")); // ญุ -> U+F70F + ุ
        assert!(shaped.contains("\u{F700}\u{0E39}")); // ฐู -> U+F700 + ู
        assert!(shaped.ends_with("TAA"));
    }

    #[test]
    fn maps_tailless_yo_ying_and_tho_than_only_before_below_vowels() {
        let fixed = shape_thai_for_tmp("หญิง ญุ ญู ญฺ ฐาน ฐุ ฐู ฐฺ");
        assert!(fixed.contains("หญ\u{0E34}ง"), "ญ without below-vowel must keep tail: {fixed}");
        assert!(fixed.contains("\u{F70F}\u{0E38}"));
        assert!(fixed.contains("\u{F70F}\u{0E39}"));
        assert!(fixed.contains("\u{F70F}\u{0E3A}"));
        assert!(fixed.contains("ฐาน"), "ฐ without below-vowel must keep tail: {fixed}");
        assert!(fixed.contains("\u{F700}\u{0E38}"));
        assert!(fixed.contains("\u{F700}\u{0E39}"));
        assert!(fixed.contains("\u{F700}\u{0E3A}"));
    }

    #[test]
    fn decomposes_sara_am_after_tall_stems_only_in_flexible_mode() {
        let src = "ปำ ฝำ ฟำ ป้ำ น้ำ";
        let fixed = shape_thai_for_tmp(src);
        assert_eq!(fixed.len(), src.len(), "FixedSlot must preserve 1:1 byte length");
        assert!(fixed.contains("ป\u{0E33}"));
        assert!(fixed.contains("ป\u{F70B}\u{0E33}"));

        let flex = shape_thai_flexible_tmp(src, &[]);
        assert!(flex.contains("ป\u{F711}\u{0E32}"), "ปำ must decompose in FlexibleSlot: {flex}");
        assert!(flex.contains("ฝ\u{F711}\u{0E32}"), "ฝำ must decompose in FlexibleSlot: {flex}");
        assert!(flex.contains("ฟ\u{F711}\u{0E32}"), "ฟำ must decompose in FlexibleSlot: {flex}");
        assert!(flex.contains("ป\u{F711}\u{F70B}\u{0E32}"), "ป้ำ must decompose cleanly: {flex}");
        assert!(flex.contains("น\u{F706}\u{0E33}"), "น้ำ (non-tall-stem) must stay intact: {flex}");
    }

    #[test]
    fn normalizes_and_detects_invalid_thai_sequences() {
        assert_eq!(find_invalid_thai_sequence("เเม่"), Some("double_sara_e"));
        assert_eq!(normalize_thai_unicode("เเม่"), "แม่");

        assert_eq!(find_invalid_thai_sequence("นำ้"), Some("sara_am_before_tone"));
        assert_eq!(normalize_thai_unicode("นำ้"), "น้ำ");

        assert_eq!(find_invalid_thai_sequence("ท\u{0E48}\u{0E35}"), Some("tone_before_vowel"));
        assert_eq!(normalize_thai_unicode("ท\u{0E48}\u{0E35}"), "ที่");

        assert_eq!(find_invalid_thai_sequence("ก\u{0E49}\u{0E38}"), Some("tone_before_vowel"));
        assert_eq!(normalize_thai_unicode("ก\u{0E49}\u{0E38}"), "กุ้");

        assert_eq!(find_invalid_thai_sequence("ที่\u{0E48}"), Some("duplicate_combining_mark"));
        assert_eq!(normalize_thai_unicode("ที่\u{0E48}"), "ที่");

        assert_eq!(find_invalid_thai_sequence("ดี\u{0E35}"), Some("duplicate_combining_mark"));
        assert_eq!(normalize_thai_unicode("ดี\u{0E35}"), "ดี");

        assert_eq!(find_invalid_thai_sequence("ท\u{0E35}\u{F705}"), Some("pua_in_master"));
        assert_eq!(find_invalid_thai_sequence("เพื่อที่นี้ขึ้นน้ำพันธุ์สิทธิ์"), None);
    }

    #[test]
    fn context_aware_word_wrap_and_nbsp_protect_tags_placeholders_punct_and_custom_terms() {
        let custom = vec!["อาซูร์โปรมีเลีย".to_string(), "คิโบะ".to_string()];
        let src = "<color=#ffaa00>ยินดีต้อนรับสู่</color>อาซูร์โปรมีเลีย ได้รับ {0} ชิ้น และ 500 HP มาก ๆ (ดีมาก)! %s";
        let wrapped = insert_thai_word_wrap(&apply_thai_nbsp(src), &custom);

        // RichText tags and placeholders remain untouched
        assert!(wrapped.contains("<color=#ffaa00>"));
        assert!(wrapped.contains("</color>"));
        assert!(wrapped.contains("{0}"));
        assert!(wrapped.contains("%s"));
        // Custom dictionary term must never be split by U+200B
        assert!(wrapped.contains("อาซูร์โปรมีเลีย"), "custom term split: {wrapped:?}");
        // Multi-word Thai sentence gets U+200B break points
        assert!(wrapped.contains('\u{200B}'), "expected Thai word-wrap points: {wrapped:?}");
        // NBSP before ๆ and short numeric units
        assert!(wrapped.contains("มาก\u{00A0}ๆ"), "missing NBSP before ๆ: {wrapped:?}");
        assert!(wrapped.contains("{0}\u{00A0}ชิ้น"), "missing NBSP before ชิ้น: {wrapped:?}");
        assert!(wrapped.contains("500\u{00A0}HP"), "missing NBSP before HP: {wrapped:?}");
        // Never insert U+200B right before closing punctuation or after opening punctuation
        assert!(!wrapped.contains("\u{200B})"));
        assert!(!wrapped.contains("(\u{200B}"));
        assert!(!wrapped.contains("\u{200B}!"));
        assert!(!wrapped.contains("\u{200B}ๆ"));
        assert!(!wrapped.contains("\u{200B}\u{200B}"));
    }

    #[test]
    fn fixed_slot_never_inserts_zwsp_and_strips_existing_zwsp() {
        let src = "ยินดี\u{200B}ต้อนรับ ปำ ญุ";
        let fixed = shape_thai_for_tmp(src);
        assert!(!fixed.contains('\u{200B}'));
        assert!(fixed.contains("ป\u{0E33}"));
        assert!(fixed.contains("\u{F70F}\u{0E38}"));
    }
}
