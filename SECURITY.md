# Security Policy

**English** | [ภาษาไทย](SECURITY.th.md)

## Supported Versions & Scope

This policy covers `NiRUNELEM/imugi-addons` (`main` and `alpha` branches, plus GitHub Releases):

| Component | Supported | Notes |
| :--- | :--- | :--- |
| `imugi-toolkit` (`v1.1.2+`) | Yes | Multi-engine localization & staged patcher CLI (`imugi-addon-v1`) |
| `crates/imugi-core` | Yes | Shared schemas, migration/sanitization, pack builder, review, glyph audit, Thai shaper |
| `crates/imugi-yooasset` | Yes | Isolated YooAsset 2.3.1 binary codec library and `imugi-yooasset.exe` worker |
| `addons_catalog.json` | Yes | Active add-on index (`imugi-addons-catalog-v1`) with `bundle_sha256` & `exe_sha256` |

This repository contains source code and catalog metadata only. It never bundles game executables, game archives, decryption keys, or DLL/code-injection hooks.

## Verified Security Controls

- **3-Crate Workspace Isolation (`Cargo.toml`, `SPEC.md`):**
  - `imugi-core` isolates generic `imugi-master-v2` / `azure-imugi-origin-v2` schemas, QA sanitization, `.imugi.zip` packing, and offline Thai shaping from engine-specific binary codecs (`imugi-yooasset`).
  - `imugi-toolkit` enables `imugi-yooasset` via the default `yooasset` feature and builds cleanly without YooAsset codecs via `--no-default-features`.
- **`imugi-addon-v1` Staged Isolation & Path Validation (`yooasset.rs`, `SPEC.md`):**
  - Workers run headless inside Imugi Hub's **Tools** workspace (NDJSON progress on `stdout`, zero standalone GUI windows) and never modify the live game directory during `build-patch`; all patched files are written exclusively under the Hub-supplied `--out-dir` staging path (`safe_stage_path`).
  - `YooAssetConfig::validate` and `load_optional` enforce single-segment identifiers (`validate_single_path_segment`) on `data_dir_name` and `*_package` fields (`vstring_package`, `table_package`, `default_package`, `static_package`), and `validate_safe_rel_path` on `mmap_keys_file` and `font_slots`.
  - `safe_stage_path` and `is_symlink_or_reparse` reject `..` traversal, drive/absolute paths, and Windows symlinks or NTFS reparse points (`FILE_ATTRIBUTE_REPARSE_POINT`).
- **Bounds & Integer-Overflow Checks in Binary Parsers (`yoo_manifest.rs`, `unity_bundle.rs`, `serialized_file.rs`):**
  - Manifest, UnityFS/UnityCN LZ4, and SerializedFile binary readers use `checked_add`, `checked_mul`, and strict slice-length checks so malformed or truncated game files fail cleanly without integer overflow or out-of-bounds panics.
- **Explicit System32 PowerShell & Atomic Writes (`pack_builder.rs`, `yooasset.rs`):**
  - Archive creation resolves PowerShell explicitly from `%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe` (`CREATE_NO_WINDOW`) and passes paths through environment variables (`IMUGI_SRC`, `IMUGI_DST`), avoiding CWD binary planting and shell interpolation.
  - Staged files are written via temp-file-then-rename (`write_staged_atomic`).
- **Pure-Unicode Master & Localization QA Gate (`migrate.rs`, `thai_shaper.rs`, `glyph_audit.rs`):**
  - `translation_master.json` remains 100% pure Unicode without PUA (`U+F700..U+F71A`) or build-time `U+200B` pollution; normalization, word wrapping, and byte-preserving `FixedSlot` PUA shaping execute only at `build-pack` / `build-patch` time.
  - `run_sanitize`, `run_audit`, and `audit_pixel_budget` check UTF-8 integrity, placeholder/RichText parity (`check_translation_integrity`), invalid Thai sequences, `max_bytes` limits, and real `.ttf` glyph pixel widths.

## Non-Goals & Trust Boundaries

- **Compiled Worker Privileges & Checksums:** Add-on `.imugi-addon.zip` bundles are verified by Imugi Hub via `bundle_sha256` and `exe_sha256` (plus Ed25519 `.sig` when `bundle_sig_url` is set; bundles without `bundle_sig_url` rely on GitHub HTTPS transport and `SHA256SUMS.txt` / catalog checksums). When executed, `bin/<worker>.exe` runs as a local user-privilege subprocess under Imugi Hub's Win32 Job Object. Only install add-ons from repositories you trust.
- **Read-Only Extraction & No Injection:** Tools work strictly on legally owned local game installations with zero DLL/HybridCLR injection, zero kernel drivers, and zero Windows Registry writes.

## Reporting a Vulnerability

- **Private Security Report (Preferred):** Open a GitHub Security Advisory at [https://github.com/NiRUNELEM/imugi-addons/security/advisories/new](https://github.com/NiRUNELEM/imugi-addons/security/advisories/new).
- **Non-Sensitive Bugs / Parser Issues:** Open a standard issue at [https://github.com/NiRUNELEM/imugi-addons/issues](https://github.com/NiRUNELEM/imugi-addons/issues).

Please include the affected crate/command, reproduction steps, and observed vs expected behavior. Never upload game binaries, game archives, decryption keys, or `.release-keys/`.
