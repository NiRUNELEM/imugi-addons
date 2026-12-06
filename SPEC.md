# Imugi Add-on Package Format (`imugi-addon-v1`)

An **Imugi Add-on** is a portable `.imugi-addon.zip` archive installed from an Add-on Source (`addons_catalog.json`) or imported from disk. Add-ons run inside **Imugi Hub** under the **Tools** tab or as staged external patchers (`package_driver: "addon"`).

## 1. Archive Structure (`*.imugi-addon.zip`)

```text
<addon-id>-v<version>.imugi-addon.zip
├── addon.json              # Required: metadata, actions, optional worker SHA-256
├── cover.png               # Optional: cover artwork
├── icon.png                # Optional: icon artwork (max 1024px)
├── data/                   # Optional: templates, glossaries, rules
└── bin/                    # Optional: CLI worker (.exe only)
    └── <worker>.exe
```

### Verification Rules
- **Archive SHA-256:** Remote installs require a 64-hex `bundle_sha256` match before extraction.
- **Worker Binary Check:** Any executable in `exe_rel` must sit directly under `bin/`, end with `.exe`, pass blocked-binary checks, and have a mandatory 64-hex `exe_sha256` in remote catalogs (auto-population is only permitted for local `.imugi-addon.zip` imports).
- **Ed25519 Bundle Signatures (v1.2.0):**
  - Official `imugi-addons` catalog entries **must** provide `bundle_sig_url` and pass fail-closed Ed25519 verification against the compile-time pinned `OFFICIAL_RELEASE_PUBKEY_HEX`.
  - Third-party catalog entries may optionally provide `bundle_sig_url` together with a 64-hex `bundle_pubkey_hex`; when present, the signature is strictly verified and mismatched signatures are rejected. Unsigned third-party add-ons require explicit user acknowledgement of the third-party risk policy in Imugi Hub.
- **CLI Signing & Verification:**
  - `imugi-hub verify-addon <bundle.imugi-addon.zip>` validates archive structure, `addon.json`, and `exe_sha256`.
  - `imugi-hub sign-addon --key <private_key_file> --in <bundle.imugi-addon.zip> [--pack-version <ver>]` validates the bundle, signs its SHA-256 with Ed25519, and atomically writes `<bundle>.sig` and `SHA256SUMS.txt`.
- **AppContainer Sandbox Execution (v1.2.0):**
  - Add-on worker binaries execute inside a Windows AppContainer sandbox with no network capabilities, no ambient filesystem access, and `working_dir` set to the add-on's own directory (`addons/<id>/`).
  - Imugi Hub grants strictly scoped read-only (`ro_paths`) and read-write (`rw_paths`) ACLs per action (for example, `addons/<id>/` read/execute, game directory read-only, and staging/output workspace read-write).
- **Allowed Extensions:** `.json`, `.exe` (under `bin/` only), `.webp`, `.png`, `.jpg`, `.jpeg`, `.ftl`, `.txt`, `.md`. Path traversal (`..`) and archives over `128 MB` or `500` entries are rejected.
- **Origin Isolation:** An `https://` source cannot point to a `file://` download URL.

## 2. `addon.json`

```json
{
  "spec": "imugi-addon-v1",
  "id": "imugi-toolkit",
  "name": "Imugi Toolkit",
  "addon_type": "toolkit",
  "version": "1.0.0",
  "author": "NiRU",
  "description": "Multi-engine localization toolkit and patcher (YooAsset 2.3.1, RPG Maker MV/MZ, Godot CSV/JSON)",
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
`{game_dir}`, `{instance_id}`, `{instance_root}`, `{workspace_dir}`, `{source_lang}`, `{target_lang}`, `{server}`, `{game_exe}`, `{origin_path}`, `{master_path}`, `{delta_path}`, `{out_zip}`, `{author}`.

## 3. Progress Output (NDJSON on `stdout`)

When `--json-progress` is passed (and during `build-patch`), workers emit one JSON object per line:
```json
{"event":"progress","pct":0.45,"msg":"Extracting text tables..."}
{"event":"done","summary":"Extracted 72934 unique strings"}
```
Imugi Hub reads these lines directly into the progress bar without opening a console window.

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
      "version": "1.0.0",
      "author": "NiRU",
      "spec": "imugi-addon-v1",
      "engines": ["yooasset_v231", "rpgmaker_mv_mz", "godot_csv_json"],
      "exe_rel": "bin/imugi-toolkit.exe",
      "exe_sha256": "<64-hex>",
      "bundle_url": "https://github.com/NiRUNELEM/imugi-addons/releases/download/imugi-toolkit-v1.0.0/imugi-toolkit-v1.0.0.imugi-addon.zip",
      "bundle_sha256": "<64-hex>",
      "bundle_sig_url": "https://github.com/NiRUNELEM/imugi-addons/releases/download/imugi-toolkit-v1.0.0/imugi-toolkit-v1.0.0.imugi-addon.zip.sig",
      "bundle_pubkey_hex": "<optional-64-hex-for-third-party-sources>",
      "description": "..."
    }
  ]
}
```

## 5. External Patcher Add-on (`package_driver: "addon"`)

An Instance recipe can delegate game-specific file patching to an external add-on via:

```json
{
  "package_driver": "addon",
  "table_driver": "none",
  "patcher_addon": "imugi-toolkit",
  "driver_config": {
    "engine": "yooasset_v231",
    "source_lang": "jp",
    "vstring_package": "raw_base_package",
    "table_package": "raw_streaming_package"
  }
}
```

When applying a patch, Imugi Hub invokes the verified add-on binary in an isolated staging directory:

```text
<addon-exe> build-patch --game-dir <dir> --pack-dir <dir> --out-dir <staging> --lang <code> [--master <path>] [--driver-config <json>]
```

- The add-on must only write patched output files under `--out-dir` using paths relative to `--game-dir` (for example, `<staging>/<data_dir_name>/...`).
- **Master Pack mode (`--master <path>` present):** Read `translation_master.json` (plus optional fonts/assets under `--pack-dir`) and stage patched files for the live game build.
- **Cross-Build Overlay Conversion mode (`--master` omitted):** When a user confirms converting an older pre-built overlay pack (`pack/override/`) onto a newer game build, Imugi Hub passes `--pack-dir <override_dir>` without `--master`. The add-on extracts translations (and fitting assets/fonts) from `--pack-dir`, matches them against `--game-dir`, and stages clean build-matched files under `--out-dir`.
- Imugi Hub validates every staged file against its extension allowlist (blocking executables, DLLs, symlinks, and traversal paths), creates SHA-256 backups of the originals, commits the staged files atomically, and handles Restore independently.

## 6. Workspace Crate Split (`imugi-core`, `imugi-yooasset`, `imugi-toolkit`)

The reference Rust workspace separates generic localization utilities from engine-specific binary codecs across three crates:

- **`crates/imugi-core` (`imugi-core`):** Shared library providing the `imugi-master-v2` / `azure-imugi-origin-v2` schemas, migration and sanitization (`migrate`), override `.imugi.zip` packaging (`pack_builder`), HTML review export (`review`), TTF pixel-width glyph audit (`glyph_audit`), and offline Thai shaping (`thai_shaper`).
- **`crates/imugi-yooasset` (`imugi-yooasset`):** Isolated YooAsset 2.3.1 codec library plus a standalone `imugi-yooasset.exe` worker speaking `imugi-addon-v1` (`capabilities`, `probe`, `extract`, `extract-textures`, `build-pack`, `build-patch`). All package names, asset paths, font slots, and metrics come from `driver_config`.
- **`imugi-toolkit` (`imugi-toolkit`):** General localization CLI (`capabilities`, `probe`, `extract`, `migrate`, `merge`, `sanitize`, `audit`, `export-review`, `build-pack`, `build-patch`) with built-in RPG Maker MV/MZ and Godot CSV/JSON support. Enables `imugi-yooasset` via the default `yooasset` Cargo feature for full backward compatibility, or compiles without YooAsset codecs via `--no-default-features`.

## 7. Developer Workflow (Independent Build & Local Testing)

Add-on authors can build, verify, sign, and test add-ons independently without modifying `imugi-hub` source code:

1. **Package and Verify:** Place `addon.json` and the compiled binary (e.g. `bin/<worker>.exe`) into a `.imugi-addon.zip` archive, then validate structure and SHA-256 integrity:
   ```text
   imugi-hub verify-addon <bundle.imugi-addon.zip>
   ```
2. **Optional Third-Party Ed25519 Signing:** Generate a signing keypair and attach a detached signature for community catalogs:
   ```text
   imugi-hub keygen --out my-addon.key
   imugi-hub sign-addon <bundle.imugi-addon.zip> --key my-addon.key
   ```
   Publish the 64-hex public key in `bundle_pubkey_hex` and the `.sig` file URL in `bundle_sig_url` inside `addons_catalog.json`.
3. **Fast GUI Reload Loop:** Point Imugi Hub at a local `addons_catalog.json` via **Add-on Manager > Sources > Local**, or install directly via **+ Import .zip...**. Updating `exe_sha256` or `bundle_sha256` in the local catalog triggers an immediate update detection without bumping semver.
