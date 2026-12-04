# Imugi Add-on Package Format (`imugi-addon-v1`)

An **Imugi Add-on** is a portable `.imugi-addon.zip` archive installed from an Add-on Source (`addons_catalog.json`) or imported from disk. Add-ons run inside **Imugi Hub** under the **Tools** tab.

## 1. Archive Structure (`*.imugi-addon.zip`)

```text
<addon-id>-v<version>.imugi-addon.zip
├── addon.json              # Required: metadata, actions, optional worker SHA-256
├── icon.webp               # Optional: icon (max 1024px)
├── data/                   # Optional: templates, glossaries, rules
└── bin/                    # Optional: CLI worker (.exe only)
    └── <worker>.exe
```

### Verification Rules
- **Archive SHA-256:** Remote installs require a 64-hex `bundle_sha256` match before extraction.
- **Worker Binary Check:** Any executable in `exe_rel` must sit directly under `bin/`, end with `.exe`, pass blocked-binary checks, and match `exe_sha256` when provided.
- **Allowed Extensions:** `.json`, `.exe` (under `bin/` only), `.webp`, `.png`, `.jpg`, `.jpeg`, `.ftl`, `.txt`, `.md`. Path traversal (`..`) and archives over `128 MB` or `500` entries are rejected.
- **Origin Isolation:** An `https://` source cannot point to a `file://` download URL.

## 2. `addon.json`

```json
{
  "spec": "imugi-addon-v1",
  "id": "imugi-toolkit",
  "name": "Imugi Toolkit",
  "addon_type": "toolkit",
  "version": "0.3.0",
  "author": "NiRU",
  "description": "Multi-engine localization toolkit (probe, extract, migrate, merge, build-pack)",
  "engines": ["yooasset_v231", "rpgmaker_mv_mz", "godot_csv_json"],
  "exe_rel": "bin/imugi-toolkit.exe",
  "exe_sha256": "<64-hex-sha256>",
  "actions": [
    {
      "id": "probe",
      "label": "Probe Engine",
      "description": "Detect game engine, build version, and recommended driver",
      "args": ["probe", "--game-dir", "{game_dir}"],
      "primary": false
    }
  ]
}
```

### Action Arg Placeholders
`{game_dir}`, `{instance_id}`, `{instance_root}`, `{source_lang}`, `{target_lang}`, `{server}`, `{game_exe}`, `{origin_path}`, `{master_path}`, `{delta_path}`, `{out_zip}`, `{author}`, `{imugi_hub_exe}`.

## 3. Progress Output (NDJSON on `stdout`)

When `--json-progress` is passed, workers emit one JSON object per line:
```json
{"event":"progress","pct":0.45,"message":"Extracting text tables..."}
{"event":"done","summary":"Extracted 73078 unique strings"}
```
Imugi Hub reads these lines directly into the tool progress bar without opening a console window.

## 4. Multi-Add-on Source Index (`addons_catalog.json`)

Multiple add-ons are listed inside the `addons` array; each add-on keeps its own source folder directly under `<addon-id>/` and packaged release under GitHub Releases (`<addon-id>-v<version>.imugi-addon.zip`):

```json
{
  "schema_version": "imugi-addons-catalog-v1",
  "source_name": "Imugi Add-ons",
  "addons": [
    {
      "id": "imugi-toolkit",
      "name": "Imugi Toolkit",
      "addon_type": "toolkit",
      "version": "0.4.0",
      "author": "NiRU",
      "spec": "imugi-addon-v1",
      "engines": ["yooasset_v231", "rpgmaker_mv_mz", "godot_csv_json"],
      "exe_rel": "bin/imugi-toolkit.exe",
      "exe_sha256": "<64-hex>",
      "bundle_url": "https://github.com/NiRUNELEM/imugi-addons/releases/download/imugi-toolkit-v0.4.0/imugi-toolkit-v0.4.0.imugi-addon.zip",
      "bundle_sha256": "<64-hex>",
      "description": "..."
    }
  ]
}
```

## External Patcher Add-on (`package_driver: "addon"`)

An Instance recipe can delegate game-specific file patching to an external add-on via:

```json
{
  "package_driver": "addon",
  "patcher_addon": "<addon-id>",
  "driver_config": { "engine": "godot_csv_json" }
}
```

When applying a patch, Imugi Hub invokes the verified add-on binary in an isolated staging directory:

```text
<addon-exe> build-patch --game-dir <dir> --pack-dir <dir> --out-dir <staging> --lang <code> [--master <path>] [--driver-config <json>]
```

- The add-on must only write patched output files under `--out-dir` using paths relative to `--game-dir`.
- Imugi Hub validates every staged file against its extension allowlist (blocking executables, DLLs, symlinks, and traversal paths), creates SHA-256 backups of the originals, commits the staged files, and handles Restore independently.
