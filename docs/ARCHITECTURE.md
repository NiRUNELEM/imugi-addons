# Imugi Add-ons & Toolkit Architecture

<p>
  <strong>English</strong>
  &nbsp;|&nbsp;
  <a href="ARCHITECTURE.th.md">ภาษาไทย</a>
</p>

> **Note:** Imugi Toolkit is currently under active testing and development; CLI flags and internal schemas may change prior to `v1.1.0` stable.

See [SPEC.md](../SPEC.md) for the `imugi-addon-v1` CLI specification and [Imugi Hub](https://github.com/NiRUNELEM/imugi-hub) for Hub-side orchestration.

---

## Build-Time Dual-Mode Thai Shaping

**Status:** Alpha (`v1.1.0-alpha.1`)

- **Ahead-of-Time vs. Runtime Hooks:** Instead of hooking TextMeshPro or NGUI at runtime with BepInEx / DLL plugins (such as `ThaiFontAdjuster`), all Unicode normalization, ICU4X Thai word-break insertion (`U+200B` skipping RichText tags, placeholders, and `custom_dictionary`), `NBSP` binding (`U+00A0` before `ๆ` and units), and PUA glyph mapping (`U+F700..U+F71A`) run offline at build time.
- **Pure-Unicode Master:** `translation_master.json` (`imugi-master-v2`) stays 100% clean Unicode with zero embedded PUA or `U+200B`, keeping Git diffs readable across fonts and engines.
- **Dual-Mode Slot Contract:** Fixed binary buffers (`FixedSlot`) run strict 1:1 UTF-8 byte-preserving PUA shaping without byte growth, while flexible tables (`FlexibleSlot`) apply full normalization, `U+200B` wrapping, `NBSP`, and `ำ` decomposition. PUA mapping can be disabled via `driver_config` for HarfBuzz engines (Unreal / Godot 4).

**Code:** `imugi-toolkit/src/schema.rs`, `imugi-toolkit/src/yooasset_core/thai_shaper.rs`, `imugi-toolkit/src/engines/yooasset.rs`

---

## Planned Design Notes

The designs below are scoped for upcoming checkpoints and are intentionally separated from shipped features.

### Semantic In-Place Manifest Patching

**Target:** `CP-6A` — Update only touched `PackageBundle` records (`FileSize`, `FileCRC`, `FileHash`) and companion `.hash` MD5 files in YooAsset manifests instead of overwriting unrelated entries, lifting `static_ui` localization (`ast_staticTextKeyConfig.asset`) from ~29.6% to 100% cleanly and enabling multi-pack coexistence.

### Real-Glyph Pixel-Width Audit

**Target:** `CP-7` — Measure rendered horizontal advance widths from the target `.ttf` via `ttf-parser` (excluding zero-width combining marks) during `audit` so single-line buttons that overflow their original UI budget fail QA before release.

### Binary Font-Metric Calibration

**Target:** `CP-7` — Calibrate `TMP_FontAsset` `m_FaceInfo` (`scale`, `ascentLine`, `descentLine`, `lineHeight`) and matching TTF vertical metrics directly inside the patched font binary slot at build time, eliminating 2-tier Thai mark clipping across all screens without runtime DLL hooks or brittle UI Prefab edits.

### Declarative PNG Texture Recipes

**Target:** `CP-7 / v1.2` — Ship only artist-drawn `.png` overlays and `pack/textures.json` (~2-5 MB; zero redistributed game `AssetBundle` binaries). During `build-patch`, read the live game's `Texture2D` header (`m_Width`, `m_Height`, `BC7`/`DXT5`/`RGBA32`, mipmaps), reject mismatches on `--dry-run`, encode locally, and commit via semantic manifest patching.
