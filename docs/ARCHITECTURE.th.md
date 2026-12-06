# สถาปัตยกรรมของ Imugi Add-ons & Toolkit

<p>
  <a href="ARCHITECTURE.md">English</a>
  &nbsp;|&nbsp;
  <strong>ภาษาไทย</strong>
</p>

> **หมายเหตุ:** Imugi Toolkit อยู่ระหว่างการพัฒนาและทดสอบต่อเนื่อง คำสั่ง CLI และโครงสร้างภายในอาจปรับปรุงเพิ่มเติมในรุ่น `v1.1.x`

ดูสเปกคำสั่ง CLI (`imugi-addon-v1`) ได้ที่ [SPEC.md](../SPEC.md) และดูตัวโปรแกรมหลักได้ที่ [Imugi Hub](https://github.com/NiRUNELEM/imugi-hub)

---

## โครงสร้าง Cargo Workspace แบบ 3 Crate

รีโพซิทอรีนี้จัดโครงสร้างเป็น Cargo workspace (`Cargo.toml`) เพื่อแยกเครื่องมือแปลภาษาที่เป็นกลางออกจาก Codec ระดับไบนารีของเอนจินเกมอย่างชัดเจน:

```text
imugi-addons/
├── Cargo.toml                  # Workspace root
├── crates/
│   ├── imugi-core/             # ไลบรารีกลางที่ไม่ผูกกับเอนจินเกม
│   │   └── src/                # schema, migrate, pack_builder, review, glyph_audit, thai_shaper
│   └── imugi-yooasset/         # Codec ของ YooAsset 2.3.1 + ไบนารี Worker แบบสแตนด์อโลน
│       └── src/                # yooasset_core/*, yooasset.rs, yoo_textures.rs, main.rs (imugi-yooasset)
└── imugi-toolkit/              # ไบนารี CLI หลายเอนจิน (imugi-toolkit)
    └── src/                    # main.rs + เอนจินในตัว RPG Maker MV/MZ และ Godot CSV/JSON
```

- **`crates/imugi-core` (ไลบรารี `imugi-core`):** รวมสคีมาและเครื่องมือ QA กลางที่ใช้ร่วมกันทุกเอนจิน ได้แก่ `imugi-master-v2` / `azure-imugi-origin-v2`, การย้ายคำแปลข้ามเวอร์ชันและล้างข้อความ Pure-Unicode (`migrate`), ตัวแพ็ก `.imugi.zip` (`pack_builder`), ตัวส่งออกหน้าตรวจทาน HTML แบบแบ่งหน้า (`review`), ตัวตรวจความกว้างพิกเซลจากไฟล์ `.ttf` จริง (`glyph_audit`), และชุดจัดรูปภาษาไทยตอน Build (`thai_shaper`: จัดลำดับสระ/วรรณยุกต์, ตัดคำด้วย ICU4X, และแปลง PUA)
- **`crates/imugi-yooasset` (ไลบรารี + ไบนารี `imugi-yooasset`):** แยก Codec ไบนารีของ Unity / YooAsset 2.3.1 (`yooasset_core/*`, `yooasset.rs`, `yoo_textures.rs`) ออกมาเป็น Crate อิสระ โดยอ่านค่าแพ็กเกจ พาธแอสเซ็ต ช่องฟอนต์ และเมทริกซ์ทั้งหมดจาก `driver_config` โดยไม่มีการฮาร์ดโค้ดชื่อเกมหรือพาธเกม ให้บริการทั้งในรูปแบบไลบรารีและไบนารีสแตนด์อโลน `imugi-yooasset` ที่รองรับโปรโตคอล `imugi-addon-v1` (`capabilities`, `probe`, `extract`, `extract-textures`, `build-pack`, `build-patch`)
- **`imugi-toolkit` (ไบนารี `imugi-toolkit`):** คงคำสั่งไปป์ไลน์แปลภาษาหลักทั้งหมด (`extract`, `migrate`, `merge`, `sanitize`, `audit`, `export-review`, `build-pack`, `build-patch`) พร้อมรูปแบบไฟล์ในตัว (`rpgmaker_mv_mz`, `godot_csv_json`) โดยอ้างอิง `imugi-core` และเปิดใช้ `imugi-yooasset` ผ่าน Cargo feature `yooasset` (เปิดเป็นค่าเริ่มต้นเพื่อให้คอนฟิก Instance เดิมที่ชี้มาที่ `imugi-toolkit` ใช้งานได้ต่อเนื่อง 100% ขณะที่การคอมไพล์ด้วย `--no-default-features` จะได้ไบนารี `imugi-toolkit` แบบล้วนที่ไม่มีโค้ด YooAsset ติดไป)

---

## Build-Time Dual-Mode Thai Shaping

**สถานะ:** Shipped (`v1.1.0`)

- **Build-Time ล้วน (ไม่ฉีด DLL ตอนรันเกม):** แทนการฉีด BepInEx / DLL เข้าไปดัก TextMeshPro ตอนเล่นเกม (แบบ `ThaiFontAdjuster`) ขั้นตอนจัดลำดับสระ/วรรณยุกต์, การตัดคำด้วย ICU4X (`U+200B` ข้ามแท็ก RichText, ตัวแปร และคำใน `custom_dictionary`), การผูก `NBSP` (`U+00A0`) และการแปลง Glyph PUA (`U+F700..U+F71A`) ทำงานล่วงหน้าทั้งหมดตอน Build
- **ไฟล์แปล Pure-Unicode:** `translation_master.json` (`imugi-master-v2`) เก็บเฉพาะ Unicode มาตรฐาน ไม่มีรหัส PUA หรือ `U+200B` ปน เพื่อให้ Git Diff สะอาดและเปลี่ยนฟอนต์หรือเอนจินได้โดยไม่ต้องแก้ไฟล์แปล
- **โหมด Dual-Mode:** บัฟเฟอร์ขนาดตายตัว (`FixedSlot`) ใช้โหมดรักษาความยาว UTF-8 แบบ 1:1 ไม่ขยาย Byte ส่วนตารางยืดหยุ่น (`FlexibleSlot`) เปิดจัดรูปเต็มรูปแบบรวมทั้งแยกสระ `ำ` หลัง `ป`/`ฝ`/`ฟ` และสามารถปิดโหมด PUA ผ่าน `driver_config` สำหรับเอนจินที่ใช้ HarfBuzz (Unreal / Godot 4)

**ไฟล์โค้ด:** `crates/imugi-core/src/schema.rs`, `crates/imugi-core/src/thai_shaper.rs`, `crates/imugi-yooasset/src/yooasset.rs`

## Semantic In-Place Manifest Patching

**สถานะ:** Shipped (`v1.1.0`)

- แก้ไขเฉพาะ `PackageBundle` Entry ที่เปลี่ยนจริง (`FileSize`, `FileCRC`, `FileHash`) และ `.hash` MD5 ใน YooAsset Manifest แทนการเขียนทับทั้งไฟล์ เพื่อปลดล็อก `static_ui` (`ast_staticTextKeyConfig.asset`) จาก ~29.6% เป็น 100% ของข้อความที่แปล และให้แพ็คข้อความกับแพ็ครูปอยู่ร่วมกันได้พร้อมกู้คืนตรงทุกไบต์ด้วย SHA-256

**ไฟล์โค้ด:** `crates/imugi-yooasset/src/yooasset_core/yoo_manifest.rs`, `crates/imugi-yooasset/src/yooasset.rs`

## Real-Glyph Pixel-Width Audit

**สถานะ:** Shipped (`v1.1.0`)

- อ่านค่า Advance Width จากไฟล์ `.ttf` จริงด้วย `ttf-parser` (`audit --ttf <font.ttf>`, ข้ามความกว้าง 0 ของสระ/วรรณยุกต์ซ้อน) เพื่อจับปุ่มหรือแท็บบรรทัดเดียวที่กว้างเกินกรอบตั้งแต่ขั้นตอน QA ก่อนปล่อยแพ็ค

**ไฟล์โค้ด:** `crates/imugi-core/src/glyph_audit.rs`, `imugi-toolkit/src/main.rs`

## Binary Font-Metric Calibration

**สถานะ:** Shipped (`v1.1.0`)

- ปรับ `TMP_FontAsset` `m_FaceInfo` (`scale`, `ascentLine`, `descentLine`, `lineHeight`) ลงในไบนารีของ Slot ฟอนต์ตอน Build โดยตรงผ่าน `driver_config.font_metrics` แก้สระบน/วรรณยุกต์แหว่งทั้งเกมโดยไม่ฉีด DLL และไม่แก้ UI Prefab รายจอ

**ไฟล์โค้ด:** `crates/imugi-yooasset/src/yooasset_core/serialized_file.rs`, `crates/imugi-yooasset/src/yooasset.rs`

## Declarative PNG Texture Recipes

**สถานะ:** Shipped (`v1.1.0`)

- แพ็คภาษาแจกเฉพาะรูป `.png` ที่วาดใหม่พร้อม `pack/textures.json` (ไม่มี `AssetBundle` เกมติดไป) คู่กับคำสั่ง `extract-textures` แบบอ่านอย่างเดียว ตอน `build-patch` จะอ่าน Header ของ `Texture2D` จริง (`m_Width`, `m_Height`, `BC7`/`DXT5`/`RGBA32`, mipmap) ปฏิเสธขนาดผิดใน `--dry-run` แล้ว Encode และ Commit บนเครื่องผู้ใช้

**ไฟล์โค้ด:** `crates/imugi-yooasset/src/yooasset_core/texture2d.rs`, `crates/imugi-yooasset/src/yoo_textures.rs`
