use imugi_core::schema::{MasterDocument, OriginEntry, ProbeResult};
use imugi_core::thai_shaper;
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

const SKIP_JSON: &[&str] = &[
    "package.json", "package-lock.json", "tsconfig.json", "manifest.json",
    "pack.json", "pack_manifest.json", "instance.json", "origin.json",
    "translation_master.json", "settings.json", "sources.json", "tools_registry.json",
];

fn collect_text_files(root: &Path, cur: &Path, depth: usize, out: &mut Vec<(String, PathBuf)>) {
    if depth > 4 { return; }
    let Ok(rd) = fs::read_dir(cur) else { return; };
    for ent in rd.flatten() {
        let p = ent.path();
        let name = ent.file_name().to_string_lossy().to_string();
        if p.is_dir() {
            if matches!(name.as_str(), ".git" | "node_modules" | "target" | "backup" | "backup_history" | "logs" | ".godot") {
                continue;
            }
            collect_text_files(root, &p, depth + 1, out);
        } else if p.is_file() {
            let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
            let low = name.to_ascii_lowercase();
            if ext == "csv" || (ext == "json" && !SKIP_JSON.contains(&low.as_str())) {
                if let Ok(rel) = p.strip_prefix(root) {
                    out.push((rel.to_string_lossy().replace('\\', "/"), p));
                }
            }
        }
    }
}

pub fn parse_csv_rfc4180(raw: &str) -> Vec<Vec<String>> {
    let text = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut in_quotes = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cell.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                cell.push(c);
            }
        } else {
            match c {
                '"' if cell.is_empty() => in_quotes = true,
                ',' => {
                    row.push(std::mem::take(&mut cell));
                }
                '\r' => {
                    if chars.peek() == Some(&'\n') { chars.next(); }
                    row.push(std::mem::take(&mut cell));
                    rows.push(std::mem::take(&mut row));
                }
                '\n' => {
                    row.push(std::mem::take(&mut cell));
                    rows.push(std::mem::take(&mut row));
                }
                _ => cell.push(c),
            }
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    rows
}

pub fn serialize_csv_rfc4180(rows: &[Vec<String>], had_bom: bool) -> String {
    let mut out = String::new();
    if had_bom { out.push('\u{feff}'); }
    for (ri, r) in rows.iter().enumerate() {
        if ri > 0 { out.push_str("\r\n"); }
        for (ci, field) in r.iter().enumerate() {
            if ci > 0 { out.push(','); }
            if field.contains(',') || field.contains('"') || field.contains('\n') || field.contains('\r') {
                out.push('"');
                for ch in field.chars() {
                    if ch == '"' { out.push_str("\"\""); } else { out.push(ch); }
                }
                out.push('"');
            } else {
                out.push_str(field);
            }
        }
    }
    out
}

fn find_lang_col(header: &[String], lang: &str) -> Option<usize> {
    let want = lang.trim().to_ascii_lowercase();
    let aliases: &[&str] = match want.as_str() {
        "jp" | "ja" => &["jp", "ja", "ja_jp", "japanese"],
        "en" => &["en", "en_us", "english"],
        "th" => &["th", "th_th", "thai"],
        "cn" | "zh" | "chs" => &["cn", "zh", "zh_cn", "chs", "chinese"],
        "kr" | "ko" => &["kr", "ko", "ko_kr", "korean"],
        _ => &[],
    };
    header.iter().enumerate().skip(1).find_map(|(i, h)| {
        let low = h.trim().to_ascii_lowercase();
        if low == want || aliases.contains(&low.as_str()) { Some(i) } else { None }
    })
}

fn looks_like_text_leaf(s: &str) -> bool {
    let t = s.trim();
    if t.is_empty() || t.starts_with("http://") || t.starts_with("https://") || t.starts_with("res://") {
        return false;
    }
    if t.contains('/') && !t.contains(' ') { return false; }
    t.chars().any(|c| c.is_alphabetic())
}

#[allow(clippy::too_many_arguments)]
fn walk_json_strings(
    val: &mut Value,
    rel: &str,
    ptr: &str,
    mut out: Option<&mut BTreeMap<String, OriginEntry>>,
    master: Option<&MasterDocument>,
    is_thai: bool,
    custom_dictionary: &[String],
    replaced: &mut usize,
) {
    match val {
        Value::String(s) => {
            if !looks_like_text_leaf(s) { return; }
            let key = format!("json:{rel}#{ptr}");
            if let Some(ref mut map) = out {
                map.insert(key, OriginEntry {
                    origin: s.clone(), kind: "json_text".into(), category: "01_ui_system".into(), hash: 0, tables: vec![rel.to_string()], max_bytes: None,
                });
            } else if let Some(m) = master {
                if let Some(e) = m.entries.get(&key) {
                    if e.source == *s && !e.target.trim().is_empty() && e.target != *s {
                        *s = if is_thai {
                            thai_shaper::shape_thai_flexible_unicode(&e.target, custom_dictionary)
                        } else {
                            e.target.clone()
                        };
                        *replaced += 1;
                    }
                }
            }
        }
        Value::Array(arr) => {
            for (i, item) in arr.iter_mut().enumerate() {
                let next = format!("{ptr}/{i}");
                walk_json_strings(item, rel, &next, out.as_deref_mut(), master, is_thai, custom_dictionary, replaced);
            }
        }
        Value::Object(map) => {
            let keys: Vec<String> = map.keys().cloned().collect();
            for k in keys {
                if let Some(v) = map.get_mut(&k) {
                    let next = format!("{ptr}/{k}");
                    walk_json_strings(v, rel, &next, out.as_deref_mut(), master, is_thai, custom_dictionary, replaced);
                }
            }
        }
        _ => {}
    }
}

pub fn probe(game_dir: &Path) -> Option<ProbeResult> {
    let has_godot = game_dir.join("project.godot").is_file();
    let mut files = Vec::new();
    collect_text_files(game_dir, game_dir, 0, &mut files);
    if !has_godot && files.is_empty() { return None; }
    let csv_n = files.iter().filter(|(r, _)| r.ends_with(".csv")).count();
    let json_n = files.len().saturating_sub(csv_n);
    let label = if has_godot { "Godot Project" } else { "Generic CSV/JSON Localization" };
    Some(ProbeResult {
        detected: true,
        engine: "godot_csv_json".into(),
        recommended_driver: "file_override".into(),
        game_version: "1.0".into(),
        executable_name: String::new(),
        file_count: files.len(),
        summary: format!("{label} ({csv_n} CSV, {json_n} JSON file(s))"),
        ..Default::default()
    })
}

pub fn extract(
    game_dir: &Path,
    source_lang: &str,
    on_prog: &mut dyn FnMut(f32, &str),
) -> Result<(BTreeMap<String, OriginEntry>, String), String> {
    let mut files = Vec::new();
    collect_text_files(game_dir, game_dir, 0, &mut files);
    files.sort_by(|a, b| a.0.cmp(&b.0));
    if files.is_empty() {
        return Err(format!("No .csv or .json localization files found under {}", game_dir.display()));
    }
    let mut origin = BTreeMap::new();
    let total = files.len().max(1);

    for (idx, (rel, path)) in files.iter().enumerate() {
        on_prog((idx as f32) / (total as f32), &format!("Scanning {rel}..."));
        let raw = fs::read_to_string(path).map_err(|e| format!("Failed reading {rel}: {e}"))?;
        if rel.ends_with(".csv") {
            let rows = parse_csv_rfc4180(&raw);
            let Some(hdr) = rows.first() else { continue; };
            if hdr.len() < 2 { continue; }
            let col_idx = find_lang_col(hdr, source_lang).unwrap_or(1);
            for r in rows.iter().skip(1) {
                let row_key = r.first().map(|s| s.trim()).unwrap_or("");
                let src = r.get(col_idx).map(|s| s.as_str()).unwrap_or("");
                if row_key.is_empty() || src.trim().is_empty() { continue; }
                origin.insert(format!("csv:{rel}#{row_key}"), OriginEntry {
                    origin: src.to_string(), kind: "csv_table".into(), category: "01_ui_system".into(), hash: 0, tables: vec![rel.clone()], max_bytes: None,
                });
            }
        } else {
            let mut val: Value = serde_json::from_str(raw.trim_start_matches('\u{feff}'))
                .map_err(|e| format!("Invalid JSON in {rel}: {e}"))?;
            let mut dummy = 0usize;
            walk_json_strings(&mut val, rel, "", Some(&mut origin), None, false, &[], &mut dummy);
        }
    }
    on_prog(1.0, &format!("Extracted {} CSV/JSON string(s)", origin.len()));
    Ok((origin, "1.0".into()))
}

pub fn build_overrides(
    game_dir: &Path,
    master: &MasterDocument,
    source_lang: &str,
    target_lang: &str,
    custom_dictionary: &[String],
    override_root: &Path,
    on_prog: &mut dyn FnMut(f32, &str),
) -> Result<(usize, usize), String> {
    let mut files = Vec::new();
    collect_text_files(game_dir, game_dir, 0, &mut files);
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let total = files.len().max(1);
    let is_thai = target_lang.eq_ignore_ascii_case("th");
    let (mut files_written, mut strings_replaced) = (0usize, 0usize);

    for (idx, (rel, path)) in files.iter().enumerate() {
        on_prog((idx as f32) / (total as f32), &format!("Repacking {rel}..."));
        let raw = fs::read_to_string(path).map_err(|e| format!("Failed reading {rel}: {e}"))?;
        let dst = override_root.join(rel.replace('/', "\\"));
        if rel.ends_with(".csv") {
            let had_bom = raw.starts_with('\u{feff}');
            let mut rows = parse_csv_rfc4180(&raw);
            let Some(hdr) = rows.first() else { continue; };
            if hdr.len() < 2 { continue; }
            let src_col = find_lang_col(hdr, source_lang).unwrap_or(1);
            let dst_col = find_lang_col(hdr, target_lang).unwrap_or(src_col);
            let mut changed = 0usize;
            for r in rows.iter_mut().skip(1) {
                let row_key = r.first().map(|s| s.trim().to_string()).unwrap_or_default();
                if row_key.is_empty() { continue; }
                let src = r.get(src_col).cloned().unwrap_or_default();
                let key = format!("csv:{rel}#{row_key}");
                if let Some(e) = master.entries.get(&key) {
                    if e.source == src && !e.target.trim().is_empty() && e.target != src {
                        if r.len() <= dst_col { r.resize(dst_col + 1, String::new()); }
                        r[dst_col] = if is_thai {
                            thai_shaper::shape_thai_flexible_unicode(&e.target, custom_dictionary)
                        } else {
                            e.target.clone()
                        };
                        changed += 1;
                    }
                }
            }
            if changed > 0 {
                let out_txt = serialize_csv_rfc4180(&rows, had_bom);
                imugi_core::schema::write_bytes_atomic(&dst, out_txt.as_bytes())?;
                files_written += 1;
                strings_replaced += changed;
            }
        } else {
            let mut val: Value = serde_json::from_str(raw.trim_start_matches('\u{feff}'))
                .map_err(|e| format!("Invalid JSON in {rel}: {e}"))?;
            let mut changed = 0usize;
            walk_json_strings(&mut val, rel, "", None, Some(master), is_thai, custom_dictionary, &mut changed);
            if changed > 0 {
                imugi_core::schema::write_json_atomic(&dst, &val)?;
                files_written += 1;
                strings_replaced += changed;
            }
        }
    }
    on_prog(1.0, &format!("Built {files_written} override CSV/JSON file(s) ({strings_replaced} strings)"));
    Ok((files_written, strings_replaced))
}

#[cfg(test)]
mod tests {
    use super::*;
    use imugi_core::schema::MasterEntry;

    #[test]
    fn godot_csv_and_nested_json_extract_repack_roundtrip() {
        let ns = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let tmp = std::env::temp_dir().join(format!("imugi_ext_godot_{ns}"));
        fs::create_dir_all(tmp.join("i18n")).unwrap();
        fs::write(tmp.join("project.godot"), "[application]\nconfig/name=\"Demo\"\n").unwrap();
        fs::write(tmp.join("i18n/ui.csv"), "keys,ja,en\nBTN_PLAY,\"開始, ゲーム\",Start\nBTN_EXIT,終了,Exit\n").unwrap();
        fs::write(tmp.join("i18n/dialog.json"), r#"{"intro":{"line1":"ようこそ","url":"https://example.com"}}"#).unwrap();

        let p = probe(&tmp).expect("must detect Godot project");
        assert_eq!(p.engine, "godot_csv_json");
        let (orig, _) = extract(&tmp, "jp", &mut |_, _| {}).unwrap();
        assert_eq!(orig["csv:i18n/ui.csv#BTN_PLAY"].origin, "開始, ゲーム");
        assert_eq!(orig["json:i18n/dialog.json#/intro/line1"].origin, "ようこそ");
        assert!(!orig.contains_key("json:i18n/dialog.json#/intro/url"), "URL must not be extracted");

        let mut master = MasterDocument::default();
        master.entries.insert("csv:i18n/ui.csv#BTN_PLAY".into(), MasterEntry {
            kind: "csv_table".into(), category: String::new(), hash: 0, source: "開始, ゲーム".into(), target: "เริ่ม, เกม".into(), ..Default::default()
        });
        master.entries.insert("json:i18n/dialog.json#/intro/line1".into(), MasterEntry {
            kind: "json_text".into(), category: String::new(), hash: 0, source: "ようこそ".into(), target: "ยินดีต้อนรับ".into(), ..Default::default()
        });
        let ov = tmp.join("out_override");
        let (fw, sr) = build_overrides(&tmp, &master, "jp", "th", &[], &ov, &mut |_, _| {}).unwrap();
        assert_eq!((fw, sr), (2, 2));
        let csv_out = parse_csv_rfc4180(&fs::read_to_string(ov.join("i18n/ui.csv")).unwrap());
        assert_eq!(csv_out[1][1], "เริ่ม, เกม");
        let json_out: Value = serde_json::from_str(&fs::read_to_string(ov.join("i18n/dialog.json")).unwrap()).unwrap();
        assert_eq!(json_out["intro"]["line1"], "ยินดีต้อนรับ");
        let _ = fs::remove_dir_all(&tmp);
    }
}
