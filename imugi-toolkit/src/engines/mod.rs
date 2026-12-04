pub mod godot_json;
pub mod rpgmaker;
pub mod yooasset;

use crate::schema::{MasterDocument, OriginDocument, ProbeResult, ORIGIN_SCHEMA_V2};
use std::path::Path;

pub const SUPPORTED_ENGINES: &[&str] = &["yooasset_v231", "rpgmaker_mv_mz", "godot_csv_json"];

pub fn probe_auto(game_dir: &Path) -> ProbeResult {
    if !game_dir.is_dir() {
        return ProbeResult {
            detected: false,
            engine: "unknown".into(),
            recommended_driver: "file_override".into(),
            game_version: String::new(),
            executable_name: String::new(),
            file_count: 0,
            summary: format!("Folder not found: {}", game_dir.display()),
        };
    }
    if let Some(r) = yooasset::probe(game_dir) { return r; }
    if let Some(r) = rpgmaker::probe(game_dir) { return r; }
    if let Some(r) = godot_json::probe(game_dir) { return r; }
    ProbeResult {
        detected: false,
        engine: "unknown".into(),
        recommended_driver: "file_override".into(),
        game_version: String::new(),
        executable_name: String::new(),
        file_count: 0,
        summary: "No supported engine files detected (expected YooAsset 2.3.1, RPG Maker MV/MZ, or Godot CSV/JSON)".into(),
    }
}

pub fn resolve_engine(game_dir: &Path, engine_opt: &str) -> Result<String, String> {
    if engine_opt.eq_ignore_ascii_case("auto") || engine_opt.trim().is_empty() {
        let p = probe_auto(game_dir);
        if !p.detected {
            return Err(p.summary);
        }
        Ok(p.engine)
    } else {
        Ok(engine_opt.trim().to_ascii_lowercase())
    }
}

pub fn run_extract_engine(
    game_dir: &Path,
    engine_opt: &str,
    profile_id: Option<&str>,
    source_lang: &str,
    out_path: &Path,
    driver_config_path: Option<&Path>,
    on_prog: &mut dyn FnMut(f32, &str),
) -> Result<OriginDocument, String> {
    let resolved = resolve_engine(game_dir, engine_opt)?;

    let (origin, base_ver, stream_ver) = match resolved.as_str() {
        "yooasset_v231" => yooasset::extract_native(game_dir, source_lang, driver_config_path, on_prog)?,
        "rpgmaker_mv_mz" => {
            let (o, v) = rpgmaker::extract(game_dir, on_prog)?;
            (o, v.clone(), v)
        }
        "godot_csv_json" => {
            let (o, v) = godot_json::extract(game_dir, source_lang, on_prog)?;
            (o, v.clone(), v)
        }
        other => return Err(format!("Unsupported engine '{other}' (expected auto, yooasset_v231, rpgmaker_mv_mz, godot_csv_json)")),
    };

    let doc = OriginDocument {
        schema_version: ORIGIN_SCHEMA_V2.into(),
        engine: resolved,
        profile_id: profile_id.unwrap_or("generic").to_string(),
        game_dir: game_dir.display().to_string(),
        raw_base_version: base_ver,
        raw_streaming_version: stream_ver,
        language: source_lang.to_string(),
        unique_strings: origin.len(),
        origin,
    };
    crate::schema::write_json_atomic(out_path, &doc)?;
    Ok(doc)
}

pub fn build_engine_overrides(
    game_dir: &Path,
    engine_opt: &str,
    master: &MasterDocument,
    source_lang: &str,
    target_lang: &str,
    override_root: &Path,
    on_prog: &mut dyn FnMut(f32, &str),
) -> Result<(String, usize, usize), String> {
    let resolved = resolve_engine(game_dir, engine_opt)?;

    let (files, strings) = match resolved.as_str() {
        "rpgmaker_mv_mz" => rpgmaker::build_overrides(game_dir, master, override_root, on_prog)?,
        "godot_csv_json" => godot_json::build_overrides(game_dir, master, source_lang, target_lang, override_root, on_prog)?,
        "yooasset_v231" => return Err("Use build-patch for YooAsset 2.3.1 staged patching".into()),
        other => return Err(format!("Unsupported override build engine '{other}'")),
    };
    Ok((resolved, files, strings))
}
