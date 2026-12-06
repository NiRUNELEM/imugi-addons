# Security Policy

**English** | [ภาษาไทย](SECURITY.th.md)

## Supported Scope

| Component | Supported | Notes |
| :--- | :--- | :--- |
| `imugi-toolkit` (`v1.1.2+`, Hub `v1.2.0+`) | Yes | Multi-engine localization and staged patcher CLI |
| `crates/imugi-core` | Yes | Shared schemas, QA sanitization, pack builder, review, Thai shaper |
| `crates/imugi-yooasset` | Yes | Isolated YooAsset 2.3.1 codecs and CLI worker |
| `addons_catalog.json` | Yes | Add-on catalog with `bundle_sha256`, `exe_sha256`, and `bundle_sig_url` |

## Security Model

- **Workspace & Staging Isolation:** Engine codecs (`imugi-yooasset`) are decoupled from shared schemas/shaping (`imugi-core`). Workers run headless and write patched files only into Hub-supplied `--out-dir` staging folders without touching live game directories.
- **Config & Path Guards:** Engine `driver_config` fields enforce single-segment folder/package names and safe relative file paths, rejecting `..` traversal, UNC/device paths, and Windows symlinks/reparse points.
- **Bounds & Atomic I/O:** Binary parsers validate signed counts, offsets, and checked arithmetic to reject malformed bundles cleanly. Archive creation uses explicit System32 PowerShell with environment-variable paths and atomic temp-then-rename writes.
- **Localization QA:** `translation_master.json` remains pure Unicode; placeholder/RichText parity, byte limits, and `.ttf` glyph widths are audited before packaging.

## Scope & Trust Boundaries

- Imugi Hub `v1.2.0+` verifies add-on bundles via `bundle_sha256` and `exe_sha256` plus mandatory Ed25519 `.sig` (`bundle_sig_url`) for official add-ons, and executes workers inside a `Windows AppContainer` zero-network sandbox with scoped DACLs and a pre-resume Win32 Job Object. Only install add-ons from maintainers you trust.
- Tools operate locally on user-owned installations with zero DLL/HybridCLR injection, zero kernel drivers, and zero Registry edits.

## Reporting a Vulnerability

- **Private Report (Preferred):** [Open a Security Advisory](https://github.com/NiRUNELEM/imugi-addons/security/advisories/new)
- **Non-Sensitive Bugs / Parser Issues:** [Open a GitHub Issue](https://github.com/NiRUNELEM/imugi-addons/issues)

Include the affected crate/command and reproduction steps. Never upload game binaries, archives, decryption keys, or `.release-keys/`.
