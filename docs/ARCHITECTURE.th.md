# สถาปัตยกรรมของ Imugi Add-ons & Toolkit

<p>
  <a href="ARCHITECTURE.md">English</a>
  &nbsp;|&nbsp;
  <strong>ภาษาไทย</strong>
</p>

> **หมายเหตุ:** Imugi Toolkit อยู่ระหว่างการทดสอบและพัฒนา คำสั่ง CLI และโครงสร้างภายในอาจมีการปรับเปลี่ยนก่อนรุ่นเสถียร `v1.1.0`

ดูสเปกคำสั่ง CLI (`imugi-addon-v1`) ได้ที่ [SPEC.md](../SPEC.md) และดูตัวโปรแกรมหลักได้ที่ [Imugi Hub](https://github.com/NiRUNELEM/imugi-hub)

---

## Build-Time Dual-Mode Thai Shaping

**สถานะ:** Alpha (`v1.1.0-alpha.1`)

- **Build-Time ล้วน (ไม่ฉีด DLL ตอนรันเกม):** แทนการฉีด BepInEx / DLL เข้าไปดัก TextMeshPro ตอนเล่นเกม (แบบ `ThaiFontAdjuster`) ขั้นตอนจัดลำดับสระ/วรรณยุกต์, การตัดคำด้วย ICU4X (`U+200B` ข้ามแท็ก RichText, ตัวแปร และคำใน `custom_dictionary`), การผูก `NBSP` (`U+00A0`) และการแปลง Glyph PUA (`U+F700..U+F71A`) ทำงานล่วงหน้าทั้งหมดตอน Build
- **ไฟล์แปล Pure-Unicode:** `translation_master.json` (`imugi-master-v2`) เก็บเฉพาะ Unicode มาตรฐาน ไม่มีรหัส PUA หรือ `U+200B` ปน เพื่อให้ Git Diff สะอาดและเปลี่ยนฟอนต์หรือเอนจินได้โดยไม่ต้องแก้ไฟล์แปล
- **โหมด Dual-Mode:** บัฟเฟอร์ขนาดตายตัว (`FixedSlot`) ใช้โหมดรักษาความยาว UTF-8 แบบ 1:1 ไม่ขยาย Byte ส่วนตารางยืดหยุ่น (`FlexibleSlot`) เปิดจัดรูปเต็มรูปแบบรวมทั้งแยกสระ `ำ` หลัง `ป`/`ฝ`/`ฟ` และสามารถปิดโหมด PUA ผ่าน `driver_config` สำหรับเอนจินที่ใช้ HarfBuzz (Unreal / Godot 4)

**ไฟล์โค้ด:** `imugi-toolkit/src/schema.rs`, `imugi-toolkit/src/yooasset_core/thai_shaper.rs`, `imugi-toolkit/src/engines/yooasset.rs`

---

## Planned Design Notes

หัวข้อด้านล่างอยู่ในแผนงานรอบถัดไป แยกไว้ต่างหากจากฟีเจอร์ที่ใช้งานได้จริงแล้ว

### Semantic In-Place Manifest Patching

**เป้าหมาย:** `CP-6A` — แก้ไขเฉพาะ `PackageBundle` Entry ที่เปลี่ยนจริง (`FileSize`, `FileCRC`, `FileHash`) และ `.hash` MD5 ใน YooAsset Manifest แทนการเขียนทับทั้งไฟล์ เพื่อปลดล็อก `static_ui` (`ast_staticTextKeyConfig.asset`) จาก ~29.6% เป็น 100% และให้แพ็คข้อความกับแพ็ครูปอยู่ร่วมกันได้

### Real-Glyph Pixel-Width Audit

**เป้าหมาย:** `CP-7` — อ่านค่า Advance Width จากไฟล์ `.ttf` จริงด้วย `ttf-parser` (ข้ามความกว้าง 0 ของสระ/วรรณยุกต์ซ้อน) ในคำสั่ง `audit` เพื่อจับปุ่มหรือแท็บบรรทัดเดียวที่กว้างเกินกรอบก่อนปล่อยแพ็ค

### Binary Font-Metric Calibration

**เป้าหมาย:** `CP-7` — ปรับ `TMP_FontAsset` `m_FaceInfo` (`scale`, `ascentLine`, `descentLine`, `lineHeight`) คู่กับ TTF Vertical Metrics ลงในไบนารีของ Slot ฟอนต์ตอน Build โดยตรง แก้สระบน/วรรณยุกต์แหว่งทั้งเกมโดยไม่ฉีด DLL และไม่แก้ UI Prefab รายจอ

### Declarative PNG Texture Recipes

**เป้าหมาย:** `CP-7 / v1.2` — แพ็คภาษาแจกเฉพาะรูป `.png` ที่วาดใหม่พร้อม `pack/textures.json` (~2-5 MB ไม่มี `AssetBundle` เกมติดไป) จากนั้นตอน `build-patch` ค่อยอ่าน Header ของ `Texture2D` จริง (`m_Width`, `m_Height`, `BC7`/`DXT5`/`RGBA32`, mipmap) ปฏิเสธขนาดผิดใน `--dry-run` แล้ว Encode และ Commit บนเครื่องผู้ใช้
