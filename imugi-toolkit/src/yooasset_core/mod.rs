pub mod crc32;
pub mod csv_lang;
pub mod language_table;
pub mod lz4_codec;
pub mod lz4_optimal;
pub mod mmap_codec;
pub mod serialized_file;
pub mod texture2d;
pub mod thai_shaper;
pub mod unity_bundle;
pub mod vstring_pool;
pub mod yoo_manifest;

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn crc32_gf2_patch_matches_target_exactly() {
        let mut buf = b"hello unity localization world 1234567890".to_vec();
        let target = crc32::compute(&buf);
        buf[6] ^= 0x5A;
        buf[12] ^= 0xA5;
        assert_ne!(crc32::compute(&buf), target);
        let pos = buf.len() - 4;
        assert!(crc32::patch_crc32(&mut buf, target, pos).unwrap());
        assert_eq!(crc32::compute(&buf), target);
    }

    #[test]
    fn lz4_hc_and_optimal_roundtrip() {
        let sample = b"Azur Promilia Thai Localization Patcher 0123456789 ".repeat(40);
        let c_hc = lz4_codec::compress_block_hc(&sample);
        let c_opt = lz4_codec::compress_block_optimal(&sample);
        assert!(c_opt.len() <= c_hc.len());
        assert_eq!(lz4_codec::decompress_block(&c_hc, sample.len()).unwrap(), sample);
        assert_eq!(lz4_codec::decompress_block(&c_opt, sample.len()).unwrap(), sample);
    }

    #[test]
    fn csv_lang_patch_preserves_bom_and_replaces_jp_column() {
        let csv = "\u{FEFF}key,jp,cht\nK1,\"こんにちは,世界\",你好\nK2,設定,設定\n";
        let mut rep = HashMap::new();
        rep.insert("K1".to_string(), "สวัสดี, โลก".to_string());
        rep.insert("K2".to_string(), "ตั้งค่า".to_string());
        let (out, total, replaced) = csv_lang::patch_built_in_lang_csv(csv, &rep).unwrap();
        assert_eq!((total, replaced), (2, 2));
        assert!(out.starts_with('\u{FEFF}'));
        let read_back = csv_lang::read_built_in_lang_csv(&out).unwrap();
        assert_eq!(read_back[0], ("K1".to_string(), "สวัสดี, โลก".to_string()));
        assert_eq!(read_back[1], ("K2".to_string(), "ตั้งค่า".to_string()));
    }
}
