# Imugi Add-ons & Toolkit Architecture

<p>
  <strong>English</strong>
  &nbsp;|&nbsp;
  <a href="ARCHITECTURE.th.md">ภาษาไทย</a>
</p>

> **Note:** Imugi Toolkit is under active development; CLI flags and internal formats may continue evolving across `v1.1.x` releases.

See [SPEC.md](../SPEC.md) for the `imugi-addon-v1` CLI specification and [Imugi Hub](https://github.com/NiRUNELEM/imugi-hub) for Hub-side orchestration.

---

## 3-Crate Cargo Workspace Layout

The repository is organized as a Cargo workspace (`Cargo.toml`) separating engine-agnostic localization tooling from game-engine-specific binary codecs:

```text
imugi-addons/
├── Cargo.toml                  # Workspace root
├── crates/
│   ├── imugi-core/             # Shared engine-agnostic library
│   │   └── src/                # schema, migrate, pack_builder, review, glyph_audit, thai_shaper
│   └── imugi-yooasset/         # Isolated YooAsset 2.3.1 codecs + standalone worker binary
│       └── src/                # yooasset_core/*, yooasset.rs, yoo_textures.rs, main.rs (imugi-yooasset)
└── imugi-toolkit/              # Multi-engine CLI worker (imugi-toolkit)
    └── src/                    # main.rs + built-in RPG Maker MV/MZ & Godot CSV/JSON engines
```

- **`crates/imugi-core` (`imugi-core` library):** Holds all engine-agnostic formats and QA utilities: `imugi-master-v2` / `azure-imugi-origin-v2` schemas, 3-tier migration and Pure-Unicode sanitization (`migrate`), override `.imugi.zip` packaging (`pack_builder`), paginated offline HTML review export (`review`), real-TTF pixel-width auditing (`glyph_audit`), and offline Thai rendering utilities (`thai_shaper` normalization, ICU4X word wrapping, and PUA glyph mapping).
- **`crates/imugi-yooasset` (`imugi-yooasset` library + standalone CLI binary):** Isolates all Unity / YooAsset 2.3.1 binary codecs (`yooasset_core/*`, `yooasset.rs`, `yoo_textures.rs`). All package names, asset paths, font slots, and metrics are driven from `driver_config` with zero hardcoded game paths. Ships both a reusable library crate and a standalone `imugi-yooasset` executable speaking `imugi-addon-v1` (`capabilities`, `probe`, `extract`, `extract-textures`, `build-pack`, `build-patch`).
- **`imugi-toolkit` (`imugi-toolkit` CLI binary):** Keeps the generic localization pipeline (`extract`, `migrate`, `merge`, `sanitize`, `audit`, `export-review`, `build-pack`, `build-patch`) plus lightweight built-in formats (`rpgmaker_mv_mz`, `godot_csv_json`). Depends on `imugi-core` and enables `imugi-yooasset` behind an optional Cargo feature `yooasset` (enabled by default for backward compatibility with existing instances targeting `imugi-toolkit`; building with `--no-default-features` yields a pure YooAsset-free generic toolkit binary).

---

## Build-Time Dual-Mode Thai Shaping

**Status:** Shipped (`v1.1.0`)

- **Ahead-of-Time vs. Runtime Hooks:** Instead of hooking TextMeshPro or NGUI at runtime with BepInEx / DLL plugins (such as `ThaiFontAdjuster`), all Unicode normalization, ICU4X Thai word-break insertion (`U+200B` skipping RichText tags, placeholders, and `custom_dictionary`), `NBSP` binding (`U+00A0` before `ๆ` and units), and PUA glyph mapping (`U+F700..U+F71A`) run offline at build time.
- **Pure-Unicode Master:** `translation_master.json` (`imugi-master-v2`) stays 100% clean Unicode with zero embedded PUA or `U+200B`, keeping Git diffs readable across fonts and engines.
- **Dual-Mode Slot Contract:** Fixed binary buffers (`FixedSlot`) run strict 1:1 UTF-8 byte-preserving PUA shaping without byte growth, while flexible tables (`FlexibleSlot`) apply full normalization, `U+200B` wrapping, `NBSP`, and `ำ` decomposition. PUA mapping can be disabled via `driver_config` for HarfBuzz engines (Unreal / Godot 4).

**Code:** `crates/imugi-core/src/schema.rs`, `crates/imugi-core/src/thai_shaper.rs`, `crates/imugi-yooasset/src/yooasset.rs`

## Semantic In-Place Manifest Patching

**Status:** Shipped (`v1.1.0`)

- Updates only touched `PackageBundle` records (`FileSize`, `FileCRC`, `FileHash`) and companion `.hash` MD5 files in YooAsset manifests instead of overwriting unrelated entries, lifting `static_ui` localization (`ast_staticTextKeyConfig.asset`) from ~29.6% to 100% translated coverage cleanly and enabling multi-pack coexistence with byte-exact SHA-256 restore.

**Code:** `crates/imugi-yooasset/src/yooasset_core/yoo_manifest.rs`, `crates/imugi-yooasset/src/yooasset.rs`

## Real-Glyph Pixel-Width Audit

**Status:** Shipped (`v1.1.0`)

- Measures rendered horizontal advance widths from the target `.ttf` via `ttf-parser` (`audit --ttf <font.ttf>`, excluding zero-width Thai combining marks) so single-line buttons that overflow their original UI budget are flagged during QA before release.

**Code:** `crates/imugi-core/src/glyph_audit.rs`, `imugi-toolkit/src/main.rs`

## Binary Font-Metric Calibration

**Status:** Shipped (`v1.1.0`)

- Calibrates `TMP_FontAsset` `m_FaceInfo` (`scale`, `ascentLine`, `descentLine`, `lineHeight`) directly inside the patched font binary slot at build time via `driver_config.font_metrics`, eliminating 2-tier Thai mark clipping across screens without runtime DLL hooks or brittle UI Prefab edits.

**Code:** `crates/imugi-yooasset/src/yooasset_core/serialized_file.rs`, `crates/imugi-yooasset/src/yooasset.rs`

## Declarative PNG Texture Recipes

**Status:** Shipped (`v1.1.0`)

- Packs ship only artist-drawn `.png` overlays and `pack/textures.json` (zero redistributed game `AssetBundle` binaries), paired with read-only `extract-textures`. During `build-patch`, the patcher reads live `Texture2D` headers (`m_Width`, `m_Height`, `BC7`/`DXT5`/`RGBA32`, mipmaps), rejects mismatches on `--dry-run`, encodes locally, and commits via semantic manifest patching.

**Code:** `crates/imugi-yooasset/src/yooasset_core/texture2d.rs`, `crates/imugi-yooasset/src/yoo_textures.rs`
