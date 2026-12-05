use crate::schema::{
    MasterDocument, MasterEntry, OriginDocument, QueueRecord, MASTER_FORMAT_V1, MASTER_FORMAT_V2,
};
use crate::yooasset_core::thai_shaper;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::Path;

#[derive(Serialize, Clone, Debug, Default)]
pub struct MigrateSummary {
    pub total_translatable: usize,
    pub carried_exact: usize,
    pub carried_by_source: usize,
    pub carried_overlay: usize,
    pub changed_source: usize,
    pub overlay_rejected: usize,
    pub untranslated_delta: usize,
    pub legacy_retained: usize,
    pub final_master_entries: usize,
}

fn is_protected_status(status: Option<&str>) -> bool {
    matches!(
        status.map(|s| s.trim().to_ascii_lowercase()).as_deref(),
        Some("reviewed" | "locked")
    )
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
        return Ok(MasterDocument { format: MASTER_FORMAT_V2.into(), custom_dictionary: Vec::new(), entries: BTreeMap::new() });
    }
    let raw = fs::read_to_string(path).map_err(|e| format!("Read master {}: {e}", path.display()))?;
    serde_json::from_str(raw.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("Parse master {}: {e}", path.display()))
}

type OverlayMaps = (
    HashMap<String, (String, String, Option<String>)>,
    HashMap<String, (String, Option<String>)>,
    usize,
);

fn read_overlay(path: &Path) -> Result<OverlayMaps, String> {
    let raw = fs::read_to_string(path).map_err(|e| format!("Read overlay {}: {e}", path.display()))?;
    let trimmed = raw.trim_start_matches('\u{feff}').trim();
    let (mut by_key, mut by_src, mut rejected) = (HashMap::new(), HashMap::new(), 0usize);

    if trimmed.starts_with('{') {
        if let Ok(doc) = serde_json::from_str::<MasterDocument>(trimmed) {
            if !doc.entries.is_empty() || !doc.format.is_empty() {
                for (k, e) in doc.entries {
                    if check_translation_integrity(&e.source, &e.target).is_ok() {
                        if e.target != e.source {
                            by_src.insert(e.source.clone(), (e.target.clone(), e.status.clone()));
                        }
                        by_key.insert(k, (e.source, e.target, e.status));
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
            if rec.target != rec.source {
                by_src.insert(rec.source.clone(), (rec.target.clone(), rec.status.clone()));
            }
            by_key.insert(rec.key, (rec.source, rec.target, rec.status));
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
    let mut base_by_src: HashMap<String, (String, Option<String>)> = HashMap::new();
    for e in base_master.entries.values() {
        if check_translation_integrity(&e.source, &e.target).is_ok() {
            let take = match base_by_src.get(&e.source) {
                None => true,
                Some((prev_t, prev_st)) => {
                    (prev_t == &e.source && e.target != e.source)
                        || (!is_protected_status(prev_st.as_deref()) && is_protected_status(e.status.as_deref()))
                }
            };
            if take {
                base_by_src.insert(e.source.clone(), (e.target.clone(), e.status.clone()));
            }
        }
    }

    let (ov_key, ov_src, ov_rej) = match overlay_path {
        Some(p) if p.is_file() => read_overlay(p)?,
        Some(p) => return Err(format!("Overlay file not found: {}", p.display())),
        None => (HashMap::new(), HashMap::new(), 0),
    };

    let mut next_entries = if keep_legacy { base_master.entries.clone() } else { BTreeMap::new() };
    let mut current_keys: HashSet<String> = HashSet::with_capacity(origin_doc.origin.len());
    let mut delta = Vec::new();
    let mut rep = MigrateSummary { overlay_rejected: ov_rej, ..MigrateSummary::default() };

    for (key, item) in origin_doc.origin {
        if !item.origin.chars().any(|c| c.is_alphabetic()) { continue; }
        current_keys.insert(key.clone());
        // Preserve pure ASCII keybinds/labels verbatim instead of queuing them for translation.
        if is_non_cjk_passthrough(&item.origin) {
            next_entries.insert(key, MasterEntry {
                kind: item.kind,
                category: item.category,
                hash: item.hash,
                source: item.origin.clone(),
                target: item.origin,
                tables: item.tables,
                max_bytes: item.max_bytes,
                status: None,
                prev_source: None,
                prev_target: None,
            });
            continue;
        }
        rep.total_translatable += 1;
        let prev_opt = base_master.entries.get(&key);
        let source_changed = prev_opt.is_some_and(|p| p.source != item.origin);

        let hit: Option<(String, Option<String>, u8)> = ov_key
            .get(&key)
            .filter(|(os, _, _)| os == &item.origin)
            .and_then(|(_, t, st)| {
                check_translation_integrity(&item.origin, t)
                    .ok()
                    .map(|_| (t.clone(), st.clone(), 1u8))
            })
            .or_else(|| {
                prev_opt
                    .filter(|p| p.source == item.origin)
                    .and_then(|prev| {
                        check_translation_integrity(&item.origin, &prev.target)
                            .ok()
                            .map(|_| (prev.target.clone(), prev.status.clone(), 2u8))
                    })
            })
            .or_else(|| {
                ov_src.get(&item.origin).and_then(|(t, st)| {
                    check_translation_integrity(&item.origin, t)
                        .ok()
                        .map(|_| (t.clone(), st.clone(), 1u8))
                })
            })
            .or_else(|| {
                if source_changed {
                    return None;
                }
                base_by_src.get(&item.origin).and_then(|(t, st)| {
                    check_translation_integrity(&item.origin, t)
                        .ok()
                        .map(|_| (t.clone(), st.clone(), 3u8))
                })
            });

        match hit {
            Some((target, status, tier)) => {
                match tier {
                    1 => rep.carried_overlay += 1,
                    2 => rep.carried_exact += 1,
                    _ => rep.carried_by_source += 1,
                }
                let eff_status = match status.as_deref() {
                    Some(s) if s.eq_ignore_ascii_case("untranslated") => None,
                    _ => status,
                };
                next_entries.insert(key, MasterEntry {
                    kind: item.kind,
                    category: item.category,
                    hash: item.hash,
                    source: item.origin,
                    target,
                    tables: item.tables,
                    max_bytes: item.max_bytes,
                    status: eff_status,
                    prev_source: None,
                    prev_target: None,
                });
            }
            None => {
                rep.untranslated_delta += 1;
                if source_changed {
                    let prev = prev_opt.unwrap();
                    rep.changed_source += 1;
                    let prev_src = Some(prev.source.clone());
                    let prev_tgt = (!prev.target.trim().is_empty()).then(|| prev.target.clone());
                    delta.push(QueueRecord {
                        key: key.clone(),
                        kind: item.kind.clone(),
                        category: item.category.clone(),
                        hash: item.hash,
                        source: item.origin.clone(),
                        target: String::new(),
                        tables: item.tables.clone(),
                        max_bytes: item.max_bytes,
                        status: Some("untranslated".into()),
                        prev_source: prev_src.clone(),
                        prev_target: prev_tgt.clone(),
                    });
                    next_entries.insert(key, MasterEntry {
                        kind: item.kind,
                        category: item.category,
                        hash: item.hash,
                        source: item.origin,
                        target: String::new(),
                        tables: item.tables,
                        max_bytes: item.max_bytes,
                        status: Some("untranslated".into()),
                        prev_source: prev_src,
                        prev_target: prev_tgt,
                    });
                } else {
                    delta.push(QueueRecord {
                        key,
                        kind: item.kind,
                        category: item.category,
                        hash: item.hash,
                        source: item.origin,
                        target: String::new(),
                        tables: item.tables,
                        max_bytes: item.max_bytes,
                        status: None,
                        prev_source: None,
                        prev_target: None,
                    });
                }
            }
        }
    }

    rep.legacy_retained = next_entries.keys().filter(|k| !current_keys.contains(*k)).count();
    rep.final_master_entries = next_entries.len();

    let next_fmt = if base_master.format.is_empty() || base_master.format == MASTER_FORMAT_V1 {
        MASTER_FORMAT_V2.into()
    } else {
        base_master.format
    };
    let next_doc = MasterDocument {
        format: next_fmt,
        custom_dictionary: base_master.custom_dictionary,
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
    pub skipped_protected: usize,
    pub final_master_entries: usize,
}

pub fn run_merge(
    in_path: &Path,
    master_path: &Path,
    errors_path: Option<&Path>,
    force: bool,
) -> Result<MergeSummary, String> {
    if !in_path.is_file() {
        return Err(format!("Translated input file not found: {}", in_path.display()));
    }
    let raw = fs::read_to_string(in_path).map_err(|e| format!("Read {}: {e}", in_path.display()))?;
    let mut master = load_master_doc(master_path)?;
    if master.format.is_empty() || master.format == MASTER_FORMAT_V1 {
        master.format = MASTER_FORMAT_V2.into();
    }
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
        let existing = master.entries.get(&rec.key);
        if !force {
            if let Some(ex) = existing {
                if is_protected_status(ex.status.as_deref()) {
                    rep.skipped_protected += 1;
                    err_lines.push(format!(
                        r#"{{"line":{},"key":{},"error":"protected entry ({}); pass --force to overwrite"}}"#,
                        idx + 1,
                        serde_json::to_string(&rec.key).unwrap_or_default(),
                        ex.status.as_deref().unwrap_or("protected"),
                    ));
                    continue;
                }
            }
        }
        let tables = if !rec.tables.is_empty() {
            rec.tables
        } else {
            existing.map(|ex| ex.tables.clone()).unwrap_or_default()
        };
        let max_bytes = rec.max_bytes.or_else(|| existing.and_then(|ex| ex.max_bytes));
        let status = match rec.status {
            Some(s) if !s.trim().is_empty() && !s.eq_ignore_ascii_case("untranslated") => Some(s),
            _ => None,
        };
        master.entries.insert(rec.key, MasterEntry {
            kind: rec.kind,
            category: rec.category,
            hash: rec.hash,
            source: rec.source,
            target: rec.target,
            tables,
            max_bytes,
            status,
            prev_source: None,
            prev_target: None,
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
    pub invalid_thai: usize,
    pub max_bytes_exceeded: usize,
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
        if e.target.trim().is_empty()
            && e.status.as_deref().is_some_and(|s| s.eq_ignore_ascii_case("untranslated"))
        {
            continue;
        }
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
        if let Some(kind) = thai_shaper::find_invalid_thai_sequence(&e.target) {
            rep.invalid_thai += 1;
            add_sample(format!("invalid_thai ({kind}) [{k}]: {}", clean_tgt.chars().take(48).collect::<String>()));
        }
        if let Some(limit) = e.max_bytes {
            if clean_tgt.len() > limit {
                rep.max_bytes_exceeded += 1;
                add_sample(format!("max_bytes_exceeded [{k}]: {} > {limit}", clean_tgt.len()));
            }
        }
    }
    rep.total_issues = rep.ascii_translated
        + rep.broken_braces
        + rep.static_ui_zwsp
        + rep.backtick_quotes
        + rep.empty_richtext
        + rep.garbled_cjk
        + rep.invalid_thai
        + rep.max_bytes_exceeded;
    Ok(rep)
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct SanitizeSummary {
    pub total_entries: usize,
    pub zwsp_stripped_entries: usize,
    pub zwsp_chars_removed: usize,
    pub normalized_entries: usize,
    pub status_populated: usize,
}

/// Upgrades a legacy v1 or dirty master into Pure-Unicode `imugi-master-v2`:
/// strips all `U+200B`, normalizes Thai Unicode, normalizes backtick quotes,
/// and populates `status` / `custom_dictionary` cleanly.
pub fn run_sanitize(
    master_path: &Path,
    out_path: Option<&Path>,
    default_status: Option<&str>,
    extra_dictionary: &[String],
) -> Result<SanitizeSummary, String> {
    if !master_path.is_file() {
        return Err(format!("Master file not found: {}", master_path.display()));
    }
    let mut doc = load_master_doc(master_path)?;
    doc.format = MASTER_FORMAT_V2.into();
    for term in extra_dictionary {
        let t = term.trim();
        if !t.is_empty() && !doc.custom_dictionary.iter().any(|x| x == t) {
            doc.custom_dictionary.push(t.to_string());
        }
    }

    let mut rep = SanitizeSummary {
        total_entries: doc.entries.len(),
        ..SanitizeSummary::default()
    };

    for e in doc.entries.values_mut() {
        let zwsp_cnt = e.target.matches('\u{200B}').count();
        let mut cleaned = if zwsp_cnt > 0 {
            rep.zwsp_stripped_entries += 1;
            rep.zwsp_chars_removed += zwsp_cnt;
            e.target.replace('\u{200B}', "")
        } else {
            e.target.clone()
        };
        if cleaned.contains("``") {
            cleaned = cleaned.replace("``", "\"");
        }
        let norm = thai_shaper::normalize_thai_unicode(&cleaned);
        if norm != e.target {
            if norm != cleaned {
                rep.normalized_entries += 1;
            }
            e.target = norm;
        }
        if e.status.is_none() {
            if let Some(st) = default_status {
                if !e.target.trim().is_empty() && e.target != e.source {
                    e.status = Some(st.to_string());
                    rep.status_populated += 1;
                }
            }
        }
    }

    let dst = out_path.unwrap_or(master_path);
    crate::schema::write_json_atomic(dst, &doc)?;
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
        let rep = run_merge(&delta_p, &master_p, Some(&errs_p), false).unwrap();
        assert_eq!(rep.accepted, 1);
        assert_eq!(rep.rejected, 1);
        assert_eq!(rep.skipped_protected, 0);
        assert_eq!(rep.final_master_entries, 1);
        assert!(errs_p.is_file());
        let audit = run_audit(&master_p).unwrap();
        assert_eq!(audit.total_issues, 0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn migrate_v2_enforces_strict_source_diff_and_sparse_fields_with_v1_compat() {
        let ns = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("imugi_v2_migrate_{ns}"));
        fs::create_dir_all(&dir).unwrap();

        // Start from a legacy azure-imugi-master-v1 JSON with zero v2 fields
        let master_p = dir.join("translation_master.json");
        fs::write(&master_p, r#"{
            "format": "azure-imugi-master-v1",
            "entries": {
                "k_same": { "kind": "gameplay", "hash": 1, "source": "古い剣", "target": "ดาบเก่า" },
                "k_changed": { "kind": "gameplay", "hash": 2, "source": "古い盾", "target": "โล่เก่า" },
                "k_old_pos": { "kind": "gameplay", "hash": 3, "source": "回復薬", "target": "ยาฟื้นพลัง" }
            }
        }"#).unwrap();

        let origin_p = dir.join("origin.json");
        fs::write(&origin_p, r#"{
            "schema_version": "azure-imugi-origin-v2",
            "engine": "yooasset_v231",
            "profile_id": "test",
            "game_dir": "C:\\Dummy",
            "raw_base_version": "2",
            "raw_streaming_version": "2",
            "language": "jp",
            "unique_strings": 4,
            "origin": {
                "k_same": { "origin": "古い剣", "kind": "gameplay", "category": "03_misc", "hash": 1, "tables": ["item_tbl"] },
                "k_changed": { "origin": "新しい盾", "kind": "gameplay", "category": "03_misc", "hash": 2, "tables": ["item_tbl"] },
                "k_moved": { "origin": "回復薬", "kind": "gameplay", "category": "03_misc", "hash": 4, "tables": ["item_tbl"] },
                "k_new": { "origin": "魔法の杖", "kind": "gameplay", "category": "03_misc", "hash": 5, "tables": ["item_tbl"] }
            }
        }"#).unwrap();

        let delta_p = dir.join("delta_queue.jsonl");
        let rep = run_migrate(&origin_p, &master_p, None, &delta_p, true).unwrap();
        assert_eq!(rep.carried_exact, 1);
        assert_eq!(rep.carried_by_source, 1);
        assert_eq!(rep.changed_source, 1);
        assert_eq!(rep.untranslated_delta, 2); // k_changed + k_new

        let master_raw = fs::read_to_string(&master_p).unwrap();
        let doc: MasterDocument = serde_json::from_str(&master_raw).unwrap();
        assert_eq!(doc.format, MASTER_FORMAT_V2);
        assert_eq!(doc.entries["k_same"].target, "ดาบเก่า");
        assert!(doc.entries["k_same"].prev_source.is_none());
        assert_eq!(doc.entries["k_moved"].target, "ยาฟื้นพลัง");
        // k_changed must NOT carry stale translation; prev_source/prev_target recorded sparsely
        assert_eq!(doc.entries["k_changed"].target, "");
        assert_eq!(doc.entries["k_changed"].status.as_deref(), Some("untranslated"));
        assert_eq!(doc.entries["k_changed"].prev_source.as_deref(), Some("古い盾"));
        assert_eq!(doc.entries["k_changed"].prev_target.as_deref(), Some("โล่เก่า"));

        // Delta JSONL must carry prev_source/prev_target notes for k_changed
        let delta_raw = fs::read_to_string(&delta_p).unwrap();
        let recs: Vec<QueueRecord> = delta_raw.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        let chg = recs.iter().find(|r| r.key == "k_changed").expect("k_changed in delta");
        assert_eq!(chg.source, "新しい盾");
        assert_eq!(chg.prev_source.as_deref(), Some("古い盾"));
        assert_eq!(chg.prev_target.as_deref(), Some("โล่เก่า"));

        // Audit must pass cleanly (untranslated changed_source placeholder is not flagged as broken)
        let audit = run_audit(&master_p).unwrap();
        assert_eq!(audit.total_issues, 0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn merge_protects_reviewed_and_locked_entries_unless_force() {
        let ns = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("imugi_v2_protect_{ns}"));
        fs::create_dir_all(&dir).unwrap();

        let master_p = dir.join("translation_master.json");
        let mut doc = MasterDocument { format: MASTER_FORMAT_V2.into(), custom_dictionary: Vec::new(), entries: BTreeMap::new() };
        doc.entries.insert("k_rev".into(), MasterEntry {
            kind: "gameplay".into(), source: "剣".into(), target: "ดาบที่ตรวจแล้ว".into(), status: Some("reviewed".into()), ..Default::default()
        });
        doc.entries.insert("k_lock".into(), MasterEntry {
            kind: "gameplay".into(), source: "盾".into(), target: "โล่ล็อก".into(), status: Some("locked".into()), ..Default::default()
        });
        doc.entries.insert("k_mt".into(), MasterEntry {
            kind: "gameplay".into(), source: "杖".into(), target: "ไม้เท้าเดิม".into(), status: Some("machine".into()), ..Default::default()
        });
        crate::schema::write_json_atomic(&master_p, &doc).unwrap();

        let in_p = dir.join("incoming.jsonl");
        let lines = [
            r#"{"key":"k_rev","kind":"gameplay","source":"剣","target":"ดาบใหม่","status":"machine"}"#,
            r#"{"key":"k_lock","kind":"gameplay","source":"盾","target":"โล่ใหม่","status":"machine"}"#,
            r#"{"key":"k_mt","kind":"gameplay","source":"杖","target":"คทาใหม่","status":"reviewed"}"#,
        ].join("\n");
        fs::write(&in_p, lines).unwrap();

        // Without --force: reviewed and locked are protected, machine is updated
        let r1 = run_merge(&in_p, &master_p, None, false).unwrap();
        assert_eq!(r1.accepted, 1);
        assert_eq!(r1.skipped_protected, 2);
        let after1 = load_master_doc(&master_p).unwrap();
        assert_eq!(after1.entries["k_rev"].target, "ดาบที่ตรวจแล้ว");
        assert_eq!(after1.entries["k_lock"].target, "โล่ล็อก");
        assert_eq!(after1.entries["k_mt"].target, "คทาใหม่");
        assert_eq!(after1.entries["k_mt"].status.as_deref(), Some("reviewed"));

        // With --force: all 3 overwrite cleanly
        let r2 = run_merge(&in_p, &master_p, None, true).unwrap();
        assert_eq!(r2.accepted, 3);
        assert_eq!(r2.skipped_protected, 0);
        let after2 = load_master_doc(&master_p).unwrap();
        assert_eq!(after2.entries["k_rev"].target, "ดาบใหม่");
        assert_eq!(after2.entries["k_lock"].target, "โล่ใหม่");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn audit_flags_invalid_thai_sequences_and_max_bytes() {
        let ns = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("imugi_v2_audit_th_{ns}"));
        fs::create_dir_all(&dir).unwrap();

        let master_p = dir.join("translation_master.json");
        let mut doc = MasterDocument { format: MASTER_FORMAT_V2.into(), custom_dictionary: Vec::new(), entries: BTreeMap::new() };
        doc.entries.insert("k_ee".into(), MasterEntry {
            kind: "gameplay".into(), source: "母".into(), target: "เเม่".into(), ..Default::default()
        });
        doc.entries.insert("k_tv".into(), MasterEntry {
            kind: "gameplay".into(), source: "場所".into(), target: "ท\u{0E48}\u{0E35}".into(), ..Default::default()
        });
        doc.entries.insert("k_am".into(), MasterEntry {
            kind: "gameplay".into(), source: "水".into(), target: "นำ้".into(), ..Default::default()
        });
        doc.entries.insert("k_dup".into(), MasterEntry {
            kind: "gameplay".into(), source: "良い".into(), target: "ดี\u{0E35}".into(), ..Default::default()
        });
        doc.entries.insert("static_ui:ok".into(), MasterEntry {
            kind: "static_ui".into(), source: "戻る".into(), target: "กลับไปหน้าหลัก".into(), max_bytes: Some(12), ..Default::default()
        });
        crate::schema::write_json_atomic(&master_p, &doc).unwrap();

        let rep = run_audit(&master_p).unwrap();
        assert_eq!(rep.invalid_thai, 4);
        assert_eq!(rep.max_bytes_exceeded, 1);
        assert_eq!(rep.total_issues, 5);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn migrate_falls_through_stale_overlay_key_and_untranslated_base_entry() {
        let ns = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("imugi_v2_fallthrough_{ns}"));
        fs::create_dir_all(&dir).unwrap();

        let master_p = dir.join("translation_master.json");
        fs::write(&master_p, r#"{
            "format": "imugi-master-v2",
            "entries": {
                "k_keep": { "kind": "gameplay", "hash": 1, "source": "新しい剣", "target": "ดาบใหม่ในมาสเตอร์", "status": "reviewed" },
                "k_empty_ov": { "kind": "gameplay", "hash": 2, "source": "炎の指輪", "target": "", "status": "untranslated" },
                "k_empty_src": { "kind": "gameplay", "hash": 3, "source": "回復薬", "target": "", "status": "untranslated" },
                "k_donor": { "kind": "gameplay", "hash": 4, "source": "回復薬", "target": "ยาฟื้นพลัง" }
            }
        }"#).unwrap();

        // Overlay has stale source for k_keep (must fall through to master) and source match for k_empty_ov
        let overlay_p = dir.join("overlay.jsonl");
        let ov_lines = [
            r#"{"key":"k_keep","kind":"gameplay","source":"古い剣","target":"ดาบเก่าจากโอเวอร์เลย์"}"#,
            r#"{"key":"k_other","kind":"gameplay","source":"炎の指輪","target":"แหวนเพลิงจากโอเวอร์เลย์"}"#,
        ].join("\n");
        fs::write(&overlay_p, ov_lines).unwrap();

        let origin_p = dir.join("origin.json");
        fs::write(&origin_p, r#"{
            "schema_version": "azure-imugi-origin-v2",
            "engine": "yooasset_v231",
            "profile_id": "test",
            "game_dir": "C:\\Dummy",
            "raw_base_version": "3",
            "raw_streaming_version": "3",
            "language": "jp",
            "unique_strings": 3,
            "origin": {
                "k_keep": { "origin": "新しい剣", "kind": "gameplay", "category": "03_misc", "hash": 1, "tables": ["t"] },
                "k_empty_ov": { "origin": "炎の指輪", "kind": "gameplay", "category": "03_misc", "hash": 2, "tables": ["t"] },
                "k_empty_src": { "origin": "回復薬", "kind": "gameplay", "category": "03_misc", "hash": 3, "tables": ["t"] }
            }
        }"#).unwrap();

        let delta_p = dir.join("delta.jsonl");
        let rep = run_migrate(&origin_p, &master_p, Some(&overlay_p), &delta_p, true).unwrap();
        assert_eq!(rep.carried_exact, 1);
        assert_eq!(rep.carried_overlay, 1);
        assert_eq!(rep.carried_by_source, 1);
        assert_eq!(rep.untranslated_delta, 0);

        let doc = load_master_doc(&master_p).unwrap();
        assert_eq!(doc.entries["k_keep"].target, "ดาบใหม่ในมาสเตอร์");
        assert_eq!(doc.entries["k_keep"].status.as_deref(), Some("reviewed"));
        assert_eq!(doc.entries["k_empty_ov"].target, "แหวนเพลิงจากโอเวอร์เลย์");
        assert_eq!(doc.entries["k_empty_ov"].status, None);
        assert_eq!(doc.entries["k_empty_src"].target, "ยาฟื้นพลัง");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sanitize_strips_zwsp_normalizes_thai_and_upgrades_v1_to_v2() {
        let ns = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("imugi_sanitize_{ns}"));
        fs::create_dir_all(&dir).unwrap();
        let mp = dir.join("translation_master.json");
        fs::write(&mp, r#"{
            "format": "azure-imugi-master-v1",
            "entries": {
                "k1": { "kind": "gameplay", "source": "水", "target": "นำ้\u200bสด" }
            }
        }"#).unwrap();
        let rep = run_sanitize(&mp, None, Some("machine"), &["อาซูร์โปรมีเลีย".into()]).unwrap();
        assert_eq!(rep.zwsp_stripped_entries, 1);
        assert_eq!(rep.zwsp_chars_removed, 1);
        assert_eq!(rep.status_populated, 1);
        let doc = load_master_doc(&mp).unwrap();
        assert_eq!(doc.format, MASTER_FORMAT_V2);
        assert_eq!(doc.custom_dictionary, vec!["อาซูร์โปรมีเลีย"]);
        assert_eq!(doc.entries["k1"].target, "น้ำสด");
        assert_eq!(doc.entries["k1"].status.as_deref(), Some("machine"));
        assert_eq!(run_audit(&mp).unwrap().total_issues, 0);
        let _ = fs::remove_dir_all(&dir);
    }
}
