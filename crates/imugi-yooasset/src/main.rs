use imugi_core::pack_builder::{self, PackBuildArgs};
use imugi_core::schema::{
    emit_progress, read_driver_config_overrides, write_json_atomic, OriginDocument, ProbeResult,
    ToolCapabilities, CLI_SPEC_VERSION, ORIGIN_SCHEMA_V2,
};
use imugi_yooasset::{yoo_textures, yooasset, ENGINE_ID};
use std::env;
use std::path::{Path, PathBuf};
use std::process;

const TOOL_ID: &str = "imugi-yooasset";
const TOOL_VERSION: &str = env!("CARGO_PKG_VERSION");

fn probe_yooasset(game_dir: &Path, driver_config: Option<&Path>) -> ProbeResult {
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
    if let Some(res) = yooasset::probe_with_config(game_dir, driver_config) {
        return res;
    }
    ProbeResult {
        detected: false,
        engine: "unknown".into(),
        recommended_driver: "addon".into(),
        game_version: String::new(),
        executable_name: String::new(),
        file_count: 0,
        summary: "No YooAsset 2.3.1 package manifests detected".into(),
        ..Default::default()
    }
}

fn run_cli(args: &[String]) -> Result<(), String> {
    let cmd = args[1].as_str();
    let mut game_dir = PathBuf::new();
    let mut pack_dir = PathBuf::new();
    let mut out_path = PathBuf::new();
    let mut driver_config_path: Option<PathBuf> = None;
    let mut master_path = PathBuf::new();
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
    let mut dry_run = false;
    let mut filter = String::new();
    let mut limit = 50usize;

    let mut i = 2usize;
    while i < args.len() {
        match args[i].as_str() {
            "--game-dir" if i + 1 < args.len() => { game_dir = PathBuf::from(&args[i + 1]); i += 2; }
            "--pack-dir" if i + 1 < args.len() => { pack_dir = PathBuf::from(&args[i + 1]); i += 2; }
            "--out" | "--out-dir" if i + 1 < args.len() => { out_path = PathBuf::from(&args[i + 1]); i += 2; }
            "--driver-config" if i + 1 < args.len() => { driver_config_path = Some(PathBuf::from(&args[i + 1])); i += 2; }
            "--master" if i + 1 < args.len() => { master_path = PathBuf::from(&args[i + 1]); i += 2; }
            // Accept legacy bridge flags and --engine cleanly for imugi-addon-v1 compatibility.
            "--imugi-hub" | "--imugi-tools" | "--engine" if i + 1 < args.len() => { i += 2; }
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
            "--dry-run" => { dry_run = true; i += 1; }
            "--filter" if i + 1 < args.len() => { filter = args[i + 1].clone(); i += 2; }
            "--limit" if i + 1 < args.len() => {
                limit = args[i + 1].parse::<usize>().map_err(|e| format!("Invalid --limit value: {e}"))?;
                i += 2;
            }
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
                engines: vec![ENGINE_ID.into()],
            };
            println!("{}", serde_json::to_string_pretty(&cap).map_err(|e| e.to_string())?);
            Ok(())
        }
        "probe" => {
            if game_dir.as_os_str().is_empty() { return Err("--game-dir <path> required".into()); }
            let res = probe_yooasset(&game_dir, driver_config_path.as_deref());
            println!("{}", serde_json::to_string_pretty(&res).map_err(|e| e.to_string())?);
            Ok(())
        }
        "extract" => {
            if game_dir.as_os_str().is_empty() { return Err("--game-dir <path> required".into()); }
            if out_path.as_os_str().is_empty() { out_path = PathBuf::from("origin.json"); }
            let mut cb = |p: f32, m: &str| emit_progress(json_progress, p, m);
            let (origin, base_ver, stream_ver) =
                yooasset::extract_native(&game_dir, &source_lang, driver_config_path.as_deref(), &mut cb)?;
            let doc = OriginDocument {
                schema_version: ORIGIN_SCHEMA_V2.into(),
                engine: ENGINE_ID.into(),
                profile_id: profile_id.unwrap_or_else(|| "generic".into()),
                game_dir: game_dir.display().to_string(),
                raw_base_version: base_ver,
                raw_streaming_version: stream_ver,
                language: source_lang,
                unique_strings: origin.len(),
                origin,
            };
            write_json_atomic(&out_path, &doc)?;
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
        "extract-textures" => {
            if game_dir.as_os_str().is_empty() { return Err("--game-dir <path> required".into()); }
            if out_path.as_os_str().is_empty() { out_path = PathBuf::from("textures_out"); }
            emit_progress(json_progress, 0.25, "Extracting read-only Texture2D assets & textures.json...");
            let cnt = yoo_textures::extract_textures(&game_dir, driver_config_path.as_deref(), &out_path, &filter, limit)?;
            let summary = format!("Extracted {cnt} texture(s) -> {}", out_path.display());
            if json_progress {
                println!("{}", serde_json::json!({ "event": "done", "textures": cnt, "out": out_path.display().to_string(), "summary": summary }));
            } else {
                println!("{summary}");
            }
            Ok(())
        }
        "build-pack" => {
            if game_dir.as_os_str().is_empty() || master_path.as_os_str().is_empty() || out_path.as_os_str().is_empty() {
                return Err("--game-dir, --master, and --out are required".into());
            }
            let (_, cfg_src_lang, custom_dictionary) =
                read_driver_config_overrides(driver_config_path.as_deref());
            if let Some(sl) = cfg_src_lang {
                source_lang = sl;
            }
            let p = probe_yooasset(&game_dir, driver_config_path.as_deref());
            let folder_lbl = game_dir.file_name().and_then(|n| n.to_str()).unwrap_or("yooasset-game");
            let eff_id = if pack_id.is_empty() { format!("{folder_lbl}-{target_lang}") } else { pack_id };
            let eff_name = if pack_name.is_empty() { format!("{folder_lbl} ({})", target_lang.to_uppercase()) } else { pack_name };
            let eff_exe = if game_exe.is_empty() { p.executable_name } else { game_exe };
            let eff_ver = if game_version == "1.0" && !p.game_version.is_empty() { p.game_version } else { game_version };
            let eff_pack_dir = if !pack_dir.as_os_str().is_empty() {
                pack_dir
            } else {
                master_path.parent().map(PathBuf::from).unwrap_or_default()
            };
            let build_args = PackBuildArgs {
                game_dir: game_dir.clone(),
                engine: ENGINE_ID.into(),
                master_path: master_path.clone(),
                out_path,
                pack_id: eff_id,
                name: eff_name,
                author,
                target_instance_id: target_instance,
                game_exe: eff_exe,
                server,
                source_lang,
                target_lang: target_lang.clone(),
                pack_version,
                target_game_version: eff_ver,
                supported_game_versions: supported_builds,
                custom_dictionary,
                source_tool: TOOL_ID.into(),
            };
            let mut cb = |pct: f32, m: &str| emit_progress(json_progress, pct, m);
            let (dst, sha, files_n, strings_n) = pack_builder::build_override_mod_pack(
                &build_args,
                |_master, override_root, prog_cb| {
                    let (fn_cnt, st_cnt) = yooasset::build_patch_with_opts(
                        &game_dir,
                        &eff_pack_dir,
                        Some(&master_path),
                        override_root,
                        &target_lang,
                        driver_config_path.as_deref(),
                        false,
                        prog_cb,
                    )?;
                    Ok((ENGINE_ID.into(), fn_cnt, st_cnt))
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
            let mut cb = |pct: f32, m: &str| emit_progress(json_progress, pct, m);
            let (files_n, strings_n) = yooasset::build_patch_with_opts(
                &game_dir,
                &eff_pack_dir,
                eff_master.as_deref(),
                &out_path,
                &target_lang,
                driver_config_path.as_deref(),
                dry_run,
                &mut cb,
            )?;
            let summary = if dry_run {
                format!("Dry-run OK: {files_n} file(s), {strings_n} strings ({ENGINE_ID})")
            } else {
                format!("Staged {files_n} file(s), {strings_n} strings ({ENGINE_ID}) -> {}", out_path.display())
            };
            if json_progress {
                println!("{}", serde_json::json!({
                    "event": "done", "engine": ENGINE_ID, "dry_run": dry_run, "files": files_n, "strings": strings_n,
                    "out": out_path.display().to_string(), "summary": summary,
                }));
            } else {
                println!("{summary}");
            }
            Ok(())
        }
        _ => Err("Usage: imugi-yooasset <capabilities|probe|extract|extract-textures|build-pack|build-patch> [options]".into()),
    }
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 {
        eprintln!("imugi-yooasset v{TOOL_VERSION} ({CLI_SPEC_VERSION}) — standalone YooAsset 2.3.1 localization worker");
        eprintln!("Usage: imugi-yooasset <capabilities|probe|extract|extract-textures|build-pack|build-patch> [options]");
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

    #[test]
    fn probe_reports_missing_folder_cleanly() {
        let missing = PathBuf::from("nonexistent_imugi_yooasset_dir_12345");
        let res = probe_yooasset(&missing, None);
        assert!(!res.detected);
        assert_eq!(res.engine, "unknown");
    }

    #[test]
    fn cli_rejects_unknown_command_and_accepts_capabilities() {
        let ok = run_cli(&["imugi-yooasset".into(), "capabilities".into()]);
        assert!(ok.is_ok());
        let err = run_cli(&["imugi-yooasset".into(), "unknown-cmd".into()]);
        assert!(err.is_err());
    }
}
