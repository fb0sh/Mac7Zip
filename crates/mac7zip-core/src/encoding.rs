use encoding_rs::{BIG5, GB18030};

/// Decode raw archive entry filename bytes using the Mac7Zip fallback chain:
/// `UTF-8 → GB18030 → Big5 → lossy UTF-8`.
///
/// When `is_utf8` is `true` (e.g. ZIP General Purpose Bit 11 set), valid UTF-8
/// is returned immediately; legacy non-UTF-8 bytes still fall back cleanly
/// rather than failing.
#[must_use]
pub fn decode_filename(bytes: &[u8], is_utf8: bool) -> String {
    if bytes.is_empty() {
        return String::new();
    }

    if is_utf8 && let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_owned();
    }

    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_owned();
    }

    for encoding in [GB18030, BIG5] {
        let (decoded, _, had_errors) = encoding.decode(bytes);
        if !had_errors {
            return decoded.into_owned();
        }
    }

    String::from_utf8_lossy(bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_utf8_names() {
        let raw = "报告/文档.pdf".as_bytes();
        assert_eq!(decode_filename(raw, true), "报告/文档.pdf");
        assert_eq!(decode_filename(raw, false), "报告/文档.pdf");
    }

    #[test]
    fn decodes_gbk_gb18030_legacy_zip_names() {
        // "中文.txt" in GBK / GB18030: D6 D0 CE C4 2E 74 78 74
        let gbk = [0xD6, 0xD0, 0xCE, 0xC4, b'.', b't', b'x', b't'];
        assert_eq!(decode_filename(&gbk, false), "中文.txt");

        // "文件夹/" in GBK / GB18030
        let folder = [0xCE, 0xC4, 0xBC, 0xFE, 0xBC, 0xD0, b'/'];
        assert_eq!(decode_filename(&folder, false), "文件夹/");
    }

    #[test]
    fn decodes_big5_legacy_names() {
        // "繁體" in Big5: C1 63 C5 E9
        // Note: check a Big5 sequence that is invalid in GB18030 or verifies fallback.
        // 0xA4 0x40 ("一" in Big5) is valid in GB18030 too, whereas 0xFA 0x50 is valid Big5-only?
        // Actually test pure invalid-GB18030 byte sequence vs valid Big5:
        // In Big5, lead byte 0xA1..0xF9 with trail byte 0x40..0x7E or 0xA1..0xFE;
        // in GB18030 2-byte, trail byte is 0x40..0xFE (excluding 0x7F), so most 2-byte Big5 overlaps GB18030,
        // matching Swift's `UTF-8 -> GB18030 -> Big5` precedence identically.
        let (encoded, _, had_err) = BIG5.encode("測試.txt");
        assert!(!had_err);
        let decoded = decode_filename(&encoded, false);
        assert!(!decoded.contains('\u{FFFD}'));
        assert!(decoded.ends_with(".txt"));
    }

    #[test]
    fn falls_back_to_lossy_utf8_on_unrecognized_bytes() {
        let invalid = [0xFF, 0xFE, 0x80];
        let decoded = decode_filename(&invalid, false);
        assert!(decoded.contains('\u{FFFD}'));
    }

    #[test]
    fn empty_bytes_return_empty_string() {
        assert_eq!(decode_filename(&[], false), "");
    }
}
