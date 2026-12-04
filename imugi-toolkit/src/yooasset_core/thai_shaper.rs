/// Pre-shapes Unicode Thai combining vowels & tone marks into PUA U+F700..U+F71A
/// so Unity TextMeshPro (which ignores OpenType GPOS mark positioning) renders
/// stacked marks like "เพื่อ", "ที่", "นี้", "ขึ้น", "ป้า", "ปิด" with zero overlap.
/// UTF-8 byte length is preserved 1:1 (both U+0E00..U+0E7F and U+F700..U+F71A are 3 bytes).
pub fn shape_thai_for_tmp(input: &str) -> String {
    if !input.chars().any(|c| ('\u{0E00}'..='\u{0E7F}').contains(&c)) {
        return input.to_string();
    }
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());

    let mut base: Option<char> = None;
    let mut has_upper = false;

    for (idx, &ch) in chars.iter().enumerate() {
        let next = chars.get(idx + 1).copied();

        if is_thai_consonant(ch) {
            base = Some(ch);
            has_upper = false;
            out.push(ch);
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
            let mapped = match (tall, needs_high) {
                (true, true) => shift_tone_left_high(ch),
                (false, true) => shift_tone_high(ch),
                (true, false) => shift_tone_left_low(ch),
                (false, false) => ch,
            };
            out.push(mapped);
            continue;
        }

        // Any non-combining character resets base tracking (except U+200B which shouldn't occur mid-cluster)
        base = None;
        has_upper = false;
        out.push(ch);
    }
    out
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
fn is_tone_or_mark(c: char) -> bool {
    matches!(c, '\u{0E48}' | '\u{0E49}' | '\u{0E4A}' | '\u{0E4B}' | '\u{0E4C}')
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
        let src = "เพื่อ ที่ นี้ ขึ้น น้ำ ป้า ฟ้า ปิด ฟื้น ฎุ TAA";
        let shaped = shape_thai_for_tmp(src);
        assert_eq!(shaped.len(), src.len());
        assert!(shaped.contains("พ\u{0E37}\u{F705}อ")); // เพื่อ
        assert!(shaped.contains("ท\u{0E35}\u{F705}"));  // ที่
        assert!(shaped.contains("ป\u{F714}า"));        // ป้า
        assert!(shaped.contains("ป\u{F701}ด"));        // ปิด
        assert!(shaped.contains("ฟ\u{F704}\u{F70B}น")); // ฟื้น
        assert!(shaped.contains("ฎ\u{F718}"));         // ฎุ
        assert!(shaped.ends_with("TAA"));
    }
}
