# นโยบายความปลอดภัย (Security Policy)

[English](SECURITY.md) | **ภาษาไทย**

## ขอบเขตที่รองรับ

| ส่วนประกอบ | สถานะ | หมายเหตุ |
| :--- | :--- | :--- |
| `imugi-toolkit` (`Latest`) | รองรับ | CLI แปลและสร้างแพทช์แบบแยกโฟลเดอร์พัก |
| `crates/imugi-core` | รองรับ | โครงสร้างข้อมูล QA แพ็กไฟล์ และจัดรูปภาษาไทย |
| `crates/imugi-yooasset` | รองรับ | โคเดก YooAsset และตัวทำงาน CLI แบบแยกส่วน |
| `addons_catalog.json` | รองรับ | ดัชนีส่วนเสริมพร้อมค่า SHA-256 และลิงก์ลายเซ็น Ed25519 |

## กลไกความปลอดภัยหลัก

- **แยกเอนจินและโฟลเดอร์พัก:** โคเดกเฉพาะเอนจิน (`imugi-yooasset`) แยกจากแกนกลาง (`imugi-core`) และเขียนไฟล์เฉพาะลงโฟลเดอร์พัก `--out-dir` เท่านั้น
- **ตรวจพาธและคอนฟิก:** ปฏิเสธการย้อนพาธ `..` พาธ UNC/device และ symlink/reparse point ของ Windows ใน `driver_config` และไฟล์เอาต์พุต
- **ตรวจขอบเขตและเขียนแบบ Atomic:** ตัวอ่านไบนารีตรวจจำนวนและออฟเซตด้วย checked arithmetic และเขียนแพ็กเอาต์พุตแบบไฟล์ชั่วคราวแล้วเปลี่ยนชื่อ
- **ตรวจคุณภาพคำแปล:** คง `translation_master.json` เป็น Pure Unicode และตรวจแท็ก ตัวแปร รวมถึงความกว้างฟอนต์ `.ttf` ก่อนแพ็ก

## ขอบเขตและความไว้วางใจ

- ส่วนเสริมทางการลงนามด้วย Ed25519 แบบออฟไลน์ (`.sig`) ร่วมกับ `bundle_sha256` และ `exe_sha256` และรันในแซนด์บ็อกซ์ Windows AppContainer แบบไร้เครือข่ายพร้อม Job Object ของ Imugi Hub
- ทำงานเฉพาะบนไฟล์เกมในเครื่องผู้ใช้โดยไม่ฉีด DLL/HybridCLR ไม่ใช้ไดรเวอร์ และไม่แก้ Windows Registry

## การแจ้งช่องโหว่

- **แจ้งแบบส่วนตัว (แนะนำ):** [เปิด GitHub Security Advisory](https://github.com/NiRUNELEM/imugi-addons/security/advisories/new)
- **บั๊กทั่วไป:** [เปิด GitHub Issue](https://github.com/NiRUNELEM/imugi-addons/issues)

ห้ามอัปโหลดไฟล์เกม คีย์ถอดรหัส หรือ `.release-keys/`
