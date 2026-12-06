# Imugi Add-ons

**English** | [ภาษาไทย](README.th.md)

Add-on catalog and source packages for [Imugi Hub](https://github.com/NiRUNELEM/imugi-hub).

> **Note:** Imugi Toolkit continues to evolve alongside Imugi Hub. CLI flags and internal schemas may be refined between minor releases while staying compatible with the `imugi-addon-v1` sandbox contract.

## Included Add-ons

| Add-on | Type | Version | Supported Engines | Source | Release |
| :--- | :--- | :--- | :--- | :--- | :--- |
| Imugi Toolkit (`imugi-toolkit`) | `toolkit` | `1.1.2` | YooAsset 2.3.1, RPG Maker MV/MZ, Godot CSV/JSON | [`imugi-toolkit/`](imugi-toolkit/) | [imugi-toolkit-v1.1.2](https://github.com/NiRUNELEM/imugi-addons/releases/tag/imugi-toolkit-v1.1.2) |

## Imugi Toolkit Tools

All workbench actions run inside the **Imugi Hub Workbench** UI with live file status (`origin.json`, `delta_queue.jsonl`, `translation_master.json`), and `build-patch` powers staged commits for `package_driver: "addon"` instances (including native YooAsset 2.3.1 CRC32-preserving patching and cross-build overlay conversion):

| Step / Tool | Description |
| :--- | :--- |
| **Probe Engine** | Detect game engine, build version, and recommended driver |
| **01. Extract Source Text** | Extract translatable strings natively from the target game into `origin/origin.json` |
| **02. Migrate & Export Delta** | Carry over existing translations across game builds and export untranslated `delta_queue.jsonl` |
| **03. Merge Translated Delta** | Validate placeholders and RichText tags and merge translated entries into `translation_master.json` |
| **04. Audit Translation QA** | Verify placeholders, keybinds, `static_ui` byte budgets, RichText tags, and leftover source text |
| **05. Build Override Pack** | Repack translated files for RPG Maker / Godot / JSON games into `.imugi.zip` |
| **Staged Patch (`build-patch`)** | Invoked by Imugi Hub to stage verified patched files (YooAsset 2.3.1, RPG Maker MV/MZ, Godot CSV/JSON) into an isolated staging directory for backup and atomic commit |

## Architecture

- **[Build-Time Dual-Mode Thai Shaping](docs/ARCHITECTURE.md#build-time-dual-mode-thai-shaping)** — Pure-Unicode master with offline shaping (`FixedSlot` 1:1 byte-preserving vs. `FlexibleSlot`) replacing runtime DLL hooks.
- **[Semantic In-Place Manifest Patching](docs/ARCHITECTURE.md#semantic-in-place-manifest-patching)** — Updates only modified bundle records + `.hash` MD5 to unlock 100% `static_ui` coverage cleanly.
- **[Real-Glyph Pixel-Width Audit](docs/ARCHITECTURE.md#real-glyph-pixel-width-audit)** — Measures rendered `.ttf` glyph advance widths (`audit --ttf`) to catch single-line UI overflow before release.
- **[Binary Font-Metric Calibration](docs/ARCHITECTURE.md#binary-font-metric-calibration)** — Adjusts `TMP_FontAsset` `m_FaceInfo` directly in font assets without DLLs or Prefab edits.
- **[Declarative PNG Texture Recipes](docs/ARCHITECTURE.md#declarative-png-texture-recipes)** — Ships artist PNGs + `textures.json` matched locally to live `Texture2D` headers (`BC7`/`DXT5`/`RGBA32`).

## Packaging & Spec

Source code for each add-on lives under `<addon-id>/`, and packaged `.imugi-addon.zip` bundles are hosted on [GitHub Releases](https://github.com/NiRUNELEM/imugi-addons/releases). See [SPEC.md](SPEC.md) for the `imugi-addon-v1` format, NDJSON progress, `build-patch` CLI contract, and SHA-256 verification rules.

## Usage

Pre-configured in [Imugi Hub](https://github.com/NiRUNELEM/imugi-hub/releases/latest). Install or update from **Add-on Manager**, or add the source URL manually (**Settings > Sources > Add-ons**):

```text
https://raw.githubusercontent.com/NiRUNELEM/imugi-addons/main/addons_catalog.json
```

## Repositories

- **App:** [NiRUNELEM/imugi-hub](https://github.com/NiRUNELEM/imugi-hub) ([Releases](https://github.com/NiRUNELEM/imugi-hub/releases/latest))
- **Instances:** [NiRUNELEM/imugi-instances](https://github.com/NiRUNELEM/imugi-instances)
- **Language Packs:** [NiRUNELEM/imugi-lang-packs](https://github.com/NiRUNELEM/imugi-lang-packs)
- **Add-ons:** [NiRUNELEM/imugi-addons](https://github.com/NiRUNELEM/imugi-addons)

## Security

See [SECURITY.md](SECURITY.md) ([นโยบายความปลอดภัยภาษาไทย](SECURITY.th.md)) for supported versions, crate isolation, staged path/parser checks, trust boundaries, and vulnerability reporting.

## License & Disclaimer

Add-on source code and catalog metadata in this repository are licensed under the [MIT License](LICENSE). Tools operate only on legally installed game copies owned by the user and do not bundle game executables, game archives, decryption keys, or DLL/code-injection hooks. Game titles and trademarks belong to their respective owners.
