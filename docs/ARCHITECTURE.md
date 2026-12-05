# Imugi Add-ons & Toolkit Architecture

<p>
  <strong>English</strong>
  &nbsp;|&nbsp;
  <a href="ARCHITECTURE.th.md">ภาษาไทย</a>
</p>

> **Note:** Imugi Toolkit is under active development; CLI flags and internal formats may continue evolving across `v1.1.x` releases.

See [SPEC.md](../SPEC.md) for the `imugi-addon-v1` CLI specification and [Imugi Hub](https://github.com/NiRUNELEM/imugi-hub) for Hub-side orchestration.

---

## Build-Time Dual-Mode Thai Shaping

**Status:** Shipped (`v1.1.0`)

- **Ahead-of-Time vs. Runtime Hooks:** Instead of hooking TextMeshPro or NGUI at runtime with BepInEx / DLL plugins (such as `ThaiFontAdjuster`), all Unicode normalization, ICU4X Thai word-break insertion (`U+200B` skipping RichText tags, placeholders, and `custom_dictionary`), `NBSP` binding (`U+00A0` before `ๆ` and units), and PUA glyph mapping (`U+F700..U+F71A`) run offline at build time.
- **Pure-Unicode Master:** `translation_master.json` (`imugi-master-v2`) stays 100% clean Unicode with zero embedded PUA or `U+200B`, keeping Git diffs readable across fonts and engines.
- **Dual-Mode Slot Contract:** Fixed binary buffers (`FixedSlot`) run strict 1:1 UTF-8 byte-preserving PUA shaping without byte growth, while flexible tables (`FlexibleSlot`) apply full normalization, `U+200B` wrapping, `NBSP`, and `ำ` decomposition. PUA mapping can be disabled via `driver_config` for HarfBuzz engines (Unreal / Godot 4).

**Code:** `imugi-toolkit/src/schema.rs`, `imugi-toolkit/src/yooasset_core/thai_shaper.rs`, `imugi-toolkit/src/engines/yooasset.rs`

## Semantic In-Place Manifest Patching

**Status:** Shipped (`v1.1.0`)

- Updates only touched `PackageBundle` records (`FileSize`, `FileCRC`, `FileHash`) and companion `.hash` MD5 files in YooAsset manifests instead of overwriting unrelated entries, lifting `static_ui` localization (`ast_staticTextKeyConfig.asset`) from ~29.6% to 100% translated coverage cleanly and enabling multi-pack coexistence with byte-exact SHA-256 restore.

**Code:** `imugi-toolkit/src/yooasset_core/yoo_manifest.rs`, `imugi-toolkit/src/engines/yooasset.rs`

## Real-Glyph Pixel-Width Audit

**Status:** Shipped (`v1.1.0`)

- Measures rendered horizontal advance widths from the target `.ttf` via `ttf-parser` (`audit --ttf <font.ttf>`, excluding zero-width Thai combining marks) so single-line buttons that overflow their original UI budget are flagged during QA before release.

**Code:** `imugi-toolkit/src/glyph_audit.rs`, `imugi-toolkit/src/main.rs`

## Binary Font-Metric Calibration

**Status:** Shipped (`v1.1.0`)

- Calibrates `TMP_FontAsset` `m_FaceInfo` (`scale`, `ascentLine`, `descentLine`, `lineHeight`) directly inside the patched font binary slot at build time via `driver_config.font_metrics`, eliminating 2-tier Thai mark clipping across screens without runtime DLL hooks or brittle UI Prefab edits.

**Code:** `imugi-toolkit/src/yooasset_core/serialized_file.rs`, `imugi-toolkit/src/engines/yooasset.rs`

## Declarative PNG Texture Recipes

**Status:** Shipped (`v1.1.0`)

- Packs ship only artist-drawn `.png` overlays and `pack/textures.json` (zero redistributed game `AssetBundle` binaries), paired with read-only `extract-textures`. During `build-patch`, the patcher reads live `Texture2D` headers (`m_Width`, `m_Height`, `BC7`/`DXT5`/`RGBA32`, mipmaps), rejects mismatches on `--dry-run`, encodes locally, and commits via semantic manifest patching.

**Code:** `imugi-toolkit/src/yooasset_core/texture2d.rs`, `imugi-toolkit/src/engines/yoo_textures.rs`
