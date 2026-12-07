//! Thin UniFFI entry point bridging Swift (`Mac7Zip`, `Mac7ZipPreview`, and
//! `Mac7ZipTests`) to [`mac7zip_core`].
//!
//! Responsibilities are strictly limited to type conversion, error mapping,
//! progress callback forwarding, and cooperative cancellation bridging.
//! Business rules live exclusively in `mac7zip-core`.

#![cfg_attr(test, allow(clippy::unwrap_used))]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use mac7zip_core::{
    ArchiveEntry, ArchiveFormat, CancelToken, CommitOverwriteMode, CoreError, CreateOptions,
    ExtractOptions, ExtractionLimits, NoopProgress, ProgressReporter, SecurityValidator,
    SecurityViolation, TestReport,
};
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

impl From<FfiArchiveFormat> for ArchiveFormat {
    fn from(value: FfiArchiveFormat) -> Self {
        match value {
            FfiArchiveFormat::SevenZip => Self::SevenZip,
            FfiArchiveFormat::Zip => Self::Zip,
            FfiArchiveFormat::Tar => Self::Tar,
            FfiArchiveFormat::Gzip => Self::Gzip,
            FfiArchiveFormat::Bzip2 => Self::Bzip2,
            FfiArchiveFormat::Xz => Self::Xz,
            FfiArchiveFormat::Zstd => Self::Zstd,
            FfiArchiveFormat::Rar => Self::Rar,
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

impl From<FfiArchiveEntry> for ArchiveEntry {
    fn from(entry: FfiArchiveEntry) -> Self {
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

#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct FfiExtractionLimits {
    pub max_total_bytes: u64,
    pub max_expansion_ratio: f64,
    pub max_entry_count: u64,
}

impl From<FfiExtractionLimits> for ExtractionLimits {
    fn from(value: FfiExtractionLimits) -> Self {
        Self {
            max_total_bytes: value.max_total_bytes,
            max_expansion_ratio: value.max_expansion_ratio,
            max_entry_count: usize::try_from(value.max_entry_count).unwrap_or(usize::MAX),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FfiOverwriteMode {
    Overwrite,
    Skip,
    Rename,
}

impl From<FfiOverwriteMode> for CommitOverwriteMode {
    fn from(value: FfiOverwriteMode) -> Self {
        match value {
            FfiOverwriteMode::Overwrite => Self::Overwrite,
            FfiOverwriteMode::Skip => Self::Skip,
            FfiOverwriteMode::Rename => Self::Rename,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiExtractOptions {
    pub password: Option<String>,
    pub entries: Option<Vec<String>>,
    pub overwrite_mode: FfiOverwriteMode,
    pub limits: FfiExtractionLimits,
    pub eliminate_duplicate_root: bool,
    pub strip_paths: bool,
    pub restore_permissions: bool,
}

impl From<FfiExtractOptions> for ExtractOptions {
    fn from(value: FfiExtractOptions) -> Self {
        Self {
            password: value.password,
            entries: value.entries,
            overwrite_mode: value.overwrite_mode.into(),
            limits: value.limits.into(),
            eliminate_duplicate_root: value.eliminate_duplicate_root,
            strip_paths: value.strip_paths,
            restore_permissions: value.restore_permissions,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiCreateOptions {
    pub format: FfiArchiveFormat,
    pub level: u8,
    pub password: Option<String>,
    pub encrypt_file_names: bool,
}

impl From<FfiCreateOptions> for CreateOptions {
    fn from(value: FfiCreateOptions) -> Self {
        Self {
            format: value.format.into(),
            level: value.level,
            password: value.password,
            encrypt_file_names: value.encrypt_file_names,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiTestReport {
    pub passed: bool,
    pub message: String,
    pub entries_checked: u64,
}

impl From<TestReport> for FfiTestReport {
    fn from(report: TestReport) -> Self {
        Self {
            passed: report.passed,
            message: report.message,
            entries_checked: u64::try_from(report.entries_checked).unwrap_or(u64::MAX),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiSecurityViolation {
    pub path: String,
    pub reason: String,
}

impl From<SecurityViolation> for FfiSecurityViolation {
    fn from(v: SecurityViolation) -> Self {
        Self {
            path: v.path,
            reason: v.reason.as_str().to_owned(),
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

#[derive(Debug, uniffi::Object)]
pub struct FfiCancelToken {
    inner: CancelToken,
}

#[uniffi::export]
impl FfiCancelToken {
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            inner: CancelToken::new(),
        })
    }

    pub fn cancel(&self) {
        self.inner.cancel();
    }

    pub fn is_cancelled(&self) -> bool {
        self.inner.is_cancelled()
    }
}

#[uniffi::export(callback_interface)]
pub trait FfiProgressCallback: Send + Sync {
    fn on_progress(&self, fraction: f64, current_item: Option<String>);
}

struct CallbackBridge {
    inner: Box<dyn FfiProgressCallback>,
}

impl ProgressReporter for CallbackBridge {
    fn report(&self, fraction: f64, current_item: Option<&str>) {
        self.inner
            .on_progress(fraction, current_item.map(str::to_owned));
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

#[uniffi::export]
pub fn validate_archive_entries(
    entries: Vec<FfiArchiveEntry>,
    destination: String,
    limits: FfiExtractionLimits,
) -> Vec<FfiSecurityViolation> {
    let domain_entries: Vec<ArchiveEntry> = entries.into_iter().map(Into::into).collect();
    let validator = SecurityValidator::new(limits.into());
    validator
        .validate(&domain_entries, Path::new(&destination))
        .into_iter()
        .map(Into::into)
        .collect()
}

#[uniffi::export]
pub fn extract_archive(
    archive_path: String,
    destination: String,
    options: FfiExtractOptions,
    cancel: Arc<FfiCancelToken>,
    progress: Option<Box<dyn FfiProgressCallback>>,
) -> Result<u64, FfiArchiveError> {
    let domain_opts: ExtractOptions = options.into();
    let committed = match progress {
        Some(cb) => {
            let bridge = CallbackBridge { inner: cb };
            mac7zip_core::extract_archive(
                Path::new(&archive_path),
                Path::new(&destination),
                &domain_opts,
                &cancel.inner,
                &bridge,
            )?
        }
        None => mac7zip_core::extract_archive(
            Path::new(&archive_path),
            Path::new(&destination),
            &domain_opts,
            &cancel.inner,
            &NoopProgress,
        )?,
    };
    Ok(u64::try_from(committed).unwrap_or(u64::MAX))
}

#[uniffi::export]
pub fn test_archive(
    archive_path: String,
    password: Option<String>,
    cancel: Arc<FfiCancelToken>,
) -> Result<FfiTestReport, FfiArchiveError> {
    let report =
        mac7zip_core::test_archive(Path::new(&archive_path), password.as_deref(), &cancel.inner)?;
    Ok(report.into())
}

#[uniffi::export]
pub fn create_archive(
    destination: String,
    sources: Vec<String>,
    options: FfiCreateOptions,
    cancel: Arc<FfiCancelToken>,
    progress: Option<Box<dyn FfiProgressCallback>>,
) -> Result<(), FfiArchiveError> {
    let source_paths: Vec<PathBuf> = sources.into_iter().map(PathBuf::from).collect();
    let domain_opts: CreateOptions = options.into();
    match progress {
        Some(cb) => {
            let bridge = CallbackBridge { inner: cb };
            mac7zip_core::create_archive(
                Path::new(&destination),
                &source_paths,
                &domain_opts,
                &cancel.inner,
                &bridge,
            )?;
        }
        None => {
            mac7zip_core::create_archive(
                Path::new(&destination),
                &source_paths,
                &domain_opts,
                &cancel.inner,
                &NoopProgress,
            )?;
        }
    }
    Ok(())
}
