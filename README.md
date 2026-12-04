# Imugi Add-ons

**English** | [ภาษาไทย](README.th.md)

Add-on catalog and source packages for [Imugi Hub](https://github.com/NiRUNELEM/imugi-hub).

## Included Add-ons

| Add-on | Type | Version | Supported Engines | Source | Release |
| :--- | :--- | :--- | :--- | :--- | :--- |
| Imugi Toolkit (`imugi-toolkit`) | `toolkit` | `1.0.2` | YooAsset 2.3.1, RPG Maker MV/MZ, Godot CSV/JSON | [`imugi-toolkit/`](imugi-toolkit/) | [imugi-toolkit-v1.0.2](https://github.com/NiRUNELEM/imugi-addons/releases/tag/imugi-toolkit-v1.0.2) |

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

## Layout

Source code for each add-on lives directly under `<addon-id>/`. Packaged `.imugi-addon.zip` bundles are hosted on [GitHub Releases](https://github.com/NiRUNELEM/imugi-addons/releases).

```text
imugi-addons/
├── README.md
├── README.th.md
├── SPEC.md
├── addons_catalog.json
└── <addon-id>/
    ├── Cargo.toml
    ├── addon.json
    └── src/
```

See [SPEC.md](SPEC.md) for the `imugi-addon-v1` format, NDJSON progress, `build-patch` CLI contract, and SHA-256 verification rules.

## Usage

Pre-configured in [Imugi Hub](https://github.com/NiRUNELEM/imugi-hub/releases/latest). Install or update from **Settings > Add-ons**, or add the source URL manually (**Settings > Sources > Add-ons**):

```text
https://raw.githubusercontent.com/NiRUNELEM/imugi-addons/main/addons_catalog.json
```

## Repositories

- **App:** [NiRUNELEM/imugi-hub](https://github.com/NiRUNELEM/imugi-hub) ([Releases](https://github.com/NiRUNELEM/imugi-hub/releases/latest))
- **Instances:** [NiRUNELEM/imugi-instances](https://github.com/NiRUNELEM/imugi-instances)
- **Language Packs:** [NiRUNELEM/imugi-lang-packs](https://github.com/NiRUNELEM/imugi-lang-packs)
- **Add-ons:** [NiRUNELEM/imugi-addons](https://github.com/NiRUNELEM/imugi-addons)

## License & Disclaimer

Add-on source code and catalog metadata in this repository are licensed under the [MIT License](LICENSE). Tools operate only on legally installed game copies owned by the user and do not bundle game executables, game archives, decryption keys, or DLL/code-injection hooks. Game titles and trademarks belong to their respective owners.
