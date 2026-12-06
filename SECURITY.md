# Security Policy

**English** | [ภาษาไทย](SECURITY.th.md)

## Supported Scope

| Component | Supported | Notes |
| :--- | :--- | :--- |
| `imugi-toolkit` (`Latest`) | Yes | Multi-engine localization and staged patcher CLI |
| `crates/imugi-core` | Yes | Shared schemas, QA checks, pack builder, and Thai shaper |
| `crates/imugi-yooasset` | Yes | Isolated YooAsset codecs and CLI worker |
| `addons_catalog.json` | Yes | Add-on catalog with SHA-256 digests and Ed25519 signature URLs |

## Security Model

- **Engine & Staging Isolation:** Engine codecs (`imugi-yooasset`) remain decoupled from shared core logic (`imugi-core`) and write only to `--out-dir` staging folders.
- **Path & Config Validation:** Rejects `..` traversal, UNC/device paths, and Windows symlinks/reparse points in `driver_config` and file outputs.
- **Bounds & Atomic Writes:** Binary parsers validate counts and offsets with checked arithmetic; output packs write via temp-then-rename.
- **Localization QA:** Keeps `translation_master.json` pure Unicode and verifies tags, placeholders, and `.ttf` glyph widths before packaging.

## Trust Boundaries

- Official add-ons are signed with offline Ed25519 (`.sig`) alongside `bundle_sha256` and `exe_sha256`, and executed inside Imugi Hub's zero-network Windows AppContainer sandbox and Job Object.
- Operates locally on user-owned game files with zero DLL/HybridCLR injection, zero kernel drivers, and zero Registry modifications.

## Reporting a Vulnerability

- **Private Report (Preferred):** [Open a Security Advisory](https://github.com/NiRUNELEM/imugi-addons/security/advisories/new)
- **Non-Sensitive Bugs:** [Open a GitHub Issue](https://github.com/NiRUNELEM/imugi-addons/issues)

Never upload game files, decryption keys, or `.release-keys/`.
