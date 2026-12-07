//! Thin UniFFI entry point bridging Swift (`Mac7Zip`, `Mac7ZipPreview`, and
//! `Mac7ZipTests`) to [`mac7zip_core`].
//!
//! Responsibilities are strictly limited to type conversion, error mapping,
//! progress callback forwarding, and cooperative cancellation bridging.
//! Business rules live exclusively in `mac7zip-core`.

#![cfg_attr(test, allow(clippy::unwrap_used))]

use std::path::Path;

use mac7zip_core::{ArchiveEntry, ArchiveFormat, CoreError};
use thiserror::Error;

uniffi::setup_scaffolding!();

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FfiArchiveFormat {
    SevenZip,
    Zip,
    Tar,
    Gzip,
    Bzip2,
    Xz,
    Zstd,
    Rar,
}

impl From<ArchiveFormat> for FfiArchiveFormat {
    fn from(value: ArchiveFormat) -> Self {
        match value {
            ArchiveFormat::SevenZip => Self::SevenZip,
            ArchiveFormat::Zip => Self::Zip,
            ArchiveFormat::Tar => Self::Tar,
            ArchiveFormat::Gzip => Self::Gzip,
            ArchiveFormat::Bzip2 => Self::Bzip2,
            ArchiveFormat::Xz => Self::Xz,
            ArchiveFormat::Zstd => Self::Zstd,
            ArchiveFormat::Rar => Self::Rar,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiArchiveEntry {
    pub path: String,
    pub size: u64,
    pub packed_size: u64,
    pub is_directory: bool,
    pub modified_unix_secs: Option<i64>,
    pub crc: Option<String>,
    pub is_encrypted: bool,
    pub method: Option<String>,
    pub link_target: Option<String>,
}

impl From<ArchiveEntry> for FfiArchiveEntry {
    fn from(entry: ArchiveEntry) -> Self {
        Self {
            path: entry.path,
            size: entry.size,
            packed_size: entry.packed_size,
            is_directory: entry.is_directory,
            modified_unix_secs: entry.modified_unix_secs,
            crc: entry.crc,
            is_encrypted: entry.is_encrypted,
            method: entry.method,
            link_target: entry.link_target,
        }
    }
}

#[derive(Debug, Error, uniffi::Error)]
pub enum FfiArchiveError {
    #[error("password required")]
    PasswordRequired,
    #[error("wrong password")]
    WrongPassword,
    #[error("corrupt archive: {message}")]
    Corrupt { message: String },
    #[error("unsupported format: {format}")]
    UnsupportedFormat { format: String },
    #[error("unsafe entry ({reason}): {paths:?}")]
    UnsafeEntry { paths: Vec<String>, reason: String },
    #[error("entry not found: {path}")]
    EntryNotFound { path: String },
    #[error("entry exceeds max bytes ({max_bytes})")]
    EntryTooLarge { max_bytes: u64 },
    #[error("cancelled")]
    Cancelled,
    #[error("I/O error: {message}")]
    Io { message: String },
}

impl From<CoreError> for FfiArchiveError {
    fn from(err: CoreError) -> Self {
        match err {
            CoreError::PasswordRequired => Self::PasswordRequired,
            CoreError::WrongPassword => Self::WrongPassword,
            CoreError::Corrupt(message) => Self::Corrupt { message },
            CoreError::UnsupportedFormat(format) => Self::UnsupportedFormat { format },
            CoreError::UnsafeEntry { paths, reason } => Self::UnsafeEntry { paths, reason },
            CoreError::EntryNotFound(path) => Self::EntryNotFound { path },
            CoreError::EntryTooLarge { max_bytes } => Self::EntryTooLarge {
                max_bytes: u64::try_from(max_bytes).unwrap_or(u64::MAX),
            },
            CoreError::Cancelled => Self::Cancelled,
            CoreError::Io(e) => Self::Io {
                message: e.to_string(),
            },
        }
    }
}

#[uniffi::export]
pub fn detect_format_from_magic(bytes: Vec<u8>) -> Option<FfiArchiveFormat> {
    ArchiveFormat::detect_from_magic(&bytes).map(Into::into)
}

#[uniffi::export]
pub fn detect_format_from_path(path: String) -> Option<FfiArchiveFormat> {
    ArchiveFormat::detect_from_path(Path::new(&path)).map(Into::into)
}

#[uniffi::export]
pub fn decode_filename_bytes(bytes: Vec<u8>, is_utf8: bool) -> String {
    mac7zip_core::decode_filename(&bytes, is_utf8)
}

#[uniffi::export]
pub fn list_archive_entries(
    archive_path: String,
    password: Option<String>,
) -> Result<Vec<FfiArchiveEntry>, FfiArchiveError> {
    let entries = mac7zip_core::list_entries(Path::new(&archive_path), password.as_deref())?;
    Ok(entries.into_iter().map(Into::into).collect())
}

#[uniffi::export]
pub fn extract_archive_entry_bytes(
    archive_path: String,
    entry_path: String,
    max_bytes: u64,
    password: Option<String>,
) -> Result<Vec<u8>, FfiArchiveError> {
    let limit = usize::try_from(max_bytes).unwrap_or(usize::MAX);
    let data = mac7zip_core::extract_entry_bytes(
        Path::new(&archive_path),
        &entry_path,
        limit,
        password.as_deref(),
    )?;
    Ok(data)
}

#[uniffi::export]
pub fn list_zip_central_directory(data: Vec<u8>) -> Option<Vec<FfiArchiveEntry>> {
    mac7zip_core::list_zip_central_directory_from_bytes(&data)
        .map(|entries| entries.into_iter().map(Into::into).collect())
}
