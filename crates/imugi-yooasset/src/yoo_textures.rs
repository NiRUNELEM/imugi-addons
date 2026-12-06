use crate::yooasset::{
    find_default_package_segments, find_manifest, load_vstring_pack_path, locate_unity_data_dir,
    resolve_explicit_keys_path, safe_stage_path, YooAssetConfig,
};
use crate::yooasset_core::{
    mmap_codec, serialized_file, texture2d, unity_bundle, vstring_pool::VStringPool,
    yoo_manifest::YooManifest,
};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct TextureRecipe {
    pub asset_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object_name: Option<String>,
    pub png: String,
    #[serde(skip)]
    pub resolved_png: PathBuf,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct TextureRecipeFile {
    #[serde(default)]
    pub textures: Vec<TextureRecipe>,
}

pub enum TexturePatchTarget {
    Inline { start: usize, end: usize, bytes: Vec<u8> },
    Stream { stream_path: String, offset: usize, bytes: Vec<u8> },
}

pub fn load_recipes(pack_dir: &Path) -> Result<Vec<TextureRecipe>, String> {
    let candidates = [
        pack_dir.join("pack").join("textures.json"),
        pack_dir.join("textures.json"),
    ];
    let Some(cfg_path) = candidates.into_iter().find(|p| p.is_file()) else {
        return Ok(Vec::new());
    };
    let base_dir = cfg_path.parent().unwrap_or(pack_dir);
    let raw = fs::read_to_string(&cfg_path)
        .map_err(|e| format!("Failed to read texture recipes {}: {e}", cfg_path.display()))?;
    let mut doc: TextureRecipeFile = serde_json::from_str(raw.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("Invalid texture recipes {}: {e}", cfg_path.display()))?;
    for rec in &mut doc.textures {
        let rel = rec.png.trim();
        if rel.is_empty() {
            return Err(format!("Empty png path in textures.json for {}", rec.asset_path));
        }
        let resolved = safe_stage_path(base_dir, rel)?;
        if !resolved.is_file() {
            return Err(format!("Texture PNG not found: {} (from {})", resolved.display(), rec.png));
        }
        rec.resolved_png = resolved;
    }
    Ok(doc.textures)
}

pub fn prepare_texture_patch(
    recipe: &TextureRecipe,
    texture_obj: &[u8],
    ress_node: Option<&[u8]>,
) -> Result<TexturePatchTarget, String> {
    let info = texture2d::parse_texture2d(texture_obj)?;
    let (pw, ph, rgba) = texture2d::load_png_rgba(&recipe.resolved_png)?;
    if pw != info.width || ph != info.height {
        return Err(format!(
            "Texture dimension mismatch for '{}' ({}): PNG is {pw}x{ph}, live Texture2D is {}x{}",
            recipe.asset_path, info.name, info.width, info.height
        ));
    }
    if !matches!(info.format, texture2d::FMT_RGBA32 | texture2d::FMT_DXT5 | texture2d::FMT_BC7) {
        return Err(format!(
            "Unsupported Texture2D format {} ({}) for '{}'",
            info.format,
            texture2d::format_name(info.format),
            recipe.asset_path
        ));
    }
    let encoded = texture2d::encode_rgba(&info, &rgba)?;
    if let Some((start, end)) = info.inline_range {
        if encoded.len() != end - start {
            return Err(format!(
                "Inline Texture2D size mismatch for '{}': {} != {}",
                recipe.asset_path,
                encoded.len(),
                end - start
            ));
        }
        return Ok(TexturePatchTarget::Inline { start, end, bytes: encoded });
    }
    if info.stream_size > 0 && !info.stream_path.is_empty() {
        let off = info.stream_offset as usize;
        let sz = info.stream_size as usize;
        if encoded.len() != sz {
            return Err(format!(
                "Stream Texture2D size mismatch for '{}': {} != {sz}",
                recipe.asset_path,
                encoded.len()
            ));
        }
        if let Some(ress) = ress_node {
            if off + sz > ress.len() {
                return Err(format!("Texture2D stream range out of bounds in {}", info.stream_path));
            }
        }
        return Ok(TexturePatchTarget::Stream {
            stream_path: info.stream_path,
            offset: off,
            bytes: encoded,
        });
    }
    Err(format!("Texture2D '{}' has neither inline image data nor resS stream", info.name))
}

/// Strictly read-only extraction of matching `Texture2D` assets from `default_package` into
/// `<out_dir>/textures/*.png` plus a declarative `<out_dir>/textures.json` recipe template.
pub fn extract_textures(
    game_dir: &Path,
    driver_config: Option<&Path>,
    out_dir: &Path,
    filter: &str,
    limit: usize,
) -> Result<usize, String> {
    let cfg = YooAssetConfig::load_optional(driver_config)?;
    let (data_dir, _, _) = locate_unity_data_dir(game_dir, cfg.data_dir_name.as_deref())
        .ok_or_else(|| format!("Cannot locate YooAsset *_Data folder inside {}", game_dir.display()))?;
    let explicit_keys = resolve_explicit_keys_path(&cfg, &[&data_dir, game_dir])?;
    mmap_codec::configure_for_game_dir(&data_dir, explicit_keys.as_deref(), cfg.mmap_header_sha256.as_deref())?;

    let raw_base_mf = YooManifest::parse_file(&find_manifest(&data_dir, &cfg.vstring_package)?)?;
    let default_upd_mf = YooManifest::parse_file(&find_manifest(&data_dir, &cfg.default_package)?)?;
    let default_builtin_mf = YooManifest::find_builtin_manifest_path(&data_dir, &cfg.default_package)
        .map(|p| YooManifest::parse_file(&p))
        .transpose()?;
    let vstring_path = load_vstring_pack_path(&data_dir, &raw_base_mf, &cfg.vstring_package, cfg.vstring_path_key)?;
    let pool = VStringPool::parse(mmap_codec::decode_file(&vstring_path)?)?;

    let filter_low = filter.trim().to_ascii_lowercase();
    let mut matched_paths: Vec<String> = Vec::new();
    for mf in std::iter::once(&default_upd_mf).chain(default_builtin_mf.as_ref()) {
        for a in &mf.assets {
            if let Some(ap) = pool.get_string(a.path_key) {
                let low = ap.to_ascii_lowercase();
                let is_img = low.ends_with(".png") || low.ends_with(".tga") || low.ends_with(".psd");
                if is_img && (filter_low.is_empty() || low.contains(&filter_low)) {
                    if !matched_paths.iter().any(|x| x.eq_ignore_ascii_case(&ap)) {
                        matched_paths.push(ap);
                        if limit > 0 && matched_paths.len() >= limit {
                            break;
                        }
                    }
                }
            }
        }
        if limit > 0 && matched_paths.len() >= limit {
            break;
        }
    }

    let refs: Vec<&str> = matched_paths.iter().map(String::as_str).collect();
    let segs = find_default_package_segments(
        &cfg.default_package,
        &data_dir,
        &default_upd_mf,
        default_builtin_mf.as_ref(),
        &pool,
        &refs,
    );

    let tex_dir = out_dir.join("textures");
    fs::create_dir_all(&tex_dir).map_err(|e| format!("Create {}: {e}", tex_dir.display()))?;
    let mut recipes = TextureRecipeFile::default();
    let mut extracted = 0usize;

    for seg in segs {
        let raw = fs::read(&seg.pack_path).map_err(|e| e.to_string())?;
        let Some(seg_slice) = seg.offset.checked_add(seg.size).and_then(|end| raw.get(seg.offset..end)) else {
            continue;
        };
        let Ok(mut ub) = unity_bundle::unpack_readonly(seg_slice) else {
            continue;
        };
        let Some(node0) = ub.nodes.first_mut() else {
            continue;
        };
        let cab_data = std::mem::take(&mut node0.data);
        let Ok(doc) = serialized_file::SerializedFileDoc::parse(cab_data) else {
            continue;
        };
        for obj in doc.objects.iter().filter(|o| o.class_id == 28) {
            let Ok(info) = texture2d::parse_texture2d(&obj.data) else {
                continue;
            };
            let raw_img: Option<&[u8]> = if let Some((s, e)) = info.inline_range {
                obj.data.get(s..e)
            } else if info.stream_size > 0 && !info.stream_path.is_empty() {
                let want = info.stream_path.rsplit('/').next().unwrap_or(&info.stream_path);
                ub.nodes
                    .iter()
                    .find(|n| n.name.eq_ignore_ascii_case(want))
                    .and_then(|n| {
                        let s = usize::try_from(info.stream_offset).ok()?;
                        let e = s.checked_add(info.stream_size as usize)?;
                        n.data.get(s..e)
                    })
            } else {
                None
            };
            let Some(img_bytes) = raw_img else { continue; };
            let Ok(rgba) = texture2d::decode_to_rgba(info.width, info.height, info.format, img_bytes) else {
                continue;
            };
            let safe_name = imugi_core::schema::sanitize_slug(&info.name, &format!("tex_{extracted}"));
            let rel_png = format!("textures/{safe_name}.png");
            texture2d::save_png_rgba(&out_dir.join(&rel_png), info.width, info.height, &rgba)?;
            recipes.textures.push(TextureRecipe {
                asset_path: seg.asset_path.clone(),
                object_name: Some(info.name),
                png: rel_png,
                resolved_png: PathBuf::new(),
            });
            extracted += 1;
        }
    }

    imugi_core::schema::write_json_atomic(&out_dir.join("textures.json"), &recipes)?;
    Ok(extracted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_traversal_and_dimension_mismatch() {
        let ns = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("imugi_tex_test_{ns}"));
        fs::create_dir_all(dir.join("textures")).unwrap();
        fs::write(
            dir.join("textures.json"),
            r#"{"textures":[{"asset_path":"Assets/a.png","png":"../evil.png"}]}"#,
        )
        .unwrap();
        assert!(load_recipes(&dir).is_err());

        // Write a valid 4x4 PNG and test against an 8x8 Texture2D -> must fail
        texture2d::save_png_rgba(&dir.join("textures").join("a.png"), 4, 4, &vec![255u8; 4 * 4 * 4]).unwrap();
        fs::write(
            dir.join("textures.json"),
            r#"{"textures":[{"asset_path":"Assets/a.png","png":"textures/a.png"}]}"#,
        )
        .unwrap();
        let recs = load_recipes(&dir).unwrap();
        assert_eq!(recs.len(), 1);
        let mut obj = Vec::new();
        obj.extend_from_slice(&4i32.to_le_bytes());
        obj.extend_from_slice(b"test");
        obj.extend_from_slice(&[0u8; 8]);
        obj.extend_from_slice(&8i32.to_le_bytes());
        obj.extend_from_slice(&8i32.to_le_bytes());
        obj.extend_from_slice(&256i32.to_le_bytes());
        obj.extend_from_slice(&0i32.to_le_bytes());
        obj.extend_from_slice(&texture2d::FMT_RGBA32.to_le_bytes());
        obj.extend_from_slice(&1i32.to_le_bytes());
        obj.extend_from_slice(&[0u8; 48]);
        obj.extend_from_slice(&0i32.to_le_bytes());
        obj.extend_from_slice(&256i32.to_le_bytes());
        obj.resize(obj.len() + 256, 0);
        assert!(prepare_texture_patch(&recs[0], &obj, None).is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
