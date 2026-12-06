mod engines;

use imugi_core::pack_builder::{self, PackBuildArgs};
use imugi_core::schema::{
    emit_progress, read_driver_config_overrides, MasterDocument, ToolCapabilities,
    CLI_SPEC_VERSION,
};
use imugi_core::{glyph_audit, migrate, review};
use std::env;
use std::path::PathBuf;
use std::process;

const TOOL_ID: &str = "imugi-toolkit";
const TOOL_VERSION: &str = env!("CARGO_PKG_VERSION");

fn run_cli(args: &[String]) -> Result<(), String> {
    let cmd = args[1].as_str();
    let mut game_dir = PathBuf::new();
    let mut pack_dir = PathBuf::new();
    let mut out_path = PathBuf::new();
    let mut driver_config_path: Option<PathBuf> = None;
    let mut extracted_path = PathBuf::new();
    let mut master_path = PathBuf::new();
    let mut overlay_path: Option<PathBuf> = None;
    let mut errors_path: Option<PathBuf> = None;
    let mut engine = "auto".to_string();
    let mut profile_id: Option<String> = None;
    let mut source_lang = "jp".to_string();
    let mut target_lang = "th".to_string();
    let mut pack_id = String::new();
    let mut pack_name = String::new();
    let mut author = "NiRU".to_string();
    let mut target_instance = String::new();
    let mut game_exe = String::new();
    let mut server = "GLOBAL".to_string();
    let mut pack_version = "1.0.0".to_string();
    let mut game_version = "1.0".to_string();
    let mut supported_builds: Vec<String> = Vec::new();
    let mut json_progress = false;
    let mut prune_legacy = false;
    let mut force = false;
    let mut dry_run = false;
    let mut strip_zwsp = false;
    let mut ttf_path: Option<PathBuf> = None;
    let mut px_size = 24.0f32;
    let mut page_size = 100usize;
    let mut filter = String::new();
    let mut limit = 50usize;
    let mut default_status: Option<String> = None;

    let mut i = 2usize;
    while i < args.len() {
        match args[i].as_str() {
            "--game-dir" if i + 1 < args.len() => { game_dir = PathBuf::from(&args[i + 1]); i += 2; }
            "--pack-dir" if i + 1 < args.len() => { pack_dir = PathBuf::from(&args[i + 1]); i += 2; }
            "--out" | "--out-dir" if i + 1 < args.len() => { out_path = PathBuf::from(&args[i + 1]); i += 2; }
            "--driver-config" if i + 1 < args.len() => { driver_config_path = Some(PathBuf::from(&args[i + 1])); i += 2; }
            "--extracted" if i + 1 < args.len() => { extracted_path = PathBuf::from(&args[i + 1]); i += 2; }
            "--master" if i + 1 < args.len() => { master_path = PathBuf::from(&args[i + 1]); i += 2; }
            "--in" if i + 1 < args.len() => { overlay_path = Some(PathBuf::from(&args[i + 1])); i += 2; }
            "--errors" if i + 1 < args.len() => { errors_path = Some(PathBuf::from(&args[i + 1])); i += 2; }
            // Accept legacy bridge flag silently as a no-op for backward compatibility.
            "--imugi-hub" | "--imugi-tools" if i + 1 < args.len() => { i += 2; }
            "--engine" if i + 1 < args.len() => { engine = args[i + 1].clone(); i += 2; }
            "--profile" if i + 1 < args.len() => { profile_id = Some(args[i + 1].clone()); i += 2; }
            "--source-lang" if i + 1 < args.len() => { source_lang = args[i + 1].clone(); i += 2; }
            "--lang" | "--target-lang" if i + 1 < args.len() => { target_lang = args[i + 1].clone(); i += 2; }
            "--id" if i + 1 < args.len() => { pack_id = args[i + 1].clone(); i += 2; }
            "--name" if i + 1 < args.len() => { pack_name = args[i + 1].clone(); i += 2; }
            "--author" if i + 1 < args.len() => { author = args[i + 1].clone(); i += 2; }
            "--target-instance" if i + 1 < args.len() => { target_instance = args[i + 1].clone(); i += 2; }
            "--game-exe" if i + 1 < args.len() => { game_exe = args[i + 1].clone(); i += 2; }
            "--server" if i + 1 < args.len() => { server = args[i + 1].clone(); i += 2; }
            "--pack-version" if i + 1 < args.len() => { pack_version = args[i + 1].clone(); i += 2; }
            "--game-version" if i + 1 < args.len() => { game_version = args[i + 1].clone(); i += 2; }
            "--supported-builds" if i + 1 < args.len() => {
                supported_builds = args[i + 1].split(',').map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect();
                i += 2;
            }
            "--json-progress" => { json_progress = true; i += 1; }
            "--prune-legacy" => { prune_legacy = true; i += 1; }
            "--force" => { force = true; i += 1; }
            "--dry-run" => { dry_run = true; i += 1; }
            "--strip-zwsp" => { strip_zwsp = true; i += 1; }
            "--ttf" if i + 1 < args.len() => { ttf_path = Some(PathBuf::from(&args[i + 1])); i += 2; }
            "--px" if i + 1 < args.len() => {
                px_size = args[i + 1].parse::<f32>().map_err(|e| format!("Invalid --px value: {e}"))?;
                i += 2;
            }
            "--page-size" if i + 1 < args.len() => {
                page_size = args[i + 1].parse::<usize>().map_err(|e| format!("Invalid --page-size value: {e}"))?;
                i += 2;
            }
            "--filter" if i + 1 < args.len() => { filter = args[i + 1].clone(); i += 2; }
            "--limit" if i + 1 < args.len() => {
                limit = args[i + 1].parse::<usize>().map_err(|e| format!("Invalid --limit value: {e}"))?;
                i += 2;
            }
            "--default-status" if i + 1 < args.len() => { default_status = Some(args[i + 1].clone()); i += 2; }
            other => return Err(format!("Unknown argument: {other}")),
        }
    }

    match cmd {
        "capabilities" => {
            let cap = ToolCapabilities {
                tool_id: TOOL_ID.into(),
                version: TOOL_VERSION.into(),
                cli_spec: CLI_SPEC_VERSION.into(),
                has_gui: false,
                engines: engines::SUPPORTED_ENGINES.iter().map(|s| (*s).to_string()).collect(),
            };
            println!("{}", serde_json::to_string_pretty(&cap).map_err(|e| e.to_string())?);
            Ok(())
        }
        "probe" => {
            if game_dir.as_os_str().is_empty() { return Err("--game-dir <path> required".into()); }
            let res = engines::probe_auto(&game_dir);
            println!("{}", serde_json::to_string_pretty(&res).map_err(|e| e.to_string())?);
            Ok(())
        }
        "extract" => {
            if game_dir.as_os_str().is_empty() { return Err("--game-dir <path> required".into()); }
            if out_path.as_os_str().is_empty() { out_path = PathBuf::from("origin.json"); }
            let (cfg_eng, _, _) = read_driver_config_overrides(driver_config_path.as_deref());
            if engine.eq_ignore_ascii_case("auto") {
                if let Some(e) = cfg_eng {
                    engine = e;
                }
            }
            let mut cb = |p: f32, m: &str| emit_progress(json_progress, p, m);
            let doc = engines::run_extract_engine(
                &game_dir, &engine, profile_id.as_deref(), &source_lang, &out_path, driver_config_path.as_deref(), &mut cb,
            )?;
            if json_progress {
                println!("{}", serde_json::json!({
                    "event": "done", "engine": doc.engine, "unique_strings": doc.unique_strings,
                    "game_version": doc.raw_base_version, "out": out_path.display().to_string(),
                }));
            } else {
                println!("Done: {} strings ({}) -> {}", doc.unique_strings, doc.engine, out_path.display());
            }
            Ok(())
        }
        "migrate" => {
            if extracted_path.as_os_str().is_empty() { return Err("--extracted <origin.json> required".into()); }
            if master_path.as_os_str().is_empty() { return Err("--master <translation_master.json> required".into()); }
            if out_path.as_os_str().is_empty() { out_path = PathBuf::from("delta.jsonl"); }
            emit_progress(json_progress, 0.25, "Migrating translations across builds...");
            let rep = migrate::run_migrate(&extracted_path, &master_path, overlay_path.as_deref(), &out_path, !prune_legacy)?;
            if strip_zwsp {
                let _ = migrate::run_sanitize(&master_path, None, default_status.as_deref(), &[])?;
            }
            let summary = format!(
                "Migrated {}/{} (exact={}, source={}, overlay={}, changed={}, rejected={}) | delta={} -> {}",
                rep.carried_exact + rep.carried_by_source + rep.carried_overlay,
                rep.total_translatable, rep.carried_exact, rep.carried_by_source,
                rep.carried_overlay, rep.changed_source, rep.overlay_rejected, rep.untranslated_delta, out_path.display()
            );
            if json_progress {
                println!("{}", serde_json::json!({
                    "event": "done", "summary": summary,
                    "total_translatable": rep.total_translatable,
                    "carried_exact": rep.carried_exact,
                    "carried_by_source": rep.carried_by_source,
                    "carried_overlay": rep.carried_overlay,
                    "changed_source": rep.changed_source,
                    "overlay_rejected": rep.overlay_rejected,
                    "untranslated_delta": rep.untranslated_delta,
                    "final_master_entries": rep.final_master_entries,
                    "out": out_path.display().to_string(),
                }));
            } else {
                println!("{summary} | master={} (legacy={})", rep.final_master_entries, rep.legacy_retained);
            }
            Ok(())
        }
        "merge" => {
            let Some(ref in_p) = overlay_path else { return Err("--in <delta_done.jsonl> required".into()); };
            if master_path.as_os_str().is_empty() { return Err("--master <translation_master.json> required".into()); }
            emit_progress(json_progress, 0.30, "Validating & merging translated delta...");
            let rep = migrate::run_merge(in_p, &master_path, errors_path.as_deref(), force)?;
            let summary = format!(
                "Merged {} entry/entries (rejected={}, protected_skipped={}) -> master total {}",
                rep.accepted, rep.rejected, rep.skipped_protected, rep.final_master_entries
            );
            if json_progress {
                println!("{}", serde_json::json!({
                    "event": "done", "summary": summary,
                    "accepted": rep.accepted, "rejected": rep.rejected,
                    "skipped_protected": rep.skipped_protected,
                    "final_master_entries": rep.final_master_entries,
                }));
            } else {
                println!("{summary}");
            }
            Ok(())
        }
        "sanitize" => {
            if master_path.as_os_str().is_empty() { return Err("--master <translation_master.json> required".into()); }
            let (_, _, custom_dict) = read_driver_config_overrides(driver_config_path.as_deref());
            emit_progress(json_progress, 0.30, "Sanitizing translation_master.json to Pure-Unicode imugi-master-v2...");
            let out_opt = (!out_path.as_os_str().is_empty()).then_some(out_path.as_path());
            let rep = migrate::run_sanitize(&master_path, out_opt, default_status.as_deref(), &custom_dict)?;
            let summary = format!(
                "Sanitized {} entries (zwsp_entries={}, zwsp_chars={}, normalized={}, status_set={})",
                rep.total_entries, rep.zwsp_stripped_entries, rep.zwsp_chars_removed, rep.normalized_entries, rep.status_populated
            );
            if json_progress {
                println!("{}", serde_json::json!({
                    "event": "done", "summary": summary,
                    "total_entries": rep.total_entries,
                    "zwsp_stripped_entries": rep.zwsp_stripped_entries,
                    "zwsp_chars_removed": rep.zwsp_chars_removed,
                    "normalized_entries": rep.normalized_entries,
                    "status_populated": rep.status_populated,
                }));
            } else {
                println!("{summary}");
            }
            Ok(())
        }
        "export-review" => {
            if master_path.as_os_str().is_empty() { return Err("--master <translation_master.json> required".into()); }
            if out_path.as_os_str().is_empty() { out_path = PathBuf::from("review.html"); }
            emit_progress(json_progress, 0.30, "Exporting paginated standalone review.html...");
            let rows = review::run_export_review(&master_path, &out_path, page_size)?;
            let summary = format!("Exported {rows} entries ({page_size}/page) -> {}", out_path.display());
            if json_progress {
                println!("{}", serde_json::json!({ "event": "done", "rows": rows, "page_size": page_size, "out": out_path.display().to_string(), "summary": summary }));
            } else {
                println!("{summary}");
            }
            Ok(())
        }
        "extract-textures" => {
            #[cfg(feature = "yooasset")]
            {
                if game_dir.as_os_str().is_empty() { return Err("--game-dir <path> required".into()); }
                if out_path.as_os_str().is_empty() { out_path = PathBuf::from("textures_out"); }
                emit_progress(json_progress, 0.25, "Extracting read-only Texture2D assets & textures.json...");
                let cnt = imugi_yooasset::yoo_textures::extract_textures(&game_dir, driver_config_path.as_deref(), &out_path, &filter, limit)?;
                let summary = format!("Extracted {cnt} texture(s) -> {}", out_path.display());
                if json_progress {
                    println!("{}", serde_json::json!({ "event": "done", "textures": cnt, "out": out_path.display().to_string(), "summary": summary }));
                } else {
                    println!("{summary}");
                }
                Ok(())
            }
            #[cfg(not(feature = "yooasset"))]
            {
                let _ = (&filter, limit);
                Err("extract-textures requires the `yooasset` feature (or use the standalone `imugi-yooasset` worker)".into())
            }
        }
        "audit" => {
            if master_path.as_os_str().is_empty() { return Err("--master <translation_master.json> required".into()); }
            emit_progress(json_progress, 0.35, "Auditing translation_master.json quality gates...");
            let rep = migrate::run_audit(&master_path)?;
            let glyph_rep = match ttf_path.as_deref() {
                Some(ttf) => Some(glyph_audit::audit_pixel_budget(&master_path, ttf, px_size)?),
                None => None,
            };
            let missing_glyphs = glyph_rep.as_ref().map(|g| g.missing_glyphs).unwrap_or(0);
            let px_over_budget = glyph_rep.as_ref().map(|g| g.px_over_budget).unwrap_or(0);
            let total_blocking = rep.total_issues + missing_glyphs;
            let summary = format!(
                "Audit {}: {} entries | issues={} (ascii={}, braces={}, static_zwsp={}, backticks={}, empty_tags={}, cjk={}, invalid_thai={}, max_bytes={}, missing_glyphs={}, px_over_budget={})",
                if total_blocking == 0 { "PASS" } else { "FAIL" },
                rep.total_entries, total_blocking,
                rep.ascii_translated, rep.broken_braces, rep.static_ui_zwsp,
                rep.backtick_quotes, rep.empty_richtext, rep.garbled_cjk,
                rep.invalid_thai, rep.max_bytes_exceeded, missing_glyphs, px_over_budget
            );
            if json_progress {
                println!("{}", serde_json::json!({
                    "event": "done", "summary": summary, "pass": total_blocking == 0,
                    "total_entries": rep.total_entries, "total_issues": total_blocking,
                    "ascii_translated": rep.ascii_translated, "broken_braces": rep.broken_braces,
                    "static_ui_zwsp": rep.static_ui_zwsp, "backtick_quotes": rep.backtick_quotes,
                    "empty_richtext": rep.empty_richtext, "garbled_cjk": rep.garbled_cjk,
                    "invalid_thai": rep.invalid_thai, "max_bytes_exceeded": rep.max_bytes_exceeded,
                    "missing_glyphs": missing_glyphs, "px_over_budget": px_over_budget,
                    "samples": rep.samples,
                    "glyph_samples": glyph_rep.as_ref().map(|g| &g.samples),
                }));
            } else {
                println!("{summary}");
                for s in &rep.samples { println!("  - {s}"); }
                if let Some(ref g) = glyph_rep {
                    for s in &g.samples { println!("  - {s}"); }
                }
            }
            if total_blocking > 0 {
                return Err(summary);
            }
            Ok(())
        }
        "build-pack" => {
            if game_dir.as_os_str().is_empty() || master_path.as_os_str().is_empty() || out_path.as_os_str().is_empty() {
                return Err("--game-dir, --master, and --out are required".into());
            }
            let (cfg_eng, cfg_src_lang, custom_dictionary) =
                read_driver_config_overrides(driver_config_path.as_deref());
            if engine.eq_ignore_ascii_case("auto") {
                if let Some(e) = cfg_eng {
                    engine = e;
                }
            }
            if let Some(sl) = cfg_src_lang {
                source_lang = sl;
            }
            let p = engines::probe_auto(&game_dir);
            let folder_lbl = game_dir.file_name().and_then(|n| n.to_str()).unwrap_or("custom-game");
            let eff_id = if pack_id.is_empty() { format!("{folder_lbl}-{target_lang}") } else { pack_id };
            let eff_name = if pack_name.is_empty() { format!("{folder_lbl} ({})", target_lang.to_uppercase()) } else { pack_name };
            let eff_exe = if game_exe.is_empty() { p.executable_name } else { game_exe };
            let eff_ver = if game_version == "1.0" && !p.game_version.is_empty() { p.game_version } else { game_version };
            let build_args = PackBuildArgs {
                game_dir, engine, master_path, out_path, pack_id: eff_id, name: eff_name, author,
                target_instance_id: target_instance, game_exe: eff_exe, server,
                source_lang, target_lang, pack_version, target_game_version: eff_ver,
                supported_game_versions: supported_builds,
                custom_dictionary,
                source_tool: TOOL_ID.into(),
            };
            let mut cb = |pct: f32, m: &str| emit_progress(json_progress, pct, m);
            let (dst, sha, files_n, strings_n) = pack_builder::build_override_mod_pack(
                &build_args,
                |master, override_root, prog_cb| {
                    engines::build_engine_overrides(
                        &build_args.game_dir,
                        &build_args.engine,
                        master,
                        &build_args.source_lang,
                        &build_args.target_lang,
                        &build_args.custom_dictionary,
                        override_root,
                        prog_cb,
                    )
                },
                &mut cb,
            )?;
            if json_progress {
                println!("{}", serde_json::json!({
                    "event": "done", "out": dst.display().to_string(), "sha256": sha,
                    "files": files_n, "strings": strings_n,
                }));
            } else {
                println!("Built {} ({files_n} override files, {strings_n} strings, SHA-256: {sha})", dst.display());
            }
            Ok(())
        }
        "build-patch" => {
            if game_dir.as_os_str().is_empty() || out_path.as_os_str().is_empty() {
                return Err("--game-dir and --out-dir are required".into());
            }
            let (cfg_eng, cfg_src_lang, custom_dictionary) =
                read_driver_config_overrides(driver_config_path.as_deref());
            if let Some(e) = cfg_eng {
                engine = e;
            }
            if let Some(sl) = cfg_src_lang {
                source_lang = sl;
            }
            let eff_master: Option<PathBuf> = if !master_path.as_os_str().is_empty() && master_path.is_file() {
                Some(master_path)
            } else if !pack_dir.as_os_str().is_empty() {
                let nested = pack_dir.join("pack").join("translation_master.json");
                let direct = pack_dir.join("translation_master.json");
                if nested.is_file() { Some(nested) } else if direct.is_file() { Some(direct) } else { None }
            } else {
                None
            };
            let eff_pack_dir = if !pack_dir.as_os_str().is_empty() {
                pack_dir
            } else if let Some(ref mp) = eff_master {
                mp.parent().map(PathBuf::from).unwrap_or_default()
            } else {
                return Err("--master or --pack-dir is required".into());
            };
            if !dry_run {
                std::fs::create_dir_all(&out_path).map_err(|e| format!("Create out-dir {}: {e}", out_path.display()))?;
            }
            let resolved_eng = engines::resolve_engine(&game_dir, &engine)?;
            let mut cb = |pct: f32, m: &str| emit_progress(json_progress, pct, m);
            let (eng, files_n, strings_n) = if resolved_eng == "yooasset_v231" {
                #[cfg(feature = "yooasset")]
                {
                    let (fn_cnt, st_cnt) = imugi_yooasset::yooasset::build_patch_with_opts(
                        &game_dir,
                        &eff_pack_dir,
                        eff_master.as_deref(),
                        &out_path,
                        &target_lang,
                        driver_config_path.as_deref(),
                        dry_run,
                        &mut cb,
                    )?;
                    (resolved_eng, fn_cnt, st_cnt)
                }
                #[cfg(not(feature = "yooasset"))]
                {
                    return Err("YooAsset 2.3.1 patching is disabled in this build (enable the `yooasset` feature or use `imugi-yooasset`)".into());
                }
            } else {
                let master: MasterDocument = if let Some(mp) = eff_master {
                    let raw_master = std::fs::read_to_string(&mp)
                        .map_err(|e| format!("Read master {}: {e}", mp.display()))?;
                    serde_json::from_str(raw_master.trim_start_matches('\u{feff}'))
                        .map_err(|e| format!("Parse master {}: {e}", mp.display()))?
                } else {
                    engines::build_master_from_overlay(&game_dir, &eff_pack_dir, &resolved_eng, &source_lang, &mut cb)?
                };
                if dry_run {
                    let planned = master.entries.values().filter(|e| !e.target.trim().is_empty() && e.target != e.source).count();
                    (resolved_eng, 1, planned)
                } else {
                    engines::build_engine_overrides(
                        &game_dir, &resolved_eng, &master, &source_lang, &target_lang, &custom_dictionary, &out_path, &mut cb,
                    )?
                }
            };
            let summary = if dry_run {
                format!("Dry-run OK: {files_n} file(s), {strings_n} strings ({eng})")
            } else {
                format!("Staged {files_n} file(s), {strings_n} strings ({eng}) -> {}", out_path.display())
            };
            println!("{}", serde_json::json!({
                "event": "done", "engine": eng, "dry_run": dry_run, "files": files_n, "strings": strings_n,
                "out": out_path.display().to_string(), "summary": summary,
            }));
            Ok(())
        }
        _ => Err("Usage: imugi-toolkit <capabilities|probe|extract|migrate|merge|sanitize|audit|export-review|extract-textures|build-pack|build-patch> [options]".into()),
    }
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 {
        eprintln!("imugi-toolkit v{TOOL_VERSION} ({CLI_SPEC_VERSION}) — headless Imugi Toolkit add-on worker");
        eprintln!("Usage: imugi-toolkit <capabilities|probe|extract|migrate|merge|audit|build-pack|build-patch> [options]");
        process::exit(1);
    }
    if let Err(err) = run_cli(&args) {
        eprintln!("Error: {err}");
        process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use imugi_core::schema::{write_json_atomic, MasterEntry};
    use std::fs;

    #[test]
    fn build_pack_rpgmaker_respects_custom_dictionary_and_wraps_thai() {
        let ns = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let tmp = std::env::temp_dir().join(format!("imugi_tk_rpg_pack_{ns}"));
        let game = tmp.join("game");
        fs::create_dir_all(game.join("data")).unwrap();
        fs::write(game.join("data/System.json"), r#"{"gameTitle":"TestRPG","versionId":7}"#).unwrap();
        fs::write(game.join("data/Actors.json"), r#"[null,{"id":1,"name":"勇者"}]"#).unwrap();

        let master_p = tmp.join("translation_master.json");
        let mut m = MasterDocument::default();
        m.entries.insert("rpg:data/Actors.json#1.name".into(), MasterEntry {
            kind: "rpg_database".into(),
            category: "03_items_skills".into(),
            hash: 0,
            source: "勇者".into(),
            target: "ผู้กล้าแห่งอาซูร์โปรมีเลียผู้เดินทางไกล".into(),
            ..Default::default()
        });
        write_json_atomic(&master_p, &m).unwrap();

        let out_dir = tmp.join("out_pack_dir");
        let build_args = PackBuildArgs {
            game_dir: game,
            engine: "auto".into(),
            master_path: master_p,
            out_path: out_dir.clone(),
            pack_id: "test-rpg-th".into(),
            name: "TestRPG (TH)".into(),
            author: "NiRU".into(),
            target_instance_id: "test-rpg".into(),
            game_exe: "Game.exe".into(),
            server: "JP".into(),
            source_lang: "jp".into(),
            target_lang: "th".into(),
            pack_version: "1.0.0".into(),
            target_game_version: "7".into(),
            supported_game_versions: vec!["6".into()],
            custom_dictionary: vec!["อาซูร์โปรมีเลีย".into()],
            source_tool: TOOL_ID.into(),
        };
        let (_, _, f_d, s_d) = pack_builder::build_override_mod_pack(
            &build_args,
            |master, ov_root, cb| {
                engines::build_engine_overrides(
                    &build_args.game_dir,
                    &build_args.engine,
                    master,
                    &build_args.source_lang,
                    &build_args.target_lang,
                    &build_args.custom_dictionary,
                    ov_root,
                    cb,
                )
            },
            &mut |_, _| {},
        ).unwrap();
        assert_eq!((f_d, s_d), (1, 1));
        let ov_actors = fs::read_to_string(out_dir.join("pack/override/data/Actors.json")).unwrap();
        assert!(ov_actors.contains("อาซูร์โปรมีเลีย"), "build-pack must respect custom_dictionary: {ov_actors}");
        assert!(ov_actors.contains('\u{200B}'), "build-pack must wrap long Thai text: {ov_actors}");
        let _ = fs::remove_dir_all(&tmp);
    }
}
