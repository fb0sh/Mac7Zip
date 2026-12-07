use std::fs::File;
use std::io::{BufReader, Cursor, Read};
use std::path::Path;

use bzip2::read::MultiBzDecoder;
use flate2::read::MultiGzDecoder;
use lzma_rust2::XzReader;
use ruzstd::decoding::StreamingDecoder;
use sevenz_rust2::{Archive as SevenZArchive, ArchiveReader, EntryDecision, NtTime, Password};
use zip::ZipArchive;
use zip::result::ZipError;

use crate::encoding::decode_filename;
use crate::error::{CoreError, Result};
use crate::format::{ArchiveFormat, MAGIC_BYTE_COUNT};

/// Metadata describing a single entry inside an archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveEntry {
    pub path: String,
    pub size: u64,
    pub packed_size: u64,
    pub is_directory: bool,
    /// Unix epoch timestamp in seconds, if present in archive metadata.
    pub modified_unix_secs: Option<i64>,
    /// Uppercase 8-digit hexadecimal CRC-32 string, if available.
    pub crc: Option<String>,
    pub is_encrypted: bool,
    pub method: Option<String>,
    /// Symbolic link target path when the archive reports one.
    pub link_target: Option<String>,
}

/// Lists entries inside an archive purely in-process.
///
/// Supports ZIP, 7z, TAR, TAR.GZ/TGZ, TAR.BZ2/TBZ2, TAR.XZ/TXZ, TAR.ZST,
/// and single-file GZ/BZ2/XZ/ZST streams. Returns [`CoreError::UnsupportedFormat`]
/// for RAR or unrecognized files so callers can route to the `7zz` fallback.
pub fn list_entries(archive_path: &Path, password: Option<&str>) -> Result<Vec<ArchiveEntry>> {
    let format = ArchiveFormat::detect_from_path(archive_path)
        .or_else(|| ArchiveFormat::detect_from_name(archive_path))
        .ok_or_else(|| CoreError::Corrupt("unable to detect archive format".to_owned()))?;

    match format {
        ArchiveFormat::Zip => list_zip(archive_path),
        ArchiveFormat::SevenZip => list_7z(archive_path, password),
        ArchiveFormat::Tar => {
            let file = File::open(archive_path)?;
            list_tar_reader(BufReader::new(file))
        }
        ArchiveFormat::Gzip | ArchiveFormat::Bzip2 | ArchiveFormat::Xz | ArchiveFormat::Zstd => {
            list_compressed_stream(archive_path, format)
        }
        ArchiveFormat::Rar => Err(CoreError::UnsupportedFormat(
            format.display_name().to_owned(),
        )),
    }
}

/// Extracts a single archive entry directly into memory, enforcing a hard
/// `max_bytes` upper bound so hostile or oversized entries cannot cause OOM.
pub fn extract_entry_bytes(
    archive_path: &Path,
    entry_path: &str,
    max_bytes: usize,
    password: Option<&str>,
) -> Result<Vec<u8>> {
    let format = ArchiveFormat::detect_from_path(archive_path)
        .or_else(|| ArchiveFormat::detect_from_name(archive_path))
        .ok_or_else(|| CoreError::Corrupt("unable to detect archive format".to_owned()))?;

    match format {
        ArchiveFormat::Zip => {
            extract_zip_entry_bytes(archive_path, entry_path, max_bytes, password)
        }
        ArchiveFormat::SevenZip => {
            extract_7z_entry_bytes(archive_path, entry_path, max_bytes, password)
        }
        ArchiveFormat::Tar => {
            let file = File::open(archive_path)?;
            extract_tar_entry_bytes(BufReader::new(file), entry_path, max_bytes)
        }
        ArchiveFormat::Gzip | ArchiveFormat::Bzip2 | ArchiveFormat::Xz | ArchiveFormat::Zstd => {
            extract_compressed_stream_entry_bytes(archive_path, format, entry_path, max_bytes)
        }
        ArchiveFormat::Rar => Err(CoreError::UnsupportedFormat(
            format.display_name().to_owned(),
        )),
    }
}

/// Minimal in-memory ZIP central-directory parser matching legacy ZIP name recovery
/// (including raw buffers containing only central-directory + EOCD records).
#[must_use]
pub fn list_zip_central_directory_from_bytes(data: &[u8]) -> Option<Vec<ArchiveEntry>> {
    if data.len() < 22 {
        return None;
    }
    let eocd = find_zip_eocd(data)?;
    let total = usize::from(read_le_u16(data, eocd + 10)?);
    let cd_offset = usize::try_from(read_le_u32(data, eocd + 16)?).ok()?;

    let mut cursor = cd_offset;
    let mut entries = Vec::with_capacity(total.min(4096));
    for _ in 0..total {
        if cursor.saturating_add(46) > data.len() {
            break;
        }
        if read_le_u32(data, cursor)? != 0x0201_4B50 {
            break;
        }
        let flags = read_le_u16(data, cursor + 8)?;
        let crc = read_le_u32(data, cursor + 16)?;
        let compressed = u64::from(read_le_u32(data, cursor + 20)?);
        let uncompressed = u64::from(read_le_u32(data, cursor + 24)?);
        let name_len = usize::from(read_le_u16(data, cursor + 28)?);
        let extra_len = usize::from(read_le_u16(data, cursor + 30)?);
        let comment_len = usize::from(read_le_u16(data, cursor + 32)?);

        let name_start = cursor + 46;
        let name_end = name_start.checked_add(name_len)?;
        if name_end > data.len() {
            break;
        }
        let is_utf8 = (flags & 0x0800) != 0;
        let is_encrypted = (flags & 0x0001) != 0;
        let path = decode_filename(&data[name_start..name_end], is_utf8);
        let is_directory = path.ends_with('/');

        entries.push(ArchiveEntry {
            path,
            size: uncompressed,
            packed_size: compressed,
            is_directory,
            modified_unix_secs: None,
            crc: (crc != 0).then(|| format!("{crc:08X}")),
            is_encrypted,
            method: None,
            link_target: None,
        });

        cursor = name_end.checked_add(extra_len)?.checked_add(comment_len)?;
    }

    (!entries.is_empty()).then_some(entries)
}

fn find_zip_eocd(data: &[u8]) -> Option<usize> {
    let lower = data.len().saturating_sub(22 + 65_535);
    let mut i = data.len().checked_sub(22)?;
    loop {
        if read_le_u32(data, i) == Some(0x0605_4B50) {
            return Some(i);
        }
        if i == lower {
            return None;
        }
        i -= 1;
    }
}

fn read_le_u16(data: &[u8], offset: usize) -> Option<u16> {
    let bytes: [u8; 2] = data.get(offset..offset.checked_add(2)?)?.try_into().ok()?;
    Some(u16::from_le_bytes(bytes))
}

fn read_le_u32(data: &[u8], offset: usize) -> Option<u32> {
    let bytes: [u8; 4] = data.get(offset..offset.checked_add(4)?)?.try_into().ok()?;
    Some(u32::from_le_bytes(bytes))
}

// ---------------------------------------------------------------------------
// ZIP
// ---------------------------------------------------------------------------

fn list_zip(archive_path: &Path) -> Result<Vec<ArchiveEntry>> {
    let file = File::open(archive_path)?;
    let mut archive = ZipArchive::new(BufReader::new(file)).map_err(map_zip_error)?;

    let mut entries = Vec::with_capacity(archive.len());
    for i in 0..archive.len() {
        let entry = archive.by_index_raw(i).map_err(map_zip_error)?;
        let raw_name = entry.name_raw();
        let path = decode_filename(raw_name, false);
        if path.is_empty() {
            continue;
        }

        let is_directory = entry.is_dir() || path.ends_with('/');
        let modified_unix_secs = entry.last_modified().and_then(dos_datetime_to_unix_secs);
        let crc_val = entry.crc32();
        let crc = if is_directory && crc_val == 0 {
            None
        } else {
            Some(format!("{crc_val:08X}"))
        };
        let method = Some(format!("{:?}", entry.compression()));
        let is_encrypted = entry.encrypted();
        let size = entry.size();
        let packed_size = entry.compressed_size();

        let link_target = if entry.is_symlink() && !is_encrypted {
            drop(entry);
            archive
                .by_index(i)
                .ok()
                .and_then(|mut f| read_bounded(&mut f, 4096).ok())
                .map(|b| decode_filename(&b, false))
        } else {
            None
        };

        entries.push(ArchiveEntry {
            path,
            size,
            packed_size,
            is_directory,
            modified_unix_secs,
            crc,
            is_encrypted,
            method,
            link_target,
        });
    }

    Ok(entries)
}

fn extract_zip_entry_bytes(
    archive_path: &Path,
    target_path: &str,
    max_bytes: usize,
    password: Option<&str>,
) -> Result<Vec<u8>> {
    let file = File::open(archive_path)?;
    let mut archive = ZipArchive::new(BufReader::new(file)).map_err(map_zip_error)?;

    let mut matched_index = None;
    for i in 0..archive.len() {
        let raw = archive.by_index_raw(i).map_err(map_zip_error)?;
        let decoded = decode_filename(raw.name_raw(), false);
        if paths_match(&decoded, target_path) {
            matched_index = Some(i);
            break;
        }
    }

    let idx = matched_index.ok_or_else(|| CoreError::EntryNotFound(target_path.to_owned()))?;
    if let Some(pw) = password {
        let mut entry = archive
            .by_index_decrypt(idx, pw.as_bytes())
            .map_err(map_zip_error)?;
        read_bounded(&mut entry, max_bytes)
    } else {
        let mut entry = archive.by_index(idx).map_err(map_zip_error)?;
        read_bounded(&mut entry, max_bytes)
    }
}

fn map_zip_error(err: ZipError) -> CoreError {
    match err {
        ZipError::Io(e) => CoreError::Io(e),
        ZipError::InvalidPassword => CoreError::WrongPassword,
        ZipError::UnsupportedArchive(msg) => {
            if msg.to_ascii_lowercase().contains("password") {
                CoreError::PasswordRequired
            } else {
                CoreError::UnsupportedFormat(msg.to_owned())
            }
        }
        ZipError::InvalidArchive(msg) => CoreError::Corrupt(msg.into_owned()),
        ZipError::FileNotFound => CoreError::EntryNotFound("entry not found".to_owned()),
        other => CoreError::Corrupt(other.to_string()),
    }
}

/// Convert a ZIP DOS timestamp (`zip::DateTime`) to Unix epoch seconds (UTC).
fn dos_datetime_to_unix_secs(dt: zip::DateTime) -> Option<i64> {
    let year = i64::from(dt.year());
    let month = i64::from(dt.month());
    let day = i64::from(dt.day());
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let days = days_from_civil(year, month, day);
    let secs = days
        .checked_mul(86_400)?
        .checked_add(i64::from(dt.hour()) * 3_600)?
        .checked_add(i64::from(dt.minute()) * 60)?
        .checked_add(i64::from(dt.second()))?;
    Some(secs)
}

/// Howard Hinnant's civil-to-days algorithm (days since 1970-01-01).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = month + if month > 2 { -3 } else { 9 };
    let doy = (153 * m + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

// ---------------------------------------------------------------------------
// 7z
// ---------------------------------------------------------------------------

fn list_7z(archive_path: &Path, password: Option<&str>) -> Result<Vec<ArchiveEntry>> {
    let pw = password.map_or_else(Password::empty, Password::from);
    let archive = SevenZArchive::open_with_password(archive_path, &pw).map_err(map_7z_error)?;

    let mut entries = Vec::with_capacity(archive.files.len());
    for (idx, file) in archive.files.iter().enumerate() {
        if file.is_anti_item || file.name.is_empty() {
            continue;
        }
        let modified_unix_secs = file
            .has_last_modified_date
            .then(|| nt_time_to_unix_secs(file.last_modified_date))
            .flatten();
        let crc = file.has_crc.then(|| format!("{:08X}", file.crc));
        let is_encrypted = archive.is_file_encrypted(idx);
        let method = sevenz_block_method(&archive, idx);

        entries.push(ArchiveEntry {
            path: file.name.clone(),
            size: file.size,
            packed_size: file.compressed_size,
            is_directory: file.is_directory,
            modified_unix_secs,
            crc,
            is_encrypted,
            method,
            link_target: None,
        });
    }

    Ok(entries)
}

fn extract_7z_entry_bytes(
    archive_path: &Path,
    target_path: &str,
    max_bytes: usize,
    password: Option<&str>,
) -> Result<Vec<u8>> {
    let pw = password.map_or_else(Password::empty, Password::from);
    let mut reader = ArchiveReader::open(archive_path, pw).map_err(map_7z_error)?;

    let mut extracted: Option<Result<Vec<u8>>> = None;
    let iter_res = reader.for_each_entries_with_decision(|entry, r| {
        if paths_match(&entry.name, target_path) {
            if entry.is_directory {
                extracted = Some(Ok(Vec::new()));
            } else {
                extracted = Some(read_bounded(r, max_bytes));
            }
            Ok(EntryDecision::Stop)
        } else {
            Ok(EntryDecision::Continue)
        }
    });

    if let Some(res) = extracted {
        return res;
    }

    iter_res.map_err(map_7z_error)?;
    Err(CoreError::EntryNotFound(target_path.to_owned()))
}

fn sevenz_block_method(archive: &SevenZArchive, file_index: usize) -> Option<String> {
    let block_idx = (*archive.stream_map.file_block_index.get(file_index)?)?;
    let block = archive.blocks.get(block_idx)?;
    let names: Vec<&'static str> = block
        .coders
        .iter()
        .filter_map(|coder| {
            let id = coder.encoder_method_id();
            match id {
                sevenz_rust2::EncoderMethod::ID_COPY => Some("Copy"),
                sevenz_rust2::EncoderMethod::ID_LZMA => Some("LZMA"),
                sevenz_rust2::EncoderMethod::ID_LZMA2 => Some("LZMA2"),
                sevenz_rust2::EncoderMethod::ID_BZIP2 => Some("BZip2"),
                sevenz_rust2::EncoderMethod::ID_DEFLATE => Some("Deflate"),
                sevenz_rust2::EncoderMethod::ID_PPMD => Some("PPMD"),
                sevenz_rust2::EncoderMethod::ID_AES256_SHA256 => Some("7zAES"),
                sevenz_rust2::EncoderMethod::ID_ZSTD => Some("ZSTD"),
                _ => None,
            }
        })
        .collect();
    (!names.is_empty()).then(|| names.join(" "))
}

fn nt_time_to_unix_secs(nt: NtTime) -> Option<i64> {
    const TICKS_PER_SEC: u64 = 10_000_000;
    let raw = u64::from(nt);
    let unix_epoch = u64::from(NtTime::UNIX_EPOCH);
    if raw == 0 {
        return None;
    }
    if raw >= unix_epoch {
        i64::try_from((raw - unix_epoch) / TICKS_PER_SEC).ok()
    } else {
        let diff = (unix_epoch - raw) / TICKS_PER_SEC;
        i64::try_from(diff).ok().map(|v| -v)
    }
}

fn map_7z_error(err: sevenz_rust2::Error) -> CoreError {
    match err {
        sevenz_rust2::Error::PasswordRequired => CoreError::PasswordRequired,
        sevenz_rust2::Error::MaybeBadPassword(_) => CoreError::WrongPassword,
        sevenz_rust2::Error::UnsupportedCompressionMethod(m) => CoreError::UnsupportedFormat(m),
        sevenz_rust2::Error::Unsupported(m) => CoreError::UnsupportedFormat(m.into_owned()),
        sevenz_rust2::Error::Io(e, _) => CoreError::Io(e),
        sevenz_rust2::Error::FileOpen(e, _) => CoreError::Io(e),
        other => CoreError::Corrupt(other.to_string()),
    }
}

// ---------------------------------------------------------------------------
// TAR & single-stream compressed archives (GZ / BZ2 / XZ / ZSTD)
// ---------------------------------------------------------------------------

fn open_decompressor(path: &Path, format: ArchiveFormat) -> Result<Box<dyn Read>> {
    let file = BufReader::new(File::open(path)?);
    let reader: Box<dyn Read> = match format {
        ArchiveFormat::Gzip => Box::new(MultiGzDecoder::new(file)),
        ArchiveFormat::Bzip2 => Box::new(MultiBzDecoder::new(file)),
        ArchiveFormat::Xz => Box::new(XzReader::new(file, true)),
        ArchiveFormat::Zstd => {
            let dec = StreamingDecoder::new(file).map_err(|e| CoreError::Corrupt(e.to_string()))?;
            Box::new(dec)
        }
        other => {
            return Err(CoreError::UnsupportedFormat(
                other.display_name().to_owned(),
            ));
        }
    };
    Ok(reader)
}

fn list_compressed_stream(archive_path: &Path, format: ArchiveFormat) -> Result<Vec<ArchiveEntry>> {
    let mut reader = open_decompressor(archive_path, format)?;
    let mut head = [0u8; MAGIC_BYTE_COUNT];
    let n = read_up_to(&mut reader, &mut head)?;
    if n == 0 {
        return Ok(Vec::new());
    }

    if ArchiveFormat::detect_from_magic(&head[..n]) == Some(ArchiveFormat::Tar) {
        let chained = Cursor::new(head[..n].to_vec()).chain(reader);
        return list_tar_reader(chained);
    }

    // Single compressed file (e.g. `notes.txt.gz`): compute uncompressed size by streaming.
    let mut total = u64::try_from(n).unwrap_or(0);
    let mut sink = [0u8; 64 * 1024];
    loop {
        let read = reader.read(&mut sink)?;
        if read == 0 {
            break;
        }
        total = total.saturating_add(u64::try_from(read).unwrap_or(0));
    }

    let packed_size = std::fs::metadata(archive_path)
        .map(|m| m.len())
        .unwrap_or(0);
    let inner_name = strip_stream_extension(archive_path);
    Ok(vec![ArchiveEntry {
        path: inner_name,
        size: total,
        packed_size,
        is_directory: false,
        modified_unix_secs: None,
        crc: None,
        is_encrypted: false,
        method: Some(format.display_name().to_owned()),
        link_target: None,
    }])
}

fn extract_compressed_stream_entry_bytes(
    archive_path: &Path,
    format: ArchiveFormat,
    target_path: &str,
    max_bytes: usize,
) -> Result<Vec<u8>> {
    let mut reader = open_decompressor(archive_path, format)?;
    let mut head = [0u8; MAGIC_BYTE_COUNT];
    let n = read_up_to(&mut reader, &mut head)?;
    if n == 0 {
        return Err(CoreError::EntryNotFound(target_path.to_owned()));
    }

    if ArchiveFormat::detect_from_magic(&head[..n]) == Some(ArchiveFormat::Tar) {
        let chained = Cursor::new(head[..n].to_vec()).chain(reader);
        return extract_tar_entry_bytes(chained, target_path, max_bytes);
    }

    let inner_name = strip_stream_extension(archive_path);
    if !paths_match(&inner_name, target_path) {
        return Err(CoreError::EntryNotFound(target_path.to_owned()));
    }

    let mut chained = Cursor::new(head[..n].to_vec()).chain(reader);
    read_bounded(&mut chained, max_bytes)
}

fn list_tar_reader<R: Read>(reader: R) -> Result<Vec<ArchiveEntry>> {
    let mut archive = tar::Archive::new(reader);
    let mut entries = Vec::new();

    for entry_res in archive.entries()? {
        let entry = entry_res?;
        let raw_path = entry.path_bytes();
        let path = decode_filename(&raw_path, false);
        if path.is_empty() {
            continue;
        }
        let header = entry.header();
        let entry_type = header.entry_type();
        let is_directory = entry_type.is_dir() || path.ends_with('/');
        let size = header.size().unwrap_or(0);
        let modified_unix_secs = header.mtime().ok().and_then(|m| i64::try_from(m).ok());
        let link_target = entry.link_name_bytes().map(|b| decode_filename(&b, false));

        entries.push(ArchiveEntry {
            path,
            size,
            packed_size: size,
            is_directory,
            modified_unix_secs,
            crc: None,
            is_encrypted: false,
            method: Some("TAR".to_owned()),
            link_target,
        });
    }

    Ok(entries)
}

fn extract_tar_entry_bytes<R: Read>(
    reader: R,
    target_path: &str,
    max_bytes: usize,
) -> Result<Vec<u8>> {
    let mut archive = tar::Archive::new(reader);
    for entry_res in archive.entries()? {
        let mut entry = entry_res?;
        let raw_path = entry.path_bytes();
        let path = decode_filename(&raw_path, false);
        if paths_match(&path, target_path) {
            if entry.header().entry_type().is_dir() {
                return Ok(Vec::new());
            }
            return read_bounded(&mut entry, max_bytes);
        }
    }
    Err(CoreError::EntryNotFound(target_path.to_owned()))
}

fn strip_stream_extension(path: &Path) -> String {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("archive");
    for suffix in [".gz", ".gzip", ".bz2", ".bzip2", ".xz", ".zst", ".zstd"] {
        if let Some(stripped) = name.strip_suffix(suffix)
            && !stripped.is_empty()
        {
            return stripped.to_owned();
        }
    }
    name.to_owned()
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn paths_match(candidate: &str, target: &str) -> bool {
    let a = candidate.trim_start_matches("./").trim_end_matches('/');
    let b = target.trim_start_matches("./").trim_end_matches('/');
    a == b
}

fn read_up_to<R: Read>(reader: &mut R, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut total = 0;
    while total < buf.len() {
        let n = reader.read(&mut buf[total..])?;
        if n == 0 {
            break;
        }
        total += n;
    }
    Ok(total)
}

fn read_bounded<R: Read + ?Sized>(reader: &mut R, max_bytes: usize) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        if out.len().saturating_add(n) > max_bytes {
            return Err(CoreError::EntryTooLarge { max_bytes });
        }
        out.extend_from_slice(&buf[..n]);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::GzEncoder;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    fn temp_dir(label: &str) -> std::path::PathBuf {
        let p =
            std::env::temp_dir().join(format!("mac7zip-archive-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn lists_and_extracts_zip_with_memory_bound() {
        let dir = temp_dir("zip");
        let zip_path = dir.join("sample.zip");

        {
            let file = File::create(&zip_path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let opts = SimpleFileOptions::default();
            writer.start_file("docs/hello.txt", opts).unwrap();
            writer.write_all(b"hello rust core").unwrap();
            writer.start_file("big.bin", opts).unwrap();
            writer.write_all(&vec![0x42u8; 2048]).unwrap();
            writer.finish().unwrap();
        }

        let entries = list_entries(&zip_path, None).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].path, "docs/hello.txt");
        assert_eq!(entries[0].size, 15);
        assert!(!entries[0].is_directory);

        let data = extract_entry_bytes(&zip_path, "docs/hello.txt", 1024, None).unwrap();
        assert_eq!(data, b"hello rust core");

        let too_large = extract_entry_bytes(&zip_path, "big.bin", 1024, None);
        assert!(matches!(
            too_large,
            Err(CoreError::EntryTooLarge { max_bytes: 1024 })
        ));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn lists_and_extracts_tar_gz() {
        let dir = temp_dir("targz");
        let archive_path = dir.join("bundle.tar.gz");

        {
            let file = File::create(&archive_path).unwrap();
            let enc = GzEncoder::new(file, Compression::default());
            let mut builder = tar::Builder::new(enc);
            let payload = b"from tar gz";
            let mut header = tar::Header::new_gnu();
            header.set_size(payload.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            builder
                .append_data(&mut header, "sub/readme.txt", &payload[..])
                .unwrap();
            builder.into_inner().unwrap().finish().unwrap();
        }

        let entries = list_entries(&archive_path, None).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].path, "sub/readme.txt");
        assert_eq!(entries[0].size, 11);

        let bytes = extract_entry_bytes(&archive_path, "sub/readme.txt", 1024, None).unwrap();
        assert_eq!(bytes, b"from tar gz");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn lists_and_extracts_7z_archive() {
        let dir = temp_dir("7z");
        let src_dir = dir.join("src");
        std::fs::create_dir_all(&src_dir).unwrap();
        std::fs::write(src_dir.join("note.txt"), b"hello 7z").unwrap();

        let archive_path = dir.join("sample.7z");
        sevenz_rust2::compress_to_path(&src_dir, &archive_path).unwrap();

        let entries = list_entries(&archive_path, None).unwrap();
        assert!(
            entries
                .iter()
                .any(|e| e.path.ends_with("note.txt") && e.size == 8)
        );

        let target = entries
            .iter()
            .find(|e| e.path.ends_with("note.txt"))
            .unwrap()
            .path
            .clone();
        let data = extract_entry_bytes(&archive_path, &target, 1024, None).unwrap();
        assert_eq!(data, b"hello 7z");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_legacy_gbk_zip_central_directory_bytes() {
        fn u16_le(v: u16) -> [u8; 2] {
            v.to_le_bytes()
        }
        fn u32_le(v: u32) -> [u8; 4] {
            v.to_le_bytes()
        }

        let name = [0xD6u8, 0xD0, 0xCE, 0xC4, b'.', b't', b'x', b't']; // 中文.txt in GBK
        let mut cd = Vec::new();
        cd.extend_from_slice(&u32_le(0x0201_4B50));
        cd.extend_from_slice(&u16_le(20));
        cd.extend_from_slice(&u16_le(20));
        cd.extend_from_slice(&u16_le(0)); // flags (not UTF-8)
        cd.extend_from_slice(&u16_le(0));
        cd.extend_from_slice(&u16_le(0));
        cd.extend_from_slice(&u16_le(0));
        cd.extend_from_slice(&u32_le(0));
        cd.extend_from_slice(&u32_le(123));
        cd.extend_from_slice(&u32_le(123));
        cd.extend_from_slice(&u16_le(name.len() as u16));
        cd.extend_from_slice(&u16_le(0));
        cd.extend_from_slice(&u16_le(0));
        cd.extend_from_slice(&u16_le(0));
        cd.extend_from_slice(&u16_le(0));
        cd.extend_from_slice(&u32_le(0));
        cd.extend_from_slice(&u32_le(0));
        cd.extend_from_slice(&name);

        let mut eocd = Vec::new();
        eocd.extend_from_slice(&u32_le(0x0605_4B50));
        eocd.extend_from_slice(&u16_le(0));
        eocd.extend_from_slice(&u16_le(0));
        eocd.extend_from_slice(&u16_le(1));
        eocd.extend_from_slice(&u16_le(1));
        eocd.extend_from_slice(&u32_le(cd.len() as u32));
        eocd.extend_from_slice(&u32_le(0));
        eocd.extend_from_slice(&u16_le(0));

        let mut buf = cd;
        buf.extend_from_slice(&eocd);

        let entries = list_zip_central_directory_from_bytes(&buf).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].path, "中文.txt");
        assert_eq!(entries[0].size, 123);
        assert!(!entries[0].is_directory);
    }
}
