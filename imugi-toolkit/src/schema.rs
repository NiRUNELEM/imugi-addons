use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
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
    pub fonts_dir: Option<String>,
    pub channel_url: Option<String>,
    pub master_sha256: Option<String>,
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

pub fn sha256_bytes_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

pub fn sha256_file_hex(path: &Path) -> Result<String, String> {
    let raw = fs::read(path).map_err(|e| format!("Read failed for {}: {e}", path.display()))?;
    Ok(sha256_bytes_hex(&raw))
}

pub fn write_bytes_atomic(path: &Path, data: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| format!("Mkdir failed {}: {e}", parent.display()))?;
        }
    }
    let tmp = path.with_extension("imugi_ext_tmp");
    fs::write(&tmp, data).map_err(|e| format!("Write failed {}: {e}", tmp.display()))?;
    if path.exists() {
        fs::remove_file(path).map_err(|e| format!("Replace failed {}: {e}", path.display()))?;
    }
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
