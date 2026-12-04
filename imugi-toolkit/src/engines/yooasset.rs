use crate::schema::{OriginDocument, OriginEntry, ProbeResult};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn locate_unity_data_dir(game_dir: &Path) -> Option<(PathBuf, String)> {
    let rd = fs::read_dir(game_dir).ok()?;
    for ent in rd.flatten() {
        let p = ent.path();
        if p.is_dir() {
            let name = ent.file_name().to_string_lossy().to_string();
            if name.ends_with("_Data") && (p.join(".res").is_dir() || p.join("StreamingAssets").join("yoo").is_dir()) {
                let exe = format!("{}.exe", name.trim_end_matches("_Data"));
                return Some((p, exe));
            }
        }
    }
    None
}

fn read_yoo_manifest_version(pkg_dir: &Path) -> Option<String> {
    let rd = fs::read_dir(pkg_dir).ok()?;
    let mut best: Option<(u64, PathBuf)> = None;
    for ent in rd.flatten() {
        let p = ent.path();
        let name = ent.file_name().to_string_lossy().to_string();
        if p.is_file() && name.ends_with(".bytes") && !name.contains(".hash") {
            let mtime = p.metadata().ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            if best.as_ref().is_none_or(|(prev, _)| mtime >= *prev) {
                best = Some((mtime, p));
            }
        }
    }
    let (_, mf_path) = best?;
    let bytes = fs::read(&mf_path).ok()?;
    if bytes.len() < 16 || u32::from_le_bytes(bytes[0..4].try_into().ok()?) != 0x0059_4F4F {
        return None;
    }
    let read_str = |buf: &[u8], off: &mut usize| -> Option<String> {
        let len = u16::from_le_bytes(buf.get(*off..*off + 2)?.try_into().ok()?) as usize;
        *off += 2;
        let s = std::str::from_utf8(buf.get(*off..*off + len)?).ok()?.to_string();
        *off += len;
        Some(s)
    };
    let mut pos = 4usize;
    let _file_ver = read_str(&bytes, &mut pos)?;
    pos = pos.checked_add(4 + 4 + 4 + 1)?;
    if let Some(_pkg_name) = read_str(&bytes, &mut pos) {
        if let Some(pkg_ver) = read_str(&bytes, &mut pos) {
            if !pkg_ver.is_empty() && pkg_ver.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')) {
                return Some(pkg_ver);
            }
        }
    }
    mf_path.file_stem()
        .and_then(|s| s.to_str())
        .and_then(|s| s.rsplit('_').next())
        .filter(|tok| !tok.is_empty() && tok.chars().all(|c| c.is_ascii_alphanumeric() || c == '.'))
        .map(String::from)
}

pub fn probe(game_dir: &Path) -> Option<ProbeResult> {
    let (data_dir, exe) = locate_unity_data_dir(game_dir)?;
    let res_dir = data_dir.join(".res");
    let yoo_dir = data_dir.join("StreamingAssets").join("yoo");
    let pkg_root = if res_dir.join("raw_base_package").is_dir() {
        res_dir.join("raw_base_package")
    } else if yoo_dir.join("raw_base_package").is_dir() {
        yoo_dir.join("raw_base_package")
    } else {
        return None;
    };
    let ver = read_yoo_manifest_version(&pkg_root).unwrap_or_else(|| "unknown".into());
    Some(ProbeResult {
        detected: true,
        engine: "yooasset_v231".into(),
        recommended_driver: "yooasset_v231".into(),
        game_version: ver.clone(),
        executable_name: exe.clone(),
        file_count: 1,
        summary: format!("Unity YooAsset 2.3.1 ({exe} · Build {ver})"),
    })
}

pub fn resolve_imugi_hub_exe(explicit: Option<&Path>) -> Option<PathBuf> {
    if let Some(p) = explicit.filter(|p| p.is_file()) {
        return Some(p.to_path_buf());
    }
    if let Ok(cur_exe) = std::env::current_exe() {
        if let Some(dir) = cur_exe.parent() {
            for rel in [
                "imugi-hub.exe",
                "../imugi-hub.exe",
                "../../../target/release/imugi-hub.exe",
                "../../../../target/release/imugi-hub.exe",
            ] {
                let cand = dir.join(rel);
                if cand.is_file() { return Some(cand); }
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        for rel in [
            "imugi-hub.exe",
            "target/release/imugi-hub.exe",
            "../../target/release/imugi-hub.exe",
        ] {
            let cand = cwd.join(rel);
            if cand.is_file() { return Some(cand); }
        }
    }
    None
}

pub fn extract_via_bridge(
    game_dir: &Path,
    profile_id: Option<&str>,
    source_lang: &str,
    out_path: &Path,
    imugi_hub_override: Option<&Path>,
    on_prog: &mut dyn FnMut(f32, &str),
) -> Result<(BTreeMap<String, OriginEntry>, String), String> {
    let exe = resolve_imugi_hub_exe(imugi_hub_override).ok_or_else(|| {
        "YooAsset 2.3.1 bridge requires imugi-hub.exe (pass --imugi-hub <path> or place imugi-hub.exe nearby)".to_string()
    })?;
    on_prog(0.15, &format!("Invoking YooAsset 2.3.1 bridge ({})...", exe.display()));
    let mut cmd = Command::new(&exe);
    cmd.arg("extract")
        .arg("--game-dir").arg(game_dir)
        .arg("--lang").arg(source_lang)
        .arg("--out").arg(out_path);
    if let Some(pid) = profile_id.filter(|s| !s.trim().is_empty()) {
        cmd.arg("--profile").arg(pid);
    }
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let output = cmd.output().map_err(|e| format!("Failed launching {}: {e}", exe.display()))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        return Err(format!("YooAsset bridge failed: {} {}", stderr.trim(), stdout.trim()));
    }
    on_prog(0.85, "Normalizing extracted YooAsset origin.json...");
    let raw = fs::read_to_string(out_path)
        .map_err(|e| format!("Failed reading extracted {}: {e}", out_path.display()))?;
    let doc: OriginDocument = serde_json::from_str(raw.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("Invalid origin.json from bridge: {e}"))?;
    on_prog(1.0, &format!("Extracted {} YooAsset strings (Build {})", doc.origin.len(), doc.raw_base_version));
    Ok((doc.origin, doc.raw_base_version))
}
