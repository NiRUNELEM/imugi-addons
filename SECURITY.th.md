# นโยบายความปลอดภัย (Security Policy)

[English](SECURITY.md) | **ภาษาไทย**

## ขอบเขตและเวอร์ชันที่รองรับ

นโยบายนี้ครอบคลุมคลัง `NiRUNELEM/imugi-addons` (สาขา `main`, `alpha` และ GitHub Releases):

| ส่วนประกอบ | สถานะการรองรับ | รายละเอียด |
| :--- | :--- | :--- |
| `imugi-toolkit` (`v1.1.2+`) | รองรับ | CLI แปลภาษาและตัวแพตช์แบบ staging (`imugi-addon-v1`) |
| `crates/imugi-core` | รองรับ | Schema, migrate/sanitize, pack builder, HTML review, glyph audit, Thai shaper |
| `crates/imugi-yooasset` | รองรับ | ไลบรารี codec YooAsset 2.3.1 และตัวทำงาน `imugi-yooasset.exe` แบบแยกส่วน |
| `addons_catalog.json` | รองรับ | ดัชนี Add-on (`imugi-addons-catalog-v1`) พร้อมค่า `bundle_sha256` และ `exe_sha256` |

รีโพนี้เก็บเฉพาะซอร์สโค้ดและ metadata ของแคตตาล็อกเท่านั้น ไม่มีการแจกไฟล์รันเกม ไฟล์เกมต้นฉบับ คีย์ถอดรหัส หรือ DLL ฉีดโค้ด

## มาตรการความปลอดภัยที่ตรวจสอบแล้ว

- **แยกพื้นที่ทำงาน 3 Crate (`Cargo.toml`, `SPEC.md`):**
  - `imugi-core` แยก schema (`imugi-master-v2` / `azure-imugi-origin-v2`), การล้างคำ/ตรวจ QA, การสร้าง `.imugi.zip` และตัวจัดรูปภาษาไทยออกจาก codec เฉพาะเอนจิน (`imugi-yooasset`)
  - `imugi-toolkit` เปิดใช้ `imugi-yooasset` ผ่านฟีเจอร์เริ่มต้น `yooasset` และสามารถคอมไพล์แบบไม่มี codec YooAsset ผ่าน `--no-default-features`
- **การทำงานแบบแยกส่วนของ `imugi-addon-v1` และการตรวจพาธ (`yooasset.rs`, `SPEC.md`):**
  - ตัวทำงานรันแบบไร้หน้าต่าง GUI ภายใต้ Imugi Hub (ส่งสถานะ NDJSON ทาง `stdout`) และไม่แก้ไขโฟลเดอร์เกมจริงระหว่าง `build-patch` โดยเขียนไฟล์เฉพาะใน `--out-dir` ที่ Hub กำหนดผ่าน `safe_stage_path`
  - `YooAssetConfig::validate` และ `load_optional` บังคับชื่อโฟลเดอร์ชั้นเดียว (`validate_single_path_segment`) สำหรับ `data_dir_name` และฟิลด์ `*_package` (`vstring_package`, `table_package`, `default_package`, `static_package`) พร้อม `validate_safe_rel_path` สำหรับ `mmap_keys_file` และ `font_slots`
  - `safe_stage_path` และ `is_symlink_or_reparse` ปฏิเสธ `..`, พาธสัมบูรณ์/ไดรฟ์ และ symlink หรือ NTFS reparse point (`FILE_ATTRIBUTE_REPARSE_POINT`)
- **ตรวจขอบเขตและกัน Integer Overflow ในตัวอ่านไบนารี (`yoo_manifest.rs`, `unity_bundle.rs`, `serialized_file.rs`):**
  - ตัวอ่านไฟล์ manifest, UnityFS/UnityCN LZ4 และ SerializedFile ใช้ `checked_add`, `checked_mul` และตรวจขนาด slice อย่างเข้มงวด เพื่อให้ไฟล์ที่เสียหายหรือถูกตัดทอนล้มเหลวอย่างปลอดภัยโดยไม่เกิด integer overflow หรือ panic
- **เรียก PowerShell จาก System32 โดยตรงและเขียนไฟล์แบบ Atomic (`pack_builder.rs`, `yooasset.rs`):**
  - การสร้างซิปเรียก `%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe` (`CREATE_NO_WINDOW`) และส่งพาธผ่านตัวแปรสภาพแวดล้อม (`IMUGI_SRC`, `IMUGI_DST`) เพื่อป้องกัน binary planting และ shell injection
  - ไฟล์ใน staging เขียนผ่านไฟล์ชั่วคราวแล้วเปลี่ยนชื่อแบบ atomic (`write_staged_atomic`)
- **Pure-Unicode Master และประตูตรวจคุณภาพ QA (`migrate.rs`, `thai_shaper.rs`, `glyph_audit.rs`):**
  - `translation_master.json` คงความเป็น Pure Unicode 100% ปราศจากอักขระ PUA (`U+F700..U+F71A`) และ `U+200B` โดยการจัดรูปภาษาไทยและ `FixedSlot` PUA แบบคงจำนวนไบต์จะทำเฉพาะตอน `build-pack` / `build-patch`
  - `run_sanitize`, `run_audit` และ `audit_pixel_budget` ตรวจความถูกต้อง UTF-8, ตัวแปร/RichText (`check_translation_integrity`), ลำดับสระวรรณยุกต์ไทย, ขีดจำกัด `max_bytes` และความกว้างพิกเซลจริงจาก `.ttf`

## ขอบเขตที่ไม่ครอบคลุมและความไว้วางใจ

- **สิทธิ์การทำงานและค่าตรวจแฮชของ Add-on:** ไฟล์ `.imugi-addon.zip` ถูกตรวจโดย Imugi Hub ผ่าน `bundle_sha256` และ `exe_sha256` (รวมลายเซ็น Ed25519 `.sig` เมื่อระบุ `bundle_sig_url` ส่วนบันเดิลที่ไม่มี `bundle_sig_url` อาศัย GitHub HTTPS ร่วมกับ `SHA256SUMS.txt` และแฮชในแคตตาล็อก) เมื่อสั่งรัน `bin/<worker>.exe` โปรเซสจะทำงานภายใต้สิทธิ์บัญชีผู้ใช้ Windows ปัจจุบันภายใต้ Win32 Job Object ของ Hub จึงควรติดตั้ง Add-on จากแหล่งที่ไว้ใจได้เท่านั้น
- **ไม่แก้ไขตัวเกมตอนดึงข้อมูลและไม่ฉีดโค้ด:** เครื่องมือทำงานเฉพาะกับตัวเกมแท้บนเครื่องผู้ใช้ ไม่ใช้ DLL/HybridCLR injection ไม่ติดตั้ง kernel driver และไม่แก้ไข Windows Registry

## การแจ้งช่องโหว่ด้านความปลอดภัย

- **แจ้งช่องโหว่แบบส่วนตัว (แนะนำ):** เปิดรายงานผ่าน GitHub Security Advisory ที่ [https://github.com/NiRUNELEM/imugi-addons/security/advisories/new](https://github.com/NiRUNELEM/imugi-addons/security/advisories/new)
- **บั๊กทั่วไปหรือปัญหาตัวอ่านไฟล์:** เปิด Issue ได้ที่ [https://github.com/NiRUNELEM/imugi-addons/issues](https://github.com/NiRUNELEM/imugi-addons/issues)

โปรดระบุ crate หรือคำสั่งที่พบปัญหา ขั้นตอนการทำซ้ำ และผลลัพธ์ที่พบเทียบกับที่คาดไว้ ห้ามอัปโหลดไฟล์ตัวเกม ไฟล์เกมต้นฉบับ คีย์ถอดรหัส หรือ `.release-keys/`
