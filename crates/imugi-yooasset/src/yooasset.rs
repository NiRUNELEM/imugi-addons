use crate::yooasset_core::{
    crc32, csv_lang, language_table, mmap_codec, serialized_file, unity_bundle,
    vstring_pool::{self, VStringPool},
    yoo_manifest::{
        manifest_build_time_utc, read_manifest_header_only, BundleManifestUpdate,
        PackManifestUpdate, YooManifest,
    },
};
use imugi_core::schema::{OriginEntry, ProbeResult};
use imugi_core::thai_shaper;
use serde::de::{DeserializeSeed, Deserializer, IgnoredAny, MapAccess, Visitor};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;
use std::fs::{self, File};
use std::io::BufReader;
use std::path::{Component, Path, PathBuf};

#[derive(Deserialize, Clone, Debug)]
pub struct FontSlotRule {
    pub slot_name: String,
    pub font_file: String,
    #[serde(default)]
    pub default_asset_paths: Vec<String>,
}

#[derive(Deserialize, Clone, Debug, Default)]
pub struct CategoryRule {
    pub id: String,
    #[serde(default)]
    pub kinds: Vec<String>,
    #[serde(default)]
    pub table_prefixes: Vec<String>,
    #[serde(default)]
    pub table_exact: Vec<String>,
    #[serde(default)]
    pub is_fallback: bool,
}

#[derive(Deserialize, Clone, Debug)]
pub struct YooAssetConfig {
    #[serde(default = "def_vstring_pkg")]
    pub vstring_package: String,
    #[serde(default = "def_one")]
    pub vstring_path_key: i32,
    #[serde(default = "def_table_pkg")]
    pub table_package: String,
    #[serde(default = "def_table_asset")]
    pub table_asset_path: String,
    #[serde(default = "def_default_pkg")]
    pub default_package: String,
    #[serde(default = "def_static_pkg")]
    pub static_package: String,
    #[serde(default)]
    pub static_text_path: String,
    #[serde(default)]
    pub sdf_asset_paths: Vec<String>,
    #[serde(default = "def_startup_res")]
    pub startup_resources_asset: String,
    #[serde(default = "def_startup_static")]
    pub startup_static_asset: String,
    #[serde(default)]
    pub font_slots: Vec<FontSlotRule>,
    #[serde(default)]
    pub source_lang: Option<String>,
    #[serde(default)]
    pub use_thai_shaper: Option<bool>,
    #[serde(default)]
    pub mmap_keys_file: Option<String>,
    #[serde(default)]
    pub mmap_header_sha256: Option<String>,
    #[serde(default)]
    pub data_dir_name: Option<String>,
    #[serde(default)]
    pub category_rules: Vec<CategoryRule>,
    #[serde(default)]
    pub custom_dictionary: Vec<String>,
    #[serde(default)]
    pub font_metrics: HashMap<String, serialized_file::FontMetricsOverride>,
}

fn def_vstring_pkg() -> String { "raw_base_package".into() }
fn def_one() -> i32 { 1 }
fn def_table_pkg() -> String { "raw_streaming_package".into() }
fn def_table_asset() -> String { "Assets/ResourcesAssets/Config/NewTableMMap/table_data.bytes".into() }
fn def_default_pkg() -> String { "default_package".into() }
fn def_static_pkg() -> String { "static_package".into() }
fn def_startup_res() -> String { "builtInLangString".into() }
fn def_startup_static() -> String { "updatableBuiltInLangString".into() }

impl Default for YooAssetConfig {
    fn default() -> Self {
        Self {
            vstring_package: def_vstring_pkg(),
            vstring_path_key: def_one(),
            table_package: def_table_pkg(),
            table_asset_path: def_table_asset(),
            default_package: def_default_pkg(),
            static_package: def_static_pkg(),
            static_text_path: String::new(),
            sdf_asset_paths: Vec::new(),
            startup_resources_asset: def_startup_res(),
            startup_static_asset: def_startup_static(),
            font_slots: Vec::new(),
            source_lang: None,
            use_thai_shaper: None,
            mmap_keys_file: None,
            mmap_header_sha256: None,
            data_dir_name: None,
            category_rules: Vec::new(),
            custom_dictionary: Vec::new(),
            font_metrics: HashMap::new(),
        }
    }
}

pub(crate) fn validate_single_path_segment(field: &str, raw: &str) -> Result<String, String> {
    let val = raw.trim();
    if val.is_empty()
        || val.contains('/')
        || val.contains('\\')
        || val.contains(':')
        || val.contains('\0')
        || val == "."
        || val == ".."
    {
        return Err(format!("Invalid {field} '{raw}': must be a single path segment"));
    }
    let mut comps = Path::new(val).components();
    match (comps.next(), comps.next()) {
        (Some(Component::Normal(_)), None) => Ok(val.to_string()),
        _ => Err(format!("Invalid {field} '{raw}': must be a single path segment")),
    }
}

pub(crate) fn validate_safe_rel_path(rel: &str) -> Result<Vec<String>, String> {
    let val = rel.trim();
    if val.is_empty()
        || val.contains('\0')
        || val.contains(':')
        || val.starts_with('/')
        || val.starts_with('\\')
        || (val.contains('/') && val.contains('\\'))
        || Path::new(val).is_absolute()
    {
        return Err(format!("Blocked unsafe relative path: {rel}"));
    }
    let mut segs = Vec::new();
    for comp in Path::new(val).components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg
                    .to_str()
                    .ok_or_else(|| format!("Blocked non-UTF-8 relative path: {rel}"))?;
                if s.is_empty() || s == "." || s == ".." || s.contains(':') || s.contains('/') || s.contains('\\') {
                    return Err(format!("Blocked unsafe relative path: {rel}"));
                }
                segs.push(s.to_string());
            }
            Component::CurDir => {}
            _ => return Err(format!("Blocked unsafe relative path: {rel}")),
        }
    }
    if segs.is_empty() {
        return Err(format!("Blocked empty relative path: {rel}"));
    }
    Ok(segs)
}

fn is_symlink_or_reparse(meta: &fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
            return true;
        }
    }
    false
}

impl YooAssetConfig {
    pub fn validate(&self) -> Result<(), String> {
        validate_single_path_segment("vstring_package", &self.vstring_package)?;
        validate_single_path_segment("table_package", &self.table_package)?;
        validate_single_path_segment("default_package", &self.default_package)?;
        validate_single_path_segment("static_package", &self.static_package)?;
        if let Some(ref data_dir) = self.data_dir_name {
            validate_single_path_segment("data_dir_name", data_dir)?;
        }
        if let Some(ref keys_file) = self.mmap_keys_file {
            validate_safe_rel_path(keys_file)?;
        }
        for slot in &self.font_slots {
            validate_safe_rel_path(&slot.font_file)?;
        }
        Ok(())
    }

    pub fn load_optional(path: Option<&Path>) -> Result<Self, String> {
        let Some(p) = path else {
            return Ok(Self::default());
        };
        let raw = fs::read_to_string(p)
            .map_err(|e| format!("Failed to read driver config '{}': {e}", p.display()))?;
        let mut cfg: Self = serde_json::from_str(raw.trim_start_matches('\u{feff}'))
            .map_err(|e| format!("Invalid driver config '{}': {e}", p.display()))?;
        cfg.vstring_package = validate_single_path_segment("vstring_package", &cfg.vstring_package)?;
        cfg.table_package = validate_single_path_segment("table_package", &cfg.table_package)?;
        cfg.default_package = validate_single_path_segment("default_package", &cfg.default_package)?;
        cfg.static_package = validate_single_path_segment("static_package", &cfg.static_package)?;
        if let Some(ref d) = cfg.data_dir_name {
            cfg.data_dir_name = Some(validate_single_path_segment("data_dir_name", d)?);
        }
        if cfg.table_asset_path.trim().is_empty() { cfg.table_asset_path = def_table_asset(); }
        if cfg.startup_resources_asset.trim().is_empty() { cfg.startup_resources_asset = def_startup_res(); }
        if cfg.startup_static_asset.trim().is_empty() { cfg.startup_static_asset = def_startup_static(); }
        cfg.validate()?;
        Ok(cfg)
    }

    fn effective_source_lang(&self, override_lang: Option<&str>) -> String {
        if let Some(s) = override_lang.map(str::trim).filter(|s| !s.is_empty()) {
            return s.to_string();
        }
        if let Some(ref s) = self.source_lang {
            let t = s.trim();
            if !t.is_empty() { return t.to_string(); }
        }
        let low = self.static_text_path.to_ascii_lowercase();
        if low.contains("/kr/") { return "ko".into(); }
        if low.contains("/tw/") { return "zh-tw".into(); }
        "jp".into()
    }

    fn target_default_paths(&self, resolved_static_text: &str) -> Vec<String> {
        let mut out: Vec<String> = self
            .font_slots
            .iter()
            .flat_map(|s| s.default_asset_paths.iter().cloned())
            .collect();
        out.extend(self.sdf_asset_paths.iter().cloned());
        if !resolved_static_text.is_empty() {
            out.push(resolved_static_text.to_string());
        }
        out
    }

    fn font_file_for_asset_path(&self, asset_path: &str) -> Option<&str> {
        self.font_slots
            .iter()
            .find(|s| s.default_asset_paths.iter().any(|p| p.eq_ignore_ascii_case(asset_path)))
            .map(|s| s.font_file.as_str())
    }

    fn font_file_for_slot_name(&self, slot_name: &str) -> Option<&str> {
        self.font_slots
            .iter()
            .find(|s| s.slot_name.eq_ignore_ascii_case(slot_name))
            .map(|s| s.font_file.as_str())
    }

    fn is_sdf_asset(&self, asset_path: &str) -> bool {
        self.sdf_asset_paths.iter().any(|p| p.eq_ignore_ascii_case(asset_path))
    }

    fn is_static_text_asset(&self, resolved_static_text: &str, asset_path: &str) -> bool {
        !resolved_static_text.is_empty() && resolved_static_text.eq_ignore_ascii_case(asset_path)
    }

    fn font_metrics_for_slot(&self, name_hint: &str) -> Option<&serialized_file::FontMetricsOverride> {
        let low = name_hint.to_ascii_lowercase();
        for (k, v) in &self.font_metrics {
            if !v.is_empty() && (k.eq_ignore_ascii_case(name_hint) || low.contains(&k.to_ascii_lowercase())) {
                return Some(v);
            }
        }
        self.font_metrics
            .get("default")
            .or_else(|| self.font_metrics.get("*"))
            .filter(|v| !v.is_empty())
    }
}

fn is_yoo_data_dir(dir: &Path) -> bool {
    dir.is_dir()
        && (dir.join(".res").is_dir()
            || dir.join("StreamingAssets").join(".res").is_dir()
            || dir.join("StreamingAssets").join("yoo").is_dir())
}

pub(crate) fn locate_unity_data_dir(game_dir: &Path, preferred_name: Option<&str>) -> Option<(PathBuf, String, PathBuf)> {
    // 1. Check explicit preferred `*_Data` child folder (driver_config or IMUGI_DATA_DIR_NAME) first.
    let env_pref = std::env::var("IMUGI_DATA_DIR_NAME").ok();
    for pref in preferred_name.into_iter().chain(env_pref.as_deref()) {
        if let Ok(trimmed) = validate_single_path_segment("data_dir_name", pref) {
            let cand = game_dir.join(&trimmed);
            if is_yoo_data_dir(&cand) {
                let exe = format!("{}.exe", trimmed.trim_end_matches("_Data"));
                return Some((cand, exe, PathBuf::from(trimmed)));
            }
        }
    }
    // 2. Scan `*_Data` child folders before treating `game_dir` itself as a data folder.
    if let Ok(rd) = fs::read_dir(game_dir) {
        let mut fallback: Option<(PathBuf, String, PathBuf)> = None;
        for ent in rd.flatten() {
            let p = ent.path();
            if p.is_dir() {
                let name = ent.file_name().to_string_lossy().to_string();
                if name.ends_with("_Data") && is_yoo_data_dir(&p) {
                    let exe = format!("{}.exe", name.trim_end_matches("_Data"));
                    let item = (p.clone(), exe, PathBuf::from(name));
                    if p.join("StreamingAssets").join(".res").is_dir()
                        || p.join("StreamingAssets").join("yoo").is_dir()
                    {
                        return Some(item);
                    }
                    if fallback.is_none() {
                        fallback = Some(item);
                    }
                }
            }
        }
        if fallback.is_some() {
            return fallback;
        }
    }
    // 3. Only treat `game_dir` itself as a data dir if caller passed the `*_Data` folder directly.
    if is_yoo_data_dir(game_dir) {
        let name = game_dir.file_name().and_then(|n| n.to_str()).unwrap_or("Game_Data");
        let exe = format!("{}.exe", name.trim_end_matches("_Data"));
        return Some((game_dir.to_path_buf(), exe, PathBuf::new()));
    }
    None
}

pub(crate) fn find_manifest(data_dir: &Path, pkg: &str) -> Result<PathBuf, String> {
    let valid_pkg = validate_single_path_segment("package", pkg)?;
    YooManifest::find_latest_update_manifest_path(data_dir, &valid_pkg)
        .or_else(|| YooManifest::find_builtin_manifest_path(data_dir, &valid_pkg))
        .ok_or_else(|| format!("Manifest not found for YooAsset package '{valid_pkg}'"))
}

fn rel_path_slash(base: &Path, full: &Path) -> Result<String, String> {
    let rel = full
        .strip_prefix(base)
        .map_err(|e| format!("Path {} not under {}: {e}", full.display(), base.display()))?;
    Ok(rel.to_string_lossy().replace('\\', "/"))
}

pub(crate) fn safe_stage_path(root: &Path, rel: &str) -> Result<PathBuf, String> {
    let segs = validate_safe_rel_path(rel)?;
    let mut out = root.to_path_buf();
    for seg in segs {
        out.push(&seg);
        if let Ok(meta) = fs::symlink_metadata(&out) {
            if is_symlink_or_reparse(&meta) {
                return Err(format!(
                    "Blocked symlink or reparse point in path: {}",
                    out.display()
                ));
            }
        }
    }
    Ok(out)
}

pub(crate) fn write_staged_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    imugi_core::schema::write_bytes_atomic(path, bytes)
        .map_err(|e| format!("Failed staging {}: {e}", path.display()))
}

pub fn probe(game_dir: &Path) -> Option<ProbeResult> {
    probe_with_config(game_dir, None)
}

pub fn probe_with_config(game_dir: &Path, driver_config: Option<&Path>) -> Option<ProbeResult> {
    let cfg = YooAssetConfig::load_optional(driver_config).ok()?;
    let (data_dir, exe, _) = locate_unity_data_dir(game_dir, cfg.data_dir_name.as_deref())?;
    let vstring_path = find_manifest(&data_dir, &cfg.vstring_package).ok()?;

    let mut package_versions = BTreeMap::new();
    let mut best_build_time: Option<(bool, u64, String)> = None;
    let mut consider_bt = |cand: Option<(bool, u64, String)>| {
        if let Some((from_note, secs, iso)) = cand {
            let replace = best_build_time
                .as_ref()
                .is_none_or(|(cur_note, cur_secs, _)| (from_note, secs) > (*cur_note, *cur_secs));
            if replace {
                best_build_time = Some((from_note, secs, iso));
            }
        }
    };

    let ver = match read_manifest_header_only(&vstring_path) {
        Ok(hdr) => {
            consider_bt(manifest_build_time_utc(&hdr.note, &vstring_path));
            if !hdr.version.is_empty() {
                package_versions.insert(cfg.vstring_package.clone(), hdr.version.clone());
                hdr.version
            } else {
                "unknown".into()
            }
        }
        Err(_) => {
            consider_bt(manifest_build_time_utc("", &vstring_path));
            "unknown".into()
        }
    };

    let mut probe_optional_pkg = |pkg: &str| -> Option<String> {
        let mf_path = find_manifest(&data_dir, pkg).ok()?;
        let hdr = read_manifest_header_only(&mf_path).ok()?;
        consider_bt(manifest_build_time_utc(&hdr.note, &mf_path));
        if hdr.version.is_empty() {
            return None;
        }
        package_versions.insert(pkg.to_string(), hdr.version.clone());
        Some(hdr.version)
    };

    let stream_version = probe_optional_pkg(&cfg.table_package);
    let _ = probe_optional_pkg(&cfg.default_package);

    let file_count = package_versions.len().max(1);
    Some(ProbeResult {
        detected: true,
        engine: "yooasset_v231".into(),
        recommended_driver: "addon".into(),
        game_version: ver.clone(),
        executable_name: exe.clone(),
        file_count,
        summary: format!("Unity YooAsset 2.3.1 ({exe} · Build {ver})"),
        stream_version,
        build_time: best_build_time.map(|(_, _, iso)| iso),
        package_versions,
    })
}

#[derive(Clone, Debug)]
pub(crate) struct DefaultAssetSegment {
    pub asset_path: String,
    pub pack_path: PathBuf,
    pub pack_name: String,
    pub offset: usize,
    pub size: usize,
    pub is_update: bool,
}

pub(crate) fn find_default_package_segments(
    default_package: &str,
    data_dir: &Path,
    default_upd_mf: &YooManifest,
    default_builtin_mf: Option<&YooManifest>,
    pool: &VStringPool,
    targets: &[&str],
) -> Vec<DefaultAssetSegment> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    let mut collect = |mf: &YooManifest, is_update: bool| {
        for (ap, b, p) in mf.find_assets_by_paths(pool, targets) {
            if let Some(pack_path) = YooManifest::resolve_pack_file_path(data_dir, default_package, &p.name, is_update) {
                let (off, sz) = (b.offset as usize, b.size as usize);
                if seen.insert((pack_path.clone(), off, sz)) {
                    out.push(DefaultAssetSegment {
                        asset_path: ap,
                        pack_path,
                        pack_name: p.name.clone(),
                        offset: off,
                        size: sz,
                        is_update,
                    });
                }
            }
        }
    };
    collect(default_upd_mf, true);
    if let Some(b_mf) = default_builtin_mf {
        collect(b_mf, false);
    }
    out
}

fn auto_resolve_static_text_path(
    cfg: &YooAssetConfig,
    source_lang: &str,
    default_upd_mf: &YooManifest,
    default_builtin_mf: Option<&YooManifest>,
    pool: &VStringPool,
) -> String {
    if !cfg.static_text_path.trim().is_empty() {
        return cfg.static_text_path.trim().to_string();
    }
    let low_lang = source_lang.trim().to_ascii_lowercase();
    let lang_dir = match low_lang.as_str() {
        "ko" | "kr" => "kr",
        "zh-tw" | "tw" | "cht" => "tw",
        other => other,
    };
    let mut fallback: Option<String> = None;
    let needle_lang = format!("/{lang_dir}/");
    for mf in std::iter::once(default_upd_mf).chain(default_builtin_mf) {
        for a in &mf.assets {
            if let Some(ap) = pool.get_string(a.path_key) {
                let low = ap.to_ascii_lowercase();
                if low.ends_with("ast_statictextkeyconfig.asset") {
                    if low.contains(&needle_lang) {
                        return ap;
                    }
                    if fallback.is_none() {
                        fallback = Some(ap);
                    }
                }
            }
        }
    }
    fallback.unwrap_or_default()
}

fn resolve_table_lang_key<'a>(
    lang_tables: &'a BTreeMap<String, BTreeMap<String, u32>>,
    want: &str,
) -> Result<(&'a str, &'a BTreeMap<String, u32>), String> {
    if let Some((k, v)) = lang_tables.get_key_value(want) {
        return Ok((k.as_str(), v));
    }
    let low = want.trim().to_ascii_lowercase();
    let aliases: &[&str] = match low.as_str() {
        "jp" | "ja" => &["jp", "ja"],
        "ko" | "kr" => &["ko", "kr"],
        "zh-tw" | "tw" | "cht" => &["zh-tw", "tw", "cht", "zh_tw"],
        "zh-cn" | "cn" | "chs" => &["zh-cn", "cn", "chs", "zh_cn"],
        _ => &[low.as_str()],
    };
    for alias in aliases {
        if let Some((k, v)) = lang_tables.iter().find(|(k, _)| k.eq_ignore_ascii_case(alias)) {
            return Ok((k.as_str(), v));
        }
    }
    if lang_tables.len() == 1 {
        if let Some((k, v)) = lang_tables.iter().next() {
            return Ok((k.as_str(), v));
        }
    }
    let avail: Vec<&str> = lang_tables.keys().map(String::as_str).collect();
    Err(format!("Language '{want}' not found in table_data.bytes (available: {avail:?})"))
}

fn make_origin_key(hash: u64, source: &str) -> String {
    let digest = Sha256::digest(source.as_bytes());
    let short_hex: String = digest[..6].iter().map(|b| format!("{b:02x}")).collect();
    format!("{hash:016x}:{short_hex}")
}

fn default_category_rules() -> Vec<CategoryRule> {
    vec![
        CategoryRule {
            id: "01_ui_system".into(),
            kinds: vec!["static_ui".into(), "startup".into()],
            table_prefixes: vec![
                "option".into(),
                "common_".into(),
                "ui_".into(),
                "system_".into(),
                "mail".into(),
                "shop".into(),
                "gacha".into(),
            ],
            table_exact: Vec::new(),
            is_fallback: false,
        },
        CategoryRule {
            id: "02_story_dialogue".into(),
            kinds: Vec::new(),
            table_prefixes: vec!["story".into(), "words".into(), "char_".into(), "task".into()],
            table_exact: Vec::new(),
            is_fallback: false,
        },
        CategoryRule {
            id: "03_misc_other".into(),
            kinds: Vec::new(),
            table_prefixes: Vec::new(),
            table_exact: Vec::new(),
            is_fallback: true,
        },
    ]
}

fn classify_entry(rules: &[CategoryRule], kind: &str, tables: &[String]) -> String {
    let eff_rules;
    let active = if rules.is_empty() {
        eff_rules = default_category_rules();
        eff_rules.as_slice()
    } else {
        rules
    };
    let fallback = active
        .iter()
        .find(|r| r.is_fallback)
        .or_else(|| active.last())
        .map(|r| r.id.clone())
        .unwrap_or_else(|| "uncategorized".into());

    if let Some(r) = active
        .iter()
        .find(|r| r.kinds.iter().any(|k| k.eq_ignore_ascii_case(kind)))
    {
        return r.id.clone();
    }

    let mut scores = vec![0usize; active.len()];
    for tbl in tables {
        let tl = tbl.to_ascii_lowercase();
        if let Some((idx, _)) = active.iter().enumerate().rev().find(|(_, r)| {
            !r.is_fallback
                && (r.table_exact.iter().any(|ex| tl == ex.to_ascii_lowercase())
                    || r.table_prefixes.iter().any(|p| tl.starts_with(&p.to_ascii_lowercase())))
        }) {
            scores[idx] += 1;
        }
    }
    scores
        .iter()
        .enumerate()
        .filter(|(_, &sc)| sc > 0)
        .max_by_key(|&(idx, &sc)| (sc, idx))
        .map(|(idx, _)| active[idx].id.clone())
        .unwrap_or(fallback)
}

pub(crate) fn resolve_explicit_keys_path(
    cfg: &YooAssetConfig,
    search_dirs: &[&Path],
) -> Result<Option<PathBuf>, String> {
    let Some(raw) = cfg.mmap_keys_file.as_deref() else {
        return Ok(None);
    };
    let _ = validate_safe_rel_path(raw)?;
    for base in search_dirs {
        let cand = safe_stage_path(base, raw)?;
        if cand.is_file() {
            return Ok(Some(cand));
        }
    }
    Ok(None)
}

pub(crate) fn load_vstring_pack_path(
    data_dir: &Path,
    mf: &YooManifest,
    vstring_package: &str,
    vstring_path_key: i32,
) -> Result<PathBuf, String> {
    let v_asset = mf
        .assets
        .iter()
        .find(|a| a.path_key == vstring_path_key)
        .ok_or_else(|| format!("VString asset (path_key={vstring_path_key}) not found in {vstring_package}"))?;
    let v_bundle = usize::try_from(v_asset.bundle_index)
        .ok()
        .and_then(|i| mf.bundles.get(i))
        .ok_or_else(|| format!("Invalid VString bundle_index {} in {vstring_package}", v_asset.bundle_index))?;
    let v_pack = usize::try_from(v_bundle.pack_id)
        .ok()
        .and_then(|i| mf.packs.get(i))
        .ok_or_else(|| format!("Invalid VString pack_id {} in {vstring_package}", v_bundle.pack_id))?;
    YooManifest::resolve_pack_file_path(data_dir, vstring_package, &v_pack.name, true)
        .ok_or_else(|| format!("Missing VString pack file: {}", v_pack.name))
}

/// Native 100% standalone YooAsset 2.3.1 text extractor (strictly read-only on `game_dir`).
pub fn extract_native(
    game_dir: &Path,
    source_lang_arg: &str,
    driver_config_path: Option<&Path>,
    on_prog: &mut dyn FnMut(f32, &str),
) -> Result<(BTreeMap<String, OriginEntry>, String, String), String> {
    let cfg = YooAssetConfig::load_optional(driver_config_path)?;
    let (data_dir, _, _) = locate_unity_data_dir(game_dir, cfg.data_dir_name.as_deref())
        .ok_or_else(|| format!("Cannot locate YooAsset *_Data folder inside {}", game_dir.display()))?;
    let source_lang = cfg.effective_source_lang(
        if source_lang_arg.trim().is_empty() { None } else { Some(source_lang_arg) },
    );

    on_prog(0.08, "Loading YooAsset 2.3.1 manifests & MMap v1 key table...");
    let explicit_keys = resolve_explicit_keys_path(&cfg, &[&data_dir, game_dir])?;
    mmap_codec::configure_for_game_dir(
        &data_dir,
        explicit_keys.as_deref(),
        cfg.mmap_header_sha256.as_deref(),
    )?;

    let raw_base_mf = YooManifest::parse_file(&find_manifest(&data_dir, &cfg.vstring_package)?)?;
    let raw_stream_mf = YooManifest::parse_file(&find_manifest(&data_dir, &cfg.table_package)?)?;
    let default_upd_mf = YooManifest::parse_file(&find_manifest(&data_dir, &cfg.default_package)?)?;
    let default_builtin_mf = YooManifest::find_builtin_manifest_path(&data_dir, &cfg.default_package)
        .map(|p| YooManifest::parse_file(&p))
        .transpose()?;
    let static_mf = YooManifest::parse_file(&find_manifest(&data_dir, &cfg.static_package)?)?;

    on_prog(0.22, "Decoding VStringPool...");
    let vstring_path = load_vstring_pack_path(&data_dir, &raw_base_mf, &cfg.vstring_package, cfg.vstring_path_key)?;
    let pool = VStringPool::parse(mmap_codec::decode_file(&vstring_path)?)?;

    on_prog(0.40, "Extracting StaticText & startup CSV...");
    let resolved_st_path = auto_resolve_static_text_path(
        &cfg,
        &source_lang,
        &default_upd_mf,
        default_builtin_mf.as_ref(),
        &pool,
    );
    let mut static_ui = BTreeMap::new();
    if !resolved_st_path.is_empty() {
        let st_target = [resolved_st_path.as_str()];
        let mut segs = find_default_package_segments(
            &cfg.default_package,
            &data_dir,
            &default_upd_mf,
            default_builtin_mf.as_ref(),
            &pool,
            &st_target,
        );
        segs.sort_by_key(|s| s.is_update);
        for seg in segs {
            let raw = fs::read(&seg.pack_path).map_err(|e| e.to_string())?;
            let seg_end = seg
                .offset
                .checked_add(seg.size)
                .ok_or_else(|| format!("Segment range overflow in {}", seg.pack_name))?;
            let slice = raw
                .get(seg.offset..seg_end)
                .ok_or_else(|| format!("Segment range out of bounds in {}", seg.pack_name))?;
            let mut ub = unity_bundle::unpack_readonly(slice)?;
            drop(raw);
            let node0 = ub
                .nodes
                .first_mut()
                .ok_or_else(|| format!("Empty UnityFS bundle in {}", seg.pack_name))?;
            let doc = serialized_file::SerializedFileDoc::parse(std::mem::take(&mut node0.data))?;
            drop(ub);
            for st in doc.objects.iter().filter(|o| o.class_id == 114) {
                for (k, v) in serialized_file::read_static_text_pairs(&st.data)? {
                    static_ui.insert(k, v);
                }
            }
        }
    }
    drop(default_upd_mf);
    drop(default_builtin_mf);

    let mut startup: BTreeMap<String, (String, BTreeSet<String>)> = BTreeMap::new();
    let res_path = data_dir.join("resources.assets");
    if res_path.is_file() && !cfg.startup_resources_asset.is_empty() {
        let res_doc = serialized_file::SerializedFileDoc::parse(
            fs::read(&res_path).map_err(|e| e.to_string())?,
        )?;
        if let Some(obj) = res_doc
            .objects
            .iter()
            .find(|o| o.class_id == 49 && o.name == cfg.startup_resources_asset)
        {
            let csv = serialized_file::read_text_asset_script(&obj.data)?;
            for (k, v) in csv_lang::read_built_in_lang_csv_for(&csv, &source_lang)? {
                startup
                    .entry(k)
                    .or_insert_with(|| (v, BTreeSet::new()))
                    .1
                    .insert(cfg.startup_resources_asset.clone());
            }
        }
    }
    if !cfg.startup_static_asset.is_empty() {
        if let Some(sp) = static_mf.packs.iter().max_by_key(|p| p.size) {
            if let Some(static_path) = YooManifest::resolve_pack_file_path(
                &data_dir,
                &cfg.static_package,
                &sp.name,
                false,
            ) {
                let raw = fs::read(&static_path).map_err(|e| e.to_string())?;
                let mut ub = unity_bundle::unpack_readonly(&raw)?;
                drop(raw);
                let node0 = ub
                    .nodes
                    .first_mut()
                    .ok_or_else(|| format!("Empty UnityFS bundle in {}", sp.name))?;
                let doc = serialized_file::SerializedFileDoc::parse(std::mem::take(&mut node0.data))?;
                drop(ub);
                if let Some(obj) = doc
                    .objects
                    .iter()
                    .find(|o| o.class_id == 49 && o.name == cfg.startup_static_asset)
                {
                    let csv = serialized_file::read_text_asset_script(&obj.data)?;
                    for (k, v) in csv_lang::read_built_in_lang_csv_for(&csv, &source_lang)? {
                        let entry = startup.entry(k).or_insert_with(|| (v.clone(), BTreeSet::new()));
                        entry.0 = v;
                        entry.1.insert(cfg.startup_static_asset.clone());
                    }
                }
            }
        }
    }
    drop(static_mf);

    on_prog(0.62, "Decoding language tables (LRGB1001)...");
    let (_, table_pack) = raw_stream_mf
        .find_asset_by_path(&pool, &cfg.table_asset_path)
        .ok_or_else(|| format!("Table asset '{}' not found", cfg.table_asset_path))?;
    let table_path = YooManifest::resolve_pack_file_path(
        &data_dir,
        &cfg.table_package,
        &table_pack.name,
        true,
    )
    .ok_or_else(|| format!("Missing table pack file: {}", table_pack.name))?;
    let table_plain = mmap_codec::decode_file(&table_path)?;
    let table_index = language_table::read_index(&table_plain)?;
    let (_, lang_tables) = resolve_table_lang_key(&table_index.lang_tables, &source_lang)?;

    let key_to_hash = pool.build_key_to_hash_vec();
    let mut gp_origin: BTreeMap<String, (u64, String, BTreeSet<String>)> = BTreeMap::new();
    for (table_name, &phys_off) in lang_tables {
        for r in language_table::read_rows(&table_plain, phys_off)? {
            let ki = r.vstring_key as i32;
            if let Some(text) = pool.get_string(ki) {
                let hash = key_to_hash.get(ki as usize).copied().unwrap_or(0);
                let mkey = make_origin_key(hash, &text);
                gp_origin
                    .entry(mkey)
                    .or_insert_with(|| (hash, text, BTreeSet::new()))
                    .2
                    .insert(table_name.clone());
            }
        }
    }
    let raw_base_ver = raw_base_mf.version.clone();
    let raw_stream_ver = raw_stream_mf.version.clone();
    drop(raw_base_mf);
    drop(raw_stream_mf);
    drop(pool);
    drop(table_plain);

    on_prog(0.88, "Classifying & indexing extracted strings...");
    let mut origin: BTreeMap<String, OriginEntry> = BTreeMap::new();
    for (k, (hash, text, tbls)) in gp_origin {
        let tvec: Vec<String> = tbls.into_iter().collect();
        let cat = classify_entry(&cfg.category_rules, "gameplay", &tvec);
        origin.insert(k, OriginEntry { origin: text, kind: "gameplay".into(), category: cat, hash, tables: tvec, max_bytes: None });
    }
    for (sk, text) in static_ui {
        let tvec = vec!["ast_staticTextKeyConfig".to_string()];
        let cat = classify_entry(&cfg.category_rules, "static_ui", &tvec);
        origin.insert(
            format!("static_ui:{sk}"),
            OriginEntry { origin: text, kind: "static_ui".into(), category: cat, hash: 0, tables: tvec, max_bytes: None },
        );
    }
    for (ck, (text, tbls)) in startup {
        let tvec: Vec<String> = tbls.into_iter().collect();
        let cat = classify_entry(&cfg.category_rules, "startup", &tvec);
        origin.insert(
            format!("startup:{ck}"),
            OriginEntry { origin: text, kind: "startup".into(), category: cat, hash: 0, tables: tvec, max_bytes: None },
        );
    }
    on_prog(1.0, &format!("Extracted {} YooAsset strings (Build {})", origin.len(), raw_base_ver));
    Ok((origin, raw_base_ver, raw_stream_ver))
}

struct PatchPayload {
    gameplay_by_source: HashMap<(u64, String), String>,
    static_ui: Vec<(String, String)>,
    static_ui_flexible: Vec<(String, String)>,
    static_ui_en: HashMap<String, String>,
    startup: HashMap<String, String>,
}

fn exact_hash_from_key(k: &str, fallback: u64) -> u64 {
    k.split_once(':')
        .and_then(|(hex, _)| if hex.len() == 16 { u64::from_str_radix(hex, 16).ok() } else { None })
        .unwrap_or(fallback)
}

/// Streaming JSON reader for `translation_master.json` (low peak RAM).
/// Enforces dual-mode shaping: `FixedSlot` (1:1 byte-preserving, no `U+200B`, no `ำ` expansion)
/// on `static_ui`; `FlexibleSlot` (normalization + `ำ` decomposition + word-wrap + `NBSP`)
/// on VStringPool/table_data (`gameplay`) and startup CSV (`startup`).
fn load_master_payload(
    pack_dir: &Path,
    master_path: &Path,
    use_thai_shaper: bool,
    custom_dictionary: &[String],
) -> Result<PatchPayload, String> {
    #[derive(Deserialize)]
    struct StreamEntry {
        #[serde(default)]
        kind: String,
        #[serde(default)]
        hash: u64,
        #[serde(default)]
        source: String,
        #[serde(default)]
        target: String,
    }
    struct EntriesVisitor<'a> {
        payload: &'a mut PatchPayload,
        use_thai_shaper: bool,
        custom_dictionary: &'a [String],
    }
    impl<'de> Visitor<'de> for EntriesVisitor<'_> {
        type Value = ();
        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result { f.write_str("master entries map") }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
            let fmt_fixed = |s: &str| -> String {
                if self.use_thai_shaper {
                    thai_shaper::shape_thai_for_tmp(s)
                } else {
                    s.replace('\u{200B}', "")
                }
            };
            let fmt_flexible = |s: &str| -> String {
                if self.use_thai_shaper {
                    thai_shaper::shape_thai_flexible_tmp(s, self.custom_dictionary)
                } else {
                    s.to_string()
                }
            };
            while let Some((k, e)) = map.next_entry::<String, StreamEntry>()? {
                if e.target.trim().is_empty() || e.target == e.source { continue; }
                match e.kind.as_str() {
                    "static_ui" => if let Some(sk) = k.strip_prefix("static_ui:") {
                        self.payload.static_ui.push((sk.to_string(), fmt_fixed(&e.target)));
                        self.payload.static_ui_flexible.push((sk.to_string(), fmt_flexible(&e.target)));
                    },
                    "startup" => if let Some(ck) = k.strip_prefix("startup:") {
                        self.payload.startup.insert(ck.to_string(), fmt_flexible(&e.target));
                    },
                    _ => {
                        let h = exact_hash_from_key(&k, e.hash);
                        self.payload.gameplay_by_source.insert((h, e.source), fmt_flexible(&e.target));
                    }
                }
            }
            Ok(())
        }
    }
    struct EntriesSeed<'a> {
        payload: &'a mut PatchPayload,
        use_thai_shaper: bool,
        custom_dictionary: &'a [String],
    }
    impl<'de> DeserializeSeed<'de> for EntriesSeed<'_> {
        type Value = ();
        fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
            d.deserialize_map(EntriesVisitor {
                payload: self.payload,
                use_thai_shaper: self.use_thai_shaper,
                custom_dictionary: self.custom_dictionary,
            })
        }
    }
    struct RootVisitor<'a> {
        payload: &'a mut PatchPayload,
        use_thai_shaper: bool,
        custom_dictionary: &'a [String],
    }
    impl<'de> Visitor<'de> for RootVisitor<'_> {
        type Value = ();
        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result { f.write_str("master json root") }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
            while let Some(key) = map.next_key::<String>()? {
                if key == "entries" {
                    map.next_value_seed(EntriesSeed {
                        payload: self.payload,
                        use_thai_shaper: self.use_thai_shaper,
                        custom_dictionary: self.custom_dictionary,
                    })?;
                } else {
                    let _: IgnoredAny = map.next_value()?;
                }
            }
            Ok(())
        }
    }

    let static_ui_en: HashMap<String, String> = master_path
        .parent()
        .map(|p| p.join("static_ui_en_fallback.json"))
        .and_then(|p| fs::read_to_string(p).ok())
        .or_else(|| fs::read_to_string(pack_dir.join("pack").join("static_ui_en_fallback.json")).ok())
        .or_else(|| fs::read_to_string(pack_dir.join("static_ui_en_fallback.json")).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();

    let mut payload = PatchPayload {
        gameplay_by_source: HashMap::with_capacity(65536),
        static_ui: Vec::new(),
        static_ui_flexible: Vec::new(),
        static_ui_en,
        startup: HashMap::new(),
    };
    use std::io::BufRead;
    let f = File::open(master_path).map_err(|e| format!("Failed to open {}: {e}", master_path.display()))?;
    let mut reader = BufReader::with_capacity(256 * 1024, f);
    if reader.fill_buf().map_err(|e| format!("Failed to read {}: {e}", master_path.display()))?.starts_with(&[0xEF, 0xBB, 0xBF]) {
        reader.consume(3);
    }
    let mut de = serde_json::Deserializer::from_reader(reader);
    de.deserialize_map(RootVisitor {
        payload: &mut payload,
        use_thai_shaper,
        custom_dictionary,
    })
        .map_err(|e| format!("Failed to parse {}: {e}", master_path.display()))?;
    Ok(payload)
}

fn load_pack_font_map(
    cfg: &YooAssetConfig,
    pack_dir: &Path,
    master_path: &Path,
) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let mut map = BTreeMap::new();
    let master_dir = master_path.parent().unwrap_or(pack_dir);
    for slot in &cfg.font_slots {
        if map.contains_key(&slot.font_file) {
            continue;
        }
        let segs = validate_safe_rel_path(&slot.font_file)?;
        let rel_norm = segs.join("/");
        let stripped = rel_norm.strip_prefix("pack/").unwrap_or(&rel_norm);
        let file_name = segs.last().map(String::as_str).unwrap_or(&rel_norm);
        let pack_fonts_rel = format!("pack/fonts/{file_name}");
        let fonts_rel = format!("fonts/{file_name}");
        let candidates = [
            safe_stage_path(pack_dir, &slot.font_file)?,
            safe_stage_path(pack_dir, stripped)?,
            safe_stage_path(pack_dir, &pack_fonts_rel)?,
            safe_stage_path(pack_dir, &fonts_rel)?,
            safe_stage_path(master_dir, &fonts_rel)?,
            safe_stage_path(master_dir, &slot.font_file)?,
            safe_stage_path(master_dir, stripped)?,
        ];
        if let Some(found) = candidates.into_iter().find(|p| p.is_file()) {
            let bytes = fs::read(&found)
                .map_err(|e| format!("Failed reading font '{}' for slot '{}': {e}", found.display(), slot.slot_name))?;
            map.insert(slot.font_file.clone(), bytes);
        }
    }
    Ok(map)
}

/// Extracts translations & embedded fonts from a pre-built older binary YooAsset overlay directory
/// (`pack/override/...`) and matches them onto the live game build via `(table_name, row_id)` and `StaticText` keys.
#[allow(clippy::too_many_arguments)]
fn load_overlay_payload_and_fonts(
    cfg: &YooAssetConfig,
    pack_dir: &Path,
    configured_src_lang: &str,
    jp_pool: &VStringPool,
    jp_table_plain: &[u8],
    jp_lang_tables: &BTreeMap<String, u32>,
    key_to_hash: &[u64],
    on_prog: &mut dyn FnMut(f32, &str),
) -> Result<(PatchPayload, BTreeMap<String, Vec<u8>>), String> {
    let ov_root = if pack_dir.join("override").is_dir() {
        pack_dir.join("override")
    } else if pack_dir.join("pack").join("override").is_dir() {
        pack_dir.join("pack").join("override")
    } else {
        pack_dir.to_path_buf()
    };
    let (ov_data_dir, _, _) = locate_unity_data_dir(&ov_root, cfg.data_dir_name.as_deref())
        .ok_or_else(|| format!("Overlay pack '{}' does not contain a YooAsset *_Data folder for cross-build conversion", pack_dir.display()))?;

    on_prog(0.10, "Extracting translations & fonts from older binary overlay pack...");
    let mut payload = PatchPayload {
        gameplay_by_source: HashMap::with_capacity(65536),
        static_ui: Vec::new(),
        static_ui_flexible: Vec::new(),
        static_ui_en: HashMap::new(),
        startup: HashMap::new(),
    };
    let mut font_map: BTreeMap<String, Vec<u8>> = BTreeMap::new();

    // 1. Extract gameplay translations via (table_name, row_id) -> translated text
    let ov_base_mf = YooManifest::parse_file(&find_manifest(&ov_data_dir, &cfg.vstring_package)?)?;
    let ov_stream_mf = YooManifest::parse_file(&find_manifest(&ov_data_dir, &cfg.table_package)?)?;
    let ov_vstring_path = load_vstring_pack_path(&ov_data_dir, &ov_base_mf, &cfg.vstring_package, cfg.vstring_path_key)?;
    let ov_pool = VStringPool::parse(mmap_codec::decode_file(&ov_vstring_path)?)?;

    let (_, ov_t_pack) = ov_stream_mf
        .find_asset_by_path(&ov_pool, &cfg.table_asset_path)
        .ok_or_else(|| format!("Overlay table asset '{}' not found", cfg.table_asset_path))?;
    let ov_table_path = YooManifest::resolve_pack_file_path(&ov_data_dir, &cfg.table_package, &ov_t_pack.name, true)
        .ok_or_else(|| format!("Missing overlay table pack {}", ov_t_pack.name))?;
    let ov_table_plain = mmap_codec::decode_file(&ov_table_path)?;
    let ov_table_idx = language_table::read_index(&ov_table_plain)?;
    let (_, ov_lang_tables) = resolve_table_lang_key(&ov_table_idx.lang_tables, configured_src_lang)?;

    let mut ov_rows: HashMap<(&str, i64), String> = HashMap::with_capacity(65536);
    for (t_name, &phys_off) in ov_lang_tables {
        for r in language_table::read_rows(&ov_table_plain, phys_off)? {
            if let Some(txt) = ov_pool.get_string(r.vstring_key as i32) {
                if !txt.trim().is_empty() {
                    ov_rows.insert((t_name.as_str(), r.id), txt);
                }
            }
        }
    }

    let mut matched_gameplay = 0usize;
    for (t_name, &phys_off) in jp_lang_tables {
        for r in language_table::read_rows(jp_table_plain, phys_off)? {
            let Some(ov_txt) = ov_rows.get(&(t_name.as_str(), r.id)) else { continue; };
            let key_i32 = r.vstring_key as i32;
            let Some(src_txt) = jp_pool.get_string(key_i32) else { continue; };
            if ov_txt != &src_txt && !src_txt.starts_with("Assets/") {
                let h = key_to_hash.get(key_i32 as usize).copied().unwrap_or(0);
                payload.gameplay_by_source.entry((h, src_txt)).or_insert_with(|| {
                    matched_gameplay += 1;
                    ov_txt.clone()
                });
            }
        }
    }
    drop(ov_rows);

    // 2. Best-effort extract StaticText + embedded Font bytes from overlay default_package & static_package
    if let Ok(ov_def_path) = find_manifest(&ov_data_dir, &cfg.default_package) {
        if let Ok(ov_def_mf) = YooManifest::parse_file(&ov_def_path) {
            let ov_st_path = auto_resolve_static_text_path(cfg, configured_src_lang, &ov_def_mf, None, &ov_pool);
            let mut targets = cfg.target_default_paths(&ov_st_path);
            if !ov_st_path.is_empty() && !targets.iter().any(|t| t.eq_ignore_ascii_case(&ov_st_path)) {
                targets.push(ov_st_path.clone());
            }
            let target_refs: Vec<&str> = targets.iter().map(String::as_str).collect();
            let mut seen_static_keys: HashSet<String> = HashSet::new();
            for seg in find_default_package_segments(&cfg.default_package, &ov_data_dir, &ov_def_mf, None, &ov_pool, &target_refs) {
                if let Ok(raw) = fs::read(&seg.pack_path) {
                    if let Some(seg_slice) = seg.offset.checked_add(seg.size).and_then(|end| raw.get(seg.offset..end)) {
                        if let Ok(mut ub) = unity_bundle::unpack_readonly(seg_slice) {
                            if let Some(node) = ub.nodes.first_mut() {
                                if let Ok(doc) = serialized_file::SerializedFileDoc::parse(std::mem::take(&mut node.data)) {
                                    if cfg.is_static_text_asset(&ov_st_path, &seg.asset_path) {
                                        for st in doc.objects.iter().filter(|o| o.class_id == 114) {
                                            if let Ok(pairs) = serialized_file::read_static_text_pairs(&st.data) {
                                                for (k, v) in pairs {
                                                    if !v.trim().is_empty() && seen_static_keys.insert(k.clone()) {
                                                        payload.static_ui.push((k.clone(), v.clone()));
                                                        payload.static_ui_flexible.push((k, v));
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    for fobj in doc.objects.iter().filter(|o| o.class_id == 128) {
                                        if let Some((fname, fbytes)) = serialized_file::extract_font_data(&fobj.data) {
                                            if fbytes.len() <= 12 * 1024 * 1024 {
                                                if let Some(ff) = cfg.font_file_for_asset_path(&seg.asset_path).or_else(|| cfg.font_file_for_slot_name(&fname)) {
                                                    font_map.entry(ff.to_string()).or_insert(fbytes);
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    if font_map.len() < cfg.font_slots.len() {
        let st_dir = ov_data_dir.join(".res").join(&cfg.static_package).join("BundleFiles");
        if let Ok(rd) = fs::read_dir(&st_dir) {
            for ent in rd.flatten() {
                let p = ent.path();
                if p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("r") {
                    if let Ok(raw) = fs::read(&p) {
                        if let Ok(mut ub) = unity_bundle::unpack_readonly(&raw) {
                            if let Some(node) = ub.nodes.first_mut() {
                                if let Ok(doc) = serialized_file::SerializedFileDoc::parse(std::mem::take(&mut node.data)) {
                                    for fobj in doc.objects.iter().filter(|o| o.class_id == 128) {
                                        if let Some((fname, fbytes)) = serialized_file::extract_font_data(&fobj.data) {
                                            if fbytes.len() <= 12 * 1024 * 1024 {
                                                if let Some(ff) = cfg.font_file_for_slot_name(&fname) {
                                                    font_map.entry(ff.to_string()).or_insert(fbytes);
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    on_prog(
        0.20,
        &format!(
            "Overlay conversion extracted {matched_gameplay} gameplay, {} static UI strings & {} font(s).",
            payload.static_ui.len(),
            font_map.len()
        ),
    );
    if matched_gameplay == 0 && payload.static_ui.is_empty() && font_map.is_empty() {
        return Err("No matching translations or fonts could be extracted from the older overlay pack".into());
    }
    Ok((payload, font_map))
}

/// Builds YooAsset 2.3.1 patched files strictly into `out_dir/<data_dir_name>/...`
/// without ever writing to `game_dir`. Supports semantic in-place manifest patching
/// (unlocking 100% FlexibleSlot `static_ui`), TMP font-metric calibration, PNG texture recipes,
/// and `--dry-run` pre-flight validation.
#[allow(dead_code)]
pub fn build_patch(
    game_dir: &Path,
    pack_dir: &Path,
    master_path: Option<&Path>,
    out_dir: &Path,
    lang_code: &str,
    driver_config_path: Option<&Path>,
    on_prog: &mut dyn FnMut(f32, &str),
) -> Result<(usize, usize), String> {
    build_patch_with_opts(game_dir, pack_dir, master_path, out_dir, lang_code, driver_config_path, false, on_prog)
}

#[allow(clippy::too_many_arguments)]
pub fn build_patch_with_opts(
    game_dir: &Path,
    pack_dir: &Path,
    master_path: Option<&Path>,
    out_dir: &Path,
    lang_code: &str,
    driver_config_path: Option<&Path>,
    dry_run: bool,
    on_prog: &mut dyn FnMut(f32, &str),
) -> Result<(usize, usize), String> {
    let cfg = YooAssetConfig::load_optional(driver_config_path)?;
    let (data_dir, _, data_rel_prefix) = locate_unity_data_dir(game_dir, cfg.data_dir_name.as_deref())
        .ok_or_else(|| format!("Cannot locate YooAsset *_Data folder inside {}", game_dir.display()))?;
    let stage_data_root = if data_rel_prefix.as_os_str().is_empty() {
        out_dir.to_path_buf()
    } else {
        out_dir.join(&data_rel_prefix)
    };
    if !dry_run {
        fs::create_dir_all(&stage_data_root)
            .map_err(|e| format!("Failed creating staged data dir {}: {e}", stage_data_root.display()))?;
    }

    let use_thai_shaper = cfg
        .use_thai_shaper
        .unwrap_or_else(|| lang_code.eq_ignore_ascii_case("th"));
    let configured_src_lang = cfg.effective_source_lang(None);

    on_prog(0.05, &format!("Loading {} translation source & YooAsset 2.3.1 manifests...", lang_code.to_uppercase()));
    let master_dir = master_path.and_then(|p| p.parent()).unwrap_or(pack_dir);
    let explicit_keys = resolve_explicit_keys_path(&cfg, &[pack_dir, master_dir, &data_dir, game_dir])?;
    mmap_codec::configure_for_game_dir(
        &data_dir,
        explicit_keys.as_deref(),
        cfg.mmap_header_sha256.as_deref(),
    )?;

    let raw_base_mf = YooManifest::parse_file(&find_manifest(&data_dir, &cfg.vstring_package)?)?;
    let raw_stream_mf = YooManifest::parse_file(&find_manifest(&data_dir, &cfg.table_package)?)?;
    let default_upd_mf_path = find_manifest(&data_dir, &cfg.default_package)?;
    let default_upd_mf = YooManifest::parse_file(&default_upd_mf_path)?;
    let default_builtin_mf_path = YooManifest::find_builtin_manifest_path(&data_dir, &cfg.default_package);
    let default_builtin_mf = default_builtin_mf_path
        .as_deref()
        .map(YooManifest::parse_file)
        .transpose()?;
    let static_mf_path = find_manifest(&data_dir, &cfg.static_package)?;
    let static_mf = YooManifest::parse_file(&static_mf_path)?;

    let texture_recipes = crate::yoo_textures::load_recipes(pack_dir)?;

    let jp_vstring_path = load_vstring_pack_path(&data_dir, &raw_base_mf, &cfg.vstring_package, cfg.vstring_path_key)?;
    let errs = raw_base_mf.verify_pack_file(&jp_vstring_path)?;
    if !errs.is_empty() {
        return Err(format!("Original vstring verification failed: {}", errs.join("; ")));
    }
    let (vstring_plain, vstring_header, vstring_orig_crc) = mmap_codec::decode_file_with_meta(&jp_vstring_path)?;
    let jp_pool = VStringPool::parse(vstring_plain)?;

    let (_, t_pack) = raw_stream_mf
        .find_asset_by_path(&jp_pool, &cfg.table_asset_path)
        .ok_or_else(|| format!("Table asset '{}' not found", cfg.table_asset_path))?;
    let jp_table_path = YooManifest::resolve_pack_file_path(&data_dir, &cfg.table_package, &t_pack.name, true)
        .ok_or_else(|| format!("Missing {}", t_pack.name))?;
    let errs = raw_stream_mf.verify_pack_file(&jp_table_path)?;
    if !errs.is_empty() {
        return Err(format!("Original table verification failed: {}", errs.join("; ")));
    }

    let static_pack = static_mf
        .packs
        .iter()
        .max_by_key(|p| p.size)
        .ok_or_else(|| "No packs in static_package".to_string())?;
    let jp_static_path = YooManifest::resolve_pack_file_path(&data_dir, &cfg.static_package, &static_pack.name, false)
        .ok_or_else(|| format!("Missing {}", static_pack.name))?;

    let jp_table_plain = mmap_codec::decode_file(&jp_table_path)?;
    let jp_table_idx = language_table::read_index(&jp_table_plain)?;
    let (eff_table_lang, jp_lang_tables) = resolve_table_lang_key(&jp_table_idx.lang_tables, &configured_src_lang)?;
    let eff_table_lang = eff_table_lang.to_string();
    let key_to_hash = jp_pool.build_key_to_hash_vec();

    let (mut payload, font_map) = if let Some(mp) = master_path.filter(|p| p.is_file()) {
        (load_master_payload(pack_dir, mp, use_thai_shaper, &cfg.custom_dictionary)?, load_pack_font_map(&cfg, pack_dir, mp)?)
    } else {
        load_overlay_payload_and_fonts(
            &cfg,
            pack_dir,
            &configured_src_lang,
            &jp_pool,
            &jp_table_plain,
            jp_lang_tables,
            &key_to_hash,
            on_prog,
        )?
    };

    let resolved_static_text = auto_resolve_static_text_path(
        &cfg,
        &configured_src_lang,
        &default_upd_mf,
        default_builtin_mf.as_ref(),
        &jp_pool,
    );

    struct SegTask {
        asset_path: String,
        pack_name: String,
        offset: usize,
        size: usize,
        is_update: bool,
    }
    let mut pack_plans: BTreeMap<String, Vec<SegTask>> = BTreeMap::new();
    let mut targets = cfg.target_default_paths(&resolved_static_text);
    for rec in &texture_recipes {
        if !targets.iter().any(|t| t.eq_ignore_ascii_case(&rec.asset_path)) {
            targets.push(rec.asset_path.clone());
        }
    }
    let target_refs: Vec<&str> = targets.iter().map(String::as_str).collect();
    for seg in find_default_package_segments(
        &cfg.default_package,
        &data_dir,
        &default_upd_mf,
        default_builtin_mf.as_ref(),
        &jp_pool,
        &target_refs,
    ) {
        let rel = rel_path_slash(&data_dir, &seg.pack_path)?;
        pack_plans.entry(rel).or_default().push(SegTask {
            asset_path: seg.asset_path,
            pack_name: seg.pack_name,
            offset: seg.offset,
            size: seg.size,
            is_update: seg.is_update,
        });
    }

    if dry_run {
        on_prog(0.55, "Dry-run: validating texture recipes & patch plan (zero writes)...");
        for rec in &texture_recipes {
            let mut found_tex = false;
            for (rel_pack, segs) in &pack_plans {
                for seg in segs {
                    if !seg.asset_path.eq_ignore_ascii_case(&rec.asset_path) {
                        continue;
                    }
                    let orig_pack_path = safe_stage_path(&data_dir, rel_pack)?;
                    let raw = fs::read(&orig_pack_path).map_err(|e| e.to_string())?;
                    let seg_end = seg
                        .offset
                        .checked_add(seg.size)
                        .ok_or_else(|| format!("Dry-run segment range overflow in {}", seg.pack_name))?;
                    let seg_slice = raw
                        .get(seg.offset..seg_end)
                        .ok_or_else(|| format!("Dry-run segment range out of bounds in {}", seg.pack_name))?;
                    let mut ub = unity_bundle::unpack_readonly(seg_slice)?;
                    let node0 = ub
                        .nodes
                        .first_mut()
                        .ok_or_else(|| format!("Empty UnityFS bundle in {}", seg.pack_name))?;
                    let doc = serialized_file::SerializedFileDoc::parse(std::mem::take(&mut node0.data))?;
                    for obj in doc.objects.iter().filter(|o| o.class_id == 28) {
                        if let Some(ref want_name) = rec.object_name {
                            if !obj.name.is_empty() && !obj.name.eq_ignore_ascii_case(want_name) {
                                continue;
                            }
                        }
                        let ress = ub.nodes.iter().skip(1).find(|n| n.name.ends_with(".resS")).map(|n| n.data.as_slice());
                        let _ = crate::yoo_textures::prepare_texture_patch(rec, &obj.data, ress)?;
                        found_tex = true;
                    }
                }
            }
            if !found_tex {
                return Err(format!("Dry-run failed: Texture2D asset '{}' not found in default_package", rec.asset_path));
            }
        }
        let planned_files = 1 + pack_plans.len() + usize::from(!payload.startup.is_empty()) + usize::from(!payload.static_ui_flexible.is_empty()) * 2;
        let planned_strings = payload.gameplay_by_source.len() + payload.static_ui_flexible.len() + payload.startup.len();
        on_prog(1.0, &format!("Dry-run OK: {planned_files} file(s), {planned_strings} strings, {} texture recipe(s) validated.", texture_recipes.len()));
        return Ok((planned_files, planned_strings));
    }

    let rel_vstring = rel_path_slash(&data_dir, &jp_vstring_path)?;
    let rel_table = rel_path_slash(&data_dir, &jp_table_path)?;
    let rel_static = rel_path_slash(&data_dir, &jp_static_path)?;
    let rel_res_assets = "resources.assets".to_string();
    let patch_res_assets = !payload.startup.is_empty()
        && !cfg.startup_resources_asset.is_empty()
        && data_dir.join(&rel_res_assets).is_file();

    let mut staged_count = 0usize;
    let mut save_staged = |rel: &str, bytes: &[u8]| -> Result<PathBuf, String> {
        let sp = safe_stage_path(&stage_data_root, rel)?;
        write_staged_atomic(&sp, bytes)?;
        staged_count += 1;
        Ok(sp)
    };

    // 1. VStringPool (In-Place String Reclamation) + Language Table
    on_prog(0.25, "[1/4] Rebuilding VStringPool & language table (CRC32-preserving)...");

    let mut protected_keys: HashSet<i32> = [0, cfg.vstring_path_key].into_iter().collect();
    for mf in [&raw_base_mf, &raw_stream_mf, &default_upd_mf, &static_mf] {
        protected_keys.extend(mf.assets.iter().map(|a| a.path_key));
    }
    if let Some(ref b_mf) = default_builtin_mf {
        protected_keys.extend(b_mf.assets.iter().map(|a| a.path_key));
    }

    let mut in_place_replacements: HashMap<i32, String> = HashMap::new();
    let mut additions: Vec<(String, u64)> = Vec::new();
    let mut added_lookup: HashMap<(u64, String), u32> = HashMap::new();
    let mut table_replacements: HashMap<String, HashMap<i64, u32>> = HashMap::new();

    let mut intern_target = |hash: u64, target: String| -> u32 {
        if let Some(k) = jp_pool.lookup(hash, Some(&target)) {
            return k as u32;
        }
        let tok = (hash, target);
        if let Some(&nk) = added_lookup.get(&tok) {
            return nk;
        }
        let nk = (jp_pool.count + additions.len()) as u32;
        additions.push((tok.1.clone(), hash));
        added_lookup.insert(tok, nk);
        nk
    };

    let mut matched_rows_total = 0usize;
    for (t_name, &phys_off) in jp_lang_tables {
        if payload.gameplay_by_source.is_empty() {
            continue;
        }
        let mut rep_map = HashMap::new();
        for r in language_table::read_rows(&jp_table_plain, phys_off)? {
            let key_i32 = r.vstring_key as i32;
            if let Some(src_text) = jp_pool.get_string(key_i32) {
                let h = key_to_hash.get(key_i32 as usize).copied().unwrap_or(0);
                if let Some(tgt) = payload.gameplay_by_source.get(&(h, src_text.clone())) {
                    matched_rows_total += 1;
                    if !protected_keys.contains(&key_i32) && !src_text.starts_with("Assets/") {
                        in_place_replacements
                            .entry(key_i32)
                            .or_insert_with(|| tgt.clone());
                    } else {
                        rep_map.insert(r.id, intern_target(h, tgt.clone()));
                    }
                }
            }
        }
        if !rep_map.is_empty() {
            table_replacements.insert(t_name.clone(), rep_map);
        }
    }
    drop(key_to_hash);
    drop(protected_keys);
    drop(added_lookup);
    payload.gameplay_by_source.clear();
    payload.gameplay_by_source.shrink_to_fit();

    if !table_replacements.is_empty() {
        let jp_table_orig_enc = fs::read(&jp_table_path).map_err(|e| e.to_string())?;
        let tbl_res = language_table::patch_table_with_crc(
            &jp_table_orig_enc,
            &jp_table_plain,
            &table_replacements,
            &eff_table_lang,
        )?;
        let sp_t = save_staged(&rel_table, &tbl_res.encrypted_bytes)?;
        let errs = raw_stream_mf.verify_pack_file(&sp_t)?;
        if !errs.is_empty() {
            return Err(format!("Staged table failed verification: {}", errs.join("; ")));
        }
        on_prog(
            0.38,
            &format!(
                "Language table: replaced {}/{} rows, CRC32={:08x} OK",
                tbl_res.replaced_rows, tbl_res.total_rows, tbl_res.original_crc32
            ),
        );
    }
    drop(jp_table_idx);
    drop(jp_table_plain);
    drop(table_replacements);

    let reclaimed_cnt = in_place_replacements.len();
    let pool_res = vstring_pool::rebuild_fixed_size_owned(
        vstring_orig_crc,
        &vstring_header,
        jp_pool,
        &in_place_replacements,
        &additions,
    )?;
    drop(in_place_replacements);
    drop(additions);
    let sp_v = save_staged(&rel_vstring, &pool_res.encrypted_bytes)?;
    let added_cnt = pool_res.added_string_count;
    let pool_crc = pool_res.original_crc32;
    drop(pool_res);
    let errs = raw_base_mf.verify_pack_file(&sp_v)?;
    if !errs.is_empty() {
        return Err(format!("Staged vstring failed verification: {}", errs.join("; ")));
    }
    drop(raw_base_mf);
    drop(raw_stream_mf);
    on_prog(
        0.52,
        &format!(
            "VStringPool: reclaimed {reclaimed_cnt} keys ({matched_rows_total} rows), +{added_cnt} appended, CRC32={pool_crc:08x} OK"
        ),
    );

    let mut total_strings = reclaimed_cnt + added_cnt;

    // 2. resources.assets + static_package
    on_prog(0.60, "[2/4] Patching startup CSV & static package fonts...");
    if patch_res_assets {
        let res_raw = fs::read(data_dir.join(&rel_res_assets)).map_err(|e| e.to_string())?;
        let orig_len = res_raw.len();
        let mut res_doc = serialized_file::SerializedFileDoc::parse(res_raw)?;
        if let Some(obj) = res_doc
            .objects
            .iter_mut()
            .find(|o| o.class_id == 49 && o.name == cfg.startup_resources_asset)
        {
            let csv = serialized_file::read_text_asset_script(&obj.data)?;
            let (patched, _, rep) = csv_lang::patch_built_in_lang_csv_for(&csv, &configured_src_lang, &payload.startup)?;
            if rep > 0 {
                obj.data = serialized_file::build_text_asset(&obj.name, &patched);
                match res_doc.save(Some(orig_len)) {
                    Ok(saved) => {
                        save_staged(&rel_res_assets, &saved)?;
                        total_strings += rep;
                    }
                    Err(e) => {
                        on_prog(
                            0.62,
                            &format!("Warning: skipped staging {rel_res_assets} (fixed-size save failed): {e}"),
                        );
                    }
                }
            }
        }
    }

    {
        let jp_static_orig = fs::read(&jp_static_path).map_err(|e| e.to_string())?;
        let mut static_bundle = unity_bundle::unpack(&jp_static_orig)?;
        let static_node0 = static_bundle
            .nodes
            .first_mut()
            .ok_or_else(|| format!("Empty UnityFS bundle in {}", static_pack.name))?;
        let mut static_doc =
            serialized_file::SerializedFileDoc::parse(std::mem::take(&mut static_node0.data))?;
        let mut static_dirty = false;
        if !payload.startup.is_empty() && !cfg.startup_static_asset.is_empty() {
            if let Some(obj) = static_doc
                .objects
                .iter_mut()
                .find(|o| o.class_id == 49 && o.name == cfg.startup_static_asset)
            {
                let csv = serialized_file::read_text_asset_script(&obj.data)?;
                let (patched, _, rep) =
                    csv_lang::patch_built_in_lang_csv_for(&csv, &configured_src_lang, &payload.startup)?;
                if rep > 0 {
                    obj.data = serialized_file::build_text_asset(&obj.name, &patched);
                    total_strings += rep;
                    static_dirty = true;
                }
            }
        }
        if !font_map.is_empty() {
            for f_obj in static_doc.objects.iter_mut().filter(|o| o.class_id == 128) {
                let base_slot = f_obj.name.strip_suffix("_origin").unwrap_or(&f_obj.name);
                if let Some(font_file) = cfg.font_file_for_slot_name(base_slot) {
                    if let Some(bytes) = font_map.get(font_file) {
                        f_obj.data = serialized_file::replace_font_data(&f_obj.data, bytes)?;
                        static_dirty = true;
                    }
                }
            }
            for sdf_obj in static_doc.objects.iter_mut().filter(|o| {
                o.class_id == 114
                    && matches!(o.name.as_str(), "sdf_a00" | "sdf_b00" | "sdf_c00" | "ast_b00_origin_SDF")
            }) {
                if let Ok(cleared) = serialized_file::clear_tmp_character_table(&sdf_obj.data) {
                    sdf_obj.data = cleared;
                    static_dirty = true;
                }
                if let Some(metrics) = cfg.font_metrics_for_slot(&sdf_obj.name) {
                    sdf_obj.data = serialized_file::patch_tmp_face_info(&sdf_obj.data, metrics)?;
                    static_dirty = true;
                }
            }
        }
        if static_dirty {
            static_bundle.nodes[0].data = static_doc.save(None)?;
            drop(static_doc);
            if let Ok(new_static) = unity_bundle::repack_fixed_slot_opts(&static_bundle, &jp_static_orig, 131072, false, false, true) {
                drop(static_bundle);
                drop(jp_static_orig);
                let sp_s = save_staged(&rel_static, &new_static)?;
                drop(new_static);
                let errs = static_mf.verify_pack_file(&sp_s)?;
                if !errs.is_empty() {
                    return Err(format!("Staged static_package failed verification: {}", errs.join("; ")));
                }
            } else {
                let new_static = unity_bundle::repack_flexible(&static_bundle, 131072, true)?;
                drop(static_bundle);
                drop(jp_static_orig);
                let new_crc = crc32::compute(&new_static);
                let new_len = new_static.len() as i64;
                let sp_s = save_staged(&rel_static, &new_static)?;
                drop(new_static);
                if let Some(p_idx) = static_mf.packs.iter().position(|p| p.name.eq_ignore_ascii_case(&static_pack.name)) {
                    let bundles: Vec<BundleManifestUpdate> = static_mf
                        .bundles
                        .iter()
                        .enumerate()
                        .filter(|(_, b)| b.pack_id as usize == p_idx)
                        .map(|(idx, _)| BundleManifestUpdate { bundle_index: idx, offset: 0, size: new_len, crc: new_crc })
                        .collect();
                    let upd = PackManifestUpdate {
                        pack_name: static_pack.name.clone(),
                        size: new_len,
                        crc: new_crc,
                        hash0: None,
                        hash1: None,
                        bundles,
                    };
                    let raw_smf = fs::read(&static_mf_path).map_err(|e| e.to_string())?;
                    let (patched_smf, md5_hex) = YooManifest::patch_manifest_in_place(&raw_smf, &[upd])?;
                    let rel_smf = rel_path_slash(&data_dir, &static_mf_path)?;
                    let rel_shash = rel_smf.trim_end_matches(".bytes").to_string() + ".hash";
                    save_staged(&rel_smf, &patched_smf)?;
                    save_staged(&rel_shash, md5_hex.as_bytes())?;
                    let parsed_smf = YooManifest::parse(&patched_smf)?;
                    let errs = parsed_smf.verify_pack_file(&sp_s)?;
                    if !errs.is_empty() {
                        return Err(format!("Staged static_package (manifest-patched) failed verification: {}", errs.join("; ")));
                    }
                }
            }
        }
    }
    drop(static_mf);

    // 3. default_package fonts, TMP SDFs, textures, and StaticText (2-worker bounded scope)
    on_prog(0.72, "[3/4] Patching default_package fonts, TMP SDFs, textures, and StaticText...");
    struct WorkerPackResult {
        did_stage: bool,
        rep_cnt: usize,
        logs: Vec<String>,
        staged_path: Option<PathBuf>,
        upd_manifest_update: Option<PackManifestUpdate>,
        builtin_manifest_update: Option<PackManifestUpdate>,
    }
    let plan_items: Vec<(&String, &Vec<SegTask>)> = pack_plans.iter().collect();
    let worker_results: Result<Vec<WorkerPackResult>, String> = std::thread::scope(|scope| {
        let mut all_out = Vec::with_capacity(plan_items.len());
        for chunk in plan_items.chunks(2) {
            let mut handles = Vec::with_capacity(chunk.len());
            for &(rel_pack, segs) in chunk {
                let data_dir_r = &data_dir;
                let stage_dir_r = &stage_data_root;
                let cfg_r = &cfg;
                let st_path_r = resolved_static_text.as_str();
                let font_map_r = &font_map;
                let payload_r = &payload;
                let tex_recipes_r = &texture_recipes;
                let upd_mf_r = &default_upd_mf;
                let bi_mf_r = default_builtin_mf.as_ref();
                handles.push(scope.spawn(move || -> Result<WorkerPackResult, String> {
                    let mut logs = Vec::new();
                    let mut st_replaced_here = 0usize;
                    let orig_pack_path = safe_stage_path(data_dir_r, rel_pack)?;
                    let orig_pack = fs::read(&orig_pack_path).map_err(|e| e.to_string())?;
                    let mut out_pack = orig_pack.clone();
                    let mut has_upd = false;
                    let mut has_builtin = false;
                    let mut pack_dirty = false;
                    let mut needs_manifest_patch = false;
                    let pack_name = segs.first().map(|s| s.pack_name.clone()).unwrap_or_default();
                    let mut flex_replacements: HashMap<usize, Vec<u8>> = HashMap::new();

                    for seg in segs {
                        if seg.is_update { has_upd = true; } else { has_builtin = true; }
                        let seg_end = seg
                            .offset
                            .checked_add(seg.size)
                            .ok_or_else(|| format!("Segment range overflow in {}", seg.pack_name))?;
                        let orig_seg = orig_pack
                            .get(seg.offset..seg_end)
                            .ok_or_else(|| format!("Segment range out of bounds in {}", seg.pack_name))?
                            .to_vec();
                        let mut ub = unity_bundle::unpack(&orig_seg)?;
                        let node0 = ub
                            .nodes
                            .first_mut()
                            .ok_or_else(|| format!("Empty UnityFS bundle in {}", seg.pack_name))?;
                        let mut cab_doc = serialized_file::SerializedFileDoc::parse(std::mem::take(&mut node0.data))?;
                        let ap = seg.asset_path.as_str();
                        let mut already_packed: Option<(Vec<u8>, bool)> = None;
                        let mut seg_dirty = false;

                        if let Some(font_file) = cfg_r.font_file_for_asset_path(ap) {
                            if let Some(bytes) = font_map_r.get(font_file) {
                                if let Some(f) = cab_doc.objects.iter_mut().find(|o| o.class_id == 128) {
                                    f.data = serialized_file::replace_font_data(&f.data, bytes)?;
                                    seg_dirty = true;
                                }
                            }
                        } else if cfg_r.is_sdf_asset(ap) && !font_map_r.is_empty() {
                            if let Some(sdf) = cab_doc.objects.iter_mut().find(|o| o.class_id == 114) {
                                sdf.data = serialized_file::clear_tmp_character_table(&sdf.data)?;
                                if let Some(metrics) = cfg_r.font_metrics_for_slot(ap).or_else(|| cfg_r.font_metrics_for_slot(&sdf.name)) {
                                    sdf.data = serialized_file::patch_tmp_face_info(&sdf.data, metrics)?;
                                }
                                seg_dirty = true;
                            }
                        } else if cfg_r.is_static_text_asset(st_path_r, ap) && !payload_r.static_ui.is_empty() {
                            if let Some(st_idx) = cab_doc.objects.iter().position(|o| o.class_id == 114) {
                                let orig_st_data = cab_doc.objects[st_idx].data.clone();
                                let orig_pairs = serialized_file::read_static_text_pairs(&orig_st_data)?;

                                // CP-6A Primary Path: 100% FlexibleSlot Thai rendering + semantic in-place manifest patching
                                let mut full_map: HashMap<String, String> = payload_r.static_ui_en.clone();
                                let mut target_applied = 0usize;
                                for (k, v) in &payload_r.static_ui_flexible {
                                    if orig_pairs.contains_key(k) {
                                        full_map.insert(k.clone(), v.clone());
                                        target_applied += 1;
                                    }
                                }
                                let (patched_st, total_keys, rep) =
                                    serialized_file::patch_static_text_pairs(&orig_st_data, &full_map)?;
                                cab_doc.objects[st_idx].data = patched_st;
                                ub.nodes[0].data = cab_doc.save(None)?;
                                let single_blk = ub.nodes[0].data.len().max(131072);

                                if let Ok(flex_packed) = unity_bundle::repack_flexible(&ub, single_blk, true) {
                                    st_replaced_here += target_applied.max(rep);
                                    logs.push(format!(
                                        "StaticText (FlexibleSlot + Manifest Patch): {target_applied}/{total_keys} ({rep} modified, {} -> {} bytes)",
                                        orig_seg.len(),
                                        flex_packed.len()
                                    ));
                                    already_packed = Some((flex_packed, true));
                                    seg_dirty = true;
                                } else {
                                    // FixedSlot fallback when flexible repack is unavailable
                                    let mut ranked: Vec<(u8, isize, String, String)> = payload_r
                                        .static_ui
                                        .iter()
                                        .filter_map(|(k, v)| {
                                            let ov = orig_pairs.get(k)?;
                                            let compact = v.replace('\u{200b}', "");
                                            if compact == *ov { return None; }
                                            let base = payload_r.static_ui_en.get(k).unwrap_or(ov);
                                            let tier: u8 = if ov.starts_with("jp") || ov.len() > 120 { 1 } else { 0 };
                                            Some((tier, compact.len() as isize - base.len() as isize, k.clone(), compact))
                                        })
                                        .collect();
                                    ranked.sort_by_key(|(tier, delta, _, _)| (*tier, *delta));

                                    let mut try_pack = |count: usize, optimal: bool| -> Result<Option<(usize, usize, Vec<u8>)>, String> {
                                        let mut sub_map: HashMap<String, String> = payload_r.static_ui_en.clone();
                                        for (_, _, k, v) in ranked.iter().take(count) {
                                            sub_map.insert(k.clone(), v.clone());
                                        }
                                        let (patched_st, _, rep) =
                                            serialized_file::patch_static_text_pairs(&orig_st_data, &sub_map)?;
                                        cab_doc.objects[st_idx].data = patched_st;
                                        ub.nodes[0].data = cab_doc.save(None)?;
                                        let single_blk = ub.nodes[0].data.len().max(131072);
                                        Ok(unity_bundle::repack_fixed_slot_opts(&ub, &orig_seg, single_blk, optimal, false, false)
                                            .ok()
                                            .map(|packed| (count, rep, packed)))
                                    };

                                    let mut best_packed: Option<(usize, usize, Vec<u8>)> = None;
                                    let (mut lo, mut hi) = (0usize, ranked.len());
                                    if let Some(all_fast) = try_pack(ranked.len(), false)? {
                                        best_packed = Some(all_fast);
                                        lo = ranked.len() + 1;
                                    } else {
                                        let (mut flo, mut fhi) = (0usize, ranked.len());
                                        while flo <= fhi {
                                            let mid = (flo + fhi) / 2;
                                            if let Some(hit) = try_pack(mid, false)? {
                                                best_packed = Some(hit);
                                                lo = mid + 1;
                                                flo = mid + 1;
                                            } else if mid == 0 {
                                                break;
                                            } else {
                                                fhi = mid - 1;
                                            }
                                        }
                                    }
                                    while lo <= hi {
                                        let mid = (lo + hi) / 2;
                                        if let Some(hit) = try_pack(mid, true)? {
                                            best_packed = Some(hit);
                                            lo = mid + 1;
                                        } else if mid == 0 {
                                            break;
                                        } else {
                                            hi = mid - 1;
                                        }
                                    }
                                    if let Some((th_cnt, rep, packed)) = best_packed {
                                        let mut sub_map: HashMap<String, String> = payload_r.static_ui_en.clone();
                                        for (_, _, k, v) in ranked.iter().take(th_cnt) { sub_map.insert(k.clone(), v.clone()); }
                                        let (patched_st, _, _) = serialized_file::patch_static_text_pairs(&orig_st_data, &sub_map)?;
                                        cab_doc.objects[st_idx].data = patched_st;
                                        ub.nodes[0].data = cab_doc.save(None)?;
                                        let nr = vec![(0i64, ub.nodes[0].data.len() as i64, ub.nodes[0].flags, ub.nodes[0].name.clone())];
                                        unity_bundle::verify_repacked_roundtrip(&packed, &ub.nodes[0].data, &nr)?;
                                        st_replaced_here += rep;
                                        logs.push(format!("StaticText (FixedSlot fallback): {th_cnt} target + {} fallback ({rep}/{})", rep.saturating_sub(th_cnt), orig_pairs.len()));
                                        already_packed = Some((packed, false));
                                        seg_dirty = true;
                                    }
                                }
                            }
                        }

                        // Declarative PNG Texture Recipes (CP-7)
                        for rec in tex_recipes_r.iter().filter(|r| r.asset_path.eq_ignore_ascii_case(ap)) {
                            for obj in cab_doc.objects.iter_mut().filter(|o| o.class_id == 28) {
                                if let Some(ref want_name) = rec.object_name {
                                    if !obj.name.is_empty() && !obj.name.eq_ignore_ascii_case(want_name) {
                                        continue;
                                    }
                                }
                                let ress_slice = ub.nodes.iter().skip(1).find(|n| n.name.ends_with(".resS")).map(|n| n.data.as_slice());
                                match crate::yoo_textures::prepare_texture_patch(rec, &obj.data, ress_slice)? {
                                    crate::yoo_textures::TexturePatchTarget::Inline { start, end, bytes } => {
                                        let dst = obj.data.get_mut(start..end).ok_or_else(|| {
                                            format!("Inline texture range out of bounds for {}", rec.asset_path)
                                        })?;
                                        if dst.len() != bytes.len() {
                                            return Err(format!("Inline texture size mismatch for {}", rec.asset_path));
                                        }
                                        dst.copy_from_slice(&bytes);
                                        already_packed = None;
                                        seg_dirty = true;
                                    }
                                    crate::yoo_textures::TexturePatchTarget::Stream { stream_path, offset, bytes } => {
                                        let want = stream_path.rsplit('/').next().unwrap_or(&stream_path);
                                        let Some(node) = ub.nodes.iter_mut().find(|n| n.name.eq_ignore_ascii_case(want)) else {
                                            return Err(format!("Missing resS node '{want}' for texture {}", rec.asset_path));
                                        };
                                        let end = offset.checked_add(bytes.len()).ok_or_else(|| {
                                            format!("Texture stream range overflow for {}", rec.asset_path)
                                        })?;
                                        let dst = node.data.get_mut(offset..end).ok_or_else(|| {
                                            format!("Texture stream range out of bounds in '{want}' for {}", rec.asset_path)
                                        })?;
                                        dst.copy_from_slice(&bytes);
                                        already_packed = None;
                                        seg_dirty = true;
                                    }
                                }
                            }
                        }

                        if seg_dirty {
                            let (new_seg, is_flex) = match already_packed {
                                Some(pair) => pair,
                                None => {
                                    ub.nodes[0].data = cab_doc.save(None)?;
                                    if let Ok(fixed) = unity_bundle::repack_fixed_slot_opts(&ub, &orig_seg, 131072, false, false, true) {
                                        (fixed, false)
                                    } else {
                                        let flex = unity_bundle::repack_flexible(&ub, 131072, true)?;
                                        (flex, true)
                                    }
                                }
                            };
                            if is_flex {
                                needs_manifest_patch = true;
                                flex_replacements.insert(seg.offset, new_seg);
                                pack_dirty = true;
                            } else {
                                let dst_end = seg
                                    .offset
                                    .checked_add(new_seg.len())
                                    .ok_or_else(|| format!("Repacked segment range overflow in {}", seg.pack_name))?;
                                let dst = out_pack
                                    .get_mut(seg.offset..dst_end)
                                    .ok_or_else(|| format!("Repacked segment out of bounds in {}", seg.pack_name))?;
                                dst.copy_from_slice(&new_seg);
                                pack_dirty = true;
                            }
                        }
                    }

                    if !pack_dirty {
                        return Ok(WorkerPackResult {
                            did_stage: false,
                            rep_cnt: 0,
                            logs,
                            staged_path: None,
                            upd_manifest_update: None,
                            builtin_manifest_update: None,
                        });
                    }

                    let build_manifest_update = |mf: &YooManifest, final_pack: &mut Vec<u8>, rebuild_bytes: bool| -> Result<Option<PackManifestUpdate>, String> {
                        let Some(pack_idx_u) = mf.packs.iter().position(|p| p.name.eq_ignore_ascii_case(&pack_name)) else {
                            return Ok(None);
                        };
                        let pack_idx = pack_idx_u as i32;
                        let mut pack_bundles: Vec<(usize, i64, i64)> = mf
                            .bundles
                            .iter()
                            .enumerate()
                            .filter(|(_, b)| b.pack_id == pack_idx)
                            .map(|(idx, b)| (idx, b.offset, b.size))
                            .collect();
                        pack_bundles.sort_by_key(|&(_, off, _)| off);

                        let mut rebuilt = if rebuild_bytes { Vec::with_capacity(orig_pack.len() + 65536) } else { Vec::new() };
                        let mut bundle_updates = Vec::with_capacity(pack_bundles.len());
                        let mut cur_off = 0i64;
                        for (b_idx, old_off, old_sz) in pack_bundles {
                            let off_u = usize::try_from(old_off)
                                .map_err(|_| format!("Negative bundle offset {old_off} in {pack_name}"))?;
                            let sz_u = usize::try_from(old_sz)
                                .map_err(|_| format!("Negative bundle size {old_sz} in {pack_name}"))?;
                            let seg_bytes: &[u8] = if let Some(rep) = flex_replacements.get(&off_u) {
                                rep.as_slice()
                            } else {
                                let seg_end = off_u
                                    .checked_add(sz_u)
                                    .ok_or_else(|| format!("Bundle range overflow in {pack_name}"))?;
                                out_pack
                                    .get(off_u..seg_end)
                                    .ok_or_else(|| format!("Bundle range out of bounds in {pack_name}"))?
                            };
                            let seg_crc = crc32::compute(seg_bytes);
                            let seg_len = seg_bytes.len() as i64;
                            if rebuild_bytes {
                                rebuilt.extend_from_slice(seg_bytes);
                            }
                            bundle_updates.push(BundleManifestUpdate {
                                bundle_index: b_idx,
                                offset: cur_off,
                                size: seg_len,
                                crc: seg_crc,
                            });
                            cur_off = cur_off
                                .checked_add(seg_len)
                                .ok_or_else(|| format!("Rebuilt pack offset overflow in {pack_name}"))?;
                        }
                        if rebuild_bytes {
                            *final_pack = rebuilt;
                        }
                        let pack_crc = crc32::compute(final_pack);
                        Ok(Some(PackManifestUpdate {
                            pack_name: pack_name.clone(),
                            size: final_pack.len() as i64,
                            crc: pack_crc,
                            hash0: None,
                            hash1: None,
                            bundles: bundle_updates,
                        }))
                    };

                    let mut upd_manifest_update = None;
                    let mut builtin_manifest_update = None;
                    let mut final_pack = out_pack.clone();

                    if needs_manifest_patch {
                        let mut built_bytes = false;
                        if has_upd {
                            upd_manifest_update = build_manifest_update(upd_mf_r, &mut final_pack, true)?;
                            built_bytes = upd_manifest_update.is_some();
                        }
                        if has_builtin {
                            if let Some(b_mf) = bi_mf_r {
                                builtin_manifest_update = build_manifest_update(b_mf, &mut final_pack, !built_bytes)?;
                            }
                        }
                    }

                    let sp = safe_stage_path(stage_dir_r, rel_pack)?;
                    write_staged_atomic(&sp, &final_pack)?;
                    drop(final_pack);

                    if !needs_manifest_patch {
                        if has_upd {
                            let errs = upd_mf_r.verify_pack_file(&sp)?;
                            if !errs.is_empty() {
                                return Err(format!("Staged {rel_pack} (update) failed verification: {}", errs.join("; ")));
                            }
                        }
                        if has_builtin {
                            if let Some(b_mf) = bi_mf_r {
                                let errs = b_mf.verify_pack_file(&sp)?;
                                if !errs.is_empty() {
                                    return Err(format!("Staged {rel_pack} (builtin) failed verification: {}", errs.join("; ")));
                                }
                            }
                        }
                        logs.push(format!("{rel_pack} ({} segs) -> CRC32 & size OK", segs.len()));
                    } else {
                        logs.push(format!("{rel_pack} ({} segs) -> staged for semantic manifest patch", segs.len()));
                    }

                    Ok(WorkerPackResult {
                        did_stage: true,
                        rep_cnt: st_replaced_here,
                        logs,
                        staged_path: Some(sp),
                        upd_manifest_update,
                        builtin_manifest_update,
                    })
                }));
            }
            for h in handles {
                let item = h.join().map_err(|_| "Worker thread panicked during default_package patch".to_string())??;
                all_out.push(item);
            }
        }
        Ok(all_out)
    });

    let mut upd_updates: Vec<PackManifestUpdate> = Vec::new();
    let mut upd_verify_paths: Vec<PathBuf> = Vec::new();
    let mut bi_updates: Vec<PackManifestUpdate> = Vec::new();
    let mut bi_verify_paths: Vec<PathBuf> = Vec::new();
    let mut worker_staged = 0usize;

    for res in worker_results? {
        if res.did_stage {
            worker_staged += 1;
            total_strings += res.rep_cnt;
        }
        if let Some(u) = res.upd_manifest_update {
            upd_updates.push(u);
            if let Some(ref p) = res.staged_path { upd_verify_paths.push(p.clone()); }
        }
        if let Some(u) = res.builtin_manifest_update {
            bi_updates.push(u);
            if let Some(ref p) = res.staged_path { bi_verify_paths.push(p.clone()); }
        }
        for ln in res.logs {
            on_prog(0.90, &ln);
        }
    }

    // CP-6A: Apply semantic in-place manifest patches & companion .hash MD5 files, then verify
    if !upd_updates.is_empty() {
        let raw_mf = fs::read(&default_upd_mf_path).map_err(|e| e.to_string())?;
        let (patched_mf_bytes, md5_hex) = YooManifest::patch_manifest_in_place(&raw_mf, &upd_updates)?;
        let rel_mf = rel_path_slash(&data_dir, &default_upd_mf_path)?;
        let rel_hash = rel_mf.trim_end_matches(".bytes").to_string() + ".hash";
        save_staged(&rel_mf, &patched_mf_bytes)?;
        save_staged(&rel_hash, md5_hex.as_bytes())?;
        let patched_mf = YooManifest::parse(&patched_mf_bytes)?;
        for sp in &upd_verify_paths {
            let errs = patched_mf.verify_pack_file(sp)?;
            if !errs.is_empty() {
                return Err(format!("Manifest-patched pack verification failed for {}: {}", sp.display(), errs.join("; ")));
            }
        }
        on_prog(0.96, &format!("Patched {rel_mf} + .hash (MD5={md5_hex}) for {} modified pack(s) -> CRC32 & size OK", upd_updates.len()));
    }

    if !bi_updates.is_empty() {
        if let Some(ref bi_mf_path) = default_builtin_mf_path {
            let raw_mf = fs::read(bi_mf_path).map_err(|e| e.to_string())?;
            let (patched_mf_bytes, md5_hex) = YooManifest::patch_manifest_in_place(&raw_mf, &bi_updates)?;
            let rel_mf = rel_path_slash(&data_dir, bi_mf_path)?;
            let rel_hash = rel_mf.trim_end_matches(".bytes").to_string() + ".hash";
            save_staged(&rel_mf, &patched_mf_bytes)?;
            save_staged(&rel_hash, md5_hex.as_bytes())?;
            let patched_mf = YooManifest::parse(&patched_mf_bytes)?;
            for sp in &bi_verify_paths {
                let errs = patched_mf.verify_pack_file(sp)?;
                if !errs.is_empty() {
                    return Err(format!("Builtin manifest-patched pack verification failed for {}: {}", sp.display(), errs.join("; ")));
                }
            }
            on_prog(0.98, &format!("Patched {rel_mf} + .hash (MD5={md5_hex}) for {} builtin pack(s) -> CRC32 & size OK", bi_updates.len()));
        }
    }

    drop(save_staged);
    staged_count += worker_staged;
    on_prog(1.0, &format!("[4/4] Staged {staged_count} verified YooAsset 2.3.1 file(s) ({total_strings} strings)."));
    Ok((staged_count, total_strings))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_yooasset_driver_config_and_classifies_categories() {
        let cfg: YooAssetConfig = serde_json::from_str(r#"{
            "engine": "yooasset_v231",
            "vstring_package": "raw_base_package",
            "vstring_path_key": 1,
            "table_package": "raw_streaming_package",
            "table_asset_path": "Assets/ResourcesAssets/Config/NewTableMMap/table_data.bytes",
            "default_package": "default_package",
            "static_package": "static_package",
            "static_text_path": "Assets/ResourcesLang/kr/UI/StaticText/ast_staticTextKeyConfig.asset",
            "sdf_asset_paths": ["Assets/ResourcesLang/kr/UI/FontAsset/sdf_a00.asset"],
            "font_slots": [{
                "slot_name": "a00",
                "font_file": "pack/fonts/a00.ttf",
                "default_asset_paths": ["Assets/ResourcesLang/kr/UI/Font/a00.otf"]
            }]
        }"#).unwrap();
        assert_eq!(cfg.effective_source_lang(None), "ko");
        assert_eq!(cfg.font_file_for_slot_name("a00"), Some("pack/fonts/a00.ttf"));
        assert_eq!(cfg.font_file_for_asset_path("Assets/ResourcesLang/kr/UI/Font/a00.otf"), Some("pack/fonts/a00.ttf"));
        assert!(cfg.is_sdf_asset("Assets/ResourcesLang/kr/UI/FontAsset/sdf_a00.asset"));
        assert_eq!(classify_entry(&[], "static_ui", &[]), "01_ui_system");
        assert_eq!(classify_entry(&[], "gameplay", &["story_main".into()]), "02_story_dialogue");
        assert_eq!(classify_entry(&[], "gameplay", &["random_tbl".into()]), "03_misc_other");
    }

    #[test]
    fn resolves_table_lang_aliases() {
        let mut langs = BTreeMap::new();
        langs.insert("jp".to_string(), BTreeMap::new());
        langs.insert("ko".to_string(), BTreeMap::new());
        langs.insert("zh-tw".to_string(), BTreeMap::new());
        assert_eq!(resolve_table_lang_key(&langs, "ja").unwrap().0, "jp");
        assert_eq!(resolve_table_lang_key(&langs, "kr").unwrap().0, "ko");
        assert_eq!(resolve_table_lang_key(&langs, "tw").unwrap().0, "zh-tw");
    }

    #[test]
    fn prefers_data_child_folder_even_when_stray_res_exists_in_game_root() {
        let tmp = std::env::temp_dir().join("imugi_tk_yoo_locate_test");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join(".res").join("static_package")).unwrap();
        fs::create_dir_all(tmp.join("SampleGame_Data").join("StreamingAssets").join(".res")).unwrap();
        let (data_dir, exe, rel) = locate_unity_data_dir(&tmp, None).expect("must locate *_Data child");
        assert_eq!(data_dir, tmp.join("SampleGame_Data"));
        assert_eq!(exe, "SampleGame.exe");
        assert_eq!(rel, PathBuf::from("SampleGame_Data"));
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn load_master_payload_enforces_dual_mode_shaping_and_custom_dictionary() {
        let ns = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let tmp = std::env::temp_dir().join(format!("imugi_tk_dual_mode_{ns}"));
        fs::create_dir_all(&tmp).unwrap();
        let master_p = tmp.join("translation_master.json");
        fs::write(&master_p, r#"{
            "format": "imugi-master-v2",
            "entries": {
                "static_ui:btn_ok": { "kind": "static_ui", "source": "決定", "target": "ปำ ญุ ฐู" },
                "0000000000000001:abcdef": { "kind": "gameplay", "hash": 1, "source": "ようこそ", "target": "ยินดีต้อนรับสู่อาซูร์โปรมีเลีย ปำ 5 ชิ้น มาก ๆ" }
            }
        }"#).unwrap();

        let custom = vec!["อาซูร์โปรมีเลีย".to_string()];
        let payload = load_master_payload(&tmp, &master_p, true, &custom).unwrap();
        let (_, st_val) = payload.static_ui.iter().find(|(k, _)| k == "btn_ok").unwrap();
        assert_eq!(st_val.len(), "ปำ ญุ ฐู".len(), "static_ui FixedSlot must preserve 1:1 byte length");
        assert!(!st_val.contains('\u{200B}'));
        assert!(st_val.contains("ป\u{0E33}"));
        assert!(st_val.contains("\u{F70F}\u{0E38}"));
        assert!(st_val.contains("\u{F700}\u{0E39}"));

        let gp_val = payload.gameplay_by_source.get(&(1, "ようこそ".into())).unwrap();
        assert!(gp_val.contains("ป\u{F711}\u{0E32}"), "gameplay FlexibleSlot must decompose ปำ: {gp_val:?}");
        assert!(gp_val.contains('\u{200B}'), "gameplay FlexibleSlot must insert U+200B word-wrap: {gp_val:?}");
        assert!(gp_val.contains("5\u{00A0}ช\u{0E34}\u{F706}น"), "gameplay FlexibleSlot must insert NBSP before ชิ้น: {gp_val:?}");
        assert!(gp_val.contains("มาก\u{00A0}ๆ"), "gameplay FlexibleSlot must insert NBSP before ๆ: {gp_val:?}");
        assert!(!gp_val.contains("อาซูร์\u{200B}โปรมีเลีย"), "custom_dictionary term must not be split: {gp_val:?}");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn rejects_unsafe_paths_in_driver_config_and_helpers() {
        let ns = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let tmp = std::env::temp_dir().join(format!("imugi_c1_sec_{ns}"));
        fs::create_dir_all(&tmp).unwrap();
        let cfg_path = tmp.join("driver_config.json");

        let bad_paths = [
            r"..\escape",
            r"C:\Windows\foo",
            r"/\host\share",
        ];

        for bad in bad_paths {
            let escaped = serde_json::to_string(bad).unwrap();
            let cases = [
                format!(r#"{{"data_dir_name": {escaped}}}"#),
                format!(r#"{{"vstring_package": {escaped}}}"#),
                format!(r#"{{"table_package": {escaped}}}"#),
                format!(r#"{{"default_package": {escaped}}}"#),
                format!(r#"{{"static_package": {escaped}}}"#),
                format!(r#"{{"mmap_keys_file": {escaped}}}"#),
                format!(r#"{{"font_slots": [{{"slot_name":"a00","font_file":{escaped}}}]}}"#),
            ];
            for (idx, body) in cases.iter().enumerate() {
                fs::write(&cfg_path, body).unwrap();
                let res = YooAssetConfig::load_optional(Some(&cfg_path));
                assert!(
                    res.is_err(),
                    "Case #{idx} with '{bad}' must be rejected by YooAssetConfig::load_optional"
                );
            }

            assert!(
                safe_stage_path(&tmp, bad).is_err(),
                "safe_stage_path must reject '{bad}'"
            );
            let cfg_keys = YooAssetConfig {
                mmap_keys_file: Some(bad.to_string()),
                ..Default::default()
            };
            assert!(
                resolve_explicit_keys_path(&cfg_keys, &[&tmp]).is_err(),
                "resolve_explicit_keys_path must reject '{bad}'"
            );
            let mut cfg_font = YooAssetConfig::default();
            cfg_font.font_slots.push(FontSlotRule {
                slot_name: "a00".into(),
                font_file: bad.to_string(),
                default_asset_paths: Vec::new(),
            });
            assert!(
                load_pack_font_map(&cfg_font, &tmp, &tmp.join("translation_master.json")).is_err(),
                "load_pack_font_map must reject '{bad}'"
            );
        }

        // Empty package name in driver_config must also be rejected.
        fs::write(&cfg_path, r#"{"static_package": ""}"#).unwrap();
        assert!(YooAssetConfig::load_optional(Some(&cfg_path)).is_err());

        // Safe relative paths succeed.
        fs::write(
            &cfg_path,
            r#"{
                "data_dir_name": "Game_Data",
                "vstring_package": "raw_base_package",
                "table_package": "raw_streaming_package",
                "default_package": "default_package",
                "static_package": "static_package",
                "mmap_keys_file": "keys/mmap.json",
                "font_slots": [{"slot_name": "a00", "font_file": "pack/fonts/a00.ttf"}]
            }"#,
        )
        .unwrap();
        let valid = YooAssetConfig::load_optional(Some(&cfg_path)).unwrap();
        assert_eq!(valid.data_dir_name.as_deref(), Some("Game_Data"));
        assert!(safe_stage_path(&tmp, "pack/fonts/a00.ttf").is_ok());

        // Verify Windows directory junction (reparse point) is rejected by safe_stage_path.
        #[cfg(windows)]
        {
            let target_dir = tmp.join("real_target");
            let junction_dir = tmp.join("link_dir");
            fs::create_dir_all(&target_dir).unwrap();
            fs::write(target_dir.join("secret.bin"), b"x").unwrap();
            let status = std::process::Command::new(r"C:\Windows\System32\cmd.exe")
                .args(["/C", "mklink", "/J"])
                .arg(&junction_dir)
                .arg(&target_dir)
                .status();
            if status.is_ok_and(|s| s.success()) {
                assert!(
                    safe_stage_path(&tmp, "link_dir/secret.bin").is_err(),
                    "safe_stage_path must reject Windows reparse point / junction"
                );
                let _ = fs::remove_dir(&junction_dir);
            }
        }

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn probe_with_config_populates_multi_package_versions_and_handles_7digit_tiebreak() {
        fn make_header(pkg: &str, ver: &str, note: &str) -> Vec<u8> {
            fn push_str(buf: &mut Vec<u8>, s: &str) {
                buf.extend_from_slice(&(s.len() as u16).to_le_bytes());
                buf.extend_from_slice(s.as_bytes());
            }
            let mut raw = Vec::new();
            raw.extend_from_slice(&0x0059_4F4Fu32.to_le_bytes());
            push_str(&mut raw, "2.3.1");
            raw.extend_from_slice(&[0u8; 11]);
            push_str(&mut raw, "RawFileBuildPipeline");
            push_str(&mut raw, pkg);
            push_str(&mut raw, ver);
            push_str(&mut raw, note);
            raw
        }

        let ns = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let tmp = std::env::temp_dir().join(format!("imugi_yoo_probe_{ns}"));
        let data_dir = tmp.join("SampleGame_Data");
        for pkg in ["raw_base_package", "raw_streaming_package", "default_package"] {
            fs::create_dir_all(data_dir.join(".res").join(pkg).join("ManifestFiles")).unwrap();
        }

        // Older 8-digit hotfix + newer 7-digit mainline in raw_base_package.
        fs::write(
            data_dir.join(".res/raw_base_package/ManifestFiles/0release_raw_base_package_35381908.bytes"),
            make_header("raw_base_package", "35381908", "2026/12/17 23:34:23"),
        )
        .unwrap();
        fs::write(
            data_dir.join(".res/raw_base_package/ManifestFiles/0release_raw_base_package_3540000.bytes"),
            make_header("raw_base_package", "3540000", "2026/12/18 08:15:00"),
        )
        .unwrap();
        fs::write(
            data_dir.join(".res/raw_streaming_package/ManifestFiles/0release_raw_streaming_package_35381908.bytes"),
            make_header("raw_streaming_package", "35381908", "2026/12/17 23:30:08"),
        )
        .unwrap();
        let mut big_default = make_header("default_package", "3538223", "2026/12/17 22:22:39");
        big_default.extend(std::iter::repeat_n(0xAAu8, 8192));
        fs::write(
            data_dir.join(".res/default_package/ManifestFiles/0release_default_package_3538223.bytes"),
            &big_default,
        )
        .unwrap();

        let res = probe_with_config(&tmp, None).expect("must probe YooAsset game");
        assert!(res.detected);
        assert_eq!(res.engine, "yooasset_v231");
        assert_eq!(res.executable_name, "SampleGame.exe");
        assert_eq!(res.game_version, "3540000");
        assert_eq!(res.stream_version.as_deref(), Some("35381908"));
        assert_eq!(res.build_time.as_deref(), Some("2026-12-18T08:15:00Z"));
        assert_eq!(res.file_count, 3);
        assert_eq!(res.package_versions.get("raw_base_package").map(String::as_str), Some("3540000"));
        assert_eq!(res.package_versions.get("raw_streaming_package").map(String::as_str), Some("35381908"));
        assert_eq!(res.package_versions.get("default_package").map(String::as_str), Some("3538223"));

        let _ = fs::remove_dir_all(&tmp);
    }
}
