pub mod godot_json;
pub mod rpgmaker;

use imugi_core::schema::{
    write_json_atomic, MasterDocument, MasterEntry, OriginDocument, ProbeResult, MASTER_FORMAT_V2,
    ORIGIN_SCHEMA_V2,
};
use std::path::Path;

#[cfg(feature = "yooasset")]
pub const SUPPORTED_ENGINES: &[&str] = &["yooasset_v231", "rpgmaker_mv_mz", "godot_csv_json"];

#[cfg(not(feature = "yooasset"))]
pub const SUPPORTED_ENGINES: &[&str] = &["rpgmaker_mv_mz", "godot_csv_json"];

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
            ..Default::default()
        };
    }
    #[cfg(feature = "yooasset")]
    if let Some(r) = imugi_yooasset::yooasset::probe(game_dir) {
        return r;
    }
    if let Some(r) = rpgmaker::probe(game_dir) {
        return r;
    }
    if let Some(r) = godot_json::probe(game_dir) {
        return r;
    }
    ProbeResult {
        detected: false,
        engine: "unknown".into(),
        recommended_driver: "file_override".into(),
        game_version: String::new(),
        executable_name: String::new(),
        file_count: 0,
        summary: if cfg!(feature = "yooasset") {
            "No supported engine files detected (expected YooAsset 2.3.1, RPG Maker MV/MZ, or Godot CSV/JSON)".into()
        } else {
            "No supported engine files detected (expected RPG Maker MV/MZ or Godot CSV/JSON)".into()
        },
        ..Default::default()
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
        #[cfg(feature = "yooasset")]
        "yooasset_v231" => {
            imugi_yooasset::yooasset::extract_native(game_dir, source_lang, driver_config_path, on_prog)?
        }
        #[cfg(not(feature = "yooasset"))]
        "yooasset_v231" => {
            let _ = driver_config_path;
            return Err("YooAsset 2.3.1 support is disabled in this build (enable the `yooasset` feature or use `imugi-yooasset`)".into());
        }
        "rpgmaker_mv_mz" => {
            let _ = driver_config_path;
            let (o, v) = rpgmaker::extract(game_dir, on_prog)?;
            (o, v.clone(), v)
        }
        "godot_csv_json" => {
            let _ = driver_config_path;
            let (o, v) = godot_json::extract(game_dir, source_lang, on_prog)?;
            (o, v.clone(), v)
        }
        other => {
            return Err(format!(
                "Unsupported engine '{other}' (expected auto, {})",
                SUPPORTED_ENGINES.join(", ")
            ));
        }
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
    write_json_atomic(out_path, &doc)?;
    Ok(doc)
}

/// Converts an older binary/file overlay directory into an in-memory `MasterDocument`
/// matched by entry key against the live game (for RPG Maker MV/MZ and Godot CSV/JSON).
pub fn build_master_from_overlay(
    game_dir: &Path,
    pack_dir: &Path,
    resolved_engine: &str,
    source_lang: &str,
    on_prog: &mut dyn FnMut(f32, &str),
) -> Result<MasterDocument, String> {
    let ov_root = if pack_dir.join("override").is_dir() {
        pack_dir.join("override")
    } else if pack_dir.join("pack").join("override").is_dir() {
        pack_dir.join("pack").join("override")
    } else {
        pack_dir.to_path_buf()
    };
    on_prog(0.15, "Extracting translations from older overlay pack...");
    let (ov_entries, live_entries) = match resolved_engine {
        "rpgmaker_mv_mz" => (
            rpgmaker::extract(&ov_root, &mut |_, _| {})?.0,
            rpgmaker::extract(game_dir, &mut |_, _| {})?.0,
        ),
        "godot_csv_json" => (
            godot_json::extract(&ov_root, source_lang, &mut |_, _| {})?.0,
            godot_json::extract(game_dir, source_lang, &mut |_, _| {})?.0,
        ),
        other => return Err(format!("Cross-build overlay conversion is not supported for engine '{other}'")),
    };
    let mut entries = std::collections::BTreeMap::new();
    for (k, live_e) in live_entries {
        if let Some(ov_e) = ov_entries.get(&k) {
            if !ov_e.origin.trim().is_empty() && ov_e.origin != live_e.origin {
                entries.insert(
                    k,
                    MasterEntry {
                        source: live_e.origin,
                        target: ov_e.origin.clone(),
                        kind: live_e.kind,
                        category: live_e.category,
                        hash: live_e.hash,
                        tables: live_e.tables,
                        max_bytes: live_e.max_bytes,
                        ..Default::default()
                    },
                );
            }
        }
    }
    if entries.is_empty() {
        return Err("No matching translations could be extracted from the older overlay pack".into());
    }
    Ok(MasterDocument {
        format: MASTER_FORMAT_V2.into(),
        custom_dictionary: Vec::new(),
        entries,
    })
}

#[allow(clippy::too_many_arguments)]
pub fn build_engine_overrides(
    game_dir: &Path,
    engine_opt: &str,
    master: &MasterDocument,
    source_lang: &str,
    target_lang: &str,
    custom_dictionary: &[String],
    override_root: &Path,
    on_prog: &mut dyn FnMut(f32, &str),
) -> Result<(String, usize, usize), String> {
    let resolved = resolve_engine(game_dir, engine_opt)?;

    let (files, strings) = match resolved.as_str() {
        "rpgmaker_mv_mz" => {
            rpgmaker::build_overrides(game_dir, master, target_lang, custom_dictionary, override_root, on_prog)?
        }
        "godot_csv_json" => godot_json::build_overrides(
            game_dir,
            master,
            source_lang,
            target_lang,
            custom_dictionary,
            override_root,
            on_prog,
        )?,
        "yooasset_v231" => return Err("Use build-patch for YooAsset 2.3.1 staged patching".into()),
        other => return Err(format!("Unsupported override build engine '{other}'")),
    };
    Ok((resolved, files, strings))
}
