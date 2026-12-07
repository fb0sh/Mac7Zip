use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::archive::ArchiveEntry;
use crate::error::{CoreError, Result};

static STAGING_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Reason an archive entry was refused during fail-closed validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ViolationReason {
    AbsolutePath,
    Traversal,
    SymlinkEscape,
    SpecialFile,
    SizeLimitExceeded,
    RatioExceeded,
    EntryCountExceeded,
}

impl ViolationReason {
    /// Canonical wire string matching Swift's `SecurityViolation.Reason.rawValue`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AbsolutePath => "absolutePath",
            Self::Traversal => "traversal",
            Self::SymlinkEscape => "symlinkEscape",
            Self::SpecialFile => "specialFile",
            Self::SizeLimitExceeded => "sizeLimitExceeded",
            Self::RatioExceeded => "ratioExceeded",
            Self::EntryCountExceeded => "entryCountExceeded",
        }
    }
}

/// A single refused entry and the rule it violated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecurityViolation {
    pub path: String,
    pub reason: ViolationReason,
}

/// Conservative resource bounds for fail-closed extraction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExtractionLimits {
    pub max_total_bytes: u64,
    pub max_expansion_ratio: f64,
    pub max_entry_count: usize,
}

impl Default for ExtractionLimits {
    fn default() -> Self {
        Self {
            max_total_bytes: 4 * 1024 * 1024 * 1024,
            max_expansion_ratio: 100.0,
            max_entry_count: 1_000_000,
        }
    }
}

/// Fail-closed pre-flight and containment validator for archive entries.
#[derive(Debug, Clone, Copy, Default)]
pub struct SecurityValidator {
    pub limits: ExtractionLimits,
}

impl SecurityValidator {
    #[must_use]
    pub const fn new(limits: ExtractionLimits) -> Self {
        Self { limits }
    }

    /// Validates all entries against `destination` and configured limits.
    /// Returns an empty vector when all entries are safe.
    #[must_use]
    pub fn validate(&self, entries: &[ArchiveEntry], destination: &Path) -> Vec<SecurityViolation> {
        let mut violations = Vec::new();

        if entries.len() > self.limits.max_entry_count {
            violations.push(SecurityViolation {
                path: String::new(),
                reason: ViolationReason::EntryCountExceeded,
            });
        }

        let mut total_bytes: u64 = 0;
        for entry in entries {
            total_bytes = total_bytes.saturating_add(entry.size);

            if let Some(reason) = self.path_reason(&entry.path) {
                violations.push(SecurityViolation {
                    path: entry.path.clone(),
                    reason,
                });
                continue;
            }

            if !self.resolves_inside_destination(&entry.path, destination) {
                violations.push(SecurityViolation {
                    path: entry.path.clone(),
                    reason: ViolationReason::Traversal,
                });
                continue;
            }

            if let Some(link_target) = &entry.link_target
                && let Some(reason) = self.symlink_target_reason(&entry.path, link_target)
            {
                violations.push(SecurityViolation {
                    path: entry.path.clone(),
                    reason,
                });
                continue;
            }

            if is_special_file(&entry.path) {
                violations.push(SecurityViolation {
                    path: entry.path.clone(),
                    reason: ViolationReason::SpecialFile,
                });
            }

            if entry.packed_size > 0 && entry.size > 0 {
                let ratio = (entry.size as f64) / (entry.packed_size as f64);
                if ratio > self.limits.max_expansion_ratio {
                    violations.push(SecurityViolation {
                        path: entry.path.clone(),
                        reason: ViolationReason::RatioExceeded,
                    });
                }
            }
        }

        if total_bytes > self.limits.max_total_bytes {
            violations.push(SecurityViolation {
                path: String::new(),
                reason: ViolationReason::SizeLimitExceeded,
            });
        }

        violations
    }

    /// Fail-closed helper that converts any violation into [`CoreError::UnsafeEntry`].
    pub fn ensure_safe(&self, entries: &[ArchiveEntry], destination: &Path) -> Result<()> {
        let violations = self.validate(entries, destination);
        if let Some(first) = violations.first() {
            let paths = violations
                .iter()
                .filter(|v| !v.path.is_empty())
                .map(|v| v.path.clone())
                .collect();
            return Err(CoreError::UnsafeEntry {
                paths,
                reason: first.reason.as_str().to_owned(),
            });
        }
        Ok(())
    }

    /// Rejects NUL bytes, absolute paths, drive letters, `~`, and escaping `..`.
    #[must_use]
    pub fn path_reason(&self, raw_path: &str) -> Option<ViolationReason> {
        if raw_path.contains('\0') {
            return Some(ViolationReason::SpecialFile);
        }
        let path = raw_path.replace('\\', "/");

        if path.starts_with('/') || path.starts_with('~') {
            return Some(ViolationReason::AbsolutePath);
        }
        if has_windows_drive_prefix(&path) {
            return Some(ViolationReason::AbsolutePath);
        }

        let mut depth: isize = 0;
        for component in path.split('/') {
            if component == ".." {
                depth -= 1;
                if depth < 0 {
                    return Some(ViolationReason::Traversal);
                }
            } else if component.is_empty() || component == "." {
                continue;
            } else {
                depth += 1;
            }
        }
        None
    }

    /// Refuses a symlink target that is absolute or escapes the destination root.
    #[must_use]
    pub fn symlink_target_reason(
        &self,
        entry_path: &str,
        link_target: &str,
    ) -> Option<ViolationReason> {
        if link_target.contains('\0') {
            return Some(ViolationReason::SymlinkEscape);
        }
        let target = link_target.replace('\\', "/");
        if target.starts_with('/') || target.starts_with('~') || has_windows_drive_prefix(&target) {
            return Some(ViolationReason::SymlinkEscape);
        }

        let normalized_entry = entry_path.replace('\\', "/");
        let parent = normalized_entry.rsplit_once('/').map_or("", |(dir, _)| dir);
        let combined = if parent.is_empty() {
            target
        } else {
            format!("{parent}/{target}")
        };

        if self.path_reason(&combined) == Some(ViolationReason::Traversal) {
            return Some(ViolationReason::SymlinkEscape);
        }
        None
    }

    /// Verifies lexically that `raw_path` resolves strictly within `destination`.
    #[must_use]
    pub fn resolves_inside_destination(&self, raw_path: &str, destination: &Path) -> bool {
        if self.path_reason(raw_path).is_some() {
            return false;
        }
        let normalized_entry = raw_path.replace('\\', "/");
        let root = lexical_normalize(destination);
        let candidate = lexical_normalize(&root.join(normalized_entry));
        candidate == root || candidate.starts_with(&root)
    }
}

fn has_windows_drive_prefix(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

fn is_special_file(raw_path: &str) -> bool {
    let normalized = raw_path.replace('\\', "/").to_ascii_lowercase();
    let trimmed = normalized.trim_start_matches("./");
    if trimmed.starts_with("dev/") {
        return true;
    }
    let name = trimmed.rsplit('/').next().unwrap_or(trimmed);
    name.ends_with(".fifo") || name.ends_with(".sock")
}

/// Lexically resolves `.` and `..` without touching the filesystem.
#[must_use]
pub fn lexical_normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Conflict policy when committing staged files into the user's destination.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommitOverwriteMode {
    Overwrite,
    Skip,
    Rename,
}

/// Owns a private staging directory for a single extraction and guarantees
/// idempotent cleanup via [`Drop`].
pub struct StagingArea {
    path: PathBuf,
    cleaned: bool,
}

impl StagingArea {
    /// Creates a unique private directory under `<temp>/Mac7Zip-staging/`.
    pub fn new() -> Result<Self> {
        let base = std::env::temp_dir().join("Mac7Zip-staging");
        Self::new_under(&base)
    }

    /// Creates a unique private staging directory under a specified parent.
    pub fn new_under(base: &Path) -> Result<Self> {
        fs::create_dir_all(base)?;
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let seq = STAGING_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir_name = format!("stage-{}-{nanos}-{seq}", std::process::id());
        let path = base.join(dir_name);

        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            let mut builder = fs::DirBuilder::new();
            builder.mode(0o700);
            builder.create(&path)?;
        }
        #[cfg(not(unix))]
        {
            fs::create_dir(&path)?;
        }

        Ok(Self {
            path,
            cleaned: false,
        })
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Deletes the staging directory. Safe to call multiple times.
    pub fn clean_up(&mut self) {
        if self.cleaned {
            return;
        }
        self.cleaned = true;
        let _ = fs::remove_dir_all(&self.path);
    }

    /// Counts actual file bytes currently written inside staging without
    /// following symbolic links.
    #[must_use]
    pub fn current_byte_count(&self) -> u64 {
        dir_byte_count(&self.path)
    }

    /// Re-validates staging contents (TOCTOU symlink check) and commits
    /// top-level items into `destination`.
    ///
    /// Per-item commit uses same-volume `rename` when possible and falls back
    /// to copy-then-remove across volumes. Returns the number of committed
    /// top-level items.
    pub fn commit_to(
        &self,
        destination: &Path,
        overwrite_mode: CommitOverwriteMode,
    ) -> Result<usize> {
        // Re-validate no symlinks exist inside staging that escape destination.
        verify_no_escaping_symlinks(&self.path, &self.path)?;

        fs::create_dir_all(destination)?;
        let mut committed = 0usize;

        for entry_res in fs::read_dir(&self.path)? {
            let entry = entry_res?;
            let src = entry.path();
            let file_name = entry.file_name();
            let target = resolve_commit_target(destination, &file_name, overwrite_mode)?;
            let Some(target) = target else {
                continue;
            };

            // Refuse committing onto a pre-existing symlink at target without removing link only.
            if let Ok(meta) = fs::symlink_metadata(&target) {
                if meta.is_dir() && !meta.file_type().is_symlink() {
                    fs::remove_dir_all(&target)?;
                } else {
                    fs::remove_file(&target)?;
                }
            }

            if fs::rename(&src, &target).is_err() {
                copy_tree_no_follow(&src, &target)?;
                let meta = fs::symlink_metadata(&src)?;
                if meta.is_dir() && !meta.file_type().is_symlink() {
                    fs::remove_dir_all(&src)?;
                } else {
                    fs::remove_file(&src)?;
                }
            }
            committed += 1;
        }

        Ok(committed)
    }
}

impl Drop for StagingArea {
    fn drop(&mut self) {
        self.clean_up();
    }
}

fn dir_byte_count(root: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(root) else {
        return 0;
    };
    let mut total = 0u64;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            total = total.saturating_add(dir_byte_count(&path));
        } else if meta.is_file() {
            total = total.saturating_add(meta.len());
        }
    }
    total
}

fn verify_no_escaping_symlinks(staging_root: &Path, current: &Path) -> Result<()> {
    let validator = SecurityValidator::default();
    for entry_res in fs::read_dir(current)? {
        let entry = entry_res?;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)?;
        if meta.file_type().is_symlink() {
            let link_target = fs::read_link(&path)?;
            let rel = path
                .strip_prefix(staging_root)
                .unwrap_or(&path)
                .to_string_lossy();
            let target_str = link_target.to_string_lossy();
            if validator.symlink_target_reason(&rel, &target_str).is_some() {
                return Err(CoreError::UnsafeEntry {
                    paths: vec![rel.into_owned()],
                    reason: ViolationReason::SymlinkEscape.as_str().to_owned(),
                });
            }
        } else if meta.is_dir() {
            verify_no_escaping_symlinks(staging_root, &path)?;
        }
    }
    Ok(())
}

fn resolve_commit_target(
    destination: &Path,
    file_name: &std::ffi::OsStr,
    mode: CommitOverwriteMode,
) -> Result<Option<PathBuf>> {
    let candidate = destination.join(file_name);
    if fs::symlink_metadata(&candidate).is_err() {
        return Ok(Some(candidate));
    }

    match mode {
        CommitOverwriteMode::Overwrite => Ok(Some(candidate)),
        CommitOverwriteMode::Skip => Ok(None),
        CommitOverwriteMode::Rename => {
            let name_str = file_name.to_string_lossy();
            let (stem, ext) = match name_str.rsplit_once('.') {
                Some((s, e)) if !s.is_empty() => (s, Some(e)),
                _ => (name_str.as_ref(), None),
            };
            for idx in 2u32..100_000 {
                let renamed = match ext {
                    Some(e) => format!("{stem} ({idx}).{e}"),
                    None => format!("{stem} ({idx})"),
                };
                let next = destination.join(renamed);
                if fs::symlink_metadata(&next).is_err() {
                    return Ok(Some(next));
                }
            }
            Err(CoreError::Io(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "could not allocate unique filename during commit",
            )))
        }
    }
}

fn copy_tree_no_follow(src: &Path, dst: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(src)?;
    if meta.file_type().is_symlink() {
        #[cfg(unix)]
        {
            let target = fs::read_link(src)?;
            std::os::unix::fs::symlink(target, dst)?;
            return Ok(());
        }
        #[cfg(not(unix))]
        {
            return Err(CoreError::UnsafeEntry {
                paths: vec![src.to_string_lossy().into_owned()],
                reason: ViolationReason::SymlinkEscape.as_str().to_owned(),
            });
        }
    }
    if meta.is_dir() {
        fs::create_dir_all(dst)?;
        for entry_res in fs::read_dir(src)? {
            let entry = entry_res?;
            copy_tree_no_follow(&entry.path(), &dst.join(entry.file_name()))?;
        }
        return Ok(());
    }
    fs::copy(src, dst)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &str, size: u64, packed_size: u64) -> ArchiveEntry {
        ArchiveEntry {
            path: path.to_owned(),
            size,
            packed_size,
            is_directory: false,
            modified_unix_secs: None,
            crc: None,
            is_encrypted: false,
            method: None,
            link_target: None,
        }
    }

    #[test]
    fn accepts_safe_relative_entries() {
        let validator = SecurityValidator::default();
        let dest = Path::new("/tmp/dest");
        let entries = [
            entry("folder", 0, 0),
            entry("folder/a.txt", 10, 10),
            entry("a/../b.txt", 5, 5),
        ];
        assert!(validator.validate(&entries, dest).is_empty());
        assert!(validator.ensure_safe(&entries, dest).is_ok());
    }

    #[test]
    fn rejects_absolute_paths_and_drive_letters() {
        let validator = SecurityValidator::default();
        let dest = Path::new("/tmp/dest");
        for bad in ["/etc/passwd", "~/secret", "C:/Windows", r"C:\Windows"] {
            assert_eq!(
                validator.path_reason(bad),
                Some(ViolationReason::AbsolutePath),
                "expected AbsolutePath for {bad}"
            );
            assert!(!validator.resolves_inside_destination(bad, dest));
        }
    }

    #[test]
    fn rejects_traversal_and_allows_net_zero() {
        let validator = SecurityValidator::default();
        let dest = Path::new("/tmp/dest");
        for bad in ["../evil.txt", "a/../../evil.txt", r"a\..\..\evil.txt"] {
            assert_eq!(validator.path_reason(bad), Some(ViolationReason::Traversal));
            assert!(!validator.resolves_inside_destination(bad, dest));
        }
        assert_eq!(validator.path_reason("a/../b.txt"), None);
        assert!(validator.resolves_inside_destination("a/../b.txt", dest));
    }

    #[test]
    fn rejects_escaping_symlinks_and_allows_internal_symlinks() {
        let validator = SecurityValidator::default();
        assert_eq!(
            validator.symlink_target_reason("sub/link", "/etc/passwd"),
            Some(ViolationReason::SymlinkEscape)
        );
        assert_eq!(
            validator.symlink_target_reason("sub/link", "../../escape"),
            Some(ViolationReason::SymlinkEscape)
        );
        assert_eq!(
            validator.symlink_target_reason("sub/link", "../sibling.txt"),
            None
        );

        let mut hostile = entry("sub/link", 0, 0);
        hostile.link_target = Some("../../etc/passwd".to_owned());
        let violations = validator.validate(&[hostile], Path::new("/tmp/dest"));
        assert_eq!(violations.len(), 1);
        assert_eq!(violations[0].reason, ViolationReason::SymlinkEscape);
    }

    #[test]
    fn rejects_special_files_ratio_bombs_size_and_count_limits() {
        let validator = SecurityValidator::new(ExtractionLimits {
            max_total_bytes: 100,
            max_expansion_ratio: 10.0,
            max_entry_count: 2,
        });
        let dest = Path::new("/tmp/dest");

        let special = validator.validate(&[entry("dev/null", 0, 0), entry("x.fifo", 0, 0)], dest);
        assert!(
            special
                .iter()
                .all(|v| v.reason == ViolationReason::SpecialFile)
        );

        let ratio = validator.validate(&[entry("bomb.bin", 1000, 1)], dest);
        assert!(
            ratio
                .iter()
                .any(|v| v.reason == ViolationReason::RatioExceeded)
        );

        let total = validator.validate(&[entry("a", 60, 60), entry("b", 60, 60)], dest);
        assert!(
            total
                .iter()
                .any(|v| v.reason == ViolationReason::SizeLimitExceeded)
        );

        let count = validator.validate(
            &[entry("a", 1, 1), entry("b", 1, 1), entry("c", 1, 1)],
            dest,
        );
        assert!(
            count
                .iter()
                .any(|v| v.reason == ViolationReason::EntryCountExceeded)
        );
    }

    #[test]
    fn staging_area_drop_and_idempotent_cleanup() {
        let path = {
            let mut staging = StagingArea::new().unwrap();
            let p = staging.path().to_path_buf();
            assert!(p.exists());
            staging.clean_up();
            staging.clean_up();
            assert!(!p.exists());
            p
        };
        assert!(!path.exists());

        let dropped_path = {
            let staging = StagingArea::new().unwrap();
            let p = staging.path().to_path_buf();
            fs::write(p.join("x.txt"), b"temp").unwrap();
            p
        };
        assert!(!dropped_path.exists());
    }

    #[test]
    fn staging_area_counts_bytes_and_commits_with_conflict_policies() {
        let dest_root =
            std::env::temp_dir().join(format!("mac7zip-staging-commit-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dest_root);
        fs::create_dir_all(&dest_root).unwrap();

        let staging = StagingArea::new().unwrap();
        fs::write(staging.path().join("a.txt"), vec![0x41u8; 1024]).unwrap();
        assert_eq!(staging.current_byte_count(), 1024);

        let committed = staging
            .commit_to(&dest_root, CommitOverwriteMode::Overwrite)
            .unwrap();
        assert_eq!(committed, 1);
        assert!(dest_root.join("a.txt").exists());

        // Skip policy preserves existing file
        let staging_skip = StagingArea::new().unwrap();
        fs::write(staging_skip.path().join("a.txt"), b"new").unwrap();
        assert_eq!(
            staging_skip
                .commit_to(&dest_root, CommitOverwriteMode::Skip)
                .unwrap(),
            0
        );
        assert_eq!(fs::read(dest_root.join("a.txt")).unwrap().len(), 1024);

        // Rename policy creates `a (2).txt`
        let staging_rename = StagingArea::new().unwrap();
        fs::write(staging_rename.path().join("a.txt"), b"renamed").unwrap();
        assert_eq!(
            staging_rename
                .commit_to(&dest_root, CommitOverwriteMode::Rename)
                .unwrap(),
            1
        );
        assert_eq!(fs::read(dest_root.join("a (2).txt")).unwrap(), b"renamed");

        let _ = fs::remove_dir_all(&dest_root);
    }

    #[cfg(unix)]
    #[test]
    fn staging_commit_refuses_escaping_symlink_toctou() {
        let dest_root =
            std::env::temp_dir().join(format!("mac7zip-staging-symlink-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dest_root);
        fs::create_dir_all(&dest_root).unwrap();

        let staging = StagingArea::new().unwrap();
        std::os::unix::fs::symlink("/etc/passwd", staging.path().join("evil")).unwrap();

        let err = staging.commit_to(&dest_root, CommitOverwriteMode::Overwrite);
        assert!(matches!(err, Err(CoreError::UnsafeEntry { .. })));
        assert!(fs::read_dir(&dest_root).unwrap().next().is_none());

        let _ = fs::remove_dir_all(&dest_root);
    }
}
