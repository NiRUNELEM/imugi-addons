use crate::schema::{MasterDocument, MasterEntry, OriginDocument, QueueRecord, MASTER_FORMAT_V1};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::Path;

#[derive(Serialize, Clone, Debug, Default)]
pub struct MigrateSummary {
    pub total_translatable: usize,
    pub carried_exact: usize,
    pub carried_by_source: usize,
    pub carried_overlay: usize,
    pub overlay_rejected: usize,
    pub untranslated_delta: usize,
    pub legacy_retained: usize,
    pub final_master_entries: usize,
}

pub fn contains_cjk(s: &str) -> bool {
    s.chars().any(|c| {
        matches!(c as u32,
            0x3040..=0x309F | // Hiragana
            0x30A0..=0x30FA | // Katakana (excluding middot 30FB/30FC)
            0x30FD..=0x30FF |
            0x3400..=0x9FFF | // CJK Unified Ideographs
            0xAC00..=0xD7AF   // Hangul
        )
    })
}

fn has_jp_dialogue_punct(s: &str) -> bool {
    s.chars().any(|c| matches!(c, '！' | '？' | '―' | '～'))
}

pub fn is_non_cjk_passthrough(s: &str) -> bool {
    !s.is_empty() && !contains_cjk(s) && !has_jp_dialogue_punct(s)
}

fn has_zwsp_inside_brace(text: &str) -> bool {
    let mut in_brace = false;
    for ch in text.chars() {
        match ch {
            '{' => in_brace = true,
            '}' => in_brace = false,
            '\u{200B}' if in_brace => return true,
            _ => {}
        }
    }
    false
}

fn has_empty_richtext_tag(text: &str, open_prefix: &str, close_tag: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    let mut start = 0usize;
    while let Some(rel) = lower[start..].find(open_prefix) {
        let open_pos = start + rel;
        let Some(gt_rel) = lower[open_pos..].find('>') else { break; };
        let body_start = open_pos + gt_rel + 1;
        if let Some(close_rel) = lower[body_start..].find(close_tag) {
            if lower[body_start..body_start + close_rel].trim().is_empty() {
                return true;
            }
        }
        start = body_start;
    }
    false
}

fn strip_ruby_attr(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(pos) = rest.find("<ruby=") {
        out.push_str(&rest[..pos]);
        let after = &rest[pos..];
        if let Some(gt) = after.find('>') {
            let body = &after[gt + 1..];
            if let Some(end) = body.find("</ruby>") {
                out.push_str(&body[..end]);
                rest = &body[end + 7..];
                continue;
            }
        }
        out.push_str("<ruby=");
        rest = &rest[pos + 6..];
    }
    out.push_str(rest);
    out
}

fn collect_protected_tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'<' if i + 1 < bytes.len() && (bytes[i + 1].is_ascii_alphabetic() || bytes[i + 1] == b'/') => {
                if let Some(rel) = text[i..].find('>') {
                    let end = i + rel + 1;
                    if !text[i..end].contains('\n') {
                        let tag = &text[i..end];
                        let low = tag.to_ascii_lowercase();
                        // Normal Japanese furigana <ruby=...>...</ruby> may be unwrapped cleanly when translating.
                        if low.starts_with("<ruby=") || low == "</ruby>" {
                            i = end;
                            continue;
                        }
                        out.push(tag.to_string());
                        i = end;
                        continue;
                    }
                }
                i += 1;
            }
            b'{' => {
                if let Some(rel) = text[i..].find('}') {
                    let end = i + rel + 1;
                    let inner = &text[i + 1..end - 1];
                    if !inner.is_empty() && inner.len() <= 40 && inner.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | ':')) {
                        out.push(text[i..end].to_string());
                        i = end;
                        continue;
                    }
                }
                i += 1;
            }
            b'\\' if i + 2 < bytes.len() && bytes[i + 1].is_ascii_alphabetic() && bytes[i + 2] == b'[' => {
                if let Some(rel) = text[i..].find(']') {
                    let end = i + rel + 1;
                    if !text[i..end].contains('\n') && end - i <= 24 {
                        out.push(text[i..end].to_string());
                        i = end;
                        continue;
                    }
                }
                i += 1;
            }
            b'%' if i + 1 < bytes.len() && matches!(bytes[i + 1], b's' | b'd' | b'f') => {
                out.push(text[i..i + 2].to_string());
                i += 2;
            }
            _ => i += 1,
        }
    }
    out.sort();
    out
}

pub fn check_translation_integrity(source: &str, target: &str) -> Result<(), String> {
    if target.trim().is_empty() {
        return Err("empty target".into());
    }
    if has_zwsp_inside_brace(target) {
        return Err("zero-width space inside placeholder brace".into());
    }
    let clean_src = source.replace('\u{200B}', "");
    let clean_tgt = target.replace('\u{200B}', "");
    if is_non_cjk_passthrough(&clean_src) && clean_tgt != clean_src {
        return Err("non-CJK / shortcut string must be preserved verbatim".into());
    }
    if clean_tgt.contains("``") {
        return Err("unnormalized backtick quote artifact".into());
    }
    if has_empty_richtext_tag(&clean_tgt, "<color=", "</color>") || has_empty_richtext_tag(&clean_tgt, "<ruby=", "</ruby>") {
        return Err("empty RichText <color> or <ruby> tag".into());
    }
    if source.matches('\n').count() != target.matches('\n').count() {
        return Err("newline count mismatch".into());
    }
    if collect_protected_tokens(&clean_src) != collect_protected_tokens(&clean_tgt) {
        return Err("placeholder or RPG/RichText tag mismatch".into());
    }
    Ok(())
}

fn load_master_doc(path: &Path) -> Result<MasterDocument, String> {
    if !path.is_file() {
        return Ok(MasterDocument { format: MASTER_FORMAT_V1.into(), entries: BTreeMap::new() });
    }
    let raw = fs::read_to_string(path).map_err(|e| format!("Read master {}: {e}", path.display()))?;
    serde_json::from_str(raw.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("Parse master {}: {e}", path.display()))
}

fn read_overlay(path: &Path) -> Result<(HashMap<String, String>, HashMap<String, String>, usize), String> {
    let raw = fs::read_to_string(path).map_err(|e| format!("Read overlay {}: {e}", path.display()))?;
    let trimmed = raw.trim_start_matches('\u{feff}').trim();
    let (mut by_key, mut by_src, mut rejected) = (HashMap::new(), HashMap::new(), 0usize);

    if trimmed.starts_with('{') {
        if let Ok(doc) = serde_json::from_str::<MasterDocument>(trimmed) {
            if !doc.entries.is_empty() || !doc.format.is_empty() {
                for (k, e) in doc.entries {
                    if check_translation_integrity(&e.source, &e.target).is_ok() {
                        if e.target != e.source { by_src.insert(e.source, e.target.clone()); }
                        by_key.insert(k, e.target);
                    } else {
                        rejected += 1;
                    }
                }
                return Ok((by_key, by_src, rejected));
            }
        }
    }

    for (idx, line) in trimmed.lines().enumerate() {
        let t = line.trim();
        if t.is_empty() { continue; }
        let rec: QueueRecord = serde_json::from_str(t)
            .map_err(|e| format!("Invalid overlay JSONL line {}: {e}", idx + 1))?;
        if check_translation_integrity(&rec.source, &rec.target).is_ok() {
            if rec.target != rec.source { by_src.insert(rec.source, rec.target.clone()); }
            by_key.insert(rec.key, rec.target);
        } else {
            rejected += 1;
        }
    }
    Ok((by_key, by_src, rejected))
}

pub fn run_migrate(
    extracted_path: &Path,
    master_path: &Path,
    overlay_path: Option<&Path>,
    out_delta_path: &Path,
    keep_legacy: bool,
) -> Result<MigrateSummary, String> {
    let raw = fs::read_to_string(extracted_path)
        .map_err(|e| format!("Read extracted {}: {e}", extracted_path.display()))?;
    let origin_doc: OriginDocument = serde_json::from_str(raw.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("Parse extracted {}: {e}", extracted_path.display()))?;

    let base_master = load_master_doc(master_path)?;
    let mut base_by_src: HashMap<String, String> = HashMap::new();
    for e in base_master.entries.values() {
        if check_translation_integrity(&e.source, &e.target).is_ok() {
            let take = match base_by_src.get(&e.source) {
                None => true,
                Some(prev) => prev == &e.source && e.target != e.source,
            };
            if take { base_by_src.insert(e.source.clone(), e.target.clone()); }
        }
    }

    let (ov_key, ov_src, ov_rej) = match overlay_path {
        Some(p) if p.is_file() => read_overlay(p)?,
        Some(p) => return Err(format!("Overlay file not found: {}", p.display())),
        None => (HashMap::new(), HashMap::new(), 0),
    };

    let mut next_entries = if keep_legacy { base_master.entries.clone() } else { BTreeMap::new() };
    let mut delta = Vec::new();
    let mut rep = MigrateSummary { overlay_rejected: ov_rej, ..MigrateSummary::default() };

    for (key, item) in origin_doc.origin {
        if !item.origin.chars().any(|c| c.is_alphabetic()) { continue; }
        // Preserve pure ASCII keybinds/labels verbatim instead of queuing them for translation.
        if is_non_cjk_passthrough(&item.origin) {
            next_entries.insert(key, MasterEntry {
                kind: item.kind, category: item.category, hash: item.hash,
                source: item.origin.clone(), target: item.origin,
            });
            continue;
        }
        rep.total_translatable += 1;
        let hit = if let Some(t) = ov_key.get(&key) {
            check_translation_integrity(&item.origin, t).ok().map(|_| (t.clone(), 1u8))
        } else if let Some(prev) = base_master.entries.get(&key) {
            check_translation_integrity(&item.origin, &prev.target).ok().map(|_| (prev.target.clone(), 2u8))
        } else if let Some(t) = ov_src.get(&item.origin) {
            check_translation_integrity(&item.origin, t).ok().map(|_| (t.clone(), 1u8))
        } else if let Some(t) = base_by_src.get(&item.origin) {
            check_translation_integrity(&item.origin, t).ok().map(|_| (t.clone(), 3u8))
        } else {
            None
        };

        match hit {
            Some((target, tier)) => {
                match tier {
                    1 => rep.carried_overlay += 1,
                    2 => rep.carried_exact += 1,
                    _ => rep.carried_by_source += 1,
                }
                next_entries.insert(key, MasterEntry {
                    kind: item.kind, category: item.category, hash: item.hash, source: item.origin, target,
                });
            }
            None => {
                rep.untranslated_delta += 1;
                delta.push(QueueRecord {
                    key, kind: item.kind, category: item.category, hash: item.hash,
                    source: item.origin, target: String::new(), tables: item.tables,
                });
            }
        }
    }

    let matched = rep.carried_overlay + rep.carried_exact + rep.carried_by_source;
    rep.legacy_retained = next_entries.len().saturating_sub(matched);
    rep.final_master_entries = next_entries.len();

    let next_doc = MasterDocument {
        format: if base_master.format.is_empty() { MASTER_FORMAT_V1.into() } else { base_master.format },
        entries: next_entries,
    };
    crate::schema::write_json_atomic(master_path, &next_doc)?;

    if let Some(parent) = out_delta_path.parent() {
        if !parent.as_os_str().is_empty() { fs::create_dir_all(parent).map_err(|e| e.to_string())?; }
    }
    let tmp = out_delta_path.with_extension("jsonl.tmp");
    let f = File::create(&tmp).map_err(|e| format!("Create {}: {e}", tmp.display()))?;
    let mut w = BufWriter::new(f);
    for rec in &delta {
        writeln!(w, "{}", serde_json::to_string(rec).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    }
    w.flush().map_err(|e| e.to_string())?;
    drop(w);
    if out_delta_path.exists() { let _ = fs::remove_file(out_delta_path); }
    fs::rename(&tmp, out_delta_path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("Finalize {}: {e}", out_delta_path.display())
    })?;
    Ok(rep)
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct MergeSummary {
    pub accepted: usize,
    pub rejected: usize,
    pub final_master_entries: usize,
}

pub fn run_merge(
    in_path: &Path,
    master_path: &Path,
    errors_path: Option<&Path>,
) -> Result<MergeSummary, String> {
    if !in_path.is_file() {
        return Err(format!("Translated input file not found: {}", in_path.display()));
    }
    let raw = fs::read_to_string(in_path).map_err(|e| format!("Read {}: {e}", in_path.display()))?;
    let mut master = load_master_doc(master_path)?;
    if master.format.is_empty() { master.format = MASTER_FORMAT_V1.into(); }
    let mut rep = MergeSummary::default();
    let mut err_lines = Vec::new();

    for (idx, line) in raw.trim_start_matches('\u{feff}').lines().enumerate() {
        let t = line.trim();
        if t.is_empty() { continue; }
        let rec: QueueRecord = match serde_json::from_str(t) {
            Ok(r) => r,
            Err(e) => {
                rep.rejected += 1;
                err_lines.push(format!(r#"{{"line":{},"error":{}}}"#, idx + 1, serde_json::to_string(&e.to_string()).unwrap_or_default()));
                continue;
            }
        };
        if let Err(reason) = check_translation_integrity(&rec.source, &rec.target) {
            rep.rejected += 1;
            err_lines.push(format!(
                r#"{{"line":{},"key":{},"error":{}}}"#,
                idx + 1,
                serde_json::to_string(&rec.key).unwrap_or_default(),
                serde_json::to_string(&reason).unwrap_or_default()
            ));
            continue;
        }
        master.entries.insert(rec.key, MasterEntry {
            kind: rec.kind, category: rec.category, hash: rec.hash, source: rec.source, target: rec.target,
        });
        rep.accepted += 1;
    }

    rep.final_master_entries = master.entries.len();
    crate::schema::write_json_atomic(master_path, &master)?;
    if let Some(ep) = errors_path {
        if !err_lines.is_empty() {
            if let Some(p) = ep.parent() {
                if !p.as_os_str().is_empty() { let _ = fs::create_dir_all(p); }
            }
            let _ = fs::write(ep, err_lines.join("\n") + "\n");
        }
    }
    Ok(rep)
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct AuditSummary {
    pub total_entries: usize,
    pub ascii_translated: usize,
    pub broken_braces: usize,
    pub static_ui_zwsp: usize,
    pub backtick_quotes: usize,
    pub empty_richtext: usize,
    pub garbled_cjk: usize,
    pub total_issues: usize,
    pub samples: Vec<String>,
}

pub fn run_audit(master_path: &Path) -> Result<AuditSummary, String> {
    if !master_path.is_file() {
        return Err(format!("Master file not found: {}", master_path.display()));
    }
    let doc = load_master_doc(master_path)?;
    let mut rep = AuditSummary { total_entries: doc.entries.len(), ..AuditSummary::default() };
    let mut add_sample = |msg: String| {
        if rep.samples.len() < 20 { rep.samples.push(msg); }
    };

    for (k, e) in &doc.entries {
        let is_static = k.starts_with("static_ui:");
        let clean_src = e.source.replace('\u{200B}', "");
        let clean_tgt = e.target.replace('\u{200B}', "");

        if is_non_cjk_passthrough(&clean_src) && clean_tgt != clean_src {
            rep.ascii_translated += 1;
            add_sample(format!("ascii_translated [{k}]: {clean_src:?} -> {clean_tgt:?}"));
        }
        let src_toks = collect_protected_tokens(&clean_src);
        let tgt_toks = collect_protected_tokens(&clean_tgt);
        let src_b: Vec<String> = src_toks.into_iter().filter(|t| t.contains('{')).collect();
        let tgt_b: Vec<String> = tgt_toks.into_iter().filter(|t| t.contains('{')).collect();
        if has_zwsp_inside_brace(&e.target) || (!src_b.is_empty() && src_b != tgt_b) {
            rep.broken_braces += 1;
            add_sample(format!("broken_braces [{k}]: {src_b:?} -> {tgt_b:?}"));
        }
        if is_static && e.target.contains('\u{200B}') {
            rep.static_ui_zwsp += 1;
            add_sample(format!("static_ui_zwsp [{k}]"));
        }
        if clean_tgt.contains("``") {
            rep.backtick_quotes += 1;
            add_sample(format!("backtick_quotes [{k}]"));
        }
        if has_empty_richtext_tag(&clean_tgt, "<color=", "</color>") || has_empty_richtext_tag(&clean_tgt, "<ruby=", "</ruby>") {
            rep.empty_richtext += 1;
            add_sample(format!("empty_richtext [{k}]"));
        }
        let is_dev_debug = (is_static && clean_src.starts_with("jp")) || clean_src.contains(".xlsx") || clean_src.starts_with("ICP登録");
        if !is_dev_debug && contains_cjk(&strip_ruby_attr(&clean_tgt)) {
            rep.garbled_cjk += 1;
            add_sample(format!("garbled_cjk [{k}]: {}", clean_tgt.chars().take(48).collect::<String>()));
        }
    }
    rep.total_issues = rep.ascii_translated + rep.broken_braces + rep.static_ui_zwsp + rep.backtick_quotes + rep.empty_richtext + rep.garbled_cjk;
    Ok(rep)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_rpgmaker_escape_codes_richtext_keybinds_and_ruby_tags() {
        assert!(check_translation_integrity("\\N[1]は<color=#fff>{0}</color>を得た", "\\N[1] ได้รับ <color=#fff>{0}</color>").is_ok());
        assert!(check_translation_integrity("<ruby=あずーる>星</ruby>の光", "<ruby=อาซูร์>แสงดาว</ruby>").is_ok());
        // Unwrapping normal JP furigana to clean target text is valid!
        assert!(check_translation_integrity("<ruby=あずーる>星</ruby>の光", "แสงดาว").is_ok());
        // Empty ruby or color tag must be rejected
        assert!(check_translation_integrity("<ruby=ホークガル>鷹</ruby>", "<ruby=ฮอว์กการ์> </ruby>").is_err());
        assert!(check_translation_integrity("<color=#fff>テスト</color>", "<color=#fff> </color>").is_err());
        // Keybind / ASCII shortcut translation must be rejected
        assert!(check_translation_integrity("H", "ฮ").is_err());
        assert!(check_translation_integrity("Space", "อวกาศ").is_err());
        assert!(check_translation_integrity("H", "H").is_ok());
        // ZWSP inside placeholder must be rejected
        assert!(check_translation_integrity("こんにちは{playerName}", "สวัสดี{\u{200B}playerName\u{200B}}").is_err());
        assert!(check_translation_integrity("\\N[1]の攻撃", "การโจมตี").is_err());
        assert!(check_translation_integrity("行1\n行2", "บรรทัด1 บรรทัด2").is_err());
    }

    #[test]
    fn merges_valid_delta_and_rejects_broken_tags() {
        let dir = std::env::temp_dir().join("imugi_ext_merge_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let master_p = dir.join("translation_master.json");
        let delta_p = dir.join("delta.jsonl");
        let errs_p = dir.join("errors.jsonl");
        let lines = [
            r#"{"key":"k1","kind":"gameplay","source":"<ruby=ほし>星</ruby>{0}","target":"<ruby=ดาว>ดาว</ruby>{0}"}"#,
            r#"{"key":"k2","kind":"gameplay","source":"Hello {0}","target":"สวัสดี"}"#,
        ].join("\n");
        fs::write(&delta_p, lines).unwrap();
        let rep = run_merge(&delta_p, &master_p, Some(&errs_p)).unwrap();
        assert_eq!(rep.accepted, 1);
        assert_eq!(rep.rejected, 1);
        assert_eq!(rep.final_master_entries, 1);
        assert!(errs_p.is_file());
        let audit = run_audit(&master_p).unwrap();
        assert_eq!(audit.total_issues, 0);
        let _ = fs::remove_dir_all(&dir);
    }
}
