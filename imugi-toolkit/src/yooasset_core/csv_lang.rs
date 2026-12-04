use std::collections::HashMap;

fn parse_csv(text: &str) -> Vec<Vec<String>> {
    let chars: Vec<char> = text.chars().collect();
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        if in_quotes {
            if c == '"' {
                if i + 1 < chars.len() && chars[i + 1] == '"' {
                    field.push('"');
                    i += 2;
                } else {
                    in_quotes = false;
                    i += 1;
                }
            } else {
                field.push(c);
                i += 1;
            }
        } else if c == '"' && field.is_empty() {
            in_quotes = true;
            i += 1;
        } else if c == ',' {
            row.push(std::mem::take(&mut field));
            i += 1;
        } else if c == '\r' || c == '\n' {
            row.push(std::mem::take(&mut field));
            if !(row.len() == 1 && row[0].is_empty()) {
                rows.push(std::mem::take(&mut row));
            } else {
                row.clear();
            }
            if c == '\r' && i + 1 < chars.len() && chars[i + 1] == '\n' {
                i += 2;
            } else {
                i += 1;
            }
        } else {
            field.push(c);
            i += 1;
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        if !(row.len() == 1 && row[0].is_empty()) {
            rows.push(row);
        }
    }
    rows
}

fn escape_csv_field(s: &str) -> String {
    if s.contains([',', '"', '\r', '\n']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

#[cfg(test)]
pub fn read_built_in_lang_csv(csv_text: &str) -> Result<Vec<(String, String)>, String> {
    read_built_in_lang_csv_for(csv_text, "jp")
}

pub fn read_built_in_lang_csv_for(csv_text: &str, src_lang: &str) -> Result<Vec<(String, String)>, String> {
    let clean = csv_text.strip_prefix('\u{FEFF}').unwrap_or(csv_text);
    let rows = parse_csv(clean);
    if rows.is_empty() { return Ok(Vec::new()); }
    let key_col = rows[0].iter().position(|h| h.trim().eq_ignore_ascii_case("key"))
        .ok_or_else(|| "builtInLangString CSV missing 'key' column".to_string())?;
    let lang_col = rows[0].iter().position(|h| h.trim().eq_ignore_ascii_case(src_lang))
        .or_else(|| rows[0].iter().position(|h| h.trim().eq_ignore_ascii_case("jp")))
        .ok_or_else(|| format!("builtInLangString CSV missing '{src_lang}' column"))?;
    let mut pairs = Vec::new();
    for r in rows.iter().skip(1) {
        if r.len() > key_col.max(lang_col) && !r[key_col].is_empty() && !r[lang_col].is_empty() {
            pairs.push((r[key_col].clone(), r[lang_col].clone()));
        }
    }
    Ok(pairs)
}

#[cfg(test)]
pub fn patch_built_in_lang_csv(jp_csv: &str, replacements: &HashMap<String, String>) -> Result<(String, usize, usize), String> {
    patch_built_in_lang_csv_for(jp_csv, "jp", replacements)
}

pub fn patch_built_in_lang_csv_for(
    jp_csv: &str,
    src_lang: &str,
    replacements: &HashMap<String, String>,
) -> Result<(String, usize, usize), String> {
    let has_bom = jp_csv.starts_with('\u{FEFF}');
    let clean = if has_bom { &jp_csv['\u{FEFF}'.len_utf8()..] } else { jp_csv };
    let mut rows = parse_csv(clean);
    if rows.is_empty() { return Ok((jp_csv.to_string(), 0, 0)); }
    let key_col = rows[0].iter().position(|h| h.trim().eq_ignore_ascii_case("key"))
        .ok_or_else(|| "builtInLangString CSV missing 'key' column".to_string())?;
    let lang_col = rows[0].iter().position(|h| h.trim().eq_ignore_ascii_case(src_lang))
        .or_else(|| rows[0].iter().position(|h| h.trim().eq_ignore_ascii_case("jp")))
        .ok_or_else(|| format!("builtInLangString CSV missing '{src_lang}' column"))?;

    let (mut total, mut replaced) = (0usize, 0usize);
    for r in rows.iter_mut().skip(1) {
        if r.len() <= key_col.max(lang_col) || r[key_col].is_empty() { continue; }
        total += 1;
        if let Some(new_val) = replacements.get(&r[key_col]) {
            if !new_val.is_empty() && new_val != &r[lang_col] {
                r[lang_col] = new_val.clone();
                replaced += 1;
            }
        }
    }

    let line_ending = if clean.contains("\r\n") { "\r\n" } else { "\n" };
    let mut out = String::with_capacity(jp_csv.len());
    if has_bom {
        out.push('\u{FEFF}');
    }
    for (i, r) in rows.iter().enumerate() {
        if i > 0 {
            out.push_str(line_ending);
        }
        for (c, cell) in r.iter().enumerate() {
            if c > 0 {
                out.push(',');
            }
            out.push_str(&escape_csv_field(cell));
        }
    }
    if clean.ends_with('\n') {
        out.push_str(line_ending);
    }
    Ok((out, total, replaced))
}
