use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read};
use std::path::Path;

pub const TOOL_ID: &str = "imugi-toolkit";
pub const TOOL_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const CLI_SPEC_VERSION: &str = "imugi-addon-v1";
pub const ORIGIN_SCHEMA_V2: &str = "azure-imugi-origin-v2";
pub const MASTER_FORMAT_V1: &str = "azure-imugi-master-v1";
pub const MASTER_FORMAT_V2: &str = "imugi-master-v2";
pub const PACK_SCHEMA_V2: &str = "imugi-mod-pack-v2";

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ToolCapabilities {
    pub tool_id: String,
    pub version: String,
    pub cli_spec: String,
    pub has_gui: bool,
    pub engines: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct ProbeResult {
    pub detected: bool,
    pub engine: String,
    pub recommended_driver: String,
    pub game_version: String,
    pub executable_name: String,
    pub file_count: usize,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build_time: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub package_versions: BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct OriginEntry {
    pub origin: String,
    pub kind: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub hash: u64,
    #[serde(default)]
    pub tables: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_bytes: Option<usize>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct OriginDocument {
    pub schema_version: String,
    #[serde(default)]
    pub engine: String,
    pub profile_id: String,
    pub game_dir: String,
    pub raw_base_version: String,
    pub raw_streaming_version: String,
    pub language: String,
    pub unique_strings: usize,
    pub origin: BTreeMap<String, OriginEntry>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct MasterEntry {
    #[serde(default = "default_kind")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub category: String,
    #[serde(default)]
    pub hash: u64,
    pub source: String,
    pub target: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tables: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_bytes: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prev_source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prev_target: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct MasterDocument {
    #[serde(default = "default_master_fmt")]
    pub format: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom_dictionary: Vec<String>,
    #[serde(default)]
    pub entries: BTreeMap<String, MasterEntry>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct QueueRecord {
    pub key: String,
    #[serde(default = "default_kind")]
    pub kind: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub hash: u64,
    pub source: String,
    #[serde(default)]
    pub target: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tables: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_bytes: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prev_source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prev_target: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ModPackMeta {
    pub schema_version: String,
    pub id: String,
    pub name: String,
    pub author: String,
    pub target_instance_id: String,
    pub game_id: String,
    pub game_key: String,
    pub game_exe: String,
    pub server: String,
    pub binding_mode: String,
    pub source_lang: String,
    pub target_lang: String,
    pub pack_version: String,
    pub target_game_version: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub supported_game_versions: Vec<String>,
    pub use_thai_shaper: bool,
    pub master_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub override_dir: Option<String>,
    pub fonts_dir: Option<String>,
    pub channel_url: Option<String>,
    pub master_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_hub_version: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required_features: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation_source: Option<String>,
    pub description: String,
}

fn default_kind() -> String { "text".into() }
fn default_master_fmt() -> String { MASTER_FORMAT_V2.into() }

pub fn emit_progress(json_mode: bool, pct: f32, msg: &str) {
    let clamped = pct.clamp(0.0, 1.0);
    if json_mode {
        let line = serde_json::json!({ "event": "progress", "pct": clamped, "msg": msg });
        println!("{line}");
    } else {
        println!("[{:>3}%] {msg}", (clamped * 100.0).round() as u32);
    }
}

fn encode_sha256_hex(digest: impl AsRef<[u8]>) -> String {
    let bytes = digest.as_ref();
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

pub fn sha256_bytes_hex(bytes: &[u8]) -> String {
    encode_sha256_hex(Sha256::digest(bytes))
}

pub fn sha256_file_hex(path: &Path) -> Result<String, String> {
    let mut file = fs::File::open(path)
        .map_err(|e| format!("Read failed for {}: {e}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        match file.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => hasher.update(&buf[..n]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(format!("Read failed for {}: {e}", path.display())),
        }
    }
    Ok(encode_sha256_hex(hasher.finalize()))
}

pub fn sibling_tmp_path(path: &Path) -> std::path::PathBuf {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".into());
    path.with_file_name(format!("{name}.tmp.{}", std::process::id()))
}

pub fn write_bytes_atomic(path: &Path, data: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| format!("Mkdir failed {}: {e}", parent.display()))?;
        }
    }
    let tmp = sibling_tmp_path(path);
    fs::write(&tmp, data).map_err(|e| format!("Write failed {}: {e}", tmp.display()))?;
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("Finalize failed {}: {e}", path.display())
    })
}

pub fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let txt = serde_json::to_string_pretty(value).map_err(|e| format!("JSON serialize failed: {e}"))?;
    write_bytes_atomic(path, txt.as_bytes())
}

pub fn sanitize_slug(input: &str, fallback: &str) -> String {
    let cleaned: String = input
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
        .collect();
    let trimmed = cleaned.trim_matches('-');
    if trimmed.is_empty() { fallback.into() } else { trimmed.into() }
}

pub fn read_driver_config_overrides(path: Option<&Path>) -> (Option<String>, Option<String>, Vec<String>) {
    let Some(cfg_p) = path else {
        return (None, None, Vec::new());
    };
    let Ok(raw) = fs::read_to_string(cfg_p) else {
        return (None, None, Vec::new());
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(raw.trim_start_matches('\u{feff}')) else {
        return (None, None, Vec::new());
    };
    let eng = v
        .get("engine")
        .and_then(|x| x.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);
    let src_lang = v
        .get("source_lang")
        .and_then(|x| x.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);
    let custom_dict = v
        .get("custom_dictionary")
        .and_then(|x| x.as_array())
        .map(|arr| arr.iter().filter_map(|x| x.as_str().map(String::from)).collect())
        .unwrap_or_default();
    (eng, src_lang, custom_dict)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_file_hex_streams_multi_chunk_files_identically_to_bytes() {
        let ns = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let tmp = std::env::temp_dir().join(format!("imugi_sha256_stream_{ns}"));
        fs::create_dir_all(&tmp).unwrap();

        let empty_p = tmp.join("empty.bin");
        fs::write(&empty_p, b"").unwrap();
        assert_eq!(sha256_file_hex(&empty_p).unwrap(), sha256_bytes_hex(b""));

        // 150 KiB spans 3 iterations of the 64 KiB read buffer.
        let payload: Vec<u8> = (0..(150 * 1024)).map(|i| (i % 251) as u8).collect();
        let large_p = tmp.join("large.bin");
        fs::write(&large_p, &payload).unwrap();
        assert_eq!(sha256_file_hex(&large_p).unwrap(), sha256_bytes_hex(&payload));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn write_bytes_atomic_overwrites_in_place_via_pid_sibling() {
        let ns = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let tmp = std::env::temp_dir().join(format!("imugi_atomic_write_{ns}"));
        fs::create_dir_all(&tmp).unwrap();
        let target = tmp.join("state.json");

        let sib = sibling_tmp_path(&target);
        assert_eq!(
            sib.file_name().and_then(|n| n.to_str()),
            Some(format!("state.json.tmp.{}", std::process::id()).as_str())
        );

        write_bytes_atomic(&target, b"first").unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"first");
        write_bytes_atomic(&target, b"second_longer_payload").unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"second_longer_payload");
        assert!(!sib.exists());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn probe_result_extended_fields_are_backward_compatible() {
        let legacy_json = r#"{
            "detected": true,
            "engine": "yooasset_v231",
            "recommended_driver": "addon",
            "game_version": "3330236",
            "executable_name": "Game.exe",
            "file_count": 1,
            "summary": "Legacy"
        }"#;
        let parsed: ProbeResult = serde_json::from_str(legacy_json).unwrap();
        assert!(parsed.detected);
        assert_eq!(parsed.game_version, "3330236");
        assert_eq!(parsed.stream_version, None);
        assert_eq!(parsed.build_time, None);
        assert!(parsed.package_versions.is_empty());

        let serialized_min = serde_json::to_string(&parsed).unwrap();
        assert!(!serialized_min.contains("stream_version"));
        assert!(!serialized_min.contains("build_time"));
        assert!(!serialized_min.contains("package_versions"));

        let mut extended = parsed;
        extended.stream_version = Some("35381908".into());
        extended.build_time = Some("2026-12-17T23:34:23Z".into());
        extended.package_versions.insert("default_package".into(), "3538223".into());
        let serialized_ext = serde_json::to_string(&extended).unwrap();
        let roundtrip: ProbeResult = serde_json::from_str(&serialized_ext).unwrap();
        assert_eq!(roundtrip.stream_version.as_deref(), Some("35381908"));
        assert_eq!(roundtrip.build_time.as_deref(), Some("2026-12-17T23:34:23Z"));
        assert_eq!(
            roundtrip.package_versions.get("default_package").map(String::as_str),
            Some("3538223")
        );
    }
}
