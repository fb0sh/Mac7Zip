use std::fs::File;
use std::io::Read;
use std::path::Path;

/// Number of leading bytes read when sniffing an archive's magic signature.
/// 512 bytes covers all supported signatures including the classic tar header checksum.
pub const MAGIC_BYTE_COUNT: usize = 512;

/// Archive and compressed-stream formats recognized by Mac7Zip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ArchiveFormat {
    SevenZip,
    Zip,
    Tar,
    Gzip,
    Bzip2,
    Xz,
    Zstd,
    Rar,
}

impl ArchiveFormat {
    /// Human-readable short name matching the Swift `ArchiveFormat.displayName`.
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::SevenZip => "7z",
            Self::Zip => "ZIP",
            Self::Tar => "TAR",
            Self::Gzip => "GZIP",
            Self::Bzip2 => "BZIP2",
            Self::Xz => "XZ",
            Self::Zstd => "ZSTD",
            Self::Rar => "RAR",
        }
    }

    /// Formats Mac7Zip is allowed to create.
    /// RAR creation is permanently disallowed by the unRAR license restriction.
    #[must_use]
    pub const fn can_create(self) -> bool {
        matches!(self, Self::SevenZip | Self::Zip)
    }

    /// Whether `mac7zip-core` can list and extract this format natively in-process
    /// without invoking bundled `7zz`.
    #[must_use]
    pub const fn is_native_read_supported(self) -> bool {
        !matches!(self, Self::Rar)
    }

    /// Detect format purely from leading magic bytes, ignoring file extensions.
    #[must_use]
    pub fn detect_from_magic(bytes: &[u8]) -> Option<Self> {
        if has_sig(bytes, 0, &[0x37, 0x7A, 0xBC, 0xAF, 0x27, 0x1C]) {
            return Some(Self::SevenZip);
        }
        if has_sig(bytes, 0, &[0x50, 0x4B, 0x03, 0x04])
            || has_sig(bytes, 0, &[0x50, 0x4B, 0x05, 0x06])
            || has_sig(bytes, 0, &[0x50, 0x4B, 0x07, 0x08])
        {
            return Some(Self::Zip);
        }
        if has_sig(bytes, 0, &[0x52, 0x61, 0x72, 0x21, 0x1A, 0x07]) {
            return Some(Self::Rar);
        }
        if has_sig(bytes, 0, &[0x1F, 0x8B]) {
            return Some(Self::Gzip);
        }
        if has_sig(bytes, 0, b"BZh") {
            return Some(Self::Bzip2);
        }
        if has_sig(bytes, 0, &[0xFD, 0x37, 0x7A, 0x58, 0x5A, 0x00]) {
            return Some(Self::Xz);
        }
        if has_sig(bytes, 0, &[0x28, 0xB5, 0x2F, 0xFD]) {
            return Some(Self::Zstd);
        }
        if has_sig(bytes, 257, b"ustar") || looks_like_tar(bytes) {
            return Some(Self::Tar);
        }
        None
    }

    /// Detect format by reading up to [`MAGIC_BYTE_COUNT`] bytes from `path`.
    /// Directories and unreadable files return `None`.
    #[must_use]
    pub fn detect_from_path(path: &Path) -> Option<Self> {
        let meta = std::fs::metadata(path).ok()?;
        if meta.is_dir() {
            return None;
        }
        let mut file = File::open(path).ok()?;
        let mut buf = [0u8; MAGIC_BYTE_COUNT];
        let mut read_total = 0usize;
        while read_total < buf.len() {
            match file.read(&mut buf[read_total..]) {
                Ok(0) => break,
                Ok(n) => read_total += n,
                Err(_) => return None,
            }
        }
        if read_total == 0 {
            return None;
        }
        Self::detect_from_magic(&buf[..read_total])
    }

    /// Extension-only fallback for callers that do not have a readable file.
    #[must_use]
    pub fn detect_from_name(path: &Path) -> Option<Self> {
        let name = path.file_name()?.to_str()?.to_ascii_lowercase();
        if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
            return Some(Self::Gzip);
        }
        if name.ends_with(".tar.bz2") || name.ends_with(".tbz2") {
            return Some(Self::Bzip2);
        }
        if name.ends_with(".tar.xz") || name.ends_with(".txz") {
            return Some(Self::Xz);
        }
        if name.ends_with(".tar.zst") || name.ends_with(".tzst") {
            return Some(Self::Zstd);
        }
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "7z" => Some(Self::SevenZip),
            "zip" | "jar" | "xpi" | "apk" | "epub" | "cbz" | "docx" | "xlsx" | "pptx" | "odt" => {
                Some(Self::Zip)
            }
            "tar" => Some(Self::Tar),
            "gz" | "gzip" => Some(Self::Gzip),
            "bz2" | "bzip2" => Some(Self::Bzip2),
            "xz" => Some(Self::Xz),
            "zst" | "zstd" => Some(Self::Zstd),
            "rar" => Some(Self::Rar),
            _ => None,
        }
    }
}

fn has_sig(bytes: &[u8], offset: usize, sig: &[u8]) -> bool {
    bytes
        .get(offset..offset.saturating_add(sig.len()))
        .is_some_and(|slice| slice == sig)
}

/// Classic tar heuristic: a 512-byte header whose octal checksum at bytes 148..156
/// matches the unsigned sum of all 512 bytes with bytes 148..156 treated as ASCII spaces.
fn looks_like_tar(header: &[u8]) -> bool {
    if header.len() < 512 || header[0] == 0 {
        return false;
    }

    let mut octal_digits = String::new();
    for &byte in &header[148..156] {
        if byte == 0 || byte == 0x20 {
            if !octal_digits.is_empty() {
                break;
            }
            continue;
        }
        if !(b'0'..=b'7').contains(&byte) {
            return false;
        }
        octal_digits.push(char::from(byte));
    }

    if octal_digits.is_empty() {
        return false;
    }
    let Ok(stored) = u32::from_str_radix(&octal_digits, 8) else {
        return false;
    };

    let mut sum: u32 = 0;
    for (idx, &byte) in header[..512].iter().enumerate() {
        let value = if (148..156).contains(&idx) {
            0x20u32
        } else {
            u32::from(byte)
        };
        sum = sum.saturating_add(value);
    }
    sum == stored
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn padded(sig: &[u8], len: usize) -> Vec<u8> {
        let mut v = sig.to_vec();
        if v.len() < len {
            v.resize(len, 0);
        }
        v
    }

    #[test]
    fn detects_known_magic_signatures() {
        assert_eq!(
            ArchiveFormat::detect_from_magic(&padded(&[0x37, 0x7A, 0xBC, 0xAF, 0x27, 0x1C], 32)),
            Some(ArchiveFormat::SevenZip)
        );
        for sig in [
            [0x50, 0x4B, 0x03, 0x04],
            [0x50, 0x4B, 0x05, 0x06],
            [0x50, 0x4B, 0x07, 0x08],
        ] {
            assert_eq!(
                ArchiveFormat::detect_from_magic(&padded(&sig, 32)),
                Some(ArchiveFormat::Zip)
            );
        }
        assert_eq!(
            ArchiveFormat::detect_from_magic(&padded(&[0x52, 0x61, 0x72, 0x21, 0x1A, 0x07, 0], 32)),
            Some(ArchiveFormat::Rar)
        );
        assert_eq!(
            ArchiveFormat::detect_from_magic(&padded(&[0x1F, 0x8B], 32)),
            Some(ArchiveFormat::Gzip)
        );
        assert_eq!(
            ArchiveFormat::detect_from_magic(&padded(b"BZh9", 32)),
            Some(ArchiveFormat::Bzip2)
        );
        assert_eq!(
            ArchiveFormat::detect_from_magic(&padded(&[0xFD, 0x37, 0x7A, 0x58, 0x5A, 0x00], 32)),
            Some(ArchiveFormat::Xz)
        );
        assert_eq!(
            ArchiveFormat::detect_from_magic(&padded(&[0x28, 0xB5, 0x2F, 0xFD], 32)),
            Some(ArchiveFormat::Zstd)
        );
    }

    #[test]
    fn detects_tar_ustar_and_classic_checksum() {
        let mut ustar = [0u8; 512];
        ustar[..4].copy_from_slice(b"file");
        ustar[257..262].copy_from_slice(b"ustar");
        assert_eq!(
            ArchiveFormat::detect_from_magic(&ustar),
            Some(ArchiveFormat::Tar)
        );

        let mut classic = [0u8; 512];
        classic[..8].copy_from_slice(b"oldstyle");
        classic[148..156].fill(0x20);
        let sum: u32 = classic.iter().map(|&b| u32::from(b)).sum();
        let octal = format!("{sum:06o}\0 ");
        classic[148..156].copy_from_slice(octal.as_bytes());
        assert_eq!(
            ArchiveFormat::detect_from_magic(&classic),
            Some(ArchiveFormat::Tar)
        );
    }

    #[test]
    fn rejects_unknown_and_empty_bytes() {
        assert_eq!(ArchiveFormat::detect_from_magic(b""), None);
        assert_eq!(
            ArchiveFormat::detect_from_magic(&padded(b"hello world", 512)),
            None
        );
    }

    #[test]
    fn content_detection_beats_misleading_extension_and_rejects_directories() {
        let dir = std::env::temp_dir().join(format!("mac7zip-format-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(ArchiveFormat::detect_from_path(&dir), None);

        let misnamed = dir.join("actually-zip.7z");
        let mut f = File::create(&misnamed).unwrap();
        f.write_all(&padded(&[0x50, 0x4B, 0x03, 0x04], 64)).unwrap();
        assert_eq!(
            ArchiveFormat::detect_from_path(&misnamed),
            Some(ArchiveFormat::Zip)
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rar_creation_is_always_disallowed() {
        assert!(!ArchiveFormat::Rar.can_create());
        assert!(ArchiveFormat::SevenZip.can_create());
        assert!(ArchiveFormat::Zip.can_create());
    }
}
