use crate::schema::{MasterDocument, ModPackMeta, PACK_SCHEMA_V2};
use serde::Serialize;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Debug)]
pub struct PackBuildArgs {
    pub game_dir: PathBuf,
    pub engine: String,
    pub master_path: PathBuf,
    pub out_path: PathBuf,
    pub pack_id: String,
    pub name: String,
    pub author: String,
    pub target_instance_id: String,
    pub game_exe: String,
    pub server: String,
    pub source_lang: String,
    pub target_lang: String,
    pub pack_version: String,
    pub target_game_version: String,
    pub supported_game_versions: Vec<String>,
    pub custom_dictionary: Vec<String>,
    pub source_tool: String,
}

#[derive(Serialize)]
struct PackManifestFile {
    schema_version: String,
    instance_id: String,
    pack_version: String,
    target_game_version: String,
    files: BTreeMap<String, String>,
}

fn hash_tree_recursive(root: &Path, cur: &Path, out: &mut BTreeMap<String, String>) -> Result<(), String> {
    let rd = fs::read_dir(cur).map_err(|e| format!("Read {}: {e}", cur.display()))?;
    for ent in rd.flatten() {
        let p = ent.path();
        if p.is_dir() {
            hash_tree_recursive(root, &p, out)?;
        } else if p.is_file() {
            let rel = p.strip_prefix(root).map_err(|e| e.to_string())?.to_string_lossy().replace('\\', "/");
            if rel.eq_ignore_ascii_case("pack/pack_manifest.json") { continue; }
            out.insert(rel, crate::schema::sha256_file_hex(&p)?);
        }
    }
    Ok(())
}

fn powershell_exe_path() -> PathBuf {
    let sys_root = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    sys_root
        .join("System32")
        .join("WindowsPowerShell")
        .join("v1.0")
        .join("powershell.exe")
}

fn zip_directory_ps(src_dir: &Path, dst_zip: &Path) -> Result<(), String> {
    if let Some(parent) = dst_zip.parent() {
        if !parent.as_os_str().is_empty() { fs::create_dir_all(parent).map_err(|e| e.to_string())?; }
    }
    if dst_zip.exists() { fs::remove_file(dst_zip).map_err(|e| e.to_string())?; }
    let ps = "Add-Type -AssemblyName System.IO.Compression.FileSystem; [System.IO.Compression.ZipFile]::CreateFromDirectory($env:IMUGI_SRC, $env:IMUGI_DST, [System.IO.Compression.CompressionLevel]::Optimal, $false)";
    let mut cmd = Command::new(powershell_exe_path());
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", ps])
        .env("IMUGI_SRC", src_dir)
        .env("IMUGI_DST", dst_zip);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let out = cmd.output().map_err(|e| format!("Zip failed: {e}"))?;
    if !out.status.success() {
        return Err(format!("Zip error: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(())
}

pub fn build_override_mod_pack<F>(
    args: &PackBuildArgs,
    build_overrides: F,
    on_prog: &mut dyn FnMut(f32, &str),
) -> Result<(PathBuf, String, usize, usize), String>
where
    F: FnOnce(&MasterDocument, &Path, &mut dyn FnMut(f32, &str)) -> Result<(String, usize, usize), String>,
{
    let raw_master = fs::read_to_string(&args.master_path)
        .map_err(|e| format!("Read master {}: {e}", args.master_path.display()))?;
    let master: MasterDocument = serde_json::from_str(raw_master.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("Parse master {}: {e}", args.master_path.display()))?;

    let is_zip = args.out_path.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip"));
    let stage = if is_zip {
        args.out_path.with_extension("imugi_pack_stage")
    } else {
        args.out_path.clone()
    };
    if is_zip && stage.exists() { let _ = fs::remove_dir_all(&stage); }
    let pack_sub = stage.join("pack");
    let override_root = pack_sub.join("override");
    fs::create_dir_all(&override_root).map_err(|e| e.to_string())?;

    let res = (|| -> Result<(PathBuf, String, usize, usize), String> {
        let (eng, files_n, strings_n) = build_overrides(&master, &override_root, on_prog)?;
        let dst_master = pack_sub.join("translation_master.json");
        fs::copy(&args.master_path, &dst_master).map_err(|e| format!("Copy master failed: {e}"))?;
        let master_sha = crate::schema::sha256_file_hex(&dst_master)?;
        if let Some(master_dir) = args.master_path.parent() {
            let en_fb = master_dir.join("static_ui_en_fallback.json");
            if en_fb.is_file() {
                fs::copy(&en_fb, pack_sub.join("static_ui_en_fallback.json"))
                    .map_err(|e| format!("Copy static_ui_en_fallback.json failed: {e}"))?;
            }
            for ext in ["webp", "png", "jpg"] {
                let ico = master_dir.join(format!("icon.{ext}"));
                if ico.is_file() {
                    fs::copy(&ico, pack_sub.join(format!("icon.{ext}")))
                        .map_err(|e| format!("Copy icon.{ext} failed: {e}"))?;
                    break;
                }
            }
        }

        let clean_id = crate::schema::sanitize_slug(&args.pack_id, "custom-pack");
        let target_inst = if args.target_instance_id.trim().is_empty() { clean_id.clone() } else { args.target_instance_id.trim().to_string() };
        let meta = ModPackMeta {
            schema_version: PACK_SCHEMA_V2.into(),
            id: clean_id,
            name: args.name.clone(),
            author: if args.author.trim().is_empty() { "community".into() } else { args.author.trim().to_string() },
            target_instance_id: target_inst.clone(),
            game_id: target_inst.clone(),
            game_key: target_inst.clone(),
            game_exe: args.game_exe.clone(),
            server: if args.server.trim().is_empty() { "GLOBAL".into() } else { args.server.trim().to_ascii_uppercase() },
            binding_mode: "explicit".into(),
            source_lang: args.source_lang.clone(),
            target_lang: args.target_lang.clone(),
            pack_version: if args.pack_version.trim().is_empty() { "1.0.0".into() } else { args.pack_version.trim().to_string() },
            target_game_version: args.target_game_version.clone(),
            supported_game_versions: args.supported_game_versions.clone(),
            use_thai_shaper: args.target_lang.eq_ignore_ascii_case("th"),
            master_path: Some("pack/translation_master.json".into()),
            override_dir: Some("pack/override".into()),
            fonts_dir: None,
            channel_url: None,
            master_sha256: Some(master_sha.clone()),
            min_hub_version: None,
            required_features: Vec::new(),
            translation_source: Some(format!(
                "{} ({eng})",
                if args.source_tool.trim().is_empty() { "imugi-toolkit" } else { args.source_tool.trim() }
            )),
            description: format!("Generated override pack ({files_n} files, {strings_n} strings)"),
        };
        crate::schema::write_json_atomic(&stage.join("pack.json"), &meta)?;

        let mut manifest_files = BTreeMap::new();
        hash_tree_recursive(&stage, &pack_sub, &mut manifest_files)?;
        let mf = PackManifestFile {
            schema_version: "imugi-pack-v1".into(),
            instance_id: meta.id.clone(),
            pack_version: meta.pack_version.clone(),
            target_game_version: args.target_game_version.clone(),
            files: manifest_files,
        };
        crate::schema::write_json_atomic(&pack_sub.join("pack_manifest.json"), &mf)?;

        if is_zip {
            on_prog(0.92, "Packaging .imugi.zip archive...");
            zip_directory_ps(&stage, &args.out_path)?;
            let zip_sha = crate::schema::sha256_file_hex(&args.out_path)?;
            Ok((args.out_path.clone(), zip_sha, files_n, strings_n))
        } else {
            Ok((stage.clone(), master_sha, files_n, strings_n))
        }
    })();

    if is_zip { let _ = fs::remove_dir_all(&stage); }
    res
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::MasterEntry;

    #[test]
    fn builds_valid_v2_override_pack_with_sha256_manifest() {
        let ns = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let tmp = std::env::temp_dir().join(format!("imugi_ext_pack_{ns}"));
        let game = tmp.join("game");
        fs::create_dir_all(&game).unwrap();

        let master_p = tmp.join("translation_master.json");
        let mut m = MasterDocument::default();
        m.entries.insert("ui:title".into(), MasterEntry {
            kind: "text".into(), category: "ui".into(), hash: 0, source: "Title".into(), target: "หน้าหลัก".into(), ..Default::default()
        });
        crate::schema::write_json_atomic(&master_p, &m).unwrap();

        let write_mock = |doc: &MasterDocument, ov_root: &Path, _cb: &mut dyn FnMut(f32, &str)| -> Result<(String, usize, usize), String> {
            let out = ov_root.join("data").join("strings.json");
            crate::schema::write_json_atomic(&out, &doc.entries)?;
            Ok(("mock_engine".into(), 1, doc.entries.len()))
        };

        let out_dir = tmp.join("out_pack_dir");
        let args_dir = PackBuildArgs {
            game_dir: game.clone(), engine: "auto".into(), master_path: master_p.clone(), out_path: out_dir.clone(),
            pack_id: "test-game-th".into(), name: "TestGame (TH)".into(), author: "NiRU".into(),
            target_instance_id: "test-game".into(), game_exe: "Game.exe".into(), server: "JP".into(),
            source_lang: "jp".into(), target_lang: "th".into(), pack_version: "1.0.0".into(),
            target_game_version: "7".into(), supported_game_versions: vec!["6".into()],
            custom_dictionary: Vec::new(),
            source_tool: "imugi-toolkit".into(),
        };
        let (_, _, f_d, s_d) = build_override_mod_pack(&args_dir, write_mock, &mut |_, _| {}).unwrap();
        assert_eq!((f_d, s_d), (1, 1));
        assert!(out_dir.join("pack.json").is_file());
        let pack_meta: ModPackMeta = serde_json::from_str(&fs::read_to_string(out_dir.join("pack.json")).unwrap()).unwrap();
        assert_eq!(pack_meta.override_dir.as_deref(), Some("pack/override"));
        assert!(pack_meta.min_hub_version.is_none());
        assert!(pack_meta.required_features.is_empty());
        assert!(out_dir.join("pack/pack_manifest.json").is_file());
        assert!(out_dir.join("pack/override/data/strings.json").is_file());

        let out_zip = tmp.join("test-game-th.imugi.zip");
        let args = PackBuildArgs {
            game_dir: game, engine: "auto".into(), master_path: master_p, out_path: out_zip.clone(),
            pack_id: "test-game-th".into(), name: "TestGame (TH)".into(), author: "NiRU".into(),
            target_instance_id: "test-game".into(), game_exe: "Game.exe".into(), server: "JP".into(),
            source_lang: "jp".into(), target_lang: "th".into(), pack_version: "1.0.0".into(),
            target_game_version: "7".into(), supported_game_versions: vec!["6".into()],
            custom_dictionary: Vec::new(),
            source_tool: "imugi-toolkit".into(),
        };
        let (dst, sha, files_n, strings_n) = build_override_mod_pack(&args, write_mock, &mut |_, _| {}).unwrap();
        assert_eq!(dst, out_zip);
        assert_eq!(sha.len(), 64);
        assert_eq!((files_n, strings_n), (1, 1));
        assert!(out_zip.is_file());
        let _ = fs::remove_dir_all(&tmp);
    }
}
