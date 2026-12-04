# Imugi Add-ons

[English](README.md) | **ภาษาไทย**

คลังแคตตาล็อกและซอร์สโค้ด Add-on สำหรับ [Imugi Hub](https://github.com/NiRUNELEM/imugi-hub)

> **หมายเหตุ:** Imugi Toolkit อยู่ระหว่างการทดสอบและพัฒนา คำสั่ง CLI และโครงสร้างภายในอาจมีการปรับเปลี่ยนก่อนรุ่นเสถียร `v1.1.0`

## Add-on ที่มีในคลัง

| Add-on | ประเภท | เวอร์ชัน | เอนจินที่รองรับ | ซอร์สโค้ด | Release |
| :--- | :--- | :--- | :--- | :--- | :--- |
| Imugi Toolkit (`imugi-toolkit`) | `toolkit` | `1.0.2` | YooAsset 2.3.1, RPG Maker MV/MZ, Godot CSV/JSON | [`imugi-toolkit/`](imugi-toolkit/) | [imugi-toolkit-v1.0.2](https://github.com/NiRUNELEM/imugi-addons/releases/tag/imugi-toolkit-v1.0.2) |

## เครื่องมือใน Imugi Toolkit

เครื่องมือทั้งหมดทำงานผ่านหน้า **Workbench** ใน Imugi Hub พร้อมสถานะไฟล์ (`origin.json`, `delta_queue.jsonl`, `translation_master.json`) ส่วน `build-patch` ใช้สร้างไฟล์ลงโฟลเดอร์ staging สำหรับ Instance ที่ใช้ `package_driver: "addon"` (รวมทั้งโหมดแปลง Overlay ข้ามบิลด์):

| ขั้นตอน / เครื่องมือ | รายละเอียด |
| :--- | :--- |
| **Probe Engine** | ตรวจสอบเอนจินเกม เวอร์ชันบิลด์ และไดรเวอร์ที่แนะนำ |
| **01. Extract Source Text** | ดึงข้อความต้นฉบับจากตัวเกมลง `origin/origin.json` |
| **02. Migrate & Export Delta** | คงคำแปลเดิมข้ามบิลด์เกมและส่งออกรายการค้างแปล `delta_queue.jsonl` |
| **03. Merge Translated Delta** | ตรวจแท็กและตัวแปรก่อนรวมคำแปลเข้า `translation_master.json` |
| **04. Audit Translation QA** | ตรวจตัวแปร คีย์ลัด ขีดจำกัดความยาว `static_ui` แท็ก RichText และข้อความต้นฉบับตกค้าง |
| **05. Build Override Pack** | สร้างแพ็ก `.imugi.zip` สำเร็จรูปสำหรับเกม RPG Maker / Godot / JSON |
| **Staged Patch (`build-patch`)** | ถูกเรียกโดย Imugi Hub เพื่อสร้างไฟล์แพตช์ (YooAsset 2.3.1, RPG Maker MV/MZ, Godot CSV/JSON) ลงโฟลเดอร์ staging แยกส่วนก่อนสำรองและบันทึกจริง |

## สถาปัตยกรรม (Architecture)

- **[Build-Time Dual-Mode Thai Shaping](docs/ARCHITECTURE.th.md#build-time-dual-mode-thai-shaping)** (`v1.1.0-alpha.1`) — เก็บไฟล์แปล Pure Unicode แล้วเรียงอักษรไทยตอน Build แบบ 2 โหมด (`FixedSlot` 1:1 ไบต์ vs `FlexibleSlot`) แทนการฉีด DLL ตอนรันเกม

แนวทางรอบถัดไป (`Semantic Manifest`, `Pixel-Width Audit`, `Font Metric Calibration`, `PNG Texture Recipes`) แยกไว้ใน [Planned Design Notes](docs/ARCHITECTURE.th.md#planned-design-notes)

## สเปกและการแพ็กเกจ

ซอร์สโค้ดของแต่ละ Add-on อยู่ในโฟลเดอร์ `<addon-id>/` ส่วนไฟล์แพ็ก `.imugi-addon.zip` โฮสต์อยู่บน [GitHub Releases](https://github.com/NiRUNELEM/imugi-addons/releases) ดูรายละเอียดรูปแบบ `imugi-addon-v1`, NDJSON progress, สัญญา CLI `build-patch` และกฎตรวจ SHA-256 ได้ที่ [SPEC.md](SPEC.md)

## การใช้งาน

ตั้งค่าเริ่มต้นไว้ใน [Imugi Hub](https://github.com/NiRUNELEM/imugi-hub/releases/latest) แล้ว สามารถติดตั้ง/อัปเดตได้จาก **Add-on Manager** หรือเพิ่ม URL เองได้ที่ **ตั้งค่า > แหล่งข้อมูล > ส่วนเสริม**:

```text
https://raw.githubusercontent.com/NiRUNELEM/imugi-addons/main/addons_catalog.json
```

## Repositories

- **App:** [NiRUNELEM/imugi-hub](https://github.com/NiRUNELEM/imugi-hub) ([Releases](https://github.com/NiRUNELEM/imugi-hub/releases/latest))
- **Instances:** [NiRUNELEM/imugi-instances](https://github.com/NiRUNELEM/imugi-instances)
- **Language Packs:** [NiRUNELEM/imugi-lang-packs](https://github.com/NiRUNELEM/imugi-lang-packs)
- **Add-ons:** [NiRUNELEM/imugi-addons](https://github.com/NiRUNELEM/imugi-addons)

## ใบอนุญาตและข้อสงวนสิทธิ์

ซอร์สโค้ด Add-on และ metadata ของแคตตาล็อกในรีโพนี้อยู่ภายใต้ [MIT License](LICENSE) เครื่องมือทำงานเฉพาะกับตัวเกมแท้ที่ติดตั้งไว้บนเครื่องของผู้ใช้แล้วเท่านั้น ไม่แจกไฟล์รันเกม ไฟล์เกมต้นฉบับ คีย์ถอดรหัส หรือ DLL ฉีดโค้ด ชื่อเกมและเครื่องหมายการค้าเป็นลิขสิทธิ์ของเจ้าของสิทธิ์นั้นๆ
