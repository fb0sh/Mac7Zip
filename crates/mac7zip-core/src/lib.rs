//! Pure-Rust domain and archive core for Mac7Zip.
//!
//! Architectural boundaries (see `.agents/ARCHITECTURE.md` and
//! `.agents/proposals/0001-rust-core-hybrid-architecture.md`):
//! - Zero FFI or Apple UI/framework dependencies (`#![forbid(unsafe_code)]`).
//! - Synchronous streaming I/O (no Tokio runtime); callers schedule work off
//!   the UI thread and pass cooperative cancellation tokens.

#![forbid(unsafe_code)]
#![cfg_attr(test, allow(clippy::unwrap_used))]

pub mod archive;
pub mod encoding;
pub mod error;
pub mod format;
pub mod operations;
pub mod progress;
pub mod security;

pub use archive::{
    ArchiveEntry, extract_entry_bytes, list_entries, list_zip_central_directory_from_bytes,
};
pub use encoding::decode_filename;
pub use error::{CoreError, Result};
pub use format::ArchiveFormat;
pub use operations::{
    CreateOptions, ExtractOptions, TestReport, create_archive, extract_archive, test_archive,
};
pub use progress::{CancelToken, NoopProgress, ProgressReporter};
pub use security::{
    CommitOverwriteMode, ExtractionLimits, SecurityValidator, SecurityViolation, StagingArea,
    ViolationReason,
};
