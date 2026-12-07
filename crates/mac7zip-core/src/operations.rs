use std::fs::{self, File};
use std::io::{BufReader, Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use bzip2::read::MultiBzDecoder;
use flate2::read::MultiGzDecoder;
use lzma_rust2::XzReader;
use ruzstd::decoding::StreamingDecoder;
use sevenz_rust2::encoder_options::{AesEncoderOptions, Lzma2Options};
use sevenz_rust2::{
    ArchiveEntry as SevenZArchiveEntry, ArchiveReader, ArchiveWriter, EncoderConfiguration,
    EncoderMethod, EntryDecision, Password,
};
use zip::result::ZipError;
use zip::write::SimpleFileOptions;
use zip::{AesMode, CompressionMethod, ZipArchive, ZipWriter};

use crate::archive::{ArchiveEntry, list_entries};
use crate::encoding::decode_filename;
use crate::error::{CoreError, Result};
use crate::format::{ArchiveFormat, MAGIC_BYTE_COUNT};
use crate::progress::{CancelToken, ProgressReporter, ThrottledProgress};
use crate::security::{
    CommitOverwriteMode, ExtractionLimits, SecurityValidator, StagingArea, ViolationReason,
    lexical_normalize,
};

const STREAM_CHUNK_BYTES: usize = 64 * 1024;
static PARTIAL_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Options controlling fail-closed archive extraction.
#[derive(Debug, Clone)]
pub struct ExtractOptions {
    pub password: Option<String>,
    /// Optional subset of archive entry paths to extract (`None` = extract all).
    pub entries: Option<Vec<String>>,
    pub overwrite_mode: CommitOverwriteMode,
    pub limits: ExtractionLimits,
    /// When `true`, if staging produces a single directory matching the
    /// destination's name, hoist its children to avoid `<name>/<name>/`.
    pub eliminate_duplicate_root: bool,
    /// When `true`, extract files flat without intermediate directory prefixes.
    pub strip_paths: bool,
    /// When `true`, restore POSIX permission bits on Unix where provided.
    pub restore_permissions: bool,
}

impl Default for ExtractOptions {
    fn default() -> Self {
        Self {
            password: None,
            entries: None,
            overwrite_mode: CommitOverwriteMode::Overwrite,
            limits: ExtractionLimits::default(),
            eliminate_duplicate_root: false,
            strip_paths: false,
            restore_permissions: false,
        }
    }
}

/// Result of an archive integrity test (`test_archive`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestReport {
    pub passed: bool,
    pub message: String,
    pub entries_checked: usize,
}

/// Options controlling native archive creation (ZIP and 7z only).
#[derive(Debug, Clone)]
pub struct CreateOptions {
    pub format: ArchiveFormat,
    /// Compression level `0..=9` (`0` = store/copy, `5` = normal, `9` = ultra).
    pub level: u8,
    /// Optional in-memory encryption password (AES-256 for both ZIP and 7z).
    pub password: Option<String>,
    /// Encrypt archive header/filenames (7z only).
    pub encrypt_file_names: bool,
}

impl Default for CreateOptions {
    fn default() -> Self {
        Self {
            format: ArchiveFormat::SevenZip,
            level: 5,
            password: None,
            encrypt_file_names: false,
        }
    }
}

// ---------------------------------------------------------------------------
// Extract
// ---------------------------------------------------------------------------

/// Extracts an archive using the fail-closed staged pipeline:
/// 1. Detect format and refuse unsupported formats (e.g. RAR → caller falls back to `7zz`).
/// 2. Pre-flight list & validate selected entries via [`SecurityValidator`].
/// 3. Stream into a private [`StagingArea`], enforcing `CancelToken` and actual
///    written byte limits on every 64 KiB chunk.
/// 4. Verify staged bytes, optionally hoist duplicate root, and commit per-item.
pub fn extract_archive(
    archive_path: &Path,
    destination: &Path,
    options: &ExtractOptions,
    cancel: &CancelToken,
    progress: &dyn ProgressReporter,
) -> Result<usize> {
    cancel.check()?;

    let format = ArchiveFormat::detect_from_path(archive_path)
        .or_else(|| ArchiveFormat::detect_from_name(archive_path))
        .ok_or_else(|| CoreError::Corrupt("unable to detect archive format".to_owned()))?;

    if !format.is_native_read_supported() {
        return Err(CoreError::UnsupportedFormat(
            format.display_name().to_owned(),
        ));
    }

    // 1. Pre-flight validation (fail-closed before writing anything).
    let all_entries = list_entries(archive_path, options.password.as_deref())?;
    let selected: Vec<ArchiveEntry> = all_entries
        .into_iter()
        .filter(|e| matches_selection(&e.path, options.entries.as_deref()))
        .collect();

    let validator = SecurityValidator::new(options.limits);
    validator.ensure_safe(&selected, destination)?;

    let total_expected_bytes: u64 = selected
        .iter()
        .fold(0u64, |acc, e| acc.saturating_add(e.size));

    // 2. Private staging area (Drop guarantees cleanup on error/cancel).
    let staging = StagingArea::new()?;
    let mut tracker = ThrottledProgress::new(progress);
    let mut state = StreamState {
        written_bytes: 0,
        total_expected_bytes,
        max_total_bytes: options.limits.max_total_bytes,
        cancel,
        progress: &mut tracker,
    };

    match format {
        ArchiveFormat::Zip => {
            extract_zip_to_staging(archive_path, staging.path(), options, &mut state)?
        }
        ArchiveFormat::SevenZip => {
            extract_7z_to_staging(archive_path, staging.path(), options, &mut state)?;
        }
        ArchiveFormat::Tar => {
            let file = BufReader::new(File::open(archive_path)?);
            extract_tar_to_staging(file, staging.path(), options, &mut state)?;
        }
        ArchiveFormat::Gzip | ArchiveFormat::Bzip2 | ArchiveFormat::Xz | ArchiveFormat::Zstd => {
            extract_stream_to_staging(archive_path, format, staging.path(), options, &mut state)?;
        }
        ArchiveFormat::Rar => {
            return Err(CoreError::UnsupportedFormat(
                format.display_name().to_owned(),
            ));
        }
    }

    cancel.check()?;

    // 3. Enforce limits against actual disk footprint.
    let actual_bytes = staging.current_byte_count();
    if actual_bytes > options.limits.max_total_bytes {
        return Err(CoreError::UnsafeEntry {
            paths: Vec::new(),
            reason: ViolationReason::SizeLimitExceeded.as_str().to_owned(),
        });
    }

    if options.eliminate_duplicate_root {
        hoist_duplicate_root(staging.path(), destination)?;
    }

    // 4. Commit into destination.
    let committed = staging.commit_to(destination, options.overwrite_mode)?;
    tracker.finish();
    Ok(committed)
}

struct StreamState<'a, 'b> {
    written_bytes: u64,
    total_expected_bytes: u64,
    max_total_bytes: u64,
    cancel: &'a CancelToken,
    progress: &'a mut ThrottledProgress<'b>,
}

impl StreamState<'_, '_> {
    fn copy_bounded<R: Read + ?Sized, W: Write>(
        &mut self,
        reader: &mut R,
        writer: &mut W,
        item_name: &str,
    ) -> Result<u64> {
        let mut buf = [0u8; STREAM_CHUNK_BYTES];
        let mut entry_bytes = 0u64;
        loop {
            self.cancel.check()?;
            let n = reader.read(&mut buf)?;
            if n == 0 {
                break;
            }
            let n_u64 = u64::try_from(n).unwrap_or(0);
            self.written_bytes = self.written_bytes.saturating_add(n_u64);
            entry_bytes = entry_bytes.saturating_add(n_u64);

            if self.written_bytes > self.max_total_bytes {
                return Err(CoreError::UnsafeEntry {
                    paths: vec![item_name.to_owned()],
                    reason: ViolationReason::SizeLimitExceeded.as_str().to_owned(),
                });
            }

            writer.write_all(&buf[..n])?;

            if self.total_expected_bytes > 0 {
                let frac = (self.written_bytes as f64) / (self.total_expected_bytes as f64);
                self.progress.update(frac, Some(item_name));
            }
        }
        Ok(entry_bytes)
    }
}

fn extract_zip_to_staging(
    archive_path: &Path,
    staging_root: &Path,
    options: &ExtractOptions,
    state: &mut StreamState<'_, '_>,
) -> Result<()> {
    let file = BufReader::new(File::open(archive_path)?);
    let mut archive = ZipArchive::new(file).map_err(map_zip_err)?;
    let validator = SecurityValidator::new(options.limits);

    for i in 0..archive.len() {
        state.cancel.check()?;
        let (path, is_dir, is_encrypted, is_symlink, unix_mode) = {
            let raw = archive.by_index_raw(i).map_err(map_zip_err)?;
            let path = decode_filename(raw.name_raw(), false);
            let is_dir = raw.is_dir() || path.ends_with('/');
            (
                path,
                is_dir,
                raw.encrypted(),
                raw.is_symlink(),
                raw.unix_mode(),
            )
        };

        if path.is_empty() || !matches_selection(&path, options.entries.as_deref()) {
            continue;
        }
        if is_encrypted && options.password.is_none() {
            return Err(CoreError::PasswordRequired);
        }

        let target = safe_staging_path(staging_root, &path, options.strip_paths, &validator)?;
        if is_dir {
            fs::create_dir_all(&target)?;
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }

        if let Some(pw) = options.password.as_deref() {
            let mut entry = archive
                .by_index_decrypt(i, pw.as_bytes())
                .map_err(map_zip_err)?;
            write_zip_entry(
                &mut entry,
                &path,
                &target,
                is_symlink,
                unix_mode,
                options.restore_permissions,
                &validator,
                state,
            )?;
        } else {
            let mut entry = archive.by_index(i).map_err(map_zip_err)?;
            write_zip_entry(
                &mut entry,
                &path,
                &target,
                is_symlink,
                unix_mode,
                options.restore_permissions,
                &validator,
                state,
            )?;
        }
    }

    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn write_zip_entry<R: Read>(
    entry: &mut R,
    entry_path: &str,
    target: &Path,
    is_symlink: bool,
    unix_mode: Option<u32>,
    restore_permissions: bool,
    validator: &SecurityValidator,
    state: &mut StreamState<'_, '_>,
) -> Result<()> {
    if is_symlink {
        let mut link_bytes = Vec::new();
        entry.take(4096).read_to_end(&mut link_bytes)?;
        let link_target = decode_filename(&link_bytes, false);
        if validator
            .symlink_target_reason(entry_path, &link_target)
            .is_some()
        {
            return Err(CoreError::UnsafeEntry {
                paths: vec![entry_path.to_owned()],
                reason: ViolationReason::SymlinkEscape.as_str().to_owned(),
            });
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&link_target, target)?;
        }
        return Ok(());
    }

    let mut out = File::create(target)?;
    state.copy_bounded(entry, &mut out, entry_path)?;
    out.flush()?;

    #[cfg(unix)]
    if restore_permissions && let Some(mode) = unix_mode {
        use std::os::unix::fs::PermissionsExt;
        let perms = fs::Permissions::from_mode(mode & 0o777);
        let _ = fs::set_permissions(target, perms);
    }
    #[cfg(not(unix))]
    let _ = (unix_mode, restore_permissions);

    Ok(())
}

fn extract_7z_to_staging(
    archive_path: &Path,
    staging_root: &Path,
    options: &ExtractOptions,
    state: &mut StreamState<'_, '_>,
) -> Result<()> {
    let pw = options
        .password
        .as_deref()
        .map_or_else(Password::empty, Password::from);
    let mut reader = ArchiveReader::open(archive_path, pw).map_err(map_7z_err)?;
    let validator = SecurityValidator::new(options.limits);

    let mut inner_err: Option<CoreError> = None;
    let res = reader.for_each_entries_with_decision(|entry, r| {
        if let Err(err) = state.cancel.check() {
            inner_err = Some(err);
            return Ok(EntryDecision::Stop);
        }
        if entry.is_anti_item || entry.name.is_empty() {
            return Ok(EntryDecision::Continue);
        }
        if !matches_selection(&entry.name, options.entries.as_deref()) {
            return Ok(EntryDecision::Continue);
        }

        let target =
            match safe_staging_path(staging_root, &entry.name, options.strip_paths, &validator) {
                Ok(p) => p,
                Err(err) => {
                    inner_err = Some(err);
                    return Ok(EntryDecision::Stop);
                }
            };

        if entry.is_directory {
            if let Err(e) = fs::create_dir_all(&target) {
                inner_err = Some(CoreError::Io(e));
                return Ok(EntryDecision::Stop);
            }
            return Ok(EntryDecision::Continue);
        }

        if let Some(parent) = target.parent()
            && let Err(e) = fs::create_dir_all(parent)
        {
            inner_err = Some(CoreError::Io(e));
            return Ok(EntryDecision::Stop);
        }

        let mut out = match File::create(&target) {
            Ok(f) => f,
            Err(e) => {
                inner_err = Some(CoreError::Io(e));
                return Ok(EntryDecision::Stop);
            }
        };

        if let Err(err) = state.copy_bounded(r, &mut out, &entry.name) {
            inner_err = Some(err);
            return Ok(EntryDecision::Stop);
        }

        Ok(EntryDecision::Continue)
    });

    if let Some(err) = inner_err {
        return Err(err);
    }
    res.map_err(map_7z_err)?;
    Ok(())
}

fn extract_stream_to_staging(
    archive_path: &Path,
    format: ArchiveFormat,
    staging_root: &Path,
    options: &ExtractOptions,
    state: &mut StreamState<'_, '_>,
) -> Result<()> {
    let mut reader = open_stream_decompressor(archive_path, format)?;
    let mut head = [0u8; MAGIC_BYTE_COUNT];
    let n = read_up_to(&mut reader, &mut head)?;
    if n == 0 {
        return Ok(());
    }

    let chained = Cursor::new(head[..n].to_vec()).chain(reader);
    if ArchiveFormat::detect_from_magic(&head[..n]) == Some(ArchiveFormat::Tar) {
        return extract_tar_to_staging(chained, staging_root, options, state);
    }

    let inner_name = strip_stream_ext(archive_path);
    if !matches_selection(&inner_name, options.entries.as_deref()) {
        return Ok(());
    }
    let validator = SecurityValidator::new(options.limits);
    let target = safe_staging_path(staging_root, &inner_name, options.strip_paths, &validator)?;
    let mut out = File::create(&target)?;
    let mut chained_reader = chained;
    state.copy_bounded(&mut chained_reader, &mut out, &inner_name)?;
    Ok(())
}

fn extract_tar_to_staging<R: Read>(
    reader: R,
    staging_root: &Path,
    options: &ExtractOptions,
    state: &mut StreamState<'_, '_>,
) -> Result<()> {
    let mut archive = tar::Archive::new(reader);
    let validator = SecurityValidator::new(options.limits);

    for entry_res in archive.entries()? {
        state.cancel.check()?;
        let mut entry = entry_res?;
        let path = decode_filename(&entry.path_bytes(), false);
        if path.is_empty() || !matches_selection(&path, options.entries.as_deref()) {
            continue;
        }

        let target = safe_staging_path(staging_root, &path, options.strip_paths, &validator)?;
        let entry_type = entry.header().entry_type();

        if entry_type.is_dir() {
            fs::create_dir_all(&target)?;
            continue;
        }
        if entry_type.is_symlink() || entry_type.is_hard_link() {
            let link_target = entry
                .link_name_bytes()
                .map(|b| decode_filename(&b, false))
                .unwrap_or_default();
            if validator
                .symlink_target_reason(&path, &link_target)
                .is_some()
            {
                return Err(CoreError::UnsafeEntry {
                    paths: vec![path],
                    reason: ViolationReason::SymlinkEscape.as_str().to_owned(),
                });
            }
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            #[cfg(unix)]
            if entry_type.is_symlink() {
                std::os::unix::fs::symlink(&link_target, &target)?;
            }
            continue;
        }
        if !entry_type.is_file() {
            return Err(CoreError::UnsafeEntry {
                paths: vec![path],
                reason: ViolationReason::SpecialFile.as_str().to_owned(),
            });
        }

        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut out = File::create(&target)?;
        state.copy_bounded(&mut entry, &mut out, &path)?;
        out.flush()?;

        #[cfg(unix)]
        if options.restore_permissions
            && let Ok(mode) = entry.header().mode()
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&target, fs::Permissions::from_mode(mode & 0o777));
        }
    }

    Ok(())
}

fn safe_staging_path(
    staging_root: &Path,
    entry_path: &str,
    strip_paths: bool,
    validator: &SecurityValidator,
) -> Result<PathBuf> {
    if let Some(reason) = validator.path_reason(entry_path) {
        return Err(CoreError::UnsafeEntry {
            paths: vec![entry_path.to_owned()],
            reason: reason.as_str().to_owned(),
        });
    }
    let normalized = entry_path.replace('\\', "/");
    let rel = if strip_paths {
        normalized
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or(&normalized)
    } else {
        normalized.trim_start_matches("./")
    };

    if rel.is_empty() || !validator.resolves_inside_destination(rel, staging_root) {
        return Err(CoreError::UnsafeEntry {
            paths: vec![entry_path.to_owned()],
            reason: ViolationReason::Traversal.as_str().to_owned(),
        });
    }
    Ok(staging_root.join(rel))
}

fn hoist_duplicate_root(staging_root: &Path, destination: &Path) -> Result<()> {
    let Some(dest_name) = destination.file_name() else {
        return Ok(());
    };
    let entries: Vec<_> = fs::read_dir(staging_root)?
        .filter_map(std::result::Result::ok)
        .collect();
    if entries.len() != 1 {
        return Ok(());
    }
    let only = entries[0].path();
    if only.is_dir() && only.file_name() == Some(dest_name) {
        let tmp_hoist = staging_root.join(format!(
            ".mac7zip-hoist-{}",
            PARTIAL_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::rename(&only, &tmp_hoist)?;
        for child_res in fs::read_dir(&tmp_hoist)? {
            let child = child_res?;
            fs::rename(child.path(), staging_root.join(child.file_name()))?;
        }
        fs::remove_dir_all(&tmp_hoist)?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Test integrity
// ---------------------------------------------------------------------------

/// Verifies archive integrity by streaming and decompressing every entry in
/// memory without writing to disk.
pub fn test_archive(
    archive_path: &Path,
    password: Option<&str>,
    cancel: &CancelToken,
) -> Result<TestReport> {
    cancel.check()?;
    let format = ArchiveFormat::detect_from_path(archive_path)
        .or_else(|| ArchiveFormat::detect_from_name(archive_path))
        .ok_or_else(|| CoreError::Corrupt("unable to detect archive format".to_owned()))?;

    if !format.is_native_read_supported() {
        return Err(CoreError::UnsupportedFormat(
            format.display_name().to_owned(),
        ));
    }

    let checked = match format {
        ArchiveFormat::Zip => test_zip(archive_path, password, cancel)?,
        ArchiveFormat::SevenZip => test_7z(archive_path, password, cancel)?,
        ArchiveFormat::Tar => {
            let file = BufReader::new(File::open(archive_path)?);
            test_tar_reader(file, cancel)?
        }
        ArchiveFormat::Gzip | ArchiveFormat::Bzip2 | ArchiveFormat::Xz | ArchiveFormat::Zstd => {
            let mut reader = open_stream_decompressor(archive_path, format)?;
            let mut head = [0u8; MAGIC_BYTE_COUNT];
            let n = read_up_to(&mut reader, &mut head)?;
            let chained = Cursor::new(head[..n].to_vec()).chain(reader);
            if ArchiveFormat::detect_from_magic(&head[..n]) == Some(ArchiveFormat::Tar) {
                test_tar_reader(chained, cancel)?
            } else {
                drain_checked(chained, cancel)?;
                1
            }
        }
        ArchiveFormat::Rar => {
            return Err(CoreError::UnsupportedFormat(
                format.display_name().to_owned(),
            ));
        }
    };

    Ok(TestReport {
        passed: true,
        message: format!("Everything is Ok ({checked} items verified)"),
        entries_checked: checked,
    })
}

fn test_zip(archive_path: &Path, password: Option<&str>, cancel: &CancelToken) -> Result<usize> {
    let file = BufReader::new(File::open(archive_path)?);
    let mut archive = ZipArchive::new(file).map_err(map_zip_err)?;
    let count = archive.len();
    for i in 0..count {
        cancel.check()?;
        let is_encrypted = archive.by_index_raw(i).map_err(map_zip_err)?.encrypted();
        if is_encrypted && password.is_none() {
            return Err(CoreError::PasswordRequired);
        }
        if let Some(pw) = password {
            let entry = archive
                .by_index_decrypt(i, pw.as_bytes())
                .map_err(map_zip_err)?;
            drain_checked(entry, cancel)?;
        } else {
            let entry = archive.by_index(i).map_err(map_zip_err)?;
            drain_checked(entry, cancel)?;
        }
    }
    Ok(count)
}

fn test_7z(archive_path: &Path, password: Option<&str>, cancel: &CancelToken) -> Result<usize> {
    let pw = password.map_or_else(Password::empty, Password::from);
    let mut reader = ArchiveReader::open(archive_path, pw).map_err(map_7z_err)?;
    let mut count = 0usize;
    let mut inner_err: Option<CoreError> = None;

    let res = reader.for_each_entries_with_decision(|entry, r| {
        if let Err(err) = cancel.check() {
            inner_err = Some(err);
            return Ok(EntryDecision::Stop);
        }
        if !entry.is_directory
            && entry.has_stream
            && let Err(err) = drain_checked(r, cancel)
        {
            inner_err = Some(err);
            return Ok(EntryDecision::Stop);
        }
        count += 1;
        Ok(EntryDecision::Continue)
    });

    if let Some(err) = inner_err {
        return Err(err);
    }
    res.map_err(map_7z_err)?;
    Ok(count)
}

fn test_tar_reader<R: Read>(reader: R, cancel: &CancelToken) -> Result<usize> {
    let mut archive = tar::Archive::new(reader);
    let mut count = 0usize;
    for entry_res in archive.entries()? {
        cancel.check()?;
        let entry = entry_res?;
        drain_checked(entry, cancel)?;
        count += 1;
    }
    Ok(count)
}

fn drain_checked<R: Read>(mut reader: R, cancel: &CancelToken) -> Result<()> {
    let mut buf = [0u8; STREAM_CHUNK_BYTES];
    loop {
        cancel.check()?;
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Create (ZIP & 7z only, atomic .partial promote)
// ---------------------------------------------------------------------------

struct PartialFileGuard {
    path: PathBuf,
    armed: bool,
}

impl PartialFileGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, armed: true }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for PartialFileGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = fs::remove_file(&self.path);
        }
    }
}

struct CollectedSource {
    disk_path: PathBuf,
    archive_name: String,
    is_dir: bool,
    size: u64,
}

/// Creates a ZIP or 7z archive from `sources`, writing into a temporary
/// `.partial` file in the destination directory and promoting atomically only
/// after completion.
///
/// RAR creation is permanently refused with [`CoreError::UnsupportedFormat`].
pub fn create_archive(
    destination: &Path,
    sources: &[PathBuf],
    options: &CreateOptions,
    cancel: &CancelToken,
    progress: &dyn ProgressReporter,
) -> Result<()> {
    cancel.check()?;

    if !options.format.can_create() {
        return Err(CoreError::UnsupportedFormat(
            options.format.display_name().to_owned(),
        ));
    }
    if sources.is_empty() {
        return Err(CoreError::Corrupt("no sources selected".to_owned()));
    }

    let norm_dest = lexical_normalize(destination);
    for src in sources {
        let norm_src = lexical_normalize(src);
        if norm_dest.starts_with(&norm_src) {
            return Err(CoreError::Corrupt(
                "destination archive cannot be inside a source directory".to_owned(),
            ));
        }
    }

    let parent = destination
        .parent()
        .ok_or_else(|| CoreError::Corrupt("invalid destination path".to_owned()))?;
    fs::create_dir_all(parent)?;

    let collected = collect_sources(sources, cancel)?;
    let total_bytes: u64 = collected
        .iter()
        .fold(0u64, |acc, s| acc.saturating_add(s.size));

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let seq = PARTIAL_COUNTER.fetch_add(1, Ordering::Relaxed);
    let partial_path = parent.join(format!(
        ".mac7zip-{}-{nanos}-{seq}.partial",
        std::process::id()
    ));
    let mut partial_guard = PartialFileGuard::new(partial_path.clone());

    let mut tracker = ThrottledProgress::new(progress);
    match options.format {
        ArchiveFormat::Zip => create_zip(
            &partial_path,
            &collected,
            total_bytes,
            options,
            cancel,
            &mut tracker,
        )?,
        ArchiveFormat::SevenZip => create_7z(
            &partial_path,
            &collected,
            total_bytes,
            options,
            cancel,
            &mut tracker,
        )?,
        other => {
            return Err(CoreError::UnsupportedFormat(
                other.display_name().to_owned(),
            ));
        }
    }

    cancel.check()?;

    if destination.exists() {
        fs::remove_file(destination)?;
    }
    fs::rename(&partial_path, destination)?;
    partial_guard.disarm();
    tracker.finish();
    Ok(())
}

fn collect_sources(sources: &[PathBuf], cancel: &CancelToken) -> Result<Vec<CollectedSource>> {
    let mut out = Vec::new();
    for src in sources {
        cancel.check()?;
        let base_name = src
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| CoreError::Corrupt("invalid source filename".to_owned()))?
            .to_owned();
        collect_recursive(src, &base_name, &mut out, cancel)?;
    }
    Ok(out)
}

fn collect_recursive(
    disk_path: &Path,
    archive_name: &str,
    out: &mut Vec<CollectedSource>,
    cancel: &CancelToken,
) -> Result<()> {
    cancel.check()?;
    let meta = fs::symlink_metadata(disk_path)?;
    if meta.is_dir() && !meta.file_type().is_symlink() {
        out.push(CollectedSource {
            disk_path: disk_path.to_path_buf(),
            archive_name: archive_name.to_owned(),
            is_dir: true,
            size: 0,
        });
        let mut children: Vec<_> = fs::read_dir(disk_path)?.collect::<std::io::Result<Vec<_>>>()?;
        children.sort_by_key(std::fs::DirEntry::file_name);
        for child in children {
            let child_name = child.file_name();
            let child_str = child_name.to_string_lossy();
            let next_archive = format!("{archive_name}/{child_str}");
            collect_recursive(&child.path(), &next_archive, out, cancel)?;
        }
    } else if meta.is_file() {
        out.push(CollectedSource {
            disk_path: disk_path.to_path_buf(),
            archive_name: archive_name.to_owned(),
            is_dir: false,
            size: meta.len(),
        });
    }
    Ok(())
}

fn create_zip(
    partial_path: &Path,
    sources: &[CollectedSource],
    total_bytes: u64,
    options: &CreateOptions,
    cancel: &CancelToken,
    progress: &mut ThrottledProgress<'_>,
) -> Result<()> {
    let file = File::create(partial_path)?;
    let mut writer = ZipWriter::new(file);
    let level = i64::from(options.level.min(9));

    let base_opts = if options.level == 0 {
        SimpleFileOptions::default().compression_method(CompressionMethod::Stored)
    } else {
        SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .compression_level(Some(level))
    };

    let file_opts = if let Some(pw) = options.password.as_deref() {
        base_opts.with_aes_encryption(AesMode::Aes256, pw)
    } else {
        base_opts
    };

    let mut processed = 0u64;
    let mut buf = [0u8; STREAM_CHUNK_BYTES];

    for item in sources {
        cancel.check()?;
        if item.is_dir {
            let dir_name = if item.archive_name.ends_with('/') {
                item.archive_name.clone()
            } else {
                format!("{}/", item.archive_name)
            };
            writer
                .add_directory(&dir_name, file_opts)
                .map_err(map_zip_err)?;
            continue;
        }

        writer
            .start_file(&item.archive_name, file_opts)
            .map_err(map_zip_err)?;
        let mut input = File::open(&item.disk_path)?;
        loop {
            cancel.check()?;
            let n = input.read(&mut buf)?;
            if n == 0 {
                break;
            }
            writer.write_all(&buf[..n])?;
            processed = processed.saturating_add(u64::try_from(n).unwrap_or(0));
            if total_bytes > 0 {
                progress.update(
                    (processed as f64) / (total_bytes as f64),
                    Some(&item.archive_name),
                );
            }
        }
    }

    writer.finish().map_err(map_zip_err)?;
    Ok(())
}

fn create_7z(
    partial_path: &Path,
    sources: &[CollectedSource],
    total_bytes: u64,
    options: &CreateOptions,
    cancel: &CancelToken,
    progress: &mut ThrottledProgress<'_>,
) -> Result<()> {
    let mut writer = ArchiveWriter::create(partial_path).map_err(map_7z_err)?;

    let mut methods: Vec<EncoderConfiguration> = Vec::new();
    if let Some(pw) = options.password.as_deref() {
        methods.push(AesEncoderOptions::new(Password::from(pw)).into());
        writer.set_encrypt_header(options.encrypt_file_names);
    } else {
        writer.set_encrypt_header(false);
    }

    if options.level == 0 {
        methods.push(EncoderConfiguration::new(EncoderMethod::COPY));
    } else {
        let lzma2 = Lzma2Options::from_level(u32::from(options.level.min(9)));
        methods.push(
            EncoderConfiguration::new(EncoderMethod::LZMA2)
                .with_options(sevenz_rust2::encoder_options::EncoderOptions::Lzma2(lzma2)),
        );
    }
    writer.set_content_methods(methods);

    let mut processed = 0u64;
    for item in sources {
        cancel.check()?;
        if item.is_dir {
            let entry = SevenZArchiveEntry::new_directory(&item.archive_name);
            writer
                .push_archive_entry::<&[u8]>(entry, None)
                .map_err(map_7z_err)?;
        } else {
            let entry = SevenZArchiveEntry::from_path(&item.disk_path, item.archive_name.clone());
            let input = File::open(&item.disk_path)?;
            let cancelling = CancellingReader {
                inner: input,
                cancel,
            };
            writer
                .push_archive_entry(entry, Some(cancelling))
                .map_err(map_7z_err)?;
            processed = processed.saturating_add(item.size);
            if total_bytes > 0 {
                progress.update(
                    (processed as f64) / (total_bytes as f64),
                    Some(&item.archive_name),
                );
            }
        }
    }

    writer.finish()?;
    Ok(())
}

struct CancellingReader<'a, R: Read> {
    inner: R,
    cancel: &'a CancelToken,
}

impl<R: Read> Read for CancellingReader<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.cancel.is_cancelled() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "operation cancelled",
            ));
        }
        self.inner.read(buf)
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn matches_selection(entry_path: &str, selection: Option<&[String]>) -> bool {
    let Some(selected) = selection else {
        return true;
    };
    if selected.is_empty() {
        return true;
    }
    let norm_entry = entry_path
        .replace('\\', "/")
        .trim_start_matches("./")
        .trim_end_matches('/')
        .to_owned();
    selected.iter().any(|sel| {
        let replaced = sel.replace('\\', "/");
        let norm_sel = replaced.trim_start_matches("./").trim_end_matches('/');
        norm_entry == norm_sel
            || norm_entry
                .strip_prefix(norm_sel)
                .is_some_and(|rest| rest.starts_with('/'))
    })
}

fn open_stream_decompressor(path: &Path, format: ArchiveFormat) -> Result<Box<dyn Read>> {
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

fn strip_stream_ext(path: &Path) -> String {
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

fn map_zip_err(err: ZipError) -> CoreError {
    match err {
        ZipError::Io(e) => {
            if e.kind() == std::io::ErrorKind::Interrupted {
                CoreError::Cancelled
            } else {
                CoreError::Io(e)
            }
        }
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

fn map_7z_err(err: sevenz_rust2::Error) -> CoreError {
    match err {
        sevenz_rust2::Error::PasswordRequired => CoreError::PasswordRequired,
        sevenz_rust2::Error::MaybeBadPassword(_) => CoreError::WrongPassword,
        sevenz_rust2::Error::UnsupportedCompressionMethod(m) => CoreError::UnsupportedFormat(m),
        sevenz_rust2::Error::Unsupported(m) => CoreError::UnsupportedFormat(m.into_owned()),
        sevenz_rust2::Error::Io(e, _) => {
            if e.kind() == std::io::ErrorKind::Interrupted {
                CoreError::Cancelled
            } else {
                CoreError::Io(e)
            }
        }
        sevenz_rust2::Error::FileOpen(e, _) => CoreError::Io(e),
        other => CoreError::Corrupt(other.to_string()),
    }
}
