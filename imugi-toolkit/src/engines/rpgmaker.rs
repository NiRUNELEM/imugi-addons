use imugi_core::schema::{MasterDocument, OriginEntry, ProbeResult};
use imugi_core::thai_shaper;
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

const DB_FILES: &[&str] = &[
    "Actors.json", "Classes.json", "Skills.json", "Items.json",
    "Weapons.json", "Armors.json", "Enemies.json", "States.json",
];
const DB_FIELDS: &[&str] = &["name", "nickname", "profile", "description", "message1", "message2", "message3", "message4"];

fn find_rpg_data_dir(game_dir: &Path) -> Option<(PathBuf, &'static str)> {
    let mz = game_dir.join("data");
    if mz.join("System.json").is_file() {
        return Some((mz, "data"));
    }
    let mv = game_dir.join("www").join("data");
    if mv.join("System.json").is_file() {
        return Some((mv, "www/data"));
    }
    None
}

fn find_first_exe(game_dir: &Path) -> String {
    let Ok(rd) = fs::read_dir(game_dir) else { return "Game.exe".into(); };
    let mut exes: Vec<String> = rd
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if p.is_file() && p.extension().is_some_and(|x| x.eq_ignore_ascii_case("exe")) {
                p.file_name().and_then(|n| n.to_str()).map(String::from)
            } else {
                None
            }
        })
        .collect();
    exes.sort();
    exes.into_iter().find(|n| !n.to_ascii_lowercase().contains("unins")).unwrap_or_else(|| "Game.exe".into())
}

fn collect_rpg_json_files(data_dir: &Path) -> Vec<String> {
    let Ok(rd) = fs::read_dir(data_dir) else { return Vec::new(); };
    let mut files = Vec::new();
    for ent in rd.flatten() {
        let p = ent.path();
        if !p.is_file() { continue; }
        let Some(name) = p.file_name().and_then(|n| n.to_str()) else { continue; };
        let keep = name == "System.json"
            || name == "CommonEvents.json"
            || name == "Troops.json"
            || DB_FILES.contains(&name)
            || (name.starts_with("Map") && name.ends_with(".json") && name != "MapInfos.json");
        if keep {
            files.push(name.to_string());
        }
    }
    files.sort();
    files
}

pub fn probe(game_dir: &Path) -> Option<ProbeResult> {
    let (data_dir, prefix) = find_rpg_data_dir(game_dir)?;
    let files = collect_rpg_json_files(&data_dir);
    let sys_raw = fs::read_to_string(data_dir.join("System.json")).ok()?;
    let sys: Value = serde_json::from_str(sys_raw.trim_start_matches('\u{feff}')).ok()?;
    let title = sys.get("gameTitle").and_then(Value::as_str).unwrap_or("RPG Maker Game");
    let ver = sys.get("versionId").and_then(Value::as_u64).map(|v| v.to_string()).unwrap_or_else(|| "1.0".into());
    let flavor = if prefix == "www/data" { "RPG Maker MV" } else { "RPG Maker MZ" };
    Some(ProbeResult {
        detected: true,
        engine: "rpgmaker_mv_mz".into(),
        recommended_driver: "file_override".into(),
        game_version: ver,
        executable_name: find_first_exe(game_dir),
        file_count: files.len(),
        summary: format!("{flavor} '{title}' ({} JSON files in {prefix}/)", files.len()),
        ..Default::default()
    })
}

fn record_str(out: &mut BTreeMap<String, OriginEntry>, key: String, text: &str, kind: &str, cat: &str, rel: &str) {
    if text.trim().is_empty() { return; }
    out.insert(key, OriginEntry {
        origin: text.to_string(),
        kind: kind.into(),
        category: cat.into(),
        hash: 0,
        tables: vec![rel.to_string()],
        max_bytes: None,
    });
}

fn lookup_target(
    master: &MasterDocument,
    key: &str,
    src: &str,
    is_thai: bool,
    custom_dictionary: &[String],
) -> Option<String> {
    let raw = master
        .entries
        .get(key)
        .filter(|e| e.source == src && !e.target.trim().is_empty() && e.target != src)
        .map(|e| e.target.as_str())?;
    if is_thai {
        Some(thai_shaper::shape_thai_flexible_unicode(raw, custom_dictionary))
    } else {
        Some(raw.to_string())
    }
}

#[allow(clippy::too_many_arguments)]
fn visit_event_list(
    list: &mut [Value],
    rel: &str,
    scope: &str,
    mut out: Option<&mut BTreeMap<String, OriginEntry>>,
    master: Option<&MasterDocument>,
    is_thai: bool,
    custom_dictionary: &[String],
    replaced: &mut usize,
) {
    for (ci, cmd) in list.iter_mut().enumerate() {
        let code = cmd.get("code").and_then(Value::as_i64).unwrap_or(0);
        let Some(params) = cmd.get_mut("parameters").and_then(Value::as_array_mut) else { continue; };
        match code {
            401 | 405 => {
                if let Some(s) = params.first().and_then(Value::as_str).map(str::to_string) {
                    let key = format!("rpg:{rel}#{scope}.list[{ci}].p0");
                    if let Some(ref mut map) = out {
                        record_str(map, key, &s, "rpg_dialogue", "02_story_dialogue", rel);
                    } else if let Some(m) = master {
                        if let Some(t) = lookup_target(m, &key, &s, is_thai, custom_dictionary) {
                            params[0] = Value::String(t);
                            *replaced += 1;
                        }
                    }
                }
            }
            102 => {
                if let Some(choices) = params.first_mut().and_then(Value::as_array_mut) {
                    for (chi, ch) in choices.iter_mut().enumerate() {
                        if let Some(s) = ch.as_str().map(str::to_string) {
                            let key = format!("rpg:{rel}#{scope}.list[{ci}].c{chi}");
                            if let Some(ref mut map) = out {
                                record_str(map, key, &s, "rpg_choice", "02_story_dialogue", rel);
                            } else if let Some(m) = master {
                                if let Some(t) = lookup_target(m, &key, &s, is_thai, custom_dictionary) {
                                    *ch = Value::String(t);
                                    *replaced += 1;
                                }
                            }
                        }
                    }
                }
            }
            402 => {
                if let Some(s) = params.get(1).and_then(Value::as_str).map(str::to_string) {
                    let key = format!("rpg:{rel}#{scope}.list[{ci}].p1");
                    if let Some(ref mut map) = out {
                        record_str(map, key, &s, "rpg_choice", "02_story_dialogue", rel);
                    } else if let Some(m) = master {
                        if let Some(t) = lookup_target(m, &key, &s, is_thai, custom_dictionary) {
                            params[1] = Value::String(t);
                            *replaced += 1;
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn process_rpg_value(
    fname: &str,
    rel: &str,
    val: &mut Value,
    mut out: Option<&mut BTreeMap<String, OriginEntry>>,
    master: Option<&MasterDocument>,
    is_thai: bool,
    custom_dictionary: &[String],
) -> usize {
    let mut replaced = 0usize;
    if DB_FILES.contains(&fname) {
        if let Some(arr) = val.as_array_mut() {
            for (idx, item) in arr.iter_mut().enumerate() {
                let Some(obj) = item.as_object_mut() else { continue; };
                for &fld in DB_FIELDS {
                    if let Some(s) = obj.get(fld).and_then(Value::as_str).map(str::to_string) {
                        let key = format!("rpg:{rel}#{idx}.{fld}");
                        if let Some(ref mut map) = out {
                            record_str(map, key, &s, "rpg_database", "03_items_skills", rel);
                        } else if let Some(m) = master {
                            if let Some(t) = lookup_target(m, &key, &s, is_thai, custom_dictionary) {
                                obj.insert(fld.into(), Value::String(t));
                                replaced += 1;
                            }
                        }
                    }
                }
            }
        }
        return replaced;
    }

    if fname == "System.json" {
        if let Some(obj) = val.as_object_mut() {
            for fld in ["gameTitle", "currencyUnit"] {
                if let Some(s) = obj.get(fld).and_then(Value::as_str).map(str::to_string) {
                    let key = format!("rpg:{rel}#{fld}");
                    if let Some(ref mut map) = out {
                        record_str(map, key, &s, "rpg_system", "01_ui_system", rel);
                    } else if let Some(m) = master {
                        if let Some(t) = lookup_target(m, &key, &s, is_thai, custom_dictionary) {
                            obj.insert(fld.into(), Value::String(t));
                            replaced += 1;
                        }
                    }
                }
            }
            for arr_fld in ["armorTypes", "elements", "equipTypes", "skillTypes", "weaponTypes"] {
                if let Some(arr) = obj.get_mut(arr_fld).and_then(Value::as_array_mut) {
                    for (i, v) in arr.iter_mut().enumerate() {
                        if let Some(s) = v.as_str().map(str::to_string) {
                            let key = format!("rpg:{rel}#{arr_fld}[{i}]");
                            if let Some(ref mut map) = out {
                                record_str(map, key, &s, "rpg_system", "01_ui_system", rel);
                            } else if let Some(m) = master {
                                if let Some(t) = lookup_target(m, &key, &s, is_thai, custom_dictionary) {
                                    *v = Value::String(t);
                                    replaced += 1;
                                }
                            }
                        }
                    }
                }
            }
            if let Some(terms) = obj.get_mut("terms").and_then(Value::as_object_mut) {
                for arr_fld in ["basic", "commands", "params"] {
                    if let Some(arr) = terms.get_mut(arr_fld).and_then(Value::as_array_mut) {
                        for (i, v) in arr.iter_mut().enumerate() {
                            if let Some(s) = v.as_str().map(str::to_string) {
                                let key = format!("rpg:{rel}#terms.{arr_fld}[{i}]");
                                if let Some(ref mut map) = out {
                                    record_str(map, key, &s, "rpg_system", "01_ui_system", rel);
                                } else if let Some(m) = master {
                                    if let Some(t) = lookup_target(m, &key, &s, is_thai, custom_dictionary) {
                                        *v = Value::String(t);
                                        replaced += 1;
                                    }
                                }
                            }
                        }
                    }
                }
                if let Some(msgs) = terms.get_mut("messages").and_then(Value::as_object_mut) {
                    let mkeys: Vec<String> = msgs.keys().cloned().collect();
                    for mk in mkeys {
                        if let Some(s) = msgs.get(&mk).and_then(Value::as_str).map(str::to_string) {
                            let key = format!("rpg:{rel}#terms.messages.{mk}");
                            if let Some(ref mut map) = out {
                                record_str(map, key, &s, "rpg_system", "01_ui_system", rel);
                            } else if let Some(m) = master {
                                if let Some(t) = lookup_target(m, &key, &s, is_thai, custom_dictionary) {
                                    msgs.insert(mk, Value::String(t));
                                    replaced += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
        return replaced;
    }

    if fname == "CommonEvents.json" {
        if let Some(arr) = val.as_array_mut() {
            for (ei, ev) in arr.iter_mut().enumerate() {
                if let Some(list) = ev.get_mut("list").and_then(Value::as_array_mut) {
                    visit_event_list(list, rel, &format!("ce[{ei}]"), out.as_deref_mut(), master, is_thai, custom_dictionary, &mut replaced);
                }
            }
        }
        return replaced;
    }

    if fname == "Troops.json" {
        if let Some(arr) = val.as_array_mut() {
            for (ti, tr) in arr.iter_mut().enumerate() {
                if let Some(pages) = tr.get_mut("pages").and_then(Value::as_array_mut) {
                    for (pi, pg) in pages.iter_mut().enumerate() {
                        if let Some(list) = pg.get_mut("list").and_then(Value::as_array_mut) {
                            visit_event_list(list, rel, &format!("tr[{ti}].p[{pi}]"), out.as_deref_mut(), master, is_thai, custom_dictionary, &mut replaced);
                        }
                    }
                }
            }
        }
        return replaced;
    }

    if let Some(obj) = val.as_object_mut() {
        if let Some(s) = obj.get("displayName").and_then(Value::as_str).map(str::to_string) {
            let key = format!("rpg:{rel}#displayName");
            if let Some(ref mut map) = out {
                record_str(map, key, &s, "rpg_map", "02_story_dialogue", rel);
            } else if let Some(m) = master {
                if let Some(t) = lookup_target(m, &key, &s, is_thai, custom_dictionary) {
                    obj.insert("displayName".into(), Value::String(t));
                    replaced += 1;
                }
            }
        }
        if let Some(events) = obj.get_mut("events").and_then(Value::as_array_mut) {
            for (ei, ev) in events.iter_mut().enumerate() {
                if let Some(pages) = ev.get_mut("pages").and_then(Value::as_array_mut) {
                    for (pi, pg) in pages.iter_mut().enumerate() {
                        if let Some(list) = pg.get_mut("list").and_then(Value::as_array_mut) {
                            visit_event_list(list, rel, &format!("ev[{ei}].p[{pi}]"), out.as_deref_mut(), master, is_thai, custom_dictionary, &mut replaced);
                        }
                    }
                }
            }
        }
    }
    replaced
}

pub fn extract(
    game_dir: &Path,
    on_prog: &mut dyn FnMut(f32, &str),
) -> Result<(BTreeMap<String, OriginEntry>, String), String> {
    let (data_dir, prefix) = find_rpg_data_dir(game_dir)
        .ok_or_else(|| format!("RPG Maker data/System.json not found in {}", game_dir.display()))?;
    let files = collect_rpg_json_files(&data_dir);
    let mut origin = BTreeMap::new();
    let total = files.len().max(1);
    let mut game_ver = "1.0".to_string();

    for (idx, fname) in files.iter().enumerate() {
        on_prog((idx as f32) / (total as f32), &format!("Scanning {prefix}/{fname}..."));
        let raw = fs::read_to_string(data_dir.join(fname))
            .map_err(|e| format!("Failed reading {fname}: {e}"))?;
        let mut val: Value = serde_json::from_str(raw.trim_start_matches('\u{feff}'))
            .map_err(|e| format!("Invalid JSON in {fname}: {e}"))?;
        if fname == "System.json" {
            if let Some(v) = val.get("versionId").and_then(Value::as_u64) {
                game_ver = v.to_string();
            }
        }
        let rel = format!("{prefix}/{fname}");
        process_rpg_value(fname, &rel, &mut val, Some(&mut origin), None, false, &[]);
    }
    on_prog(1.0, &format!("Extracted {} RPG Maker string(s)", origin.len()));
    Ok((origin, game_ver))
}

pub fn build_overrides(
    game_dir: &Path,
    master: &MasterDocument,
    target_lang: &str,
    custom_dictionary: &[String],
    override_root: &Path,
    on_prog: &mut dyn FnMut(f32, &str),
) -> Result<(usize, usize), String> {
    let (data_dir, prefix) = find_rpg_data_dir(game_dir)
        .ok_or_else(|| format!("RPG Maker data/System.json not found in {}", game_dir.display()))?;
    let files = collect_rpg_json_files(&data_dir);
    let total = files.len().max(1);
    let is_thai = target_lang.eq_ignore_ascii_case("th");
    let (mut files_written, mut strings_replaced) = (0usize, 0usize);

    for (idx, fname) in files.iter().enumerate() {
        on_prog((idx as f32) / (total as f32), &format!("Repacking {prefix}/{fname}..."));
        let raw = fs::read_to_string(data_dir.join(fname))
            .map_err(|e| format!("Failed reading {fname}: {e}"))?;
        let mut val: Value = serde_json::from_str(raw.trim_start_matches('\u{feff}'))
            .map_err(|e| format!("Invalid JSON in {fname}: {e}"))?;
        let rel = format!("{prefix}/{fname}");
        let n = process_rpg_value(fname, &rel, &mut val, None, Some(master), is_thai, custom_dictionary);
        if n > 0 {
            let dst = override_root.join(prefix.replace('/', "\\")).join(fname);
            imugi_core::schema::write_json_atomic(&dst, &val)?;
            files_written += 1;
            strings_replaced += n;
        }
    }
    on_prog(1.0, &format!("Built {files_written} override JSON file(s) ({strings_replaced} strings)"));
    Ok((files_written, strings_replaced))
}

#[cfg(test)]
mod tests {
    use super::*;
    use imugi_core::schema::MasterEntry;

    #[test]
    fn rpgmaker_extract_and_repack_roundtrip_preserves_structure() {
        let ns = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let tmp = std::env::temp_dir().join(format!("imugi_ext_rpg_{ns}"));
        let data = tmp.join("data");
        fs::create_dir_all(&data).unwrap();
        fs::write(data.join("System.json"), r#"{"gameTitle":"勇者の旅","versionId":42,"currencyUnit":"G","terms":{"basic":["LV"],"commands":["戦う"],"params":["HP"],"messages":{"victory":"勝利！"}}}"#).unwrap();
        fs::write(data.join("Actors.json"), r#"[null,{"id":1,"name":"アリス","profile":"旅の少女"}]"#).unwrap();
        fs::write(data.join("Map001.json"), r#"{"displayName":"始まりの村","events":[null,{"id":1,"pages":[{"list":[{"code":401,"parameters":["こんにちは！"]},{"code":102,"parameters":[["はい","いいえ"],0]}]}]}]}"#).unwrap();

        let p = probe(&tmp).expect("must detect RPG Maker MZ");
        assert_eq!(p.engine, "rpgmaker_mv_mz");
        assert_eq!(p.game_version, "42");

        let (orig, ver) = extract(&tmp, &mut |_, _| {}).unwrap();
        assert_eq!(ver, "42");
        assert!(orig.contains_key("rpg:data/System.json#gameTitle"));
        assert!(orig.contains_key("rpg:data/Actors.json#1.name"));
        assert!(orig.contains_key("rpg:data/Map001.json#ev[1].p[0].list[0].p0"));
        assert!(orig.contains_key("rpg:data/Map001.json#ev[1].p[0].list[1].c0"));

        let mut master = MasterDocument::default();
        master.entries.insert("rpg:data/Actors.json#1.name".into(), MasterEntry {
            kind: "rpg_database".into(), category: String::new(), hash: 0, source: "アリス".into(), target: "อลิซ".into(), ..Default::default()
        });
        master.entries.insert("rpg:data/Map001.json#ev[1].p[0].list[0].p0".into(), MasterEntry {
            kind: "rpg_dialogue".into(), category: String::new(), hash: 0, source: "こんにちは！".into(), target: "ยินดีต้อนรับเข้าสู่หมู่บ้านแห่งการเริ่มต้น มาก ๆ!".into(), ..Default::default()
        });
        let ov = tmp.join("out_override");
        let (fw, sr) = build_overrides(&tmp, &master, "th", &[], &ov, &mut |_, _| {}).unwrap();
        assert_eq!((fw, sr), (2, 2));
        let repacked_actors: Value = serde_json::from_str(&fs::read_to_string(ov.join("data/Actors.json")).unwrap()).unwrap();
        assert_eq!(repacked_actors[1]["name"], "อลิซ");
        assert_eq!(repacked_actors[1]["id"], 1);
        let repacked_map: Value = serde_json::from_str(&fs::read_to_string(ov.join("data/Map001.json")).unwrap()).unwrap();
        let line = repacked_map["events"][1]["pages"][0]["list"][0]["parameters"][0].as_str().unwrap();
        assert!(line.contains('\u{200B}'), "RPG Maker Thai dialogue should get FlexibleSlot word-wrap: {line:?}");
        assert!(line.contains("มาก\u{00A0}ๆ"), "RPG Maker Thai dialogue should get NBSP before ๆ: {line:?}");
        let _ = fs::remove_dir_all(&tmp);
    }
}
